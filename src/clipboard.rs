use std::io::{IsTerminal, Write};
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};

pub const AUTO_CLEAR_AFTER: Duration = Duration::from_secs(120);
const DEFAULT_OPERATION_TIMEOUT: Duration = Duration::from_millis(500);
const PROCESS_TIMEOUT: Duration = Duration::from_millis(400);

pub trait ClipboardBackend: Send + Sync {
    fn name(&self) -> &str;
    fn is_available(&self) -> bool;
    fn write(&self, text: &str) -> Result<(), String>;
    fn clear(&self) -> Result<(), String>;
}

pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl SystemClock {
    pub fn new() -> Self {
        Self
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

fn executable_in_path(name: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&paths).any(|dir| {
        std::fs::metadata(dir.join(name))
            .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    })
}

fn env_nonempty(name: &str) -> bool {
    std::env::var_os(name)
        .map(|value| !value.is_empty())
        .unwrap_or(false)
}

fn run_command(program: &str, args: &[&str], input: Option<&[u8]>) -> Result<(), String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let mut child = command
        .spawn()
        .map_err(|e| format!("failed to start {program}: {e}"))?;
    if let Some(data) = input {
        let data = data.to_vec();
        let mut stdin = child.stdin.take();
        std::thread::spawn(move || {
            if let Some(mut stdin) = stdin.take() {
                let _ = stdin.write_all(&data);
            }
        });
    }
    let deadline = Instant::now() + PROCESS_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                return Err(format!("{program} failed"));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("{program} timed out"));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("failed to wait for {program}: {e}"));
            }
        }
    }
}

pub struct WaylandBackend;

impl WaylandBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for WaylandBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipboardBackend for WaylandBackend {
    fn name(&self) -> &str {
        "wayland"
    }

    fn is_available(&self) -> bool {
        env_nonempty("WAYLAND_DISPLAY") && executable_in_path("wl-copy")
    }

    fn write(&self, text: &str) -> Result<(), String> {
        run_command("wl-copy", &[], Some(text.as_bytes()))
    }

    fn clear(&self) -> Result<(), String> {
        run_command("wl-copy", &["--clear"], None)
    }
}

pub struct X11Backend;

impl X11Backend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for X11Backend {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipboardBackend for X11Backend {
    fn name(&self) -> &str {
        "x11"
    }

    fn is_available(&self) -> bool {
        env_nonempty("DISPLAY") && (executable_in_path("xclip") || executable_in_path("xsel"))
    }

    fn write(&self, text: &str) -> Result<(), String> {
        if executable_in_path("xclip") {
            run_command(
                "xclip",
                &["-selection", "clipboard", "-in"],
                Some(text.as_bytes()),
            )
        } else if executable_in_path("xsel") {
            run_command("xsel", &["--clipboard", "--input"], Some(text.as_bytes()))
        } else {
            Err("xclip/xsel unavailable".into())
        }
    }

    fn clear(&self) -> Result<(), String> {
        if executable_in_path("xclip") {
            run_command("xclip", &["-selection", "clipboard", "-in"], Some(b""))
        } else if executable_in_path("xsel") {
            run_command("xsel", &["--clipboard", "--clear"], None)
        } else {
            Err("xclip/xsel unavailable".into())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardError;

impl std::fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "clipboard copy failed: all backends failed")
    }
}

impl std::error::Error for ClipboardError {}

pub struct Osc52Backend<W: Write + Send> {
    writer: Mutex<W>,
    available: bool,
}

impl<W: Write + Send> Osc52Backend<W> {
    pub fn new(writer: W) -> Self {
        Self {
            writer: Mutex::new(writer),
            available: true,
        }
    }

    pub fn with_available(mut self, available: bool) -> Self {
        self.available = available;
        self
    }

    fn write_payload(&self, payload: &str) -> Result<(), String> {
        let sequence = format!("\x1b]52;c;{payload}\x07");
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| "OSC 52 writer unavailable".to_string())?;
        writer
            .write_all(sequence.as_bytes())
            .map_err(|e| format!("OSC 52 write failed: {e}"))?;
        writer
            .flush()
            .map_err(|e| format!("OSC 52 flush failed: {e}"))
    }
}

