# Development Roadmap

## Phase 0 — Architecture Review (Completed)
- Evaluated Gecko desktop embedding interfaces, Firefox ESR 153 architecture, XPCOM/libxul constraints, Rust/C++ FFI, UI frameworks, Glass compositing, and cross-platform tradeoffs.
- Selected **Dual-Process Custom Gecko Runtime + Rust Application Shell** (`rust-glass` `wgpu` + `winit` shell + narrow XPIDL/C++ headless bridge + custom `mozilla-firefox/firefox` `esr153` runtime).

## Phase 1 — Minimal Gecko Proof of Concept (Verified on Windows 11)
- Built `mozilla-firefox/firefox` (`esr153` / `153.10.0`) locally via MozillaBuild + `mach`.
- Implemented `@aether-gecko/host;1` (`nsIAetherGeckoHost.idl`, `AetherGeckoHost`, `AetherFrameBridge`) and `HeadlessCompositorWidget` BGRA8 shared-memory export (`AGK1`).
- Verified real DOM/CSS/JS rendering, HTTPS page loads (`https://example.org/`), mouse click + pixel repaint, keyboard input (`nsITextInputProcessor`), wheel scrolling, window resize, BFCache history navigation, isolated custom panel contexts (`usercontextid`), and clean exit code `0`.

## Phase 2 — Rust Application Foundation & Core Browser (Verified on Windows 11)
- Implemented Rust core (`core/`, `browser/`, `config/`, `storage/`, `platform/`), GPU-rendered `rust-glass` (`wgpu` + `winit`) desktop window, live `GeckoEngineHost` lifecycle, multi-tab management, address/search omnibox, TLS security state, and clean teardown.

## Phase 3 — Modular Sidebar & Custom Web Panels (Implemented; Tab UI & Persistence Verified)
- Built collapsible/resizable persistent sidebar, vertical tabs (pin, reorder, duplicate, suspend/wake, tab groups, restore closed tab), Bookmarks, History, Downloads listener, and Gecko-backed Custom Web Panels (`usercontextid` container isolation).

## Phase 4 — Appearance & Glass System (Implemented; Live Mode Switch Supported)
- Implemented live-switchable Default/Dark/Light/Glass modes, design tokens, reduced-transparency & intensity/blur/transparency/reflection controls, Windows 11 DWM backdrop resolution, and opaque independent Gecko viewport.

## Phase 5 — Persistence & Security (Implemented & Unit/Integration Tested)
- SQLite WAL storage + schema migrations (`settings`, `bookmarks`, `history`, `downloads`, `web_panels`, `tab_groups`, `session_tabs`, `site_permissions`), session restoration, private browsing windows (`private` chrome flag), external URL scheme sanitization, and live Gecko pref syncing (`network.cookie.cookieBehavior`, `dom.security.https_only_mode`, `privacy.donottrackheader.enabled`, `browser.download.dir`, `Services.clearData.deleteData`).

## Phase 6 — Cross-Platform & GPU Surface Parity (Next)
- Complete POSIX `shm_open`/`mmap` (or `DXGI` / `DMA-BUF` / `IOSurface` GPU texture sharing) and run full build + integration verification on Linux and macOS hosts.
- Add packaging/bundling scripts (`firefox` runtime + `engine/gecko/app/`) for distribution.
