use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use racktui::app::{
    ActiveTransfer, App, CodesOverlay, CodesUi, LockUi, MainState, Mode, Overlay, TerminalTab,
    Unlocked,
};
use racktui::clipboard::{ClipboardBackend, ClipboardService, SystemClock};
use racktui::crypto::create_vault;
use racktui::forms::{ClickAction, PendingTransfer, UiCommand};
use racktui::model::VaultData;
use racktui::storage::{Config, Paths};
use racktui::ui_events::{AppEvent, FileEntry};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tokio::sync::mpsc;

#[derive(Default)]
struct FakeClipboard {
    content: Mutex<Option<String>>,
    writes: Mutex<Vec<String>>,
    fail_read: AtomicBool,
}

impl FakeClipboard {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn writes(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }
}

impl ClipboardBackend for FakeClipboard {
    fn is_available(&self) -> bool {
        true
    }

    fn write(&self, text: &str) -> Result<(), String> {
        self.writes.lock().unwrap().push(text.to_string());
        *self.content.lock().unwrap() = Some(text.to_string());
        Ok(())
    }

    fn read(&self) -> Result<String, String> {
        if self.fail_read.load(Ordering::Relaxed) {
            return Err("clipboard unavailable".to_string());
        }
        self.content
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "empty".to_string())
    }

    fn clear(&self) -> Result<(), String> {
        *self.content.lock().unwrap() = None;
        Ok(())
    }
}

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "racktui-ui-redesign-{}-{}-{name}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(path.join("config")).unwrap();
        std::fs::create_dir_all(path.join("data")).unwrap();
        Self { path }
    }

    fn paths(&self) -> Paths {
        Paths {
            config_dir: self.path.join("config"),
            data_dir: self.path.join("data"),
        }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn make_app(dir: &TestDir, clipboard: &Arc<FakeClipboard>) -> App {
    let service = ClipboardService::new(vec![clipboard.clone()], Box::new(SystemClock::new()))
        .with_timeout(Duration::from_millis(200));
    let (tx, _rx) = mpsc::unbounded_channel();
    App::with_clipboard(
        dir.paths(),
        Config {
            auto_lock_secs: 0,
            ..Config::default()
        },
        tx,
        service,
    )
}

fn unlocked_data() -> (Unlocked, Vec<String>) {
    let data = VaultData::default();
    let (envelope, key, codes) = create_vault(&data, "correct horse battery").unwrap();
    (
        Unlocked {
            envelope,
            key,
            data,
            status: None,
        },
        codes,
    )
}

fn main_mode(app: &mut App, unlocked: Unlocked) -> &mut MainState {
    app.mode = Mode::Main(MainState::new(unlocked, &Config::default()));
    match &mut app.mode {
        Mode::Main(main) => main,
        _ => unreachable!(),
    }
}

fn terminal_tab(id: u64, title: &str) -> TerminalTab {
    let parser = vt100::Parser::new(
        NonZeroU16::new(24).unwrap(),
        NonZeroU16::new(80).unwrap(),
        200,
    );
    TerminalTab {
        id,
        title: title.into(),
        cmd_tx: None,
        parser,
        status: String::new(),
        error: None,
        closed: false,
    }
}

fn press(app: &mut App, code: KeyCode) {
    app.handle_input(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

fn press_ctrl(app: &mut App, code: KeyCode) {
    app.handle_input(Event::Key(KeyEvent::new(code, KeyModifiers::CONTROL)));
}

fn pump(app: &mut App, mut condition: impl FnMut(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        app.on_tick();
        if condition(app) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for app tick");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn draw(app: &mut App, width: u16, height: u16) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    terminal
}

fn buffer_row(buf: &ratatui::buffer::Buffer, y: u16) -> String {
    let mut out = String::new();
    for x in 0..buf.area.width {
        out.push_str(buf.cell((x, y)).unwrap().symbol());
    }
    out
}

fn contains_ci(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    haystack.to_lowercase().find(&needle.to_lowercase())
}

#[test]
fn backup_codes_modal_centers_copies_selected_and_all_codes() {
    let dir = TestDir::new("codes-copy");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);
    let (unlocked, codes) = unlocked_data();
    app.mode = Mode::ShowCodes(CodesUi::new(codes.clone(), unlocked));

    let terminal = draw(&mut app, 72, 20);
    let buf = terminal.backend().buffer();
    let first_code_row = (0..20)
        .find(|y| buffer_row(buf, *y).contains(&codes[0]))
        .expect("first code visible at 72x20");
    let first_code_line = buffer_row(buf, first_code_row);
    let marker_col = first_code_line
        .chars()
        .position(|c| c == '>')
        .expect("selected row marker");
    let expected_inner_x = (72 - 46) / 2 + 2;
    assert_eq!(
        marker_col as u16, expected_inner_x,
        "row={first_code_line:?}"
    );
    let rows: Vec<String> = (0..20).map(|y| buffer_row(buf, y)).collect();
    assert!(rows.iter().any(|row| row.contains(&codes[9])));
    assert!(rows.iter().any(|row| row.contains("Copy code [c]")));
    assert!(rows.iter().any(|row| row.contains("Copy all [a]")));
    assert!(rows.iter().any(|row| row.contains("Continue [Enter]")));
    let zones = &app.click_zones;
    assert!(
        zones
            .iter()
            .any(|(_, a)| matches!(a, ClickAction::CodesSelect(0)))
    );
    assert!(
        zones
            .iter()
            .any(|(_, a)| matches!(a, ClickAction::CodesCopySelected))
    );
    assert!(
        zones
            .iter()
            .any(|(_, a)| matches!(a, ClickAction::CodesCopyAll))
    );
    assert!(
        zones
            .iter()
            .any(|(_, a)| matches!(a, ClickAction::CodesContinue))
    );

    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('c'));
    pump(&mut app, |_| clipboard.writes().len() == 1);
    assert_eq!(clipboard.writes()[0], codes[1]);
    pump(
        &mut app,
        |app| matches!(&app.mode, Mode::ShowCodes(ui) if ui.feedback.as_ref().is_some_and(|(m, _)| contains_ci(m, "Backup Code 2 copied"))),
    );
    match &app.mode {
        Mode::ShowCodes(ui) => {
            let (msg, error) = ui.feedback.as_ref().unwrap();
            assert!(!*error);
            assert!(!msg.contains(&codes[1]));
            assert!(msg.contains("2 minutes"));
        }
        _ => panic!("expected codes screen"),
    }
    let terminal = draw(&mut app, 72, 20);
    let rows: Vec<String> = (0..20)
        .map(|y| buffer_row(terminal.backend().buffer(), y))
        .collect();
    let feedback_row = (0..20usize)
        .find(|y| contains_ci(&rows[*y], "Backup Code 2 copied; clears in 2 minutes"))
        .expect("copy feedback visible at 72x20");
    let feedback = &rows[feedback_row];
    let feedback_col = find_ci(feedback, "Backup Code 2 copied").expect("feedback text start");
    let modal_x = ((72 - 46) / 2) as usize;
    let modal_right = modal_x + 46;
    assert!(
        feedback_col >= modal_x && feedback_col < modal_right,
        "feedback must start inside modal: {feedback:?}"
    );
    assert!(
        feedback_col + "Backup Code 2 copied; clears in 2 minutes".len() <= modal_right,
        "feedback must stay inside modal: {feedback:?}"
    );
    let buttons_row = rows
        .iter()
        .position(|row| row.contains("Copy code [c]"))
        .expect("copy buttons visible");
    assert_ne!(
        feedback_row, buttons_row,
        "feedback must not overlap buttons"
    );
    assert_ne!(
        feedback_row, first_code_row as usize,
        "feedback must not overlap code rows"
    );
    assert!(
        rows.iter().any(|row| row.contains(&codes[9])),
        "card stays visible after feedback"
    );

    press(&mut app, KeyCode::Char('a'));
    pump(&mut app, |_| clipboard.writes().len() == 2);
    assert_eq!(clipboard.writes()[1], codes.join("\n"));
    pump(
        &mut app,
        |app| matches!(&app.mode, Mode::ShowCodes(ui) if ui.feedback.as_ref().is_some_and(|(m, _)| contains_ci(m, "All Backup Codes copied"))),
    );
    if let Mode::ShowCodes(ui) = &app.mode {
        let (msg, _) = ui.feedback.as_ref().unwrap();
        assert!(!msg.contains(&codes[0]));
    } else {
        panic!("expected codes screen");
    }

    // The overlay path uses the same centered card.
    let (unlocked, overlay_codes) = unlocked_data();
    let main = main_mode(&mut app, unlocked);
    main.overlay = racktui::app::Overlay::ShowCodes(CodesOverlay::new(overlay_codes.clone()));
    let terminal = draw(&mut app, 100, 30);
    let buf = terminal.backend().buffer();
    let row_y = (0..30)
        .find(|y| buffer_row(buf, *y).contains(&overlay_codes[0]))
        .unwrap();
    let row = buffer_row(buf, row_y);
    let expected_x = (100 - 46) / 2 + 2;
    assert_eq!(
        row.chars().position(|c| c == '>').unwrap() as u16,
        expected_x
    );
    assert!(
        app.click_zones
            .iter()
            .any(|(_, a)| matches!(a, ClickAction::CodesCopyAll))
    );

    // Overlay path at minimum 72x20 keeps feedback inside the centered modal.
    let Mode::Main(main) = &mut app.mode else {
        panic!("expected main");
    };
    let Overlay::ShowCodes(overlay) = &mut main.overlay else {
        panic!("expected codes overlay");
    };
    overlay.feedback = Some(("Backup Code 2 copied; clears in 2 minutes".into(), false));
    let terminal = draw(&mut app, 72, 20);
    let rows: Vec<String> = (0..20)
        .map(|y| buffer_row(terminal.backend().buffer(), y))
        .collect();
    assert!(rows.iter().any(|row| row.contains(&overlay_codes[0])));
    assert!(rows.iter().any(|row| row.contains(&overlay_codes[9])));
    assert!(rows.iter().any(|row| row.contains("Copy code [c]")));
    assert!(rows.iter().any(|row| row.contains("Continue [Enter]")));
    let feedback_row = rows
        .iter()
        .position(|row| row.contains("Backup Code 2 copied; clears in 2 minutes"))
        .expect("overlay feedback visible at 72x20");
    let feedback_col = rows[feedback_row]
        .find("Backup Code 2 copied")
        .expect("overlay feedback text start");
    let modal_x = ((72 - 46) / 2) as usize;
    assert!(
        feedback_col >= modal_x && feedback_col < modal_x + 46,
        "overlay feedback must start inside modal: {:?}",
        rows[feedback_row]
    );
}

#[test]
fn new_host_address_pastes_from_clipboard() {
    let dir = TestDir::new("host-paste");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);
    let (unlocked, _) = unlocked_data();
    let main = main_mode(&mut app, unlocked);
    main.folder_focus = true;

    press(&mut app, KeyCode::Char('n'));
    press(&mut app, KeyCode::Tab);
    *clipboard.content.lock().unwrap() = Some("10.0.0.7\n".into());
    press_ctrl(&mut app, KeyCode::Char('v'));
    pump(&mut app, |app| {
        matches!(
            &app.mode,
            Mode::Main(main)
                if matches!(
                    &main.overlay,
                    Overlay::Form(form) if form.value(1) == "10.0.0.7"
                )
        )
    });
    match &app.mode {
        Mode::Main(main) => match &main.overlay {
            Overlay::Form(form) => {
                assert_eq!(form.focus, 1);
                assert_eq!(form.value(1), "10.0.0.7");
            }
            _ => panic!("expected host form"),
        },
        _ => panic!("expected main"),
    }

    *clipboard.content.lock().unwrap() = Some("10.0.0.8".into());
    app.handle_input(Event::Paste("10.0.0.8".into()));
    match &app.mode {
        Mode::Main(main) => match &main.overlay {
            Overlay::Form(form) => {
                assert_eq!(form.value(1), "10.0.0.710.0.0.8");
            }
            _ => panic!("expected host form"),
        },
        _ => panic!("expected main"),
    }

    *clipboard.content.lock().unwrap() = Some("10.0.0.9".into());
    let terminal = draw(&mut app, 100, 30);
    let buf = terminal.backend().buffer();
    let rows: Vec<String> = (0..30).map(|y| buffer_row(buf, y)).collect();
    assert!(rows.iter().any(|row| row.contains("Paste [Ctrl+V]")));
    let paste_zone = app
        .click_zones
        .iter()
        .find(|(_, a)| matches!(a, ClickAction::FormPaste))
        .map(|(r, _)| *r)
        .expect("form paste button zone");
    app.handle_mouse(crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: paste_zone.x + 1,
        row: paste_zone.y,
        modifiers: KeyModifiers::NONE,
    });
    pump(&mut app, |app| {
        matches!(
            &app.mode,
            Mode::Main(main)
                if matches!(
                    &main.overlay,
                    Overlay::Form(form) if form.value(1) == "10.0.0.710.0.0.810.0.0.9"
                )
        )
    });
    match &app.mode {
        Mode::Main(main) => match &main.overlay {
            Overlay::Form(form) => {
                assert_eq!(form.value(1), "10.0.0.710.0.0.810.0.0.9");
            }
            _ => panic!("expected host form"),
        },
        _ => panic!("expected main"),
    }
}

