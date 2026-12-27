"use strict";

const sessions = new Map();
const pendingPrompts = new Map();
let aetherHost = null;
let AddonManager = null;
let ContextualIdentityService = null;
let Management = null;
let nextDownloadSeq = 0;
let nextPromptSeq = 0;
const downloadKeys = new WeakMap();

try {
  ({ AddonManager } = ChromeUtils.importESModule(
    "resource://gre/modules/AddonManager.sys.mjs"
  ));
} catch (e) {}

try {
  ({ Management } = ChromeUtils.importESModule(
    "resource://gre/modules/Extension.sys.mjs"
  ));
} catch (e) {}

try {
  ({ ContextualIdentityService } = ChromeUtils.importESModule(
    "resource://gre/modules/ContextualIdentityService.sys.mjs"
  ));
} catch (e) {}

try {
  const { ExperimentAPI } = ChromeUtils.importESModule(
    "resource://nimbus/ExperimentAPI.sys.mjs"
  );
  ExperimentAPI.init?.().catch(() => {});
} catch (e) {}

try {
  L10nRegistry.getInstance().registerSources([
    new L10nFileSource(
      "aether-app",
      "app",
      ["en-US"],
      "resource://aetherapp/localization/{locale}/"
    ),
  ]);
} catch (e) {}

try {
  ChromeUtils.registerProcessActor("AetherWebRTC", {
    child: {
      esModuleURI: "resource://aetherapp/content/AetherWebRTCChild.sys.mjs",
      observers: ["getUserMedia:request", "PeerConnection:request"],
    },
    parent: {
      esModuleURI: "resource://aetherapp/content/AetherWebRTCParent.sys.mjs",
    },
  });
} catch (e) {}

try {
  ChromeUtils.registerWindowActor("AetherPageInfo", {
    parent: {
      esModuleURI: "resource://aetherapp/content/AetherPageInfoParent.sys.mjs",
    },
    child: {
      esModuleURI: "resource://aetherapp/content/AetherPageInfoChild.sys.mjs",
      events: {
        DOMLinkAdded: {},
        DOMLinkChanged: {},
        DOMContentLoaded: {},
        pageshow: {},
        mousemove: {},
        mouseleave: {},
        contextmenu: { mozSystemGroup: true },
      },
    },
    messageManagerGroups: ["browsers"],
    allFrames: true,
  });
} catch (e) {}

const adblockState = {
  enabled: true,
  blockDomains: new Set(),
  allowDomains: new Set(),
  substrings: [],
};

function sendEvent(obj) {
  if (aetherHost) {
    aetherHost.sendEvent(JSON.stringify(obj));
  }
}

function serializeAddon(addon) {
  let hasPopup = false;
  let policyReady = false;
  try {
    const policy = WebExtensionPolicy?.getByID?.(String(addon.id || ""));
    const m = policy?.extension?.manifest;
    policyReady = !!(policy?.active && m);
    hasPopup = !!(
      m?.browser_action?.default_popup ||
      m?.action?.default_popup ||
      m?.page_action?.default_popup ||
      m?.sidebar_action?.default_panel
    );
  } catch (e) {}
  return {
    id: String(addon.id || ""),
    name: String(addon.name || addon.id || "Extension"),
    version: String(addon.version || "0.0.0"),
    description: String(addon.description || ""),
    enabled: !!(addon.isActive && !addon.userDisabled && policyReady),
    temporarily_installed: !!addon.temporarilyInstalled,
    has_popup: hasPopup,
    options_url: addon.optionsURL ? String(addon.optionsURL) : "",
    homepage_url: addon.homepageURL ? String(addon.homepageURL) : "",
    permissions: Array.isArray(addon.userPermissions?.permissions)
      ? addon.userPermissions.permissions.map(String)
      : [],
  };
}

function onExtensionManagementReady() {
  emitExtensionsList();
}

async function emitExtensionsList() {
  if (!AddonManager) {
    return;
  }
  try {
    const addons = await AddonManager.getAddonsByTypes(["extension"]);
    sendEvent({
      event: "extensions_updated",
      extensions: addons
        .filter(
          (a) =>
            !a.hidden &&
            !a.isBuiltin &&
            !(a.pendingOperations & AddonManager.PENDING_UNINSTALL)
        )
        .map(serializeAddon),
    });
  } catch (err) {
    sendEvent({
      event: "extension_error",
      message: `Failed listing extensions: ${err}`,
    });
  }
}

