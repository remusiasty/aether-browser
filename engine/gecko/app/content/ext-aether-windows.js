/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

this.windows = class extends ExtensionAPIPersistent {
  PERSISTENT_EVENTS = {
    onCreated: () => ({ unregister() {}, convert() {} }),
    onRemoved: () => ({ unregister() {}, convert() {} }),
    onFocusChanged: () => ({ unregister() {}, convert() {} }),
  };

  getAPI(context) {
    const { extension } = context;
    return {
      windows: {
        onCreated: new EventManager({
          context,
          module: "windows",
          event: "onCreated",
          extensionApi: this,
        }).api(),
        onRemoved: new EventManager({
          context,
          module: "windows",
          event: "onRemoved",
          extensionApi: this,
        }).api(),
        onFocusChanged: new EventManager({
          context,
          module: "windows",
          event: "onFocusChanged",
          extensionApi: this,
        }).api(),

        async get(windowId, getInfo) {
          const win = windowTracker.getWindow(windowId, context);
          return extension.windowManager.convert(win, getInfo);
        },

        async getCurrent(getInfo) {
          const win = context.currentWindow || windowTracker.topWindow;
          if (!win) {
            return null;
          }
          return extension.windowManager.convert(win, getInfo);
        },

        async getLastFocused(getInfo) {
          const win = windowTracker.topWindow;
          if (!win) {
            return null;
          }
          return extension.windowManager.convert(win, getInfo);
        },

        async getAll(getInfo) {
          return Array.from(extension.windowManager.getAll(context), (w) =>
            w.convert(getInfo)
          );
        },

        async create({ url } = {}) {
          const list = Array.isArray(url) ? url : url ? [url] : ["about:blank"];
          for (const target of list) {
            const raw = String(target || "about:blank");
            const resolved =
              raw === "about:blank" ? raw : context.uri.resolve(raw);
            if (
              resolved !== "about:blank" &&
              !ExtensionUtils.isExtensionUrl(resolved) &&
              !context.checkLoadURL(resolved, { dontReportErrors: true })
            ) {
              return Promise.reject({ message: `Illegal URL: ${resolved}` });
            }
            Services.obs.notifyObservers(
              null,
              "aether-extension-open-url",
              JSON.stringify({ url: resolved, active: true })
            );
          }
          const win = windowTracker.topWindow;
          return win ? extension.windowManager.convert(win) : null;
        },

        async update(windowId, _updateInfo) {
          const win = windowTracker.getWindow(windowId, context);
          return extension.windowManager.convert(win);
        },

        async remove() {},
      },
    };
  }
};
