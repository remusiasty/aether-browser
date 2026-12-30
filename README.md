# Aether Browser (Rust + Mozilla Gecko)

A cross-platform desktop web browser written primarily in Rust ([rust-glass](vendor/rust-glass) `wgpu` + `winit` UI shell, core state, SQLite storage, platform abstraction) and powered exclusively by Mozilla Gecko (`esr153`), featuring a minimalist floating vertical sidebar, compact hover mode with `Ctrl+T` centered launcher, integrated EasyList/EasyPrivacy adblocking with a live Shield popup, Mozilla Gecko WebExtension support (`aether://extensions`, `.xpi` and unpacked add-ons), zero-telemetry hardening, and optional optical Liquid Glass appearance.

> **Current Stage:** Verified working Gecko `153.10.0` runtime integration + Rust desktop browser shell on Windows 11 (`x86_64`). Linux (`x86_64`) POSIX shared-memory, GTK/GNOME/KDE theming, Vulkan `rust-glass` UI, and source-build scripts are wired and ready for Linux VM validation; macOS awaits native verification.

## Build & Run (Windows 11)
1. Ensure the patched Gecko `esr153` build is present at `engine/obj-gecko/dist/bin/firefox.exe` (source patch stored in [0001-aether-headless-host-and-shm-compositor.patch](file:///g:/rust-webbrowser-experiment/engine/gecko/patches/0001-aether-headless-host-and-shm-compositor.patch)).
2. Run Rust verification:
   ```powershell
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   ```
3. Launch or package the browser:
   ```powershell
   cargo run --release
   powershell -ExecutionPolicy Bypass -File scripts\package_release.ps1
   ```

## Build & Run (Linux / Ubuntu / Fedora / Arch VM)
1. Install Rust (`rustup`) plus standard Linux GTK3 / X11 / Wayland / Vulkan build libraries (required by Gecko + `winit` + `wgpu`), then build both patched Gecko (`esr153`) and Aether Browser in one command:
   ```bash
   ./scripts/build_linux.sh --with-gecko
   ```
   *(If patched Gecko is already built under `engine/obj-gecko/dist/bin/` or `engine/runtime/`, omit `--with-gecko`.)*
2. Run Rust tests or launch directly:
   ```bash
   cargo test
   cargo run --release
   ```

## Documentation
- [Architecture](docs/ARCHITECTURE.md)
- [Engine Integration](docs/ENGINE_INTEGRATION.md)
- [Platform Support](docs/PLATFORM_SUPPORT.md)
- [Security](docs/SECURITY.md)
- [Roadmap](docs/ROADMAP.md)
