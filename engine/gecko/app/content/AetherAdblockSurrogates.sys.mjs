/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */

export const BLANK_GIF_BYTES =
  "GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

export const BLANK_GIF_DATA_URI =
  "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

export const SURROGATE_JS_BODIES = {
  adsbygoogle:
    "try{var a=window.adsbygoogle=Array.isArray(window.adsbygoogle)?window.adsbygoogle:[];a.loaded=true;if(typeof a.push!=='function')a.push=function(){return a.length;};window.canRunAds=true;window.isAdBlockActive=false;}catch(e){}",
  gpt:
    "try{var g=window.googletag=window.googletag||{};var q=Array.isArray(g.cmd)?g.cmd:[];var np=function(){return this;};var slot={addService:np,clearCategoryExclusions:np,clearTargeting:np,defineSizeMapping:np,get:function(){return null;},getAdUnitPath:function(){return '';},getAttributeKeys:function(){return[];},getCategoryExclusions:function(){return[];},getResponseInformation:function(){return null;},getSlotElementId:function(){return '';},getTargeting:function(){return[];},getTargetingKeys:function(){return[];},set:np,setCategoryExclusion:np,setClickUrl:np,setCollapseEmptyDiv:np,setForceSafeFrame:np,setTargeting:np,updateTargetingFromMap:np};var ps={addEventListener:np,clear:np,clearCategoryExclusions:np,clearTargeting:np,collapseEmptyDivs:np,defineOutOfPagePassback:function(){return slot;},definePassback:function(){return slot;},disableInitialLoad:np,display:np,enableAsyncRendering:np,enableLazyLoad:np,enableSingleRequest:np,enableSyncRendering:np,enableVideoAds:np,get:function(){return null;},getAttributeKeys:function(){return[];},getSlots:function(){return[];},refresh:np,set:np,setCentering:np,setCookieOptions:np,setLocation:np,setPrivacySettings:np,setPublisherProvidedId:np,setRequestNonPersonalizedAds:np,setSafeFrameConfig:np,setTagForChildDirectedTreatment:np,setTargeting:np,updateCorrelator:np};g.apiReady=true;g.pubadsReady=true;g.pubads=function(){return ps;};g.companionAds=function(){return{setRefreshUnfilledSlots:np,getSlots:function(){return[];}};};g.content=function(){return{setContent:np};};g.sizeMapping=function(){return{addSize:np,build:function(){return[];}};};g.defineSlot=function(){return slot;};g.defineOutOfPageSlot=function(){return slot;};g.destroySlots=function(){return true;};g.display=function(){};g.enableServices=function(){};g.getVersion=function(){return '2021050601';};g.cmd={push:function(fn){if(typeof fn==='function'){try{fn();}catch(e){}}}};for(var i=0;i<q.length;i++){g.cmd.push(q[i]);}}catch(e){}",
  ga:
    "try{var gaName=window.GoogleAnalyticsObject||'ga';var gaFn=window[gaName]=window[gaName]||function(){var args=arguments;var cb=args&&args[args.length-1];if(typeof cb==='function'){try{cb();}catch(e){}}};gaFn.l=Date.now();gaFn.q=gaFn.q||[];gaFn.loaded=true;gaFn.getAll=function(){return[];};gaFn.getByName=function(){return null;};gaFn.create=function(){};window.gtag=window.gtag||function(){};window.dataLayer=window.dataLayer||[];}catch(e){}",
  gtm:
    "try{var dl=window.dataLayer=window.dataLayer||[];if(Array.isArray(dl)){for(var i=0;i<dl.length;i++){var it=dl[i];if(it&&typeof it.eventCallback==='function'){try{it.eventCallback(it.event);}catch(e){}}}var origPush=dl.push.bind(dl);dl.push=function(o){var r=origPush(o);if(o&&typeof o.eventCallback==='function'){try{o.eventCallback(o.event);}catch(e){}}return r;};}}catch(e){}",
  ima:
    "try{window.google=window.google||{};if(!window.google.ima){var Noop=function(){};var AdsMgr=function(){};AdsMgr.prototype={addEventListener:Noop,removeEventListener:Noop,init:Noop,start:Noop,resize:Noop,pause:Noop,resume:Noop,stop:Noop,destroy:Noop,skip:Noop,getAdSkippableState:function(){return false;},getRemainingTime:function(){return 0;},setVolume:Noop,getVolume:function(){return 1;}};var AdsLoader=function(){this._l={};};AdsLoader.prototype={addEventListener:function(t,cb){(this._l[t]=this._l[t]||[]).push(cb);},removeEventListener:Noop,contentComplete:Noop,destroy:Noop,requestAds:function(){var cbs=this._l.adsManagerLoaded||[];for(var i=0;i<cbs.length;i++){try{cbs[i]({getAdsManager:function(){return new AdsMgr();}});}catch(e){}}}};window.google.ima={AdDisplayContainer:function(){return{initialize:Noop,destroy:Noop};},AdsLoader:AdsLoader,AdsRequest:Noop,AdsRenderingSettings:Noop,ViewMode:{NORMAL:'normal',FULLSCREEN:'fullscreen'},AdErrorEvent:{Type:{AD_ERROR:'adError'}},AdsManagerLoadedEvent:{Type:{ADS_MANAGER_LOADED:'adsManagerLoaded'}},AdEvent:{Type:{ALL_ADS_COMPLETED:'allAdsCompleted',COMPLETE:'complete',CONTENT_PAUSE_REQUESTED:'contentPauseRequested',CONTENT_RESUME_REQUESTED:'contentResumeRequested',LOADED:'loaded',STARTED:'started'}},settings:{setVpaidMode:Noop,setLocale:Noop,setDisableCustomPlaybackForIOS10Plus:Noop}};}}catch(e){}",
  criteo:
    "try{var n=function(){};window.Criteo=window.Criteo||{CallRTA:n,ComputeStandaloneDFPTargeting:n,DisplayAcceptableAdIfAdblocked:n,DisplayAd:n,GetBids:n,GetBidsForAdUnit:n,Passback:{RequestBids:n,RenderAd:n},PubTag:{Adapters:{AMP:n,Prebid:n},Context:{GetIdfs:n,SetIdfs:n},RTA:{DefaultCrtgContentName:'crtg_content',DefaultCrtgRtaCookieName:'crtg_rta'}},RenderAd:n,RequestBids:n,RequestBidsOnGoogleTagSlots:n,SetTargeting:n,events:{push:n}};}catch(e){}",
  blockadblock:
    "try{if(window.blockAdBlock&&typeof window.blockAdBlock.onNotDetected==='function'){window.blockAdBlock.check();}}catch(e){}",
  "noop-js":
    "try{window.canRunAds=true;window.canRunAds2=true;window.isAdBlockActive=false;window.noAdBlock=true;}catch(e){}",
};

