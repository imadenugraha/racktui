use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use racktui::app::{App, ChangePwFlow, HostKeyModal, LockUi, Mode, Overlay, PwStep, Unlocked};
use racktui::clipboard::{ClipboardBackend, ClipboardService, SystemClock};
use racktui::crypto::{Envelope, create_vault};
use racktui::forms::{
    ClickAction, ConfirmAction, ConfirmModal, FormField, FormPurpose, FormState, SecretInput,
};
use racktui::model::{Host, VaultData};
use racktui::storage::{Config, Paths};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use tokio::sync::{mpsc, oneshot};

struct FakeClipboard {
    content: Mutex<Option<String>>,
    writes: Mutex<Vec<String>>,
}

impl FakeClipboard {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            content: Mutex::new(None),
            writes: Mutex::new(Vec::new()),
        })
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
            "racktui-critical-{}-{}-{name}",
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

    fn data(&self) -> PathBuf {
        self.path.join("data")
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn make_app(dir: &TestDir, backend: &Arc<FakeClipboard>) -> App {
    let service = ClipboardService::new(vec![backend.clone()], Box::new(SystemClock::new()))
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

fn press(app: &mut App, code: KeyCode) {
    app.handle_input(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

fn press_ctrl(app: &mut App, code: KeyCode) {
    app.handle_input(Event::Key(KeyEvent::new(code, KeyModifiers::CONTROL)));
}

fn unlock_app(app: &mut App, dir: &TestDir, data: VaultData) {
    let (envelope, key, _codes) = create_vault(&data, "correct horse battery").unwrap();
    let bytes = envelope.to_bytes().unwrap();
    racktui::storage::write_private(&dir.paths().vault(), &bytes).unwrap();
    app.enter_main(Unlocked {
        envelope,
        key,
        data,
        status: None,
    });
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if condition() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for condition");
        std::thread::sleep(Duration::from_millis(5));
    }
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

fn buffer_has_pair(buf: &ratatui::buffer::Buffer, fg: Color, bg: Color) -> bool {
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            if let Some(cell) = buf.cell((x, y))
                && cell.fg == fg
                && cell.bg == bg
            {
                return true;
            }
        }
    }
    false
}

fn srgb_channel(value: u8) -> f64 {
    let c = value as f64 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(color: Color) -> f64 {
    let Color::Rgb(r, g, b) = color else {
        panic!("expected RGB color, got {color:?}");
    };
    0.2126 * srgb_channel(r) + 0.7152 * srgb_channel(g) + 0.0722 * srgb_channel(b)
}

fn contrast_ratio(fg: Color, bg: Color) -> f64 {
    let fg_l = relative_luminance(fg);
    let bg_l = relative_luminance(bg);
    (fg_l.max(bg_l) + 0.05) / (fg_l.min(bg_l) + 0.05)
}

fn assert_aa(pair: &str, fg: Color, bg: Color) {
    let ratio = contrast_ratio(fg, bg);
    assert!(
        ratio >= 4.5,
        "{pair} contrast {ratio:.2} is below 4.5 (fg={fg:?}, bg={bg:?})"
    );
}

struct ThemeColors {
    theme: &'static str,
    bg: Color,
    text: Color,
    muted: Color,
    accent: Color,
    accent_fg: Color,
    button_bg: Color,
    button_fg: Color,
    selected_bg: Color,
    selected_fg: Color,
    status_bg: Color,
    status_fg: Color,
    brand_bg: Color,
    brand_fg: Color,
    danger: Color,
    danger_fg: Color,
    warning: Color,
    warning_fg: Color,
    success: Color,
}

#[test]
fn lock_screen_shortcuts_route_recovery_generate_copy_paste_and_quit() {
    let dir = TestDir::new("lock-shortcuts");
    let backend = FakeClipboard::new();
    let mut app = make_app(&dir, &backend);

    press_ctrl(&mut app, KeyCode::Char('g'));
    let generated = match &app.mode {
        Mode::Lock(LockUi::SetupEnter { secret, .. }) => {
            assert!(secret.generated);
            assert_eq!(secret.text.chars().count(), 20);
            secret.text.clone()
        }
        _ => panic!("expected setup enter"),
    };

    press_ctrl(&mut app, KeyCode::Char('y'));
    wait_until(|| backend.writes.lock().unwrap().last().map(String::as_str) == Some(&generated));

    *backend.content.lock().unwrap() = Some("pasted-master-password".into());
    app.mode = Mode::Lock(LockUi::Password {
        secret: SecretInput::default(),
        error: None,
    });
    press_ctrl(&mut app, KeyCode::Char('v'));
    pump(&mut app, |app| {
        matches!(
            &app.mode,
            Mode::Lock(LockUi::Password { secret, .. })
                if secret.text == "pasted-master-password"
        )
    });
    match &app.mode {
        Mode::Lock(LockUi::Password { secret, .. }) => {
            assert_eq!(secret.text, "pasted-master-password");
        }
        _ => panic!("expected password screen"),
    }

    press_ctrl(&mut app, KeyCode::Char('b'));
    assert!(matches!(app.mode, Mode::Lock(LockUi::BackupEnter { .. })));

    app.mode = Mode::Lock(LockUi::Password {
        secret: SecretInput::default(),
        error: None,
    });
    press_ctrl(&mut app, KeyCode::Char('i'));
    assert!(matches!(app.mode, Mode::Lock(LockUi::ImportPath { .. })));

    press_ctrl(&mut app, KeyCode::Char('q'));
    assert!(app.should_quit);
}

#[test]
fn enter_rejects_delete_and_host_key_trust_while_y_confirms() {
    let dir = TestDir::new("enter-safe");
    let backend = FakeClipboard::new();
    let mut app = make_app(&dir, &backend);
    let mut data = VaultData::default();
    let mut host = Host::new("web-1".into());
    host.address = "10.0.0.5".into();
    host.user = "deploy".into();
    let host_id = host.id.clone();
    data.hosts.push(host);
    unlock_app(&mut app, &dir, data);

    let Mode::Main(main) = &mut app.mode else {
        panic!("expected main");
    };
    main.overlay = Overlay::Confirm(ConfirmModal {
        title: "Delete host".into(),
        message: "Delete web-1?".into(),
        action: ConfirmAction::DeleteHost(host_id.clone()),
    });
    press(&mut app, KeyCode::Enter);
    let Mode::Main(main) = &app.mode else {
        panic!("expected main");
    };
    assert!(matches!(main.overlay, Overlay::None));
    assert_eq!(main.data.hosts.len(), 1);

    let Mode::Main(main) = &mut app.mode else {
        panic!("expected main");
    };
    main.overlay = Overlay::Confirm(ConfirmModal {
        title: "Delete host".into(),
        message: "Delete web-1?".into(),
        action: ConfirmAction::DeleteHost(host_id),
    });
    press(&mut app, KeyCode::Char('y'));
    let Mode::Main(main) = &app.mode else {
        panic!("expected main");
    };
    assert!(main.data.hosts.is_empty());

    let (reply_tx, mut reply_rx) = oneshot::channel();
    let Mode::Main(main) = &mut app.mode else {
        panic!("expected main");
    };
    main.overlay = Overlay::HostKey(HostKeyModal {
        host_label: "web-1".into(),
        address: "10.0.0.5".into(),
        port: 22,
        key_type: "ssh-ed25519".into(),
        fingerprint: "SHA256:new".into(),
        trusted_fingerprint: Some("SHA256:old".into()),
        mismatch: true,
        reply: Some(reply_tx),
    });
    press(&mut app, KeyCode::Enter);
    assert_eq!(reply_rx.try_recv(), Ok(false));
    let Mode::Main(main) = &app.mode else {
        panic!("expected main");
    };
    assert!(main.data.known_hosts.is_empty());

    let (reply_tx, mut reply_rx) = oneshot::channel();
    let Mode::Main(main) = &mut app.mode else {
        panic!("expected main");
    };
    main.overlay = Overlay::HostKey(HostKeyModal {
        host_label: "web-1".into(),
        address: "10.0.0.5".into(),
        port: 22,
        key_type: "ssh-ed25519".into(),
        fingerprint: "SHA256:new".into(),
        trusted_fingerprint: Some("SHA256:old".into()),
        mismatch: true,
        reply: Some(reply_tx),
    });
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(reply_rx.try_recv(), Ok(true));
    let Mode::Main(main) = &app.mode else {
        panic!("expected main");
    };
    assert_eq!(main.data.known_hosts.len(), 1);

    let (reply_tx, reply_rx) = oneshot::channel::<bool>();
    drop(reply_rx);
    let Mode::Main(main) = &mut app.mode else {
        panic!("expected main");
    };
    main.data.known_hosts.clear();
    main.overlay = Overlay::HostKey(HostKeyModal {
        host_label: "web-1".into(),
        address: "10.0.0.5".into(),
        port: 22,
        key_type: "ssh-ed25519".into(),
        fingerprint: "SHA256:new".into(),
        trusted_fingerprint: Some("SHA256:old".into()),
        mismatch: true,
        reply: Some(reply_tx),
    });
    press(&mut app, KeyCode::Char('y'));
    let Mode::Main(main) = &app.mode else {
        panic!("expected main");
    };
    assert!(main.data.known_hosts.is_empty());
    assert!(main.status.contains("connection closed"));
}

#[test]
fn import_requires_replacement_confirmation_and_backs_up_first() {
    let dir = TestDir::new("import-confirm");
    let backend = FakeClipboard::new();
    let mut app = make_app(&dir, &backend);
    let mut old_data = VaultData::default();
    old_data.hosts.push(Host::new("old-host".into()));
    let (old_env, _key, _codes) = create_vault(&old_data, "old password 123").unwrap();
    let old_bytes = old_env.to_bytes().unwrap();
    racktui::storage::write_private(&dir.paths().vault(), &old_bytes).unwrap();

    let mut new_data = VaultData::default();
    new_data.hosts.push(Host::new("new-host".into()));
    let password = "new password 456";
    let set_confirm = |app: &mut App, data: &VaultData| {
        app.mode = Mode::Lock(LockUi::ImportConfirm {
            data: data.clone(),
            first: password.into(),
            secret: SecretInput {
                text: password.into(),
                generated: false,
            },
            error: None,
        });
    };

    set_confirm(&mut app, &new_data);
    press(&mut app, KeyCode::Enter);
    let backup_path = match &app.mode {
        Mode::Lock(LockUi::ImportReplace { backup, .. }) => {
            backup.clone().expect("existing vault should be backed up")
        }
        _ => panic!("expected import replacement confirmation"),
    };
    assert!(backup_path.exists());
    assert_eq!(std::fs::read(dir.paths().vault()).unwrap(), old_bytes);

    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Lock(LockUi::Password { .. })));
    assert_eq!(std::fs::read(dir.paths().vault()).unwrap(), old_bytes);

    // Enter rejects the replacement confirmation and cancels without overwriting.
    set_confirm(&mut app, &new_data);
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Lock(LockUi::ImportReplace { .. })));
    press(&mut app, KeyCode::Enter);
    assert!(
        matches!(app.mode, Mode::Lock(LockUi::Password { .. })),
        "Enter must cancel replacement confirmation"
    );
    assert_eq!(std::fs::read(dir.paths().vault()).unwrap(), old_bytes);

    // n also cancels.
    set_confirm(&mut app, &new_data);
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Lock(LockUi::ImportReplace { .. })));
    press(&mut app, KeyCode::Char('n'));
    assert!(matches!(app.mode, Mode::Lock(LockUi::Password { .. })));
    assert_eq!(std::fs::read(dir.paths().vault()).unwrap(), old_bytes);

    // Only explicit y confirms.
    set_confirm(&mut app, &new_data);
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Lock(LockUi::ImportReplace { .. })));
    press(&mut app, KeyCode::Char('y'));
    match &app.mode {
        Mode::ShowCodes(codes) => {
            let status = codes
                .next
                .as_ref()
                .and_then(|next| next.status.as_deref())
                .unwrap_or("");
            assert!(status.contains("backed up"));
            assert!(status.contains("rollback"));
        }
        _ => panic!("expected backup codes screen after import"),
    }
    let bytes = std::fs::read(dir.paths().vault()).unwrap();
    assert_ne!(bytes, old_bytes);
    let env = Envelope::parse(&bytes).unwrap();
    let (_key, data) = env.unlock_password(password).unwrap();
    assert_eq!(data.hosts[0].label, "new-host");
}

