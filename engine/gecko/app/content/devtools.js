"use strict";

function getAetherHost() {
  return Cc["@aether-gecko/host;1"].getService(Ci.nsIAetherGeckoHost);
}

function sendEvent(aetherHost, payload) {
  aetherHost.sendEvent(JSON.stringify(payload));
}

function mapDomKey(key) {
  switch (key) {
    case "enter":
      return { key: "Enter", code: "Enter", keyCode: KeyboardEvent.DOM_VK_RETURN };
    case "backspace":
      return { key: "Backspace", code: "Backspace", keyCode: KeyboardEvent.DOM_VK_BACK_SPACE };
    case "tab":
      return { key: "Tab", code: "Tab", keyCode: KeyboardEvent.DOM_VK_TAB };
    case "escape":
      return { key: "Escape", code: "Escape", keyCode: KeyboardEvent.DOM_VK_ESCAPE };
    case "left":
      return { key: "ArrowLeft", code: "ArrowLeft", keyCode: KeyboardEvent.DOM_VK_LEFT };
    case "right":
      return { key: "ArrowRight", code: "ArrowRight", keyCode: KeyboardEvent.DOM_VK_RIGHT };
    case "up":
      return { key: "ArrowUp", code: "ArrowUp", keyCode: KeyboardEvent.DOM_VK_UP };
    case "down":
      return { key: "ArrowDown", code: "ArrowDown", keyCode: KeyboardEvent.DOM_VK_DOWN };
    case "delete":
      return { key: "Delete", code: "Delete", keyCode: KeyboardEvent.DOM_VK_DELETE };
    case "home":
      return { key: "Home", code: "Home", keyCode: KeyboardEvent.DOM_VK_HOME };
    case "end":
      return { key: "End", code: "End", keyCode: KeyboardEvent.DOM_VK_END };
    case "pageup":
      return { key: "PageUp", code: "PageUp", keyCode: KeyboardEvent.DOM_VK_PAGE_UP };
    case "pagedown":
      return { key: "PageDown", code: "PageDown", keyCode: KeyboardEvent.DOM_VK_PAGE_DOWN };
    case "space":
      return { key: " ", code: "Space", keyCode: KeyboardEvent.DOM_VK_SPACE };
    default: {
      if (key && /^F\d{1,2}$/i.test(key)) {
        const num = parseInt(key.slice(1), 10);
        const fCode =
          KeyboardEvent[`DOM_VK_F${num}`] ||
          (num >= 1 && num <= 24 ? 111 + num : 0);
        const up = `F${num}`;
        return { key: up, code: up, keyCode: fCode };
      }
      if (key && key.length === 1) {
        const upper = key.toUpperCase();
        const codeChar = upper.charCodeAt(0);
        if (codeChar >= 65 && codeChar <= 90) {
          return { key, code: `Key${upper}`, keyCode: codeChar };
        }
        if (codeChar >= 48 && codeChar <= 57) {
          return { key, code: `Digit${upper}`, keyCode: codeChar };
        }
        const punct = {
          "-": ["Minus", 189],
          "_": ["Minus", 189],
          "=": ["Equal", 187],
          "+": ["Equal", 187],
          "[": ["BracketLeft", 219],
          "{": ["BracketLeft", 219],
          "]": ["BracketRight", 221],
          "}": ["BracketRight", 221],
          ";": ["Semicolon", 186],
          ":": ["Semicolon", 186],
          "'": ["Quote", 222],
          "\"": ["Quote", 222],
          ",": ["Comma", 188],
          "<": ["Comma", 188],
          ".": ["Period", 190],
          ">": ["Period", 190],
          "/": ["Slash", 191],
          "?": ["Slash", 191],
          "\\": ["Backslash", 220],
          "|": ["Backslash", 220],
          "`": ["Backquote", 192],
          "~": ["Backquote", 192],
        }[key];
        if (punct) {
          return { key, code: punct[0], keyCode: punct[1] };
        }
      }
      return { key, code: "", keyCode: 0 };
    }
  }
}

