# Aether Browser (Rust + Mozilla Gecko)

A cross-platform desktop web browser written primarily in Rust ([rust-glass](vendor/rust-glass) `wgpu` + `winit` UI shell, core state, SQLite storage, platform abstraction) and powered exclusively by Mozilla Gecko (`esr153`), featuring a minimalist floating vertical sidebar, compact hover mode with `Ctrl+T` centered launcher, integrated EasyList/EasyPrivacy adblocking with a live Shield popup, Mozilla Gecko WebExtension support (`aether://extensions`, `.xpi` and unpacked add-ons), zero-telemetry hardening, and optional optical Liquid Glass appearance.

> **Current Stage:** Verified working Gecko `153.10.0` runtime integration + Rust desktop browser shell on Windows 11. Linux and macOS targets have platform abstraction scaffolding and await native verification.

## Build & Run (Windows 11)
1. Ensure the patched Gecko `esr153` build is present at `engine/obj-gecko/dist/bin/firefox.exe` (source patch stored in [0001-aether-headless-host-and-shm-compositor.patch](file:///g:/rust-webbrowser-experiment/engine/gecko/patches/0001-aether-headless-host-and-shm-compositor.patch)).
2. Run Rust verification:
   ```powershell
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   ```
3. Launch the browser:
   ```powershell
   cargo run
   ```

## Documentation
- [Architecture](docs/ARCHITECTURE.md)
- [Engine Integration](docs/ENGINE_INTEGRATION.md)
- [Platform Support](docs/PLATFORM_SUPPORT.md)
- [Security](docs/SECURITY.md)
- [Roadmap](docs/ROADMAP.md)