async function installExtensionFromPath(rawPath) {
  if (!AddonManager) {
    sendEvent({
      event: "extension_error",
      message: "AddonManager unavailable in this Gecko runtime.",
    });
    return;
  }
  try {
    const file = Cc["@mozilla.org/file/local;1"].createInstance(Ci.nsIFile);
    file.initWithPath(String(rawPath || ""));
    if (!file.exists()) {
      sendEvent({
        event: "extension_error",
        message: `Extension path does not exist: ${rawPath}`,
      });
      return;
    }
    if (file.isDirectory()) {
      await AddonManager.installTemporaryAddon(file);
    } else {
      const install = await AddonManager.getInstallForFile(file, "application/x-xpinstall");
      if (!install) {
        sendEvent({
          event: "extension_error",
          message: `Invalid extension package: ${rawPath}`,
        });
        return;
      }
      await install.install();
    }
    await emitExtensionsList();
  } catch (err) {
    sendEvent({
      event: "extension_error",
      message: `Failed installing extension: ${err}`,
    });
  }
}

function hostMatchesSet(host, domainSet) {
  if (!host || domainSet.size === 0) {
    return false;
  }
  let current = host.toLowerCase();
  while (current) {
    if (domainSet.has(current)) {
      return true;
    }
    const dot = current.indexOf(".");
    if (dot < 0) {
      break;
    }
    current = current.slice(dot + 1);
  }
  return false;
}

function shouldBlockUrl(urlSpec, host) {
  if (hostMatchesSet(host, adblockState.allowDomains)) {
    return false;
  }
  if (hostMatchesSet(host, adblockState.blockDomains)) {
    return true;
  }
  const lowerUrl = urlSpec.toLowerCase();
  for (let i = 0; i < adblockState.substrings.length; i++) {
    if (lowerUrl.includes(adblockState.substrings[i])) {
      return true;
    }
  }
  return false;
}

const adblockObserver = {
  observe(subject, topic) {
    if (topic !== "http-on-modify-request" || !adblockState.enabled) {
      return;
    }
    try {
      const channel = subject.QueryInterface(Ci.nsIHttpChannel);
      const uri = channel.URI;
      if (!uri || (uri.scheme !== "http" && uri.scheme !== "https")) {
        return;
      }
      const loadInfo = channel.loadInfo;
      if (loadInfo && loadInfo.externalContentPolicyType === Ci.nsIContentPolicy.TYPE_DOCUMENT) {
        return;
      }
      const host = uri.host || "";
      const spec = uri.spec || "";
      if (shouldBlockUrl(spec, host)) {
        channel.cancel(Cr.NS_BINDING_ABORTED);
        sendEvent({
          event: "ad_blocked",
          session_id: "global",
          url: spec,
          host,
        });
      }
    } catch (e) {}
  },
};

