# Platform Compatibility Matrix

| Feature | Windows 10 | Windows 11 | Linux (Wayland / X11) | macOS |
| :--- | :--- | :--- | :--- | :--- |
| **Gecko Engine (ESR 153)** | Same codebase (untested on Win10 VM) | **Verified** (`153.10.0` `firefox.exe`, Fission OOP, CSS/JS/HTTPS, input, BFCache, scroll) | Supported by Gecko (uncompiled/unverified on this Windows host) | Supported by Gecko (uncompiled/unverified on this Windows host) |
| **Frame Transport** | Win32 `AGK1` SHM (`CreateFileMappingW`) | **Verified** (Win32 `AGK1` double-buffered BGRA8 SHM -> `wgpu` `Bgra8Unorm`) | Planned (`memfd_create`/`shm_open` + `libc::mmap`, stubbed on non-Windows) | Planned (`shm_open`/`IOSurface`, stubbed on non-Windows) |
| **Glass Backdrop Blur** | `rust-glass` GPU optical refraction + mipmap blur (`wgpu`) | **Verified** (`wgpu` DX12 optical `glass.wgsl` + Win32 desktop wallpaper / Aurora backdrop + DWM dark chrome) | `rust-glass` (`wgpu` Vulkan) + Wayland hint fallback (`src/platform/linux.rs`, unverified at runtime) | `rust-glass` (`wgpu` Metal) + `NSVisualEffectView` hint (`src/platform/macos.rs`, unverified at runtime) |
| **Native File Dialogs** | Win32 (`rfd`) | Win32 (`rfd` folder picker wired in `aether://settings`) | XDG Desktop Portal / GTK (`rfd`, unverified here) | `NSOpenPanel` / `NSSavePanel` (`rfd`, unverified here) |
| **DPI / HiDPI** | Win32 DPI scaling | **Verified** (`window.scale_factor()` coordinate & resize scaling + Gecko `fullZoom`) | `wp-fractional-scale-v1` / Xft (unverified here) | Retina (`backingScaleFactor`, unverified here) |

> **Honest Platform Status:** All runtime verification in this workspace has been executed on Windows 11 (`x86_64`, Direct3D 11). Linux and macOS platform modules exist cleanly behind `src/platform/` and `#ifdef XP_WIN` / POSIX IPC guards, and require compilation and POSIX `AetherFrameBridge` shared-memory completion on native Linux/macOS machines.
