/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

ChromeUtils.defineESModuleGetters(this, {
  PrivateBrowsingUtils: "resource://gre/modules/PrivateBrowsingUtils.sys.mjs",
});

var { ExtensionCommon } = ChromeUtils.importESModule(
  "resource://gre/modules/ExtensionCommon.sys.mjs"
);
var { ExtensionUtils } = ChromeUtils.importESModule(
  "resource://gre/modules/ExtensionUtils.sys.mjs"
);
var { DefaultWeakMap, ExtensionError } = ExtensionUtils;
var { defineLazyGetter } = ExtensionCommon;

const BrowserStatusFilter = Components.Constructor(
  "@mozilla.org/appshell/component/browser-status-filter;1",
  "nsIWebProgress",
  "addProgressListener"
);

const aetherActiveState = {
  topWindow: null,
};

const aetherFaviconUrls = new WeakMap();

const aetherActiveObserver = {
  observe(subject, topic, data) {
    if (topic === "aether-window-active" && subject && !subject.isAetherExtensionPopup) {
      aetherActiveState.topWindow = subject;
    } else if (topic === "aether-window-closed" && aetherActiveState.topWindow === subject) {
      aetherActiveState.topWindow = null;
    } else if (topic === "aether-favicon-url" && subject && data) {
      try {
        const parsed = JSON.parse(String(data));
        if (Array.isArray(parsed) && parsed[0]) {
          aetherFaviconUrls.set(subject, String(parsed[0]));
        } else if (typeof data === "string" && data) {
          aetherFaviconUrls.set(subject, data);
        }
      } catch (_e) {
        if (typeof data === "string" && data) {
          aetherFaviconUrls.set(subject, data);
        }
      }
    }
  },
};
Services.obs.addObserver(aetherActiveObserver, "aether-window-active");
Services.obs.addObserver(aetherActiveObserver, "aether-window-closed");
Services.obs.addObserver(aetherActiveObserver, "aether-favicon-url");

let windowTracker;

class BrowserProgressListener {
  constructor(browser, listener, flags) {
    this.listener = listener;
    this.browser = browser;
    this.filter = new BrowserStatusFilter(this, flags);
    this.browser.addProgressListener(this.filter, flags);
  }

  destroy() {
    try {
      this.browser.removeProgressListener(this.filter);
      this.filter.removeProgressListener(this);
    } catch (e) {}
  }

  delegate(method, ...args) {
    if (this.listener[method]) {
      this.listener[method](this.browser, ...args);
    }
  }

  onLocationChange(webProgress, request, locationURI, flags) {
    const window = this.browser?.ownerGlobal;
    if (!window || !windowTracker.isBrowserWindow(window)) {
      return;
    }
    this.delegate("onLocationChange", webProgress, request, locationURI, flags);
  }

  onStateChange(webProgress, request, stateFlags, status) {
    this.delegate("onStateChange", webProgress, request, stateFlags, status);
  }
}

class ProgressListenerWrapper {
  constructor(window, listener) {
    this.listener = new BrowserProgressListener(
      window.browser,
      listener,
      Ci.nsIWebProgress.NOTIFY_STATE_NETWORK | Ci.nsIWebProgress.NOTIFY_LOCATION
    );
  }

  destroy() {
    this.listener.destroy();
  }
}

class WindowTracker extends WindowTrackerBase {
  constructor(...args) {
    super(...args);
    this.progressListeners = new DefaultWeakMap(() => new WeakMap());
  }

  get topWindow() {
    if (
      aetherActiveState.topWindow &&
      !aetherActiveState.topWindow.closed &&
      !aetherActiveState.topWindow.isAetherExtensionPopup
    ) {
      return aetherActiveState.topWindow;
    }
    for (const win of this.browserWindows()) {
      return win;
    }
    return null;
  }

  get topNonPBWindow() {
    const top = this.topWindow;
    if (top && !PrivateBrowsingUtils.isWindowPrivate(top)) {
      return top;
    }
    for (const win of this.browserWindows()) {
      if (!PrivateBrowsingUtils.isWindowPrivate(win)) {
        return win;
      }
    }
    return null;
  }

  getTopWindow(context) {
    if (context && !context.privateBrowsingAllowed) {
      return this.topNonPBWindow;
    }
    return this.topWindow;
  }

  getCurrentWindow(context) {
    const cur = context?.currentWindow;
    if (cur && this.isBrowserWindow(cur)) {
      return cur;
    }
    return this.getTopWindow(context);
  }

