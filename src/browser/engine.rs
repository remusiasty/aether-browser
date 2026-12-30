use crate::browser::ipc::{EngineCommand, EngineEvent, SessionId};
use crate::platform::shm::{FrameSnapshot, FrameUpdate, SharedFrameReader};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use thiserror::Error;
use tokio::sync::mpsc;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("Gecko runtime binary not found at expected locations: {0}")]
    RuntimeNotFound(String),
    #[error("Failed to spawn Gecko engine process: {0}")]
    SpawnFailed(#[from] std::io::Error),
    #[error("Failed to serialize IPC command: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("Engine IPC channel closed")]
    ChannelClosed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineStatus {
    Starting,
    Running { gecko_version: String },
    Unavailable(String),
    Stopped,
}

#[derive(Debug, Clone)]
pub struct GeckoRuntimePaths {
    pub executable: PathBuf,
    pub app_ini: PathBuf,
    pub profile_dir: PathBuf,
}

/// Locate the compiled Gecko runtime executable and minimal XRE application.ini.
pub fn discover_gecko_runtime(profile_dir: &Path) -> Result<GeckoRuntimePaths, EngineError> {
    let primary_name = if cfg!(target_os = "windows") {
        "aether-browser.exe"
    } else {
        "aether-browser"
    };
    let legacy_name = if cfg!(target_os = "windows") {
        "firefox.exe"
    } else {
        "firefox"
    };
    let xul_name = if cfg!(target_os = "windows") {
        "xul.dll"
    } else if cfg!(target_os = "macos") {
        "XUL"
    } else {
        "libxul.so"
    };

    let current_exe = std::env::current_exe().ok();
    let self_unified = current_exe.as_ref().and_then(|p| {
        let dir = p.parent()?;
        (dir.join(xul_name).is_file() && p.is_file()).then(|| p.clone())
    });

    let exe_dir = current_exe
        .as_ref()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let exe_side_aether = exe_dir.as_ref().map(|d| d.join("gecko").join(primary_name));
    let exe_side_legacy = exe_dir.as_ref().map(|d| d.join("gecko").join(legacy_name));
    let exe_side_ini = exe_dir
        .as_ref()
        .map(|d| d.join("gecko-app/application.ini"));
    let parent_side_ini = exe_dir
        .as_ref()
        .and_then(|d| d.parent().map(|p| p.join("gecko-app/application.ini")));

    let obj_aether = PathBuf::from("engine/obj-gecko/dist/bin").join(primary_name);
    let obj_legacy = PathBuf::from("engine/obj-gecko/dist/bin").join(legacy_name);
    let rt_aether = PathBuf::from("engine/runtime").join(primary_name);
    let rt_legacy = PathBuf::from("engine/runtime").join(legacy_name);

    let candidates: [Option<PathBuf>; 8] = if cfg!(debug_assertions) {
        [
            self_unified,
            std::env::var_os("AETHER_GECKO_BIN").map(PathBuf::from),
            Some(obj_aether),
            Some(obj_legacy),
            Some(rt_aether),
            Some(rt_legacy),
            exe_side_aether,
            exe_side_legacy,
        ]
    } else {
        [
            self_unified,
            exe_side_aether,
            exe_side_legacy,
            std::env::var_os("AETHER_GECKO_BIN").map(PathBuf::from),
            Some(rt_aether),
            Some(rt_legacy),
            Some(obj_aether),
            Some(obj_legacy),
        ]
    };

    let app_ini_candidates: [Option<PathBuf>; 4] = if cfg!(debug_assertions) {
        [
            std::env::var_os("AETHER_GECKO_APP_INI").map(PathBuf::from),
            Some(PathBuf::from("engine/gecko/app/application.ini")),
            exe_side_ini,
            parent_side_ini,
        ]
    } else {
        [
            std::env::var_os("AETHER_GECKO_APP_INI").map(PathBuf::from),
            exe_side_ini,
            parent_side_ini,
            Some(PathBuf::from("engine/gecko/app/application.ini")),
        ]
    };

    let executable = candidates
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
        .ok_or_else(|| {
            if cfg!(debug_assertions) {
                if cfg!(target_os = "windows") {
                    EngineError::RuntimeNotFound(
                        "engine/obj-gecko/dist/bin/firefox.exe (or AETHER_GECKO_BIN)".to_owned(),
                    )
                } else {
                    EngineError::RuntimeNotFound(
                        "engine/obj-gecko/dist/bin/firefox (or AETHER_GECKO_BIN)".to_owned(),
                    )
                }
            } else {
                EngineError::RuntimeNotFound(
                    "Bundled Mozilla Gecko runtime was not found alongside Aether Browser. Please reinstall Aether Browser.".to_owned(),
                )
            }
        })?;

    let app_ini = app_ini_candidates
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
        .ok_or_else(|| {
            if cfg!(debug_assertions) {
                EngineError::RuntimeNotFound(
                    "engine/gecko/app/application.ini (or AETHER_GECKO_APP_INI)".to_owned(),
                )
            } else {
                EngineError::RuntimeNotFound(
                    "Bundled Gecko XRE application.ini is missing. Please reinstall Aether Browser.".to_owned(),
                )
            }
        })?;

    Ok(GeckoRuntimePaths {
        executable,
        app_ini,
        profile_dir: profile_dir.to_path_buf(),
    })
}

#[cfg(target_os = "windows")]
struct ProcessJobGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(target_os = "windows")]
unsafe impl Send for ProcessJobGuard {}

#[cfg(target_os = "windows")]
impl Drop for ProcessJobGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Valid Win32 Job Object handle created via CreateJobObjectW.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn attach_kill_on_close_job(child: &Child) -> Option<ProcessJobGuard> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    // SAFETY: Standard Win32 Job Object creation + process assignment.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 || AssignProcessToJobObject(job, child.as_raw_handle() as _) == 0 {
            CloseHandle(job);
            return None;
        }
        Some(ProcessJobGuard(job))
    }
}