#[test]
fn form_paste_failure_shows_actionable_error_and_success_clears_it() {
    let dir = TestDir::new("host-paste-fail");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);
    let (unlocked, _) = unlocked_data();
    let main = main_mode(&mut app, unlocked);
    main.folder_focus = true;
    press(&mut app, KeyCode::Char('n'));
    press(&mut app, KeyCode::Tab);

    clipboard.fail_read.store(true, Ordering::Relaxed);
    *clipboard.content.lock().unwrap() = Some("10.0.0.9".into());
    press_ctrl(&mut app, KeyCode::Char('v'));
    pump(&mut app, |app| {
        matches!(
            &app.mode,
            Mode::Main(main)
                if matches!(
                    &main.overlay,
                    Overlay::Form(form)
                        if form
                            .error
                            .as_deref()
                            .is_some_and(|error| error.contains("Ctrl+Shift+V"))
                )
        )
    });
    match &app.mode {
        Mode::Main(main) => match &main.overlay {
            Overlay::Form(form) => {
                let error = form.error.as_deref().expect("paste error");
                assert!(error.contains("Ctrl+Shift+V"), "error={error}");
                assert!(error.contains("wl-clipboard"), "error={error}");
                assert!(error.contains("xclip"), "error={error}");
                assert_eq!(form.focus, 1);
                assert_eq!(form.value(1), "");
            }
            _ => panic!("expected host form"),
        },
        _ => panic!("expected main"),
    }

    clipboard.fail_read.store(false, Ordering::Relaxed);
    *clipboard.content.lock().unwrap() = Some("10.0.0.9".into());
    press_ctrl(&mut app, KeyCode::Char('v'));
    pump(&mut app, |app| {
        matches!(
            &app.mode,
            Mode::Main(main)
                if matches!(
                    &main.overlay,
                    Overlay::Form(form)
                        if form.value(1) == "10.0.0.9" && form.error.is_none()
                )
        )
    });
    match &app.mode {
        Mode::Main(main) => match &main.overlay {
            Overlay::Form(form) => {
                assert_eq!(form.value(1), "10.0.0.9");
                assert!(form.error.is_none());
            }
            _ => panic!("expected host form"),
        },
        _ => panic!("expected main"),
    }
}

