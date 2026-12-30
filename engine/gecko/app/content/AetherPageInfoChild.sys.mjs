/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */

const { ContentDOMReference } = ChromeUtils.importESModule(
  "resource://gre/modules/ContentDOMReference.sys.mjs"
);

export class AetherPageInfoChild extends JSWindowActorChild {
  #sentKey = "";
  #iconObserver = null;
  #lastCursor = "";
  #lastHoverUrl = "";
  #lastCursorMs = 0;
  #cursorTrailingTimer = null;
  #pendingCursorTarget = null;
  #cursorIdleScheduled = false;
  #lastContextDomRef = null;

  handleEvent(event) {
    if (event.type === "mousemove") {
      this.#pendingCursorTarget = event.composedTarget || event.target;
      const doc = this.document;
      const win = doc?.defaultView;
      const now = Date.now();
      if (now - this.#lastCursorMs >= 16) {
        if (this.#cursorTrailingTimer && win) {
          win.clearTimeout(this.#cursorTrailingTimer);
          this.#cursorTrailingTimer = null;
        }
        this.#lastCursorMs = now;
        if (!this.#cursorIdleScheduled) {
          this.#cursorIdleScheduled = true;
          ChromeUtils.idleDispatch(() => {
            this.#cursorIdleScheduled = false;
            const target = this.#pendingCursorTarget;
            if (target) {
              this.#reportCursor(target);
            }
          });
        }
      } else if (win && !this.#cursorTrailingTimer) {
        this.#cursorTrailingTimer = win.setTimeout(() => {
          this.#cursorTrailingTimer = null;
          this.#lastCursorMs = Date.now();
          const target = this.#pendingCursorTarget;
          if (target) {
            this.#reportCursor(target);
          }
        }, 20);
      }
      return;
    }
    if (event.type === "mouseout") {
      this.#lastCursor = "";
      return;
    }
    if (event.type === "mouseleave") {
      this.#pendingCursorTarget = null;
      if (this.#cursorTrailingTimer && this.document?.defaultView) {
        this.document.defaultView.clearTimeout(this.#cursorTrailingTimer);
        this.#cursorTrailingTimer = null;
      }
      if (this.#lastCursor !== "default") {
        this.#lastCursor = "default";
        this.sendAsyncMessage("Aether:Cursor", "default");
      }
      if (this.#lastHoverUrl !== "") {
        this.#lastHoverUrl = "";
        this.sendAsyncMessage("Aether:HoverUrl", "");
      }
      return;
    }
    if (
      (event.type === "click" && event.button === 0 && (event.ctrlKey || event.metaKey)) ||
      (event.type === "auxclick" && event.button === 1)
    ) {
      if (event.defaultPrevented) {
        return;
      }
      const rawTarget = event.composedTarget || event.target;
      const link = this.#closestComposed(rawTarget, "a[href], area[href]");
      if (!link?.href) {
        return;
      }
      try {
        const parsed = new URL(link.href, this.document?.baseURI || undefined);
        if (
          parsed.protocol !== "http:" &&
          parsed.protocol !== "https:" &&
          parsed.protocol !== "file:"
        ) {
          return;
        }
        event.preventDefault();
        event.stopPropagation();
        this.sendAsyncMessage("Aether:OpenLinkNewTab", {
          url: parsed.href,
          active: Boolean(event.shiftKey),
        });
      } catch (_e) {}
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
      event.type === "pageshow" ||
      event.type === "load"
    ) {
      this.#ensureIconObserver();
      this.#reportIcon();
    }
  }

