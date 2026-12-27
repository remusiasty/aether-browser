"use strict";

function isBlankOrSystem(url) {
  return !url || url === "about:blank";
}

function sendEvent(aetherHost, obj) {
  aetherHost.sendEvent(JSON.stringify(obj));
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
      if (key && key.length === 1) {
        const upper = key.toUpperCase();
        const codeChar = upper.charCodeAt(0);
        if (codeChar >= 65 && codeChar <= 90) {
          return { key, code: `Key${upper}`, keyCode: codeChar };
        }
        if (codeChar >= 48 && codeChar <= 57) {
          return { key, code: `Digit${upper}`, keyCode: codeChar };
        }
      }
      return { key, code: "", keyCode: 0 };
    }
  }
}

window.addEventListener(
  "DOMContentLoaded",
  () => {
    const rawArg =
      typeof window.arguments[0] === "string"
        ? window.arguments[0]
        : window.arguments[0].QueryInterface(Ci.nsISupportsString).data;
    const init = JSON.parse(rawArg);
    const sessionId = init.session_id;
    const width = Math.max(1, init.width || 1024);
    const height = Math.max(1, init.height || 720);

    const aetherHost = Cc["@aether-gecko/host;1"].getService(Ci.nsIAetherGeckoHost);

    const browser = document.createXULElement("browser");
    browser.permanentKey = new (Cu.getGlobalForObject(Services).Object)();
    browser.setAttribute("nodefaultsrc", "true");
    browser.setAttribute("type", "content");
    browser.setAttribute("primary", "true");
    browser.setAttribute("flex", "1");

    let extParent = null;
    let extPolicy = null;
    let isRemoteExt = true;
    if (init.is_extension_popup && init.extension_id) {
      browser.setAttribute("disableglobalhistory", "true");
      browser.setAttribute("messagemanagergroup", "webext-browsers");
      browser.setAttribute("webextension-view-type", "popup");
      browser.setAttribute("constrainpopups", "false");
      try {
        const { ExtensionParent } = ChromeUtils.importESModule(
          "resource://gre/modules/ExtensionParent.sys.mjs"
        );
        extParent = ExtensionParent;
        extPolicy = WebExtensionPolicy.getByID(String(init.extension_id));
        if (extPolicy) {
          browser.setAttribute(
            "initialBrowsingContextGroupId",
            String(extPolicy.browsingContextGroupId)
          );
          if (extPolicy.extension?.remote) {
            isRemoteExt = true;
            browser.setAttribute("remote", "true");
            browser.setAttribute("remoteType", extPolicy.extension.remoteType || "extension");
            browser.setAttribute("maychangeremoteness", "true");
          } else {
            isRemoteExt = false;
            browser.setAttribute("remote", "false");
          }
        } else {
          browser.setAttribute("remote", "true");
          browser.setAttribute("remoteType", "extension");
          browser.setAttribute("maychangeremoteness", "true");
        }
      } catch (e) {
        browser.setAttribute("remote", "true");
      }
    } else {
      browser.setAttribute("maychangeremoteness", "true");
      browser.setAttribute("remote", "true");
      if (init.user_context_id && init.user_context_id > 0) {
        browser.setAttribute("usercontextid", String(init.user_context_id));
      }
      browser.setAttribute("messagemanagergroup", "browsers");
    }

    let extPopupReadyPromise = null;
    if (init.is_extension_popup && isRemoteExt) {
      extPopupReadyPromise = new Promise((resolve) => {
        // Attach BEFORE `appendChild(browser)` so synchronous XULFrameLoaderCreated isn't missed.
        browser.addEventListener("XULFrameLoaderCreated", () => resolve(), {
          once: true,
        });
        setTimeout(resolve, 250);
      });
    }

    const themeBg = init.dark_mode === false ? "#f8fafc" : "#141821";
    document.documentElement.style.background = themeBg;
    browser.setAttribute("manualactiveness", "true");
    browser.style.width = "100%";
    browser.style.height = "100%";
    browser.style.border = "0";
    browser.style.backgroundColor = themeBg;
    document.documentElement.appendChild(browser);

    const initExtensionPopupBrowser = () => {
      try {
        if (extParent?.apiManager) {
          extParent.apiManager.emit("extension-browser-inserted", browser);
        }
        const mm = browser.messageManager;
        if (mm) {
          if (!browser._aetherExtResizeHooked) {
            browser._aetherExtResizeHooked = true;
            mm.addMessageListener("Extension:BrowserResized", (msg) => {
              const d = msg?.data;
              const rw = Math.max(220, Math.min(960, Math.round(Number(d?.width) || 0)));
              const rh = Math.max(140, Math.min(780, Math.round(Number(d?.height) || 0)));
              if (rw > 0 && rh > 0) {
                try {
                  window.resizeTo(rw, rh);
                  aetherHost.resizeSession(sessionId, rw, rh);
                } catch (e) {}
                sendEvent(aetherHost, {
                  event: "extension_popup_resized",
                  session_id: sessionId,
                  width: rw,
                  height: rh,
                });
              }
            });
          }
          mm.loadFrameScript(
            "chrome://extensions/content/ext-browser-content.js",
            false,
            true
          );
          mm.sendAsyncMessage("Extension:InitBrowser", {
            allowScriptsToClose: true,
            blockParser: false,
            fixedWidth: false,
            maxWidth: 960,
            maxHeight: 780,
            stylesheets: [],
          });
        }
      } catch (e) {
        dump("AETHER initExtensionPopupBrowser error: " + e + "\n");
      }
    };

    if (init.is_extension_popup) {
      browser.addEventListener("DidChangeBrowserRemoteness", initExtensionPopupBrowser);
      if (isRemoteExt && extPopupReadyPromise) {
        extPopupReadyPromise = extPopupReadyPromise.then(() => {
          initExtensionPopupBrowser();
        });
      } else {
        initExtensionPopupBrowser();
        extPopupReadyPromise = Promise.resolve();
      }
    }

    browser.preserveLayers(true);
    browser.docShellIsActive = true;

    window.browser = browser;
    window.isAetherExtensionPopup = Boolean(init.is_extension_popup);
    window.tab = {
      id: window.docShell.outerWindowID,
      window,
      ownerGlobal: window,
      documentGlobal: window,
      browser,
      sessionId,
      get linkedBrowser() {
        return browser;
      },
      get userContextId() {
        return Number(browser.getAttribute("usercontextid") || 0);
      },
    };
    if (!init.is_extension_popup) {
      Services.obs.notifyObservers(window, "aether-window-created");
      if (init.active !== false) {
        Services.obs.notifyObservers(window, "aether-window-active");
      }
    }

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

    const { NetUtil } = ChromeUtils.importESModule(
      "resource://gre/modules/NetUtil.sys.mjs"
    );

    let lastFaviconUrl = "";
    const pushFaviconPng = async (iconUrl) => {
      if (!iconUrl || iconUrl === lastFaviconUrl) {
        return;
      }
      lastFaviconUrl = iconUrl;
      try {
        const bytes = await new Promise((resolve, reject) => {
          NetUtil.asyncFetch(
            {
              uri: iconUrl,
              loadUsingSystemPrincipal: true,
            },
            (inputStream, status) => {
              if (!Components.isSuccessCode(status) || !inputStream) {
                reject(new Error("Favicon fetch status " + status));
                return;
              }
              try {
                const rawStr = NetUtil.readInputStreamToString(
                  inputStream,
                  Math.min(inputStream.available(), 512 * 1024)
                );
                const u8 = new Uint8Array(rawStr.length);
                for (let i = 0; i < rawStr.length; i++) {
                  u8[i] = rawStr.charCodeAt(i) & 0xff;
                }
                resolve(u8);
              } catch (err) {
                reject(err);
              } finally {
                try {
                  inputStream.close();
                } catch (e) {}
              }
            }
          );
        });
        if (!bytes || bytes.length === 0) {
          return;
        }
        const blob = new Blob([bytes]);
        const bitmap = await createImageBitmap(blob);
        const canvas = new OffscreenCanvas(32, 32);
        const ctx2d = canvas.getContext("2d");
        ctx2d.clearRect(0, 0, 32, 32);
        ctx2d.drawImage(bitmap, 0, 0, 32, 32);
        bitmap.close?.();
        const pngBlob = await canvas.convertToBlob({ type: "image/png" });
        const outBytes = new Uint8Array(await pngBlob.arrayBuffer());
        let bin = "";
        for (let i = 0; i < outBytes.length; i++) {
          bin += String.fromCharCode(outBytes[i]);
        }
        sendEvent(aetherHost, {
          event: "favicon_changed",
          session_id: sessionId,
          png_base64: btoa(bin),
        });
      } catch (e) {
        dump("AETHER pushFaviconPng error: " + e + "\n");
      }
    };

    const faviconObserver = {
      observe(subject, topic, data) {
        if (topic === "aether-favicon-url" && subject === browser && data) {
          pushFaviconPng(String(data));
        }
      },
    };
    const cursorObserver = {
      observe(subject, topic, data) {
        if (topic === "aether-cursor-changed" && subject === browser) {
          sendEvent(aetherHost, {
            event: "cursor_changed",
            session_id: sessionId,
            cursor: String(data || "default"),
          });
        }
      },
    };
    const contextMenuObserver = {
      observe(subject, topic, data) {
        if (topic === "aether-context-menu" && subject === browser) {
          try {
            const payload = JSON.parse(String(data || "{}"));
            sendEvent(aetherHost, {
              event: "context_menu_requested",
              session_id: sessionId,
              link_url: String(payload.linkUrl || ""),
              media_url: String(payload.mediaUrl || ""),
              media_type: String(payload.mediaType || ""),
              selection_text: String(payload.selectionText || ""),
              is_editable: Boolean(payload.isEditable),
              page_url: String(payload.pageUrl || browser.currentURI?.spec || ""),
            });
          } catch (e) {}
        }
      },
    };
    Services.obs.addObserver(faviconObserver, "aether-favicon-url");
    Services.obs.addObserver(cursorObserver, "aether-cursor-changed");
    Services.obs.addObserver(contextMenuObserver, "aether-context-menu");

    const formatTlsProtocol = (protoVal) => {
      switch (Number(protoVal)) {
        case 4:
          return "TLS 1.3";
        case 3:
          return "TLS 1.2";
        case 2:
          return "TLS 1.1";
        case 1:
          return "TLS 1.0";
        case 0:
          return "SSL 3.0";
        default:
          return "";
      }
    };

    const emitSecurityDetails = (url) => {
      try {
        if (!url || isBlankOrSystem(url)) {
          return;
        }
        let scheme = "";
        try {
          scheme = Services.io.newURI(url).scheme.toLowerCase();
        } catch (e) {}
        const sui = browser.securityUI;
        const state = sui ? sui.state : 0;
        const info = sui?.secInfo || null;
        const cert = info?.serverCert || null;
        const isBroken = !!(state & Ci.nsIWebProgressListener.STATE_IS_BROKEN);
        const isInsecureFlag = !!(state & Ci.nsIWebProgressListener.STATE_IS_INSECURE);
        const isSecure =
          !isBroken &&
          !isInsecureFlag &&
          !!(state & Ci.nsIWebProgressListener.STATE_IS_SECURE);
        const validNotAfterMs = Number(cert?.validity?.notAfter || 0) / 1000;
        sendEvent(aetherHost, {
          event: "security_info_changed",
          session_id: sessionId,
          url,
          is_https: scheme === "https",
          is_secure: isSecure,
          is_broken: isBroken,
          is_insecure: isInsecureFlag || scheme === "http",
          subject_cn: String(cert?.commonName || ""),
          issuer_org: String(cert?.issuerOrganization || ""),
          issuer_cn: String(cert?.issuerCommonName || ""),
          sha256: String(cert?.sha256Fingerprint || ""),
          valid_until: validNotAfterMs > 0
            ? new Date(validNotAfterMs).toISOString().slice(0, 10)
            : "",
          protocol: info ? formatTlsProtocol(info.protocolVersion) : "",
          cipher: String(info?.cipherName || ""),
          error_code: String(info?.errorCodeString || ""),
          built_in_root: Boolean(info?.isBuiltCertChainRootBuiltInRoot),
        });
      } catch (e) {}
    };

    let lastTitle = "";
    const emitTitle = () => {
      const next = browser.contentTitle || "";
      if (next !== lastTitle) {
        lastTitle = next;
        sendEvent(aetherHost, {
          event: "title_changed",
          session_id: sessionId,
          title: next,
        });
      }
    };

    const progressListener = {
      QueryInterface: ChromeUtils.generateQI([
        "nsIWebProgressListener",
        "nsISupportsWeakReference",
      ]),
      onLocationChange(webProgress, _request, location, _flags) {
        if (!webProgress.isTopLevel || !location) {
          return;
        }
        sendEvent(aetherHost, {
          event: "location_changed",
          session_id: sessionId,
          url: location.spec,
          can_go_back: browser.canGoBack,
          can_go_forward: browser.canGoForward,
          is_secure: location.schemeIs("https"),
        });
        emitSecurityDetails(location.spec);
        emitTitle();
      },
      onStateChange(webProgress, request, stateFlags, status) {
        if (!webProgress.isTopLevel) {
          return;
        }
        const isStart = !!(stateFlags & Ci.nsIWebProgressListener.STATE_START);
        const isStop = !!(stateFlags & Ci.nsIWebProgressListener.STATE_STOP);
        if (isStart || isStop) {
          sendEvent(aetherHost, {
            event: "loading_changed",
            session_id: sessionId,
            is_loading: isStart && !isStop,
          });
        }
        if (isStop) {
          emitTitle();
          if (browser.currentURI?.spec) {
            emitSecurityDetails(browser.currentURI.spec);
          }
        }
        if (isStop && status !== 0 && request) {
          const name = request.name || "";
          if (!isBlankOrSystem(name) && status !== Cr.NS_BINDING_ABORTED) {
            sendEvent(aetherHost, {
              event: "load_error",
              session_id: sessionId,
              url: name,
              message: `Load failed (nsresult=0x${status.toString(16)})`,
            });
          }
        }
      },
      onProgressChange() {},
      onStatusChange() {},
      onSecurityChange(webProgress, _request, state) {
        if (!webProgress.isTopLevel) {
          return;
        }
        const cur = browser.currentURI ? browser.currentURI.spec : "";
        if (!cur || isBlankOrSystem(cur)) {
          return;
        }
        const isSecure =
          !(state & Ci.nsIWebProgressListener.STATE_IS_INSECURE) &&
          !(state & Ci.nsIWebProgressListener.STATE_IS_BROKEN) &&
          !!(state & Ci.nsIWebProgressListener.STATE_IS_SECURE);
        sendEvent(aetherHost, {
          event: "location_changed",
          session_id: sessionId,
          url: cur,
          can_go_back: browser.canGoBack,
          can_go_forward: browser.canGoForward,
          is_secure: isSecure,
        });
        emitSecurityDetails(cur);
      },
      onContentBlockingEvent() {},
    };

    browser.addProgressListener(progressListener, Ci.nsIWebProgress.NOTIFY_ALL);

    browser.addEventListener("pagetitlechanged", emitTitle);
    browser.addEventListener("DOMTitleChanged", emitTitle);

    browser.addEventListener("oop-browser-crashed", () => {
      sendEvent(aetherHost, {
        event: "session_crashed",
        session_id: sessionId,
        reason: "Content process crashed",
      });
    });

    const controller = {
      handleCommand(cmd) {
        switch (cmd.cmd) {
          case "navigate": {
            try {
              const uri = Services.io.newURI(cmd.url);
              browser.loadURI(uri, {
                triggeringPrincipal: Services.scriptSecurityManager.getSystemPrincipal(),
              });
            } catch (err) {
              sendEvent(aetherHost, {
                event: "load_error",
                session_id: sessionId,
                url: String(cmd.url || ""),
                message: String(err),
              });
              sendEvent(aetherHost, {
                event: "loading_changed",
                session_id: sessionId,
                is_loading: false,
              });
            }
            break;
          }
          case "go_back":
            if (browser.canGoBack) {
              browser.goBack(false);
            }
            break;
          case "go_forward":
            if (browser.canGoForward) {
              browser.goForward(false);
            }
            break;
          case "reload":
            browser.reloadWithFlags(
              cmd.bypass_cache
                ? Ci.nsIWebNavigation.LOAD_FLAGS_BYPASS_CACHE
                : Ci.nsIWebNavigation.LOAD_FLAGS_NONE
            );
            break;
          case "stop":
            browser.stop();
            break;
          case "resize": {
            const nw = Math.max(1, cmd.width || 1);
            const nh = Math.max(1, cmd.height || 1);
            window.resizeTo(nw, nh);
            aetherHost.resizeSession(sessionId, nw, nh);
            if (cmd.scale_factor && Number.isFinite(cmd.scale_factor) && cmd.scale_factor > 0.25) {
              try {
                browser.fullZoom = cmd.scale_factor;
              } catch (e) {}
            }
            break;
          }
          case "set_active":
            browser.docShellIsActive = !!cmd.active;
            if (cmd.active) {
              browser.focus();
              if (!init.is_extension_popup) {
                Services.obs.notifyObservers(window, "aether-window-active");
              }
            }
            break;
          case "set_focus":
            if (cmd.focused) {
              browser.focus();
            }
            break;
          case "mouse_move":
            aetherHost.dispatchMouse(sessionId, 0, cmd.x, cmd.y, 0, cmd.modifiers || 0);
            break;
          case "mouse_button": {
            const btn = cmd.button === "Right" ? 2 : cmd.button === "Middle" ? 1 : 0;
            const kind = cmd.action === "Down" ? 1 : 2;
            if (cmd.action === "Down") {
              window.focus();
              browser.focus();
            }
            aetherHost.dispatchMouse(sessionId, kind, cmd.x, cmd.y, btn, cmd.modifiers || 0);
            break;
          }
          case "mouse_wheel":
            aetherHost.dispatchWheel(
              sessionId,
              cmd.x,
              cmd.y,
              cmd.delta_x,
              cmd.delta_y,
              cmd.modifiers || 0
            );
            break;
          case "key_event": {
            if (tip.beginInputTransactionForTests(window)) {
              const mapped = mapDomKey(cmd.key);
              const ev = new KeyboardEvent("", {
                key: mapped.key,
                code: mapped.code,
                keyCode: mapped.keyCode,
                shiftKey: !!(cmd.modifiers & 1),
                ctrlKey: !!(cmd.modifiers & 2),
                altKey: !!(cmd.modifiers & 4),
                metaKey: !!(cmd.modifiers & 8),
              });
              if (cmd.action === "Down") {
                tip.keydown(ev);
              } else {
                tip.keyup(ev);
              }
            }
            break;
          }
          case "text_input": {
            if (cmd.text && tip.beginInputTransactionForTests(window)) {
              tip.commitCompositionWith(cmd.text);
            }
            break;
          }
          case "paste_text": {
            try {
              const actor =
                browser.browsingContext?.currentWindowGlobal?.getActor(
                  "AetherPageInfo"
                );
              if (actor) {
                actor.sendAsyncMessage("Aether:DoCommand", "cmd_paste");
                break;
              }
            } catch (e) {}
            if (cmd.text && tip.beginInputTransactionForTests(window)) {
              tip.commitCompositionWith(cmd.text);
            }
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
              const target = cmdMap[cmd.action];
              const actor =
                browser.browsingContext?.currentWindowGlobal?.getActor(
                  "AetherPageInfo"
                );
              if (target && actor) {
                actor.sendAsyncMessage("Aether:DoCommand", target);
              }
            } catch (e) {}
            break;
          }
        }
      },
      destroy() {
        Services.obs.notifyObservers(window, "aether-window-closed");
        try {
          Services.obs.removeObserver(faviconObserver, "aether-favicon-url");
          Services.obs.removeObserver(cursorObserver, "aether-cursor-changed");
          Services.obs.removeObserver(contextMenuObserver, "aether-context-menu");
        } catch (e) {}
        try {
          browser.removeProgressListener(progressListener);
        } catch (e) {}
        aetherHost.detachSession(sessionId);
      },
    };

    const hostWin = Services.wm.getMostRecentWindow("aether:gecko-host");
    if (hostWin && hostWin.registerSessionController) {
      hostWin.registerSessionController(sessionId, controller);
    }

    if (init.initial_url) {
      const startLoad = () => {
        try {
          const principal =
            (init.is_extension_popup && extPolicy?.extension?.principal) ||
            Services.scriptSecurityManager.getSystemPrincipal();
          if (init.is_extension_popup && browser.fixupAndLoadURIString) {
            browser.fixupAndLoadURIString(init.initial_url, {
              triggeringPrincipal: principal,
            });
          } else {
            const uri = Services.io.newURI(init.initial_url);
            browser.loadURI(uri, {
              triggeringPrincipal: principal,
            });
          }
        } catch (err) {
          sendEvent(aetherHost, {
            event: "load_error",
            session_id: sessionId,
            url: init.initial_url,
            message: String(err),
          });
        }
      };
      if (extPopupReadyPromise) {
        extPopupReadyPromise.then(startLoad);
      } else {
        startLoad();
      }
    }

    browser.focus();
  },
  { once: true }
);