#[test]
fn lock_import_fields_accept_clipboard_paste() {
    let dir = TestDir::new("lock-import-paste");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);

    *clipboard.content.lock().unwrap() = Some("~/export.rtvault".into());
    app.mode = Mode::Lock(LockUi::ImportPath {
        input: String::new(),
        error: Some("stale error".into()),
    });
    press_ctrl(&mut app, KeyCode::Char('v'));
    pump(&mut app, |app| {
        matches!(
            &app.mode,
            Mode::Lock(LockUi::ImportPath { input, error })
                if input == "~/export.rtvault" && error.is_none()
        )
    });

    app.mode = Mode::Lock(LockUi::ImportPath {
        input: String::new(),
        error: Some("stale error".into()),
    });
    let terminal = draw(&mut app, 100, 30);
    let rows: Vec<String> = (0..30)
        .map(|y| buffer_row(terminal.backend().buffer(), y))
        .collect();
    assert!(rows.iter().any(|row| row.contains("Paste [Ctrl+V]")));
    assert!(rows.iter().any(|row| row.contains("Back [Esc]")));
    let paste_zone = app
        .click_zones
        .iter()
        .find(|(_, action)| matches!(action, ClickAction::SecretPaste))
        .map(|(rect, _)| *rect)
        .expect("ImportPath paste button zone");
    app.handle_mouse(crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: paste_zone.x + 1,
        row: paste_zone.y,
        modifiers: KeyModifiers::NONE,
    });
    pump(&mut app, |app| {
        matches!(
            &app.mode,
            Mode::Lock(LockUi::ImportPath { input, error })
                if input == "~/export.rtvault" && error.is_none()
        )
    });

    *clipboard.content.lock().unwrap() = Some("secret-pass".into());
    app.mode = Mode::Lock(LockUi::ImportPassphrase {
        path: PathBuf::from("/tmp/export.rtvault"),
        input: String::new(),
        error: Some("wrong passphrase".into()),
    });
    press_ctrl(&mut app, KeyCode::Char('v'));
    pump(&mut app, |app| {
        matches!(
            &app.mode,
            Mode::Lock(LockUi::ImportPassphrase { input, error, .. })
                if input == "secret-pass" && error.is_none()
        )
    });
    let terminal = draw(&mut app, 100, 30);
    let rows: Vec<String> = (0..30)
        .map(|y| buffer_row(terminal.backend().buffer(), y))
        .collect();
    assert!(rows.iter().any(|row| row.contains("Paste [Ctrl+V]")));
    assert!(
        app.click_zones
            .iter()
            .any(|(_, action)| matches!(action, ClickAction::SecretPaste))
    );
}

