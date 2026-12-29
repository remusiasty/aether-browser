"use strict";

function getAetherHost() {
  return Cc["@aether-gecko/host;1"].getService(Ci.nsIAetherGeckoHost);
}

function sendEvent(aetherHost, payload) {
  aetherHost.sendEvent(JSON.stringify(payload));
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
    const pollHandle = window.setInterval(() => {
      try {
        const doc = browser.contentDocument;
        if (!doc) {
          return;
        }
        const errMount = doc.getElementById("toolbox-error-mount");
        let errText = errMount ? String(errMount.textContent || "").trim() : "";
        const docText = String(doc.documentElement?.textContent || "").trim();
        if (
          !errText &&
          (docText.includes("The Web Developer Tools panel has crashed") ||
            docText.includes("NS_ERROR_") ||
            doc.querySelector(".devtools-error-page"))
        ) {
          errText = docText.replace(/\s+/g, " ").slice(0, 600);
        }
        if (errText && errText !== lastError) {
          lastError = errText;
          sendEvent(aetherHost, {
            event: "engine_error",
            message: `DevTools target error: ${errText}`,
          });
        }
        const title = String(doc.title || "").trim();
        if (title && title !== lastTitle) {
          lastTitle = title;
          sendEvent(aetherHost, {
            event: "title_changed",
            session_id: sessionId,
            title,
          });
        }
        const toolbarMount = doc.getElementById("toolbox-toolbar-mount");
        const deck = doc.getElementById("toolbox-deck");
        const panelFrames = Array.from(
          doc.querySelectorAll(".toolbox-panel-iframe, iframe[id^='toolbox-panel-iframe-'], browser.toolbox-panel-iframe")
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
        if (!loadedReported && (errText || (toolbarMount?.childElementCount > 0 && hasPanelReady))) {
          loadedReported = true;
          sendEvent(aetherHost, {
            event: "loading_changed",
            session_id: sessionId,
            is_loading: false,
          });
        } else if (!loadedReported && doc.readyState === "complete" && toolbarMount && deck && errText) {
          sendEvent(aetherHost, {
            event: "loading_changed",
            session_id: sessionId,
            is_loading: false,
          });
        }
      } catch (e) {}
    }, 60);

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
          case "set_active":
          case "set_focus":
            if (subCmd.active || subCmd.focused) {
              try {
                window.focus();
                browser.focus();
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
                window.focus();
                browser.focus();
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
                const ev = new window.KeyboardEvent("", {
                  key: String(subCmd.key || ""),
                  code: String(subCmd.code || ""),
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
        }
      },
      destroy() {
        try {
          Services.console.unregisterListener(consoleListener);
        } catch (e) {}
        try {
          window.clearInterval(pollHandle);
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
