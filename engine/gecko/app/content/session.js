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
        const wantRemote = Services.prefs.getBoolPref("extensions.webextensions.remote", true);
        if (extPolicy) {
          browser.setAttribute(
            "initialBrowsingContextGroupId",
            String(extPolicy.browsingContextGroupId)
          );
          const extRemote = extPolicy.extension?.remote ?? wantRemote;
          if (extRemote) {
            isRemoteExt = true;
            browser.setAttribute("remote", "true");
            browser.setAttribute("remoteType", extPolicy.extension?.remoteType || "extension");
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

    const hostWin = Services.wm.getMostRecentWindow("aether:gecko-host");
    let adoptedPopup = false;
    if (init.adopted_browser_id && hostWin?.takeAdoptedPopupBrowser) {
      const pendingBrowser = hostWin.takeAdoptedPopupBrowser(init.adopted_browser_id);
      if (pendingBrowser) {
        try {
          browser.swapDocShells(pendingBrowser);
          adoptedPopup = true;
        } catch (e) {
          dump("AETHER swapDocShells error: " + e + "\n");
        }
        try {
          pendingBrowser.remove();
        } catch (e) {}
      }
    }

    if (!init.is_extension_popup && !init.is_devtools) {
      window.browserDOMWindow = {
        QueryInterface: ChromeUtils.generateQI(["nsIBrowserDOMWindow"]),
        isTabContentWindow(aWindow) {
          return aWindow === browser.contentWindow;
        },
        canClose() {
          return true;
        },
        get tabCount() {
          return 1;
        },
        openURI(aURI, aOpenWindowInfo, aWhere, aFlags, aTriggeringPrincipal, aPolicyContainer) {
          if (aWhere === Ci.nsIBrowserDOMWindow.OPEN_CURRENTWINDOW) {
            if (aURI) {
              try {
                browser.loadURI(aURI, {
                  triggeringPrincipal:
                    aTriggeringPrincipal || Services.scriptSecurityManager.getSystemPrincipal(),
                  policyContainer: aPolicyContainer || null,
                });
              } catch (e) {}
            }
            return browser.browsingContext;
          }
          if (hostWin?.createAdoptedPopupBrowser) {
            const b = hostWin.createAdoptedPopupBrowser(
              aURI,
              {
                openWindowInfo: aOpenWindowInfo,
                triggeringPrincipal: aTriggeringPrincipal,
                policyContainer: aPolicyContainer,
                isPrivate: Boolean(init.private_mode),
                userContextId: Number(init.user_context_id || 0),
              },
              aWhere,
              aFlags,
              false
            );
            return b?.browsingContext || null;
          }
          return null;
        },
        createContentWindow(
          aURI,
          aOpenWindowInfo,
          aWhere,
          aFlags,
          aTriggeringPrincipal,
          aPolicyContainer
        ) {
          if (aWhere === Ci.nsIBrowserDOMWindow.OPEN_CURRENTWINDOW) {
            return browser.browsingContext;
          }
          if (hostWin?.createAdoptedPopupBrowser) {
            const b = hostWin.createAdoptedPopupBrowser(
              aURI,
              {
                openWindowInfo: aOpenWindowInfo,
                triggeringPrincipal: aTriggeringPrincipal,
                policyContainer: aPolicyContainer,
                isPrivate: Boolean(init.private_mode),
                userContextId: Number(init.user_context_id || 0),
              },
              aWhere,
              aFlags,
              true
            );
            return b?.browsingContext || null;
          }
          return null;
        },
        openURIInFrame(aURI, aParams, aWhere, aFlags) {
          if (aWhere === Ci.nsIBrowserDOMWindow.OPEN_CURRENTWINDOW) {
            if (aURI) {
              try {
                browser.loadURI(aURI, {
                  triggeringPrincipal:
                    aParams?.triggeringPrincipal ||
                    Services.scriptSecurityManager.getSystemPrincipal(),
                  referrerInfo: aParams?.referrerInfo || null,
                  policyContainer: aParams?.policyContainer || null,
                });
              } catch (e) {}
            }
            return browser;
          }
          if (hostWin?.createAdoptedPopupBrowser) {
            return hostWin.createAdoptedPopupBrowser(aURI, aParams, aWhere, aFlags, false);
          }
          return null;
        },
        createContentWindowInFrame(aURI, aParams, aWhere, aFlags) {
          if (aWhere === Ci.nsIBrowserDOMWindow.OPEN_CURRENTWINDOW) {
            return browser;
          }
          if (hostWin?.createAdoptedPopupBrowser) {
            return hostWin.createAdoptedPopupBrowser(aURI, aParams, aWhere, aFlags, true);
          }
          return null;
        },
      };
    }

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

    const isInitiallyActive = init.active !== false;
    browser.preserveLayers(isInitiallyActive);
    browser.docShellIsActive = isInitiallyActive;

    window.browser = browser;
    window.isAetherExtensionPopup = Boolean(init.is_extension_popup);
    window.tab = {
      id: window.docShell.outerWindowID,
      closing: false,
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
    window.gBrowser = {
      browsers: [browser],
      selectedBrowser: browser,
      selectedTab: window.tab,
      getTabForBrowser(b) {
        return b === browser ? window.tab : null;
      },
      getBrowserContainer() {
        return document.documentElement;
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

    let lastFaviconKey = "";
    let lastFaviconOrigin = "";
    const pushFaviconPng = async (rawData) => {
      let candidates = [];
      try {
        const parsed = JSON.parse(String(rawData || ""));
        if (Array.isArray(parsed)) {
          candidates = parsed.filter((u) => typeof u === "string" && u.length > 0);
        }
      } catch (_e) {}
      if (candidates.length === 0 && rawData) {
        candidates = [String(rawData)];
      }
      const key = candidates.join("|");
      if (!key || key === lastFaviconKey) {
        return;
      }
      const decodeDataUri = (dataUri) => {
        const comma = dataUri.indexOf(",");
        if (comma < 0) return null;
        const meta = dataUri.slice(5, comma).toLowerCase();
        const body = dataUri.slice(comma + 1);
        const mime = meta.split(";")[0] || "";
        if (meta.includes(";base64")) {
          const bin = atob(body.replace(/\s+/g, ""));
          const u8 = new Uint8Array(bin.length);
          for (let i = 0; i < bin.length; i++) u8[i] = bin.charCodeAt(i) & 0xff;
          return { bytes: u8, mime };
        }
        const rawText = decodeURIComponent(body);
        const enc = new TextEncoder().encode(rawText);
        return { bytes: enc, mime };
      };
      const fetchIconBytes = async (iconUrl) => {
        if (iconUrl.startsWith("data:")) {
          const d = decodeDataUri(iconUrl);
          if (d && d.bytes.length > 0) return d;
          throw new Error("Invalid data favicon URI");
        }
        if (iconUrl.startsWith("http://") || iconUrl.startsWith("https://")) {
          try {
            const res = await fetch(iconUrl, {
              redirect: "follow",
              credentials: "include",
              cache: "force-cache",
            });
            if (res.ok) {
              const ab = await res.arrayBuffer();
              if (ab && ab.byteLength > 0 && ab.byteLength <= 512 * 1024) {
                return {
                  bytes: new Uint8Array(ab),
                  mime: String(res.headers.get("content-type") || ""),
                };
              }
            }
          } catch (_e) {}
        }
        return await new Promise((resolve, reject) => {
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
                const bis = Cc["@mozilla.org/binaryinputstream;1"].createInstance(
                  Ci.nsIBinaryInputStream
                );
                bis.setInputStream(inputStream);
                const chunks = [];
                let total = 0;
                while (total < 512 * 1024) {
                  let avail = 0;
                  try {
                    avail = inputStream.available();
                  } catch (_e) {
                    avail = 0;
                  }
                  if (avail <= 0) break;
                  const take = Math.min(avail, 65536, 512 * 1024 - total);
                  const part = bis.readByteArray(take);
                  if (!part || part.length === 0) break;
                  const chunk = Uint8Array.from(part);
                  chunks.push(chunk);
                  total += chunk.length;
                }
                if (total === 0) {
                  reject(new Error("Empty favicon stream"));
                  return;
                }
                const merged = new Uint8Array(total);
                let off = 0;
                for (const c of chunks) {
                  merged.set(c, off);
                  off += c.length;
                }
                resolve({ bytes: merged, mime: "" });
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
      };

      const sniffMime = (bytes, iconUrl, headerMime) => {
        if (
          bytes.length >= 4 &&
          bytes[0] === 0x89 &&
          bytes[1] === 0x50 &&
          bytes[2] === 0x4e &&
          bytes[3] === 0x47
        ) {
          return { mime: "image/png", rustNative: true, isSvg: false };
        }
        if (
          bytes.length >= 4 &&
          bytes[0] === 0x00 &&
          bytes[1] === 0x00 &&
          (bytes[2] === 0x01 || bytes[2] === 0x02) &&
          bytes[3] === 0x00
        ) {
          return { mime: "image/x-icon", rustNative: true, isSvg: false };
        }
        if (
          bytes.length >= 3 &&
          bytes[0] === 0xff &&
          bytes[1] === 0xd8 &&
          bytes[2] === 0xff
        ) {
          return { mime: "image/jpeg", rustNative: true, isSvg: false };
        }
        if (
          bytes.length >= 12 &&
          bytes[0] === 0x52 &&
          bytes[1] === 0x49 &&
          bytes[2] === 0x46 &&
          bytes[3] === 0x46 &&
          bytes[8] === 0x57 &&
          bytes[9] === 0x45 &&
          bytes[10] === 0x42 &&
          bytes[11] === 0x50
        ) {
          return { mime: "image/webp", rustNative: true, isSvg: false };
        }
        if (
          bytes.length >= 4 &&
          bytes[0] === 0x47 &&
          bytes[1] === 0x49 &&
          bytes[2] === 0x46 &&
          bytes[3] === 0x38
        ) {
          return { mime: "image/gif", rustNative: false, isSvg: false };
        }
        if (bytes.length >= 2 && bytes[0] === 0x42 && bytes[1] === 0x4d) {
          return { mime: "image/bmp", rustNative: false, isSvg: false };
        }
        let prefix = "";
        try {
          prefix = new TextDecoder("utf-8", { fatal: false })
            .decode(bytes.subarray(0, Math.min(bytes.length, 256)))
            .trimStart()
            .toLowerCase();
        } catch (_e) {}
        if (
          prefix.startsWith("<!doctype") ||
          prefix.startsWith("<html") ||
          prefix.startsWith("<head") ||
          prefix.startsWith("{")
        ) {
          return { mime: "text/html", rustNative: false, isSvg: false };
        }
        if (
          prefix.includes("<svg") ||
          headerMime.toLowerCase().includes("svg") ||
          iconUrl.toLowerCase().includes(".svg") ||
          iconUrl.startsWith("data:image/svg+xml")
        ) {
          return { mime: "image/svg+xml", rustNative: false, isSvg: true };
        }
        return {
          mime: headerMime.split(";")[0].trim() || "image/png",
          rustNative: false,
          isSvg: false,
        };
      };

      const decodeDrawable = async (bytes, mime, isSvg) => {
        const blob = new Blob([bytes], mime ? { type: mime } : {});
        if (!isSvg) {
          try {
            return await createImageBitmap(blob);
          } catch (_e) {}
        }
        const objUrl = URL.createObjectURL(blob);
        try {
          const img = document.createElementNS("http://www.w3.org/1999/xhtml", "img");
          await new Promise((res, rej) => {
            img.onload = () => res();
            img.onerror = () => rej(new Error("Image decode failed"));
            img.src = objUrl;
          });
          return img;
        } finally {
          URL.revokeObjectURL(objUrl);
        }
      };

      const encodeBase64 = (u8) => {
        let bin = "";
        for (let i = 0; i < u8.length; i++) {
          bin += String.fromCharCode(u8[i]);
        }
        return btoa(bin);
      };

      for (const iconUrl of candidates) {
        try {
          const { bytes, mime: headerMime } = await fetchIconBytes(iconUrl);
          if (!bytes || bytes.length === 0) {
            continue;
          }
          const info = sniffMime(bytes, iconUrl, headerMime);
          if (info.mime === "text/html") {
            continue;
          }
          let outBytes = null;
          try {
            const drawable = await decodeDrawable(bytes, info.mime, info.isSvg);
            const canvas = new OffscreenCanvas(32, 32);
            const ctx2d = canvas.getContext("2d");
            ctx2d.clearRect(0, 0, 32, 32);
            ctx2d.drawImage(drawable, 0, 0, 32, 32);
            drawable.close?.();
            const pngBlob = await canvas.convertToBlob({ type: "image/png" });
            const arr = new Uint8Array(await pngBlob.arrayBuffer());
            if (arr.length > 0) {
              outBytes = arr;
            }
          } catch (_e) {}

          if (!outBytes && info.rustNative) {
            outBytes = bytes;
          }
          if (!outBytes || outBytes.length === 0) {
            continue;
          }
          lastFaviconKey = key;
          sendEvent(aetherHost, {
            event: "favicon_changed",
            session_id: sessionId,
            png_base64: encodeBase64(outBytes),
          });
          return;
        } catch (_e) {}
      }
    };

    const faviconObserver = {
      observe(subject, topic, data) {
        if (topic === "aether-favicon-url" && subject === browser && data) {
          pushFaviconPng(String(data));
        }
      },
    };
    let lastSentCursor = "";
    const cursorObserver = {
      observe(subject, topic, data) {
        if (topic === "aether-cursor-changed" && subject === browser) {
          const cur = String(data || "default");
          if (cur !== lastSentCursor) {
            lastSentCursor = cur;
            sendEvent(aetherHost, {
              event: "cursor_changed",
              session_id: sessionId,
              cursor: cur,
            });
          }
        }
      },
    };
    const hoverUrlObserver = {
      observe(subject, topic, data) {
        if (topic === "aether-hover-url" && subject === browser) {
          sendEvent(aetherHost, {
            event: "hover_url_changed",
            session_id: sessionId,
            url: String(data || ""),
          });
        }
      },
    };
    const openLinkNewTabObserver = {
      observe(subject, topic, data) {
        if (topic === "aether-open-link-new-tab" && subject === browser) {
          try {
            const payload = JSON.parse(String(data || "{}"));
            const targetUrl = String(payload.url || "");
            if (targetUrl) {
              sendEvent(aetherHost, {
                event: "open_tab_requested",
                url: targetUrl,
                active: Boolean(payload.active),
                private_mode: Boolean(init.private_mode),
                user_context_id: Number(init.user_context_id || 0),
              });
            }
          } catch (_e) {}
        }
      },
    };
    let lastContextDomRef = null;
    const contextMenuObserver = {
      observe(subject, topic, data) {
        if (topic === "aether-context-menu" && subject === browser) {
          try {
            const payload = JSON.parse(String(data || "{}"));
            lastContextDomRef = payload.domReference || null;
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
    Services.obs.addObserver(hoverUrlObserver, "aether-hover-url");
    Services.obs.addObserver(openLinkNewTabObserver, "aether-open-link-new-tab");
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
        if (location.schemeIs("http") || location.schemeIs("https")) {
          const nextOrigin = String(location.prePath || "");
          if (nextOrigin && nextOrigin !== lastFaviconOrigin) {
            lastFaviconOrigin = nextOrigin;
            lastFaviconKey = "";
          }
        }
        sendEvent(aetherHost, {
          event: "hover_url_changed",
          session_id: sessionId,
          url: "",
        });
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
          const curUri = browser.currentURI;
          if (curUri?.spec) {
            emitSecurityDetails(curUri.spec);
            if ((curUri.schemeIs("http") || curUri.schemeIs("https")) && !lastFaviconKey) {
              try {
                const actor =
                  browser.browsingContext?.currentWindowGlobal?.getActor("AetherPageInfo");
                actor?.sendAsyncMessage("Aether:RequestIcon");
              } catch (_e) {}
              const fallbackOrigin = String(curUri.prePath || "");
              if (fallbackOrigin) {
                setTimeout(() => {
                  if (!lastFaviconKey && browser.currentURI?.prePath === fallbackOrigin) {
                    pushFaviconPng([`${fallbackOrigin}/favicon.ico`]);
                  }
                }, 260);
              }
            }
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
              controller._dpiScale = cmd.scale_factor;
              try {
                browser.fullZoom = (controller._pageZoom || 1.0) * controller._dpiScale;
              } catch (e) {}
            }
            break;
          }
          case "set_zoom": {
            const z = Number(cmd.zoom || 1.0);
            if (Number.isFinite(z) && z >= 0.25 && z <= 4.0) {
              controller._pageZoom = z;
              try {
                browser.fullZoom = z * (controller._dpiScale || 1.0);
              } catch (e) {}
            }
            break;
          }
          case "set_active":
            browser.preserveLayers(!!cmd.active);
            browser.docShellIsActive = !!cmd.active;
            if (cmd.active) {
              try {
                window.focus();
              } catch (e) {}
              browser.focus();
              if (init.is_extension_popup) {
                try {
                  browser.messageManager?.sendAsyncMessage("Extension:GrabFocus");
                } catch (_e) {}
              } else {
                Services.obs.notifyObservers(window, "aether-window-active");
              }
            }
            break;
          case "set_focus":
            if (cmd.focused) {
              browser.focus();
              if (init.is_extension_popup) {
                try {
                  browser.messageManager?.sendAsyncMessage("Extension:GrabFocus");
                } catch (_e) {}
              }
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
              const bc = Services.focus.focusedContentBrowsingContext || browser.browsingContext;
              const actor = bc?.currentWindowGlobal?.getActor("AetherPageInfo");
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
              const bc = Services.focus.focusedContentBrowsingContext || browser.browsingContext;
              const actor = bc?.currentWindowGlobal?.getActor("AetherPageInfo");
              if (target && actor) {
                actor.sendAsyncMessage("Aether:DoCommand", target);
              }
            } catch (e) {}
            break;
          }
          case "find_in_page": {
            try {
              const finder = browser.finder;
              if (!finder) {
                break;
              }
              if (!controller._findListener) {
                controller._lastFindQuery = "";
                controller._lastFindTotal = 0;
                controller._lastFindCurrent = 0;
                controller._findListener = {
                  onFindResult(res) {
                    const found =
                      res.result !== Ci.nsITypeAheadFind.FIND_NOTFOUND;
                    const wrapped =
                      res.result === Ci.nsITypeAheadFind.FIND_WRAPPED;
                    sendEvent(aetherHost, {
                      event: "find_result",
                      session_id: sessionId,
                      query: controller._lastFindQuery || "",
                      current: found ? Math.max(1, controller._lastFindCurrent) : 0,
                      total: controller._lastFindTotal,
                      found,
                      wrapped,
                    });
                  },
                  onMatchesCountResult(res) {
                    controller._lastFindTotal = Number(res.total || 0);
                    controller._lastFindCurrent = Number(res.current || 0);
                    sendEvent(aetherHost, {
                      event: "find_result",
                      session_id: sessionId,
                      query: controller._lastFindQuery || "",
                      current: controller._lastFindCurrent,
                      total: controller._lastFindTotal,
                      found: controller._lastFindTotal > 0,
                      wrapped: false,
                    });
                  },
                  onCurrentSelection() {},
                  onHighlightFinished() {},
                };
                finder.addResultListener(controller._findListener);
              }
              const q = String(cmd.query || "");
              if (!q) {
                controller._lastFindQuery = "";
                controller._lastFindTotal = 0;
                controller._lastFindCurrent = 0;
                finder.removeSelection();
                finder.highlight(false);
                sendEvent(aetherHost, {
                  event: "find_result",
                  session_id: sessionId,
                  query: "",
                  current: 0,
                  total: 0,
                  found: false,
                  wrapped: false,
                });
                break;
              }
              const isRepeat = !!cmd.find_next && controller._lastFindQuery === q;
              controller._lastFindQuery = q;
              finder.caseSensitive = !!cmd.case_sensitive;
              if (isRepeat) {
                finder.findAgain(q, !!cmd.backwards, false, false);
              } else {
                finder.fastFind(q, false, false);
              }
              finder.highlight(true, q);
              finder.requestMatchesCount(q, {
                findPrevious: !!cmd.backwards,
                linksOnly: false,
              });
            } catch (e) {}
            break;
          }
          case "close_find_in_page": {
            try {
              if (browser.finder) {
                browser.finder.removeSelection();
                browser.finder.highlight(false);
              }
            } catch (e) {}
            break;
          }
        }
      },
      getBrowser() {
        return browser;
      },
      getLastContextDomRef() {
        return lastContextDomRef;
      },
      destroy() {
        Services.obs.notifyObservers(window, "aether-window-closed");
        try {
          if (controller._findListener && browser.finder) {
            browser.finder.removeResultListener(controller._findListener);
          }
        } catch (e) {}
        try {
          Services.obs.removeObserver(faviconObserver, "aether-favicon-url");
          Services.obs.removeObserver(cursorObserver, "aether-cursor-changed");
          Services.obs.removeObserver(hoverUrlObserver, "aether-hover-url");
          Services.obs.removeObserver(openLinkNewTabObserver, "aether-open-link-new-tab");
          Services.obs.removeObserver(contextMenuObserver, "aether-context-menu");
        } catch (e) {}
        try {
          browser.removeProgressListener(progressListener);
        } catch (e) {}
        aetherHost.detachSession(sessionId);
      },
    };

    if (hostWin && hostWin.registerSessionController) {
      hostWin.registerSessionController(sessionId, controller);
    }

    if (adoptedPopup) {
      const curSpec = browser.currentURI?.spec || "";
      if (curSpec && !isBlankOrSystem(curSpec)) {
        sendEvent(aetherHost, {
          event: "location_changed",
          session_id: sessionId,
          url: curSpec,
          can_go_back: browser.canGoBack,
          can_go_forward: browser.canGoForward,
          is_secure: browser.currentURI?.schemeIs("https") || false,
        });
        emitSecurityDetails(curSpec);
        emitTitle();
      }
    } else if (init.initial_url) {
      const startLoad = () => {
        try {
          const gmExt =
            init.is_extension_popup && init.extension_id
              ? extParent?.GlobalManager?.getExtension?.(String(init.extension_id))
              : null;
          const principal =
            (init.is_extension_popup && (gmExt?.principal || extPolicy?.extension?.principal)) ||
            Services.scriptSecurityManager.getSystemPrincipal();
          if (init.is_extension_popup) {
            try {
              const uri = Services.io.newURI(init.initial_url);
              browser.loadURI(uri, {
                triggeringPrincipal: principal,
              });
            } catch (_loadErr) {
              if (browser.fixupAndLoadURIString) {
                browser.fixupAndLoadURIString(init.initial_url, {
                  triggeringPrincipal: principal,
                });
              } else {
                throw _loadErr;
              }
            }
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

    if (init.active !== false) {
      try {
        window.focus();
      } catch (e) {}
      browser.focus();
    } else {
      try {
        hostWin?.restoreActiveForegroundFocus?.();
      } catch (e) {}
    }
  },
  { once: true }
);