#[test]
fn sftp_disconnect_button_and_ctrl_d_reset_transfer_session() {
    let dir = TestDir::new("sftp-disconnect");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);
    let (unlocked, _) = unlocked_data();
    let cancel = Arc::new(AtomicBool::new(false));
    let main = main_mode(&mut app, unlocked);
    main.module = 3;
    main.transfer.host_id = Some("host-1".into());
    main.transfer.host_label = "web-1".into();
    main.transfer.connecting = true;
    main.transfer.remote_path = "/srv".into();
    main.transfer.remote_entries.push(FileEntry {
        name: "file.txt".into(),
        is_dir: false,
        size: 3,
    });
    main.transfer.remote_sel = 1;
    main.transfer.focus_local = false;
    main.transfer.active = Some(ActiveTransfer {
        label: "upload local.txt".into(),
        bytes: 1,
        total: 3,
        cancel: cancel.clone(),
    });
    main.pending_transfer = Some(PendingTransfer::Upload {
        local: "/tmp/local.txt".into(),
        remote: "/srv/local.txt".into(),
    });

    let terminal = draw(&mut app, 100, 30);
    let rows: Vec<String> = (0..30)
        .map(|y| buffer_row(terminal.backend().buffer(), y))
        .collect();
    assert!(rows.iter().any(|row| row.contains("Disconnect [Ctrl+D]")));
    let zone = app
        .click_zones
        .iter()
        .find(|(_, a)| matches!(a, ClickAction::Cmd(UiCommand::TransferDisconnect)))
        .map(|(r, _)| *r)
        .expect("Disconnect action button");
    app.handle_mouse(crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: zone.x + 1,
        row: zone.y,
        modifiers: KeyModifiers::NONE,
    });
    match &app.mode {
        Mode::Main(main) => {
            assert!(cancel.load(Ordering::Relaxed));
            assert!(main.transfer.host_id.is_none());
            assert!(!main.transfer.connecting);
            assert!(main.transfer.host_label.is_empty());
            assert_eq!(main.transfer.remote_path, ".");
            assert!(main.transfer.remote_entries.is_empty());
            assert_eq!(main.transfer.remote_sel, 0);
            assert!(main.transfer.focus_local);
            assert!(main.transfer.active.is_none());
            assert!(main.pending_transfer.is_none());
            assert!(main.status.contains("SFTP disconnected"));
        }
        _ => panic!("expected main"),
    }

    let cancel2 = Arc::new(AtomicBool::new(false));
    let main = match &mut app.mode {
        Mode::Main(main) => main,
        _ => panic!("expected main"),
    };
    main.transfer.host_id = Some("host-2".into());
    main.transfer.host_label = "api-1".into();
    main.transfer.connecting = true;
    main.transfer.active = Some(ActiveTransfer {
        label: "download x".into(),
        bytes: 0,
        total: 1,
        cancel: cancel2.clone(),
    });
    press_ctrl(&mut app, KeyCode::Char('d'));
    match &app.mode {
        Mode::Main(main) => {
            assert!(cancel2.load(Ordering::Relaxed));
            assert!(main.transfer.host_id.is_none());
            assert!(!main.transfer.connecting);
            assert!(main.transfer.active.is_none());
            assert!(main.status.contains("SFTP disconnected"));
        }
        _ => panic!("expected main"),
    }

    let terminal = draw(&mut app, 100, 30);
    let rows: Vec<String> = (0..30)
        .map(|y| buffer_row(terminal.backend().buffer(), y))
        .collect();
    assert!(rows.iter().any(|row| row.contains("Connect [c]")));
}

