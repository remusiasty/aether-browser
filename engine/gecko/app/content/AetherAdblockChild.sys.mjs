/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */

import {
  buildSurrogatePayload,
  hostMatchesSet,
  inferSurrogateTarget,
  matchExplicitRedirectRule,
} from "resource://aetherapp/content/AetherAdblockSurrogates.sys.mjs";

let cachedVersion = -1;
let cachedConfig = null;
const initializedGlobals = new WeakSet();
const appliedCosmeticDocs = new WeakSet();

function compileConfig() {
  const raw = Services.cpmm?.sharedData?.get("Aether:AdblockConfig");
  if (!raw || typeof raw !== "object") {
    return null;
  }
  const version = Number(raw.version || 0);
  if (cachedConfig && cachedVersion === version) {
    return cachedConfig;
  }
  cachedVersion = version;

  const blockDomains = new Set();
  const allowDomains = new Set();
  const siteAllowDomains = new Set();
  for (const d of raw.blockDomains || []) {
    if (d) {
      blockDomains.add(String(d).toLowerCase());
    }
  }
  for (const d of raw.allowDomains || []) {
    if (d) {
      allowDomains.add(String(d).toLowerCase());
    }
  }
  for (const d of raw.siteAllowDomains || []) {
    if (d) {
      siteAllowDomains.add(String(d).toLowerCase());
    }
  }

  let substringRegex = null;
  const subs = (raw.substrings || []).filter((s) => typeof s === "string" && s.length > 0);
  if (subs.length > 0) {
    try {
      const escaped = subs.map((s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
      substringRegex = new RegExp(escaped.join("|"), "i");
    } catch (e) {}
  }

  cachedConfig = {
    enabled: !!raw.enabled,
    spoofEnabled: !!(raw.enabled && raw.spoofEnabled),
    blockDomains,
    allowDomains,
    siteAllowDomains,
    substringRegex,
    redirectRules: Array.isArray(raw.redirectRules) ? raw.redirectRules : [],
    scriptletRules: Array.isArray(raw.scriptletRules) ? raw.scriptletRules : [],
    cosmeticRules: Array.isArray(raw.cosmeticRules) ? raw.cosmeticRules : [],
  };
  return cachedConfig;
}

function hostMatchesList(host, list) {
  if (!host || !Array.isArray(list) || list.length === 0) {
    return false;
  }
  let cur = host.toLowerCase();
  while (cur) {
    if (list.includes(cur)) {
      return true;
    }
    const dot = cur.indexOf(".");
    if (dot < 0) {
      break;
    }
    cur = cur.slice(dot + 1);
  }
  return false;
}

function ruleMatchesHost(host, domains, excludeDomains) {
  if (Array.isArray(excludeDomains) && hostMatchesList(host, excludeDomains)) {
    return false;
  }
  if (!Array.isArray(domains) || domains.length === 0) {
    return true;
  }
  return hostMatchesList(host, domains);
}

function matchUrlSurrogate(cfg, urlSpec, host) {
  if (!urlSpec) {
    return null;
  }
  if (host && hostMatchesSet(host, cfg.allowDomains)) {
    return null;
  }
  const explicit = matchExplicitRedirectRule(
    urlSpec,
    host,
    cfg.allowDomains,
    cfg.redirectRules
  );
  if (explicit) {
    return explicit;
  }
  const blocked =
    (host && hostMatchesSet(host, cfg.blockDomains)) ||
    (cfg.substringRegex ? cfg.substringRegex.test(urlSpec) : false);
  if (!blocked) {
    return null;
  }
  return inferSurrogateTarget(urlSpec, 0);
}

function parseConstantToken(token) {
  switch (String(token || "").trim()) {
    case "true":
      return true;
    case "false":
      return false;
    case "null":
      return null;
    case "undefined":
      return undefined;
    case "emptyStr":
      return "";
    case "noopFunc":
      return function () {};
    case "trueFunc":
      return function () {
        return true;
      };
    case "falseFunc":
      return function () {
        return false;
      };
    case "emptyArr":
      return "ARRAY";
    case "emptyObj":
      return "OBJECT";
    default: {
      const n = Number(token);
      if (token !== "" && !Number.isNaN(n) && Number.isFinite(n)) {
        return n;
      }
      return String(token || "");
    }
  }
}

function cloneConstantInPage(win, parsed) {
  if (parsed === "ARRAY") {
    return Cu.cloneInto([], win);
  }
  if (parsed === "OBJECT") {
    return Cu.cloneInto({}, win);
  }
  if (typeof parsed === "function") {
    return Cu.exportFunction(parsed, win, { allowCrossOriginArguments: true });
  }
  return parsed;
}

function defineProtectedConstant(win, rawWin, propPath, valToken) {
  const parts = String(propPath || "")
    .split(".")
    .filter(Boolean);
  if (parts.length === 0) {
    return;
  }
  const parsed = parseConstantToken(valToken);
  const prop = parts[parts.length - 1];
  let target = rawWin;
  for (let i = 0; i < parts.length - 1; i++) {
    const key = parts[i];
    if (!target || typeof target !== "object") {
      return;
    }
    if (target[key] === undefined || target[key] === null) {
      try {
        target[key] = Cu.cloneInto({}, win);
      } catch (e) {
        return;
      }
    }
    target = target[key];
  }
  try {
    const val = cloneConstantInPage(win, parsed);
    Object.defineProperty(target, prop, {
      configurable: true,
      enumerable: true,
      get: Cu.exportFunction(() => val, win),
      set: Cu.exportFunction(() => {}, win, { allowCrossOriginArguments: true }),
    });
  } catch (e) {}
}

function defineAbortOnPropertyRead(win, rawWin, propPath) {
  const parts = String(propPath || "")
    .split(".")
    .filter(Boolean);
  if (parts.length === 0) {
    return;
  }
  const prop = parts[parts.length - 1];
  let target = rawWin;
  for (let i = 0; i < parts.length - 1; i++) {
    const key = parts[i];
    if (!target || typeof target !== "object" || target[key] == null) {
      return;
    }
    target = target[key];
  }
  try {
    Object.defineProperty(target, prop, {
      configurable: true,
      get: Cu.exportFunction(() => {
        throw new rawWin.ReferenceError("Aether: aborted property read");
      }, win),
      set: Cu.exportFunction(() => {}, win, { allowCrossOriginArguments: true }),
    });
  } catch (e) {}
}

function defineAbortCurrentInlineScript(win, rawWin, propPath, needle) {
  const parts = String(propPath || "")
    .split(".")
    .filter(Boolean);
  if (parts.length === 0) {
    return;
  }
  const prop = parts[parts.length - 1];
  let target = rawWin;
  for (let i = 0; i < parts.length - 1; i++) {
    const key = parts[i];
    if (!target || typeof target !== "object" || target[key] == null) {
      return;
    }
    target = target[key];
  }
  let stored = target[prop];
  try {
    Object.defineProperty(target, prop, {
      configurable: true,
      get: Cu.exportFunction(() => {
        try {
          const cs = rawWin.document?.currentScript;
          if (cs && !cs.src && (!needle || String(cs.textContent || "").includes(needle))) {
            throw new rawWin.ReferenceError("Aether: aborted inline detector");
          }
        } catch (err) {
          if (err && err.name === "ReferenceError") {
            throw err;
          }
        }
        return stored;
      }, win),
      set: Cu.exportFunction((v) => {
        stored = v;
      }, win, { allowCrossOriginArguments: true }),
    });
  } catch (e) {}
}

function installTimerDefuser(win, rawWin, fnName, needle, delayFilter) {
  if (!needle) {
    return;
  }
  const orig = rawWin[fnName];
  if (typeof orig !== "function") {
    return;
  }
  const wrapped = Cu.exportFunction(
    function (cb, delay) {
      try {
        const text = typeof cb === "function" ? Function.prototype.toString.call(cb) : String(cb || "");
        const delayOk =
          !delayFilter || delayFilter === "*" || Number(delay) === Number(delayFilter);
        if (delayOk && text.includes(needle)) {
          return 0;
        }
      } catch (e) {}
      return Reflect.apply(orig, this, arguments);
    },
    win,
    { allowCrossOriginArguments: true }
  );
  try {
    rawWin[fnName] = wrapped;
  } catch (e) {}
}

function installBlockAdBlockStubs(win, rawWin) {
  const makeInstance = () => {
    const inst = Cu.cloneInto(
      {
        _options: {
          checkOnLoad: false,
          resetOnEnd: false,
          loopCheckTime: 50,
          loopMaxNumber: 5,
          baitClass: "",
          baitStyle: "",
          debug: false,
        },
      },
      win
    );
    const runNotDetected = (fn) => {
      if (typeof fn === "function") {
        try {
          rawWin.setTimeout(
            Cu.exportFunction(() => {
              try {
                fn(false);
              } catch (e) {}
            }, win),
            1
          );
        } catch (e) {}
      }
      return inst;
    };
    inst.onDetected = Cu.exportFunction(() => inst, win, { allowCrossOriginArguments: true });
    inst.onNotDetected = Cu.exportFunction(runNotDetected, win, {
      allowCrossOriginArguments: true,
    });
    inst.on = Cu.exportFunction(
      (detected, fn) => (detected ? inst : runNotDetected(fn)),
      win,
      { allowCrossOriginArguments: true }
    );
    inst.check = Cu.exportFunction(() => false, win, { allowCrossOriginArguments: true });
    inst.emitEvent = Cu.exportFunction(() => inst, win, { allowCrossOriginArguments: true });
    inst.clearEvent = Cu.exportFunction(() => inst, win, { allowCrossOriginArguments: true });
    inst.setOption = Cu.exportFunction(() => inst, win, { allowCrossOriginArguments: true });
    return inst;
  };

  const singleton = makeInstance();
  const CtorFn = Cu.exportFunction(
    function BlockAdBlock() {
      return makeInstance();
    },
    win,
    { allowCrossOriginArguments: true }
  );

  for (const ctorName of ["BlockAdBlock", "FuckAdBlock", "SniffAdBlock"]) {
    try {
      Object.defineProperty(rawWin, ctorName, {
        configurable: true,
        enumerable: false,
        get: Cu.exportFunction(() => CtorFn, win),
        set: Cu.exportFunction(() => {}, win, { allowCrossOriginArguments: true }),
      });
    } catch (e) {}
  }

  for (const instName of ["blockAdBlock", "fuckAdBlock", "sniffAdBlock"]) {
    try {
      Object.defineProperty(rawWin, instName, {
        configurable: true,
        enumerable: true,
        get: Cu.exportFunction(() => singleton, win),
        set: Cu.exportFunction(() => {}, win, { allowCrossOriginArguments: true }),
      });
    } catch (e) {}
  }
}

function applyJsSurrogateStub(rawWin, win, target) {
  if (target === "adsbygoogle") {
    try {
      const existing = rawWin.adsbygoogle;
      const arr = Array.isArray(existing) ? existing : Cu.cloneInto([], win);
      arr.loaded = true;
      if (typeof arr.push !== "function") {
        arr.push = Cu.exportFunction(() => arr.length, win, { allowCrossOriginArguments: true });
      }
      rawWin.adsbygoogle = arr;
      rawWin.canRunAds = true;
      rawWin.isAdBlockActive = false;
    } catch (e) {}
  } else if (target === "noop-js" || target === "blockadblock") {
    try {
      rawWin.canRunAds = true;
      rawWin.canRunAds2 = true;
      rawWin.isAdBlockActive = false;
      rawWin.noAdBlock = true;
    } catch (e) {}
  }
}

function installNetworkProbeProxies(win, rawWin, cfg, extraFetchNeedles) {
  const resolveAbsolute = (rawUrl) => {
    try {
      const base = rawWin.document?.baseURI || rawWin.location?.href || "about:blank";
      return new URL(String(rawUrl || ""), base);
    } catch (e) {
      return null;
    }
  };

  const matchExtraNeedle = (urlSpec) => {
    if (!extraFetchNeedles || extraFetchNeedles.length === 0) {
      return false;
    }
    const lower = urlSpec.toLowerCase();
    return extraFetchNeedles.some((n) => n && lower.includes(n));
  };

  if (typeof rawWin.fetch === "function") {
    const origFetch = rawWin.fetch;
    rawWin.fetch = Cu.exportFunction(
      function aetherFetch(input) {
        try {
          const urlStr =
            typeof input === "string"
              ? input
              : input && typeof input.url === "string"
                ? input.url
                : String(input || "");
          const parsed = resolveAbsolute(urlStr);
          if (parsed && (parsed.protocol === "http:" || parsed.protocol === "https:")) {
            const target =
              matchUrlSurrogate(cfg, parsed.href, parsed.hostname) ||
              (matchExtraNeedle(parsed.href) ? "noop-json" : null);
            if (target) {
              const payload = buildSurrogatePayload(target);
              if (payload.isJs) {
                applyJsSurrogateStub(rawWin, win, target);
              }
              const headers = Cu.cloneInto({ "Content-Type": payload.mime }, win);
              const init = Cu.cloneInto({ status: 200, statusText: "OK", headers }, win);
              const resp = new rawWin.Response(payload.body, init);
              return rawWin.Promise.resolve(resp);
            }
          }
        } catch (e) {}
        return Reflect.apply(origFetch, rawWin, arguments);
      },
      win,
      { allowCrossOriginArguments: true }
    );
  }

  const XHRProto = rawWin.XMLHttpRequest?.prototype;
  if (XHRProto && typeof XHRProto.open === "function" && typeof XHRProto.send === "function") {
    const origOpen = XHRProto.open;
    const origSend = XHRProto.send;
    const spoofedXhrs = new WeakMap();

    XHRProto.open = Cu.exportFunction(
      function aetherXhrOpen(_method, rawUrl) {
        const rawXhr = Cu.waiveXrays(this);
        spoofedXhrs.delete(rawXhr);
        try {
          const parsed = resolveAbsolute(rawUrl);
          if (parsed && (parsed.protocol === "http:" || parsed.protocol === "https:")) {
            const target =
              matchUrlSurrogate(cfg, parsed.href, parsed.hostname) ||
              (matchExtraNeedle(parsed.href) ? "noop-text" : null);
            if (target) {
              const payload = buildSurrogatePayload(target);
              spoofedXhrs.set(rawXhr, { url: parsed.href, payload });
            }
          }
        } catch (e) {}
        return Reflect.apply(origOpen, rawXhr, arguments);
      },
      win,
      { allowCrossOriginArguments: true }
    );

    XHRProto.send = Cu.exportFunction(
      function aetherXhrSend() {
        const rawXhr = Cu.waiveXrays(this);
        const entry = spoofedXhrs.get(rawXhr);
        if (!entry) {
          return Reflect.apply(origSend, rawXhr, arguments);
        }
        const { url, payload } = entry;
        rawWin.setTimeout(
          Cu.exportFunction(() => {
            try {
              if (payload.isJs) {
                applyJsSurrogateStub(rawWin, win, payload.target);
              }
              const body = payload.body;
              const defVal = (prop, value) =>
                rawWin.Object.defineProperty(
                  rawXhr,
                  prop,
                  Cu.cloneInto({ configurable: true, enumerable: true, value }, win)
                );
              defVal("readyState", 4);
              defVal("status", 200);
              defVal("statusText", "OK");
              defVal("responseURL", url);
              defVal("responseText", body);
              defVal("response", body);
              rawWin.Object.defineProperty(
                rawXhr,
                "getResponseHeader",
                Cu.cloneInto(
                  {
                    configurable: true,
                    value: (name) =>
                      String(name || "").toLowerCase() === "content-type" ? payload.mime : null,
                  },
                  win,
                  { cloneFunctions: true }
                )
              );
              rawWin.Object.defineProperty(
                rawXhr,
                "getAllResponseHeaders",
                Cu.cloneInto(
                  {
                    configurable: true,
                    value: () => `content-type: ${payload.mime}\r\n`,
                  },
                  win,
                  { cloneFunctions: true }
                )
              );
              rawXhr.dispatchEvent(new rawWin.Event("readystatechange"));
              rawXhr.dispatchEvent(new rawWin.Event("load"));
              rawXhr.dispatchEvent(new rawWin.Event("loadend"));
            } catch (e) {}
          }, win),
          1
        );
      },
      win,
      { allowCrossOriginArguments: true }
    );
  }

  // Capture-phase resource error recovery if strict CSP blocked a surrogate script/image redirect.
  try {
    rawWin.addEventListener(
      "error",
      Cu.exportFunction(
        (ev) => {
          try {
            const targetEl = ev?.target;
            if (!targetEl || typeof targetEl.tagName !== "string") {
              return;
            }
            const tag = targetEl.tagName.toUpperCase();
            if (tag !== "SCRIPT" && tag !== "IMG" && tag !== "IFRAME") {
              return;
            }
            const src = targetEl.currentSrc || targetEl.src || "";
            if (!src) {
              return;
            }
            const parsed = resolveAbsolute(src);
            if (!parsed || (parsed.protocol !== "http:" && parsed.protocol !== "https:")) {
              return;
            }
            const surrogateTarget = matchUrlSurrogate(cfg, parsed.href, parsed.hostname);
            if (!surrogateTarget) {
              return;
            }
            ev.stopImmediatePropagation();
            ev.preventDefault();
            if (tag === "SCRIPT") {
              applyJsSurrogateStub(rawWin, win, surrogateTarget);
            }
            Cu.waiveXrays(targetEl).dispatchEvent(new rawWin.Event("load"));
          } catch (e) {}
        },
        win,
        { allowCrossOriginArguments: true }
      ),
      true
    );
  } catch (e) {}
}

const SKIP_JS_PATCH_HOSTS = new Set([
  "youtube.com",
  "youtu.be",
  "youtube-nocookie.com",
  "googlevideo.com",
  "ytimg.com",
  "accounts.google.com",
  "jnn-pa.googleapis.com",
  "youtubei.googleapis.com",
  "google.com",
  "gstatic.com",
  "googleapis.com",
]);

function shouldBypassJsPatchHost(host) {
  return !!(host && hostMatchesSet(host, SKIP_JS_PATCH_HOSTS));
}

export class AetherAdblockChild extends JSWindowActorChild {
  observe() {
    // Observing "content-document-global-created" instantiates the actor before inline scripts run.
  }

  actorCreated() {
    try {
      const cfg = compileConfig();
      if (!cfg || !cfg.spoofEnabled) {
        return;
      }
      const win = this.contentWindow;
      const rawWin = win?.wrappedJSObject;
      if (!win || !rawWin || initializedGlobals.has(rawWin)) {
        return;
      }
      const docUrl = String(
        this.document?.documentURI || win.location?.href || ""
      );
      if (!docUrl.startsWith("http://") && !docUrl.startsWith("https://")) {
        return;
      }
      initializedGlobals.add(rawWin);

      let host = "";
      try {
        host = new URL(docUrl).hostname.toLowerCase();
      } catch (e) {}
      if (
        !host ||
        hostMatchesSet(host, cfg.siteAllowDomains) ||
        shouldBypassJsPatchHost(host)
      ) {
        return;
      }

      installBlockAdBlockStubs(win, rawWin);

      const extraFetchNeedles = [];
      for (const rule of cfg.scriptletRules) {
        if (!ruleMatchesHost(host, rule.domains, rule.exclude_domains)) {
          continue;
        }
        const args = rule.args || [];
        switch (rule.scriptlet) {
          case "set-constant":
            defineProtectedConstant(win, rawWin, args[0], args[1]);
            break;
          case "abort-on-property-read":
          case "aopr":
            defineAbortOnPropertyRead(win, rawWin, args[0]);
            break;
          case "abort-current-inline-script":
          case "acis":
            defineAbortCurrentInlineScript(win, rawWin, args[0], args[1] || "");
            break;
          case "no-settimeout-if":
          case "nostif":
            installTimerDefuser(win, rawWin, "setTimeout", args[0], args[1]);
            break;
          case "no-setinterval-if":
          case "nosiif":
            installTimerDefuser(win, rawWin, "setInterval", args[0], args[1]);
            break;
          case "no-fetch-if":
            if (args[0]) {
              extraFetchNeedles.push(String(args[0]).toLowerCase());
            }
            break;
        }
      }

      installNetworkProbeProxies(win, rawWin, cfg, extraFetchNeedles);
    } catch (e) {}
  }

  handleEvent(event) {
    if (event.type !== "DOMContentLoaded") {
      return;
    }
    try {
      const cfg = compileConfig();
      if (!cfg || !cfg.spoofEnabled) {
        return;
      }
      const doc = this.document;
      const win = this.contentWindow;
      if (!doc || !win || appliedCosmeticDocs.has(doc)) {
        return;
      }
      const docUrl = String(doc.documentURI || win.location?.href || "");
      if (!docUrl.startsWith("http://") && !docUrl.startsWith("https://")) {
        return;
      }
      let host = "";
      try {
        host = new URL(docUrl).hostname.toLowerCase();
      } catch (e) {}
      if (!host || hostMatchesSet(host, cfg.siteAllowDomains)) {
        return;
      }
      appliedCosmeticDocs.add(doc);

      const selectors = [];
      for (const rule of cfg.cosmeticRules) {
        if (ruleMatchesHost(host, rule.domains, rule.exclude_domains) && rule.selector) {
          selectors.push(rule.selector);
        }
      }
      if (selectors.length > 0) {
        const css = `${selectors.join(", ")} { display: none !important; visibility: hidden !important; }`;
        const dataUri = `data:text/css;charset=utf-8,${encodeURIComponent(css)}`;
        win.windowUtils.loadSheetUsingURIString(dataUri, win.windowUtils.AUTHOR_SHEET);
      }
    } catch (e) {}
  }
}
