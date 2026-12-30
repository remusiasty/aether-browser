/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

const { BrowserActionBase } = ChromeUtils.importESModule(
  "resource://gre/modules/ExtensionActions.sys.mjs"
);

const aetherBrowserActions = new WeakMap();

class AetherBrowserAction extends BrowserActionBase {
  constructor(extension, clickDelegate) {
    const tabContext = new TabContext(() => this.getContextData(null));
    super(tabContext, extension);
    this.clickDelegate = clickDelegate;
  }

  updateOnChange(_tab) {}
  openPopup(tab) {
    this.clickDelegate.openResolvedPopup(tab);
  }
  triggerClickOrPopup(tab = tabTracker.activeTab, clickInfo = undefined) {
    if (!tab) {
      this.clickDelegate.onClick(null, clickInfo);
      return null;
    }
    return super.triggerClickOrPopup(tab, clickInfo);
  }
  getTab(tabId) {
    if (tabId !== null) {
      return tabTracker.getTab(tabId);
    }
    return null;
  }
  getWindow(windowId) {
    if (windowId !== null) {
      return windowTracker.getWindow(windowId);
    }
    return null;
  }
  dispatchClick(tab, clickInfo) {
    this.clickDelegate.onClick(tab, clickInfo);
  }
  isPanelShownBlockingOpenPopup() {
    return false;
  }
}

