/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this file,
 * You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

function emptyHistEvent(context, name) {
  return new EventManager({
    context,
    name: `history.${name}`,
    register: () => () => {},
  }).api();
}

this.history = class extends ExtensionAPI {
  getAPI(context) {
    return {
      history: {
        search: async () => [],
        getVisits: async () => [],
        addUrl: async () => {},
        deleteUrl: async () => {},
        deleteRange: async () => {},
        deleteAll: async () => {},
        onVisited: emptyHistEvent(context, "onVisited"),
        onVisitRemoved: emptyHistEvent(context, "onVisitRemoved"),
        onTitleChanged: emptyHistEvent(context, "onTitleChanged"),
      },
    };
  }
};
