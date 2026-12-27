/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this file,
 * You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

const { PageActionBase } = ChromeUtils.importESModule(
  "resource://gre/modules/ExtensionActions.sys.mjs"
);

const aetherPageActions = new WeakMap();

class AetherPageAction extends PageActionBase {
  constructor(extension, clickDelegate) {
    const tabContext = new TabContext(() => this.getContextData(null));
    super(tabContext, extension);
    this.clickDelegate = clickDelegate;
  }

  updateOnChange(_tab) {}

  getTab(tabId) {
    if (tabId !== null) {
      return tabTracker.getTab(tabId);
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

this.pageAction = class extends ExtensionAPIPersistent {
  static for(extension) {
    return aetherPageActions.get(extension);
  }

  resolvePopupUrl(tab = tabTracker.activeTab) {
    let tabPopup = null;
    try {
      tabPopup = tab ? this.action?.getContextData(tab)?.popup : null;
    } catch (e) {}
    const defaultPopup = this.action?.getContextData(null)?.popup;
    const manifestPopup = this.extension.manifest?.page_action?.default_popup || null;
    const raw = tabPopup || defaultPopup || manifestPopup;
    if (!raw) {
      return null;
    }
    try {
      return this.extension.baseURI.resolve(raw);
    } catch (e) {
      return String(raw);
    }
  }

  openResolvedPopup(tab = tabTracker.activeTab) {
    const popupUrl = this.resolvePopupUrl(tab);
    if (!popupUrl) {
      return false;
    }
    try {
      if (tab) {
        this.extension.tabManager?.addActiveTabPermission(tab);
      }
    } catch (e) {}
    Services.obs.notifyObservers(
      null,
      "aether-extension-open-popup",
      JSON.stringify({
        extension_id: this.extension.id,
        title: this.extension.name || this.extension.id,
        url: popupUrl,
        width: 390,
        height: 510,
      })
    );
    return true;
  }

  async onManifestEntry() {
    this.action = new AetherPageAction(this.extension, this);
    aetherPageActions.set(this.extension, this.action);
    this._actionObserver = (subject, _topic, data) => {
      if (data === this.extension.id && this.action) {
        try {
          const ack = subject?.wrappedJSObject || subject;
          if (ack && typeof ack === "object") {
            ack.handled = true;
          }
        } catch (e) {}
        const tab = tabTracker.activeTab;
        if (!this.openResolvedPopup(tab)) {
          this.onClick(tab, { modifiers: [], button: 0 });
        }
      }
    };
    Services.obs.addObserver(this._actionObserver, "aether-trigger-ext-action");
    try {
      await this.action.loadIconData();
    } catch (e) {}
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
      aetherPageActions.delete(this.extension);
    }
  }

  onClick(tab = tabTracker.activeTab, clickInfo = { modifiers: [], button: 0 }) {
    this.emit("click", tab, clickInfo);
  }

  PERSISTENT_EVENTS = {
    onClicked({ fire }) {
      const { tabManager } = this.extension;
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
        unregister: () => this.off("click", listener),
        convert(newFire) {
          fire = newFire;
        },
      };
    },
  };

  getAPI(context) {
    return {
      pageAction: {
        ...this.action.api(context),
        onClicked: new EventManager({
          context,
          module: "pageAction",
          event: "onClicked",
          inputHandling: true,
          extensionApi: this,
        }).api(),
        openPopup: async () => {
          this.openResolvedPopup(tabTracker.activeTab);
        },
      },
    };
  }
};

global.pageActionFor = this.pageAction.for;