#[test]
fn import_backup_failure_aborts_without_overwrite() {
    let dir = TestDir::new("import-backup-fail");
    let backend = FakeClipboard::new();
    let mut app = make_app(&dir, &backend);
    // A directory at the Vault path exists but cannot be read as Vault bytes,
    // so backup_vault fails before any replacement can be written.
    std::fs::create_dir_all(dir.paths().vault()).unwrap();

    let mut data = VaultData::default();
    data.hosts.push(Host::new("blocked-host".into()));
    let password = "new password 456";
    app.mode = Mode::Lock(LockUi::ImportConfirm {
        data,
        first: password.into(),
        secret: SecretInput {
            text: password.into(),
            generated: false,
        },
        error: None,
    });
    press(&mut app, KeyCode::Enter);
    match &app.mode {
        Mode::Lock(LockUi::ImportConfirm { secret, error, .. }) => {
            let err = error.as_deref().expect("backup failure error");
            assert!(
                err.contains("backup failed; import aborted"),
                "unexpected error: {err}"
            );
            assert_eq!(secret.text, "");
            assert!(!secret.generated);
        }
        _ => panic!("expected ImportConfirm after backup failure"),
    }
    assert!(dir.paths().vault().is_dir(), "vault path must be untouched");
    let backups: Vec<_> = std::fs::read_dir(dir.data())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("vault.bak-")
        })
        .collect();
    assert!(backups.is_empty(), "no backup should be written on failure");
}