this.browserAction = class extends ExtensionAPIPersistent {
  static for(extension) {
    return aetherBrowserActions.get(extension);
  }

  resolvePopupUrl(tab = tabTracker.activeTab, extOverride = null) {
    const ext = extOverride || this.extension || null;
    let tabPopup = null;
    try {
      tabPopup = tab ? this.action?.getContextData(tab)?.popup : null;
    } catch (e) {}
    const defaultPopup = this.action?.getContextData(null)?.popup;
    const manifest = ext?.manifest || this._cachedManifest;
    const manifestPopup =
      manifest?.browser_action?.default_popup ||
      manifest?.action?.default_popup ||
      null;
    const raw = tabPopup || defaultPopup || manifestPopup;
    if (!raw) {
      return null;
    }
    const baseURI = ext?.baseURI || this._cachedBaseURI;
    try {
      return baseURI ? baseURI.resolve(raw) : String(raw);
    } catch (e) {
      return String(raw);
    }
  }

  openResolvedPopup(tab = tabTracker.activeTab, extOverride = null) {
    const ext = extOverride || this.extension || null;
    const extId = ext?.id || this._cachedExtId;
    if (!extId) {
      return false;
    }
    const popupUrl = this.resolvePopupUrl(tab, ext);
    if (!popupUrl) {
      return false;
    }
    try {
      if (tab && ext?.tabManager) {
        ext.tabManager.addActiveTabPermission(tab);
      }
    } catch (e) {}
    Services.obs.notifyObservers(
      null,
      "aether-extension-open-popup",
      JSON.stringify({
        extension_id: extId,
        title: ext?.name || this._cachedExtName || extId,
        url: popupUrl,
        width: 440,
        height: 560,
      })
    );
    return true;
  }

  async triggerActionFromUser() {
    const extId = this.extension?.id || this._cachedExtId;
    let liveExt = this.extension;
    const tab = tabTracker.activeTab;

    // Grant activeTab & open any configured popup immediately before MV3 wakeup recycles API wrappers.
    try {
      if (tab && liveExt?.tabManager) {
        liveExt.tabManager.addActiveTabPermission(tab);
        liveExt.tabManager.activateScripts?.(tab);
      }
    } catch (e) {}

    if (this.openResolvedPopup(tab, liveExt)) {
      if (typeof liveExt?.wakeupBackground === "function") {
        liveExt.wakeupBackground().catch(() => {});
      }
      return true;
    }

    try {
      if (typeof liveExt?.wakeupBackground === "function") {
        await liveExt.wakeupBackground();
      }
    } catch (e) {}

    const policyExt = extId
      ? WebExtensionPolicy?.getByID?.(extId)?.extension ||
        ChromeUtils.importESModule(
          "resource://gre/modules/ExtensionParent.sys.mjs"
        ).ExtensionParent?.GlobalManager?.getExtension?.(extId)
      : null;
    const resolvedExt = this.extension || policyExt || liveExt;
    const liveAction = (resolvedExt && aetherBrowserActions.get(resolvedExt)?.clickDelegate) || this;

    if (liveAction.openResolvedPopup(tab, resolvedExt)) {
      return true;
    }

    const hasClickListeners = (liveAction._clickListenerCount || 0) > 0 || (this._clickListenerCount || 0) > 0;
    const optsUrl = resolvedExt?.optionsPageProperties?.page || this._cachedOptionsPage;
    if (!hasClickListeners && optsUrl) {
      Services.obs.notifyObservers(
        null,
        "aether-extension-open-url",
        JSON.stringify({ url: String(optsUrl), active: true })
      );
      return true;
    }
    liveAction.onClick(tab, { modifiers: [], button: 0 });
    return true;
  }

  async onManifestEntry() {
    const ext = this.extension;
    const extId = ext?.id || "";
    this._cachedExtId = extId;
    this._cachedExtName = ext?.name || extId;
    this._cachedBaseURI = ext?.baseURI || null;
    this._cachedManifest = ext?.manifest || null;
    this._cachedOptionsPage = ext?.optionsPageProperties?.page || null;
    this.action = new AetherBrowserAction(ext, this);
    aetherBrowserActions.set(ext, this.action);
    this._actionObserver = (subject, _topic, data) => {
      const targetId = this.extension?.id || this._cachedExtId;
      if (data === targetId && this.action) {
        try {
          const ack = subject?.wrappedJSObject || subject;
          if (ack && typeof ack === "object") {
            ack.handled = true;
          }
        } catch (e) {}
        this.triggerActionFromUser().catch((err) => {
          dump(`AETHER triggerActionFromUser error (${targetId}): ${err}\n`);
        });
      }
    };
    Services.obs.addObserver(this._actionObserver, "aether-trigger-ext-action");
    try {
      await this.action.loadIconData();
    } catch (e) {
      dump(`AETHER loadIconData fallback (${extId}): ${e}\n`);
    }
  }

  onShutdown() {
    if (this._actionObserver) {
      try {
        Services.obs.removeObserver(this._actionObserver, "aether-trigger-ext-action");
      } catch (e) {}
      this._actionObserver = null;
    }
    if (this.action) {
      this.action.onShutdown();
      aetherBrowserActions.delete(this.extension);
    }
  }

  onClick(tab = tabTracker.activeTab, clickInfo = { modifiers: [], button: 0 }) {
    this.emit("click", tab, clickInfo);
  }

  PERSISTENT_EVENTS = {
    onClicked: ({ fire }) => {
      const { tabManager } = this.extension;
      this._clickListenerCount = (this._clickListenerCount || 0) + 1;
      const decCount = () => {
        this._clickListenerCount = Math.max(0, (this._clickListenerCount || 1) - 1);
      };
      async function listener(_event, tab, clickInfo) {
        if (fire.wakeup) {
          await fire.wakeup();
        }
        const targetTab = tab || tabTracker.activeTab;
        if (targetTab) {
          fire.sync(tabManager.convert(targetTab), clickInfo);
        }
      }
      this.on("click", listener);
      return {
        unregister: () => {
          this.off("click", listener);
          decCount();
        },
        convert(newFire) {
          fire = newFire;
        },
      };
    },
    onUserSettingsChanged() {
      return { unregister() {}, convert() {} };
    },
  };

  getAPI(context) {
    const namespace = context.extension.manifestVersion < 3 ? "browserAction" : "action";
    const api = {
      ...this.action.api(context),
      onClicked: new EventManager({
        context,
        module: "browserAction",
        event: "onClicked",
        inputHandling: true,
        extensionApi: this,
      }).api(),
      onUserSettingsChanged: new EventManager({
        context,
        module: "browserAction",
        event: "onUserSettingsChanged",
        extensionApi: this,
      }).api(),
      getUserSettings: () => Promise.resolve({ isOnToolbar: true }),
      openPopup: async (options = undefined) => {
        const targetTab =
          options?.windowId != null
            ? windowTracker.getWindow(options.windowId, context)?.activeTab?.nativeTab ||
              tabTracker.activeTab
            : tabTracker.activeTab;
        if (!this.openResolvedPopup(targetTab)) {
          await this.triggerActionFromUser();
        }
      },
    };
    return {
      [namespace]: api,
    };
  }
};

global.browserActionFor = this.browserAction.for;
