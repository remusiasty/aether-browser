# Gecko Engine Integration Design

## Selected Model
- **Upstream Base:** `mozilla-firefox/firefox` branch `esr153` (`153.10.0` compiled locally to `engine/obj-gecko/dist/bin/`).
- **Execution Model:** Dedicated Gecko Engine Process (`firefox.exe -app engine/gecko/app/application.ini --headless -no-remote -profile <dir>`) hosting chrome coordinator (`host.xhtml`/`host.js`) and per-session XUL windows (`session.xhtml`/`session.js`) with remote Fission `<browser type="content" remote="true">` elements.
- **C++ / XPCOM Boundary:** Isolated inside `engine/gecko-src/widget/nsIAetherGeckoHost.idl` and `engine/gecko-src/widget/headless/` (`AetherGeckoHost.h/.cpp`, `AetherFrameBridge.h/.cpp`, `components.conf`, `HeadlessCompositorWidget.h/.cpp`, `HeadlessWidget.cpp`), exported cleanly as [0001-aether-headless-host-and-shm-compositor.patch](file:///g:/rust-webbrowser-experiment/engine/gecko/patches/0001-aether-headless-host-and-shm-compositor.patch).
- **IPC & Frame Transport:**
  - Control/events: JSON-lines over OS `stdin`/`stdout` pipes (`EngineCommand` / `EngineEvent`), plus `http-on-modify-request` observer cancellation for integrated adblock/tracker filtering (`ad_blocked` events).
  - WebExtensions: Registered via `chrome.manifest` (`webextension-modules` / `webextension-scripts` pointing to `ext-aether.json`, `ext-aether.js`, `ext-aether-tabs.js`, `ext-aether-action.js`, and `schemas/tabs.json`) over GRE's `AddonManager`, enabling unpacked directory loading (`installTemporaryAddon`), packaged `.xpi` installation (`getInstallForFile`), toggle/uninstall, options pages, and content scripts inside Fission web processes.
  - Video frames: Software WebRender (`RenderCompositorSWGL`) renders dirty regions into a persistent `gfx::DrawTarget` (`BackendType::SKIA`, `SurfaceFormat::B8G8R8A8`) on `HeadlessCompositorWidget`, then `AetherFrameBridge::PublishDrawTarget` copies each frame into a 64-byte-header double-buffered `AGK1` Win32 named file mapping (`Local\aether-gecko-frame-<pid>-<session>`) read asynchronously by Rust `SharedFrameReader`.
  - Input forwarding: Direct `WidgetMouseEvent` and `WidgetWheelEvent` (`DOM_DELTA_PIXEL`, scrollbars enabled via `scrollbars=yes` window feature) dispatched via `nsIWidget::DispatchInputEvent`, plus `nsITextInputProcessor` for keyboard and text composition.
- **Why Separate Processes:**
  1. `nsIAppShell` requires owning the OS main-thread message loop (`GetMessageW` on Windows, `NSApp` on macOS, `GMainLoop`/GTK3 on Linux), which conflicts directly with `winit`/`rust-glass`'s main-thread event loop.
  2. `libxul` enforces `mozjemalloc` as global allocator (`mozglue-static`).
  3. On Linux, Gecko's `widget/gtk` links GTK3 cleanly inside its own process boundary.
  4. Compositing Gecko's frame directly inside a `wgpu` `Bgra8Unorm` texture avoids Win32/Cocoa/Wayland child-window airspace issues with floating sidebars and Liquid Glass optical refraction/blur.
- **Future GPU Optimization:** Native zero-copy GPU texture sharing (`DXGI` shared handle on Windows, `DMA-BUF` on Linux, `IOSurface` on macOS) remains the planned upgrade path over `AGK1` CPU shared memory.
