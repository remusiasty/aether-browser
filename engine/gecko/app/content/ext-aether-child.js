/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this file,
 * You can obtain one at http://mozilla.org/MPL/2.0/. */
"use strict";

extensions.registerModules({
  menusInternal: {
    url: "chrome://aetherhost/content/ext-aether-menus-child.js",
    scopes: ["addon_child"],
    paths: [["contextMenus"], ["menus"]],
  },
  tabs: {
    url: "chrome://aetherhost/content/ext-aether-tabs-child.js",
    scopes: ["addon_child"],
    paths: [["tabs"]],
  },
});