#[test]
fn export_passphrase_requires_matching_confirmation_and_writes_file() {
    let dir = TestDir::new("export-confirm");
    let backend = FakeClipboard::new();
    let mut app = make_app(&dir, &backend);
    unlock_app(&mut app, &dir, VaultData::default());
    let export_path = dir.data().join("export.rtvault");

    let form = || {
        FormState::new(
            "Export passphrase (cannot be recovered)",
            FormPurpose::ExportPassphrase(export_path.clone()),
            vec![
                FormField::masked("passphrase (min 12)", ""),
                FormField::masked("confirm passphrase", ""),
            ],
        )
    };

    let Mode::Main(main) = &mut app.mode else {
        panic!("expected main");
    };
    main.overlay = Overlay::Form(form());
    if let Overlay::Form(f) = &mut main.overlay {
        f.fields[0].value = "export-secret-123".into();
        f.fields[1].value = "export-secret-124".into();
    }
    press(&mut app, KeyCode::Enter);
    let Mode::Main(main) = &app.mode else {
        panic!("expected main");
    };
    match &main.overlay {
        Overlay::Form(f) => assert_eq!(f.error.as_deref(), Some("passphrases do not match")),
        _ => panic!("expected form error"),
    }
    assert!(!export_path.exists());

    let Mode::Main(main) = &mut app.mode else {
        panic!("expected main");
    };
    main.overlay = Overlay::Form(form());
    app.handle_input(Event::Paste("export-secret-123".into()));
    let Mode::Main(main) = &app.mode else {
        panic!("expected main");
    };
    if let Overlay::Form(f) = &main.overlay {
        assert_eq!(f.fields[0].value, "export-secret-123");
    }
    let Mode::Main(main) = &mut app.mode else {
        panic!("expected main");
    };
    if let Overlay::Form(f) = &mut main.overlay {
        f.focus = 1;
    }
    app.handle_input(Event::Paste("export-secret-123".into()));
    press(&mut app, KeyCode::Enter);
    assert!(export_path.exists());
    let Mode::Main(main) = &app.mode else {
        panic!("expected main");
    };
    assert!(main.status.contains(&export_path.display().to_string()));
}

