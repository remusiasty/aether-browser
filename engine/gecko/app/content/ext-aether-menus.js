/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this file,
 * You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

this.menusInternal = class extends ExtensionAPIPersistent {
  #items = new Map();
  #nextId = 1;

  onStartup() {
    // Required because ext-aether.json declares "events": ["startup"] for menusInternal.
  }

  onShutdown() {
    this.#items.clear();
  }

  PERSISTENT_EVENTS = {
    onClicked: ({ fire }) => {
      const listener = (_ev, info, tab) => fire.async(info, tab);
      this.on("clicked", listener);
      return {
        unregister: () => this.off("clicked", listener),
        convert(newFire) {
          fire = newFire;
        },
      };
    },
    onShown: ({ fire }) => {
      const listener = (_ev, info, tab) => fire.async(info, tab);
      this.on("shown", listener);
      return {
        unregister: () => this.off("shown", listener),
        convert(newFire) {
          fire = newFire;
        },
      };
    },
    onHidden: ({ fire }) => {
      const listener = () => fire.async();
      this.on("hidden", listener);
      return {
        unregister: () => this.off("hidden", listener),
        convert(newFire) {
          fire = newFire;
        },
      };
    },
  };

  getAPI(context) {
    const menusInternalApi = {
      create: async (createProperties) => {
        const id =
          createProperties?.id != null ? createProperties.id : `menu-${this.#nextId++}`;
        this.#items.set(id, { ...createProperties, id });
        return id;
      },
      update: async (id, updateProperties) => {
        const cur = this.#items.get(id);
        if (cur && updateProperties) {
          this.#items.set(id, { ...cur, ...updateProperties, id });
        }
      },
      remove: async (id) => {
        this.#items.delete(id);
      },
      removeAll: async () => {
        this.#items.clear();
      },
      refresh: async () => {},
      onClicked: new EventManager({
        context,
        module: "menusInternal",
        event: "onClicked",
        extensionApi: this,
      }).api(),
      onShown: new EventManager({
        context,
        module: "menusInternal",
        event: "onShown",
        extensionApi: this,
      }).api(),
      onHidden: new EventManager({
        context,
        module: "menusInternal",
        event: "onHidden",
        extensionApi: this,
      }).api(),
    };
    return {
      contextMenus: { ACTION_MENU_TOP_LEVEL_LIMIT: 6 },
      menus: { ACTION_MENU_TOP_LEVEL_LIMIT: 6 },
      menusInternal: menusInternalApi,
    };
  }
};