impl Osc52Backend<std::io::Stdout> {
    pub fn stdout() -> Self {
        Self {
            writer: Mutex::new(std::io::stdout()),
            available: std::io::stdout().is_terminal(),
        }
    }
}

impl<W: Write + Send> ClipboardBackend for Osc52Backend<W> {
    fn name(&self) -> &str {
        "osc52"
    }

    fn is_available(&self) -> bool {
        self.available
    }

    fn write(&self, text: &str) -> Result<(), String> {
        self.write_payload(&B64.encode(text.as_bytes()))
    }

    fn clear(&self) -> Result<(), String> {
        self.write_payload("")
    }
}

enum BackendOp {
    Write(String),
    Clear,
}

fn run_bounded(
    timeout: Duration,
    ops: Vec<(Arc<dyn ClipboardBackend>, BackendOp)>,
) -> Vec<(usize, Result<(), String>)> {
    let (tx, rx) = mpsc::channel();
    let count = ops.len();
    for (idx, (backend, op)) in ops.into_iter().enumerate() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let result = match op {
                BackendOp::Write(text) => backend.write(&text),
                BackendOp::Clear => backend.clear(),
            };
            let _ = tx.send((idx, result));
        });
    }
    drop(tx);

    let deadline = Instant::now() + timeout;
    let mut results = Vec::with_capacity(count);
    while results.len() < count {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        match rx.recv_timeout(deadline - now) {
            Ok(result) => results.push(result),
            Err(_) => break,
        }
    }
    results
}

pub struct ClipboardService {
    backends: Vec<Arc<dyn ClipboardBackend>>,
    clock: Box<dyn Clock>,
    timeout: Duration,
    active: Vec<Arc<dyn ClipboardBackend>>,
    deadline: Option<Instant>,
}

impl ClipboardService {
    pub fn new(backends: Vec<Arc<dyn ClipboardBackend>>, clock: Box<dyn Clock>) -> Self {
        Self {
            backends,
            clock,
            timeout: DEFAULT_OPERATION_TIMEOUT,
            active: Vec::new(),
            deadline: None,
        }
    }

    pub fn system() -> Self {
        Self::new(
            vec![
                Arc::new(WaylandBackend::new()),
                Arc::new(X11Backend::new()),
                Arc::new(Osc52Backend::stdout()),
            ],
            Box::new(SystemClock::new()),
        )
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn clear_backends(&self, backends: Vec<Arc<dyn ClipboardBackend>>) {
        if backends.is_empty() {
            return;
        }
        let ops = backends
            .into_iter()
            .map(|backend| (backend, BackendOp::Clear))
            .collect();
        let _ = run_bounded(self.timeout, ops);
    }

    pub fn copy(&mut self, text: &str) -> Result<(), ClipboardError> {
        let previous = std::mem::take(&mut self.active);
        let candidates: Vec<Arc<dyn ClipboardBackend>> = self
            .backends
            .iter()
            .filter(|backend| backend.is_available())
            .cloned()
            .collect();
        let ops = candidates
            .iter()
            .cloned()
            .map(|backend| (backend, BackendOp::Write(text.to_owned())))
            .collect();
        let results = run_bounded(self.timeout, ops);
        let mut accepted = Vec::new();
        for (idx, result) in results {
            if let (Ok(()), Some(backend)) = (result, candidates.get(idx)) {
                accepted.push(backend.clone());
            }
        }
        let stale: Vec<_> = previous
            .into_iter()
            .filter(|old| !accepted.iter().any(|new| Arc::ptr_eq(new, old)))
            .collect();
        self.clear_backends(stale);
        if accepted.is_empty() {
            self.deadline = None;
            return Err(ClipboardError);
        }
        self.active = accepted;
        self.deadline = Some(self.clock.now() + AUTO_CLEAR_AFTER);
        Ok(())
    }

    pub fn clear(&mut self) {
        let active = std::mem::take(&mut self.active);
        self.deadline = None;
        self.clear_backends(active);
    }

    pub fn poll_expiry(&mut self) -> bool {
        let Some(deadline) = self.deadline else {
            return false;
        };
        if self.clock.now() >= deadline {
            self.clear();
            true
        } else {
            false
        }
    }

    pub fn has_active_copy(&self) -> bool {
        self.deadline.is_some()
    }
}