#[test]
fn terminal_ui_switcher_is_visible_clickable_and_keyboard_accessible() {
    let dir = TestDir::new("switcher");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);
    let (unlocked, _) = unlocked_data();
    let main = main_mode(&mut app, unlocked);
    main.tabs.push(terminal_tab(1, "web-1 (deploy@10.0.0.5)"));
    main.active_tab = Some(0);
    main.terminal_focus = true;

    let terminal = draw(&mut app, 90, 24);
    let top = buffer_row(terminal.backend().buffer(), 0);
    assert!(top.contains("racktui"));
    assert!(top.contains("UI"));
    assert!(top.contains("web-1"));

    let ui_zone = app
        .click_zones
        .iter()
        .find(|(_, a)| matches!(a, ClickAction::UiTab))
        .map(|(r, _)| *r)
        .expect("UI tab click zone");
    app.handle_mouse(crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: ui_zone.x + 1,
        row: ui_zone.y,
        modifiers: KeyModifiers::NONE,
    });
    assert!(!match &app.mode {
        Mode::Main(main) => main.terminal_focus,
        _ => panic!("expected main"),
    });

    // Keyboard path remains available and explicit in the status hints.
    let main = match &mut app.mode {
        Mode::Main(main) => main,
        _ => unreachable!(),
    };
    main.terminal_focus = true;
    press_ctrl(&mut app, KeyCode::Char('b'));
    press(&mut app, KeyCode::Char('u'));
    match &app.mode {
        Mode::Main(main) => assert!(!main.terminal_focus),
        _ => panic!("expected main"),
    }
    let terminal = draw(&mut app, 90, 24);
    let bottom = buffer_row(terminal.backend().buffer(), 23);
    assert!(bottom.contains("Ctrl+L") || bottom.contains("? help"));
    let main = match &mut app.mode {
        Mode::Main(main) => main,
        _ => unreachable!(),
    };
    main.tabs.push(terminal_tab(2, "api-1 (ops@10.0.0.6)"));
    main.active_tab = Some(1);
    main.terminal_focus = true;
    let terminal = draw(&mut app, 90, 24);
    let hints = buffer_row(terminal.backend().buffer(), 23);
    assert!(hints.contains("Ctrl+B u: UI"));
    assert!(hints.contains("Ctrl+B q: close"));
}

