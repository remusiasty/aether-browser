"use strict";

const sessions = new Map();
const pendingPrompts = new Map();
let activeForegroundSessionId = "";
window.restoreActiveForegroundFocus = function () {
  if (!activeForegroundSessionId) {
    return;
  }
  const fg = sessions.get(activeForegroundSessionId);
  if (fg && fg.win && !fg.win.closed) {
    try {
      fg.win.focus();
      fg.win.browser?.focus?.();
    } catch (e) {}
  }
};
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
        mousemove: { capture: true },
        mouseout: { capture: true },
        mouseleave: {},
        click: { capture: true },
        auxclick: { capture: true },
        contextmenu: { mozSystemGroup: true },
      },
    },
    messageManagerGroups: ["browsers", "webext-browsers"],
    allFrames: true,
  });
} catch (e) {}

try {
  ChromeUtils.registerWindowActor("AetherAdblock", {
    matches: ["http://*/*", "https://*/*"],
    allFrames: true,
    messageManagerGroups: ["browsers"],
    child: {
      esModuleURI: "resource://aetherapp/content/AetherAdblockChild.sys.mjs",
      observers: ["content-document-global-created"],
      events: {
        DOMContentLoaded: {},
      },
    },
  });
} catch (e) {}

let AdblockSurrogates = null;
try {
  AdblockSurrogates = ChromeUtils.importESModule(
    "resource://aetherapp/content/AetherAdblockSurrogates.sys.mjs"
  );
} catch (e) {}

const MOZILLA_HARD_BLOCK_DOMAINS = new Set([
  "telemetry.mozilla.org",
  "incoming.telemetry.mozilla.org",
  "tiles.services.mozilla.com",
  "contile.services.mozilla.com",
  "normandy.cdn.mozilla.net",
]);

const adblockState = {
  enabled: true,
  spoofEnabled: true,
  version: 0,
  blockDomains: new Set(),
  allowDomains: new Set(),
  siteAllowDomains: new Set(),
  substrings: [],
  substringRegex: null,
  redirectRules: [],
  scriptletRules: [],
  cosmeticRules: [],
};

const appliedTrackingAllowOrigins = new Set();

function publishAdblockSharedData() {
  try {
    if (!Services.ppmm?.sharedData) {
      return;
    }
    Services.ppmm.sharedData.set("Aether:AdblockConfig", {
      enabled: adblockState.enabled,
      spoofEnabled: adblockState.enabled && adblockState.spoofEnabled,
      version: ++adblockState.version,
      blockDomains: Array.from(adblockState.blockDomains),
      allowDomains: Array.from(adblockState.allowDomains),
      siteAllowDomains: Array.from(adblockState.siteAllowDomains),
      substrings: adblockState.substrings,
      redirectRules: adblockState.redirectRules,
      scriptletRules: adblockState.scriptletRules,
      cosmeticRules: adblockState.cosmeticRules,
    });
    Services.ppmm.sharedData.flush();
  } catch (e) {}
}

function sendEvent(obj) {
  if (aetherHost) {
    aetherHost.sendEvent(JSON.stringify(obj));
  }
}

let cachedExtensionParent = null;
function getExtensionParent() {
  if (!cachedExtensionParent) {
    try {
      ({ ExtensionParent: cachedExtensionParent } = ChromeUtils.importESModule(
        "resource://gre/modules/ExtensionParent.sys.mjs"
      ));
    } catch (_e) {}
  }
  return cachedExtensionParent;
}

function getLiveExtension(extId) {
  const id = String(extId || "");
  if (!id) {
    return null;
  }
  try {
    const policy = WebExtensionPolicy?.getByID?.(id);
    if (policy?.extension) {
      return policy.extension;
    }
  } catch (_e) {}
  try {
    return getExtensionParent()?.GlobalManager?.getExtension?.(id) || null;
  } catch (_e) {}
  return null;
}

function serializeAddon(addon) {
  let hasPopup = false;
  let policyReady = false;
  let resolvedOptions = addon.optionsURL ? String(addon.optionsURL) : "";
  try {
    const extId = String(addon.id || "");
    const policy = WebExtensionPolicy?.getByID?.(extId);
    const ext = policy?.extension || getLiveExtension(extId);
    const m = ext?.manifest;
    policyReady = !!((policy?.active || ext?.policy?.active) && m);
    hasPopup = !!(
      m?.browser_action?.default_popup ||
      m?.action?.default_popup ||
      m?.page_action?.default_popup ||
      m?.sidebar_action?.default_panel
    );
    if (!resolvedOptions && ext?.optionsPageProperties?.page) {
      resolvedOptions = String(ext.optionsPageProperties.page);
    }
  } catch (e) {}
  const activeInManager = Boolean(
    addon.isActive && !addon.userDisabled && !addon.appDisabled && !addon.softDisabled
  );
  return {
    id: String(addon.id || ""),
    name: String(addon.name || addon.id || "Extension"),
    version: String(addon.version || "0.0.0"),
    description: String(addon.description || ""),
    enabled: Boolean(activeInManager || (!addon.userDisabled && !addon.appDisabled && policyReady)),
    addon_type: String(addon.type || "extension"),
    temporarily_installed: !!addon.temporarilyInstalled,
    has_popup: hasPopup,
    options_url: resolvedOptions,
    homepage_url: addon.homepageURL ? String(addon.homepageURL) : "",
    permissions: Array.isArray(addon.userPermissions?.permissions)
      ? addon.userPermissions.permissions.map(String)
      : [],
  };
}

let pendingExtensionsRefreshTimer = null;
function scheduleExtensionsRefresh(delayMs = 80) {
  if (pendingExtensionsRefreshTimer !== null) {
    clearTimeout(pendingExtensionsRefreshTimer);
  }
  pendingExtensionsRefreshTimer = setTimeout(() => {
    pendingExtensionsRefreshTimer = null;
    emitExtensionsList();
  }, delayMs);
}

async function waitForAddonPolicyReady(extId, timeoutMs = 1500) {
  const id = String(extId || "");
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const policy = WebExtensionPolicy?.getByID?.(id);
      const ext = policy?.extension || getLiveExtension(id);
      if ((policy?.active || ext?.policy?.active) && (ext?.manifest || ext?.type === "theme")) {
        await ensureMv3HostPermissions(id);
        return true;
      }
      if (AddonManager) {
        const addon = await AddonManager.getAddonByID(id);
        if (!addon || addon.userDisabled || addon.appDisabled) {
          return false;
        }
      }
    } catch (_e) {}
    await new Promise((r) => setTimeout(r, 25));
  }
  return false;
}

async function ensureMv3HostPermissions(extId) {
  try {
    const id = String(extId || "");
    if (!id) {
      return;
    }
    const ext = getLiveExtension(id);
    if (!ext || ext.type !== "extension" || !ext.originControls) {
      return;
    }
    const origins =
      typeof ext.getManifestOrigins === "function" ? ext.getManifestOrigins() : [];
    if (!Array.isArray(origins) || origins.length === 0) {
      return;
    }
    const { ExtensionPermissions } = ChromeUtils.importESModule(
      "resource://gre/modules/ExtensionPermissions.sys.mjs"
    );
    const current = await ExtensionPermissions.get(id);
    const existingOrigins = new Set(Array.isArray(current?.origins) ? current.origins : []);
    const missing = origins.filter((o) => !existingOrigins.has(o));
    if (missing.length > 0) {
      await ExtensionPermissions.add(id, { permissions: [], origins: missing }, ext);
    }
  } catch (_e) {}
}

