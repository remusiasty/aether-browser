/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this file,
 * You can obtain one at http://mozilla.org/MPL/2.0/. */

export class AetherPageInfoParent extends JSWindowActorParent {
  receiveMessage(message) {
    if (message.name === "Aether:IconUrl") {
      const browser = this.browsingContext?.top?.embedderElement;
      if (browser) {
        Services.obs.notifyObservers(
          browser,
          "aether-favicon-url",
          String(message.data || "")
        );
      }
    } else if (message.name === "Aether:Cursor") {
      const browser = this.browsingContext?.top?.embedderElement;
      if (browser) {
        Services.obs.notifyObservers(
          browser,
          "aether-cursor-changed",
          String(message.data || "default")
        );
      }
    } else if (message.name === "Aether:HoverUrl") {
      const browser = this.browsingContext?.top?.embedderElement;
      if (browser) {
        Services.obs.notifyObservers(
          browser,
          "aether-hover-url",
          String(message.data || "")
        );
      }
    } else if (message.name === "Aether:OpenLinkNewTab") {
      const browser = this.browsingContext?.top?.embedderElement;
      if (browser) {
        Services.obs.notifyObservers(
          browser,
          "aether-open-link-new-tab",
          JSON.stringify(message.data || {})
        );
      }
    } else if (message.name === "Aether:ContextMenu") {
      const browser = this.browsingContext?.top?.embedderElement;
      if (browser) {
        const d = message.data || {};
        const topUrl = String(
          this.browsingContext?.top?.currentWindowGlobal?.documentURI?.spec || d.frameUrl || ""
        );
        Services.obs.notifyObservers(
          browser,
          "aether-context-menu",
          JSON.stringify({
            linkUrl: String(d.linkUrl || ""),
            mediaUrl: String(d.mediaUrl || ""),
            mediaType: String(d.mediaType || ""),
            selectionText: String(d.selectionText || ""),
            isEditable: Boolean(d.isEditable),
            pageUrl: topUrl,
            domReference: d.domReference || null,
          })
        );
      }
    }
    return null;
  }
}