#[test]
fn master_password_fields_accept_keyboard_entry() {
    let dir = TestDir::new("master-keyboard");
    let backend = FakeClipboard::new();
    let mut app = make_app(&dir, &backend);
    assert!(matches!(app.mode, Mode::Lock(LockUi::SetupEnter { .. })));
    for c in ['a', 'b', 'c'] {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Backspace);
    match &app.mode {
        Mode::Lock(LockUi::SetupEnter { secret, error }) => {
            assert_eq!(secret.text, "ab");
            assert!(!secret.generated);
            assert!(error.is_none());
        }
        _ => panic!("expected setup enter"),
    }

    let (envelope, _key, _codes) =
        create_vault(&VaultData::default(), "correct horse battery").unwrap();
    racktui::storage::write_private(&dir.paths().vault(), &envelope.to_bytes().unwrap()).unwrap();
    let mut password_app = make_app(&dir, &backend);
    assert!(matches!(
        password_app.mode,
        Mode::Lock(LockUi::Password { .. })
    ));
    for c in ['x', 'y', 'z'] {
        press(&mut password_app, KeyCode::Char(c));
    }
    press(&mut password_app, KeyCode::Backspace);
    match &password_app.mode {
        Mode::Lock(LockUi::Password { secret, error }) => {
            assert_eq!(secret.text, "xy");
            assert!(error.is_none());
        }
        _ => panic!("expected password screen"),
    }
}