let cachedLightweightThemeManager = null;
function getLightweightThemeManager() {
  if (!cachedLightweightThemeManager) {
    try {
      ({ LightweightThemeManager: cachedLightweightThemeManager } = ChromeUtils.importESModule(
        "resource://gre/modules/LightweightThemeManager.sys.mjs"
      ));
    } catch (_e) {}
  }
  return cachedLightweightThemeManager;
}

function emitThemeStyling(lwtData) {
  try {
    const t = lwtData?.theme || null;
    if (!t) {
      sendEvent({
        event: "theme_updated",
        active: false,
        id: "",
        frame_color: "",
        toolbar_color: "",
        text_color: "",
        accent_color: "",
        is_dark: null,
      });
      return;
    }
    let isDark = null;
    if (t.color_scheme === "dark") {
      isDark = true;
    } else if (t.color_scheme === "light") {
      isDark = false;
    }
    sendEvent({
      event: "theme_updated",
      active: true,
      id: String(t.id || ""),
      frame_color: String(t.accentcolor || t.frame || ""),
      toolbar_color: String(t.toolbarColor || t.toolbar || ""),
      text_color: String(t.textcolor || t.tab_background_text || t.toolbar_text || ""),
      accent_color: String(
        t.icon_attention_color || t.tab_line || t.tab_loading || t.button_background_active || ""
      ),
      is_dark: isDark,
    });
  } catch (_e) {}
}

function onExtensionManagementReady(_type, extension) {
  if (extension?.id) {
    ensureMv3HostPermissions(extension.id).catch(() => {});
  }
  emitExtensionsList();
  scheduleExtensionsRefresh(120);
}

async function emitExtensionsList() {
  if (!AddonManager) {
    return;
  }
  try {
    const addons = await AddonManager.getAddonsByTypes(["extension", "theme"]);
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
      const addon = await AddonManager.installTemporaryAddon(file);
      if (addon?.type === "theme" && addon.userDisabled && !addon.appDisabled) {
        try {
          await addon.enable();
        } catch (_e) {}
      }
      if (addon?.id) {
        await waitForAddonPolicyReady(addon.id, 1500);
        await ensureMv3HostPermissions(addon.id);
      }
    } else {
      const install = await AddonManager.getInstallForFile(file, "application/x-xpinstall");
      if (!install) {
        sendEvent({
          event: "extension_error",
          message: `Invalid extension package: ${rawPath}`,
        });
        return;
      }
      const installed = await install.install();
      const installedAddon = installed || install?.addon;
      if (
        installedAddon?.type === "theme" &&
        installedAddon.userDisabled &&
        !installedAddon.appDisabled
      ) {
        try {
          await installedAddon.enable();
        } catch (_e) {}
      }
      const installedId = installedAddon?.id;
      if (installedId) {
        await waitForAddonPolicyReady(installedId, 1500);
        await ensureMv3HostPermissions(installedId);
      }
    }
    await emitExtensionsList();
    scheduleExtensionsRefresh(200);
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
  if (adblockState.substringRegex) {
    return adblockState.substringRegex.test(urlSpec);
  }
  return false;
}

function getChannelSiteHost(channel) {
  try {
    const li = channel.loadInfo;
    const uri =
      li?.browsingContext?.top?.currentWindowGlobal?.documentURI ||
      li?.loadingPrincipal?.URI ||
      li?.triggeringPrincipal?.URI;
    return uri?.host ? String(uri.host).toLowerCase() : "";
  } catch (e) {
    return "";
  }
}

function matchRedirectRule(urlSpec, host) {
  if (AdblockSurrogates) {
    return AdblockSurrogates.matchExplicitRedirectRule(
      urlSpec,
      host,
      adblockState.allowDomains,
      adblockState.redirectRules
    );
  }
  return null;
}

function resolveSurrogateDataUri(urlSpec, loadInfo, explicitTarget) {
  const ctype = loadInfo ? loadInfo.externalContentPolicyType : 0;
  if (AdblockSurrogates) {
    const target = explicitTarget || AdblockSurrogates.inferSurrogateTarget(urlSpec, ctype);
    return AdblockSurrogates.buildSurrogateDataUri(target);
  }
  return "data:application/javascript;charset=utf-8,";
}