function handleCommand(cmd) {
  switch (cmd.cmd) {
    case "create_session": {
      if (sessions.has(cmd.session_id)) {
        break;
      }
      const w = Math.max(1, cmd.width || 1024);
      const h = Math.max(1, cmd.height || 720);
      const features = `chrome,dialog=no,scrollbars=yes,width=${w},height=${h}${cmd.private_mode ? ",private" : ""}`;
      const args = Cc["@mozilla.org/array;1"].createInstance(Ci.nsIMutableArray);
      const payload = Cc["@mozilla.org/supports-string;1"].createInstance(Ci.nsISupportsString);
      payload.data = JSON.stringify(cmd);
      args.appendElement(payload);

      const win = Services.ww.openWindow(
        null,
        "chrome://aetherhost/content/session.xhtml",
        `_blank`,
        features,
        args
      );
      sessions.set(cmd.session_id, { win, controller: null, pending: [] });
      break;
    }

    case "destroy_session": {
      const entry = sessions.get(cmd.session_id);
      if (entry) {
        sessions.delete(cmd.session_id);
        if (entry.controller) {
          entry.controller.destroy();
        }
        try {
          entry.win.close();
        } catch (e) {}
      }
      break;
    }

    case "apply_prefs": {
      try {
        if (typeof cmd.cookie_behavior === "number") {
          Services.prefs.setIntPref("network.cookie.cookieBehavior", cmd.cookie_behavior);
        }
        Services.prefs.setBoolPref("dom.security.https_only_mode", !!cmd.https_only);
        Services.prefs.setBoolPref("privacy.donottrackheader.enabled", !!cmd.do_not_track);
        Services.prefs.setBoolPref("privacy.globalprivacycontrol.enabled", !!cmd.do_not_track);
        if (typeof cmd.use_download_dir === "boolean") {
          Services.prefs.setBoolPref("browser.download.useDownloadDir", cmd.use_download_dir);
        }
        if (cmd.download_dir) {
          Services.prefs.setStringPref("browser.download.dir", cmd.download_dir);
          Services.prefs.setIntPref("browser.download.folderList", 2);
        }
        if (typeof cmd.dark_theme === "boolean") {
          const bg = cmd.dark_theme ? "#141821" : "#f8fafc";
          Services.prefs.setIntPref("ui.systemUsesDarkTheme", cmd.dark_theme ? 1 : 0);
          Services.prefs.setIntPref("browser.theme.content-theme", cmd.dark_theme ? 0 : 1);
          Services.prefs.setIntPref(
            "layout.css.prefers-color-scheme.content-override",
            cmd.dark_theme ? 0 : 1
          );
          Services.prefs.setStringPref("browser.display.background_color", bg);
          Services.prefs.setStringPref("browser.display.background_color.dark", "#141821");
          for (const [, entry] of sessions) {
            try {
              const docEl = entry.win?.document?.documentElement;
              if (docEl) {
                docEl.style.background = bg;
              }
              if (entry.win?.browser) {
                entry.win.browser.style.backgroundColor = bg;
              }
            } catch (e) {}
          }
        }
        if (cmd.int_prefs && typeof cmd.int_prefs === "object") {
          for (const [prefName, val] of Object.entries(cmd.int_prefs)) {
            try {
              Services.prefs.setIntPref(prefName, Number(val) | 0);
            } catch (e) {}
          }
        }
        if (cmd.bool_prefs && typeof cmd.bool_prefs === "object") {
          for (const [prefName, val] of Object.entries(cmd.bool_prefs)) {
            try {
              Services.prefs.setBoolPref(prefName, !!val);
            } catch (e) {}
          }
        }
      } catch (e) {}
      break;
    }

    case "set_adblock_rules": {
      adblockState.enabled = !!cmd.enabled;
      adblockState.blockDomains.clear();
      adblockState.allowDomains.clear();
      adblockState.substrings = [];
      if (Array.isArray(cmd.block_domains)) {
        for (const d of cmd.block_domains) {
          if (typeof d === "string" && d) {
            adblockState.blockDomains.add(d.toLowerCase());
          }
        }
      }
      if (Array.isArray(cmd.allow_domains)) {
        for (const d of cmd.allow_domains) {
          if (typeof d === "string" && d) {
            adblockState.allowDomains.add(d.toLowerCase());
          }
        }
      }
      if (Array.isArray(cmd.url_substrings)) {
        for (const s of cmd.url_substrings) {
          if (typeof s === "string" && s) {
            adblockState.substrings.push(s.toLowerCase());
          }
        }
      }
      break;
    }

    case "clear_browsing_data": {
      const clearCache = cmd.cache !== false;
      const clearCookies = cmd.cookies !== false;
      const clearHistory = cmd.history !== false;
      const clearPasswords = !!cmd.passwords;
      try {
        let flags = 0;
        const parts = [];
        if (clearCache) {
          flags |= Ci.nsIClearDataService.CLEAR_ALL_CACHES;
          parts.push("cache");
        }
        if (clearCookies) {
          flags |=
            Ci.nsIClearDataService.CLEAR_COOKIES |
            Ci.nsIClearDataService.CLEAR_DOM_STORAGES;
          parts.push("cookies & site storage");
        }
        if (clearHistory) {
          flags |= Ci.nsIClearDataService.CLEAR_HISTORY;
          parts.push("history");
        }
        if (clearPasswords) {
          flags |=
            Ci.nsIClearDataService.CLEAR_AUTH_TOKENS |
            Ci.nsIClearDataService.CLEAR_AUTH_CACHE;
          parts.push("logins");
          if (Services.logins?.removeAllUserFacingLoginsAsync) {
            Services.logins.removeAllUserFacingLoginsAsync().catch(() => {});
          }
        }
        const summary =
          parts.length > 0
            ? `Cleared ${parts.join(", ")}`
            : "No browsing data selected";
        if (flags !== 0) {
          Services.clearData.deleteData(flags, () => {
            sendEvent({
              event: "site_data_cleared",
              origin: "all",
              host: "All Sites",
              summary,
            });
          });
        } else {
          sendEvent({
            event: "site_data_cleared",
            origin: "all",
            host: "All Sites",
            summary,
          });
        }
      } catch (e) {}
      break;
    }

    case "clear_site_data": {
      const origin = String(cmd.origin || "");
      try {
        let host = origin;
        try {
          const uri = Services.io.newURI(origin);
          host = uri.host || origin;
          const principal = Services.scriptSecurityManager.createContentPrincipal(uri, {});
          Services.perms.removeAllFromPrincipal(principal);
        } catch (e) {}
        const flags =
          Ci.nsIClearDataService.CLEAR_COOKIES |
          Ci.nsIClearDataService.CLEAR_DOM_STORAGES |
          Ci.nsIClearDataService.CLEAR_ALL_CACHES |
          Ci.nsIClearDataService.CLEAR_PERMISSIONS;
        const done = () => {
          sendEvent({
            event: "site_data_cleared",
            origin,
            host,
            summary: `Cleared cookies, storage, cache & permissions for ${host || origin}`,
          });
        };
        if (host && Services.clearData?.deleteDataFromHost) {
          Services.clearData.deleteDataFromHost(host, true, flags, done);
        } else {
          Services.clearData.deleteData(flags, done);
        }
      } catch (e) {
        sendEvent({
          event: "site_data_cleared",
          origin,
          host: origin,
          summary: `Cleared local site data for ${origin}`,
        });
      }
      break;
    }

    case "save_page_as": {
      const s = sessions.get(cmd.session_id);
      const path = String(cmd.path || "");
      if (s && s.browser && path) {
        try {
          const file = Cc["@mozilla.org/file/local;1"].createInstance(Ci.nsIFile);
          file.initWithPath(path);
          const persist = Cc[
            "@mozilla.org/embedding/browser/nsWebBrowserPersist;1"
          ].createInstance(Ci.nsIWebBrowserPersist);
          persist.persistFlags =
            Ci.nsIWebBrowserPersist.PERSIST_FLAGS_REPLACE_EXISTING_FILES |
            Ci.nsIWebBrowserPersist.PERSIST_FLAGS_AUTODETECT_APPLY_CONVERSION;
          const uri = s.browser.currentURI;
          persist.progressListener = {
            QueryInterface: ChromeUtils.generateQI(["nsIWebProgressListener"]),
            onStateChange(_wp, _req, stateFlags, status) {
              if (stateFlags & Ci.nsIWebProgressListener.STATE_STOP) {
                const ok = Components.isSuccessCode(status);
                sendEvent({
                  event: "page_saved",
                  path,
                  ok,
                  message: ok
                    ? `Saved page to ${path}`
                    : `Failed saving page (status ${status})`,
                });
              }
            },
            onProgressChange() {},
            onLocationChange() {},
            onStatusChange() {},
            onSecurityChange() {},
            onContentBlockingEvent() {},
          };
          persist.saveURI(uri, null, null, 0, null, null, file, null);
        } catch (err) {
          sendEvent({
            event: "page_saved",
            path,
            ok: false,
            message: `Save Page As failed: ${err}`,
          });
        }
      }
      break;
    }

    case "list_gecko_prefs": {
      const filter = String(cmd.filter || "").trim().toLowerCase();
      const all = Services.prefs.getChildList("").sort();
      const priorityPrefixes = [
        "privacy.",
        "network.",
        "dom.",
        "gfx.",
        "layout.",
        "browser.",
        "extensions.",
        "webgl.",
        "general.smoothScroll",
        "security.",
        "media.",
        "apz.",
        "mousewheel.",
      ];
      const out = [];
      for (const name of all) {
        if (filter) {
          if (!name.toLowerCase().includes(filter)) {
            continue;
          }
        } else if (!priorityPrefixes.some((p) => name.startsWith(p))) {
          continue;
        }
        const t = Services.prefs.getPrefType(name);
        let prefType = "";
        let valueJson = "";
        try {
          if (t === Ci.nsIPrefBranch.PREF_BOOL) {
            prefType = "bool";
            valueJson = Services.prefs.getBoolPref(name) ? "true" : "false";
          } else if (t === Ci.nsIPrefBranch.PREF_INT) {
            prefType = "int";
            valueJson = String(Services.prefs.getIntPref(name));
          } else if (t === Ci.nsIPrefBranch.PREF_STRING) {
            prefType = "string";
            valueJson = Services.prefs.getStringPref(name);
          } else {
            continue;
          }
        } catch (e) {
          continue;
        }
        out.push({
          name,
          pref_type: prefType,
          value_json: valueJson,
          modified: Services.prefs.prefHasUserValue(name),
        });
        if (out.length >= 160) {
          break;
        }
      }
      sendEvent({ event: "gecko_prefs_list", prefs: out });
      break;
    }

    case "set_gecko_pref": {
      try {
        const name = String(cmd.name || "");
        const ptype = String(cmd.pref_type || "");
        const val = String(cmd.value_json ?? "");
        if (name) {
          if (ptype === "bool") {
            Services.prefs.setBoolPref(name, val === "true" || val === "1");
          } else if (ptype === "int") {
            const parsed = Number.parseInt(val, 10);
            if (!Number.isNaN(parsed)) {
              Services.prefs.setIntPref(name, parsed);
            }
          } else if (ptype === "string") {
            Services.prefs.setStringPref(name, val);
          }
          Services.prefs.savePrefFile(null);
        }
      } catch (e) {}
      break;
    }

    case "reset_gecko_pref": {
      try {
        if (cmd.name && Services.prefs.prefHasUserValue(cmd.name)) {
          Services.prefs.clearUserPref(cmd.name);
          Services.prefs.savePrefFile(null);
        }
      } catch (e) {}
      break;
    }

    case "sync_containers": {
      if (ContextualIdentityService && Array.isArray(cmd.containers)) {
        try {
          ContextualIdentityService.ensureDataReady?.();
          for (const c of cmd.containers) {
            if (!c || !c.id || c.id <= 0) {
              continue;
            }
            const existing = ContextualIdentityService.getPublicIdentityFromId(c.id);
            if (!existing) {
              ContextualIdentityService.create(
                String(c.name || `Container ${c.id}`),
                String(c.icon || "circle"),
                String(c.color || "blue")
              );
            }
          }
        } catch (e) {}
      }
      break;
    }

    case "trigger_extension_action": {
      if (cmd.id) {
        const extId = String(cmd.id);
        (async () => {
          let addon = null;
          if (AddonManager) {
            try {
              addon = await AddonManager.getAddonByID(extId);
              if (addon && (addon.userDisabled || !addon.isActive)) {
                await addon.enable();
                await emitExtensionsList();
                await new Promise((r) => setTimeout(r, 120));
              }
            } catch (e) {}
          }
          const ack = { wrappedJSObject: { handled: false } };
          Services.obs.notifyObservers(ack, "aether-trigger-ext-action", extId);
          if (!ack.wrappedJSObject.handled) {
            Services.obs.notifyObservers(ack, "aether-trigger-sidebar-action", extId);
          }
          if (!ack.wrappedJSObject.handled && addon) {
            const fallbackUrl = addon.optionsURL || addon.homepageURL || "";
            if (fallbackUrl) {
              sendEvent({
                event: "extension_open_tab",
                url: String(fallbackUrl),
                active: true,
              });
            }
          }
        })();
      }
      break;
    }

    case "respond_permission_prompt": {
      const reqId = String(cmd.request_id || "");
      const allow = !!cmd.allow;
      const remember = !!cmd.remember;
      const pending = pendingPrompts.get(reqId);
      pendingPrompts.delete(reqId);
      if (reqId.startsWith("gum:")) {
        const callID = reqId.slice(4);
        try {
          const { resolveGUMResponse } = ChromeUtils.importESModule(
            "resource://aetherapp/content/AetherWebRTCParent.sys.mjs"
          );
          resolveGUMResponse(callID, allow);
        } catch (e) {}
      } else if (pending?.request) {
        try {
          if (remember && pending.origin && pending.permission) {
            const principal = Services.scriptSecurityManager.createContentPrincipal(
              Services.io.newURI(pending.origin),
              {}
            );
            Services.perms.addFromPrincipal(
              principal,
              pending.permission,
              allow ? Ci.nsIPermissionManager.ALLOW_ACTION : Ci.nsIPermissionManager.DENY_ACTION
            );
          }
          if (allow) {
            pending.request.allow();
          } else {
            pending.request.cancel();
          }
        } catch (e) {}
      }
      break;
    }

    case "set_site_permission": {
      try {
        const origin = String(cmd.origin || "");
        const perm = String(cmd.permission || "");
        const decision = String(cmd.decision || "ask");
        if (origin && perm) {
          const uri = Services.io.newURI(origin);
          const principal = Services.scriptSecurityManager.createContentPrincipal(uri, {});
          if (decision === "allow") {
            Services.perms.addFromPrincipal(principal, perm, Ci.nsIPermissionManager.ALLOW_ACTION);
          } else if (decision === "deny" || decision === "block") {
            Services.perms.addFromPrincipal(principal, perm, Ci.nsIPermissionManager.DENY_ACTION);
          } else {
            Services.perms.removeFromPrincipal(principal, perm);
          }
        }
      } catch (e) {}
      break;
    }

    case "list_extensions": {
      emitExtensionsList();
      break;
    }

    case "install_extension": {
      installExtensionFromPath(cmd.path);
      break;
    }

    case "set_extension_enabled": {
      (async () => {
        if (!AddonManager) {
          return;
        }
        try {
          const addon = await AddonManager.getAddonByID(cmd.id);
          if (addon) {
            if (cmd.enabled) {
              await addon.enable();
            } else {
              await addon.disable();
            }
          }
          await emitExtensionsList();
        } catch (err) {
          sendEvent({
            event: "extension_error",
            message: `Failed updating extension ${cmd.id}: ${err}`,
          });
        }
      })();
      break;
    }

    case "uninstall_extension": {
      (async () => {
        if (!AddonManager) {
          return;
        }
        try {
          const addon = await AddonManager.getAddonByID(cmd.id);
          if (addon) {
            try {
              await addon.uninstall(false);
            } catch (_e) {
              await addon.uninstall();
            }
          }
          await emitExtensionsList();
        } catch (err) {
          sendEvent({
            event: "extension_error",
            message: `Failed uninstalling extension ${cmd.id}: ${err}`,
          });
        }
      })();
      break;
    }

    case "shutdown": {
      for (const [, entry] of sessions) {
        try {
          if (entry.controller) {
            entry.controller.destroy();
          }
          entry.win.close();
        } catch (e) {}
      }
      sessions.clear();
      Services.startup.quit(Ci.nsIAppStartup.eAttemptQuit);
      break;
    }

    default: {
      const entry = sessions.get(cmd.session_id);
      if (entry) {
        if (entry.controller) {
          entry.controller.handleCommand(cmd);
        } else {
          entry.pending.push(cmd);
        }
      }
      break;
    }
  }
}

