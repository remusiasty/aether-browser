# Architecture Specification

## Overview
This browser uses a **Dual-Process Custom Gecko Runtime + Rust Application Shell** architecture:

- **Main Process (Pure Rust — `aether-browser`):**
  - Owns application lifecycle, event orchestration, GPU-accelerated windowing & optical UI rendering (`vendor/rust-glass` via `wgpu` + `winit`, derived from `MasterKPG/rust-glass`), tab/session state, vertical sidebar, bookmarks, history, downloads metadata, EasyList/EasyPrivacy adblock filtering, settings, and SQLite persistence (`rusqlite` with forward-only WAL migrations).
  - Streams Gecko's BGRA8 frames directly into persistent `TextureFormat::Bgra8Unorm` GPU textures (`update_image_bgra` in `rust-glass`), avoiding OS child-window airspace defects and enabling optional optical Liquid Glass refraction/blur (`glass.wgsl` + `blur.wgsl`) on the shell, sidebar, floating context menus, and `Ctrl+T` launcher while keeping the web viewport opaque and unblurred.
- **Gecko Engine Process (Custom `mozilla-firefox/firefox` `esr153` Runtime):**
  - Runs `firefox.exe -app engine/gecko/app/application.ini --headless -no-remote -profile <dir>` hosting remote Fission `<browser type="content" remote="true">` instances (`BrowserParent` / `BrowserChild`) for tabs, private contexts, and isolated container Web Panels (`usercontextid`), plus Gecko's `AddonManager` WebExtensions runtime (`ext-aether.json`, `ext-aether.js`, `ext-aether-tabs.js`, `ext-aether-action.js`) supporting unpacked directories and `.xpi` add-ons.
  - Isolated behind a narrow C++ / XPIDL XPCOM service (`nsIAetherGeckoHost.idl`, `@aether-gecko/host;1` in `widget/headless/AetherGeckoHost.*` and `AetherFrameBridge.*`) and `HeadlessCompositorWidget` overrides that export painted software-WebRender frames over JSON-lines stdio IPC + double-buffered BGRA8 shared memory (`AGK1`).

## Module Boundaries
- `src/core/`: Application event bus (`AppCommand`), lifecycle state bootstrap/persistence, shared `AppState`.
- `src/browser/`: Tab registry, navigation URL/search resolution, integrated EasyList/EasyPrivacy + custom network adblock rules (`adblock.rs`), session management, profile directories, and `GeckoEngineHost` IPC client.
- `src/sidebar/`: Modular sidebar state (`SidebarState`), vertical tabs (pin/reorder/duplicate/suspend/groups/restore/context menu), bookmarks, history, downloads, and custom Gecko web panels.
- `src/ui/`: Theme/design tokens (`Default`, `Dark`, `Light`, `Glass`) driving `rust-glass` floating rounded materials and desktop-wallpaper/aurora backdrop rendering (`appearance.rs`), navigation bar and Adblock Shield popup (`navigation.rs`), `Ctrl+T` centered URL/command launcher, Gecko viewport input/frame presenter (`browser_view.rs`), two-pane Liquid Glass Control Center `aether://settings`, `aether://extensions`, & `aether://flags` views with draggable droplet-lens sliders (`settings.rs`), and modular floating vertical sidebar with spring hover reveal (`components/sidebar_view.rs`).
- `src/storage/`: SQLite WAL database (`Database`), schema migrations (`migrations.rs`), and decoupled storage records (`models.rs`).
- `src/platform/`: OS abstraction layer (`windows.rs`, `linux.rs`, `macos.rs`) for Glass/backdrop capabilities, native file/folder dialogs (`rfd`), process job-object cleanup, external URL scheme sanitization, and double-buffered `SharedFrameReader` (`shm.rs`).
- `engine/gecko/`: Custom XRE app (`app/`, including WebExtension schema & host modules in `app/content/`), bundled filter lists (`app/lists/`), and exported Firefox ESR 153 source patch (`patches/0001-aether-headless-host-and-shm-compositor.patch`).
