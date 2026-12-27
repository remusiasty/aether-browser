/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this file,
 * You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

this.search = class extends ExtensionAPI {
  getAPI() {
    return {
      search: {
        get: async () => [
          {
            name: "DuckDuckGo",
            isDefault: true,
            alias: "d/",
          },
        ],
        search: async ({ query } = {}) => {
          const q = encodeURIComponent(String(query || ""));
          Services.obs.notifyObservers(
            null,
            "aether-extension-open-url",
            JSON.stringify({ url: `https://duckduckgo.com/?q=${q}`, active: true })
          );
        },
        query: async ({ text } = {}) => {
          const q = encodeURIComponent(String(text || ""));
          Services.obs.notifyObservers(
            null,
            "aether-extension-open-url",
            JSON.stringify({ url: `https://duckduckgo.com/?q=${q}`, active: true })
          );
        },
      },
    };
  }
};
