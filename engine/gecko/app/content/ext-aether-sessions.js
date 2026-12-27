/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this file,
 * You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

this.sessions = class extends ExtensionAPI {
  getAPI(context) {
    return {
      sessions: {
        MAX_SESSION_RESULTS: 25,
        forgetClosedTab: async () => {},
        forgetClosedWindow: async () => {},
        getRecentlyClosed: async () => [],
        restore: async () => ({}),
        getTabValue: async () => undefined,
        setTabValue: async () => {},
        removeTabValue: async () => {},
        getWindowValue: async () => undefined,
        setWindowValue: async () => {},
        removeWindowValue: async () => {},
        onChanged: new EventManager({
          context,
          name: "sessions.onChanged",
          register: () => () => {},
        }).api(),
      },
    };
  }
};
