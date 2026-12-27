use crate::browser::ipc::{EngineCommand, EngineEvent, SessionId};
use crate::platform::shm::{FrameSnapshot, SharedFrameReader};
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
    let exe_name = if cfg!(target_os = "windows") {
        "firefox.exe"
    } else {
        "firefox"
    };

    let exe_side_gecko = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("gecko").join(exe_name)));
    let exe_side_ini = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("gecko-app/application.ini")));

    let candidates: [Option<PathBuf>; 4] = if cfg!(debug_assertions) {
        [
            std::env::var_os("AETHER_GECKO_BIN").map(PathBuf::from),
            Some(PathBuf::from("engine/obj-gecko/dist/bin").join(exe_name)),
            Some(PathBuf::from("engine/runtime").join(exe_name)),
            exe_side_gecko,
        ]
    } else {
        [
            exe_side_gecko,
            std::env::var_os("AETHER_GECKO_BIN").map(PathBuf::from),
            Some(PathBuf::from("engine/runtime").join(exe_name)),
            Some(PathBuf::from("engine/obj-gecko/dist/bin").join(exe_name)),
        ]
    };

    let app_ini_candidates: [Option<PathBuf>; 3] = if cfg!(debug_assertions) {
        [
            std::env::var_os("AETHER_GECKO_APP_INI").map(PathBuf::from),
            Some(PathBuf::from("engine/gecko/app/application.ini")),
            exe_side_ini,
        ]
    } else {
        [
            exe_side_ini,
            std::env::var_os("AETHER_GECKO_APP_INI").map(PathBuf::from),
            Some(PathBuf::from("engine/gecko/app/application.ini")),
        ]
    };

    let executable = candidates
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
        .ok_or_else(|| {
            if cfg!(debug_assertions) {
                EngineError::RuntimeNotFound(
                    "engine/obj-gecko/dist/bin/firefox.exe (or AETHER_GECKO_BIN)".to_owned(),
                )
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

    pub fn spawn(
        paths: &GeckoRuntimePaths,
        event_tx: mpsc::UnboundedSender<EngineEvent>,
    ) -> Result<Self, EngineError> {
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
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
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

    pub fn poll_frame(&self, session_id: &str) -> Option<FrameSnapshot> {
        let mut map = self.readers.lock().ok()?;
        let reader = map.get_mut(session_id)?;
        reader.read_if_updated()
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
            for _ in 0..6 {
                if let Ok(Some(_)) = child.try_wait() {
                    self.status = EngineStatus::Stopped;
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            let _ = child.kill();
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
    std::thread::Builder::new()
        .name("gecko-stderr".to_owned())
        .spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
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
}
