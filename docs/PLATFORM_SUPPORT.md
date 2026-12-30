# Platform Compatibility Matrix

| Feature | Windows 10 | Windows 11 | Linux (Wayland / X11) | macOS |
| :--- | :--- | :--- | :--- | :--- |
| **Gecko Engine (ESR 153)** | Same codebase (untested on Win10 VM) | **Verified** (`153.10.0` `firefox.exe`, Fission OOP, CSS/JS/HTTPS, input, BFCache, scroll) | **Patch, Apt Bootstrap & `.deb` Scripts Wired** (`AetherFrameBridge` POSIX SHM + `scripts/build_linux.sh --with-gecko --deb` for Debian/Ubuntu/Zorin OS, awaiting VM verification) | Supported by Gecko (uncompiled/unverified on this Windows host) |
| **Frame Transport** | Win32 `AGK1` SHM + DXGI zero-copy | **Verified** (`AGK1` BGRA8 SHM + DXGI -> `wgpu` `Bgra8Unorm`) | **Wired** (`AGK1` double-buffered BGRA8 `/dev/shm` `mmap` -> `wgpu` Vulkan) | Planned (`shm_open`/`IOSurface`, stubbed on non-Windows/non-Unix) |
| **Glass Backdrop Blur** | `rust-glass` GPU optical refraction + mipmap blur (`wgpu`) | **Verified** (`wgpu` DX12 optical `glass.wgsl` + Win32 desktop wallpaper / Aurora backdrop + DWM dark chrome) | `rust-glass` (`wgpu` Vulkan) + GNOME/KDE wallpaper & dark theme detection (`src/platform/linux.rs`) | `rust-glass` (`wgpu` Metal) + `NSVisualEffectView` hint (`src/platform/macos.rs`, unverified at runtime) |
| **Native File Dialogs** | Win32 (`rfd`) | Win32 (`rfd` folder picker wired in `aether://settings`) | XDG Desktop Portal / GTK (`rfd`, ready for Linux VM) | `NSOpenPanel` / `NSSavePanel` (`rfd`, unverified here) |
| **DPI / HiDPI** | Win32 DPI scaling | **Verified** (`window.scale_factor()` coordinate & resize scaling + Gecko `fullZoom`) | `wp-fractional-scale-v1` / Xft via `winit` | Retina (`backingScaleFactor`, unverified here) |

> **Honest Platform Status:** Windows 11 (`x86_64`) is runtime-verified. Linux (`x86_64`) now has complete Rust + Gecko C++ POSIX shared-memory (`AGK1`), process-group cleanup, GNOME/KDE dark-mode & wallpaper detection, Dev/Beta source updater scripts, and `scripts/build_linux.sh --with-gecko` packaging ready to compile and verify inside a Linux VM. macOS remains unverified.