  isBrowserWindow(window) {
    if (!window || window.closed || window.isAetherExtensionPopup) {
      return false;
    }
    const docEl = window.document?.documentElement;
    return !!docEl && docEl.getAttribute("windowtype") === "navigator:browser" && !!window.browser;
  }

  addProgressListener(window, listener) {
    if (!window?.browser) {
      return;
    }
    const listeners = this.progressListeners.get(window);
    if (!listeners.has(listener)) {
      listeners.set(listener, new ProgressListenerWrapper(window, listener));
    }
  }

  removeProgressListener(window, listener) {
    const listeners = this.progressListeners.get(window);
    const wrapper = listeners.get(listener);
    if (wrapper) {
      wrapper.destroy();
      listeners.delete(listener);
    }
  }
}

class TabTracker extends TabTrackerBase {
  init() {
    if (this.initialized) {
      return;
    }
    this.initialized = true;

    this._onCreated = (subject, topic) => {
      if (topic === "aether-window-created" && subject?.tab) {
        this.emit("tab-created", { nativeTab: subject.tab });
      }
    };
    this._onActive = (subject, topic) => {
      if (topic === "aether-window-active" && subject?.tab) {
        this.emit("tab-activated", {
          tabId: this.getId(subject.tab),
          windowId: windowTracker.getId(subject),
          isPrivate: PrivateBrowsingUtils.isWindowPrivate(subject),
        });
      }
    };
    this._onClosed = (subject, topic) => {
      if (topic === "aether-window-closed" && subject?.tab && subject?.browser) {
        const { windowId, tabId } = this.getBrowserData(subject.browser);
        this.emit("tab-removed", {
          nativeTab: subject.tab,
          tabId,
          windowId,
          isWindowClosing: false,
        });
      }
    };
    Services.obs.addObserver(this._onCreated, "aether-window-created");
    Services.obs.addObserver(this._onActive, "aether-window-active");
    Services.obs.addObserver(this._onClosed, "aether-window-closed");
  }

  getId(nativeTab) {
    return nativeTab.id;
  }

  getTab(id, default_ = undefined) {
    for (const win of windowTracker.browserWindows()) {
      if (win.tab && win.tab.id === id) {
        return win.tab;
      }
    }
    if (default_ !== undefined) {
      return default_;
    }
    throw new ExtensionError(`Invalid tab ID: ${id}`);
  }

  getTabForBrowser(browser) {
    const window = browser?.ownerGlobal;
    if (window && windowTracker.isBrowserWindow(window)) {
      return window.tab;
    }
    return null;
  }

  getBrowserData(browser) {
    const window = browser?.ownerGlobal || browser?.ownerDocument?.defaultView;
    if (!window) {
      return { tabId: -1, windowId: -1 };
    }
    const nativeTab = this.getTabForBrowser(browser);
    if (!nativeTab) {
      return { tabId: -1, windowId: -1 };
    }
    return {
      tabId: this.getId(nativeTab),
      windowId: windowTracker.getId(window),
    };
  }

  get activeTab() {
    const win = windowTracker.topWindow;
    return win ? win.tab : null;
  }
}

windowTracker = new WindowTracker();
const tabTracker = new TabTracker();
Object.assign(global, { tabTracker, windowTracker });

class Tab extends TabBase {
  get _favIconUrl() {
    return aetherFaviconUrls.get(this.browser);
  }
  get attention() {
    return false;
  }
  get audible() {
    return false;
  }
  get browser() {
    return this.nativeTab.browser;
  }
  get discarded() {
    return false;
  }
  get cookieStoreId() {
    return getCookieStoreIdForTab(this, this.nativeTab);
  }
  get openerTabId() {
    return undefined;
  }
  get height() {
    return this.browser.clientHeight;
  }
  get incognito() {
    return PrivateBrowsingUtils.isBrowserPrivate(this.browser);
  }
  get index() {
    return 0;
  }
  get mutedInfo() {
    return { muted: false };
  }
  get lastAccessed() {
    return Date.now();
  }
  get active() {
    return windowTracker.topWindow?.tab?.id === this.nativeTab.id;
  }
  get pinned() {
    return false;
  }
  get selected() {
    return this.active;
  }
  get status() {
    return this.browser.webProgress?.isLoadingDocument ? "loading" : "complete";
  }
  get width() {
    return this.browser.clientWidth;
  }
  get window() {
    return (
      this.nativeTab.window ||
      this.browser?.ownerGlobal ||
      this.browser?.ownerDocument?.defaultView ||
      null
    );
  }
  get windowId() {
    const win = this.window;
    return win ? windowTracker.getId(win) : -1;
  }
  get highlighted() {
    return this.active;
  }
  get isArticle() {
    return false;
  }
  get isInReaderMode() {
    return false;
  }
  get successorTabId() {
    return -1;
  }
  get groupId() {
    return -1;
  }
  get splitViewId() {
    return -1;
  }
  get hidden() {
    return false;
  }
  get autoDiscardable() {
    return true;
  }
  get sharingState() {
    return { screen: undefined, microphone: false, camera: false };
  }
}