function parseInitArgs() {
  try {
    if (window.arguments && window.arguments.length > 0) {
      const raw =
        typeof window.arguments[0] === "string"
          ? window.arguments[0]
          : window.arguments[0].QueryInterface(Ci.nsISupportsString).data;
      return JSON.parse(raw);
    }
  } catch (e) {}
  return {};
}

window.addEventListener(
  "DOMContentLoaded",
  () => {
    const init = parseInitArgs();
    const sessionId = String(init.session_id || "");
    const toolboxUrl = String(init.toolbox_url || "");
    const width = Math.max(240, Number(init.width) || 900);
    const height = Math.max(180, Number(init.height) || 320);
    const aetherHost = getAetherHost();
    const hostWin = Services.wm.getMostRecentWindow("aether:gecko-host");

    const themeBg = init.dark_mode === false ? "#f8fafc" : "#141821";
    document.documentElement.style.background = themeBg;

    // Load about:devtools-toolbox inside an XHTML <iframe> so contentWindow.browsingContext.embedderElement
    // resolves cleanly to an Element with .style (preventing toolbox-host-manager.js setMinWidthWithZoom
    // TypeError: this.host.frame.style is undefined).
    const browser = document.createElementNS("http://www.w3.org/1999/xhtml", "iframe");
    browser.setAttribute("id", "aether-devtools-frame");
    browser.style.cssText =
      `display:block;flex:1 1 auto;width:100%;height:100%;border:0;margin:0;padding:0;background:${themeBg};`;
    document.documentElement.appendChild(browser);

    const openExternalTab = (url, opts) => {
      try {
        if (url && hostWin && hostWin.createAdoptedPopupBrowser) {
          Services.obs.notifyObservers(
            {
              wrappedJSObject: {
                url: String(url),
                active: opts?.inBackground !== true,
                private_mode: false,
                user_context_id: Number(opts?.userContextId) || 0,
              },
            },
            "aether-extension-open-url"
          );
        }
      } catch (e) {}
      return null;
    };

    const noop = () => {};
    const tabStub = {
      closing: false,
      linkedBrowser: browser,
      documentGlobal: window,
      ownerGlobal: window,
      ownerDocument: document,
      addEventListener: noop,
      removeEventListener: noop,
      get label() {
        return String(browser.contentDocument?.title || "Developer Tools");
      },
    };
    window.gBrowser = {
      browsers: [browser],
      tabs: [tabStub],
      selectedBrowser: browser,
      selectedTab: tabStub,
      set selectedTab(_v) {},
      tabContainer: {
        childNodes: [tabStub],
        selectedIndex: 0,
        addEventListener: noop,
        removeEventListener: noop,
      },
      getTabForBrowser(b) {
        return b === browser ? tabStub : null;
      },
      getBrowserForTab(t) {
        return t === tabStub ? browser : null;
      },
      getBrowserContainer() {
        return document.documentElement;
      },
      addTab: openExternalTab,
      addTrustedTab: openExternalTab,
      loadOneTab: openExternalTab,
      removeTab: noop,
    };

    const consoleListener = {
      observe(msg) {
        try {
          if (!msg) {
            return;
          }
          const scriptErr = msg instanceof Ci.nsIScriptError ? msg : null;
          if (scriptErr) {
            if ((scriptErr.flags & Ci.nsIScriptError.errorFlag) === 0) {
              return;
            }
            const src = String(scriptErr.sourceName || "");
            if (
              src.includes("devtools") ||
              src.includes("aetherhost") ||
              src.includes("toolbox")
            ) {
              sendEvent(aetherHost, {
                event: "engine_error",
                message: `DevTools console error (${src}:${scriptErr.lineNumber}): ${scriptErr.errorMessage}`,
              });
            }
          } else {
            const rawMsg = String(msg.message || "");
            if (
              rawMsg.toLowerCase().includes("devtools") ||
              rawMsg.toLowerCase().includes("toolbox") ||
              rawMsg.toLowerCase().includes("content security policy")
            ) {
              sendEvent(aetherHost, {
                event: "engine_error",
                message: `DevTools runtime message: ${rawMsg}`,
              });
            }
          }
        } catch (e) {}
      },
    };
    try {
      Services.console.registerListener(consoleListener);
    } catch (e) {}

    window.resizeTo(width, height);
    const shmInfoJson = aetherHost.attachWindow(sessionId, window, width, height);
    const shmInfo = JSON.parse(shmInfoJson);
    sendEvent(aetherHost, {
      event: "session_created",
      session_id: sessionId,
      shm_name: shmInfo.shm_name,
      shm_bytes: shmInfo.shm_bytes,
      width,
      height,
    });

    const tip = Cc["@mozilla.org/text-input-processor;1"].createInstance(
      Ci.nsITextInputProcessor
    );

    let lastTitle = "";
    let lastError = "";
    let loadedReported = false;
    let shuttingDownByHost = false;
    let closeHooked = false;
    let cachedToolbox = null;
    let pollHandle = null;

    const reportToolboxError = (doc) => {
      try {
        const errMount = doc?.getElementById("toolbox-error-mount");
        let errText = errMount ? String(errMount.textContent || "").trim() : "";
        if (!errText && doc?.querySelector?.(".devtools-error-page")) {
          errText = String(doc.querySelector(".devtools-error-page")?.textContent || "")
            .replace(/\s+/g, " ")
            .trim()
            .slice(0, 600);
        }
        if (errText && errText !== lastError) {
          lastError = errText;
          sendEvent(aetherHost, {
            event: "engine_error",
            message: `DevTools target error: ${errText}`,
          });
        }
        return errText;
      } catch (e) {
        return "";
      }
    };

    const tryFindToolbox = () => {
      if (cachedToolbox && !cachedToolbox._destroyed) {
        return cachedToolbox;
      }
      cachedToolbox = null;
      try {
        const { gDevTools } = ChromeUtils.importESModule(
          "resource://devtools/shared/loader/Loader.sys.mjs"
        ).require("devtools/client/framework/devtools");
        const toolboxes = Array.from(
          (typeof gDevTools.getToolboxes === "function" ? gDevTools.getToolboxes() : null) ||
            gDevTools._toolboxes?.values?.() ||
            []
        );
        const bid = init.browser_id;
        const mine = toolboxes.find(
          (tb) =>
            tb?.win === browser.contentWindow ||
            tb?.doc === browser.contentDocument ||
            (bid != null &&
              String(tb?.doc?.location?.href || tb?.win?.location?.href || "").includes(
                `id=${bid}`
              ))
        );
        if (mine) {
          cachedToolbox = mine;
          if (!closeHooked) {
            closeHooked = true;
            mine.once("destroy", () => {
              if (!shuttingDownByHost) {
                sendEvent(aetherHost, {
                  event: "devtools_closed",
                  session_id: sessionId,
                });
              }
            });
          }
        }
      } catch (e) {}
      return cachedToolbox;
    };

    pollHandle = window.setInterval(() => {
      try {
        tryFindToolbox();
        const doc = browser.contentDocument;
        if (!doc) {
          return;
        }
        const errText = reportToolboxError(doc);
        const title = String(doc.title || "").trim();
        if (title && title !== lastTitle) {
          lastTitle = title;
          sendEvent(aetherHost, {
            event: "title_changed",
            session_id: sessionId,
            title,
          });
        }
        if (!loadedReported) {
          const toolbarMount = doc.getElementById("toolbox-toolbar-mount");
          const panelFrames = Array.from(
            doc.querySelectorAll(
              ".toolbox-panel-iframe, iframe[id^='toolbox-panel-iframe-'], browser.toolbox-panel-iframe"
            )
          );
          const hasPanelReady = panelFrames.some((frame) => {
            try {
              return (
                frame.contentDocument?.readyState === "complete" &&
                (frame.contentDocument?.body?.childElementCount || 0) > 0
              );
            } catch (e) {
              return false;
            }
          });
          if (errText || (toolbarMount?.childElementCount > 0 && hasPanelReady)) {
            loadedReported = true;
            sendEvent(aetherHost, {
              event: "loading_changed",
              session_id: sessionId,
              is_loading: false,
            });
          }
        }
        // Once initialized and destroy hook is wired, stop polling DOM so editing/typing stays 100% responsive.
        if (loadedReported && closeHooked && pollHandle) {
          window.clearInterval(pollHandle);
          pollHandle = null;
          try {
            const errMount = doc.getElementById("toolbox-error-mount");
            if (errMount && typeof MutationObserver === "function") {
              new MutationObserver(() => reportToolboxError(doc)).observe(errMount, {
                childList: true,
                subtree: true,
                characterData: true,
              });
            }
          } catch (e) {}
        }
      } catch (e) {}
    }, 120);

    const ctrl = {
      getDevToolsState() {
        const doc = browser.contentDocument;
        const errText = String(doc?.getElementById("toolbox-error-mount")?.textContent || "").trim();
        const toolbarCount = doc?.getElementById("toolbox-toolbar-mount")?.childElementCount || 0;
        const frames = Array.from(
          doc?.querySelectorAll(".toolbox-panel-iframe, iframe[id^='toolbox-panel-iframe-']") || []
        );
        const panels = frames.map((f) => {
          let bodyTextLen = 0;
          let markupNodes = 0;
          let consoleMsgs = 0;
          try {
            const pdoc = f.contentDocument;
            bodyTextLen = String(pdoc?.body?.textContent || "").trim().length;
            markupNodes =
              pdoc?.querySelectorAll("iframe.markupview, #markup-box, .child, .tag-line")?.length || 0;
            const nested = Array.from(pdoc?.querySelectorAll("iframe") || []);
            for (const nf of nested) {
              try {
                markupNodes +=
                  nf.contentDocument?.querySelectorAll(".child, .tag-line, .tag-state")?.length || 0;
              } catch (e) {}
            }
            consoleMsgs =
              pdoc?.querySelectorAll(".webconsole-output, .devtools-input, #toolbox-panel-webconsole")?.length || 0;
          } catch (e) {}
          return {
            id: String(f.id || ""),
            visible: f.style.visibility !== "hidden",
            bodyTextLen,
            markupNodes,
            consoleMsgs,
          };
        });
        return {
          title: String(doc?.title || ""),
          errText,
          toolbarCount,
          panels,
        };
      },
      handleCommand(subCmd) {
        switch (subCmd.cmd) {
          case "resize": {
            const nw = Math.max(120, subCmd.width || width);
            const nh = Math.max(120, subCmd.height || height);
            try {
              window.resizeTo(nw, nh);
              aetherHost.resizeSession(sessionId, nw, nh);
            } catch (e) {}
            break;
          }
          case "select_tool": {
            const tb = tryFindToolbox();
            const wanted = String(subCmd.tool_id || "inspector");
            if (tb?.selectTool && tb.isReady) {
              try {
                Promise.resolve(tb.selectTool(wanted, "aether_command")).catch(() => {});
                return true;
              } catch (e) {}
            }
            return false;
          }
          case "set_active":
          case "set_focus":
            if (subCmd.active || subCmd.focused) {
              try {
                if (Services.focus.activeWindow !== window) {
                  window.focus();
                }
                const fw = Services.focus.focusedWindow;
                const insideDevTools =
                  fw && (fw === browser.contentWindow || fw.top === browser.contentWindow);
                if (!insideDevTools) {
                  browser.focus();
                }
              } catch (e) {}
            }
            break;
          case "mouse_move":
            aetherHost.dispatchMouse(sessionId, 0, subCmd.x, subCmd.y, 0, subCmd.modifiers || 0);
            break;
          case "mouse_button": {
            const btn = subCmd.button === "Right" ? 2 : subCmd.button === "Middle" ? 1 : 0;
            const kind = subCmd.action === "Down" ? 1 : 2;
            if (subCmd.action === "Down") {
              try {
                if (Services.focus.activeWindow !== window) {
                  window.focus();
                }
                const fw = Services.focus.focusedWindow;
                const insideDevTools =
                  fw && (fw === browser.contentWindow || fw.top === browser.contentWindow);
                if (!insideDevTools) {
                  browser.focus();
                }
              } catch (e) {}
            }
            aetherHost.dispatchMouse(sessionId, kind, subCmd.x, subCmd.y, btn, subCmd.modifiers || 0);
            break;
          }
          case "mouse_wheel":
            aetherHost.dispatchWheel(
              sessionId,
              subCmd.x,
              subCmd.y,
              subCmd.delta_x,
              subCmd.delta_y,
              subCmd.modifiers || 0
            );
            break;
          case "key_event": {
            try {
              if (tip.beginInputTransactionForTests(window)) {
                const mapped = mapDomKey(String(subCmd.key || ""));
                const ev = new window.KeyboardEvent("", {
                  key: mapped.key,
                  code: mapped.code || String(subCmd.code || ""),
                  keyCode: mapped.keyCode || Number(subCmd.key_code || 0),
                  shiftKey: !!(subCmd.modifiers & 1),
                  ctrlKey: !!(subCmd.modifiers & 2),
                  altKey: !!(subCmd.modifiers & 4),
                  metaKey: !!(subCmd.modifiers & 8),
                });
                if (subCmd.action === "Down") {
                  tip.keydown(ev);
                } else {
                  tip.keyup(ev);
                }
              }
            } catch (e) {}
            break;
          }
          case "text_input": {
            try {
              if (subCmd.text && tip.beginInputTransactionForTests(window)) {
                tip.commitCompositionWith(subCmd.text);
              }
            } catch (e) {}
            break;
          }
          case "paste_text": {
            try {
              const fwin = Services.focus.focusedWindow || browser.contentWindow;
              let done = false;
              try {
                if (fwin?.docShell?.isCommandEnabled("cmd_paste")) {
                  fwin.docShell.doCommand("cmd_paste");
                  done = true;
                }
              } catch (e) {}
              if (!done && subCmd.text && tip.beginInputTransactionForTests(window)) {
                tip.commitCompositionWith(subCmd.text);
              }
            } catch (e) {}
            break;
          }
          case "clipboard_action": {
            try {
              const cmdMap = {
                copy: "cmd_copy",
                cut: "cmd_cut",
                paste: "cmd_paste",
                select_all: "cmd_selectAll",
              };
              const target = cmdMap[subCmd.action];
              const fwin = Services.focus.focusedWindow || browser.contentWindow;
              if (target && fwin) {
                if (target === "cmd_selectAll") {
                  let activeEl = Services.focus.focusedElement;
                  while (activeEl?.shadowRoot?.activeElement) {
                    activeEl = activeEl.shadowRoot.activeElement;
                  }
                  if (activeEl && typeof activeEl.select === "function") {
                    activeEl.select();
                    break;
                  }
                }
                if (fwin.docShell) {
                  fwin.docShell.doCommand(target);
                } else if (target === "cmd_selectAll") {
                  const activeEl = Services.focus.focusedElement;
                  if (activeEl && typeof activeEl.select === "function") {
                    activeEl.select();
                  }
                }
              }
            } catch (e) {}
            break;
          }
        }
      },
      destroy() {
        shuttingDownByHost = true;
        try {
          Services.console.unregisterListener(consoleListener);
        } catch (e) {}
        try {
          if (pollHandle) {
            window.clearInterval(pollHandle);
            pollHandle = null;
          }
        } catch (e) {}
        try {
          aetherHost.detachSession(sessionId);
        } catch (e) {}
        try {
          browser.remove();
        } catch (e) {}
      },
    };

    if (hostWin && hostWin.registerSessionController) {
      hostWin.registerSessionController(sessionId, ctrl);
    }

    if (toolboxUrl) {
      browser.src = toolboxUrl;
      browser.setAttribute("src", toolboxUrl);
    }
  },
  { once: true }
);
