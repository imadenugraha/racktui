use std::io::{self, Write};
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use racktui::app::{App, MainState, Mode, TerminalTab, Unlocked};
use racktui::clipboard::{
    AUTO_CLEAR_AFTER, ClipboardBackend, ClipboardError, ClipboardEvent, ClipboardService, Clock,
    CopyToken, Osc52Backend, PasteToken, SystemClock,
};
use racktui::crypto::create_vault;
use racktui::model::{Host, SshKeyRecord, VaultData};
use racktui::storage::{Config, Paths};
use tokio::sync::mpsc;

#[derive(Clone)]
struct FakeClock {
    base: Instant,
    elapsed: Arc<Mutex<Duration>>,
}

impl FakeClock {
    fn new() -> Self {
        Self {
            base: Instant::now(),
            elapsed: Arc::new(Mutex::new(Duration::ZERO)),
        }
    }

    fn advance(&self, by: Duration) {
        let mut elapsed = self.elapsed.lock().unwrap();
        *elapsed += by;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.base + *self.elapsed.lock().unwrap()
    }
}

#[derive(Default)]
struct Gate {
    entered: AtomicUsize,
    released: Mutex<bool>,
    cv: Condvar,
}

impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn wait(&self) {
        self.entered.fetch_add(1, Ordering::SeqCst);
        let mut released = self.released.lock().unwrap();
        while !*released {
            released = self.cv.wait(released).unwrap();
        }
    }

    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.cv.notify_all();
    }
}

struct FakeBackend {
    available: AtomicBool,
    fail_write: AtomicBool,
    write_gate: Mutex<Option<Arc<Gate>>>,
    read_gate: Mutex<Option<Arc<Gate>>>,
    clear_gate: Mutex<Option<Arc<Gate>>>,
    writes_started: AtomicUsize,
    reads_started: AtomicUsize,
    content: Mutex<Option<String>>,
    writes: Mutex<Vec<String>>,
    clears: AtomicUsize,
}

impl FakeBackend {
    fn available() -> Arc<Self> {
        Arc::new(Self {
            available: AtomicBool::new(true),
            fail_write: AtomicBool::new(false),
            write_gate: Mutex::new(None),
            read_gate: Mutex::new(None),
            clear_gate: Mutex::new(None),
            writes_started: AtomicUsize::new(0),
            reads_started: AtomicUsize::new(0),
            content: Mutex::new(None),
            writes: Mutex::new(Vec::new()),
            clears: AtomicUsize::new(0),
        })
    }

    fn unavailable() -> Arc<Self> {
        let backend = Self::available();
        backend.available.store(false, Ordering::SeqCst);
        backend
    }

    fn writes(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }

    fn clear_count(&self) -> usize {
        self.clears.load(Ordering::SeqCst)
    }

    fn set_available(&self, available: bool) {
        self.available.store(available, Ordering::SeqCst);
    }

    fn set_fail_write(&self, fail: bool) {
        self.fail_write.store(fail, Ordering::SeqCst);
    }

    fn block_writes(&self) -> Arc<Gate> {
        let gate = Gate::new();
        *self.write_gate.lock().unwrap() = Some(gate.clone());
        gate
    }

    fn block_reads(&self) -> Arc<Gate> {
        let gate = Gate::new();
        *self.read_gate.lock().unwrap() = Some(gate.clone());
        gate
    }

    fn block_clears(&self) -> Arc<Gate> {
        let gate = Gate::new();
        *self.clear_gate.lock().unwrap() = Some(gate.clone());
        gate
    }

    fn wait_write_started(&self) -> bool {
        wait_until(|| self.writes_started.load(Ordering::SeqCst) > 0)
    }

    fn wait_read_started(&self) -> bool {
        wait_until(|| self.reads_started.load(Ordering::SeqCst) > 0)
    }

    fn content(&self) -> Option<String> {
        self.content.lock().unwrap().clone()
    }
}

impl ClipboardBackend for FakeBackend {
    fn is_available(&self) -> bool {
        self.available.load(Ordering::SeqCst)
    }

    fn write(&self, text: &str) -> Result<(), String> {
        self.writes_started.fetch_add(1, Ordering::SeqCst);
        let gate = self.write_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.wait();
        }
        if self.fail_write.load(Ordering::SeqCst) {
            return Err("write failed".into());
        }
        self.writes.lock().unwrap().push(text.to_owned());
        *self.content.lock().unwrap() = Some(text.to_owned());
        Ok(())
    }

    fn read(&self) -> Result<String, String> {
        self.reads_started.fetch_add(1, Ordering::SeqCst);
        let gate = self.read_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.wait();
        }
        self.content
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "clipboard empty".to_string())
    }

    fn clear(&self) -> Result<(), String> {
        let gate = self.clear_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.wait();
        }
        self.clears.fetch_add(1, Ordering::SeqCst);
        *self.content.lock().unwrap() = None;
        Ok(())
    }
}

fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn backend(backend: &Arc<FakeBackend>) -> Arc<dyn ClipboardBackend> {
    backend.clone()
}

fn make_service(backends: Vec<Arc<dyn ClipboardBackend>>, clock: &FakeClock) -> ClipboardService {
    ClipboardService::new(backends, Box::new(clock.clone()))
}

fn wait_for_event(service: &ClipboardService, token: CopyToken) -> ClipboardEvent {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        while let Some(event) = service.poll_event() {
            match &event {
                ClipboardEvent::Copied(id) | ClipboardEvent::CopyFailed { token: id, .. }
                    if *id == token =>
                {
                    return event;
                }
                _ => {}
            }
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for clipboard event for {token:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_for_paste_event(service: &ClipboardService, token: PasteToken) -> ClipboardEvent {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        while let Some(event) = service.poll_event() {
            if let ClipboardEvent::Pasted { token: id, .. } = &event
                && *id == token
            {
                return event;
            }
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for paste event for {token:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn copy_succeeds(service: &ClipboardService, text: &str) -> CopyToken {
    let token = service.copy(text);
    match wait_for_event(service, token) {
        ClipboardEvent::Copied(id) => {
            assert_eq!(id, token);
            token
        }
        other => panic!("expected copy success, got {other:?}"),
    }
}

fn copy_fails(service: &ClipboardService, text: &str) -> ClipboardError {
    let token = service.copy(text);
    match wait_for_event(service, token) {
        ClipboardEvent::CopyFailed { token: id, error } => {
            assert_eq!(id, token);
            error
        }
        other => panic!("expected copy failure, got {other:?}"),
    }
}

fn wait_cleared(backends: &[&FakeBackend], expected: usize) -> bool {
    wait_until(|| backends.iter().all(|b| b.clear_count() >= expected))
}

#[test]
fn clipboard_read_returns_first_available_backend_content() {
    let clock = FakeClock::new();
    let empty = FakeBackend::available();
    let filled = FakeBackend::available();
    *filled.content.lock().unwrap() = Some("pasted-secret".into());
    let service = make_service(vec![backend(&empty), backend(&filled)], &clock);
    assert_eq!(service.read().unwrap(), "pasted-secret");

    let none = make_service(vec![backend(&empty)], &clock);
    assert!(none.read().is_err());
}

#[test]
fn pasted_event_debug_redacts_payload() {
    let clock = FakeClock::new();
    let fake = FakeBackend::available();
    *fake.content.lock().unwrap() = Some("pasted-secret-789".into());
    let service = make_service(vec![backend(&fake)], &clock);
    let token = service.read_async();
    match wait_for_paste_event(&service, token) {
        ClipboardEvent::Pasted { result, .. } => {
            assert_eq!(result.unwrap(), "pasted-secret-789");
        }
        other => panic!("expected pasted event, got {other:?}"),
    }
    let event = ClipboardEvent::Pasted {
        token,
        result: Ok("pasted-secret-789".into()),
    };
    let debug = format!("{event:?}");
    assert!(debug.contains("redacted"));
    assert!(!debug.contains("pasted-secret-789"));
}

#[test]
fn clipboard_read_async_returns_first_available_backend_content() {
    let clock = FakeClock::new();
    let empty = FakeBackend::available();
    let filled = FakeBackend::available();
    *filled.content.lock().unwrap() = Some("pasted-secret".into());
    let service = make_service(vec![backend(&empty), backend(&filled)], &clock);
    let token = service.read_async();
    match wait_for_paste_event(&service, token) {
        ClipboardEvent::Pasted { token: id, result } => {
            assert_eq!(id, token);
            assert_eq!(result.unwrap(), "pasted-secret");
        }
        other => panic!("expected paste result, got {other:?}"),
    }

    let none = make_service(vec![backend(&empty)], &clock);
    let token = none.read_async();
    match wait_for_paste_event(&none, token) {
        ClipboardEvent::Pasted { token: id, result } => {
            assert_eq!(id, token);
            assert!(result.is_err());
        }
        other => panic!("expected paste failure, got {other:?}"),
    }
}

#[test]
fn clipboard_read_async_does_not_block_caller_and_flush_waits() {
    let clock = FakeClock::new();
    let backend_a = FakeBackend::available();
    *backend_a.content.lock().unwrap() = Some("pasted-secret".into());
    let gate = backend_a.block_reads();
    let service = ClipboardService::new(vec![backend(&backend_a)], Box::new(clock.clone()))
        .with_timeout(Duration::from_millis(500));

    let started = Instant::now();
    let token = service.read_async();
    assert!(started.elapsed() < Duration::from_millis(250));
    assert!(backend_a.wait_read_started());

    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        gate.release();
    });
    service.flush();
    release.join().unwrap();

    let event = service.poll_event().expect("pasted event after flush");
    match event {
        ClipboardEvent::Pasted { token: id, result } => {
            assert_eq!(id, token);
            assert_eq!(result.unwrap(), "pasted-secret");
        }
        other => panic!("expected paste result, got {other:?}"),
    }
}

#[test]
fn copy_writes_every_available_backend_and_arms_120s_deadline() {
    let clock = FakeClock::new();
    let wayland = FakeBackend::available();
    let x11 = FakeBackend::available();
    let osc52 = FakeBackend::available();
    let missing = FakeBackend::unavailable();
    let service = make_service(
        vec![
            backend(&wayland),
            backend(&x11),
            backend(&osc52),
            backend(&missing),
        ],
        &clock,
    );

    copy_succeeds(&service, "s3cret-payload");

    assert_eq!(AUTO_CLEAR_AFTER, Duration::from_secs(120));
    for b in [&wayland, &x11, &osc52] {
        assert_eq!(b.writes(), vec!["s3cret-payload".to_string()]);
    }
    assert!(missing.writes().is_empty());
    assert!(service.has_active_copy());
}

#[test]
fn content_stays_until_120s_then_clears_at_exactly_120s() {
    let clock = FakeClock::new();
    let wayland = FakeBackend::available();
    let osc52 = FakeBackend::available();
    let service = make_service(vec![backend(&wayland), backend(&osc52)], &clock);

    copy_succeeds(&service, "s3cret-payload");

    clock.advance(Duration::from_secs(119));
    assert!(!service.poll_expiry());
    assert_eq!(wayland.clear_count(), 0);
    assert_eq!(osc52.clear_count(), 0);
    assert!(service.has_active_copy());

    clock.advance(Duration::from_secs(1));
    assert!(service.poll_expiry());
    assert!(wait_cleared(&[&wayland, &osc52], 1));
    assert!(!service.has_active_copy());

    assert!(!service.poll_expiry());
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(wayland.clear_count(), 1);
    assert_eq!(osc52.clear_count(), 1);
}

#[test]
fn repeated_copy_updates_backends_clears_stale_ones_and_resets_deadline() {
    let clock = FakeClock::new();
    let wayland = FakeBackend::available();
    let osc52 = FakeBackend::available();
    let service = make_service(vec![backend(&wayland), backend(&osc52)], &clock);

    copy_succeeds(&service, "first-secret");
    clock.advance(Duration::from_secs(100));

    wayland.set_available(false);
    copy_succeeds(&service, "second-secret");

    assert_eq!(wayland.writes(), vec!["first-secret".to_string()]);
    assert_eq!(
        osc52.writes(),
        vec!["first-secret".to_string(), "second-secret".to_string()]
    );
    assert!(wait_until(|| wayland.clear_count() == 1));
    assert_eq!(osc52.clear_count(), 0);

    clock.advance(Duration::from_secs(119));
    assert!(!service.poll_expiry());
    assert_eq!(osc52.clear_count(), 0);

    clock.advance(Duration::from_secs(1));
    assert!(service.poll_expiry());
    assert!(wait_cleared(&[&wayland, &osc52], 1));
}

#[test]
fn hung_or_failing_backends_time_out_without_blocking_caller_or_arming_deadline() {
    let clock = FakeClock::new();
    let hung = FakeBackend::available();
    let gate = hung.block_writes();
    let failing = FakeBackend::available();
    failing.set_fail_write(true);
    let service = ClipboardService::new(
        vec![backend(&hung), backend(&failing)],
        Box::new(clock.clone()),
    )
    .with_timeout(Duration::from_millis(40));

    let started = Instant::now();
    let token = service.copy("hung-secret");
    assert!(started.elapsed() < Duration::from_millis(100));
    let event = wait_for_event(&service, token);
    assert!(matches!(event, ClipboardEvent::CopyFailed { .. }));
    assert!(!service.has_active_copy());
    assert!(hung.writes().is_empty());
    assert_eq!(hung.content(), None);

    // A timed-out write that completes later must clear itself, never linger.
    gate.release();
    assert!(wait_until(|| hung.clear_count() >= 1));
    assert_eq!(hung.writes(), vec!["hung-secret".to_string()]);
    assert_eq!(hung.content(), None);
    let cleanup_clears = hung.clear_count();

    clock.advance(Duration::from_secs(120));
    assert!(!service.poll_expiry());
    assert_eq!(hung.clear_count(), cleanup_clears);
    assert_eq!(failing.clear_count(), 0);
    assert_eq!(failing.content(), None);
}

#[test]
fn hung_backend_does_not_prevent_other_backend_from_accepting_copy() {
    let clock = FakeClock::new();
    let hung = FakeBackend::available();
    let gate = hung.block_writes();
    let good = FakeBackend::available();
    let service = ClipboardService::new(
        vec![backend(&hung), backend(&good)],
        Box::new(clock.clone()),
    )
    .with_timeout(Duration::from_millis(40));

    let started = Instant::now();
    let token = service.copy("secret");
    assert!(started.elapsed() < Duration::from_millis(100));
    let event = wait_for_event(&service, token);
    assert!(matches!(event, ClipboardEvent::Copied(_)));
    assert_eq!(good.writes(), vec!["secret".to_string()]);
    assert_eq!(good.content(), Some("secret".to_string()));
    assert!(hung.writes().is_empty());
    assert_eq!(hung.clear_count(), 0);

    gate.release();
    assert!(wait_until(|| hung.clear_count() >= 1));
    assert_eq!(hung.writes(), vec!["secret".to_string()]);
    assert_eq!(hung.content(), None);
    let hung_clears = hung.clear_count();
    assert_eq!(good.content(), Some("secret".to_string()));

    clock.advance(Duration::from_secs(120));
    assert!(service.poll_expiry());
    assert!(wait_until(|| good.clear_count() == 1));
    assert_eq!(good.content(), None);
    assert_eq!(hung.clear_count(), hung_clears);
}

#[test]
fn copy_with_no_backends_fails_without_deadline_or_crash() {
    let system = ClipboardService::system();
    assert!(!system.has_active_copy());

    let service = ClipboardService::new(Vec::new(), Box::new(SystemClock::new()));
    let token = service.copy("headless-secret");
    match wait_for_event(&service, token) {
        ClipboardEvent::CopyFailed { error, .. } => {
            let text = error.to_string();
            assert!(text.contains("failed"));
            assert!(!text.contains("headless-secret"));
        }
        other => panic!("expected failure with no backends, got {other:?}"),
    }
    assert!(!service.has_active_copy());
    assert!(!service.poll_expiry());
}

#[test]
fn osc52_writes_valid_base64_escape_and_empty_clear_escape() {
    let clock = FakeClock::new();
    let output = Arc::new(Mutex::new(Vec::new()));
    let osc52 = Arc::new(Osc52Backend::new(CaptureWriter(output.clone())));
    let service = make_service(vec![osc52], &clock);

    copy_succeeds(&service, "hello");
    assert_eq!(
        String::from_utf8_lossy(&output.lock().unwrap()),
        "\x1b]52;c;aGVsbG8=\x07"
    );

    output.lock().unwrap().clear();
    clock.advance(Duration::from_secs(120));
    assert!(service.poll_expiry());
    assert!(wait_until(|| { !output.lock().unwrap().is_empty() }));
    assert_eq!(
        String::from_utf8_lossy(&output.lock().unwrap()),
        "\x1b]52;c;\x07"
    );
}

#[test]
fn fallback_combinations_cover_native_and_osc52() {
    let clock = FakeClock::new();
    let native = FakeBackend::unavailable();
    let osc52 = FakeBackend::available();
    let service = make_service(vec![backend(&native), backend(&osc52)], &clock);
    copy_succeeds(&service, "via-osc52");
    assert!(native.writes().is_empty());
    assert_eq!(osc52.writes(), vec!["via-osc52".to_string()]);
    clock.advance(Duration::from_secs(120));
    assert!(service.poll_expiry());
    assert!(wait_cleared(&[&osc52], 1));
    assert_eq!(native.clear_count(), 0);

    let clock = FakeClock::new();
    let native = FakeBackend::available();
    let osc52 = FakeBackend::unavailable();
    let service = make_service(vec![backend(&native), backend(&osc52)], &clock);
    copy_succeeds(&service, "via-native");
    assert_eq!(native.writes(), vec!["via-native".to_string()]);
    assert!(osc52.writes().is_empty());
    clock.advance(Duration::from_secs(120));
    assert!(service.poll_expiry());
    assert!(wait_cleared(&[&native], 1));
    assert_eq!(osc52.clear_count(), 0);
}

#[test]
fn all_backends_failing_returns_error_and_arms_no_deadline() {
    let clock = FakeClock::new();
    let native = FakeBackend::available();
    native.set_fail_write(true);
    let osc52 = FakeBackend::available();
    osc52.set_fail_write(true);
    let service = make_service(vec![backend(&native), backend(&osc52)], &clock);

    let err = copy_fails(&service, "top-secret-value");
    assert!(!service.has_active_copy());
    let text = err.to_string();
    assert!(!text.contains("top-secret-value"));
    assert!(!format!("{err:?}").contains("top-secret-value"));
    assert!(text.contains("failed"));

    clock.advance(Duration::from_secs(120));
    assert!(!service.poll_expiry());
    assert_eq!(native.clear_count(), 0);
    assert_eq!(osc52.clear_count(), 0);
}

#[test]
fn clear_targets_only_backends_that_accepted_and_is_idempotent() {
    let clock = FakeClock::new();
    let native = FakeBackend::available();
    let osc52 = FakeBackend::available();
    osc52.set_fail_write(true);
    let service = make_service(vec![backend(&native), backend(&osc52)], &clock);

    service.clear();
    service.flush();
    assert_eq!(native.clear_count(), 0);
    assert_eq!(osc52.clear_count(), 0);

    copy_succeeds(&service, "mixed-secret");
    assert_eq!(native.clear_count(), 0);
    assert_eq!(osc52.clear_count(), 0);

    service.clear();
    assert!(wait_until(|| native.clear_count() == 1));
    assert!(!service.has_active_copy());
    assert_eq!(osc52.clear_count(), 0);

    service.clear();
    service.flush();
    assert_eq!(native.clear_count(), 1);
    assert_eq!(osc52.clear_count(), 0);

    clock.advance(Duration::from_secs(120));
    assert!(!service.poll_expiry());
    assert_eq!(native.clear_count(), 1);
}

#[test]
fn both_native_and_osc52_are_cleared_at_deadline() {
    let clock = FakeClock::new();
    let native = FakeBackend::available();
    let osc52 = FakeBackend::available();
    let service = make_service(vec![backend(&native), backend(&osc52)], &clock);

    copy_succeeds(&service, "mixed-ok");
    clock.advance(Duration::from_secs(120));
    assert!(service.poll_expiry());
    assert!(wait_cleared(&[&native, &osc52], 1));
}

#[test]
fn failed_repeated_copy_clears_old_value_and_disarms_deadline() {
    let clock = FakeClock::new();
    let backend_a = FakeBackend::available();
    let service = make_service(vec![backend(&backend_a)], &clock);
    copy_succeeds(&service, "old-secret");

    backend_a.set_fail_write(true);
    let err = copy_fails(&service, "new-secret");
    assert!(!err.to_string().contains("secret"));
    assert!(wait_until(|| backend_a.clear_count() == 1));
    assert!(!service.has_active_copy());

    clock.advance(Duration::from_secs(120));
    assert!(!service.poll_expiry());
    assert_eq!(backend_a.clear_count(), 1);
}

#[test]
fn service_events_and_errors_never_contain_payload() {
    let clock = FakeClock::new();
    let accepting = FakeBackend::available();
    let service = make_service(vec![backend(&accepting)], &clock);
    let token = service.copy("metadata-secret-123");
    let event = wait_for_event(&service, token);
    assert!(matches!(event, ClipboardEvent::Copied(_)));
    assert!(!format!("{event:?}").contains("metadata-secret-123"));

    let failing = FakeBackend::available();
    failing.set_fail_write(true);
    let service = make_service(vec![backend(&failing)], &clock);
    let token = service.copy("error-secret-456");
    let event = wait_for_event(&service, token);
    assert!(!format!("{event:?}").contains("error-secret-456"));
    match event {
        ClipboardEvent::CopyFailed { error, .. } => {
            assert!(!error.to_string().contains("error-secret-456"));
            assert!(!format!("{error:?}").contains("error-secret-456"));
        }
        other => panic!("expected failure, got {other:?}"),
    }
}

#[test]
fn deadline_starts_at_copy_request_not_backend_completion() {
    let clock = FakeClock::new();
    let backend_a = FakeBackend::available();
    let gate = backend_a.block_writes();
    let service = ClipboardService::new(vec![backend(&backend_a)], Box::new(clock.clone()))
        .with_timeout(Duration::from_millis(500));

    let token = service.copy("slow-secret");
    assert!(backend_a.wait_write_started());
    clock.advance(Duration::from_secs(30));
    gate.release();
    match wait_for_event(&service, token) {
        ClipboardEvent::Copied(_) => {}
        other => panic!("expected copy success, got {other:?}"),
    }

    clock.advance(Duration::from_secs(89));
    assert!(!service.poll_expiry());
    assert_eq!(backend_a.clear_count(), 0);

    clock.advance(Duration::from_secs(1));
    assert!(service.poll_expiry());
    assert!(wait_until(|| backend_a.clear_count() == 1));
    assert_eq!(backend_a.content(), None);
}

#[test]
fn timed_out_copy_late_write_cannot_overwrite_newer_copy() {
    let clock = FakeClock::new();
    let backend_a = FakeBackend::available();
    let gate = backend_a.block_writes();
    let service = ClipboardService::new(vec![backend(&backend_a)], Box::new(clock.clone()))
        .with_timeout(Duration::from_millis(200));

    let token_a = service.copy("secret-A");
    assert!(backend_a.wait_write_started());

    let token_b = service.copy("secret-B");
    match wait_for_event(&service, token_b) {
        ClipboardEvent::Copied(id) => assert_eq!(id, token_b),
        other => panic!("expected second copy success, got {other:?}"),
    }
    assert_eq!(backend_a.content(), Some("secret-B".to_string()));

    gate.release();
    assert!(wait_until(|| {
        let content = backend_a.content();
        content.is_none() || content.as_deref() == Some("secret-B")
    }));
    let final_content = backend_a.content();
    assert_ne!(final_content.as_deref(), Some("secret-A"));
    assert!(
        final_content.is_none() || final_content.as_deref() == Some("secret-B"),
        "late write must not overwrite newer copy: {final_content:?}"
    );
    if final_content.is_none() {
        assert!(wait_until(|| !service.has_active_copy()));
    } else {
        assert!(service.has_active_copy());
    }

    // The first copy's late completion must not emit a stale success marker.
    let mut saw_stale_copied = false;
    while let Some(event) = service.poll_event() {
        if let ClipboardEvent::Copied(id) = event
            && id == token_a
        {
            saw_stale_copied = true;
        }
    }
    assert!(!saw_stale_copied);

    clock.advance(Duration::from_secs(120));
    let cleared = service.poll_expiry();
    if final_content.is_none() {
        assert!(!cleared);
        assert!(!service.has_active_copy());
    } else {
        assert!(cleared);
        assert!(wait_until(|| backend_a.content().is_none()));
    }
}

struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

impl Write for CaptureWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

const HOST_SECRET: &str = "host-password-secret";
const PUBLIC_SECRET: &str = "public-key-secret";
const PRIVATE_SECRET: &str = "private-key-secret";

struct AppHarness {
    base: PathBuf,
    app: App,
    clock: FakeClock,
    native: Arc<FakeBackend>,
    osc52: Arc<FakeBackend>,
    _rx: mpsc::UnboundedReceiver<racktui::ui_events::AppEvent>,
}

impl AppHarness {
    fn new() -> Self {
        Self::with_timeout(Duration::from_millis(500))
    }

    fn with_timeout(timeout: Duration) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "racktui-clipboard-test-{}-{}",
            std::process::id(),
            nanos
        ));
        let paths = Paths {
            config_dir: base.join("config"),
            data_dir: base.join("data"),
        };
        paths.ensure_dirs().unwrap();

        let clock = FakeClock::new();
        let native = FakeBackend::available();
        let osc52 = FakeBackend::available();
        let service =
            make_service(vec![backend(&native), backend(&osc52)], &clock).with_timeout(timeout);
        let config = Config {
            auto_lock_secs: 0,
            ..Config::default()
        };
        let (tx, rx) = mpsc::unbounded_channel();
        let mut app = App::with_clipboard(paths, config, tx, service);

        let mut data = VaultData::default();
        let mut host = Host::new("host-one".into());
        host.password = Some(HOST_SECRET.into());
        data.hosts.push(host);
        data.keys.push(SshKeyRecord {
            id: "key-1".into(),
            name: "key-one".into(),
            algorithm: "ed25519".into(),
            private_key: PRIVATE_SECRET.into(),
            public_key: PUBLIC_SECRET.into(),
            passphrase: None,
        });
        let (envelope, key, _codes) = create_vault(&data, "correct horse battery").unwrap();
        let bytes = envelope.to_bytes().unwrap();
        std::fs::write(app.paths.vault(), bytes).unwrap();
        app.enter_main(Unlocked {
            envelope,
            key,
            data,
            status: None,
        });

        Self {
            base,
            app,
            clock,
            native,
            osc52,
            _rx: rx,
        }
    }

    fn press(&mut self, code: KeyCode) {
        self.app
            .handle_input(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    fn press_ctrl(&mut self, code: KeyCode) {
        self.app
            .handle_input(Event::Key(KeyEvent::new(code, KeyModifiers::CONTROL)));
    }

    fn main_state(&self) -> &MainState {
        match &self.app.mode {
            Mode::Main(main) => main,
            _ => panic!("expected main mode"),
        }
    }

    fn status(&self) -> String {
        match &self.app.mode {
            Mode::Main(main) => main.status.clone(),
            _ => String::new(),
        }
    }

    fn pump_until(&mut self, mut condition: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            self.app.on_tick();
            if condition(self) {
                return;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for app state; status: {:?}, status_error: {:?}",
                    self.status(),
                    match &self.app.mode {
                        Mode::Main(main) => Some(main.status_error),
                        _ => None,
                    }
                );
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn pump_copy_success(&mut self, terms: &[&str], secret: &str) -> String {
        self.pump_until(|h| {
            let status = h.status();
            !h.main_state().status_error
                && terms.iter().all(|term| status.contains(term))
                && status.contains("copied")
                && status.contains("2 minutes")
                && !status.contains(secret)
        });
        self.status()
    }

    fn last_write(&self, backend: &FakeBackend) -> String {
        backend.writes().last().cloned().unwrap_or_default()
    }
}

impl Drop for AppHarness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn host_and_key_copy_shortcuts_use_clipboard_service_with_non_secret_status() {
    let mut h = AppHarness::new();

    h.press(KeyCode::Char('y'));
    let status = h.pump_copy_success(&["Host password"], HOST_SECRET);
    assert!(!status.contains(HOST_SECRET));
    assert_eq!(h.last_write(&h.native), HOST_SECRET);
    assert_eq!(h.last_write(&h.osc52), HOST_SECRET);

    h.press(KeyCode::Char('2'));
    h.press(KeyCode::Char('c'));
    let status = h.pump_copy_success(&["Key public"], PUBLIC_SECRET);
    assert!(!status.contains(PUBLIC_SECRET));
    assert_eq!(h.last_write(&h.native), PUBLIC_SECRET);
    assert_eq!(h.last_write(&h.osc52), PUBLIC_SECRET);

    h.press(KeyCode::Char('y'));
    let status = h.pump_copy_success(&["Key private"], PRIVATE_SECRET);
    assert!(!status.contains(PRIVATE_SECRET));
    assert_eq!(h.last_write(&h.native), PRIVATE_SECRET);
    assert_eq!(h.last_write(&h.osc52), PRIVATE_SECRET);
}

#[test]
fn app_tick_auto_clears_at_120s_across_module_switch_even_with_auto_lock_disabled() {
    let mut h = AppHarness::new();
    h.press(KeyCode::Char('y'));
    h.pump_copy_success(&["Host password"], HOST_SECRET);
    h.press(KeyCode::Char('2'));

    h.clock.advance(Duration::from_secs(119));
    h.app.on_tick();
    assert_eq!(h.native.clear_count(), 0);
    assert_eq!(h.osc52.clear_count(), 0);
    assert!(!h.status().contains("cleared"));

    h.clock.advance(Duration::from_secs(1));
    h.pump_until(|h| {
        h.native.clear_count() == 1 && h.osc52.clear_count() == 1 && h.status().contains("cleared")
    });
    let status = h.status();
    assert!(!status.contains(HOST_SECRET));
    assert!(matches!(h.app.mode, Mode::Main(_)));
}

#[test]
fn clipboard_lifecycle_survives_terminal_tab_focus_and_module_changes_while_unlocked() {
    let mut h = AppHarness::new();
    h.press(KeyCode::Char('y'));
    h.pump_copy_success(&["Host password"], HOST_SECRET);

    let parser = vt100::Parser::new(
        NonZeroU16::new(24).unwrap(),
        NonZeroU16::new(80).unwrap(),
        100,
    );
    if let Mode::Main(main) = &mut h.app.mode {
        main.tabs.push(TerminalTab {
            id: 1,
            title: "tab".into(),
            cmd_tx: None,
            parser,
            status: String::new(),
            error: None,
            closed: false,
        });
        main.active_tab = Some(0);
        main.terminal_focus = true;
    }

    h.clock.advance(Duration::from_secs(30));
    h.app.on_tick();
    assert_eq!(h.native.clear_count(), 0);

    h.press_ctrl(KeyCode::Char('b'));
    h.press(KeyCode::Char('u'));
    assert!(!h.main_state().terminal_focus);
    h.press(KeyCode::Char('2'));
    assert_eq!(h.main_state().module, 1);

    h.press_ctrl(KeyCode::Char('b'));
    h.press(KeyCode::Char('q'));
    assert!(h.main_state().tabs.is_empty());
    assert_eq!(h.main_state().active_tab, None);

    h.clock.advance(Duration::from_secs(89));
    h.app.on_tick();
    assert_eq!(h.native.clear_count(), 0);
    assert_eq!(h.osc52.clear_count(), 0);

    h.clock.advance(Duration::from_secs(1));
    h.pump_until(|h| {
        h.native.clear_count() == 1 && h.osc52.clear_count() == 1 && h.status().contains("cleared")
    });
    assert!(matches!(h.app.mode, Mode::Main(_)));
}

#[test]
fn copy_failure_shows_non_secret_error_and_arms_no_deadline() {
    let mut h = AppHarness::new();
    h.native.set_fail_write(true);
    h.osc52.set_fail_write(true);

    h.press(KeyCode::Char('y'));
    h.pump_until(|h| {
        h.main_state().status_error
            && h.status().contains("failed")
            && !h.status().contains(HOST_SECRET)
    });
    assert!(!h.status().contains(HOST_SECRET));

    h.clock.advance(Duration::from_secs(120));
    h.app.on_tick();
    h.app.on_tick();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(h.native.clear_count(), 0);
    assert_eq!(h.osc52.clear_count(), 0);
    assert_eq!(h.native.content(), None);
    assert_eq!(h.osc52.content(), None);
}

#[test]
fn hanging_copy_does_not_block_key_handler() {
    let mut h = AppHarness::with_timeout(Duration::from_millis(800));
    let native_gate = h.native.block_writes();
    let osc_gate = h.osc52.block_writes();

    let started = Instant::now();
    h.press(KeyCode::Char('y'));
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(250),
        "key handler blocked for {elapsed:?}"
    );
    let status = h.status();
    assert!(status.contains("Host password"));
    assert!(!status.contains(HOST_SECRET));

    native_gate.release();
    osc_gate.release();
    h.pump_copy_success(&["Host password"], HOST_SECRET);
    assert_eq!(h.last_write(&h.native), HOST_SECRET);
    assert_eq!(h.last_write(&h.osc52), HOST_SECRET);
}

#[test]
fn hanging_clear_does_not_block_tick_lock_or_quit() {
    // Expiry tick remains responsive while backends hang on clear.
    let mut h = AppHarness::with_timeout(Duration::from_millis(800));
    h.press(KeyCode::Char('y'));
    h.pump_copy_success(&["Host password"], HOST_SECRET);
    let native_clear = h.native.block_clears();
    let osc_clear = h.osc52.block_clears();
    h.clock.advance(Duration::from_secs(120));
    let started = Instant::now();
    h.app.on_tick();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(250),
        "tick blocked for {elapsed:?}"
    );
    assert!(h.status().contains("cleared"));
    native_clear.release();
    osc_clear.release();
    assert!(wait_until(|| {
        h.native.clear_count() == 1 && h.osc52.clear_count() == 1
    }));

    // Lock remains responsive while backends hang on clear.
    let mut h = AppHarness::with_timeout(Duration::from_millis(800));
    h.press(KeyCode::Char('y'));
    h.pump_copy_success(&["Host password"], HOST_SECRET);
    let native_clear = h.native.block_clears();
    let osc_clear = h.osc52.block_clears();
    let started = Instant::now();
    h.press_ctrl(KeyCode::Char('l'));
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(250),
        "lock blocked for {elapsed:?}"
    );
    assert!(matches!(h.app.mode, Mode::Lock(_)));
    native_clear.release();
    osc_clear.release();
    assert!(wait_until(|| {
        h.native.clear_count() == 1 && h.osc52.clear_count() == 1
    }));

    // Quit remains responsive while backends hang on clear; shutdown flushes it.
    let mut h = AppHarness::with_timeout(Duration::from_millis(800));
    h.press(KeyCode::Char('y'));
    h.pump_copy_success(&["Host password"], HOST_SECRET);
    let native_clear = h.native.block_clears();
    let osc_clear = h.osc52.block_clears();
    let started = Instant::now();
    h.press(KeyCode::Char('q'));
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(250),
        "quit blocked for {elapsed:?}"
    );
    assert!(h.app.should_quit);
    native_clear.release();
    osc_clear.release();
    h.app.shutdown();
    assert_eq!(h.native.clear_count(), 1);
    assert_eq!(h.osc52.clear_count(), 1);
}

