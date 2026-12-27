#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod browser;
mod config;
mod core;
mod platform;
mod sidebar;
mod storage;
mod ui;
mod updater;
mod version;

use tracing_subscriber::EnvFilter;

fn main() {
    let default_level = if cfg!(debug_assertions) {
        "info"
    } else {
        "warn"
    };
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_level));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let reset_first_run = std::env::args().any(|a| a == "--reset-first-run" || a == "--fresh");

    if let Err(err) = app::run_browser(reset_first_run) {
        tracing::error!("Application exited with error: {err:#}");
        std::process::exit(1);
    }
}
