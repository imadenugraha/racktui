use std::collections::VecDeque;
use std::io::{IsTerminal, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, RwLock, mpsc};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use zeroize::Zeroizing;

pub const AUTO_CLEAR_AFTER: Duration = Duration::from_secs(120);
const DEFAULT_OPERATION_TIMEOUT: Duration = Duration::from_millis(500);
const PROCESS_TIMEOUT: Duration = Duration::from_millis(400);

pub trait ClipboardBackend: Send + Sync {
    fn is_available(&self) -> bool;
    fn can_write(&self) -> bool {
        self.is_available()
    }
    fn can_read(&self) -> bool {
        self.is_available()
    }
    fn write(&self, text: &str) -> Result<(), String>;
    fn read(&self) -> Result<String, String> {
        Err("clipboard read unsupported".into())
    }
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

fn run_bounded_process(
    program: &str,
    args: &[&str],
    input: Option<&[u8]>,
    capture_stdout: bool,
) -> Result<Zeroizing<Vec<u8>>, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdout(if capture_stdout {
            Stdio::piped()
        } else {
            Stdio::null()
        })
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
        let data = Zeroizing::new(data.to_vec());
        let mut stdin = child.stdin.take();
        std::thread::spawn(move || {
            if let Some(mut stdin) = stdin.take() {
                let _ = stdin.write_all(data.as_slice());
            }
        });
    }
    let output_rx = if capture_stdout {
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| format!("{program} stdout unavailable"))?;
        let (tx, rx) = mpsc::channel::<Zeroizing<Vec<u8>>>();
        std::thread::spawn(move || {
            let mut buf = Zeroizing::new(Vec::new());
            let _ = stdout.read_to_end(&mut buf);
            let _ = tx.send(buf);
        });
        Some(rx)
    } else {
        None
    };
    let deadline = Instant::now() + PROCESS_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let buf = match output_rx {
                    Some(rx) => {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        rx.recv_timeout(remaining)
                            .map_err(|_| format!("{program} output timed out"))?
                    }
                    None => Zeroizing::new(Vec::new()),
                };
                if status.success() {
                    return Ok(buf);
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

fn run_command(program: &str, args: &[&str], input: Option<&[u8]>) -> Result<(), String> {
    run_bounded_process(program, args, input, false).map(|_| ())
}

fn run_command_capture(program: &str, args: &[&str]) -> Result<String, String> {
    let buf = run_bounded_process(program, args, None, true)?;
    Ok(String::from_utf8_lossy(buf.as_slice()).into_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WaylandCapabilities {
    available: bool,
    can_write: bool,
    can_read: bool,
}

fn wayland_capabilities(
    display: bool,
    has_wl_copy: bool,
    has_wl_paste: bool,
) -> WaylandCapabilities {
    WaylandCapabilities {
        available: display && (has_wl_copy || has_wl_paste),
        can_write: display && has_wl_copy,
        can_read: display && has_wl_paste,
    }
}

fn wayland_env_capabilities() -> WaylandCapabilities {
    wayland_capabilities(
        env_nonempty("WAYLAND_DISPLAY"),
        executable_in_path("wl-copy"),
        executable_in_path("wl-paste"),
    )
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
    fn is_available(&self) -> bool {
        wayland_env_capabilities().available
    }

    fn can_write(&self) -> bool {
        wayland_env_capabilities().can_write
    }

    fn can_read(&self) -> bool {
        wayland_env_capabilities().can_read
    }

    fn write(&self, text: &str) -> Result<(), String> {
        run_command("wl-copy", &[], Some(text.as_bytes()))
    }

    fn read(&self) -> Result<String, String> {
        run_command_capture("wl-paste", &["--no-newline"])
    }

    fn clear(&self) -> Result<(), String> {
        run_command("wl-copy", &["--clear"], None)
    }
}

#[derive(Clone, Copy)]
enum X11Tool {
    Xclip,
    Xsel,
}

impl X11Tool {
    fn detect() -> Option<Self> {
        if executable_in_path("xclip") {
            Some(Self::Xclip)
        } else if executable_in_path("xsel") {
            Some(Self::Xsel)
        } else {
            None
        }
    }

    fn write(self, text: &str) -> Result<(), String> {
        match self {
            Self::Xclip => run_command(
                "xclip",
                &["-selection", "clipboard", "-in"],
                Some(text.as_bytes()),
            ),
            Self::Xsel => run_command("xsel", &["--clipboard", "--input"], Some(text.as_bytes())),
        }
    }

    fn read(self) -> Result<String, String> {
        match self {
            Self::Xclip => run_command_capture("xclip", &["-selection", "clipboard", "-out"]),
            Self::Xsel => run_command_capture("xsel", &["--clipboard", "--output"]),
        }
    }

    fn clear(self) -> Result<(), String> {
        match self {
            Self::Xclip => run_command("xclip", &["-selection", "clipboard", "-in"], Some(b"")),
            Self::Xsel => run_command("xsel", &["--clipboard", "--clear"], None),
        }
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
    fn is_available(&self) -> bool {
        env_nonempty("DISPLAY") && X11Tool::detect().is_some()
    }

    fn write(&self, text: &str) -> Result<(), String> {
        X11Tool::detect()
            .ok_or_else(|| "xclip/xsel unavailable".to_string())?
            .write(text)
    }

    fn read(&self) -> Result<String, String> {
        X11Tool::detect()
            .ok_or_else(|| "xclip/xsel unavailable".to_string())?
            .read()
    }

    fn clear(&self) -> Result<(), String> {
        X11Tool::detect()
            .ok_or_else(|| "xclip/xsel unavailable".to_string())?
            .clear()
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardReadError;

impl std::fmt::Display for ClipboardReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "clipboard paste failed: use terminal paste (Ctrl+Shift+V) or install wl-clipboard/xclip"
        )
    }
}

impl std::error::Error for ClipboardReadError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CopyToken(u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PasteToken(u64);

#[derive(Clone, PartialEq, Eq)]
pub enum ClipboardEvent {
    Copied(CopyToken),
    CopyFailed {
        token: CopyToken,
        error: ClipboardError,
    },
    Pasted {
        token: PasteToken,
        result: Result<Zeroizing<String>, ClipboardReadError>,
    },
    Cleared,
}

impl std::fmt::Debug for ClipboardEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Copied(token) => write!(f, "Copied({token:?})"),
            Self::CopyFailed { token, error } => {
                write!(f, "CopyFailed {{ token: {token:?}, error: {error:?} }}")
            }
            Self::Pasted { token, result } => match result {
                Ok(_) => write!(f, "Pasted {{ token: {token:?}, result: Ok(<redacted>) }}"),
                Err(error) => write!(f, "Pasted {{ token: {token:?}, result: Err({error:?}) }}"),
            },
            Self::Cleared => write!(f, "Cleared"),
        }
    }
}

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

    fn write_payload(&self, payload: &str) -> Result<(), String> {
        let sequence = Zeroizing::new(format!("\x1b]52;c;{payload}\x07"));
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
    fn is_available(&self) -> bool {
        self.available
    }

    fn can_read(&self) -> bool {
        false
    }

    fn write(&self, text: &str) -> Result<(), String> {
        let payload = Zeroizing::new(B64.encode(text.as_bytes()));
        self.write_payload(payload.as_str())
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

struct Slot {
    backend: Arc<dyn ClipboardBackend>,
    op_lock: RwLock<()>,
}

struct Core {
    next_gen: u64,
    next_paste: u64,
    current_gen: u64,
    active_gen: Option<u64>,
    deadline: Option<Instant>,
    owners: Vec<Option<u64>>,
    events: VecDeque<ClipboardEvent>,
}

struct Shared {
    clock: Box<dyn Clock>,
    timeout: Duration,
    slots: Vec<Arc<Slot>>,
    core: Mutex<Core>,
    pending_ops: Mutex<usize>,
    idle_cv: Condvar,
}

struct PendingGuard(Arc<Shared>);

impl Drop for PendingGuard {
    fn drop(&mut self) {
        let mut pending = self.0.pending_ops.lock().unwrap_or_else(|e| e.into_inner());
        *pending = pending.saturating_sub(1);
        if *pending == 0 {
            self.0.idle_cv.notify_all();
        }
    }
}

fn lock_core(shared: &Shared) -> std::sync::MutexGuard<'_, Core> {
    shared.core.lock().unwrap_or_else(|e| e.into_inner())
}

fn spawn_tracked<F>(shared: &Arc<Shared>, op: F)
where
    F: FnOnce() + Send + 'static,
{
    *shared.pending_ops.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    let guard_shared = shared.clone();
    std::thread::spawn(move || {
        let _guard = PendingGuard(guard_shared);
        op();
    });
}

fn spawn_clear_slot(shared: &Arc<Shared>, slot_idx: usize) {
    let slot = shared.slots[slot_idx].clone();
    spawn_tracked(shared, move || {
        let _write = slot.op_lock.write().unwrap_or_else(|e| e.into_inner());
        let _ = slot.backend.clear();
    });
}

fn cleanup_stale_write(shared: &Arc<Shared>, slot_idx: usize, slot: &Arc<Slot>) {
    {
        let _write = slot.op_lock.write().unwrap_or_else(|e| e.into_inner());
        let _ = slot.backend.clear();
    }
    let mut core = lock_core(shared);
    if core.owners[slot_idx].take().is_some()
        && let Some(active) = core.active_gen
        && !core.owners.contains(&Some(active))
    {
        core.active_gen = None;
        core.deadline = None;
        core.events.push_back(ClipboardEvent::Cleared);
    }
}

fn spawn_write_worker(
    shared: &Arc<Shared>,
    slot_idx: usize,
    slot: Arc<Slot>,
    text: Zeroizing<String>,
    candidate_idx: usize,
    result_tx: mpsc::Sender<(usize, bool)>,
    decision_rx: mpsc::Receiver<bool>,
) {
    let worker_shared = shared.clone();
    spawn_tracked(shared, move || {
        let read = slot.op_lock.read().unwrap_or_else(|e| e.into_inner());
        let result = slot.backend.write(text.as_str());
        drop(text);
        if result.is_ok() {
            let sent = result_tx.send((candidate_idx, true)).is_ok();
            let keep = if sent {
                decision_rx.recv().unwrap_or(false)
            } else {
                false
            };
            drop(read);
            if !keep {
                cleanup_stale_write(&worker_shared, slot_idx, &slot);
            }
        } else {
            let _ = result_tx.send((candidate_idx, false));
            drop(read);
        }
    });
}

fn run_copy(
    shared: Arc<Shared>,
    op_gen: u64,
    started_at: Instant,
    text: Zeroizing<String>,
    candidates: Vec<usize>,
    previous: Vec<usize>,
) {
    let count = candidates.len();
    let timeout = shared.timeout;
    let (result_tx, result_rx) = mpsc::channel::<(usize, bool)>();
    let mut decisions: Vec<Option<mpsc::Sender<bool>>> = Vec::with_capacity(count);
    for (candidate_idx, &slot_idx) in candidates.iter().enumerate() {
        let (decision_tx, decision_rx) = mpsc::channel::<bool>();
        decisions.push(Some(decision_tx));
        let slot = shared.slots[slot_idx].clone();
        spawn_write_worker(
            &shared,
            slot_idx,
            slot,
            text.clone(),
            candidate_idx,
            result_tx.clone(),
            decision_rx,
        );
    }
    drop(result_tx);
    // The service never stores the payload; workers own their copies until write returns.
    drop(text);
    let results = wait_results(timeout, count, &result_rx);
    let mut succeeded = vec![false; count];
    for (candidate_idx, ok) in results {
        if candidate_idx < count {
            succeeded[candidate_idx] = ok;
        }
    }
    let accepted_slots: Vec<usize> = succeeded
        .iter()
        .enumerate()
        .filter(|(_, ok)| **ok)
        .map(|(candidate_idx, _)| candidates[candidate_idx])
        .collect();

    let outcome = {
        let mut core = lock_core(&shared);
        if core.current_gen != op_gen {
            None
        } else {
            let mut stale_clear = Vec::new();
            for &prev_idx in &previous {
                if !accepted_slots.contains(&prev_idx) && core.owners[prev_idx].take().is_some() {
                    stale_clear.push(prev_idx);
                }
            }
            for &slot_idx in &accepted_slots {
                core.owners[slot_idx] = Some(op_gen);
            }
            if accepted_slots.is_empty() {
                core.active_gen = None;
                core.deadline = None;
                core.events.push_back(ClipboardEvent::CopyFailed {
                    token: CopyToken(op_gen),
                    error: ClipboardError,
                });
            } else {
                core.active_gen = Some(op_gen);
                core.deadline = Some(started_at + AUTO_CLEAR_AFTER);
                core.events
                    .push_back(ClipboardEvent::Copied(CopyToken(op_gen)));
            }
            Some((accepted_slots, stale_clear))
        }
    };

    let keep_slots = if let Some((accepted, stale)) = outcome {
        for idx in stale {
            spawn_clear_slot(&shared, idx);
        }
        accepted
    } else {
        Vec::new()
    };

    for (candidate_idx, decision) in decisions.into_iter().enumerate() {
        if let Some(decision) = decision {
            let keep = succeeded[candidate_idx] && keep_slots.contains(&candidates[candidate_idx]);
            let _ = decision.send(keep);
        }
    }
}

fn read_first_available(shared: &Shared) -> Result<Zeroizing<String>, ClipboardReadError> {
    for slot in &shared.slots {
        if !slot.backend.can_read() {
            continue;
        }
        let _read = slot.op_lock.read().unwrap_or_else(|e| e.into_inner());
        if let Ok(text) = slot.backend.read() {
            return Ok(Zeroizing::new(text));
        }
    }
    Err(ClipboardReadError)
}

pub struct ClipboardService {
    shared: Arc<Shared>,
}

impl ClipboardService {
    pub fn new(backends: Vec<Arc<dyn ClipboardBackend>>, clock: Box<dyn Clock>) -> Self {
        let slots = backends
            .into_iter()
            .map(|backend| {
                Arc::new(Slot {
                    backend,
                    op_lock: RwLock::new(()),
                })
            })
            .collect::<Vec<_>>();
        let owners = vec![None; slots.len()];
        Self {
            shared: Arc::new(Shared {
                clock,
                timeout: DEFAULT_OPERATION_TIMEOUT,
                slots,
                core: Mutex::new(Core {
                    next_gen: 0,
                    next_paste: 0,
                    current_gen: 0,
                    active_gen: None,
                    deadline: None,
                    owners,
                    events: VecDeque::new(),
                }),
                pending_ops: Mutex::new(0),
                idle_cv: Condvar::new(),
            }),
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
        if let Some(shared) = Arc::get_mut(&mut self.shared) {
            shared.timeout = timeout;
        }
        self
    }

    pub fn copy(&self, text: &str) -> CopyToken {
        let (op_gen, started_at, candidates, previous) = {
            let mut core = lock_core(&self.shared);
            core.next_gen += 1;
            let op_gen = core.next_gen;
            core.current_gen = op_gen;
            core.active_gen = None;
            core.deadline = None;
            let previous = core
                .owners
                .iter()
                .enumerate()
                .filter(|(_, owner)| owner.is_some())
                .map(|(idx, _)| idx)
                .collect();
            let started_at = self.shared.clock.now();
            let candidates = self
                .shared
                .slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.backend.can_write())
                .map(|(idx, _)| idx)
                .collect();
            (op_gen, started_at, candidates, previous)
        };
        let worker_shared = self.shared.clone();
        let owned_text = Zeroizing::new(text.to_owned());
        spawn_tracked(&self.shared, move || {
            run_copy(
                worker_shared,
                op_gen,
                started_at,
                owned_text,
                candidates,
                previous,
            );
        });
        CopyToken(op_gen)
    }

    pub fn read(&self) -> Result<Zeroizing<String>, ClipboardReadError> {
        read_first_available(&self.shared)
    }

    pub fn read_async(&self) -> PasteToken {
        let token = {
            let mut core = lock_core(&self.shared);
            core.next_paste += 1;
            PasteToken(core.next_paste)
        };
        let worker_shared = self.shared.clone();
        spawn_tracked(&self.shared, move || {
            let result = read_first_available(&worker_shared);
            let mut core = lock_core(&worker_shared);
            core.events
                .push_back(ClipboardEvent::Pasted { token, result });
        });
        token
    }

    pub fn clear(&self) {
        let to_clear = {
            let mut core = lock_core(&self.shared);
            core.next_gen += 1;
            core.current_gen = core.next_gen;
            core.active_gen = None;
            core.deadline = None;
            let mut to_clear = Vec::new();
            for (idx, owner) in core.owners.iter_mut().enumerate() {
                if owner.take().is_some() {
                    to_clear.push(idx);
                }
            }
            to_clear
        };
        for idx in to_clear {
            spawn_clear_slot(&self.shared, idx);
        }
    }

    pub fn poll_event(&self) -> Option<ClipboardEvent> {
        lock_core(&self.shared).events.pop_front()
    }

    pub fn poll_events(&self) -> Vec<ClipboardEvent> {
        lock_core(&self.shared).events.drain(..).collect()
    }

    pub fn poll_expiry(&self) -> bool {
        let to_clear = {
            let mut core = lock_core(&self.shared);
            let Some(deadline) = core.deadline else {
                return false;
            };
            if self.shared.clock.now() < deadline {
                return false;
            }
            core.next_gen += 1;
            core.current_gen = core.next_gen;
            core.deadline = None;
            let active = core.active_gen.take();
            let mut to_clear = Vec::new();
            if let Some(active) = active {
                for (idx, owner) in core.owners.iter_mut().enumerate() {
                    if *owner == Some(active) {
                        *owner = None;
                        to_clear.push(idx);
                    }
                }
            }
            to_clear
        };
        for idx in to_clear {
            spawn_clear_slot(&self.shared, idx);
        }
        true
    }

    pub fn has_active_copy(&self) -> bool {
        lock_core(&self.shared).deadline.is_some()
    }

    pub fn flush(&self) {
        let timeout = self.shared.timeout + Duration::from_millis(100);
        let deadline = Instant::now() + timeout;
        let mut pending = self
            .shared
            .pending_ops
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        while *pending > 0 {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let (guard, _) = self
                .shared
                .idle_cv
                .wait_timeout(pending, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            pending = guard;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_availability_accepts_paste_only() {
        let caps = wayland_capabilities(true, false, true);
        assert!(caps.available);
        assert!(!caps.can_write);
        assert!(caps.can_read);

        let copy_only = wayland_capabilities(true, true, false);
        assert!(copy_only.available);
        assert!(copy_only.can_write);
        assert!(!copy_only.can_read);

        let neither = wayland_capabilities(true, false, false);
        assert!(!neither.available);

        let no_display = wayland_capabilities(false, true, true);
        assert!(!no_display.available);
        assert!(!no_display.can_write);
        assert!(!no_display.can_read);
    }
}