const commandObserver = {
  observe(_subject, topic, data) {
    if (topic !== "aether-gecko-command") {
      return;
    }
    try {
      const cmd = JSON.parse(data);
      handleCommand(cmd);
    } catch (err) {
      sendEvent({ event: "engine_error", message: `Invalid command JSON: ${err}` });
    }
  },
};

window.registerSessionController = function (sessionId, controller) {
  const entry = sessions.get(sessionId);
  if (entry) {
    entry.controller = controller;
    for (const cmd of entry.pending) {
      try {
        controller.handleCommand(cmd);
      } catch (e) {}
    }
    entry.pending.length = 0;
  }
};

const extensionPopupObserver = {
  observe(_subject, topic, data) {
    if (topic !== "aether-extension-open-popup") {
      return;
    }
    try {
      const payload = JSON.parse(data);
      sendEvent({
        event: "extension_popup_open",
        extension_id: String(payload.extension_id || ""),
        title: String(payload.title || "Extension"),
        url: String(payload.url || ""),
        width: Number(payload.width || 390),
        height: Number(payload.height || 510),
      });
    } catch (e) {}
  },
};

const permissionPromptObserver = {
  observe(_subject, topic, data) {
    if (topic !== "aether-permission-prompt") {
      return;
    }
    try {
      const payload = JSON.parse(data);
      sendEvent({
        event: "permission_prompt",
        request_id: String(payload.request_id || ""),
        origin: String(payload.origin || "This website"),
        permission: String(payload.permission || "media"),
      });
    } catch (e) {}
  },
};

