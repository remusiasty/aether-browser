use crate::config::{AppearanceMode, GlassSettings};
use crate::platform::PlatformCapabilities;

#[allow(dead_code)]
pub fn detect_capabilities() -> PlatformCapabilities {
    PlatformCapabilities {
        os_name: "macos",
        display_server: "cocoa",
        supports_native_blur: true,
        supports_mica: false,
        blur_mechanism: "NSVisualEffectView / NSGlassEffectView",
    }
}

#[allow(dead_code)]
pub fn apply_vibrancy_if_supported(_appearance: AppearanceMode, _glass: &GlassSettings) {
    // rust-glass renders optical GPU Liquid Glass via Metal/wgpu on macOS.
}