export function hostMatchesSet(host, set) {
  if (!host || !set || set.size === 0) {
    return false;
  }
  let cur = host.toLowerCase();
  while (cur) {
    if (set.has(cur)) {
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

export function matchExplicitRedirectRule(urlSpec, host, allowDomains, redirectRules) {
  if (host && hostMatchesSet(host, allowDomains)) {
    return null;
  }
  if (!redirectRules || redirectRules.length === 0) {
    return null;
  }
  const lower = String(urlSpec || "").toLowerCase();
  for (const rule of redirectRules) {
    if (rule && rule.pattern && lower.includes(rule.pattern)) {
      return rule.target || "noop-js";
    }
  }
  return null;
}

export function inferSurrogateTarget(urlSpec, policyType = 0) {
  const lower = String(urlSpec || "").toLowerCase();
  if (lower.includes("adsbygoogle") || lower.includes("googlesyndication")) {
    return "adsbygoogle";
  }
  if (lower.includes("gpt.js") || lower.includes("googletagservices")) {
    return "gpt";
  }
  if (lower.includes("googletagmanager.com/gtm.js")) {
    return "gtm";
  }
  if (lower.includes("google-analytics.com") || lower.includes("googletagmanager.com")) {
    return "ga";
  }
  if (lower.includes("imasdk.googleapis.com")) {
    return "ima";
  }
  if (lower.includes("criteo.")) {
    return "criteo";
  }
  if (
    lower.includes("blockadblock") ||
    lower.includes("fuckadblock") ||
    lower.includes("sniffadblock")
  ) {
    return "blockadblock";
  }
  if (
    policyType === Ci.nsIContentPolicy.TYPE_IMAGE ||
    policyType === Ci.nsIContentPolicy.TYPE_IMAGESET ||
    /\.(png|jpe?g|gif|webp|svg|ico)(\?|#|$)/i.test(lower) ||
    lower.includes("/pixel")
  ) {
    return "blank-gif";
  }
  if (policyType === Ci.nsIContentPolicy.TYPE_STYLESHEET || /\.css(\?|#|$)/i.test(lower)) {
    return "noop-css";
  }
  if (policyType === Ci.nsIContentPolicy.TYPE_SUBDOCUMENT) {
    return "noop-html";
  }
  if (policyType === Ci.nsIContentPolicy.TYPE_SCRIPT || /\.js(\?|#|$)/i.test(lower)) {
    return "noop-js";
  }
  if (
    policyType === Ci.nsIContentPolicy.TYPE_XMLHTTPREQUEST ||
    policyType === Ci.nsIContentPolicy.TYPE_FETCH
  ) {
    return "noop-json";
  }
  return policyType === 0 ? "noop-json" : "noop-text";
}

export function buildSurrogatePayload(target) {
  switch (target) {
    case "adsbygoogle":
    case "gpt":
    case "ga":
    case "gtm":
    case "ima":
    case "criteo":
    case "blockadblock":
    case "noop-js":
      return {
        target,
        body: SURROGATE_JS_BODIES[target] || SURROGATE_JS_BODIES["noop-js"],
        mime: "application/javascript; charset=utf-8",
        isJs: true,
      };
    case "noop-css":
      return { target, body: "", mime: "text/css; charset=utf-8", isJs: false };
    case "noop-html":
      return {
        target,
        body: "<!doctype html><html><body style='margin:0;background:transparent'></body></html>",
        mime: "text/html; charset=utf-8",
        isJs: false,
      };
    case "blank-gif":
      return { target, body: BLANK_GIF_BYTES, mime: "image/gif", isJs: false };
    case "noop-text":
      return { target, body: "", mime: "text/plain; charset=utf-8", isJs: false };
    default:
      return { target, body: "{}", mime: "application/json; charset=utf-8", isJs: false };
  }
}

export function buildSurrogateDataUri(target) {
  if (target === "blank-gif") {
    return BLANK_GIF_DATA_URI;
  }
  const payload = buildSurrogatePayload(target);
  const baseMime = payload.mime.split(";")[0];
  return `data:${baseMime};charset=utf-8,${encodeURIComponent(payload.body)}`;
}