#[test]
fn generated_password_prefills_confirmation_step() {
    let dir = TestDir::new("generated-confirm");
    let backend = FakeClipboard::new();
    let mut app = make_app(&dir, &backend);
    assert!(matches!(app.mode, Mode::Lock(LockUi::SetupEnter { .. })));
    press_ctrl(&mut app, KeyCode::Char('g'));
    let generated = match &app.mode {
        Mode::Lock(LockUi::SetupEnter { secret, .. }) => {
            assert!(secret.generated);
            assert!(!secret.text.is_empty());
            secret.text.clone()
        }
        _ => panic!("expected setup enter"),
    };
    press(&mut app, KeyCode::Enter);
    match &app.mode {
        Mode::Lock(LockUi::SetupConfirm {
            first,
            secret,
            error,
        }) => {
            assert_eq!(first, &generated);
            assert_eq!(secret.text, generated);
            assert!(secret.generated);
            assert!(error.is_none());
        }
        _ => panic!("expected setup confirm"),
    }
}

#[test]
fn change_password_overlay_buttons_show_shortcuts() {
    let dir = TestDir::new("change-pw-buttons");
    let backend = FakeClipboard::new();
    let mut app = make_app(&dir, &backend);
    unlock_app(&mut app, &dir, VaultData::default());
    let Mode::Main(main) = &mut app.mode else {
        panic!("expected main");
    };
    main.overlay = Overlay::ChangePassword(ChangePwFlow {
        step: PwStep::New,
        secret: SecretInput::generated("generated-password-123".into()),
        first_new: String::new(),
        error: None,
    });

    let terminal = draw(&mut app, 100, 30);
    let buf = terminal.backend().buffer();
    let rows: Vec<String> = (0..30).map(|y| buffer_row(buf, y)).collect();
    for label in ["Paste [Ctrl+V]", "Generate [Ctrl+G]", "Copy [Ctrl+Y]"] {
        assert!(
            rows.iter().any(|row| row.contains(label)),
            "missing {label} in {rows:?}"
        );
    }
    for action in [
        ClickAction::SecretPaste,
        ClickAction::SecretGenerate,
        ClickAction::SecretCopy,
        ClickAction::ModalCancel,
    ] {
        assert!(
            app.click_zones
                .iter()
                .any(|(_, zone_action)| std::mem::discriminant(zone_action)
                    == std::mem::discriminant(&action)),
            "missing click zone for {action:?}"
        );
    }

    let Mode::Main(main) = &mut app.mode else {
        panic!("expected main");
    };
    let Overlay::ChangePassword(flow) = &mut main.overlay else {
        panic!("expected change password overlay");
    };
    flow.step = PwStep::Confirm;
    let terminal = draw(&mut app, 100, 30);
    let buf = terminal.backend().buffer();
    let rows: Vec<String> = (0..30).map(|y| buffer_row(buf, y)).collect();
    assert!(rows.iter().any(|row| row.contains("Paste [Ctrl+V]")));
    assert!(rows.iter().any(|row| row.contains("Copy [Ctrl+Y]")));
    assert!(!rows.iter().any(|row| row.contains("Generate [Ctrl+G]")));
}