const AETHER_PERM_PROMPT_CID = Components.ID("{b7f2c9a1-7e5d-41c8-8a3f-1234567890ef}");
const aetherContentPermPromptFactory = {
  createInstance(iid) {
    return aetherContentPermPrompt.QueryInterface(iid);
  },
};
const aetherContentPermPrompt = {
  QueryInterface: ChromeUtils.generateQI(["nsIContentPermissionPrompt"]),
  prompt(request) {
    try {
      const reqTypes = request.types;
      if (!reqTypes || reqTypes.length === 0) {
        request.cancel();
        return;
      }
      const permType = reqTypes.queryElementAt(0, Ci.nsIContentPermissionType).type;
      const principal = request.topLevelPrincipal || request.principal;
      const origin = principal?.originNoSuffix || "This website";
      try {
        const stored = Services.perms.testExactPermissionFromPrincipal(principal, permType);
        if (stored === Ci.nsIPermissionManager.ALLOW_ACTION) {
          request.allow();
          return;
        }
        if (stored === Ci.nsIPermissionManager.DENY_ACTION) {
          request.cancel();
          return;
        }
      } catch (e) {}

      nextPromptSeq += 1;
      const reqId = `perm-${nextPromptSeq}`;
      pendingPrompts.set(reqId, { request, origin, permission: permType });
      try {
        request.notifyShown?.();
      } catch (e) {}
      sendEvent({
        event: "permission_prompt",
        request_id: reqId,
        origin,
        permission: permType,
      });
    } catch (err) {
      try {
        request.cancel();
      } catch (e) {}
    }
  },
};

