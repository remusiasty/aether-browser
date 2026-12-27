use crate::config::{AppearanceMode, GlassSettings};
use crate::platform::PlatformCapabilities;

#[allow(dead_code)]
pub fn detect_capabilities() -> PlatformCapabilities {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let upper = desktop.to_ascii_uppercase();

    let display_server = if wayland { "wayland" } else { "x11" };
    let supports_native_blur = wayland
        && (upper.contains("KDE")
            || upper.contains("GNOME")
            || upper.contains("HYPRLAND")
            || upper.contains("COSMIC"));

    let blur_mechanism = if wayland {
        "Wayland ext-background-effect-v1 / KWin blur (with translucent fallback)"
    } else {
        "X11 compositor blur property / translucent fallback"
    };

    PlatformCapabilities {
        os_name: "linux",
        display_server,
        supports_native_blur,
        supports_mica: false,
        blur_mechanism,
    }
}

#[allow(dead_code)]
pub fn apply_wayland_blur_hint(_appearance: AppearanceMode, _glass: &GlassSettings) {
    // rust-glass renders optical GPU Liquid Glass via Vulkan/wgpu directly across X11 and Wayland.
}