#[test]
fn github_dark_theme_renders_explicit_dark_palette() {
    let dir = TestDir::new("contrast");
    let backend = FakeClipboard::new();
    let mut app = make_app(&dir, &backend);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    let buf = terminal.backend().buffer();
    assert_eq!(buf.cell((0, 0)).unwrap().bg, Color::Rgb(13, 17, 23));
    assert_eq!(buf.cell((40, 12)).unwrap().bg, Color::Rgb(13, 17, 23));

    unlock_app(&mut app, &dir, VaultData::default());
    terminal.draw(|frame| app.render(frame)).unwrap();
    let buf = terminal.backend().buffer();
    let top = buf.cell((20, 0)).unwrap();
    assert_eq!(top.bg, Color::Rgb(22, 27, 34));
    assert_eq!(top.fg, Color::Rgb(230, 237, 243));
    let status = buf.cell((20, 23)).unwrap();
    assert_eq!(status.bg, Color::Rgb(22, 27, 34));
    assert_eq!(status.fg, Color::Rgb(230, 237, 243));

    let mut small = Terminal::new(TestBackend::new(40, 10)).unwrap();
    small.draw(|frame| app.render(frame)).unwrap();
    let cell = small.backend().buffer().cell((0, 0)).unwrap();
    assert_eq!(cell.bg, Color::Rgb(13, 17, 23));
    assert_eq!(cell.fg, Color::Rgb(210, 153, 34));
}

#[test]
fn github_white_theme_renders_light_palette() {
    let dir = TestDir::new("github-white");
    let backend = FakeClipboard::new();
    let mut app = make_app(&dir, &backend);
    app.config.theme = "github-white".into();
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    let buf = terminal.backend().buffer();
    assert_eq!(buf.cell((0, 0)).unwrap().bg, Color::Rgb(255, 255, 255));
    assert_eq!(buf.cell((40, 12)).unwrap().bg, Color::Rgb(255, 255, 255));

    unlock_app(&mut app, &dir, VaultData::default());
    terminal.draw(|frame| app.render(frame)).unwrap();
    let buf = terminal.backend().buffer();
    let top = buf.cell((20, 0)).unwrap();
    assert_eq!(top.bg, Color::Rgb(246, 248, 250));
    assert_eq!(top.fg, Color::Rgb(31, 35, 40));
    let status = buf.cell((20, 23)).unwrap();
    assert_eq!(status.bg, Color::Rgb(246, 248, 250));
    assert_eq!(status.fg, Color::Rgb(31, 35, 40));

    let mut small = Terminal::new(TestBackend::new(40, 10)).unwrap();
    small.draw(|frame| app.render(frame)).unwrap();
    let cell = small.backend().buffer().cell((0, 0)).unwrap();
    assert_eq!(cell.bg, Color::Rgb(255, 255, 255));
    assert_eq!(cell.fg, Color::Rgb(154, 103, 0));
}

