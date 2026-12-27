/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this file,
 * You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

function emptyBmEvent(context, name) {
  return new EventManager({
    context,
    name: `bookmarks.${name}`,
    register: () => () => {},
  }).api();
}

this.bookmarks = class extends ExtensionAPI {
  getAPI(context) {
    return {
      bookmarks: {
        get: async () => [],
        getChildren: async () => [],
        getRecent: async () => [],
        getTree: async () => [
          {
            id: "root________",
            title: "",
            index: 0,
            dateAdded: 0,
            type: "folder",
            children: [],
          },
        ],
        getSubTree: async () => [],
        search: async () => [],
        create: async (bm) => ({ id: `bm-${Date.now()}`, title: bm?.title || "", url: bm?.url }),
        move: async (id) => ({ id, title: "" }),
        update: async (id, changes) => ({ id, title: changes?.title || "" }),
        remove: async () => {},
        removeTree: async () => {},
        onCreated: emptyBmEvent(context, "onCreated"),
        onRemoved: emptyBmEvent(context, "onRemoved"),
        onChanged: emptyBmEvent(context, "onChanged"),
        onMoved: emptyBmEvent(context, "onMoved"),
      },
    };
  }
};