const extensionOpenUrlObserver = {
  observe(_subject, topic, data) {
    if (topic !== "aether-extension-open-url") {
      return;
    }
    try {
      const payload = JSON.parse(data);
      sendEvent({
        event: "extension_open_tab",
        url: String(payload.url || "about:blank"),
        active: payload.active !== false,
      });
    } catch (e) {}
  },
};

const addonEventListener = {
  onInstalled() {
    emitExtensionsList();
  },
  onUninstalled() {
    emitExtensionsList();
  },
  onEnabled() {
    emitExtensionsList();
  },
  onDisabled() {
    emitExtensionsList();
  },
};

const clipboardObserver = {
  observe(_subject, topic, data) {
    if (topic !== "aether-clipboard-set") {
      return;
    }
    sendEvent({
      event: "clipboard_copied",
      text: String(data || ""),
    });
  },
};

const addonInstallObserver = {
  observe(subject, topic) {
    try {
      const obj = subject?.wrappedJSObject || subject;
      if (topic === "webextension-permission-prompt") {
        obj?.info?.resolve?.();
      } else if (topic === "addon-install-confirmation") {
        const installs = obj?.installs;
        if (Array.isArray(installs)) {
          for (const inst of installs) {
            inst?.install?.();
          }
        } else {
          obj?.install?.();
        }
      } else if (topic === "addon-install-blocked") {
        const host = obj?.originatingURI?.host || "";
        if (host === "addons.mozilla.org" || host.endsWith(".mozilla.org")) {
          obj?.install?.();
        }
      } else if (topic === "addon-install-failed") {
        sendEvent({
          event: "extension_error",
          message: "Gecko could not install add-on from AMO/package.",
        });
      }
    } catch (e) {}
  },
};