#[cfg(target_os = "linux")]
fn cleanup_stale_linux_shm() {
    let Ok(entries) = std::fs::read_dir("/dev/shm") else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let Some(rest) = name_str.strip_prefix("aether-gecko-frame-") else {
            continue;
        };
        let Some((pid_str, _)) = rest.split_once('-') else {
            continue;
        };
        if pid_str.parse::<u32>().is_ok() && !Path::new(&format!("/proc/{pid_str}")).exists() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Manages the dedicated Gecko Engine child process, IPC streams, and shared frame readers.
pub struct GeckoEngineHost {
    child: Option<Child>,
    #[cfg(target_os = "windows")]
    _job: Option<ProcessJobGuard>,
    stdin_tx: Option<mpsc::UnboundedSender<EngineCommand>>,
    readers: Arc<Mutex<HashMap<SessionId, SharedFrameReader>>>,
    status: EngineStatus,
}

impl GeckoEngineHost {
    pub fn disconnected(reason: String) -> Self {
        Self {
            child: None,
            #[cfg(target_os = "windows")]
            _job: None,
            stdin_tx: None,
            readers: Arc::new(Mutex::new(HashMap::new())),
            status: EngineStatus::Unavailable(reason),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test() -> (Self, mpsc::UnboundedReceiver<EngineCommand>) {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let host = Self {
            child: None,
            #[cfg(target_os = "windows")]
            _job: None,
            stdin_tx: Some(cmd_tx),
            readers: Arc::new(Mutex::new(HashMap::new())),
            status: EngineStatus::Running {
                gecko_version: "test".to_owned(),
            },
        };
        (host, cmd_rx)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn spawn(
        paths: &GeckoRuntimePaths,
        event_tx: mpsc::UnboundedSender<EngineEvent>,
    ) -> Result<Self, EngineError> {
        Self::spawn_with_hw(paths, event_tx, false)
    }

    pub fn spawn_with_hw(
        paths: &GeckoRuntimePaths,
        event_tx: mpsc::UnboundedSender<EngineEvent>,
        hw_webrender: bool,
    ) -> Result<Self, EngineError> {
        #[cfg(target_os = "linux")]
        cleanup_stale_linux_shm();
        std::fs::create_dir_all(&paths.profile_dir)?;

        let app_ini_abs =
            std::fs::canonicalize(&paths.app_ini).unwrap_or_else(|_| paths.app_ini.clone());
        let profile_abs =
            std::fs::canonicalize(&paths.profile_dir).unwrap_or_else(|_| paths.profile_dir.clone());

        let mut cmd = Command::new(&paths.executable);
        // Strip Windows UNC verbatim prefix (\\?\) if canonicalize added one, as Gecko XRE args expect standard paths.
        let app_ini_arg = strip_unc_prefix(&app_ini_abs);
        let profile_arg = strip_unc_prefix(&profile_abs);

        cmd.arg("-app")
            .arg(&app_ini_arg)
            .arg("--headless")
            .arg("-no-remote")
            .arg("-profile")
            .arg(&profile_arg)
            .env("MOZ_HEADLESS", "1")
            .env("AETHER_GECKO_IPC", "1")
            .env("AETHER_GECKO_AUMID", "AetherProject.AetherBrowser")
            .env("AETHER_GECKO_HW_WR", if hw_webrender { "1" } else { "0" })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }

        let mut child = cmd.spawn()?;
        #[cfg(target_os = "windows")]
        let job = attach_kill_on_close_job(&child);
        let child_stdin = child.stdin.take().ok_or(EngineError::ChannelClosed)?;
        let child_stdout = child.stdout.take().ok_or(EngineError::ChannelClosed)?;
        let child_stderr = child.stderr.take();

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<EngineCommand>();
        let readers = Arc::new(Mutex::new(HashMap::new()));

        spawn_writer_thread(child_stdin, cmd_rx);
        spawn_reader_thread(child_stdout, event_tx.clone(), Arc::clone(&readers));
        if let Some(stderr) = child_stderr {
            spawn_stderr_logger(stderr);
        }

        Ok(Self {
            child: Some(child),
            #[cfg(target_os = "windows")]
            _job: job,
            stdin_tx: Some(cmd_tx),
            readers,
            status: EngineStatus::Starting,
        })
    }

    pub fn status(&self) -> &EngineStatus {
        &self.status
    }

    pub fn set_status(&mut self, status: EngineStatus) {
        self.status = status;
    }

    pub fn send(&self, cmd: EngineCommand) -> Result<(), EngineError> {
        let tx = self.stdin_tx.as_ref().ok_or(EngineError::ChannelClosed)?;
        tx.send(cmd).map_err(|_| EngineError::ChannelClosed)
    }

    #[allow(dead_code)]
    pub fn attach_shared_frame(
        &self,
        session_id: &str,
        shm_name: &str,
        shm_bytes: usize,
    ) -> Result<(), crate::platform::PlatformError> {
        let reader = SharedFrameReader::open(shm_name, shm_bytes)?;
        if let Ok(mut map) = self.readers.lock() {
            map.insert(session_id.to_owned(), reader);
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn poll_frame(&self, session_id: &str) -> Option<FrameSnapshot> {
        let mut map = self.readers.lock().ok()?;
        let reader = map.get_mut(session_id)?;
        reader.read_if_updated()
    }

    pub fn poll_frame_update(
        &self,
        session_id: &str,
        scratch: &mut Vec<u8>,
    ) -> Option<FrameUpdate> {
        let mut map = self.readers.lock().ok()?;
        let reader = map.get_mut(session_id)?;
        reader.read_update_into(scratch)
    }

    #[allow(dead_code)]
    pub fn session_event_name(&self, session_id: &str) -> Option<String> {
        let map = self.readers.lock().ok()?;
        map.get(session_id)
            .and_then(|r| r.event_name().map(str::to_owned))
    }

    pub fn readers_handle(&self) -> Arc<Mutex<HashMap<SessionId, SharedFrameReader>>> {
        Arc::clone(&self.readers)
    }

    pub fn remove_session_reader(&self, session_id: &str) {
        if let Ok(mut map) = self.readers.lock() {
            map.remove(session_id);
        }
    }

    pub fn shutdown(&mut self) {
        let _ = self.send(EngineCommand::Shutdown);
        self.stdin_tx = None;
        if let Some(mut child) = self.child.take() {
            for _ in 0..20 {
                if let Ok(Some(_)) = child.try_wait() {
                    self.status = EngineStatus::Stopped;
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            #[cfg(unix)]
            let pgid = child.id() as libc::pid_t;
            let _ = child.kill();
            #[cfg(unix)]
            if pgid > 0 {
                // SAFETY: Child was placed into its own process group via `process_group(0)`.
                unsafe {
                    libc::kill(-pgid, libc::SIGKILL);
                }
            }
            let _ = child.wait();
        }
        self.status = EngineStatus::Stopped;
    }
}

impl Drop for GeckoEngineHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn strip_unc_prefix(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        stripped.to_owned()
    } else {
        s.into_owned()
    }
}

fn spawn_writer_thread(mut stdin: ChildStdin, mut rx: mpsc::UnboundedReceiver<EngineCommand>) {
    std::thread::Builder::new()
        .name("gecko-ipc-writer".to_owned())
        .spawn(move || {
            while let Some(cmd) = rx.blocking_recv() {
                let Ok(line) = serde_json::to_string(&cmd) else {
                    continue;
                };
                if stdin.write_all(line.as_bytes()).is_err() {
                    break;
                }
                if stdin.write_all(b"\n").is_err() {
                    break;
                }
                if stdin.flush().is_err() {
                    break;
                }
                if matches!(cmd, EngineCommand::Shutdown) {
                    break;
                }
            }
        })
        .ok();
}

fn spawn_reader_thread(
    stdout: std::process::ChildStdout,
    event_tx: mpsc::UnboundedSender<EngineEvent>,
    readers: Arc<Mutex<HashMap<SessionId, SharedFrameReader>>>,
) {
    std::thread::Builder::new()
        .name("gecko-ipc-reader".to_owned())
        .spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else {
                    break;
                };
                let trimmed = line.trim();
                if !trimmed.starts_with('{') {
                    if !trimmed.is_empty() {
                        tracing::debug!(target: "gecko_stdout", "{trimmed}");
                    }
                    continue;
                }
                match serde_json::from_str::<EngineEvent>(trimmed) {
                    Ok(ev) => {
                        if let EngineEvent::SessionCreated {
                            ref session_id,
                            ref shm_name,
                            shm_bytes,
                            ..
                        } = ev
                        {
                            match SharedFrameReader::open(shm_name, shm_bytes) {
                                Ok(shm_reader) => {
                                    if let Ok(mut guard) = readers.lock() {
                                        guard.insert(session_id.clone(), shm_reader);
                                    }
                                }
                                Err(err) => {
                                    tracing::error!(
                                        "Failed opening Gecko shared frame {shm_name}: {err}"
                                    );
                                }
                            }
                        }
                        if event_tx.send(ev).is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        tracing::warn!("Ignored malformed Gecko IPC JSON: {err} ({trimmed})");
                    }
                }
            }
        })
        .ok();
}

fn spawn_stderr_logger(stderr: std::process::ChildStderr) {
    let echo_console = std::env::var_os("AETHER_DEBUG_CONSOLE").is_some();
    std::thread::Builder::new()
        .name("gecko-stderr".to_owned())
        .spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                if echo_console
                    && (line.contains("AETHER_")
                        || line.contains("Extension")
                        || line.contains("Conduit")
                        || line.contains("JavaScript Error"))
                {
                    eprintln!("GECKO_STDERR: {line}");
                }
                if cfg!(debug_assertions) {
                    tracing::debug!(target: "gecko_stderr", "{line}");
                }
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::ipc::{ButtonAction, KeyAction, MouseButtonKind};
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    #[test]
    fn gecko_engine_renders_real_dom_handles_input_and_shuts_down()
    -> Result<(), Box<dyn std::error::Error>> {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-rust-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let html = concat!(
            "<!doctype html><html><head><meta charset='utf-8'><title>RUST_INIT</title>",
            "<style>html,body{margin:0;padding:0;background:rgb(18,75,195);}</style>",
            "</head><body>",
            "<button id='b' style='position:fixed;left:10px;top:10px;width:180px;height:60px;' ",
            "onclick='document.documentElement.style.background=\"rgb(45,170,85)\";document.body.style.background=\"rgb(45,170,85)\";document.title=\"RUST_CLICKED\";'>Go</button>",
            "</body></html>"
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(4) {
                let mut sock = stream;
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(response.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;

        let deadline = Instant::now() + Duration::from_secs(25);
        let mut ready_ver = None;
        while Instant::now() < deadline {
            match rx.try_recv() {
                Ok(EngineEvent::Ready { gecko_version }) => {
                    ready_ver = Some(gecko_version);
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        assert!(ready_ver.is_some(), "Gecko failed to emit Ready event");

        host.send(EngineCommand::ApplyPrefs {
            cookie_behavior: 5,
            https_only: false,
            do_not_track: true,
            download_dir: profile_dir.to_string_lossy().into_owned(),
            use_download_dir: true,
            dark_theme: true,
            int_prefs: Default::default(),
            bool_prefs: Default::default(),
        })?;
        host.send(EngineCommand::CreateSession {
            session_id: "it-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;

        let mut loaded = false;
        while Instant::now() < deadline {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title })
                    if session_id == "it-1" && title == "RUST_INIT" =>
                {
                    loaded = true;
                }
                Ok(EngineEvent::LoadingChanged {
                    session_id,
                    is_loading: false,
                }) if session_id == "it-1" && loaded => break,
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        assert!(loaded, "Initial document failed to load in Gecko");

        // Wait for blue background pixel at (400, 300).
        let mut got_blue = false;
        let frame_deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < frame_deadline {
            while rx.try_recv().is_ok() {}
            if let Some(snap) = host.poll_frame("it-1")
                && snap.width == 800
                && snap.height == 600
            {
                let idx = (300 * snap.width as usize + 400) * 4;
                if snap.bgra_pixels[idx..idx + 4] == [195, 75, 18, 255] {
                    got_blue = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(
            got_blue,
            "SharedFrameReader did not observe Gecko BGRA pixel (18,75,195)"
        );

        std::thread::sleep(Duration::from_millis(200));
        host.send(EngineCommand::MouseMove {
            session_id: "it-1".to_owned(),
            x: 60.0,
            y: 35.0,
            modifiers: 0,
        })?;
        host.send(EngineCommand::MouseButton {
            session_id: "it-1".to_owned(),
            x: 60.0,
            y: 35.0,
            button: MouseButtonKind::Left,
            action: ButtonAction::Down,
            modifiers: 0,
        })?;
        host.send(EngineCommand::MouseButton {
            session_id: "it-1".to_owned(),
            x: 60.0,
            y: 35.0,
            button: MouseButtonKind::Left,
            action: ButtonAction::Up,
            modifiers: 0,
        })?;
        host.send(EngineCommand::KeyEvent {
            session_id: "it-1".to_owned(),
            action: KeyAction::Down,
            key: "tab".to_owned(),
            code: "tab".to_owned(),
            key_code: 0,
            modifiers: 0,
        })?;

        let mut clicked = false;
        let click_deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < click_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title })
                    if session_id == "it-1" && title == "RUST_CLICKED" =>
                {
                    clicked = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        assert!(clicked, "Gecko failed to handle real mouse click");

        let mut got_green = false;
        let green_deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < green_deadline {
            if let Some(snap) = host.poll_frame("it-1") {
                let idx = (300 * snap.width as usize + 400) * 4;
                if snap.bgra_pixels[idx..idx + 4] == [85, 170, 45, 255] {
                    got_green = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(
            got_green,
            "SharedFrameReader did not observe repainted green pixel (45,170,85)"
        );

        host.shutdown();
        assert_eq!(host.status(), &EngineStatus::Stopped);
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn gecko_dxgi_renders_real_dom_and_verifies_gpu_pixels()
    -> Result<(), Box<dyn std::error::Error>> {
        use rust_glass::wgpu;
        use windows::Win32::Foundation::{
            CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE,
        };
        use windows::Win32::Graphics::Direct3D12::{ID3D12Fence, ID3D12Resource};
        use windows::Win32::System::Threading::{
            GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE,
        };

        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-dxgi-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let rt = tokio::runtime::Builder::new_current_thread().build()?;
        let Ok(adapter) = rt.block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })) else {
            return Ok(());
        };
        let Ok((device, queue)) =
            rt.block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
        else {
            return Ok(());
        };

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let html = concat!(
            "<!doctype html><html><head><meta charset='utf-8'><title>DXGI_INIT</title>",
            "<style>html,body{margin:0;padding:0;background:rgb(18,75,195);}</style>",
            "</head><body>",
            "<button id='b' style='position:fixed;left:10px;top:10px;width:180px;height:60px;' ",
            "onclick='document.documentElement.style.background=\"rgb(45,170,85)\";document.body.style.background=\"rgb(45,170,85)\";document.title=\"DXGI_CLICKED\";'>Go</button>",
            "</body></html>"
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(4) {
                let mut sock = stream;
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(response.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn_with_hw(&paths, tx, true)?;

        let deadline = Instant::now() + Duration::from_secs(25);
        while Instant::now() < deadline {
            match rx.try_recv() {
                Ok(EngineEvent::Ready { .. }) => break,
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(_) => break,
            }
        }

        host.send(EngineCommand::CreateSession {
            session_id: "dxgi-it".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;

        let mut loaded = false;
        while Instant::now() < deadline {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title })
                    if session_id == "dxgi-it" && title == "DXGI_INIT" =>
                {
                    loaded = true;
                }
                Ok(EngineEvent::LoadingChanged {
                    session_id,
                    is_loading: false,
                }) if session_id == "dxgi-it" && loaded => break,
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(_) => break,
            }
        }
        assert!(loaded, "Initial document failed to load in DXGI mode");

        let read_gpu_pixel =
            |meta: &crate::platform::shm::DxgiFrameMetadata, px: u32, py: u32| -> Option<[u8; 4]> {
                let slot = meta.active_slot & 1;
                // SAFETY: Local test opening Gecko's shared DXGI texture & fence into wgpu DX12.
                unsafe {
                    let proc_h = OpenProcess(PROCESS_DUP_HANDLE, false, meta.gecko_pid).ok()?;
                    let mut dup_tex = HANDLE::default();
                    let mut dup_fence = HANDLE::default();
                    let ok_t = DuplicateHandle(
                        proc_h,
                        HANDLE(meta.tex_handles[slot] as usize as *mut _),
                        GetCurrentProcess(),
                        &mut dup_tex,
                        0,
                        false,
                        DUPLICATE_SAME_ACCESS,
                    )
                    .is_ok();
                    let ok_f = DuplicateHandle(
                        proc_h,
                        HANDLE(meta.fence_handle as usize as *mut _),
                        GetCurrentProcess(),
                        &mut dup_fence,
                        0,
                        false,
                        DUPLICATE_SAME_ACCESS,
                    )
                    .is_ok();
                    let _ = CloseHandle(proc_h);
                    if !ok_t || !ok_f {
                        if !dup_tex.is_invalid() {
                            let _ = CloseHandle(dup_tex);
                        }
                        if !dup_fence.is_invalid() {
                            let _ = CloseHandle(dup_fence);
                        }
                        return None;
                    }
                    let hal_dev = device.as_hal::<wgpu::hal::api::Dx12>()?;
                    let mut res: Option<ID3D12Resource> = None;
                    let mut fence: Option<ID3D12Fence> = None;
                    let _ = hal_dev.raw_device().OpenSharedHandle(dup_tex, &mut res);
                    let _ = hal_dev.raw_device().OpenSharedHandle(dup_fence, &mut fence);
                    let _ = CloseHandle(dup_tex);
                    let _ = CloseHandle(dup_fence);
                    let res = res?;
                    let fence = fence?;
                    hal_dev.raw_queue().Wait(&fence, meta.fence_value).ok()?;
                    let size = wgpu::Extent3d {
                        width: meta.width,
                        height: meta.height,
                        depth_or_array_layers: 1,
                    };
                    let hal_tex = wgpu::hal::dx12::Device::texture_from_raw(
                        res,
                        wgpu::TextureFormat::Bgra8Unorm,
                        wgpu::TextureDimension::D2,
                        size,
                        1,
                        1,
                    );
                    let tex = device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
                        hal_tex,
                        &wgpu::TextureDescriptor {
                            label: Some("dxgi-readback-src"),
                            size,
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: wgpu::TextureFormat::Bgra8Unorm,
                            usage: wgpu::TextureUsages::COPY_SRC,
                            view_formats: &[],
                        },
                        wgpu::TextureUses::COPY_SRC,
                    );
                    let staging = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("dxgi-readback-buf"),
                        size: 256,
                        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                        mapped_at_creation: false,
                    });
                    let mut enc = device.create_command_encoder(&Default::default());
                    enc.copy_texture_to_buffer(
                        wgpu::TexelCopyTextureInfo {
                            texture: &tex,
                            mip_level: 0,
                            origin: wgpu::Origin3d { x: px, y: py, z: 0 },
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::TexelCopyBufferInfo {
                            buffer: &staging,
                            layout: wgpu::TexelCopyBufferLayout {
                                offset: 0,
                                bytes_per_row: Some(256),
                                rows_per_image: Some(1),
                            },
                        },
                        wgpu::Extent3d {
                            width: 1,
                            height: 1,
                            depth_or_array_layers: 1,
                        },
                    );
                    queue.submit([enc.finish()]);
                    let slice = staging.slice(0..4);
                    let (stx, srx) = std::sync::mpsc::channel();
                    slice.map_async(wgpu::MapMode::Read, move |r| {
                        let _ = stx.send(r);
                    });
                    let _ = device.poll(wgpu::PollType::wait_indefinitely());
                    srx.recv().ok()?.ok()?;
                    let mapped = slice.get_mapped_range().ok()?;
                    let pixel = [mapped[0], mapped[1], mapped[2], mapped[3]];
                    drop(mapped);
                    staging.unmap();
                    Some(pixel)
                }
            };

        let mut scratch = Vec::new();
        let mut got_blue = false;
        let frame_deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < frame_deadline {
            while rx.try_recv().is_ok() {}
            if let Some(crate::platform::shm::FrameUpdate::Dxgi(meta)) =
                host.poll_frame_update("dxgi-it", &mut scratch)
                && meta.width == 800
                && meta.height == 600
                && let Some(px) = read_gpu_pixel(&meta, 400, 300)
                && px == [195, 75, 18, 255]
            {
                got_blue = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            got_blue,
            "DXGI GPU texture did not contain expected blue pixel [195,75,18,255]"
        );

        std::thread::sleep(Duration::from_millis(150));
        host.send(EngineCommand::MouseMove {
            session_id: "dxgi-it".to_owned(),
            x: 60.0,
            y: 35.0,
            modifiers: 0,
        })?;
        host.send(EngineCommand::MouseButton {
            session_id: "dxgi-it".to_owned(),
            x: 60.0,
            y: 35.0,
            button: MouseButtonKind::Left,
            action: ButtonAction::Down,
            modifiers: 0,
        })?;
        host.send(EngineCommand::MouseButton {
            session_id: "dxgi-it".to_owned(),
            x: 60.0,
            y: 35.0,
            button: MouseButtonKind::Left,
            action: ButtonAction::Up,
            modifiers: 0,
        })?;

        let mut clicked = false;
        let click_deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < click_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title })
                    if session_id == "dxgi-it" && title == "DXGI_CLICKED" =>
                {
                    clicked = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(_) => break,
            }
        }
        assert!(clicked, "Gecko DXGI mode failed to handle mouse click");

        let mut got_green = false;
        let green_deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < green_deadline {
            if let Some(crate::platform::shm::FrameUpdate::Dxgi(meta)) =
                host.poll_frame_update("dxgi-it", &mut scratch)
                && let Some(px) = read_gpu_pixel(&meta, 400, 300)
                && px == [85, 170, 45, 255]
            {
                got_green = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            got_green,
            "DXGI GPU texture did not contain expected green pixel [85,170,45,255]"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[cfg(target_os = "windows")]
    fn run_perf_bench(use_hw: bool) -> Result<(), Box<dyn std::error::Error>> {
        use rust_glass::wgpu;

        let tag = if use_hw { "DXGI" } else { "SWGL" };
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-perf-{tag}-{}", uuid::Uuid::new_v4()));
        let paths = discover_gecko_runtime(&profile_dir)?;

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let html = r#"<!doctype html><html><head><meta charset='utf-8'><title>BENCH_READY</title>
<style>
  html, body { margin: 0; padding: 0; background: linear-gradient(135deg,#0f172a,#1e293b); color: #eee; font-family: sans-serif; overflow: hidden; }
  #board { display: grid; grid-template-columns: repeat(10, 1fr); gap: 6px; padding: 10px; }
  .card { padding: 8px; border-radius: 10px; background: rgba(59,130,246,0.22); border: 1px solid rgba(255,255,255,0.18); box-shadow: 0 4px 14px rgba(0,0,0,0.35); backdrop-filter: blur(12px); will-change: transform; }
  .card.active { background: rgba(16,185,129,0.45); transform: translate3d(4px, -2px, 0) scale(1.03); }
</style></head><body>
<div id='board'></div>
<canvas id='c' width='1280' height='360'></canvas>
<script>
(function() {
  const tJs0 = performance.now();
  let acc = 0;
  for (let i = 1; i <= 5000000; i++) {
    acc = (acc + ((i * 2654435761) >>> 0)) % 1000000007;
  }
  const jsMs = performance.now() - tJs0;

  const board = document.getElementById('board');
  const tDom0 = performance.now();
  let layoutSum = 0;
  for (let iter = 0; iter < 150; iter++) {
    board.textContent = '';
    const frag = document.createDocumentFragment();
    for (let j = 0; j < 80; j++) {
      const d = document.createElement('div');
      d.className = (j + iter) % 3 === 0 ? 'card active' : 'card';
      d.textContent = 'Item ' + iter + ':' + j;
      frag.appendChild(d);
    }
    board.appendChild(frag);
    layoutSum += board.lastElementChild.getBoundingClientRect().height;
    const cards = board.children;
    for (let j = 0; j < cards.length; j += 2) {
      cards[j].classList.toggle('active');
    }
    layoutSum += board.firstElementChild.getBoundingClientRect().width;
  }
  const domMs = performance.now() - tDom0;

  const canvas = document.getElementById('c');
  const ctx = canvas.getContext('2d');
  let frames = 0;
  const tRaf0 = performance.now();
  function step(now) {
    frames++;
    ctx.fillStyle = '#0f172a';
    ctx.fillRect(0, 0, 1280, 360);
    for (let k = 0; k < 60; k++) {
      const x = ((frames * 7 + k * 31) % 1200);
      const y = ((frames * 3 + k * 19) % 300);
      ctx.fillStyle = k % 2 ? '#3b82f6' : '#10b981';
      ctx.fillRect(x, y, 56, 32);
    }
    const cards = board.children;
    for (let j = 0; j < cards.length; j += 8) {
      cards[j].style.transform = `translate3d(${(frames + j) % 12}px, ${(frames % 6)}px, 0)`;
    }
    if (now - tRaf0 < 1200) {
      requestAnimationFrame(step);
    } else {
      const rafMs = now - tRaf0;
      const fps = (frames * 1000 / rafMs).toFixed(1);
      document.title = `DONE|js=${jsMs.toFixed(1)}|dom=${domMs.toFixed(1)}|rafFrames=${frames}|rafFps=${fps}|chk=${acc % 97}|${Math.round(layoutSum)}`;
    }
  }
  requestAnimationFrame(step);
})();
</script></body></html>"#;

        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(4) {
                let mut sock = stream;
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(response.as_bytes());
                let _ = sock.flush();
            }
        });

        let gpu_ctx = if use_hw {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: wgpu::Backends::DX12,
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            });
            let rt = tokio::runtime::Builder::new_current_thread().build()?;
            let adapter = rt.block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            }))?;
            let (device, queue) =
                rt.block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
            Some((device, queue))
        } else {
            None
        };

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn_with_hw(&paths, tx, use_hw)?;

        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            match rx.try_recv() {
                Ok(EngineEvent::Ready { .. }) => break,
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(_) => break,
            }
        }

        let mut int_prefs = std::collections::BTreeMap::new();
        int_prefs.insert("layout.frame_rate".to_owned(), -1);
        host.send(EngineCommand::ApplyPrefs {
            cookie_behavior: 5,
            https_only: false,
            do_not_track: true,
            download_dir: profile_dir.to_string_lossy().into_owned(),
            use_download_dir: true,
            dark_theme: true,
            int_prefs,
            bool_prefs: Default::default(),
        })?;

        let sid = format!("bench-{tag}");
        host.send(EngineCommand::CreateSession {
            session_id: sid.clone(),
            width: 1920,
            height: 1080,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;

        let mut result_title = String::new();
        let mut dxgi_frames = 0u64;
        let mut shm_full_frames = 0u64;
        let mut shm_dirty_frames = 0u64;
        let mut scratch = Vec::new();
        let mut poll_total = Duration::ZERO;
        let mut waiter: Option<crate::platform::shm::FrameEventWaiter> = None;
        let mut dst_tex: Option<wgpu::Texture> = None;
        let mut cached_meta: Option<(
            u32,
            [Option<wgpu::Texture>; 2],
            Option<windows::Win32::Graphics::Direct3D12::ID3D12Fence>,
        )> = None;

        let start = Instant::now();
        let bench_deadline = start + Duration::from_secs(20);
        while Instant::now() < bench_deadline {
            while let Ok(ev) = rx.try_recv() {
                if let EngineEvent::TitleChanged { session_id, title } = ev
                    && session_id == sid
                    && title.starts_with("DONE|")
                {
                    result_title = title;
                }
            }
            if waiter.is_none()
                && let Some(ev_name) = host.session_event_name(&sid)
            {
                waiter = crate::platform::shm::FrameEventWaiter::open(&ev_name);
            }
            let t0 = Instant::now();
            if let Some(upd) = host.poll_frame_update(&sid, &mut scratch) {
                match upd {
                    crate::platform::shm::FrameUpdate::Dxgi(meta) => {
                        dxgi_frames += 1;
                        if let Some((ref device, ref queue)) = gpu_ctx {
                            let slot = meta.active_slot & 1;
                            let need_reopen =
                                cached_meta.as_ref().is_none_or(|c| c.0 != meta.generation);
                            if need_reopen {
                                use windows::Win32::Foundation::{
                                    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE,
                                };
                                use windows::Win32::Graphics::Direct3D12::{
                                    ID3D12Fence, ID3D12Resource,
                                };
                                use windows::Win32::System::Threading::{
                                    GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE,
                                };
                                // SAFETY: Opening Gecko's shared DXGI handles in local test.
                                unsafe {
                                    if let Ok(proc_h) =
                                        OpenProcess(PROCESS_DUP_HANDLE, false, meta.gecko_pid)
                                    {
                                        let mut slots = [None, None];
                                        for (i, slot_ref) in slots.iter_mut().enumerate() {
                                            let mut dup = HANDLE::default();
                                            if DuplicateHandle(
                                                proc_h,
                                                HANDLE(meta.tex_handles[i] as usize as *mut _),
                                                GetCurrentProcess(),
                                                &mut dup,
                                                0,
                                                false,
                                                DUPLICATE_SAME_ACCESS,
                                            )
                                            .is_ok()
                                            {
                                                if let Some(hal_dev) =
                                                    device.as_hal::<wgpu::hal::api::Dx12>()
                                                {
                                                    let mut res: Option<ID3D12Resource> = None;
                                                    if hal_dev
                                                        .raw_device()
                                                        .OpenSharedHandle(dup, &mut res)
                                                        .is_ok()
                                                        && let Some(r) = res
                                                    {
                                                        let size = wgpu::Extent3d {
                                                            width: meta.width,
                                                            height: meta.height,
                                                            depth_or_array_layers: 1,
                                                        };
                                                        let hal_tex = wgpu::hal::dx12::Device::texture_from_raw(
                                                            r,
                                                            wgpu::TextureFormat::Bgra8Unorm,
                                                            wgpu::TextureDimension::D2,
                                                            size,
                                                            1,
                                                            1,
                                                        );
                                                        let desc = wgpu::TextureDescriptor {
                                                            label: Some("bench-dxgi"),
                                                            size,
                                                            mip_level_count: 1,
                                                            sample_count: 1,
                                                            dimension: wgpu::TextureDimension::D2,
                                                            format: wgpu::TextureFormat::Bgra8Unorm,
                                                            usage: wgpu::TextureUsages::COPY_SRC,
                                                            view_formats: &[],
                                                        };
                                                        *slot_ref = Some(
                                                            device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
                                                                hal_tex,
                                                                &desc,
                                                                wgpu::TextureUses::COPY_SRC,
                                                            ),
                                                        );
                                                    }
                                                }
                                                let _ = CloseHandle(dup);
                                            }
                                        }
                                        let mut fence_out: Option<ID3D12Fence> = None;
                                        let mut dup_f = HANDLE::default();
                                        if DuplicateHandle(
                                            proc_h,
                                            HANDLE(meta.fence_handle as usize as *mut _),
                                            GetCurrentProcess(),
                                            &mut dup_f,
                                            0,
                                            false,
                                            DUPLICATE_SAME_ACCESS,
                                        )
                                        .is_ok()
                                        {
                                            if let Some(hal_dev) =
                                                device.as_hal::<wgpu::hal::api::Dx12>()
                                            {
                                                let _ = hal_dev
                                                    .raw_device()
                                                    .OpenSharedHandle(dup_f, &mut fence_out);
                                            }
                                            let _ = CloseHandle(dup_f);
                                        }
                                        let _ = CloseHandle(proc_h);
                                        cached_meta = Some((meta.generation, slots, fence_out));
                                    }
                                }
                                dst_tex = Some(device.create_texture(&wgpu::TextureDescriptor {
                                    label: Some("bench-dst"),
                                    size: wgpu::Extent3d {
                                        width: meta.width,
                                        height: meta.height,
                                        depth_or_array_layers: 1,
                                    },
                                    mip_level_count: 1,
                                    sample_count: 1,
                                    dimension: wgpu::TextureDimension::D2,
                                    format: wgpu::TextureFormat::Bgra8Unorm,
                                    usage: wgpu::TextureUsages::COPY_DST
                                        | wgpu::TextureUsages::TEXTURE_BINDING,
                                    view_formats: &[],
                                }));
                            }
                            if let Some(ref c) = cached_meta
                                && let Some(ref src) = c.1[slot]
                                && let Some(ref fence) = c.2
                                && let Some(ref dst) = dst_tex
                            {
                                // SAFETY: GPU queue wait + GPU blit.
                                unsafe {
                                    if let Some(hal_dev) = device.as_hal::<wgpu::hal::api::Dx12>() {
                                        let _ = hal_dev.raw_queue().Wait(fence, meta.fence_value);
                                    }
                                }
                                let mut enc = device.create_command_encoder(&Default::default());
                                enc.copy_texture_to_texture(
                                    src.as_image_copy(),
                                    dst.as_image_copy(),
                                    wgpu::Extent3d {
                                        width: meta.width,
                                        height: meta.height,
                                        depth_or_array_layers: 1,
                                    },
                                );
                                queue.submit([enc.finish()]);
                            }
                        }
                    }
                    crate::platform::shm::FrameUpdate::ShmFull { .. } => {
                        shm_full_frames += 1;
                    }
                    crate::platform::shm::FrameUpdate::ShmDirty { .. } => {
                        shm_dirty_frames += 1;
                    }
                }
            }
            poll_total += t0.elapsed();
            if !result_title.is_empty() {
                break;
            }
            if let Some(ref w) = waiter {
                w.wait(4);
            } else {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        if let Some((ref device, _)) = gpu_ctx {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }

        let wall_ms = start.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "PERF_{tag}: {result_title} | dxgi={dxgi_frames} | shm_full={shm_full_frames} | shm_dirty={shm_dirty_frames} | wall_ms={wall_ms:.1} | poll_copy_ms={:.2}",
            poll_total.as_secs_f64() * 1000.0
        );
        assert!(
            !result_title.is_empty(),
            "Benchmark {tag} did not finish within timeout"
        );
        if use_hw {
            assert!(dxgi_frames > 0, "Expected DXGI GPU frames in {tag} mode");
        }

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_anti_adblock_spoofs_detectors_and_surrogates() -> Result<(), Box<dyn std::error::Error>>
    {
        use crate::browser::AdblockEngine;

        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-spoof-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();

        let main_html = concat!(
            "<!doctype html><html><head><meta charset='utf-8'><title>INIT</title></head>",
            "<body><div id='modal' class='adblock-modal'>ADBLOCK MODAL</div><script>",
            "(async function(){",
            "var canRun=(window.canRunAds===true && window.isAdBlockActive===false)?1:0;",
            "var babDet=0,babNot=0;",
            "try{var b=new window.BlockAdBlock({checkOnLoad:true});b.onDetected(function(){babDet=1;}).onNotDetected(function(){babNot=1;});}catch(e){}",
            "var fabDet=0,fabNot=0;",
            "try{window.fuckAdBlock.onDetected(function(){fabDet=1;}).onNotDetected(function(){fabNot=1;});}catch(e){}",
            "var scriptOk=await new Promise(function(res){var s=document.createElement('script');s.src='https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js';s.onload=function(){res(1);};s.onerror=function(){res(0);};document.head.appendChild(s);});",
            "var adsLoaded=(window.adsbygoogle&&window.adsbygoogle.loaded===true)?1:0;",
            "var fetchOk=0;try{var r=await fetch('https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js');fetchOk=(r&&r.ok&&r.status===200)?1:0;}catch(e){}",
            "var xhrOk=await new Promise(function(res){try{var x=new XMLHttpRequest();x.open('GET','https://doubleclick.net/ads.js');x.onload=function(){res(x.status===200?1:0);};x.onerror=function(){res(0);};x.send();}catch(e){res(0);}});",
            "await new Promise(function(r){setTimeout(r,80);});",
            "var modalHidden=(getComputedStyle(document.getElementById('modal')).display==='none')?1:0;",
            "var babOk=(babDet===0&&babNot===1)?'ok':'fail('+babDet+','+babNot+')';",
            "var fabOk=(fabDet===0&&fabNot===1)?'ok':'fail('+fabDet+','+fabNot+')';",
            "document.title='SPOOF_RES|canRun='+canRun+'|bab='+babOk+'|fab='+fabOk+'|script='+scriptOk+'|ads='+adsLoaded+'|fetch='+fetchOk+'|xhr='+xhrOk+'|modal='+modalHidden;",
            "})();",
            "</script></body></html>"
        );
        let paused_html = concat!(
            "<!doctype html><html><head><meta charset='utf-8'><title>PAUSED_INIT</title></head>",
            "<body><div id='modal' class='adblock-modal'>ADBLOCK MODAL</div>",
            "<script src='/ads.js'></script>",
            "<script>",
            "var hasBab=(typeof window.BlockAdBlock!=='undefined')?1:0;",
            "var realHit=(window.__AETHER_REAL_ADS===true)?1:0;",
            "var modalVis=(getComputedStyle(document.getElementById('modal')).display!=='none')?1:0;",
            "document.title='PAUSED_RES|hasBab='+hasBab+'|realHit='+realHit+'|modalVis='+modalVis;",
            "</script></body></html>"
        );
        let ads_js = "window.__AETHER_REAL_ADS=true;";

        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(12) {
                let mut sock = stream;
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (ctype, body) = if first_line.contains("GET /ads.js") {
                    ("application/javascript; charset=utf-8", ads_js)
                } else if first_line.contains("GET /paused") {
                    ("text/html; charset=utf-8", paused_html)
                } else {
                    ("text/html; charset=utf-8", main_html)
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;

        let ready_deadline = Instant::now() + Duration::from_secs(25);
        let mut ready = false;
        while Instant::now() < ready_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::Ready { .. }) => {
                    ready = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
        assert!(ready, "Gecko failed to emit Ready event");

        let engine =
            AdblockEngine::from_bundled_and_custom(&["127.0.0.1##.adblock-modal".to_owned()], &[]);
        let compiled = engine.export_for_gecko(&[]);
        host.send(EngineCommand::SetAdblockRules {
            enabled: true,
            spoof_enabled: true,
            block_domains: compiled.block_domains.clone(),
            allow_domains: compiled.allow_domains.clone(),
            site_allow_domains: compiled.site_allow_domains.clone(),
            url_substrings: compiled.url_substrings.clone(),
            redirect_rules: compiled.redirect_rules.clone(),
            scriptlet_rules: compiled.scriptlet_rules.clone(),
            cosmetic_rules: compiled.cosmetic_rules.clone(),
        })?;

        host.send(EngineCommand::CreateSession {
            session_id: "spoof-1".to_owned(),
            width: 640,
            height: 480,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: false,
            adopted_browser_id: None,
        })?;

        let mut spoof_title = String::new();
        let mut blocked_events = 0usize;
        let check_deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < check_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::AdBlocked { .. }) => {
                    blocked_events += 1;
                }
                Ok(EngineEvent::TitleChanged { session_id, title })
                    if session_id == "spoof-1" && title.starts_with("SPOOF_RES|") =>
                {
                    spoof_title = title;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
        assert_eq!(
            spoof_title, "SPOOF_RES|canRun=1|bab=ok|fab=ok|script=1|ads=1|fetch=1|xhr=1|modal=1",
            "Anti-adblock spoofing assertions failed in live Gecko; blocked_events={blocked_events}"
        );
        assert!(
            blocked_events > 0,
            "Expected AdBlocked telemetry for surrogate-handled script request"
        );

        // Verify pausing 127.0.0.1 cleanly disables both blocking and spoofing for that site.
        let paused_compiled = engine.export_for_gecko(&["127.0.0.1".to_owned()]);
        host.send(EngineCommand::SetAdblockRules {
            enabled: true,
            spoof_enabled: true,
            block_domains: paused_compiled.block_domains,
            allow_domains: paused_compiled.allow_domains,
            site_allow_domains: paused_compiled.site_allow_domains,
            url_substrings: paused_compiled.url_substrings,
            redirect_rules: paused_compiled.redirect_rules,
            scriptlet_rules: paused_compiled.scriptlet_rules,
            cosmetic_rules: paused_compiled.cosmetic_rules,
        })?;
        host.send(EngineCommand::Navigate {
            session_id: "spoof-1".to_owned(),
            url: format!("http://127.0.0.1:{port}/paused"),
        })?;

        let mut paused_title = String::new();
        let paused_deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < paused_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title })
                    if session_id == "spoof-1" && title.starts_with("PAUSED_RES|") =>
                {
                    paused_title = title;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
        assert_eq!(
            paused_title, "PAUSED_RES|hasBab=0|realHit=1|modalVis=1",
            "Per-site pause did not restore unspoofed behavior cleanly"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_find_redirects_hover_and_devtools() -> Result<(), Box<dyn std::error::Error>> {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-ux-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();

        let main_html = concat!(
            "<!doctype html><html><head><meta charset='utf-8'><title>UX_MAIN</title>",
            "<style>body{margin:0;font-family:sans-serif;}</style></head><body>",
            "<a id='lnk' href='/target' style='position:fixed;left:0;top:0;width:240px;height:80px;display:block;'>Hover Link</a>",
            "<button id='btn' onclick='window.open(\"/pop\", \"_blank\")' style='position:fixed;left:0;top:90px;width:240px;height:80px;'>Open Popup</button>",
            "<p style='margin-top:200px;'>alpha needle beta needle gamma</p>",
            "</body></html>"
        );
        let pop_html =
            "<!doctype html><html><head><title>POPUP_OK</title></head><body>Popped!</body></html>";
        let target_html =
            "<!doctype html><html><head><title>TARGET_OK</title></head><body>Target!</body></html>";

        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(12) {
                let mut sock = stream;
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body = if first_line.contains("GET /pop") {
                    pop_html
                } else if first_line.contains("GET /target") {
                    target_html
                } else {
                    main_html
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;

        let ready_deadline = Instant::now() + Duration::from_secs(25);
        let mut ready = false;
        while Instant::now() < ready_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::Ready { .. }) => {
                    ready = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(_) => break,
            }
        }
        assert!(ready, "Gecko failed Ready");

        host.send(EngineCommand::CreateSession {
            session_id: "ux-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;

        let mut loaded = false;
        let load_deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < load_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title })
                    if session_id == "ux-1" && title == "UX_MAIN" =>
                {
                    loaded = true;
                }
                Ok(EngineEvent::LoadingChanged {
                    session_id,
                    is_loading: false,
                }) if session_id == "ux-1" && loaded => break,
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(_) => break,
            }
        }
        assert!(loaded, "Failed to load main test page");

        // 1. Hover over <a href='/target'> and check HoverUrlChanged.
        std::thread::sleep(Duration::from_millis(120));
        host.send(EngineCommand::MouseMove {
            session_id: "ux-1".to_owned(),
            x: 80.0,
            y: 40.0,
            modifiers: 0,
        })?;
        let mut hovered_url = String::new();
        let hover_deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < hover_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::HoverUrlChanged { session_id, url })
                    if session_id == "ux-1" && url.ends_with("/target") =>
                {
                    hovered_url = url;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(_) => break,
            }
        }
        assert!(
            hovered_url.ends_with("/target"),
            "Expected hover preview URL ending in /target, got '{hovered_url}'"
        );

        // 2. Click <button onclick='window.open("/pop", "_blank")'> and verify tab adoption.
        host.send(EngineCommand::MouseMove {
            session_id: "ux-1".to_owned(),
            x: 80.0,
            y: 120.0,
            modifiers: 0,
        })?;
        host.send(EngineCommand::MouseButton {
            session_id: "ux-1".to_owned(),
            button: MouseButtonKind::Left,
            action: ButtonAction::Down,
            x: 80.0,
            y: 120.0,
            modifiers: 0,
        })?;
        host.send(EngineCommand::MouseButton {
            session_id: "ux-1".to_owned(),
            button: MouseButtonKind::Left,
            action: ButtonAction::Up,
            x: 80.0,
            y: 120.0,
            modifiers: 0,
        })?;

        let mut pending_id = String::new();
        let pop_deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < pop_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::OpenTabRequested {
                    pending_browser_id, ..
                }) => {
                    pending_id = pending_browser_id;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(_) => break,
            }
        }
        assert!(
            !pending_id.is_empty(),
            "Button window.open('/pop') failed to emit OpenTabRequested"
        );

        host.send(EngineCommand::CreateSession {
            session_id: "ux-pop".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: None,
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: Some(pending_id),
        })?;
        let mut pop_title_ok = false;
        let adop_deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < adop_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title })
                    if session_id == "ux-pop" && title == "POPUP_OK" =>
                {
                    pop_title_ok = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(_) => break,
            }
        }
        assert!(pop_title_ok, "Adopted popup tab did not render POPUP_OK");

        // 3. FindInPage ('needle') on ux-1.
        host.send(EngineCommand::FindInPage {
            session_id: "ux-1".to_owned(),
            query: "needle".to_owned(),
            find_next: false,
            backwards: false,
            case_sensitive: false,
        })?;
        let mut find_total = 0i32;
        let mut find_found = false;
        let find_deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < find_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::FindResult {
                    session_id,
                    total,
                    found,
                    ..
                }) if session_id == "ux-1" && found && total >= 2 => {
                    find_total = total;
                    find_found = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(_) => break,
            }
        }
        assert!(
            find_found && find_total == 2,
            "FindInPage expected 2 matches for 'needle', got found={find_found} total={find_total}"
        );

        // 4. OpenDevTools session cleanly and verify DevTools toolbox renders.
        host.send(EngineCommand::OpenDevTools {
            target_session_id: "ux-1".to_owned(),
            devtools_session_id: "ux-dev".to_owned(),
            tool_id: "inspector".to_owned(),
            inspect_element: false,
            width: 800,
            height: 300,
            dark_mode: true,
        })?;
        let mut dev_created = false;
        let mut dev_loaded = false;
        let mut dev_frame_ready = false;
        let mut dev_title = String::new();
        let dev_deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < dev_deadline {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    EngineEvent::SessionCreated { session_id, .. } if session_id == "ux-dev" => {
                        dev_created = true;
                    }
                    EngineEvent::TitleChanged { session_id, title } if session_id == "ux-dev" => {
                        dev_title = title;
                    }
                    EngineEvent::LoadingChanged {
                        session_id,
                        is_loading: false,
                    } if session_id == "ux-dev" => {
                        dev_loaded = true;
                    }
                    EngineEvent::LoadError {
                        session_id,
                        url,
                        message,
                    } if session_id == "ux-dev" => {
                        panic!("Unexpected DevTools LoadError ({url}): {message}");
                    }
                    EngineEvent::EngineError { message } => {
                        panic!("Unexpected DevTools error: {message}");
                    }
                    _ => {}
                }
            }
            if dev_created && let Some(snap) = host.poll_frame("ux-dev") {
                let non_uniform = !snap.bgra_pixels.is_empty()
                    && snap
                        .bgra_pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|px| px != &snap.bgra_pixels[0..4]);
                if non_uniform {
                    dev_frame_ready = true;
                }
            }
            if dev_created && dev_loaded && dev_frame_ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            dev_created
                && dev_loaded
                && dev_frame_ready
                && !dev_title.to_ascii_lowercase().contains("problem loading")
                && !dev_title.to_ascii_lowercase().contains("not found")
                && !dev_title.to_ascii_lowercase().contains("error"),
            "DevTools toolbox session failed (created={dev_created}, loaded={dev_loaded}, frame={dev_frame_ready}, title='{dev_title}')"
        );

        // Verify DevTools required preferences such as `devtools.toolbox.zoomValue` are registered cleanly.
        host.send(EngineCommand::ListGeckoPrefs {
            filter: "devtools.toolbox.zoomValue".to_owned(),
        })?;
        let mut saw_zoom_pref = false;
        let pref_deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < pref_deadline {
            while let Ok(ev) = rx.try_recv() {
                if let EngineEvent::GeckoPrefsList { prefs } = ev {
                    saw_zoom_pref = prefs
                        .iter()
                        .any(|p| p.name == "devtools.toolbox.zoomValue" && p.value_json == "1");
                }
            }
            if saw_zoom_pref {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            saw_zoom_pref,
            "devtools.toolbox.zoomValue must be registered so ToolboxHostManager::setMinWidthWithZoom never throws 0x8000ffff"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_css_animations_hover_and_wheel_work() -> Result<(), Box<dyn std::error::Error>> {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-css-anim-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let html = concat!(
            "<!doctype html><html><head><meta charset='utf-8'><title>CSS_CHECK</title><style>",
            "@keyframes pulse { 0% { background: rgb(255,0,0); } 50% { background: rgb(0,255,0); } 100% { background: rgb(255,0,0); } }",
            "#anim { position:fixed;left:0;top:0;width:120px;height:120px;animation:pulse 0.25s linear infinite; }",
            "#hov { position:fixed;left:140px;top:0;width:140px;height:140px;background:rgb(10,20,30);transition:background-color 0.05s linear; }",
            "#hov:hover { background:rgb(250,210,10); }",
            "body { height: 4000px; margin:0; }",
            "</style></head><body>",
            "<div id='anim'></div><div id='hov'></div>",
            "<script>",
            "window.__scrollEvents = 0; window.__mm = 'none'; window.__ov = 0;",
            "window.addEventListener('wheel', () => { window.__scrollEvents++; });",
            "window.addEventListener('mousemove', (e) => { const el = document.elementFromPoint(e.clientX, e.clientY); window.__mm = `${Math.round(e.clientX)},${Math.round(e.clientY)}:${e.target?.id || e.target?.tagName}/${el?.id}`; });",
            "document.getElementById('hov').addEventListener('mouseenter', () => { window.__ov++; });",
            "const rm = window.matchMedia('(prefers-reduced-motion: no-preference)').matches;",
            "const hv = window.matchMedia('(hover: hover)').matches;",
            "const pf = window.matchMedia('(pointer: fine)').matches;",
            "const check = () => { const hb = getComputedStyle(document.getElementById('hov')).backgroundColor; ",
            "document.title = `RM=${rm}|HV=${hv}|PF=${pf}|SY=${Math.round(window.scrollY)}|W=${window.__scrollEvents}|MM=${window.__mm}|OV=${window.__ov}|H=${hb}`; };",
            "setInterval(check, 50); check();",
            "</script></body></html>"
        );
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(4) {
                let mut sock = stream;
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(response.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        // Use CPU SHM frames in test so we can directly inspect animated pixel bytes.
        let mut host = GeckoEngineHost::spawn_with_hw(&paths, tx, false)?;
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(EngineEvent::Ready { .. }) = rx.try_recv() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        host.send(EngineCommand::CreateSession {
            session_id: "css-1".to_owned(),
            width: 600,
            height: 400,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        host.send(EngineCommand::SetActive {
            session_id: "css-1".to_owned(),
            active: true,
        })?;

        let mut latest_title = String::new();
        let mut css_loaded = false;
        let load_deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < load_deadline {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    EngineEvent::TitleChanged { session_id, title } if session_id == "css-1" => {
                        latest_title = title;
                    }
                    EngineEvent::LoadingChanged {
                        session_id,
                        is_loading: false,
                    } if session_id == "css-1" && latest_title.starts_with("RM=") => {
                        css_loaded = true;
                    }
                    _ => {}
                }
            }
            if css_loaded {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            css_loaded
                && latest_title.contains("RM=true")
                && latest_title.contains("HV=true")
                && latest_title.contains("PF=true"),
            "Expected media queries RM=true|HV=true|PF=true (loaded={css_loaded}), got '{latest_title}'"
        );
        std::thread::sleep(Duration::from_millis(100));

        // Verify @keyframes CSS animation produces changing composited pixels in #anim (left:0..120, top:0..120).
        let mut distinct_anim_colors = Vec::<[u8; 3]>::new();
        let anim_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < anim_deadline {
            if let Some(snap) = host.poll_frame("css-1") {
                let idx = (40usize * snap.width as usize + 40usize) * 4;
                if idx + 3 < snap.bgra_pixels.len() {
                    let bgr = [
                        snap.bgra_pixels[idx],
                        snap.bgra_pixels[idx + 1],
                        snap.bgra_pixels[idx + 2],
                    ];
                    if !distinct_anim_colors.contains(&bgr) {
                        distinct_anim_colors.push(bgr);
                    }
                    if distinct_anim_colors.len() >= 3 {
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            distinct_anim_colors.len() >= 2,
            "Expected @keyframes CSS animation frames to animate #anim pixels, saw {distinct_anim_colors:?}"
        );

        // Move mouse onto #hov (x=200, y=50) and verify CSS :hover transition applies.
        host.send(EngineCommand::MouseMove {
            session_id: "css-1".to_owned(),
            x: 200.0,
            y: 50.0,
            modifiers: 0,
        })?;
        let mut hover_applied = false;
        let hover_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < hover_deadline {
            while let Ok(ev) = rx.try_recv() {
                if let EngineEvent::TitleChanged { session_id, title } = ev
                    && session_id == "css-1"
                {
                    if !title.contains("H=rgb(10, 20, 30)") {
                        hover_applied = true;
                    }
                    latest_title = title;
                }
            }
            if hover_applied {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(
            hover_applied,
            "Expected #hov:hover background transition after MouseMove, got '{latest_title}'"
        );

        // Now dispatch vertical wheel scroll at the hovered cursor position.
        host.send(EngineCommand::MouseWheel {
            session_id: "css-1".to_owned(),
            x: 200.0,
            y: 50.0,
            delta_x: 0.0,
            delta_y: -180.0,
            modifiers: 0,
        })?;

        let mut hovered_and_scrolled = false;
        let check_deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < check_deadline {
            while let Ok(ev) = rx.try_recv() {
                if let EngineEvent::TitleChanged { session_id, title } = ev
                    && session_id == "css-1"
                {
                    latest_title = title;
                }
            }
            let sy_ok = latest_title
                .split('|')
                .find_map(|p| p.strip_prefix("SY="))
                .and_then(|v| v.parse::<i32>().ok())
                .is_some_and(|sy| sy > 0);
            if sy_ok {
                hovered_and_scrolled = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(
            hovered_and_scrolled,
            "Expected wheel scroll to update SY, got '{latest_title}'"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_devtools_connects_cleanly_without_frame_style_error()
    -> Result<(), Box<dyn std::error::Error>> {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-dt-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let html = concat!(
            "<!doctype html><html><head><meta charset='utf-8'><title>DT_TARGET</title></head>",
            "<body><main id='app'><h1>Inspect Me</h1></main>",
            "<script>window.__aetherProbe = () => ({ wd: navigator.webdriver, fetchStr: String(window.fetch) });</script>",
            "</body></html>"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(4) {
                let mut sock = stream;
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;

        let ready_deadline = Instant::now() + Duration::from_secs(25);
        let mut ready = false;
        while Instant::now() < ready_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::Ready { .. }) => {
                    ready = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        assert!(ready, "Gecko failed to emit Ready");

        host.send(EngineCommand::CreateSession {
            session_id: "dt-page".to_owned(),
            width: 900,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;

        let mut page_loaded = false;
        let load_deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < load_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title })
                    if session_id == "dt-page" && title == "DT_TARGET" =>
                {
                    page_loaded = true;
                }
                Ok(EngineEvent::LoadingChanged {
                    session_id,
                    is_loading: false,
                }) if session_id == "dt-page" && page_loaded => break,
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        assert!(page_loaded, "Target page failed to load");

        host.send(EngineCommand::OpenDevTools {
            devtools_session_id: "dt-ui".to_owned(),
            target_session_id: "dt-page".to_owned(),
            width: 900,
            height: 420,
            tool_id: "inspector".to_owned(),
            inspect_element: false,
            dark_mode: true,
        })?;

        let mut dt_ready = false;
        let mut dt_errors = Vec::new();
        let dt_deadline = Instant::now() + Duration::from_secs(18);
        while Instant::now() < dt_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::EngineError { message }) => {
                    dt_errors.push(message);
                }
                Ok(EngineEvent::LoadingChanged {
                    session_id,
                    is_loading: false,
                }) if session_id == "dt-ui" => {
                    dt_ready = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(30));
                }
                Err(_) => break,
            }
        }
        // Drain briefly to ensure no delayed DevTools errors arrive right after mount.
        let settle = Instant::now() + Duration::from_millis(450);
        while Instant::now() < settle {
            while let Ok(ev) = rx.try_recv() {
                if let EngineEvent::EngineError { message } = ev {
                    dt_errors.push(message);
                }
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(
            dt_errors.is_empty(),
            "DevTools emitted console/target errors: {dt_errors:?}"
        );
        assert!(dt_ready, "DevTools failed to finish loading active panel");

        // Switch DevTools panels (Console + Netmonitor) and verify zero errors occur.
        host.send(EngineCommand::OpenDevTools {
            devtools_session_id: "dt-ui".to_owned(),
            target_session_id: "dt-page".to_owned(),
            width: 900,
            height: 420,
            tool_id: "webconsole".to_owned(),
            inspect_element: false,
            dark_mode: true,
        })?;
        let switch_settle = Instant::now() + Duration::from_millis(600);
        while Instant::now() < switch_settle {
            while let Ok(ev) = rx.try_recv() {
                if let EngineEvent::EngineError { message } = ev {
                    dt_errors.push(message);
                }
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(
            dt_errors.is_empty(),
            "DevTools tool switch emitted errors: {dt_errors:?}"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_reels_scroll_snap_and_youtube_antibot_intact() -> Result<(), Box<dyn std::error::Error>>
    {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-reels-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let app_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("engine/gecko/app");
        let child_js = std::fs::read_to_string(app_dir.join("content/AetherAdblockChild.sys.mjs"))?;
        let host_js = std::fs::read_to_string(app_dir.join("content/host.js"))?;
        assert!(
            child_js.contains("SKIP_JS_PATCH_HOSTS") && child_js.contains("\"youtube.com\""),
            "AetherAdblockChild must exempt youtube.com from window.fetch/XHR monkey-patching"
        );
        assert!(
            host_js.contains("youtubei.googleapis.com")
                && host_js.contains("jnn-pa.googleapis.com"),
            "host.js adblockObserver must exempt YouTube BotGuard and player endpoints"
        );

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let html = concat!(
            "<!doctype html><html><head><meta charset='utf-8'><title>REELS_BOOT</title>",
            "<style>",
            "html, body { margin:0; padding:0; overflow:hidden; background:#111; color:#fff; }",
            "#feed { width:100vw; height:400px; overflow-y:scroll; scroll-snap-type:y mandatory; scroll-behavior:smooth; }",
            ".reel { height:400px; scroll-snap-align:start; display:flex; align-items:center; justify-content:center; font-size:28px; }",
            "</style></head><body>",
            "<div id='feed'><div class='reel'>R1</div><div class='reel'>R2</div><div class='reel'>R3</div></div>",
            "<script>",
            "const feed = document.getElementById('feed');",
            "const supScrollTimeline = CSS.supports('animation-timeline: scroll()');",
            "const supColorMix = CSS.supports('color: color-mix(in oklch, red, blue)');",
            "const supAspect = CSS.supports('container-type: inline-size');",
            "const wd = navigator.webdriver === true;",
            "function report() {",
            "  document.title = `CSS=${supScrollTimeline&&supColorMix&&supAspect}|WD=${wd}|SY=${Math.round(feed.scrollTop)}`;",
            "}",
            "feed.addEventListener('scroll', report, { passive: true });",
            "requestAnimationFrame(report);",
            "</script></body></html>"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(3) {
                let mut sock = stream;
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;

        let ready_deadline = Instant::now() + Duration::from_secs(25);
        let mut ready = false;
        while Instant::now() < ready_deadline {
            match rx.try_recv() {
                Ok(EngineEvent::Ready { .. }) => {
                    ready = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        assert!(ready, "Gecko failed to emit Ready");

        host.send(EngineCommand::CreateSession {
            session_id: "reels-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;

        let mut latest_title = String::new();
        let mut init_ok = false;
        let load_deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < load_deadline {
            while let Ok(ev) = rx.try_recv() {
                if let EngineEvent::TitleChanged { session_id, title } = ev
                    && session_id == "reels-1"
                    && title.starts_with("CSS=")
                {
                    latest_title = title;
                    init_ok = true;
                }
            }
            if init_ok {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            latest_title.starts_with("CSS=true|WD=false|"),
            "Expected modern CSS + webdriver=false, got '{latest_title}'"
        );

        // Wheel inside the scroll-snap container and verify Gecko APZ smoothly scrolls it.
        host.send(EngineCommand::MouseWheel {
            session_id: "reels-1".to_owned(),
            x: 300.0,
            y: 200.0,
            delta_x: 0.0,
            delta_y: -120.0,
            modifiers: 0,
        })?;

        let mut sy_values = Vec::new();
        let scroll_deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < scroll_deadline {
            while let Ok(ev) = rx.try_recv() {
                if let EngineEvent::TitleChanged { session_id, title } = ev
                    && session_id == "reels-1"
                    && let Some(sy) = title
                        .split('|')
                        .find_map(|p| p.strip_prefix("SY="))
                        .and_then(|v| v.parse::<i32>().ok())
                {
                    latest_title = title;
                    if sy > 0 && sy_values.last().copied() != Some(sy) {
                        sy_values.push(sy);
                    }
                }
            }
            if sy_values.last().copied().unwrap_or(0) >= 350 {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(
            sy_values.iter().any(|&v| v > 0),
            "Expected scroll-snap Reels feed wheel to scroll smoothly (>0), saw {sy_values:?} (last='{latest_title}')"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_emits_real_favicon_for_site_and_decodes_in_rust()
    -> Result<(), Box<dyn std::error::Error>> {
        use image::ImageEncoder;
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-fav-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let mut png_bytes = Vec::new();
        {
            let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([32, 140, 250, 255]));
            image::codecs::png::PngEncoder::new(&mut png_bytes).write_image(
                img.as_raw(),
                16,
                16,
                image::ExtendedColorType::Rgba8,
            )?;
        }

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let html = "<!doctype html><html><head><meta charset='utf-8'><title>FAV_SITE</title><link rel='icon' type='image/png' href='/icon.png'></head><body>Hello</body></html>";
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(4) {
                let mut sock = stream;
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("GET /icon.png") {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        png_bytes.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes());
                    let _ = sock.write_all(&png_bytes);
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        html.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes());
                    let _ = sock.write_all(html.as_bytes());
                }
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;
        let ready_deadline = Instant::now() + Duration::from_secs(25);
        let mut ready = false;
        while Instant::now() < ready_deadline {
            if let Ok(EngineEvent::Ready { .. }) = rx.try_recv() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(ready, "Gecko failed to emit Ready");

        host.send(EngineCommand::CreateSession {
            session_id: "fav-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;

        let mut decoded_dims: Option<(u32, u32)> = None;
        let deadline = Instant::now() + Duration::from_secs(14);
        while Instant::now() < deadline {
            match rx.try_recv() {
                Ok(EngineEvent::FaviconChanged {
                    session_id,
                    png_base64,
                }) if session_id == "fav-1" => {
                    let mut out = Vec::new();
                    let mut val = 0u32;
                    let mut bits = -8i32;
                    for b in png_base64.bytes() {
                        let d = match b {
                            b'A'..=b'Z' => b - b'A',
                            b'a'..=b'z' => b - b'a' + 26,
                            b'0'..=b'9' => b - b'0' + 52,
                            b'+' => 62,
                            b'/' => 63,
                            b'=' | b'\n' | b'\r' | b' ' => continue,
                            _ => return Err("Invalid base64 byte in favicon".into()),
                        };
                        val = (val << 6) | u32::from(d);
                        bits += 6;
                        if bits >= 0 {
                            out.push(((val >> bits) & 0xff) as u8);
                            bits -= 8;
                        }
                    }
                    let loaded = image::load_from_memory(&out)?;
                    decoded_dims = Some((loaded.width(), loaded.height()));
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        assert!(
            decoded_dims.is_some_and(|(w, h)| w > 0 && h > 0),
            "Expected non-empty decoded FaviconChanged from Gecko"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_devtools_editing_keyboard_and_html_menus_work()
    -> Result<(), Box<dyn std::error::Error>> {
        let app_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("engine/gecko/app");
        let devtools_js = std::fs::read_to_string(app_dir.join("content/devtools.js"))?;
        let host_js = std::fs::read_to_string(app_dir.join("content/host.js"))?;
        assert!(
            devtools_js.contains("function mapDomKey")
                && devtools_js.contains("DOM_VK_RETURN")
                && devtools_js.contains("paste_text")
                && devtools_js.contains("clipboard_action")
                && devtools_js.contains("devtools_closed"),
            "devtools.js must map Enter/Backspace/Arrows keys, support clipboard/paste, and forward close events"
        );
        assert!(
            host_js.contains("patchDevToolsPopups")
                && host_js.contains("_isXULPopupAvailable")
                && host_js.contains("data-aether-devtools-menu"),
            "host.js must render HTMLTooltip and Menu popups in-DOM inside DevTools"
        );

        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-dt-edit-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;
        let ready_deadline = Instant::now() + Duration::from_secs(25);
        let mut ready = false;
        while Instant::now() < ready_deadline {
            if let Ok(EngineEvent::Ready { .. }) = rx.try_recv() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(ready, "Gecko failed to emit Ready");

        host.send(EngineCommand::CreateSession {
            session_id: "dt-e-page".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some("data:text/html,<h1 style='color:red'>Test</h1>".to_owned()),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        let wait_page = Instant::now() + Duration::from_secs(10);
        let mut page_ok = false;
        while Instant::now() < wait_page {
            if let Ok(EngineEvent::LoadingChanged {
                session_id,
                is_loading: false,
            }) = rx.try_recv()
                && session_id == "dt-e-page"
            {
                page_ok = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(page_ok, "Target page failed to load");

        host.send(EngineCommand::OpenDevTools {
            devtools_session_id: "dt-e-ui".to_owned(),
            target_session_id: "dt-e-page".to_owned(),
            width: 800,
            height: 400,
            tool_id: "inspector".to_owned(),
            inspect_element: false,
            dark_mode: true,
        })?;
        let mut dt_ready = false;
        let mut dt_errors = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(16);
        while Instant::now() < deadline {
            match rx.try_recv() {
                Ok(EngineEvent::EngineError { message }) => dt_errors.push(message),
                Ok(EngineEvent::LoadingChanged {
                    session_id,
                    is_loading: false,
                }) if session_id == "dt-e-ui" => {
                    dt_ready = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        assert!(dt_ready, "DevTools UI failed to initialize");
        host.send(EngineCommand::KeyEvent {
            session_id: "dt-e-ui".to_owned(),
            action: KeyAction::Down,
            key: "enter".to_owned(),
            code: "Enter".to_owned(),
            key_code: 0,
            modifiers: 0,
        })?;
        host.send(EngineCommand::ClipboardAction {
            session_id: "dt-e-ui".to_owned(),
            action: "select_all".to_owned(),
        })?;
        std::thread::sleep(Duration::from_millis(250));
        while let Ok(ev) = rx.try_recv() {
            if let EngineEvent::EngineError { message } = ev {
                dt_errors.push(message);
            }
        }
        assert!(
            dt_errors.is_empty(),
            "Unexpected DevTools editing errors: {dt_errors:?}"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_webextension_popup_tabs_query_and_send_message()
    -> Result<(), Box<dyn std::error::Error>> {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-ext-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };
        let ext_dir = profile_dir.join("sample-ext");
        std::fs::create_dir_all(&ext_dir)?;
        let ext_id = "aether-test-ext@example.org";
        std::fs::write(
            ext_dir.join("manifest.json"),
            format!(
                r#"{{
  "manifest_version": 2,
  "name": "Aether Test Ext",
  "version": "1.0",
  "browser_specific_settings": {{ "gecko": {{ "id": "{ext_id}" }} }},
  "permissions": ["tabs", "activeTab", "<all_urls>"],
  "browser_action": {{ "default_title": "Run", "default_popup": "popup.html" }},
  "content_scripts": [{{
    "matches": ["http://127.0.0.1/*"],
    "js": ["content.js"],
    "run_at": "document_idle"
  }}]
}}"#
            ),
        )?;
        std::fs::write(
            ext_dir.join("content.js"),
            "browser.runtime.onMessage.addListener((msg) => { if (msg && msg.ping) { document.title = 'EXT_MSG=' + msg.ping; return Promise.resolve({ ok: true }); } });",
        )?;
        std::fs::write(
            ext_dir.join("popup.html"),
            "<!doctype html><html><head><title>POP</title></head><body><script src='popup.js'></script></body></html>",
        )?;
        std::fs::write(
            ext_dir.join("popup.js"),
            "(async () => { try { const tabs = await browser.tabs.query({ active: true, currentWindow: true }); const cnt = Array.isArray(tabs) ? tabs.length : -1; if (!tabs || !tabs[0]) { document.title = 'EXT_ERR=no_tab:' + cnt; return; } const res = await browser.tabs.sendMessage(tabs[0].id, { ping: 'pong42' }); document.title = 'EXT_OK=' + JSON.stringify(res); } catch (e) { document.title = 'EXT_ERR=' + (e && e.message ? e.message : String(e)); } })();",
        )?;

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let body =
            "<!doctype html><html><head><title>BEFORE</title></head><body>ExtTest</body></html>";
        let html = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(4) {
                let mut sock = stream;
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(html.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;
        let ready_deadline = Instant::now() + Duration::from_secs(25);
        let mut ready = false;
        while Instant::now() < ready_deadline {
            if let Ok(EngineEvent::Ready { .. }) = rx.try_recv() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(ready, "Gecko failed to emit Ready");

        host.send(EngineCommand::InstallExtension {
            path: ext_dir.to_string_lossy().into_owned(),
        })?;
        let mut ext_installed = false;
        let wait_ext = Instant::now() + Duration::from_secs(12);
        while Instant::now() < wait_ext {
            match rx.try_recv() {
                Ok(EngineEvent::ExtensionsUpdated { extensions })
                    if extensions.iter().any(|e| e.id == ext_id && e.enabled) =>
                {
                    ext_installed = true;
                    break;
                }
                Ok(EngineEvent::ExtensionError { message }) => {
                    return Err(format!("Extension install error: {message}").into());
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        assert!(ext_installed, "Unpacked WebExtension failed to install");

        host.send(EngineCommand::CreateSession {
            session_id: "ext-tab-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        host.send(EngineCommand::SetActive {
            session_id: "ext-tab-1".to_owned(),
            active: true,
        })?;

        let mut tab_loaded = false;
        let wait_tab = Instant::now() + Duration::from_secs(12);
        while Instant::now() < wait_tab {
            if let Ok(EngineEvent::LoadingChanged {
                session_id,
                is_loading: false,
            }) = rx.try_recv()
                && session_id == "ext-tab-1"
            {
                tab_loaded = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(tab_loaded, "Content tab failed to load for extension test");
        std::thread::sleep(Duration::from_millis(250));

        host.send(EngineCommand::TriggerExtensionAction {
            id: ext_id.to_owned(),
        })?;
        let mut popup_info: Option<(String, String)> = None;
        let wait_pop = Instant::now() + Duration::from_secs(8);
        while Instant::now() < wait_pop {
            match rx.try_recv() {
                Ok(EngineEvent::ExtensionPopupOpen {
                    extension_id, url, ..
                }) if extension_id == ext_id => {
                    popup_info = Some((extension_id, url));
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        let (pop_ext_id, pop_url) =
            popup_info.ok_or("Expected ExtensionPopupOpen after TriggerExtensionAction")?;

        host.send(EngineCommand::CreateSession {
            session_id: "ext-pop-1".to_owned(),
            width: 360,
            height: 360,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(pop_url),
            is_extension_popup: true,
            extension_id: Some(pop_ext_id),
            dark_mode: true,
            adopted_browser_id: None,
        })?;

        let mut msg_received = false;
        let mut diag_titles = Vec::new();
        let wait_msg = Instant::now() + Duration::from_secs(10);
        while Instant::now() < wait_msg {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title }) => {
                    diag_titles.push(format!("{session_id}:{title}"));
                    if session_id == "ext-tab-1" && title == "EXT_MSG=pong42" {
                        msg_received = true;
                        break;
                    }
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        assert!(
            msg_received,
            "Expected extension popup tabs.query + tabs.sendMessage to update tab title (saw titles: {diag_titles:?})"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_mv3_extension_action_popup_opens_and_queries_tabs()
    -> Result<(), Box<dyn std::error::Error>> {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-mv3-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };
        let ext_dir = profile_dir.join("sample-mv3-ext");
        std::fs::create_dir_all(&ext_dir)?;
        let ext_id = "aether-mv3-ext@example.org";
        std::fs::write(
            ext_dir.join("manifest.json"),
            format!(
                r#"{{
  "manifest_version": 3,
  "name": "Aether MV3 Test",
  "version": "1.0",
  "browser_specific_settings": {{ "gecko": {{ "id": "{ext_id}" }} }},
  "permissions": ["tabs", "activeTab"],
  "action": {{ "default_title": "MV3 Run", "default_popup": "popup.html" }},
  "content_scripts": [{{
    "matches": ["http://127.0.0.1/*"],
    "js": ["content.js"],
    "run_at": "document_idle"
  }}]
}}"#
            ),
        )?;
        std::fs::write(
            ext_dir.join("content.js"),
            "browser.runtime.onMessage.addListener((msg) => { if (msg && msg.mv3) { document.title = 'MV3_OK=' + msg.mv3; return Promise.resolve({ ok: true }); } });",
        )?;
        std::fs::write(
            ext_dir.join("popup.html"),
            "<!doctype html><html><head><title>MV3POP</title></head><body><script src='popup.js'></script></body></html>",
        )?;
        std::fs::write(
            ext_dir.join("popup.js"),
            "(async () => { try { const tabs = await chrome.tabs.query({ active: true, currentWindow: true }); if (tabs && tabs[0]) { await chrome.tabs.sendMessage(tabs[0].id, { mv3: 'works' }); } } catch (e) { document.title = 'MV3_ERR=' + e; } })();",
        )?;

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let body = "<!doctype html><html><head><title>BEFORE_MV3</title></head><body>MV3Host</body></html>";
        let html = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(4) {
                let mut sock = stream;
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(html.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;
        let ready_deadline = Instant::now() + Duration::from_secs(25);
        let mut ready = false;
        while Instant::now() < ready_deadline {
            if let Ok(EngineEvent::Ready { .. }) = rx.try_recv() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(ready, "Gecko failed to emit Ready");

        host.send(EngineCommand::InstallExtension {
            path: ext_dir.to_string_lossy().into_owned(),
        })?;
        let mut ext_installed = false;
        let wait_ext = Instant::now() + Duration::from_secs(12);
        while Instant::now() < wait_ext {
            match rx.try_recv() {
                Ok(EngineEvent::ExtensionsUpdated { extensions })
                    if extensions
                        .iter()
                        .any(|e| e.id == ext_id && e.enabled && e.has_popup) =>
                {
                    ext_installed = true;
                    break;
                }
                Ok(EngineEvent::ExtensionError { message }) => {
                    return Err(format!("MV3 install error: {message}").into());
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25))
                }
                Err(_) => break,
            }
        }
        assert!(
            ext_installed,
            "Unpacked MV3 extension failed to install/enable"
        );

        host.send(EngineCommand::CreateSession {
            session_id: "mv3-tab-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        host.send(EngineCommand::SetActive {
            session_id: "mv3-tab-1".to_owned(),
            active: true,
        })?;

        let mut loaded = false;
        let wait_tab = Instant::now() + Duration::from_secs(12);
        while Instant::now() < wait_tab {
            if let Ok(EngineEvent::LoadingChanged {
                session_id,
                is_loading: false,
            }) = rx.try_recv()
                && session_id == "mv3-tab-1"
            {
                loaded = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(loaded, "MV3 tab failed to load");
        std::thread::sleep(Duration::from_millis(250));

        host.send(EngineCommand::TriggerExtensionAction {
            id: ext_id.to_owned(),
        })?;
        let mut popup_info: Option<(String, String)> = None;
        let wait_pop = Instant::now() + Duration::from_secs(8);
        while Instant::now() < wait_pop {
            match rx.try_recv() {
                Ok(EngineEvent::ExtensionPopupOpen {
                    extension_id, url, ..
                }) if extension_id == ext_id => {
                    popup_info = Some((extension_id, url));
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25))
                }
                Err(_) => break,
            }
        }
        let (pop_ext_id, pop_url) =
            popup_info.ok_or("Expected ExtensionPopupOpen for MV3 action extension")?;

        host.send(EngineCommand::CreateSession {
            session_id: "mv3-pop-1".to_owned(),
            width: 440,
            height: 560,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(pop_url),
            is_extension_popup: true,
            extension_id: Some(pop_ext_id),
            dark_mode: true,
            adopted_browser_id: None,
        })?;

        let mut msg_received = false;
        let mut diag_titles = Vec::new();
        let wait_msg = Instant::now() + Duration::from_secs(10);
        while Instant::now() < wait_msg {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title }) => {
                    diag_titles.push(format!("{session_id}:{title}"));
                    if session_id == "mv3-tab-1" && title == "MV3_OK=works" {
                        msg_received = true;
                        break;
                    }
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25))
                }
                Err(_) => break,
            }
        }
        assert!(
            msg_received,
            "Expected MV3 popup to open and communicate with active tab (saw titles: {diag_titles:?})"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_permission_prompts_and_notifications_work() -> Result<(), Box<dyn std::error::Error>> {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-perm-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let body = r#"<!doctype html><html><head><title>PERM_WAIT</title></head><body>
<script>
(async () => {
  try {
    const persisted = await navigator.storage.persist();
    document.title = 'PERSIST=' + persisted;
  } catch (e) {
    document.title = 'PERSIST_ERR=' + e;
  }
})();
</script></body></html>"#;
        let html = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(4) {
                let mut sock = stream;
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(html.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;
        let mut ready = false;
        let ready_deadline = Instant::now() + Duration::from_secs(25);
        while Instant::now() < ready_deadline {
            if let Ok(EngineEvent::Ready { .. }) = rx.try_recv() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(ready, "Gecko failed to emit Ready");

        host.send(EngineCommand::CreateSession {
            session_id: "perm-tab-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        host.send(EngineCommand::SetActive {
            session_id: "perm-tab-1".to_owned(),
            active: true,
        })?;

        let mut saw_prompt = false;
        let mut saw_granted = false;
        let wait_perm = Instant::now() + Duration::from_secs(15);
        while Instant::now() < wait_perm {
            match rx.try_recv() {
                Ok(EngineEvent::PermissionPrompt {
                    request_id,
                    permission,
                    ..
                }) if permission == "persistent-storage" => {
                    saw_prompt = true;
                    host.send(EngineCommand::RespondPermissionPrompt {
                        request_id,
                        allow: true,
                        remember: true,
                    })?;
                }
                Ok(EngineEvent::TitleChanged { session_id, title })
                    if session_id == "perm-tab-1" && title == "PERSIST=true" =>
                {
                    saw_granted = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(25))
                }
                Err(_) => break,
            }
        }
        assert!(
            saw_prompt,
            "Expected persistent-storage PermissionPrompt from Gecko"
        );
        assert!(
            saw_granted,
            "Expected navigator.storage.persist() -> true after Allow"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_pinned_tab_close_wake_produces_frames_and_loads()
    -> Result<(), Box<dyn std::error::Error>> {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-pinwake-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let body = "<!doctype html><html><head><title>PIN_READY</title></head><body style='margin:0;background:#1e40af;color:#fff'>PinnedPage</body></html>";
        let html = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(6) {
                let mut sock = stream;
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(html.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;
        let mut ready = false;
        let ready_deadline = Instant::now() + Duration::from_secs(25);
        while Instant::now() < ready_deadline {
            if let Ok(EngineEvent::Ready { .. }) = rx.try_recv() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(ready, "Gecko failed to emit Ready");

        let url = format!("http://127.0.0.1:{port}/");
        host.send(EngineCommand::CreateSession {
            session_id: "pin-tab-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(url.clone()),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        host.send(EngineCommand::SetActive {
            session_id: "pin-tab-1".to_owned(),
            active: true,
        })?;

        let mut scratch = Vec::new();
        let mut got_first_frame = false;
        let mut first_loaded = false;
        let wait1 = Instant::now() + Duration::from_secs(12);
        while Instant::now() < wait1 {
            while let Ok(ev) = rx.try_recv() {
                if let EngineEvent::LoadingChanged {
                    session_id,
                    is_loading: false,
                } = ev
                    && session_id == "pin-tab-1"
                {
                    first_loaded = true;
                }
            }
            if host.poll_frame_update("pin-tab-1", &mut scratch).is_some() {
                got_first_frame = true;
            }
            if first_loaded && got_first_frame {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            first_loaded && got_first_frame,
            "Initial pinned tab failed: loaded={first_loaded} frame={got_first_frame}"
        );

        // Simulate Ctrl+W on pinned tab -> suspend & open Blank tab -> Ctrl+W on Blank -> wake pinned tab.
        host.send(EngineCommand::DestroySession {
            session_id: "pin-tab-1".to_owned(),
        })?;
        host.remove_session_reader("pin-tab-1");

        host.send(EngineCommand::CreateSession {
            session_id: "blank-tab-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some("about:blank".to_owned()),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        host.send(EngineCommand::SetActive {
            session_id: "blank-tab-1".to_owned(),
            active: true,
        })?;
        std::thread::sleep(Duration::from_millis(120));

        host.send(EngineCommand::DestroySession {
            session_id: "blank-tab-1".to_owned(),
        })?;
        host.remove_session_reader("blank-tab-1");

        host.send(EngineCommand::CreateSession {
            session_id: "pin-tab-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(url),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        host.send(EngineCommand::SetActive {
            session_id: "blank-tab-1".to_owned(),
            active: false,
        })?;
        host.send(EngineCommand::SetActive {
            session_id: "pin-tab-1".to_owned(),
            active: true,
        })?;
        host.send(EngineCommand::Resize {
            session_id: "pin-tab-1".to_owned(),
            width: 800,
            height: 600,
            scale_factor: 1.0,
        })?;

        let mut wake_loaded = false;
        let mut wake_frame = false;
        let mut wake_title = false;
        let wait2 = Instant::now() + Duration::from_secs(12);
        while Instant::now() < wait2 {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    EngineEvent::LoadingChanged {
                        session_id,
                        is_loading: false,
                    } if session_id == "pin-tab-1" => wake_loaded = true,
                    EngineEvent::TitleChanged { session_id, title }
                        if session_id == "pin-tab-1" && title == "PIN_READY" =>
                    {
                        wake_title = true;
                    }
                    _ => {}
                }
            }
            if host.poll_frame_update("pin-tab-1", &mut scratch).is_some() {
                wake_frame = true;
            }
            if wake_loaded && wake_frame && wake_title {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            wake_loaded && wake_frame && wake_title,
            "Woken pinned tab failed to finish/render: loaded={wake_loaded} frame={wake_frame} title={wake_title}"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_devtools_tool_switching_works() -> Result<(), Box<dyn std::error::Error>> {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-dt-switch-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;
        let ready_deadline = Instant::now() + Duration::from_secs(20);
        let mut ready = false;
        while Instant::now() < ready_deadline {
            if let Ok(EngineEvent::Ready { .. }) = rx.try_recv() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(ready, "Gecko failed to emit Ready");

        host.send(EngineCommand::CreateSession {
            session_id: "dt-sw-page".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some("data:text/html,<h1>SwitchTest</h1>".to_owned()),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        let wait_page = Instant::now() + Duration::from_secs(10);
        while Instant::now() < wait_page {
            if let Ok(EngineEvent::LoadingChanged {
                session_id,
                is_loading: false,
            }) = rx.try_recv()
                && session_id == "dt-sw-page"
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        host.send(EngineCommand::OpenDevTools {
            devtools_session_id: "dt-sw-ui".to_owned(),
            target_session_id: "dt-sw-page".to_owned(),
            width: 900,
            height: 400,
            tool_id: "inspector".to_owned(),
            inspect_element: false,
            dark_mode: true,
        })?;
        let mut loaded = false;
        let dl = Instant::now() + Duration::from_secs(15);
        while Instant::now() < dl {
            if let Ok(EngineEvent::LoadingChanged {
                session_id,
                is_loading: false,
            }) = rx.try_recv()
                && session_id == "dt-sw-ui"
            {
                loaded = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(loaded, "DevTools failed to load initially");

        // Switch to webconsole and netmonitor via OpenDevTools while DevTools is already open.
        for wanted_tool in ["webconsole", "netmonitor", "storage", "dom"] {
            host.send(EngineCommand::OpenDevTools {
                devtools_session_id: "dt-sw-ui".to_owned(),
                target_session_id: "dt-sw-page".to_owned(),
                width: 900,
                height: 400,
                tool_id: wanted_tool.to_owned(),
                inspect_element: false,
                dark_mode: true,
            })?;

            let mut matched = false;
            let sw_dl = Instant::now() + Duration::from_secs(6);
            while Instant::now() < sw_dl {
                host.send(EngineCommand::ListGeckoPrefs {
                    filter: "devtools.toolbox.selectedTool".to_owned(),
                })?;
                std::thread::sleep(Duration::from_millis(80));
                while let Ok(ev) = rx.try_recv() {
                    match ev {
                        EngineEvent::EngineError { message } => {
                            return Err(
                                format!("DevTools error on {wanted_tool}: {message}").into()
                            );
                        }
                        EngineEvent::GeckoPrefsList { prefs }
                            if prefs.iter().any(|p| {
                                p.name == "devtools.toolbox.selectedTool"
                                    && p.value_json.contains(wanted_tool)
                            }) =>
                        {
                            matched = true;
                            break;
                        }
                        _ => {}
                    }
                }
                if matched {
                    break;
                }
            }
            assert!(
                matched,
                "DevTools failed to switch active tool to {wanted_tool}"
            );
        }

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    fn crc32_ieee(bytes: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    fn write_stored_xpi(path: &Path, entries: &[(&str, &[u8])]) -> std::io::Result<()> {
        let mut buf = Vec::new();
        let mut cd = Vec::new();
        for &(name, data) in entries {
            let name_bytes = name.as_bytes();
            let crc = crc32_ieee(data);
            let size = data.len() as u32;
            let name_len = name_bytes.len() as u16;
            let offset = buf.len() as u32;

            buf.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
            buf.extend_from_slice(&20u16.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&crc.to_le_bytes());
            buf.extend_from_slice(&size.to_le_bytes());
            buf.extend_from_slice(&size.to_le_bytes());
            buf.extend_from_slice(&name_len.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(name_bytes);
            buf.extend_from_slice(data);

            cd.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&size.to_le_bytes());
            cd.extend_from_slice(&size.to_le_bytes());
            cd.extend_from_slice(&name_len.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&offset.to_le_bytes());
            cd.extend_from_slice(name_bytes);
        }
        let cd_offset = buf.len() as u32;
        let cd_size = cd.len() as u32;
        let count = entries.len() as u16;
        buf.extend_from_slice(&cd);
        buf.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&count.to_le_bytes());
        buf.extend_from_slice(&count.to_le_bytes());
        buf.extend_from_slice(&cd_size.to_le_bytes());
        buf.extend_from_slice(&cd_offset.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        std::fs::write(path, buf)
    }

    #[test]
    fn gecko_xpi_install_persist_and_enable_toggle_work() -> Result<(), Box<dyn std::error::Error>>
    {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-xpi-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };
        let ext_id = "aether-xpi-test@example.org";
        let xpi_path = profile_dir.join("aether-xpi-test.xpi");
        let manifest = serde_json::json!({
            "manifest_version": 2,
            "name": "Aether XPI Persistence Test",
            "version": "1.2.3",
            "browser_specific_settings": {
                "gecko": {
                    "id": ext_id,
                    "strict_min_version": "109.0"
                }
            },
            "permissions": ["tabs", "storage", "downloads", "menus", "webRequest", "<all_urls>"],
            "background": {
                "scripts": ["bg.js"],
                "persistent": false
            },
            "browser_action": {
                "default_title": "XPI Action",
                "default_popup": "popup.html"
            }
        });
        let bg_js = r#"
browser.runtime.onInstalled.addListener(() => {
  if (browser.menus && typeof browser.menus.create === "function") {
    browser.menus.create({ id: "aether-xpi-menu", title: "Save Media", contexts: ["all"] });
  }
});
"#;
        let popup_html = r#"<!doctype html><html><body><h3>XPI_POPUP_OK</h3><script src="popup.js"></script></body></html>"#;
        let popup_js = r#"
(async () => {
  try {
    const tabs = await browser.tabs.query({ active: true, currentWindow: true });
    if (tabs && tabs[0]) {
      await browser.tabs.executeScript(tabs[0].id, {
        code: 'document.title = "XPI_ACTION_WORKS";'
      });
    }
  } catch (err) {
    document.title = "ERR:" + String(err);
  }
})();
"#;
        std::fs::create_dir_all(&profile_dir)?;
        let manifest_bytes = serde_json::to_vec(&manifest)?;
        write_stored_xpi(
            &xpi_path,
            &[
                ("manifest.json", &manifest_bytes),
                ("bg.js", bg_js.as_bytes()),
                ("popup.html", popup_html.as_bytes()),
                ("popup.js", popup_js.as_bytes()),
            ],
        )?;

        let wait_ready = |rx: &mut mpsc::UnboundedReceiver<EngineEvent>| -> bool {
            let dl = Instant::now() + Duration::from_secs(20);
            while Instant::now() < dl {
                if let Ok(EngineEvent::Ready { .. }) = rx.try_recv() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        };

        let wait_ext_state = |rx: &mut mpsc::UnboundedReceiver<EngineEvent>,
                              want_enabled: bool|
         -> Result<(), Box<dyn std::error::Error>> {
            let dl = Instant::now() + Duration::from_secs(15);
            let mut last_seen = None;
            while Instant::now() < dl {
                match rx.try_recv() {
                    Ok(EngineEvent::ExtensionsUpdated { extensions }) => {
                        if let Some(found) = extensions.iter().find(|e| e.id == ext_id) {
                            if found.enabled == want_enabled && !found.temporarily_installed {
                                return Ok(());
                            }
                            last_seen = Some(format!(
                                "enabled={}, temp={}, popup={}",
                                found.enabled, found.temporarily_installed, found.has_popup
                            ));
                        }
                    }
                    Ok(EngineEvent::ExtensionError { message }) => {
                        return Err(format!("Extension error: {message}").into());
                    }
                    Ok(_) => {}
                    Err(mpsc::error::TryRecvError::Empty) => {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => break,
                }
            }
            Err(format!(
                "Timed out waiting for XPI enabled={want_enabled}; last_seen={last_seen:?}"
            )
            .into())
        };

        // Session 1: Install .xpi permanently -> verify enabled -> disable -> re-enable via SetExtensionEnabled
        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let mut host1 = GeckoEngineHost::spawn(&paths, tx1)?;
        assert!(wait_ready(&mut rx1), "Session 1 Gecko Ready timeout");
        host1.send(EngineCommand::InstallExtension {
            path: xpi_path.to_string_lossy().into_owned(),
        })?;
        wait_ext_state(&mut rx1, true)?;

        host1.send(EngineCommand::SetExtensionEnabled {
            id: ext_id.to_owned(),
            enabled: false,
        })?;
        wait_ext_state(&mut rx1, false)?;

        host1.send(EngineCommand::SetExtensionEnabled {
            id: ext_id.to_owned(),
            enabled: true,
        })?;
        wait_ext_state(&mut rx1, true)?;
        host1.shutdown();

        // Session 2: Respawn Gecko on same profile -> verify persistent XPI loads automatically on APP_STARTUP
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let _server = std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(4) {
                let mut s = stream;
                let mut buf = [0u8; 512];
                let _ = s.read(&mut buf);
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<html><head><title>BEFORE</title></head><body><h1>Hi</h1></body></html>",
                );
            }
        });

        let (tx2, mut rx2) = mpsc::unbounded_channel();
        let mut host2 = GeckoEngineHost::spawn(&paths, tx2)?;
        assert!(wait_ready(&mut rx2), "Session 2 Gecko Ready timeout");
        host2.send(EngineCommand::ListExtensions)?;
        wait_ext_state(&mut rx2, true)?;

        host2.send(EngineCommand::CreateSession {
            session_id: "xpi-tab-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        host2.send(EngineCommand::SetActive {
            session_id: "xpi-tab-1".to_owned(),
            active: true,
        })?;
        let wait_tab = Instant::now() + Duration::from_secs(10);
        while Instant::now() < wait_tab {
            if let Ok(EngineEvent::LoadingChanged {
                session_id,
                is_loading: false,
            }) = rx2.try_recv()
                && session_id == "xpi-tab-1"
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        host2.send(EngineCommand::TriggerExtensionAction {
            id: ext_id.to_owned(),
        })?;
        let mut popup_url = None;
        let pop_dl = Instant::now() + Duration::from_secs(8);
        while Instant::now() < pop_dl {
            if let Ok(EngineEvent::ExtensionPopupOpen {
                extension_id, url, ..
            }) = rx2.try_recv()
                && extension_id == ext_id
            {
                popup_url = Some(url);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let pop_url = popup_url.ok_or("Expected ExtensionPopupOpen after restart")?;
        host2.send(EngineCommand::CreateSession {
            session_id: "xpi-pop-1".to_owned(),
            width: 400,
            height: 500,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(pop_url),
            is_extension_popup: true,
            extension_id: Some(ext_id.to_owned()),
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        let mut action_ran = false;
        let mut diag_events = Vec::new();
        let act_dl = Instant::now() + Duration::from_secs(8);
        while Instant::now() < act_dl {
            match rx2.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title }) => {
                    diag_events.push(format!("title:{session_id}={title}"));
                    if session_id == "xpi-tab-1" && title == "XPI_ACTION_WORKS" {
                        action_ran = true;
                        break;
                    }
                }
                Ok(EngineEvent::ExtensionError { message }) => {
                    diag_events.push(format!("ext_err:{message}"));
                }
                Ok(other) => {
                    diag_events.push(format!("ev:{other:?}"));
                }
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
        assert!(
            action_ran,
            "Persisted XPI action popup failed to interact with tab after restart; events={diag_events:?}"
        );

        host2.send(EngineCommand::UninstallExtension {
            id: ext_id.to_owned(),
        })?;
        let mut uninstalled = false;
        let un_dl = Instant::now() + Duration::from_secs(6);
        while Instant::now() < un_dl {
            if let Ok(EngineEvent::ExtensionsUpdated { extensions }) = rx2.try_recv()
                && !extensions.iter().any(|e| e.id == ext_id)
            {
                uninstalled = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(uninstalled, "Uninstalling XPI extension must remove it");

        host2.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_input_ctrl_a_ctrl_click_cursor_pointer_work() -> Result<(), Box<dyn std::error::Error>>
    {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-input-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let body = format!(
            r#"<!doctype html><html><head><title>INPUT_INIT</title></head>
<body style="margin:0;height:2000px;">
<a id="lnk" href="http://127.0.0.1:{port}/opened" style="position:fixed;left:20px;top:20px;width:280px;height:44px;display:block;background:#334;">Open Link</a>
<input id="inp" type="text" value="hello aether" style="position:fixed;left:20px;top:90px;width:280px;height:40px;font-size:16px;" />
<script>
const inp = document.getElementById('inp');
inp.addEventListener('select', () => {{
  if (inp.selectionStart === 0 && inp.selectionEnd === inp.value.length) {{
    document.title = 'ALL_SELECTED';
  }}
}});
setInterval(() => {{
  if (document.activeElement === inp && inp.selectionStart === 0 && inp.selectionEnd === inp.value.length) {{
    document.title = 'ALL_SELECTED';
  }}
}}, 40);
</script>
</body></html>"#
        );
        let html = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(4) {
                let mut sock = stream;
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(html.as_bytes());
                let _ = sock.flush();
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;
        let mut ready = false;
        let ready_dl = Instant::now() + Duration::from_secs(25);
        while Instant::now() < ready_dl {
            if let Ok(EngineEvent::Ready { .. }) = rx.try_recv() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(ready, "Gecko failed to emit Ready");

        host.send(EngineCommand::CreateSession {
            session_id: "inp-tab-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        host.send(EngineCommand::SetActive {
            session_id: "inp-tab-1".to_owned(),
            active: true,
        })?;

        let mut loaded = false;
        let load_dl = Instant::now() + Duration::from_secs(12);
        while Instant::now() < load_dl {
            if let Ok(EngineEvent::LoadingChanged {
                session_id,
                is_loading: false,
            }) = rx.try_recv()
                && session_id == "inp-tab-1"
            {
                loaded = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(loaded, "Test page failed to load");
        std::thread::sleep(Duration::from_millis(250));

        // 1. Hover over link -> pointer cursor + hover URL, then Ctrl+LMB -> OpenTabRequested.
        host.send(EngineCommand::MouseMove {
            session_id: "inp-tab-1".to_owned(),
            x: 120.0,
            y: 40.0,
            modifiers: 0,
        })?;
        let mut saw_pointer = false;
        let mut saw_hover = false;
        let cur_dl = Instant::now() + Duration::from_secs(5);
        while Instant::now() < cur_dl && !(saw_pointer && saw_hover) {
            match rx.try_recv() {
                Ok(EngineEvent::CursorChanged { session_id, cursor })
                    if session_id == "inp-tab-1" && cursor == "pointer" =>
                {
                    saw_pointer = true;
                }
                Ok(EngineEvent::HoverUrlChanged { session_id, url })
                    if session_id == "inp-tab-1" && url.contains("/opened") =>
                {
                    saw_hover = true;
                }
                _ => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        assert!(
            saw_pointer && saw_hover,
            "Expected pointer cursor & hover URL over link (pointer={saw_pointer}, hover={saw_hover})"
        );

        host.send(EngineCommand::MouseButton {
            session_id: "inp-tab-1".to_owned(),
            button: MouseButtonKind::Left,
            action: ButtonAction::Down,
            x: 120.0,
            y: 40.0,
            modifiers: 2, // Ctrl
        })?;
        host.send(EngineCommand::MouseButton {
            session_id: "inp-tab-1".to_owned(),
            button: MouseButtonKind::Left,
            action: ButtonAction::Up,
            x: 120.0,
            y: 40.0,
            modifiers: 2,
        })?;
        let mut saw_new_tab = false;
        let nt_dl = Instant::now() + Duration::from_secs(5);
        while Instant::now() < nt_dl {
            if let Ok(EngineEvent::OpenTabRequested { url, .. }) = rx.try_recv()
                && url.contains("/opened")
            {
                saw_new_tab = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(saw_new_tab, "Ctrl+LMB on link must emit OpenTabRequested");

        // 2. Click inside <input> at (120, 108) then send select_all -> ALL_SELECTED.
        host.send(EngineCommand::MouseButton {
            session_id: "inp-tab-1".to_owned(),
            button: MouseButtonKind::Left,
            action: ButtonAction::Down,
            x: 120.0,
            y: 108.0,
            modifiers: 0,
        })?;
        host.send(EngineCommand::MouseButton {
            session_id: "inp-tab-1".to_owned(),
            button: MouseButtonKind::Left,
            action: ButtonAction::Up,
            x: 120.0,
            y: 108.0,
            modifiers: 0,
        })?;
        std::thread::sleep(Duration::from_millis(120));
        host.send(EngineCommand::ClipboardAction {
            session_id: "inp-tab-1".to_owned(),
            action: "select_all".to_owned(),
        })?;
        let mut selected_all = false;
        let sel_dl = Instant::now() + Duration::from_secs(5);
        while Instant::now() < sel_dl {
            if let Ok(EngineEvent::TitleChanged { session_id, title }) = rx.try_recv()
                && session_id == "inp-tab-1"
                && title == "ALL_SELECTED"
            {
                selected_all = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            selected_all,
            "select_all inside web <input> must select all text"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[test]
    fn gecko_mv3_dnr_scripting_optional_perms_and_theme_work()
    -> Result<(), Box<dyn std::error::Error>> {
        let profile_dir =
            std::env::temp_dir().join(format!("aether-gecko-ubol-it-{}", uuid::Uuid::new_v4()));
        let Ok(paths) = discover_gecko_runtime(&profile_dir) else {
            return Ok(());
        };

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let page_body = format!(
            "<!doctype html><html><head><title>DNR_BEFORE</title><script src='http://127.0.0.1:{port}/blocked.js'></script></head><body>OK</body></html>"
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(8) {
                let mut sock = stream;
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let (ctype, body) = if req.contains("GET /blocked.js") {
                    (
                        "application/javascript",
                        "window.__dnrWasNotBlocked = true;",
                    )
                } else {
                    ("text/html; charset=utf-8", page_body.as_str())
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
            }
        });

        let ext_dir = profile_dir.join("ubol-like-mv3");
        std::fs::create_dir_all(&ext_dir)?;
        let ext_id = "aether-ubol-sim@example.org";
        std::fs::write(
            ext_dir.join("manifest.json"),
            format!(
                r#"{{
  "manifest_version": 3,
  "name": "uBOL Sim MV3",
  "version": "1.0",
  "browser_specific_settings": {{ "gecko": {{ "id": "{ext_id}" }} }},
  "permissions": ["declarativeNetRequest", "scripting", "tabs", "activeTab"],
  "optional_permissions": ["webNavigation"],
  "host_permissions": ["http://127.0.0.1/*"],
  "declarative_net_request": {{
    "rule_resources": [{{
      "id": "ruleset_1",
      "enabled": true,
      "path": "rules.json"
    }}]
  }},
  "action": {{ "default_title": "Run uBOL Sim", "default_popup": "popup.html" }}
}}"#
            ),
        )?;
        std::fs::write(
            ext_dir.join("rules.json"),
            r#"[{
  "id": 1,
  "priority": 1,
  "action": { "type": "block" },
  "condition": { "urlFilter": "/blocked.js", "resourceTypes": ["script"] }
}]"#,
        )?;
        std::fs::write(
            ext_dir.join("popup.html"),
            "<!doctype html><html><head><title>POP</title></head><body style='margin:0;width:360px;height:240px'><button id='go' style='display:block;width:240px;height:120px;cursor:pointer'>Enable Full Filter</button><script src='popup.js'></script></body></html>",
        )?;
        std::fs::write(
            ext_dir.join("popup.js"),
            r#"document.getElementById('go').addEventListener('click', async () => {
  try {
    document.title = "MV3_STEP=1_CLICKED";
    const permReq = chrome.permissions.request({ permissions: ["webNavigation"] });
    const [permGranted, us, tabs] = await Promise.all([
      permReq,
      chrome.action.getUserSettings(),
      chrome.tabs.query({ active: true, currentWindow: true }),
    ]);
    const tab = tabs && tabs[0];
    document.title = "MV3_STEP=2_PERM=" + permGranted + "_US=" + Boolean(us && us.isOnToolbar);
    if (tab && us && us.isOnToolbar === true && permGranted === true) {
      await chrome.scripting.executeScript({
        target: { tabId: tab.id },
        func: () => {
          document.title = window.__dnrWasNotBlocked ? "DNR_LEAKED" : "DNR_SCRIPT_PERM_OK";
        }
      });
      document.title = "MV3_STEP=3_DONE";
    }
  } catch (e) {
    document.title = "MV3_SIM_ERR=" + e;
  }
});"#,
        )?;

        let theme_dir = profile_dir.join("sample-theme");
        std::fs::create_dir_all(&theme_dir)?;
        let theme_id = "aether-test-theme@example.org";
        std::fs::write(
            theme_dir.join("manifest.json"),
            format!(
                r##"{{
  "manifest_version": 2,
  "name": "Aether Night Blue",
  "version": "1.0",
  "browser_specific_settings": {{ "gecko": {{ "id": "{theme_id}" }} }},
  "theme": {{
    "colors": {{
      "frame": "#1a2238",
      "toolbar": "#253050",
      "tab_background_text": "#f1f5f9",
      "icons_attention": "#38bdf8"
    }},
    "properties": {{
      "color_scheme": "dark"
    }}
  }}
}}"##
            ),
        )?;

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GeckoEngineHost::spawn(&paths, tx)?;
        let mut ready = false;
        let ready_dl = Instant::now() + Duration::from_secs(25);
        while Instant::now() < ready_dl {
            if let Ok(EngineEvent::Ready { .. }) = rx.try_recv() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(ready, "Gecko failed to emit Ready");

        // Install MV3 DNR + Scripting extension
        host.send(EngineCommand::InstallExtension {
            path: ext_dir.to_string_lossy().into_owned(),
        })?;
        let mut ext_installed = false;
        let ext_dl = Instant::now() + Duration::from_secs(12);
        while Instant::now() < ext_dl {
            match rx.try_recv() {
                Ok(EngineEvent::ExtensionsUpdated { extensions })
                    if extensions.iter().any(|e| e.id == ext_id && e.enabled) =>
                {
                    ext_installed = true;
                    break;
                }
                Ok(EngineEvent::ExtensionError { message }) => {
                    return Err(format!("MV3 install error: {message}").into());
                }
                _ => std::thread::sleep(Duration::from_millis(25)),
            }
        }
        assert!(ext_installed, "uBOL Sim MV3 failed to install");

        host.send(EngineCommand::CreateSession {
            session_id: "ubol-tab-1".to_owned(),
            width: 800,
            height: 600,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(format!("http://127.0.0.1:{port}/")),
            is_extension_popup: false,
            extension_id: None,
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        host.send(EngineCommand::SetActive {
            session_id: "ubol-tab-1".to_owned(),
            active: true,
        })?;
        let mut loaded = false;
        let ld_dl = Instant::now() + Duration::from_secs(12);
        while Instant::now() < ld_dl {
            if let Ok(EngineEvent::LoadingChanged {
                session_id,
                is_loading: false,
            }) = rx.try_recv()
                && session_id == "ubol-tab-1"
            {
                loaded = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(loaded);
        std::thread::sleep(Duration::from_millis(200));

        host.send(EngineCommand::TriggerExtensionAction {
            id: ext_id.to_owned(),
        })?;
        let mut pop_url = None;
        let pop_dl = Instant::now() + Duration::from_secs(8);
        while Instant::now() < pop_dl {
            if let Ok(EngineEvent::ExtensionPopupOpen {
                extension_id, url, ..
            }) = rx.try_recv()
                && extension_id == ext_id
            {
                pop_url = Some(url);
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let pop_url = pop_url.ok_or("Expected popup URL")?;
        host.send(EngineCommand::CreateSession {
            session_id: "ubol-pop-1".to_owned(),
            width: 440,
            height: 560,
            private_mode: false,
            user_context_id: 0,
            initial_url: Some(pop_url),
            is_extension_popup: true,
            extension_id: Some(ext_id.to_owned()),
            dark_mode: true,
            adopted_browser_id: None,
        })?;
        let mut pop_loaded = false;
        let mut diag = Vec::new();
        let p_ld = Instant::now() + Duration::from_secs(10);
        while Instant::now() < p_ld {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title }) => {
                    diag.push(format!("{session_id}:{title}"));
                    if session_id == "ubol-pop-1" && title == "POP" {
                        pop_loaded = true;
                        break;
                    }
                }
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
        assert!(
            pop_loaded,
            "uBOL simulation popup failed to finish loading POP; titles={diag:?}"
        );
        host.send(EngineCommand::SetActive {
            session_id: "ubol-pop-1".to_owned(),
            active: true,
        })?;
        // Wait for popup compositor hit-testing & cursor pointer readiness before clicking.
        let mut pop_cursor_ready = false;
        let cur_wait = Instant::now() + Duration::from_secs(5);
        while Instant::now() < cur_wait {
            host.send(EngineCommand::MouseMove {
                session_id: "ubol-pop-1".to_owned(),
                x: 60.0,
                y: 40.0,
                modifiers: 0,
            })?;
            std::thread::sleep(Duration::from_millis(60));
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    EngineEvent::CursorChanged { session_id, cursor }
                        if session_id == "ubol-pop-1" && cursor == "pointer" =>
                    {
                        pop_cursor_ready = true;
                    }
                    EngineEvent::TitleChanged { session_id, title } => {
                        diag.push(format!("{session_id}:{title}"));
                    }
                    _ => {}
                }
            }
            if pop_cursor_ready {
                break;
            }
        }
        diag.push(format!("pop_cursor_ready={pop_cursor_ready}"));
        host.send(EngineCommand::MouseButton {
            session_id: "ubol-pop-1".to_owned(),
            button: MouseButtonKind::Left,
            action: ButtonAction::Down,
            x: 60.0,
            y: 40.0,
            modifiers: 0,
        })?;
        host.send(EngineCommand::MouseButton {
            session_id: "ubol-pop-1".to_owned(),
            button: MouseButtonKind::Left,
            action: ButtonAction::Up,
            x: 60.0,
            y: 40.0,
            modifiers: 0,
        })?;
        let mut dnr_ok = false;
        let dnr_dl = Instant::now() + Duration::from_secs(12);
        while Instant::now() < dnr_dl {
            match rx.try_recv() {
                Ok(EngineEvent::TitleChanged { session_id, title }) => {
                    diag.push(format!("{session_id}:{title}"));
                    if session_id == "ubol-tab-1" && title == "DNR_SCRIPT_PERM_OK" {
                        dnr_ok = true;
                        break;
                    }
                }
                _ => std::thread::sleep(Duration::from_millis(25)),
            }
        }
        assert!(
            dnr_ok,
            "Expected MV3 DNR + scripting + optional permission + action.getUserSettings to pass; titles={diag:?}"
        );

        // Install & disable WebExtension theme -> ThemeUpdated(true) then ThemeUpdated(false).
        host.send(EngineCommand::InstallExtension {
            path: theme_dir.to_string_lossy().into_owned(),
        })?;
        let mut theme_listed = false;
        let mut theme_activated = false;
        let th_dl = Instant::now() + Duration::from_secs(12);
        while Instant::now() < th_dl && !(theme_listed && theme_activated) {
            match rx.try_recv() {
                Ok(EngineEvent::ExtensionsUpdated { extensions }) => {
                    if extensions
                        .iter()
                        .any(|e| e.id == theme_id && e.addon_type == "theme" && e.enabled)
                    {
                        theme_listed = true;
                    }
                }
                Ok(EngineEvent::ThemeUpdated {
                    active: true,
                    frame_color,
                    ..
                }) if !frame_color.is_empty() => {
                    theme_activated = true;
                }
                Ok(EngineEvent::ExtensionError { message }) => {
                    return Err(format!("Theme install error: {message}").into());
                }
                _ => std::thread::sleep(Duration::from_millis(25)),
            }
        }
        assert!(
            theme_listed && theme_activated,
            "WebExtension theme must list as addon_type=theme and emit ThemeUpdated(active=true); listed={theme_listed} activated={theme_activated}"
        );

        host.send(EngineCommand::SetExtensionEnabled {
            id: theme_id.to_owned(),
            enabled: false,
        })?;
        let mut theme_reset = false;
        let rs_dl = Instant::now() + Duration::from_secs(8);
        while Instant::now() < rs_dl {
            if let Ok(EngineEvent::ThemeUpdated { active: false, .. }) = rx.try_recv() {
                theme_reset = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            theme_reset,
            "Disabling WebExtension theme must emit ThemeUpdated(active=false)"
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&profile_dir);
        Ok(())
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "local performance benchmark"]
    fn gecko_perf_baseline_bench() -> Result<(), Box<dyn std::error::Error>> {
        run_perf_bench(false)
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "local hardware DXGI benchmark and GPU verification"]
    fn gecko_dxgi_perf_bench() -> Result<(), Box<dyn std::error::Error>> {
        run_perf_bench(true)
    }
}