#[test]
fn github_unknown_theme_falls_back_to_dark_palette() {
    let dir = TestDir::new("theme-fallback");
    let backend = FakeClipboard::new();
    let mut app = make_app(&dir, &backend);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    for theme in [
        "github-light",
        "white",
        "light",
        "Github White",
        "default",
        "legacy",
        "github-white ",
    ] {
        app.config.theme = theme.into();
        terminal.draw(|frame| app.render(frame)).unwrap();
        let buf = terminal.backend().buffer();
        assert_eq!(
            buf.cell((0, 0)).unwrap().bg,
            Color::Rgb(13, 17, 23),
            "theme {theme:?} must fall back to GitHub Dark"
        );
        assert_eq!(buf.cell((40, 12)).unwrap().bg, Color::Rgb(13, 17, 23));
    }

    let mut small = Terminal::new(TestBackend::new(40, 10)).unwrap();
    small.draw(|frame| app.render(frame)).unwrap();
    let cell = small.backend().buffer().cell((0, 0)).unwrap();
    assert_eq!(cell.bg, Color::Rgb(13, 17, 23));
    assert_eq!(cell.fg, Color::Rgb(210, 153, 34));
}

#[test]
fn github_theme_palettes_meet_wcag_aa() {
    let dark = ThemeColors {
        theme: "github-dark",
        bg: Color::Rgb(13, 17, 23),
        text: Color::Rgb(230, 237, 243),
        muted: Color::Rgb(139, 148, 158),
        accent: Color::Rgb(88, 166, 255),
        accent_fg: Color::Rgb(0, 0, 0),
        button_bg: Color::Rgb(33, 38, 45),
        button_fg: Color::Rgb(230, 237, 243),
        selected_bg: Color::Rgb(48, 54, 61),
        selected_fg: Color::Rgb(230, 237, 243),
        status_bg: Color::Rgb(22, 27, 34),
        status_fg: Color::Rgb(230, 237, 243),
        brand_bg: Color::Rgb(1, 4, 9),
        brand_fg: Color::Rgb(88, 166, 255),
        danger: Color::Rgb(248, 81, 73),
        danger_fg: Color::Rgb(0, 0, 0),
        warning: Color::Rgb(210, 153, 34),
        warning_fg: Color::Rgb(0, 0, 0),
        success: Color::Rgb(63, 185, 80),
    };
    let white = ThemeColors {
        theme: "github-white",
        bg: Color::Rgb(255, 255, 255),
        text: Color::Rgb(31, 35, 40),
        muted: Color::Rgb(87, 96, 106),
        accent: Color::Rgb(9, 105, 218),
        accent_fg: Color::Rgb(255, 255, 255),
        button_bg: Color::Rgb(234, 238, 242),
        button_fg: Color::Rgb(31, 35, 40),
        selected_bg: Color::Rgb(208, 215, 222),
        selected_fg: Color::Rgb(31, 35, 40),
        status_bg: Color::Rgb(246, 248, 250),
        status_fg: Color::Rgb(31, 35, 40),
        brand_bg: Color::Rgb(255, 255, 255),
        brand_fg: Color::Rgb(9, 105, 218),
        danger: Color::Rgb(207, 34, 46),
        danger_fg: Color::Rgb(255, 255, 255),
        warning: Color::Rgb(154, 103, 0),
        warning_fg: Color::Rgb(255, 255, 255),
        success: Color::Rgb(26, 127, 55),
    };

    for palette in [dark, white] {
        let dir = TestDir::new("wcag");
        let backend = FakeClipboard::new();
        let mut app = make_app(&dir, &backend);
        app.config.theme = palette.theme.into();

        let lock_terminal = draw(&mut app, 80, 24);
        let lock = lock_terminal.backend().buffer();
        assert_eq!(
            lock.cell((0, 0)).unwrap().bg,
            palette.bg,
            "{} lock background",
            palette.theme
        );
        assert_eq!(lock.cell((40, 12)).unwrap().bg, palette.bg);
        assert!(
            buffer_has_pair(lock, palette.muted, palette.bg),
            "{} lock muted text on background",
            palette.theme
        );
        assert!(
            buffer_has_pair(lock, palette.accent, palette.bg),
            "{} lock accent text on background",
            palette.theme
        );

        let mut data = VaultData::default();
        data.hosts.push(Host::new("alpha".into()));
        data.hosts.push(Host::new("beta".into()));
        unlock_app(&mut app, &dir, data);
        let main_terminal = draw(&mut app, 80, 24);
        let main = main_terminal.backend().buffer();
        let top = main.cell((20, 0)).unwrap();
        assert_eq!(top.bg, palette.status_bg, "{} top bar bg", palette.theme);
        assert_eq!(top.fg, palette.status_fg, "{} top bar fg", palette.theme);
        let status = main.cell((20, 23)).unwrap();
        assert_eq!(
            status.bg, palette.status_bg,
            "{} status bar bg",
            palette.theme
        );
        assert_eq!(
            status.fg, palette.status_fg,
            "{} status bar fg",
            palette.theme
        );
        let brand = main.cell((1, 0)).unwrap();
        assert_eq!(brand.bg, palette.brand_bg, "{} brand bg", palette.theme);
        assert_eq!(brand.fg, palette.brand_fg, "{} brand fg", palette.theme);
        assert!(
            buffer_has_pair(main, palette.text, palette.bg),
            "{} body text on background",
            palette.theme
        );
        assert!(
            buffer_has_pair(main, palette.muted, palette.bg),
            "{} muted text on background",
            palette.theme
        );
        assert!(
            buffer_has_pair(main, palette.muted, palette.status_bg),
            "{} status hints",
            palette.theme
        );
        assert!(
            buffer_has_pair(main, palette.accent_fg, palette.accent),
            "{} accent/on-accent cells",
            palette.theme
        );
        assert!(
            buffer_has_pair(main, palette.button_fg, palette.button_bg),
            "{} normal button cells",
            palette.theme
        );
        assert!(
            buffer_has_pair(main, palette.selected_fg, palette.selected_bg),
            "{} inactive selected row cells",
            palette.theme
        );

        let pairs = [
            ("text/bg", palette.text, palette.bg),
            ("muted/bg", palette.muted, palette.bg),
            ("accent/accent_fg", palette.accent, palette.accent_fg),
            ("status_fg/status_bg", palette.status_fg, palette.status_bg),
            ("muted/status_bg", palette.muted, palette.status_bg),
            ("brand_fg/brand_bg", palette.brand_fg, palette.brand_bg),
            ("button_fg/button_bg", palette.button_fg, palette.button_bg),
            (
                "selected_fg/selected_bg",
                palette.selected_fg,
                palette.selected_bg,
            ),
            ("danger_fg/danger", palette.danger_fg, palette.danger),
            ("warning_fg/warning", palette.warning_fg, palette.warning),
            ("danger/bg", palette.danger, palette.bg),
            ("warning/bg", palette.warning, palette.bg),
            ("success/bg", palette.success, palette.bg),
            ("success/status_bg", palette.success, palette.status_bg),
        ];
        for (pair, fg, bg) in pairs {
            assert_aa(&format!("{} {pair}", palette.theme), fg, bg);
        }
    }
}
