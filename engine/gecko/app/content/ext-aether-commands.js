/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this file,
 * You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

this.commands = class extends ExtensionAPIPersistent {
  #commands = new Map();

  PERSISTENT_EVENTS = {
    onCommand: ({ fire }) => {
      const listener = (_ev, name) => {
        const active = tabTracker.activeTab;
        if (active) {
          this.extension.tabManager?.addActiveTabPermission(active);
          fire.async(name, this.extension.tabManager.convert(active));
        } else {
          fire.async(name);
        }
      };
      this.on("command", listener);
      return {
        unregister: () => this.off("command", listener),
        convert(newFire) {
          fire = newFire;
        },
      };
    },
    onChanged: ({ fire }) => {
      const listener = (_ev, info) => fire.async(info);
      this.on("shortcutChanged", listener);
      return {
        unregister: () => this.off("shortcutChanged", listener),
        convert(newFire) {
          fire = newFire;
        },
      };
    },
  };

  async onManifestEntry() {
    const manifestCmds = this.extension.manifest?.commands || {};
    for (const [name, entry] of Object.entries(manifestCmds)) {
      const shortcut = entry?.suggested_key?.default || "";
      this.#commands.set(name, {
        name,
        description: entry?.description || "",
        shortcut,
      });
    }
  }

  getAPI(context) {
    return {
      commands: {
        getAll: async () => Array.from(this.#commands.values()),
        update: async ({ name, description, shortcut }) => {
          const existing = this.#commands.get(name);
          if (!existing) {
            return;
          }
          const oldShortcut = existing.shortcut;
          if (typeof description === "string") {
            existing.description = description;
          }
          if (typeof shortcut === "string") {
            existing.shortcut = shortcut;
          }
          this.emit("shortcutChanged", {
            name,
            oldShortcut,
            newShortcut: existing.shortcut,
          });
        },
        reset: async (name) => {
          const manifestCmds = this.extension.manifest?.commands || {};
          const orig = manifestCmds[name];
          const existing = this.#commands.get(name);
          if (existing && orig) {
            const oldShortcut = existing.shortcut;
            existing.shortcut = orig?.suggested_key?.default || "";
            existing.description = orig?.description || "";
            this.emit("shortcutChanged", {
              name,
              oldShortcut,
              newShortcut: existing.shortcut,
            });
          }
        },
        openShortcutSettings: async () => {},
        onCommand: new EventManager({
          context,
          module: "commands",
          event: "onCommand",
          inputHandling: true,
          extensionApi: this,
        }).api(),
        onChanged: new EventManager({
          context,
          module: "commands",
          event: "onChanged",
          extensionApi: this,
        }).api(),
      },
    };
  }
};
