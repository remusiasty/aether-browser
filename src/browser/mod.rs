pub mod adblock;
pub mod engine;
pub mod ipc;
pub mod navigation;
pub mod profiles;
pub mod sessions;
pub mod tabs;

pub use adblock::AdblockEngine;
pub use engine::{EngineStatus, GeckoEngineHost, discover_gecko_runtime};
pub use ipc::{
    ButtonAction, EngineCommand, EngineEvent, ExtensionInfo, GeckoContainerSpec, GeckoPrefInfo,
    KeyAction, MouseButtonKind,
};
pub use profiles::BrowserProfile;
pub use sessions::ClosedTabSnapshot;
pub use tabs::{Tab, TabGroup, TabLoadState};
