/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */

export class AetherPageInfoChild extends JSWindowActorChild {
  #sentUrl = "";
  #lastCursor = "";
  #lastCursorMs = 0;

  handleEvent(event) {
    if (event.type === "mousemove") {
      const now = event.timeStamp || Date.now();
      if (now - this.#lastCursorMs < 32) {
        return;
      }
      this.#lastCursorMs = now;
      this.#reportCursor(event.target);
      return;
    }
    if (event.type === "mouseleave") {
      if (this.#lastCursor !== "default") {
        this.#lastCursor = "default";
        this.sendAsyncMessage("Aether:Cursor", "default");
      }
      return;
    }
    if (event.type === "contextmenu") {
      if (!event.defaultPrevented || event.shiftKey) {
        try {
          event.preventDefault();
        } catch (e) {}
        this.#reportContextMenu(event.composedTarget || event.target);
      }
      return;
    }
    if (
      event.type === "DOMLinkAdded" ||
      event.type === "DOMLinkChanged" ||
      event.type === "DOMContentLoaded" ||
      event.type === "pageshow"
    ) {
      this.#reportIcon();
    }
  }

  receiveMessage(message) {
    if (message.name === "Aether:DoCommand") {
      try {
        const docShell = this.browsingContext?.docShell;
        if (docShell) {
          docShell.doCommand(String(message.data || ""));
        }
      } catch (e) {}
    }
    return null;
  }

  #reportContextMenu(target) {
    try {
      const doc = this.document;
      if (!doc || !doc.location) {
        return;
      }
      const el = target?.nodeType === 1 ? target : target?.parentElement;
      const linkEl = el?.closest?.("a[href]");
      const imgEl = el?.closest?.("img");
      const mediaEl = el?.closest?.("video, audio");
      const editEl = el?.closest?.(
        'input:not([type="checkbox"]):not([type="radio"]):not([type="button"]):not([type="submit"]):not([type="range"]), textarea, [contenteditable="true"], [contenteditable=""]'
      );
      const sel = String(doc.defaultView?.getSelection?.()?.toString?.() || "").trim();
      const mediaUrl =
        String(imgEl?.currentSrc || imgEl?.src || mediaEl?.currentSrc || mediaEl?.src || "");
      const mediaType = imgEl ? "image" : mediaEl ? mediaEl.localName || "media" : "";
      this.sendAsyncMessage("Aether:ContextMenu", {
        linkUrl: String(linkEl?.href || ""),
        mediaUrl,
        mediaType,
        selectionText: sel.slice(0, 600),
        isEditable: Boolean(editEl),
        frameUrl: String(doc.location.href || ""),
      });
    } catch (e) {}
  }

  #reportCursor(target) {
    try {
      const el = target?.nodeType === 1 ? target : target?.parentElement;
      if (!el) {
        return;
      }
      const win = el.ownerGlobal;
      let cursor = win ? String(win.getComputedStyle(el).cursor || "auto") : "auto";
      if (cursor === "auto") {
        if (
          el.closest(
            'a[href], button:not(:disabled), summary, [role="button"], select:not(:disabled), label[for], input[type="checkbox"]:not(:disabled), input[type="radio"]:not(:disabled), input[type="submit"]:not(:disabled), input[type="button"]:not(:disabled)'
          )
        ) {
          cursor = "pointer";
        } else if (
          el.closest(
            'input:not([type="checkbox"]):not([type="radio"]):not([type="button"]):not([type="submit"]):not([type="range"]), textarea, [contenteditable="true"]'
          )
        ) {
          cursor = "text";
        } else {
          cursor = "default";
        }
      }
      if (cursor !== this.#lastCursor) {
        this.#lastCursor = cursor;
        this.sendAsyncMessage("Aether:Cursor", cursor);
      }
    } catch (e) {}
  }

  #reportIcon() {
    try {
      if (!this.browsingContext || this.browsingContext.parent) {
        return;
      }
      const doc = this.document;
      if (!doc || !doc.location) {
        return;
      }
      const proto = doc.location.protocol;
      if (proto !== "http:" && proto !== "https:") {
        return;
      }
      let iconHref = "";
      const links = doc.querySelectorAll(
        'link[rel~="icon"], link[rel="shortcut icon"], link[rel="apple-touch-icon"]'
      );
      for (const link of links) {
        if (link.href) {
          iconHref = link.href;
          break;
        }
      }
      if (!iconHref && doc.location.origin && doc.location.origin !== "null") {
        iconHref = `${doc.location.origin}/favicon.ico`;
      }
      if (iconHref && iconHref !== this.#sentUrl) {
        this.#sentUrl = iconHref;
        this.sendAsyncMessage("Aether:IconUrl", iconHref);
      }
    } catch (e) {}
  }
}
