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

fn wait_results<T>(timeout: Duration, count: usize, rx: &mpsc::Receiver<T>) -> Vec<T> {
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

fn run_writes_bounded(
    timeout: Duration,
    candidates: &[Arc<dyn ClipboardBackend>],
    text: &str,
) -> Vec<usize> {
    let count = candidates.len();
    if count == 0 {
        return Vec::new();
    }
    let (result_tx, result_rx) = mpsc::channel::<(usize, bool)>();
    let mut decisions: Vec<Option<mpsc::Sender<bool>>> = Vec::with_capacity(count);
    for (idx, backend) in candidates.iter().cloned().enumerate() {
        let (decision_tx, decision_rx) = mpsc::channel::<bool>();
        decisions.push(Some(decision_tx));
        let result_tx = result_tx.clone();
        let payload = text.to_owned();
        std::thread::spawn(move || {
            let succeeded = backend.write(&payload).is_ok();
            let sent = result_tx.send((idx, succeeded)).is_ok();
            let keep = sent && decision_rx.recv().unwrap_or(false);
            if succeeded && !keep {
                // A late write after timeout must not leave an untracked secret.
                let _ = backend.clear();
            }
        });
    }
    drop(result_tx);

    let mut accepted = Vec::new();
    for (idx, succeeded) in wait_results(timeout, count, &result_rx) {
        if let Some(decision) = decisions[idx].take() {
            if succeeded && decision.send(true).is_ok() {
                accepted.push(idx);
            } else {
                let _ = decision.send(false);
            }
        }
    }
    // Timed-out workers receive a clear decision: if their write completes later
    // they immediately clear it themselves.
    for decision in decisions.into_iter().flatten() {
        let _ = decision.send(false);
    }
    accepted.sort_unstable();
    accepted
}

fn run_clear_bounded(timeout: Duration, backends: Vec<Arc<dyn ClipboardBackend>>) {
    if backends.is_empty() {
        return;
    }
    let count = backends.len();
    let (tx, rx) = mpsc::channel();
    for backend in backends {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(backend.clear());
        });
    }
    drop(tx);
    let _ = wait_results(timeout, count, &rx);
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
        run_clear_bounded(self.timeout, backends);
    }

    pub fn copy(&mut self, text: &str) -> Result<(), ClipboardError> {
        let previous = std::mem::take(&mut self.active);
        let candidates: Vec<Arc<dyn ClipboardBackend>> = self
            .backends
            .iter()
            .filter(|backend| backend.is_available())
            .cloned()
            .collect();
        let accepted: Vec<_> = run_writes_bounded(self.timeout, &candidates, text)
            .into_iter()
            .filter_map(|idx| candidates.get(idx).cloned())
            .collect();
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
