/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this file,
 * You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

this.sidebarAction = class extends ExtensionAPI {
  #panel = "";
  #title = "";
  #badgeText = "";
  #badgeBg = [70, 120, 220, 255];

  onManifestEntry() {
    const sb = this.extension.manifest?.sidebar_action;
    if (sb?.default_panel) {
      try {
        this.#panel = this.extension.baseURI.resolve(sb.default_panel);
      } catch (e) {
        this.#panel = String(sb.default_panel);
      }
    }
    this.#title = String(sb?.default_title || this.extension.name || "");
    this._sidebarObserver = (subject, _topic, data) => {
      if (data === this.extension.id && this.#panel) {
        try {
          const ack = subject?.wrappedJSObject || subject;
          if (ack && typeof ack === "object") {
            ack.handled = true;
          }
        } catch (e) {}
        Services.obs.notifyObservers(
          null,
          "aether-extension-open-popup",
          JSON.stringify({
            extension_id: this.extension.id,
            title: this.#title || this.extension.name || this.extension.id,
            url: this.#panel,
            width: 390,
            height: 540,
          })
        );
      }
    };
    Services.obs.addObserver(this._sidebarObserver, "aether-trigger-sidebar-action");
  }

  onShutdown() {
    if (this._sidebarObserver) {
      try {
        Services.obs.removeObserver(this._sidebarObserver, "aether-trigger-sidebar-action");
      } catch (e) {}
      this._sidebarObserver = null;
    }
  }

  getAPI() {
    return {
      sidebarAction: {
        setTitle: async ({ title }) => {
          this.#title = String(title ?? "");
        },
        getTitle: async () => this.#title,
        setIcon: async () => {},
        setPanel: async ({ panel }) => {
          if (panel) {
            try {
              this.#panel = this.extension.baseURI.resolve(panel);
            } catch (e) {
              this.#panel = String(panel);
            }
          }
        },
        getPanel: async () => this.#panel,
        setBadgeText: async ({ text }) => {
          this.#badgeText = String(text ?? "");
        },
        getBadgeText: async () => this.#badgeText,
        setBadgeBackgroundColor: async ({ color }) => {
          if (color != null) {
            this.#badgeBg = color;
          }
        },
        getBadgeBackgroundColor: async () => this.#badgeBg,
        open: async () => {
          if (!this.#panel) {
            return;
          }
          Services.obs.notifyObservers(
            null,
            "aether-extension-open-popup",
            JSON.stringify({
              extension_id: this.extension.id,
              title: this.#title || this.extension.name || this.extension.id,
              url: this.#panel,
              width: 390,
              height: 540,
            })
          );
        },
        close: async () => {},
        toggle: async () => {},
        isOpen: async () => false,
      },
    };
  }
};