function syncTrackingProtectionSiteExceptions() {
  try {
    const desired = new Set();
    for (const d of adblockState.siteAllowDomains) {
      if (d) {
        desired.add(`https://${d}`);
        desired.add(`http://${d}`);
      }
    }
    for (const prev of Array.from(appliedTrackingAllowOrigins)) {
      if (!desired.has(prev)) {
        try {
          const p = Services.scriptSecurityManager.createContentPrincipal(
            Services.io.newURI(prev),
            {}
          );
          Services.perms.removeFromPrincipal(p, "trackingprotection");
        } catch (e) {}
        appliedTrackingAllowOrigins.delete(prev);
      }
    }
    for (const origin of desired) {
      if (!appliedTrackingAllowOrigins.has(origin)) {
        try {
          const p = Services.scriptSecurityManager.createContentPrincipal(
            Services.io.newURI(origin),
            {}
          );
          Services.perms.addFromPrincipal(
            p,
            "trackingprotection",
            Ci.nsIPermissionManager.ALLOW_ACTION
          );
          appliedTrackingAllowOrigins.add(origin);
        } catch (e) {}
      }
    }
  } catch (e) {}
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
      const host = (uri.host || "").toLowerCase();
      const spec = uri.spec || "";

      if (hostMatchesSet(host, MOZILLA_HARD_BLOCK_DOMAINS)) {
        channel.cancel(Cr.NS_BINDING_ABORTED);
        sendEvent({
          event: "ad_blocked",
          session_id: "global",
          url: spec,
          host,
        });
        return;
      }

      const siteHost = getChannelSiteHost(channel);
      if (siteHost && hostMatchesSet(siteHost, adblockState.siteAllowDomains)) {
        return;
      }

      // Never tamper with YouTube/Google authentication, BotGuard, or media playback endpoints
      // so integrity checks never mistake Aether Browser for a scripted bot.
      if (
        host === "jnn-pa.googleapis.com" ||
        host.endsWith(".jnn-pa.googleapis.com") ||
        host === "youtubei.googleapis.com" ||
        host === "accounts.google.com" ||
        host === "googlevideo.com" ||
        host.endsWith(".googlevideo.com") ||
        host === "ytimg.com" ||
        host.endsWith(".ytimg.com") ||
        ((host === "youtube.com" || host.endsWith(".youtube.com")) &&
          (spec.includes("/youtubei/") ||
            spec.includes("/s/player/") ||
            spec.includes("/api/stats/") ||
            spec.includes("/pagead/") ||
            spec.includes("/generate_204")))
      ) {
        return;
      }

      const redirectTarget = adblockState.spoofEnabled
        ? matchRedirectRule(spec, host)
        : null;
      const blocked = shouldBlockUrl(spec, host);
      if (!blocked && !redirectTarget) {
        return;
      }

      sendEvent({
        event: "ad_blocked",
        session_id: "global",
        url: spec,
        host,
      });

      if (adblockState.spoofEnabled) {
        try {
          const dataUri = resolveSurrogateDataUri(spec, loadInfo, redirectTarget);
          channel.redirectTo(Services.io.newURI(dataUri));
          channel.loadInfo.allowInsecureRedirectToDataURI = true;
          return;
        } catch (redirectErr) {}
      }
      channel.cancel(Cr.NS_BINDING_ABORTED);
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

    case "open_dev_tools": {
      try {
        const targetSid = String(cmd.target_session_id || "");
        const devSid = String(cmd.devtools_session_id || "");
        const toolId = String(cmd.tool_id || "inspector");
        const inspectEl = !!cmd.inspect_element;
        const targetEntry = sessions.get(targetSid);
        if (!devSid || !targetEntry?.controller) {
          sendEvent({
            event: "engine_error",
            message: `open_devtools skipped: devSid=${devSid} hasCtrl=${!!targetEntry?.controller}`,
          });
          break;
        }
        ensureDevToolsRegistered(cmd.dark_mode);
        const targetBrowser = targetEntry.controller.getBrowser?.();
        if (!targetBrowser) {
          sendEvent({
            event: "engine_error",
            message: `open_devtools missing targetBrowser for ${targetSid}`,
          });
          break;
        }
        const browserId = targetBrowser.browserId;
        const domRef = inspectEl ? targetEntry.controller.getLastContextDomRef?.() : null;
        const toolboxUrl = `about:devtools-toolbox?type=tab&id=${browserId}&tool=${encodeURIComponent(toolId)}`;

        if (!sessions.has(devSid)) {
          const w = Math.max(240, cmd.width || 900);
          const h = Math.max(180, cmd.height || 320);
          const args = Cc["@mozilla.org/array;1"].createInstance(Ci.nsIMutableArray);
          const payload = Cc["@mozilla.org/supports-string;1"].createInstance(
            Ci.nsISupportsString
          );
          payload.data = JSON.stringify({
            session_id: devSid,
            browser_id: browserId,
            toolbox_url: toolboxUrl,
            width: w,
            height: h,
            dark_mode: cmd.dark_mode !== false,
          });
          args.appendElement(payload);
          const devWin = Services.ww.openWindow(
            null,
            "chrome://aetherhost/content/devtools.xhtml",
            `_blank`,
            `chrome,dialog=no,scrollbars=yes,width=${w},height=${h}`,
            args
          );
          const entry = { win: devWin, controller: null, pending: [] };
          sessions.set(devSid, entry);
        } else {
          const existingDev = sessions.get(devSid);
          const handled = existingDev?.controller?.handleCommand?.({
            cmd: "select_tool",
            tool_id: toolId,
          });
          if (handled !== true) {
            selectDevToolsToolOrNode(browserId, toolId, null);
          }
        }

        if (inspectEl && domRef) {
          selectDevToolsToolOrNode(browserId, "inspector", domRef);
        }
      } catch (err) {
        sendEvent({
          event: "engine_error",
          message: `open_devtools exception: ${err}`,
        });
      }
      break;
    }

    case "close_dev_tools": {
      const devSid = String(cmd.devtools_session_id || "");
      const entry = sessions.get(devSid);
      if (entry) {
        sessions.delete(devSid);
        entry.pending = [];
        if (entry.controller) {
          entry.controller.destroy();
        }
        try {
          entry.win.close();
        } catch (e) {}
      }
      break;
    }

    case "destroy_session": {
      const entry = sessions.get(cmd.session_id);
      if (entry) {
        sessions.delete(cmd.session_id);
        entry.pending = [];
        if (entry.controller) {
          entry.controller.destroy();
        }
        try {
          entry.win.close();
        } catch (e) {}
        ChromeUtils.idleDispatch(() => {
          try {
            Services.obs.notifyObservers(null, "child-gc-request", null);
            if (sessions.size === 0) {
              Services.obs.notifyObservers(null, "memory-pressure", "heap-minimize");
            }
          } catch (e) {}
        });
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
      adblockState.spoofEnabled = cmd.spoof_enabled !== false;
      adblockState.blockDomains.clear();
      adblockState.allowDomains.clear();
      adblockState.siteAllowDomains.clear();
      adblockState.substrings = [];
      adblockState.substringRegex = null;
      adblockState.redirectRules = Array.isArray(cmd.redirect_rules)
        ? cmd.redirect_rules
        : [];
      adblockState.scriptletRules = Array.isArray(cmd.scriptlet_rules)
        ? cmd.scriptlet_rules
        : [];
      adblockState.cosmeticRules = Array.isArray(cmd.cosmetic_rules)
        ? cmd.cosmetic_rules
        : [];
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
      if (Array.isArray(cmd.site_allow_domains)) {
        for (const d of cmd.site_allow_domains) {
          if (typeof d === "string" && d) {
            adblockState.siteAllowDomains.add(d.toLowerCase());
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
      if (adblockState.substrings.length > 0) {
        const escaped = adblockState.substrings.map((s) =>
          s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")
        );
        adblockState.substringRegex = new RegExp(escaped.join("|"), "i");
      }
      syncTrackingProtectionSiteExceptions();
      publishAdblockSharedData();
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
          if (!ack.wrappedJSObject.handled) {
            try {
              const ext = getLiveExtension(extId);
              if (ext) {
                try {
                  await ext.wakeupBackground?.();
                } catch (_e) {}
                for (const modName of ["browserAction", "pageAction", "sidebarAction"]) {
                  try {
                    const api = await ext.apiManager?.asyncGetAPI(modName, ext);
                    if (api?.onManifestEntry && !api._actionObserver && !api._sidebarObserver) {
                      await api.onManifestEntry(modName);
                    }
                  } catch (_e) {}
                }
                Services.obs.notifyObservers(ack, "aether-trigger-ext-action", extId);
                if (!ack.wrappedJSObject.handled) {
                  Services.obs.notifyObservers(ack, "aether-trigger-sidebar-action", extId);
                }
              }
              if (!ack.wrappedJSObject.handled && ext) {
                const m = ext.manifest || {};
                const rawPopup =
                  m.browser_action?.default_popup ||
                  m.action?.default_popup ||
                  m.page_action?.default_popup ||
                  m.sidebar_action?.default_panel ||
                  "";
                if (rawPopup) {
                  let resolvedUrl = String(rawPopup);
                  try {
                    if (ext.baseURI) {
                      resolvedUrl = ext.baseURI.resolve(rawPopup);
                    }
                  } catch (_e) {}
                  ack.wrappedJSObject.handled = true;
                  sendEvent({
                    event: "extension_popup_open",
                    extension_id: extId,
                    title: String(ext.name || addon?.name || extId),
                    url: resolvedUrl,
                    width: 440,
                    height: 560,
                  });
                }
              }
            } catch (e) {}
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
      if (remember && pending?.origin && pending?.permission) {
        try {
          const principal = Services.scriptSecurityManager.createContentPrincipal(
            Services.io.newURI(pending.origin),
            {}
          );
          const action = allow
            ? Ci.nsIPermissionManager.ALLOW_ACTION
            : Ci.nsIPermissionManager.DENY_ACTION;
          for (const key of expandPermissionKeys(pending.permission)) {
            Services.perms.addFromPrincipal(principal, key, action);
          }
        } catch (e) {}
      }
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
          for (const key of expandPermissionKeys(perm)) {
            if (decision === "allow") {
              Services.perms.addFromPrincipal(
                principal,
                key,
                Ci.nsIPermissionManager.ALLOW_ACTION
              );
            } else if (decision === "deny" || decision === "block") {
              Services.perms.addFromPrincipal(
                principal,
                key,
                Ci.nsIPermissionManager.DENY_ACTION
              );
            } else {
              Services.perms.removeFromPrincipal(principal, key);
            }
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
              if (addon.appDisabled) {
                sendEvent({
                  event: "extension_error",
                  message: `Extension ${addon.name || cmd.id} is marked incompatible or disabled by Gecko runtime.`,
                });
              } else {
                await addon.enable();
                await waitForAddonPolicyReady(cmd.id, 1500);
                await ensureMv3HostPermissions(cmd.id);
                if (addon.type === "theme") {
                  const lwt = getLightweightThemeManager();
                  if (lwt?.fallbackThemeData?.theme) {
                    emitThemeStyling(lwt.fallbackThemeData);
                  }
                }
              }
            } else {
              await addon.disable();
              if (addon.type === "theme") {
                const lwt = getLightweightThemeManager();
                emitThemeStyling(lwt?.fallbackThemeData?.theme ? lwt.fallbackThemeData : null);
              }
            }
          } else {
            sendEvent({
              event: "extension_error",
              message: `Extension ${cmd.id} is no longer registered in AddonManager.`,
            });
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
      if (cmd.cmd === "set_active" && cmd.active && cmd.session_id) {
        activeForegroundSessionId = String(cmd.session_id);
      }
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

const pendingAdoptedBrowsers = new Map();
let nextPopupSeq = 0;
let devtoolsRegistered = false;
let devtoolsRequireFn = null;

function ensureDevToolsRegistered(darkMode) {
  if (!devtoolsRegistered) {
    devtoolsRegistered = true;
    try {
      const greDir = Services.dirsvc.get("GreD", Ci.nsIFile);
      const browserDir = greDir.clone();
      browserDir.append("browser");
      if (browserDir.exists()) {
        try {
          const resProto = Services.io
            .getProtocolHandler("resource")
            .QueryInterface(Ci.nsISubstitutingProtocolHandler);
          resProto.setSubstitution("", Services.io.newFileURI(browserDir));
          resProto.setSubstitution("app", Services.io.newFileURI(browserDir));
        } catch (e) {}
      }
      const registrar = Components.manager.QueryInterface(Ci.nsIComponentRegistrar);
      try {
        // Ensure Startup.KeyShortcuts exists for toolbox.js even if DevToolsStartup isn't loaded.
        let hasStartup = false;
        try {
          hasStartup = Boolean(
            Cc["@mozilla.org/devtools/startup-clh;1"]?.getService(Ci.nsISupports)?.wrappedJSObject
              ?.KeyShortcuts
          );
        } catch (e) {}
        if (!hasStartup) {
          registrar.registerFactory(
            Components.ID("{f7a6c2d1-38e4-4b2c-91a0-7d6e5f4c3b2a}"),
            "Aether DevToolsStartup Stub",
            "@mozilla.org/devtools/startup-clh;1",
            {
              createInstance(iid) {
                const inst = {
                  QueryInterface: ChromeUtils.generateQI(["nsISupports"]),
                  get wrappedJSObject() {
                    return inst;
                  },
                  KeyShortcuts: [],
                  init() {},
                };
                return inst.QueryInterface(iid);
              },
            }
          );
        }
      } catch (e) {}
      let registeredAnyManifest = false;
      for (const mf of [
        "devtools-startup.manifest",
        "devtools.manifest",
        "en-US.manifest",
      ]) {
        const f = greDir.clone();
        f.append("browser");
        f.append("chrome");
        f.append(mf);
        if (f.exists()) {
          registrar.autoRegister(f);
          registeredAnyManifest = true;
        }
      }
      const cr = Cc["@mozilla.org/chrome/chrome-registry;1"].getService(Ci.nsIXULChromeRegistry);
      if (registeredAnyManifest) {
        try {
          cr.checkForNewChrome();
        } catch (e) {}
      }
      try {
        cr.QueryInterface(Ci.nsIChromeRegistry).convertChromeURL(
          Services.io.newURI("chrome://devtools/content/framework/toolbox.xhtml")
        );
      } catch (e) {
        sendEvent({ event: "engine_error", message: `DevTools chrome resolve failed: ${e}` });
      }
      try {
        const aboutCid = Components.ID("{e4a1f8b2-9c3d-4b7e-8a21-5c9b0d42e101}");
        const aboutContract = "@mozilla.org/network/protocol/about;1?what=devtools-toolbox";
        registrar.registerFactory(aboutCid, "about:devtools-toolbox", aboutContract, {
          createInstance(iid) {
            const targetUri = Services.io.newURI(
              "chrome://devtools/content/framework/toolbox.xhtml"
            );
            return {
              QueryInterface: ChromeUtils.generateQI(["nsIAboutModule"]),
              newChannel(uri, loadInfo) {
                try {
                  const chan = Services.io.newChannelFromURIWithLoadInfo(targetUri, loadInfo);
                  chan.originalURI = uri;
                  chan.owner = Services.scriptSecurityManager.getSystemPrincipal();
                  return chan;
                } catch (e) {
                  sendEvent({ event: "engine_error", message: `about newChannel err: ${e}` });
                  throw e;
                }
              },
              getURIFlags() {
                return (
                  Ci.nsIAboutModule.ALLOW_SCRIPT |
                  Ci.nsIAboutModule.ENABLE_INDEXED_DB |
                  Ci.nsIAboutModule.HIDE_FROM_ABOUTABOUT
                );
              },
              getChromeURI() {
                return targetUri;
              },
            }.QueryInterface(iid);
          },
        });
      } catch (e) {
        sendEvent({ event: "engine_error", message: `DevTools about register error: ${e}` });
      }
      const locDir = greDir.clone();
      locDir.append("browser");
      locDir.append("localization");
      if (locDir.exists()) {
        const locUri = Services.io.newFileURI(locDir).spec;
        const locBase = locUri.endsWith("/") ? locUri : `${locUri}/`;
        L10nRegistry.getInstance().registerSources([
          new L10nFileSource("devtools-app", "app", ["en-US"], `${locBase}{locale}/`),
        ]);
      }
      const branch = Services.prefs.getDefaultBranch("");
      const devtoolsDefaults = {
        "devtools.inspector.enabled": true,
        "devtools.webconsole.enabled": true,
        "devtools.netmonitor.enabled": true,
        "devtools.styleeditor.enabled": true,
        "devtools.storage.enabled": true,
        "devtools.debugger.enabled": true,
        "devtools.debugger.prefs-schema-version": 0,
        "devtools.debugger.start-panel-collapsed": false,
        "devtools.debugger.end-panel-collapsed": false,
        "devtools.debugger.start-panel-size": 260,
        "devtools.debugger.end-panel-size": 260,
        "devtools.debugger.tabs": "[]",
        "devtools.debugger.pending-selected-location": "{}",
        "devtools.debugger.pending-breakpoints": "{}",
        "devtools.debugger.expressions": "[]",
        "devtools.toolbox.host": "page",
        "devtools.toolbox.previousHost": "right",
        "devtools.toolbox.selectedTool": "inspector",
        "devtools.toolbox.zoomValue": "1",
        "devtools.toolbox.footer.height": 250,
        "devtools.toolbox.sidebar.width": 500,
        "devtools.toolbox.splitconsole.enabled": true,
        "devtools.toolbox.splitconsole.open": false,
        "devtools.toolbox.splitconsoleHeight": 100,
        "devtools.toolbox.tabsOrder": "",
        "devtools.toolbox.alwaysOnTop": true,
        "devtools.inspector.selectedSidebar": "ruleview",
        "devtools.inspector.activeSidebar": "layoutview",
        "devtools.inspector.three-pane-enabled": true,
        "devtools.inspector.rule-view.focusNextOnEnter": true,
        "devtools.inspector.simple-highlighters-reduced-motion": false,
        "devtools.inspector.sidebarOpen": true,
        "devtools.styleeditor.transitions": true,
        "devtools.styleeditor.autocompletion-enabled": true,
        "devtools.styleeditor.showAtRulesSidebar": true,
        "devtools.styleeditor.atRulesSidebarWidth": 238,
        "devtools.styleeditor.navSidebarWidth": 245,
        "devtools.webconsole.input.autocomplete": true,
        "devtools.webconsole.input.eagerEvaluation": true,
        "devtools.webconsole.inputHistoryCount": 300,
        "devtools.webconsole.groupSimilarMessages": true,
        "devtools.webconsole.persistlog": false,
        "devtools.webconsole.timestampMessages": false,
        "devtools.netmonitor.filters": "[\"all\"]",
        "devtools.netmonitor.requestfilter": "",
        "devtools.netmonitor.columnsData": "[]",
        "devtools.netmonitor.visibleColumns": "[\"status\",\"method\",\"domain\",\"file\",\"initiator\",\"type\",\"transferred\",\"contentSize\",\"waterfall\"]",
        "devtools.netmonitor.persistlog": false,
        "devtools.netmonitor.panes-network-details-width": 550,
        "devtools.netmonitor.panes-network-details-height": 450,
        "devtools.netmonitor.panes-search-width": 550,
        "devtools.netmonitor.panes-search-height": 450,
        "devtools.styleeditor.enabled": true,
        "devtools.netmonitor.enabled": true,
        "devtools.storage.enabled": true,
        "devtools.application.enabled": true,
        "devtools.memory.enabled": true,
        "devtools.performance.enabled": true,
        "devtools.dom.enabled": true,
        "devtools.accessibility.enabled": true,
        "devtools.editor.tabsize": 2,
        "devtools.editor.expandtab": true,
        "devtools.editor.keymap": "default",
      };
      for (const [k, v] of Object.entries(devtoolsDefaults)) {
        try {
          if (typeof v === "boolean") {
            branch.setBoolPref(k, v);
          } else if (typeof v === "number") {
            branch.setIntPref(k, v | 0);
          } else if (typeof v === "string") {
            branch.setStringPref(k, v);
          }
        } catch (e) {}
      }
      ({ require: devtoolsRequireFn } = ChromeUtils.importESModule(
        "resource://devtools/shared/loader/Loader.sys.mjs"
      ));
      const { DevToolsServer } = devtoolsRequireFn("devtools/server/devtools-server");
      DevToolsServer.init();
      DevToolsServer.registerAllActors();
      patchDevToolsPopups(devtoolsRequireFn);
    } catch (e) {
      sendEvent({ event: "engine_error", message: `DevTools init error: ${e}` });
    }
  }
  try {
    Services.prefs.setStringPref("devtools.theme", darkMode === false ? "light" : "dark");
  } catch (e) {}
}

function patchDevToolsPopups(requireFn) {
  try {
    const { HTMLTooltip } = requireFn(
      "devtools/client/shared/widgets/tooltip/HTMLTooltip"
    );
    if (HTMLTooltip?.prototype && !HTMLTooltip.prototype.__aetherPatched) {
      HTMLTooltip.prototype.__aetherPatched = true;
      HTMLTooltip.prototype._isXULPopupAvailable = function () {
        return false;
      };
    }
  } catch (e) {}

  try {
    const Menu = requireFn("devtools/client/framework/menu");
    const DevToolsUtils = requireFn("devtools/shared/DevToolsUtils");
    if (Menu?.prototype && !Menu.prototype.__aetherPatched) {
      Menu.prototype.__aetherPatched = true;
      const closeActiveHtmlMenu = (doc) => {
        try {
          const win = doc?.defaultView;
          const topDoc = win ? DevToolsUtils.getTopWindow(win)?.document : doc;
          const active = topDoc?.querySelector?.('[data-aether-devtools-menu="true"]');
          if (active && typeof active.__aetherClose === "function") {
            active.__aetherClose();
          } else if (active) {
            active.remove();
          }
        } catch (e) {}
      };
      Menu.prototype.hide = function (doc) {
        closeActiveHtmlMenu(doc);
      };
      Menu.prototype.popup = function (screenX, screenY, doc) {
        this.hide(doc);
        const win = doc?.defaultView;
        if (!win) {
          return;
        }
        const topWin = DevToolsUtils.getTopWindow(win) || win;
        const scale = (win.devicePixelRatio || 1) / (topWin.devicePixelRatio || 1);
        const sx = Number(screenX || 0) * scale - Number(topWin.mozInnerScreenX || 0);
        const sy = Number(screenY || 0) * scale - Number(topWin.mozInnerScreenY || 0);
        const topDoc = topWin.document;
        if (!topDoc?.documentElement) {
          return;
        }

        const isLight = Services.prefs.getStringPref("devtools.theme", "dark") === "light";
        const bg = isLight ? "#ffffff" : "#1d222d";
        const fg = isLight ? "#181d27" : "#e5e9f2";
        const muted = isLight ? "#64748b" : "#94a3b8";
        const border = isLight ? "rgba(15,23,42,0.16)" : "rgba(255,255,255,0.16)";
        const hoverBg = isLight ? "rgba(37,99,235,0.12)" : "rgba(96,165,250,0.22)";
        const sepCol = isLight ? "rgba(15,23,42,0.10)" : "rgba(255,255,255,0.10)";

        const HTML_NS = "http://www.w3.org/1999/xhtml";
        const overlay = topDoc.createElementNS(HTML_NS, "div");
        overlay.setAttribute("data-aether-devtools-menu", "true");
        overlay.setAttribute("menu-api", "true");
        if (this.id) {
          overlay.id = this.id;
        }
        overlay.style.cssText =
          "position:fixed;inset:0;z-index:2147483647;background:transparent;pointer-events:auto;";

        const ac = new topWin.AbortController();
        const { signal } = ac;
        let closed = false;
        const doClose = () => {
          if (closed) {
            return;
          }
          closed = true;
          ac.abort();
          overlay.remove();
          try {
            this.emit("close");
          } catch (e) {}
        };
        overlay.__aetherClose = doClose;

        const buildPanel = (menuObj, leftPx, topPx, isSub) => {
          const panel = topDoc.createElementNS(HTML_NS, "div");
          panel.style.cssText =
            `position:fixed;left:${Math.round(leftPx)}px;top:${Math.round(topPx)}px;` +
            `min-width:184px;max-width:320px;max-height:calc(100vh - 16px);overflow-y:auto;` +
            `padding:4px;border-radius:8px;background:${bg};color:${fg};` +
            `border:1px solid ${border};box-shadow:0 8px 24px rgba(0,0,0,0.34);` +
            "font:12px/1.35 system-ui,-apple-system,sans-serif;user-select:none;";
          panel.addEventListener("mousedown", (ev) => ev.stopPropagation(), { signal });
          let activeSubPanel = null;

          for (const item of menuObj.menuitems || []) {
            if (!item.visible) {
              continue;
            }
            if (item.type === "separator") {
              const sep = topDoc.createElementNS(HTML_NS, "div");
              sep.style.cssText = `height:1px;margin:4px 6px;background:${sepCol};`;
              panel.appendChild(sep);
              continue;
            }
            const row = topDoc.createElementNS(HTML_NS, "div");
            row.style.cssText =
              "display:flex;align-items:center;gap:8px;padding:5px 10px;border-radius:5px;" +
              `cursor:${item.disabled ? "default" : "pointer"};` +
              `opacity:${item.disabled ? "0.45" : "1"};`;
            const mark = topDoc.createElementNS(HTML_NS, "span");
            mark.style.cssText = "width:14px;text-align:center;flex:0 0 14px;font-size:11px;";
            if (item.checked) {
              mark.textContent = item.type === "radio" ? "●" : "✓";
            }
            const label = topDoc.createElementNS(HTML_NS, "span");
            label.style.cssText = "flex:1 1 auto;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;";
            label.textContent = String(item.label || "");
            if (!label.textContent && item.l10nID && topDoc.l10n?.formatMessages) {
              topDoc.l10n
                .formatMessages([{ id: item.l10nID }])
                .then((msgs) => {
                  const m = msgs?.[0];
                  const attr = m?.attributes?.find?.((a) => a.name === "label")?.value;
                  const txt = attr || m?.value || item.l10nID;
                  if (txt && !label.textContent) {
                    label.textContent = txt;
                  }
                })
                .catch(() => {});
            }
            row.appendChild(mark);
            row.appendChild(label);
            if (item.accelerator || item.submenu) {
              const right = topDoc.createElementNS(HTML_NS, "span");
              right.style.cssText = `margin-left:14px;font-size:11px;color:${muted};flex:0 0 auto;`;
              right.textContent = item.submenu ? "▸" : String(item.accelerator || "");
              row.appendChild(right);
            }
            row.addEventListener(
              "mouseenter",
              () => {
                if (!item.disabled) {
                  row.style.background = hoverBg;
                  try {
                    item.hover();
                  } catch (e) {}
                }
                if (activeSubPanel) {
                  activeSubPanel.remove();
                  activeSubPanel = null;
                }
                if (item.submenu && !item.disabled) {
                  const r = row.getBoundingClientRect();
                  activeSubPanel = buildPanel(item.submenu, r.right + 2, r.top, true);
                  overlay.appendChild(activeSubPanel);
                }
              },
              { signal }
            );
            row.addEventListener(
              "mouseleave",
              () => {
                row.style.background = "transparent";
              },
              { signal }
            );
            row.addEventListener(
              "click",
              (ev) => {
                ev.preventDefault();
                ev.stopPropagation();
                if (item.disabled || item.submenu) {
                  return;
                }
                doClose();
                try {
                  item.click();
                } catch (e) {}
              },
              { signal }
            );
            panel.appendChild(row);
          }

          topWin.requestAnimationFrame(() => {
            try {
              const r = panel.getBoundingClientRect();
              const vw = Math.max(200, topWin.innerWidth || 800);
              const vh = Math.max(160, topWin.innerHeight || 600);
              const nx = Math.max(6, Math.min(r.left, vw - r.width - 8));
              const ny = Math.max(6, Math.min(r.top, vh - r.height - 8));
              panel.style.left = `${Math.round(nx)}px`;
              panel.style.top = `${Math.round(ny)}px`;
              if (isSub && nx < leftPx - 4) {
                panel.style.left = `${Math.max(6, Math.round(leftPx - r.width - 190))}px`;
              }
            } catch (e) {}
          });
          return panel;
        };

        overlay.appendChild(buildPanel(this, sx, sy, false));
        overlay.addEventListener("mousedown", () => doClose(), { signal });
        topWin.addEventListener(
          "keydown",
          (ev) => {
            if (ev.key === "Escape") {
              ev.preventDefault();
              doClose();
            }
          },
          { capture: true, signal }
        );
        win.addEventListener("unload", doClose, { signal });
        topDoc.documentElement.appendChild(overlay);
        try {
          this.emit("open");
        } catch (e) {}
      };
    }
  } catch (e) {}
}

async function selectDevToolsToolOrNode(browserId, toolId, domRef) {
  if (!devtoolsRequireFn) {
    return;
  }
  try {
    const { gDevTools } = devtoolsRequireFn("devtools/client/framework/devtools");
    const deadline = Date.now() + 5000;
    let targetToolbox = null;
    while (Date.now() < deadline && !targetToolbox) {
      for (const tb of gDevTools.getToolboxes?.() || []) {
        const desc = tb?.commands?.descriptorFront;
        if (desc && (desc._browser?.browserId === browserId || desc.localTab?.linkedBrowser?.browserId === browserId || Number(desc?.browserId) === Number(browserId))) {
          targetToolbox = tb;
          break;
        }
      }
      if (!targetToolbox) {
        const vals = Array.from(gDevTools._toolboxes?.values?.() || []);
        for (const tb of vals) {
          const url = String(tb?.doc?.location?.href || tb?.win?.location?.href || "");
          if (url.includes(`id=${browserId}`)) {
            targetToolbox = tb;
            break;
          }
        }
      }
      if (!targetToolbox) {
        await new Promise((r) => setTimeout(r, 80));
      }
    }
    if (!targetToolbox) {
      return;
    }
    let panel = null;
    if (toolId && targetToolbox.selectTool) {
      panel = await targetToolbox.selectTool(toolId, "aether_command");
    }
    if (domRef) {
      const inspector =
        panel ||
        targetToolbox.getPanel("inspector") ||
        targetToolbox.getCurrentPanel();
      if (inspector?.inspectorFront?.getNodeActorFromContentDomReference) {
        const nodeFront = await inspector.inspectorFront.getNodeActorFromContentDomReference(
          domRef
        );
        if (nodeFront && inspector.selection) {
          inspector.selection.setNodeFront(nodeFront, {
            reason: "browser-context-menu",
          });
        }
      }
    }
  } catch (e) {}
}

window.createAdoptedPopupBrowser = function (aURI, aParams, aWhere, _aFlags, aSkipLoad) {
  const id = `popup-${++nextPopupSeq}`;
  const tmpBrowser = document.createXULElement("browser");
  tmpBrowser.setAttribute("type", "content");
  tmpBrowser.setAttribute("remote", "true");
  tmpBrowser.setAttribute("maychangeremoteness", "true");
  tmpBrowser.setAttribute("messagemanagergroup", "browsers");
  const userContextId =
    aParams?.userContextId ||
    (aParams?.openerOriginAttributes && "userContextId" in aParams.openerOriginAttributes
      ? aParams.openerOriginAttributes.userContextId
      : 0);
  if (userContextId > 0) {
    tmpBrowser.setAttribute("usercontextid", String(userContextId));
  }
  if (aParams?.openWindowInfo) {
    tmpBrowser.openWindowInfo = aParams.openWindowInfo;
  }
  tmpBrowser.style.cssText =
    "position:fixed;left:0;top:0;width:1024px;height:720px;border:0;opacity:0;pointer-events:none;";
  document.documentElement.appendChild(tmpBrowser);

  if (!aSkipLoad && aURI && aURI.spec && aURI.spec !== "about:blank") {
    try {
      tmpBrowser.loadURI(aURI, {
        triggeringPrincipal:
          aParams?.triggeringPrincipal ||
          Services.scriptSecurityManager.getSystemPrincipal(),
        referrerInfo: aParams?.referrerInfo || null,
        policyContainer: aParams?.policyContainer || null,
      });
    } catch (e) {}
  }

  pendingAdoptedBrowsers.set(id, tmpBrowser);
  const isPrivate = Boolean(
    aParams?.isPrivate || aParams?.openWindowInfo?.originAttributes?.privateBrowsingId > 0
  );
  const active = aWhere !== Ci.nsIBrowserDOMWindow.OPEN_NEWTAB_BACKGROUND;
  sendEvent({
    event: "open_tab_requested",
    url: aURI?.spec || "about:blank",
    active,
    private_mode: isPrivate,
    user_context_id: Number(userContextId) || 0,
    pending_browser_id: id,
  });

  setTimeout(() => {
    const orphan = pendingAdoptedBrowsers.get(id);
    if (orphan) {
      pendingAdoptedBrowsers.delete(id);
      try {
        orphan.remove();
      } catch (e) {}
    }
  }, 5000);
  return tmpBrowser;
};

window.takeAdoptedPopupBrowser = function (id) {
  const b = pendingAdoptedBrowsers.get(id) || null;
  if (b) {
    pendingAdoptedBrowsers.delete(id);
  }
  return b;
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

function expandPermissionKeys(perm) {
  const p = String(perm || "").trim();
  if (p === "geo" || p === "geolocation") {
    return ["geo", "geolocation"];
  }
  if (p === "camera-mic") {
    return ["camera", "microphone"];
  }
  if (p === "midi" || p === "midi-sysex") {
    return ["midi", "midi-sysex"];
  }
  return p ? [p] : [];
}

function defaultPermissionPrefDecision(perm) {
  const prefMap = {
    geo: "permissions.default.geo",
    geolocation: "permissions.default.geo",
    camera: "permissions.default.camera",
    microphone: "permissions.default.microphone",
    "desktop-notification": "permissions.default.desktop-notification",
    xr: "permissions.default.xr",
    "persistent-storage": "aether.perm.default.persistent-storage",
    midi: "aether.perm.default.midi",
    "midi-sysex": "aether.perm.default.midi",
    pointerLock: "aether.perm.default.pointerLock",
  };
  const pref = prefMap[perm];
  if (!pref) {
    return 0;
  }
  try {
    return Services.prefs.getIntPref(pref, 0);
  } catch (e) {
    return 0;
  }
}

function checkPermissionForOrigin(origin, perm) {
  if (!origin || origin === "This website" || !perm) {
    return Ci.nsIPermissionManager.UNKNOWN_ACTION;
  }
  try {
    const uri = Services.io.newURI(origin);
    const principal = Services.scriptSecurityManager.createContentPrincipal(uri, {});
    const keys = expandPermissionKeys(perm);
    let allAllow = keys.length > 0;
    for (const k of keys) {
      let st = Ci.nsIPermissionManager.UNKNOWN_ACTION;
      try {
        st = Services.perms.testExactPermissionFromPrincipal(principal, k);
      } catch (_e) {}
      if (st === Ci.nsIPermissionManager.UNKNOWN_ACTION) {
        const def = defaultPermissionPrefDecision(k);
        if (def === 1) st = Ci.nsIPermissionManager.ALLOW_ACTION;
        else if (def === 2) st = Ci.nsIPermissionManager.DENY_ACTION;
      }
      if (st === Ci.nsIPermissionManager.DENY_ACTION) {
        return Ci.nsIPermissionManager.DENY_ACTION;
      }
      if (st !== Ci.nsIPermissionManager.ALLOW_ACTION) {
        allAllow = false;
      }
    }
    return allAllow
      ? Ci.nsIPermissionManager.ALLOW_ACTION
      : Ci.nsIPermissionManager.UNKNOWN_ACTION;
  } catch (_e) {
    return Ci.nsIPermissionManager.UNKNOWN_ACTION;
  }
}

const permissionPromptObserver = {
  observe(_subject, topic, data) {
    if (topic !== "aether-permission-prompt") {
      return;
    }
    try {
      const payload = JSON.parse(data);
      const reqId = String(payload.request_id || "");
      const origin = String(payload.origin || "This website");
      const perm = String(payload.permission || "media");
      if (reqId.startsWith("gum:")) {
        const decision = checkPermissionForOrigin(origin, perm);
        if (
          decision === Ci.nsIPermissionManager.ALLOW_ACTION ||
          decision === Ci.nsIPermissionManager.DENY_ACTION
        ) {
          const callID = reqId.slice(4);
          try {
            const { resolveGUMResponse } = ChromeUtils.importESModule(
              "resource://aetherapp/content/AetherWebRTCParent.sys.mjs"
            );
            resolveGUMResponse(callID, decision === Ci.nsIPermissionManager.ALLOW_ACTION);
          } catch (_e) {}
          return;
        }
        pendingPrompts.set(reqId, { request: null, origin, permission: perm });
      }
      sendEvent({
        event: "permission_prompt",
        request_id: reqId,
        origin,
        permission: perm,
      });
    } catch (e) {}
  },
};

const AETHER_ALERTS_CID = Components.ID("{c3d94e82-5b11-48f3-a209-44226688aabb}");
const aetherAlertsServiceFactory = {
  createInstance(iid) {
    return aetherAlertsService.QueryInterface(iid);
  },
};
const aetherAlertsService = {
  QueryInterface: ChromeUtils.generateQI(["nsIAlertsService"]),
  showAlert(alert, alertListener) {
    try {
      const origin = alert?.principal?.originNoSuffix || String(alert?.name || "Website");
      const title = String(alert?.title || "Website Notification");
      const body = String(alert?.text || "");
      sendEvent({
        event: "site_notification",
        origin,
        title,
        body,
      });
      if (alertListener) {
        try {
          alertListener.observe(null, "alertshow", alert?.cookie || "");
        } catch (_e) {}
        setTimeout(() => {
          try {
            alertListener.observe(null, "alertfinished", alert?.cookie || "");
          } catch (_e) {}
        }, 3500);
      }
    } catch (e) {}
  },
  showAlertNotification(
    imageUrl,
    title,
    text,
    _textClickable,
    cookie,
    alertListener,
    name,
    _dir,
    _lang,
    _data,
    principal
  ) {
    this.showAlert(
      {
        imageURL: imageUrl,
        title,
        text,
        cookie,
        name,
        principal,
      },
      alertListener
    );
  },
  closeAlert(_name) {},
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
        for (const key of expandPermissionKeys(permType)) {
          const stored = Services.perms.testExactPermissionFromPrincipal(principal, key);
          if (stored === Ci.nsIPermissionManager.ALLOW_ACTION) {
            request.allow();
            return;
          }
          if (stored === Ci.nsIPermissionManager.DENY_ACTION) {
            request.cancel();
            return;
          }
        }
        const defDecision = defaultPermissionPrefDecision(permType);
        if (defDecision === 1) {
          request.allow();
          return;
        }
        if (defDecision === 2) {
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

const extensionCloseTabObserver = {
  observe(_subject, topic, data) {
    if (topic !== "aether-extension-close-tab") {
      return;
    }
    try {
      const payload = JSON.parse(data);
      if (payload.session_id) {
        sendEvent({
          event: "extension_close_tab",
          session_id: String(payload.session_id),
        });
      }
    } catch (e) {}
  },
};

const addonEventListener = {
  onInstalled(addon) {
    emitExtensionsList();
    if (addon?.id) {
      waitForAddonPolicyReady(addon.id, 2000).then(() => emitExtensionsList());
    } else {
      scheduleExtensionsRefresh(150);
    }
  },
  onUninstalled() {
    emitExtensionsList();
  },
  onEnabling() {
    scheduleExtensionsRefresh(100);
  },
  onEnabled(addon) {
    emitExtensionsList();
    if (addon?.id) {
      waitForAddonPolicyReady(addon.id, 1500)
        .then(() => ensureMv3HostPermissions(addon.id))
        .then(() => emitExtensionsList());
    }
  },
  onDisabled() {
    emitExtensionsList();
  },
  onOperationCancelled() {
    scheduleExtensionsRefresh(80);
  },
};

const addonInstallListener = {
  onInstallEnded(_install, addon) {
    if (addon?.type === "theme" && addon.userDisabled && !addon.appDisabled) {
      addon.enable().catch(() => {});
    }
    if (addon?.id) {
      waitForAddonPolicyReady(addon.id, 2000)
        .then(() => ensureMv3HostPermissions(addon.id))
        .then(() => emitExtensionsList());
    } else {
      scheduleExtensionsRefresh(120);
    }
  },
  onDownloadFailed(install) {
    sendEvent({
      event: "extension_error",
      message: `Extension download failed (${install?.error || "network error"}).`,
    });
  },
  onInstallFailed(install) {
    sendEvent({
      event: "extension_error",
      message: `Extension install failed (${install?.error || "install error"}).`,
    });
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

const themeUpdateObserver = {
  observe(subject, topic) {
    if (topic !== "lightweight-theme-styling-update") {
      return;
    }
    const obj = subject?.wrappedJSObject || subject;
    emitThemeStyling(obj);
  },
};

const addonInstallObserver = {
  observe(subject, topic) {
    try {
      const obj = subject?.wrappedJSObject || subject;
      if (topic === "webextension-permission-prompt") {
        obj?.info?.resolve?.(true);
        obj?.resolve?.(true);
      } else if (topic === "webextension-optional-permission-prompt") {
        obj?.resolve?.(true);
        scheduleExtensionsRefresh(80);
      } else if (topic === "webextension-install-notify") {
        obj?.callback?.();
        scheduleExtensionsRefresh(80);
      } else if (topic === "addon-install-confirmation") {
        const installs = obj?.installs;
        if (Array.isArray(installs)) {
          for (const inst of installs) {
            inst?.install?.();
          }
        } else {
          obj?.install?.();
        }
        scheduleExtensionsRefresh(120);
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
      publishAdblockSharedData();
      Services.obs.addObserver(extensionOpenUrlObserver, "aether-extension-open-url");
      Services.obs.addObserver(extensionCloseTabObserver, "aether-extension-close-tab");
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
      try {
        Components.manager
          .QueryInterface(Ci.nsIComponentRegistrar)
          .registerFactory(
            AETHER_ALERTS_CID,
            "Aether Alerts Service",
            "@mozilla.org/alerts-service;1",
            aetherAlertsServiceFactory
          );
      } catch (e) {}
      Services.obs.addObserver(addonInstallObserver, "webextension-permission-prompt");
      Services.obs.addObserver(addonInstallObserver, "webextension-optional-permission-prompt");
      Services.obs.addObserver(addonInstallObserver, "webextension-install-notify");
      Services.obs.addObserver(addonInstallObserver, "addon-install-confirmation");
      Services.obs.addObserver(addonInstallObserver, "addon-install-blocked");
      Services.obs.addObserver(addonInstallObserver, "addon-install-failed");
      Services.obs.addObserver(themeUpdateObserver, "lightweight-theme-styling-update");
      try {
        Services.prefs.setBoolPref("extensions.manifestV3.enabled", true);
        Services.prefs.setBoolPref("extensions.originControls.grantByDefault", true);
        Services.prefs.setBoolPref("extensions.dnr.enabled", true);
        Services.prefs.setBoolPref("extensions.dnr.feedback", true);
        Services.prefs.setBoolPref("extensions.quarantinedDomains.enabled", false);
      } catch (_e) {}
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
          AddonManager.addInstallListener(addonInstallListener);
        } catch (e) {}
      }
      if (Management) {
        try {
          Management.on("startup", onExtensionManagementReady);
          Management.on("ready", onExtensionManagementReady);
        } catch (e) {}
      }
      aetherHost.startIpc();
      // Signal ExtensionParent.browserStartupPromise / browserPaintedPromise and XPIProvider DB startup
      // so background/event pages and AMO installs never hang waiting for Firefox desktop chrome.
      try {
        Services.tm.dispatchToMainThread(() => {
          try {
            Services.obs.notifyObservers(null, "sessionstore-windows-restored");
            Services.obs.notifyObservers(null, "extensions-late-startup");
            Services.obs.notifyObservers(window, "browser-delayed-startup-finished");
          } catch (_e) {}
          scheduleExtensionsRefresh(120);
        });
      } catch (e) {}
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
      try {
        const lwt = getLightweightThemeManager();
        if (lwt?.fallbackThemeData?.theme) {
          emitThemeStyling(lwt.fallbackThemeData);
        }
      } catch (_e) {}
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
    Services.obs.removeObserver(extensionCloseTabObserver, "aether-extension-close-tab");
    Services.obs.removeObserver(extensionPopupObserver, "aether-extension-open-popup");
    Services.obs.removeObserver(permissionPromptObserver, "aether-permission-prompt");
    Services.obs.removeObserver(clipboardObserver, "aether-clipboard-set");
    Services.obs.removeObserver(addonInstallObserver, "webextension-permission-prompt");
    Services.obs.removeObserver(addonInstallObserver, "webextension-optional-permission-prompt");
    Services.obs.removeObserver(addonInstallObserver, "webextension-install-notify");
    Services.obs.removeObserver(addonInstallObserver, "addon-install-confirmation");
    Services.obs.removeObserver(addonInstallObserver, "addon-install-blocked");
    Services.obs.removeObserver(addonInstallObserver, "addon-install-failed");
    Services.obs.removeObserver(themeUpdateObserver, "lightweight-theme-styling-update");
    if (AddonManager) {
      AddonManager.removeAddonListener(addonEventListener);
      AddonManager.removeInstallListener(addonInstallListener);
    }
    if (Management) {
      Management.off("startup", onExtensionManagementReady);
      Management.off("ready", onExtensionManagementReady);
    }
  } catch (e) {}
});