function getDownloadKey(dl) {
  let key = downloadKeys.get(dl);
  if (!key) {
    nextDownloadSeq += 1;
    key = `dl-${nextDownloadSeq}`;
    downloadKeys.set(dl, key);
  }
  return key;
}

function serializeDownloadStatus(dl) {
  if (dl.succeeded) {
    return "completed";
  }
  if (dl.canceled) {
    return "cancelled";
  }
  if (dl.error) {
    return "failed";
  }
  return "in_progress";
}

function emitDownloadEvent(eventName, dl) {
  const targetPath = dl?.target?.path || "";
  const fileName =
    targetPath.split(/[\\/]/).pop() ||
    dl?.source?.url?.split("/").pop()?.split("?")[0] ||
    "download";
  sendEvent({
    event: eventName,
    session_id: "global",
    download_key: getDownloadKey(dl),
    url: dl?.source?.url || "",
    filename: fileName,
    target_path: targetPath,
    received_bytes: typeof dl?.currentBytes === "number" ? dl.currentBytes : 0,
    total_bytes: dl?.hasProgress && dl?.totalBytes > 0 ? dl.totalBytes : null,
    status: serializeDownloadStatus(dl),
  });
}

window.addEventListener(
  "DOMContentLoaded",
  () => {
    try {
      aetherHost = Cc["@aether-gecko/host;1"].getService(Ci.nsIAetherGeckoHost);
      try {
        ChromeUtils.importESModule("resource://gre/modules/ActorManagerParent.sys.mjs");
      } catch (e) {
        dump("AETHER ActorManagerParent error: " + e + "\n");
      }
      if (Services.env.get("AETHER_DEBUG_CONSOLE") === "1") {
        Services.console.registerListener({
          observe(msg) {
            try {
              dump("AETHER_CONSOLE: " + (msg.message || msg) + "\n");
            } catch (e) {}
          },
        });
      }
      Services.obs.addObserver(commandObserver, "aether-gecko-command");
      Services.obs.addObserver(adblockObserver, "http-on-modify-request");
      Services.obs.addObserver(extensionOpenUrlObserver, "aether-extension-open-url");
      Services.obs.addObserver(extensionPopupObserver, "aether-extension-open-popup");
      Services.obs.addObserver(permissionPromptObserver, "aether-permission-prompt");
      Services.obs.addObserver(clipboardObserver, "aether-clipboard-set");
      try {
        Components.manager
          .QueryInterface(Ci.nsIComponentRegistrar)
          .registerFactory(
            AETHER_PERM_PROMPT_CID,
            "Aether Content Permission Prompt",
            "@mozilla.org/content-permission/prompt;1",
            aetherContentPermPromptFactory
          );
      } catch (e) {}
      Services.obs.addObserver(addonInstallObserver, "webextension-permission-prompt");
      Services.obs.addObserver(addonInstallObserver, "addon-install-confirmation");
      Services.obs.addObserver(addonInstallObserver, "addon-install-blocked");
      Services.obs.addObserver(addonInstallObserver, "addon-install-failed");
      try {
        // Ensure Mozilla's parent-side WebAPIPromiseRequest / mozAddonManager handler is active in -app mode.
        Cc["@mozilla.org/addons/integration;1"].getService(Ci.nsIObserver);
        const amoPrincipal = Services.scriptSecurityManager.createContentPrincipal(
          Services.io.newURI("https://addons.mozilla.org"),
          {}
        );
        Services.perms.addFromPrincipal(
          amoPrincipal,
          "install",
          Ci.nsIPermissionManager.ALLOW_ACTION
        );
      } catch (e) {}
      if (AddonManager) {
        try {
          AddonManager.addAddonListener(addonEventListener);
        } catch (e) {}
      }
      if (Management) {
        try {
          Management.on("ready", onExtensionManagementReady);
        } catch (e) {}
      }
      aetherHost.startIpc();
      try {
        const { Downloads } = ChromeUtils.importESModule(
          "resource://gre/modules/Downloads.sys.mjs"
        );
        Downloads.getList(Downloads.ALL).then((list) => {
          list.addView({
            onDownloadAdded(dl) {
              emitDownloadEvent("download_started", dl);
            },
            onDownloadChanged(dl) {
              emitDownloadEvent("download_updated", dl);
              const path = dl?.target?.path || "";
              const srcUrl = dl?.source?.url || "";
              if (
                dl.succeeded &&
                !dl._aetherXpiInstalled &&
                path.toLowerCase().endsWith(".xpi") &&
                (srcUrl.includes("addons.mozilla.org") ||
                  dl.contentType === "application/x-xpinstall")
              ) {
                dl._aetherXpiInstalled = true;
                installExtensionFromPath(path);
              }
            },
          });
        }).catch(() => {});
      } catch (e) {}
      sendEvent({
        event: "ready",
        gecko_version: Services.appinfo.platformVersion || "153",
      });
      emitExtensionsList();
    } catch (err) {
      dump(`AetherGecko host startup error: ${err}\n`);
    }
  },
  { once: true }
);

window.addEventListener("unload", () => {
  try {
    Services.obs.removeObserver(commandObserver, "aether-gecko-command");
    Services.obs.removeObserver(adblockObserver, "http-on-modify-request");
    Services.obs.removeObserver(extensionOpenUrlObserver, "aether-extension-open-url");
    Services.obs.removeObserver(extensionPopupObserver, "aether-extension-open-popup");
    Services.obs.removeObserver(permissionPromptObserver, "aether-permission-prompt");
    Services.obs.removeObserver(clipboardObserver, "aether-clipboard-set");
    Services.obs.removeObserver(addonInstallObserver, "webextension-permission-prompt");
    Services.obs.removeObserver(addonInstallObserver, "addon-install-confirmation");
    Services.obs.removeObserver(addonInstallObserver, "addon-install-blocked");
    Services.obs.removeObserver(addonInstallObserver, "addon-install-failed");
    if (AddonManager) {
      AddonManager.removeAddonListener(addonEventListener);
    }
    if (Management) {
      Management.off("ready", onExtensionManagementReady);
    }
  } catch (e) {}
});