  #ensureIconObserver() {
    try {
      if (this.#iconObserver || this.browsingContext?.parent) {
        return;
      }
      const doc = this.document;
      const root = doc?.head || doc?.documentElement;
      const MO = doc?.defaultView?.MutationObserver;
      if (!root || !MO) {
        return;
      }
      this.#iconObserver = new MO(() => this.#reportIcon());
      this.#iconObserver.observe(root, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ["href", "rel"],
      });
    } catch (e) {}
  }

  receiveMessage(message) {
    if (message.name === "Aether:DoCommand") {
      const cmdName = String(message.data || "");
      try {
        if (cmdName === "cmd_selectAll") {
          let active = this.document?.activeElement || null;
          while (active?.shadowRoot?.activeElement) {
            active = active.shadowRoot.activeElement;
          }
          if (active && typeof active.select === "function") {
            active.select();
            try {
              if (typeof active.value === "string" && typeof active.setSelectionRange === "function") {
                active.setSelectionRange(0, active.value.length);
              }
            } catch (_e) {}
            return null;
          }
          if (active?.isContentEditable) {
            const win = this.document?.defaultView;
            const sel = win?.getSelection?.();
            if (sel && this.document?.createRange) {
              const range = this.document.createRange();
              range.selectNodeContents(active);
              sel.removeAllRanges();
              sel.addRange(range);
              return null;
            }
          }
        }
        const docShell = this.browsingContext?.docShell;
        if (docShell) {
          docShell.doCommand(cmdName);
        }
        if (cmdName === "cmd_selectAll") {
          try {
            this.document?.execCommand?.("selectAll", false, null);
          } catch (_e) {}
        }
      } catch (e) {}
    } else if (message.name === "Aether:RequestIcon") {
      this.#sentKey = "";
      this.#ensureIconObserver();
      this.#reportIcon();
    } else if (message.name === "Aether:GetInspectTarget") {
      return this.#lastContextDomRef || null;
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
      try {
        this.#lastContextDomRef = el ? ContentDOMReference.get(el) : null;
      } catch (e) {
        this.#lastContextDomRef = null;
      }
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
        domReference: this.#lastContextDomRef || null,
      });
    } catch (e) {}
  }

  #closestComposed(target, selector) {
    let cur = target?.nodeType === 1 ? target : target?.parentElement;
    while (cur) {
      if (typeof cur.closest === "function") {
        const match = cur.closest(selector);
        if (match) {
          return match;
        }
      }
      const root = cur.getRootNode?.();
      cur = root && root.host ? root.host : null;
    }
    return null;
  }

  #reportCursor(target) {
    try {
      const el = target?.nodeType === 1 ? target : target?.parentElement;
      if (!el) {
        if (this.#lastHoverUrl !== "") {
          this.#lastHoverUrl = "";
          this.sendAsyncMessage("Aether:HoverUrl", "");
        }
        return;
      }
      const linkEl = this.#closestComposed(el, "a[href], area[href]");
      const hoverUrl = String(linkEl?.href || "");
      if (hoverUrl !== this.#lastHoverUrl) {
        this.#lastHoverUrl = hoverUrl;
        this.sendAsyncMessage("Aether:HoverUrl", hoverUrl);
      }
      const win = el.ownerGlobal;
      let cursor = win ? String(win.getComputedStyle(el).cursor || "auto") : "auto";
      if (cursor === "auto") {
        if (
          this.#closestComposed(
            el,
            'a[href], area[href], button:not(:disabled), summary, [role="button"], [role="link"], [role="tab"], [role="menuitem"], select:not(:disabled), label[for], input[type="checkbox"]:not(:disabled), input[type="radio"]:not(:disabled), input[type="submit"]:not(:disabled), input[type="button"]:not(:disabled)'
          )
        ) {
          cursor = "pointer";
        } else if (
          this.#closestComposed(
            el,
            'input:not([type="checkbox"]):not([type="radio"]):not([type="button"]):not([type="submit"]):not([type="range"]), textarea, [contenteditable="true"], [contenteditable=""]'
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
      const urls = [];
      const pushUnique = (u) => {
        if (u && typeof u === "string" && !urls.includes(u)) {
          urls.push(u);
        }
      };
      const links = Array.from(
        doc.querySelectorAll(
          'link[rel~="icon" i], link[rel~="shortcut" i][rel~="icon" i], link[rel~="apple-touch-icon" i]'
        )
      );
      // Prefer PNG/ICO before SVG/touch icons, while still keeping SVG fallback for modern sites like GitHub.
      links.sort((a, b) => {
        const score = (el) => {
          const href = String(el.href || "").toLowerCase();
          const rel = String(el.rel || "").toLowerCase();
          if (rel.includes("apple-touch-icon")) return 3;
          if (href.includes(".svg") || String(el.type || "").includes("svg")) return 2;
          return 0;
        };
        return score(a) - score(b);
      });
      for (const link of links) {
        if (link.href) {
          pushUnique(link.href);
        }
      }
      if (doc.location.origin && doc.location.origin !== "null") {
        pushUnique(`${doc.location.origin}/favicon.ico`);
      }
      const key = urls.join("|");
      if (urls.length > 0 && key !== this.#sentKey) {
        this.#sentKey = key;
        this.sendAsyncMessage("Aether:IconUrl", JSON.stringify(urls));
      }
    } catch (e) {}
  }
}