class TabContext extends EventEmitter {
  constructor(getDefaultPrototype) {
    super();
    this.getDefaultPrototype = getDefaultPrototype;
    this.tabData = new Map();
  }
  get(tabId) {
    if (!this.tabData.has(tabId)) {
      this.tabData.set(tabId, Object.create(this.getDefaultPrototype(tabId)));
    }
    return this.tabData.get(tabId);
  }
  clear(tabId) {
    this.tabData.delete(tabId);
  }
  shutdown() {}
}

class Window extends WindowBase {
  isCurrentFor(context) {
    if (
      context?.currentWindow &&
      windowTracker.isBrowserWindow(context.currentWindow)
    ) {
      return this.window === context.currentWindow;
    }
    return this.isLastFocused;
  }
  get type() {
    return "normal";
  }
  get focused() {
    return this.window === windowTracker.topWindow;
  }
  get top() {
    return this.window.screenY;
  }
  get left() {
    return this.window.screenX;
  }
  get width() {
    return this.window.outerWidth;
  }
  get height() {
    return this.window.outerHeight;
  }
  get incognito() {
    return PrivateBrowsingUtils.isWindowPrivate(this.window);
  }
  get alwaysOnTop() {
    return false;
  }
  get isLastFocused() {
    return this.window === windowTracker.topWindow;
  }
  get state() {
    return "normal";
  }
  *getTabs() {
    if (this.window.tab) {
      yield this.activeTab;
    }
  }
  *getHighlightedTabs() {
    if (this.window.tab) {
      yield this.activeTab;
    }
  }
  get activeTab() {
    return this.extension.tabManager.getWrapper(this.window.tab);
  }
  getTabAtIndex(index) {
    if (index === 0 && this.window.tab) {
      return this.activeTab;
    }
    return undefined;
  }
}

Object.assign(global, { Tab, TabContext, Window });

class TabManager extends TabManagerBase {
  get(tabId, default_ = undefined) {
    const nativeTab = tabTracker.getTab(tabId, default_);
    return nativeTab ? this.getWrapper(nativeTab) : default_;
  }
  addActiveTabPermission(nativeTab = tabTracker.activeTab) {
    return super.addActiveTabPermission(nativeTab);
  }
  revokeActiveTabPermission(nativeTab = tabTracker.activeTab) {
    return super.revokeActiveTabPermission(nativeTab);
  }
  canAccessTab(nativeTab) {
    return (
      this.extension.privateBrowsingAllowed ||
      !PrivateBrowsingUtils.isBrowserPrivate(nativeTab.browser)
    );
  }
  wrapTab(nativeTab) {
    return new Tab(this.extension, nativeTab, nativeTab.id);
  }
}

class WindowManager extends WindowManagerBase {
  get(windowId, context) {
    const window = windowTracker.getWindow(windowId, context);
    return this.getWrapper(window);
  }
  *getAll(context) {
    for (const window of windowTracker.browserWindows()) {
      if (!this.canAccessWindow(window, context)) {
        continue;
      }
      const wrapped = this.getWrapper(window);
      if (wrapped) {
        yield wrapped;
      }
    }
  }
  wrapWindow(window) {
    return new Window(this.extension, window, windowTracker.getId(window));
  }
}

extensions.on("startup", (_type, extension) => {
  defineLazyGetter(extension, "tabManager", () => new TabManager(extension));
  defineLazyGetter(extension, "windowManager", () => new WindowManager(extension));
});

global.openOptionsPage = async (extension) => {
  const { optionsPageProperties } = extension;
  if (!optionsPageProperties?.page) {
    throw new ExtensionError("No options page defined");
  }
  Services.obs.notifyObservers(
    null,
    "aether-extension-open-url",
    JSON.stringify({ url: optionsPageProperties.page, active: true })
  );
};
