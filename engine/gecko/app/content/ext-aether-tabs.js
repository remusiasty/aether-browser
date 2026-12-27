/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

this.tabs = class extends ExtensionAPIPersistent {
  tabEventRegistrar({ event, listener }) {
    const { extension } = this;
    const { tabManager } = extension;
    return ({ fire }) => {
      const listener2 = (_eventName, eventData, ...args) => {
        if (!tabManager.canAccessTab(eventData.nativeTab)) {
          return;
        }
        listener(fire, eventData, ...args);
      };
      tabTracker.on(event, listener2);
      return {
        unregister() {
          tabTracker.off(event, listener2);
        },
        convert(_fire) {
          fire = _fire;
        },
      };
    };
  }

  PERSISTENT_EVENTS = {
    onActivated: ({ fire, context }) => {
      const listener = (_name, ev) => {
        if (ev.isPrivate && !context.privateBrowsingAllowed) {
          return;
        }
        fire.async({ windowId: ev.windowId, tabId: ev.tabId });
      };
      tabTracker.on("tab-activated", listener);
      return {
        unregister() {
          tabTracker.off("tab-activated", listener);
        },
        convert(_fire, _ctx) {
          fire = _fire;
          context = _ctx;
        },
      };
    },
    onCreated: this.tabEventRegistrar({
      event: "tab-created",
      listener: (fire, ev) => {
        fire.async(this.extension.tabManager.convert(ev.nativeTab));
      },
    }),
    onRemoved: this.tabEventRegistrar({
      event: "tab-removed",
      listener: (fire, ev) => {
        fire.async(ev.tabId, {
          windowId: ev.windowId,
          isWindowClosing: ev.isWindowClosing,
        });
      },
    }),
    onUpdated: ({ fire }) => {
      const { tabManager } = this.extension;
      function onLoc(browser, webProgress) {
        if (!webProgress.isTopLevel) {
          return;
        }
        const nativeTab = tabTracker.getTabForBrowser(browser);
        if (!nativeTab || !tabManager.canAccessTab(nativeTab)) {
          return;
        }
        const tab = tabManager.getWrapper(nativeTab);
        fire.async(
          tab.id,
          { url: tab.url, status: tab.status },
          tab.convert()
        );
      }
      const listener = { onLocationChange: onLoc };
      windowTracker.addListener("progress", listener);
      return {
        unregister() {
          windowTracker.removeListener("progress", listener);
        },
        convert(_fire) {
          fire = _fire;
        },
      };
    },
  };

  getAPI(context) {
    const { extension } = context;
    const { tabManager } = extension;

    function getTabOrActive(tabId) {
      if (tabId != null) {
        return tabTracker.getTab(tabId);
      }
      const tab = tabTracker.activeTab;
      if (!tab) {
        throw new ExtensionError("No active tab");
      }
      return tab;
    }

    return {
      tabs: {
        onActivated: new EventManager({
          context,
          module: "tabs",
          event: "onActivated",
          extensionApi: this,
        }).api(),
        onCreated: new EventManager({
          context,
          module: "tabs",
          event: "onCreated",
          extensionApi: this,
        }).api(),
        onRemoved: new EventManager({
          context,
          module: "tabs",
          event: "onRemoved",
          extensionApi: this,
        }).api(),
        onUpdated: new EventManager({
          context,
          module: "tabs",
          event: "onUpdated",
          extensionApi: this,
        }).api(),

        async create({ active = true, url } = {}) {
          let resolved = url || "about:blank";
          if (url) {
            resolved = context.uri.resolve(url);
            if (
              !ExtensionUtils.isExtensionUrl(resolved) &&
              !context.checkLoadURL(resolved, { dontReportErrors: true })
            ) {
              return Promise.reject({ message: `Illegal URL: ${resolved}` });
            }
          }
          Services.obs.notifyObservers(
            null,
            "aether-extension-open-url",
            JSON.stringify({ url: resolved, active })
          );
          return tabTracker.activeTab ? tabManager.convert(tabTracker.activeTab) : null;
        },

        async remove() {},

        async update(tabId, { url } = {}) {
          const nativeTab = getTabOrActive(tabId);
          if (url != null) {
            const resolved = context.uri.resolve(url);
            if (
              !ExtensionUtils.isExtensionUrl(resolved) &&
              !context.checkLoadURL(resolved, { dontReportErrors: true })
            ) {
              return Promise.reject({ message: `Illegal URL: ${resolved}` });
            }
            nativeTab.browser.fixupAndLoadURIString(resolved, {
              loadFlags: Ci.nsIWebNavigation.LOAD_FLAGS_NONE,
              triggeringPrincipal: extension.principal,
            });
          }
          return tabManager.convert(nativeTab);
        },

        async reload(tabId, props) {
          const nativeTab = getTabOrActive(tabId);
          const flags = props?.bypassCache
            ? Ci.nsIWebNavigation.LOAD_FLAGS_BYPASS_CACHE
            : Ci.nsIWebNavigation.LOAD_FLAGS_NONE;
          nativeTab.browser.reloadWithFlags(flags);
        },

        async get(tabId) {
          return tabManager.get(tabId).convert();
        },

        async getCurrent() {
          if (context.tabId) {
            return tabManager.get(context.tabId).convert();
          }
          return undefined;
        },

        async query(queryInfo) {
          return Array.from(tabManager.query(queryInfo, context), (t) => t.convert());
        },

        async executeScript(tabId, details) {
          const nativeTab = getTabOrActive(tabId);
          return tabManager.getWrapper(nativeTab).executeScript(context, details);
        },

        async insertCSS(tabId, details) {
          const nativeTab = getTabOrActive(tabId);
          return tabManager.getWrapper(nativeTab).insertCSS(context, details);
        },

        async removeCSS(tabId, details) {
          const nativeTab = getTabOrActive(tabId);
          return tabManager.getWrapper(nativeTab).removeCSS(context, details);
        },

        goForward(tabId) {
          getTabOrActive(tabId).browser.goForward(false);
        },

        goBack(tabId) {
          getTabOrActive(tabId).browser.goBack(false);
        },
      },
    };
  }
};