#[test]
fn disconnect_keeps_terminal_tab_focused_and_shows_closed_state() {
    let dir = TestDir::new("disconnect");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);
    let (unlocked, _) = unlocked_data();
    let main = main_mode(&mut app, unlocked);
    main.tabs.push(terminal_tab(1, "web-1 (deploy@10.0.0.5)"));
    main.active_tab = Some(0);
    main.terminal_focus = true;

    app.handle_event(AppEvent::TerminalClosed { tab_id: 1 });
    match &app.mode {
        Mode::Main(main) => {
            assert!(main.terminal_focus, "disconnect must not return to UI");
            assert_eq!(main.active_tab, Some(0));
            assert!(main.tabs[0].closed);
        }
        _ => panic!("expected main"),
    }

    let terminal = draw(&mut app, 80, 24);
    let buf = terminal.backend().buffer();
    let rows: Vec<String> = (0..24).map(|y| buffer_row(buf, y)).collect();
    let hint_row = rows.iter().find(|row| row.contains("Session closed."));
    assert!(
        hint_row.is_some(),
        "closed state should be visible in terminal view"
    );
    assert!(!rows.iter().any(|row| row.contains(" modules ")));

    // Explicit UI tab still works after disconnect.
    press_ctrl(&mut app, KeyCode::Char('b'));
    press(&mut app, KeyCode::Char('u'));
    match &app.mode {
        Mode::Main(main) => assert!(!main.terminal_focus),
        _ => panic!("expected main"),
    }
}
