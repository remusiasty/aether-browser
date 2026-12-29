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

fn init_tracing() {
    let default_level = if cfg!(debug_assertions) {
        "info"
    } else {
        "warn"
    };
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_level));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

/// Runs Aether Browser synchronously on the current thread and returns a process exit code.
pub fn run_browser_cli(reset_first_run: bool) -> i32 {
    init_tracing();
    if let Err(err) = app::run_browser(reset_first_run) {
        tracing::error!("Application exited with error: {err:#}");
        return 1;
    }
    0
}

/// Entrypoint loaded dynamically by the unified `aether-browser.exe` host binary on Windows.
#[unsafe(no_mangle)]
pub extern "C" fn aether_run_browser_main(reset_first_run: bool) -> i32 {
    run_browser_cli(reset_first_run)
}