#[test]
fn lock_clears_clipboard_immediately_and_cancels_pending_deadline() {
    let mut h = AppHarness::new();
    h.press(KeyCode::Char('y'));
    h.pump_copy_success(&["Host password"], HOST_SECRET);
    h.clock.advance(Duration::from_secs(30));

    h.press_ctrl(KeyCode::Char('l'));
    assert!(matches!(h.app.mode, Mode::Lock(_)));
    assert!(wait_until(|| {
        h.native.clear_count() == 1 && h.osc52.clear_count() == 1
    }));

    h.clock.advance(Duration::from_secs(120));
    h.app.on_tick();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(h.native.clear_count(), 1);
    assert_eq!(h.osc52.clear_count(), 1);
}

#[test]
fn quit_clears_clipboard_immediately_and_cancels_pending_deadline() {
    let mut h = AppHarness::new();
    h.press(KeyCode::Char('2'));
    h.press(KeyCode::Char('y'));
    h.pump_copy_success(&["Key private"], PRIVATE_SECRET);
    h.clock.advance(Duration::from_secs(30));

    h.press(KeyCode::Char('q'));
    assert!(h.app.should_quit);
    assert!(wait_until(|| {
        h.native.clear_count() == 1 && h.osc52.clear_count() == 1
    }));
    h.app.shutdown();
    assert_eq!(h.native.clear_count(), 1);
    assert_eq!(h.osc52.clear_count(), 1);

    h.clock.advance(Duration::from_secs(120));
    h.app.on_tick();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(h.native.clear_count(), 1);
    assert_eq!(h.osc52.clear_count(), 1);
}
