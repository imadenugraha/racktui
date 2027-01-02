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
use racktui::forms::{ClickAction, PendingTransfer, SecretInput, UiCommand};
use racktui::model::VaultData;
use racktui::storage::{Config, Paths};
use racktui::ui_events::{AppEvent, FileEntry};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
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
        abort: None,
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

const WORDMARK: [&str; 5] = [
    r" ____       _      ____   _  __  _____   _   _   ___",
    r"|  _ \     / \    / ___| | |/ / |_   _| | | | | |_ _|",
    r"| |_) |   / _ \  | |     | ' /    | |   | | | |  | |",
    r"|  _ <   / ___ \ | |___  | . \    | |   | |_| |  | |",
    r"|_| \_\ /_/   \_\  \____| |_|\_\   |_|    \___/  |___|",
];
fn wordmark_width() -> usize {
    WORDMARK
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0)
}

fn has_wordmark(rows: &[String]) -> bool {
    WORDMARK
        .iter()
        .all(|line| rows.iter().any(|row| row.contains(line)))
}

fn rows_of(terminal: &Terminal<TestBackend>, height: u16) -> Vec<String> {
    (0..height)
        .map(|y| buffer_row(terminal.backend().buffer(), y))
        .collect()
}

fn find_row(rows: &[String], needle: &str) -> usize {
    rows.iter()
        .position(|row| row.contains(needle))
        .unwrap_or_else(|| panic!("missing {needle:?} in rows:\n{rows:#?}"))
}

fn text_col(row: &str, needle: &str) -> usize {
    let byte = row
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in row {row:?}"));
    row[..byte].chars().count()
}

fn assert_click_zones_disjoint_in_bounds(zones: &[(Rect, ClickAction)], width: u16, height: u16) {
    for (rect, _) in zones {
        assert!(
            rect.x + rect.width <= width && rect.y + rect.height <= height,
            "click zone out of bounds: {rect:?} in {width}x{height}"
        );
    }
    for (i, (a, _)) in zones.iter().enumerate() {
        for (b, _) in zones.iter().skip(i + 1) {
            let overlap = a.x < b.x + b.width
                && b.x < a.x + a.width
                && a.y < b.y + b.height
                && b.y < a.y + a.height;
            assert!(!overlap, "click zones overlap: {a:?} and {b:?}");
        }
    }
}

struct LockCase {
    name: &'static str,
    lock: LockUi,
    modal_title: &'static str,
}

fn lock_cases() -> Vec<LockCase> {
    vec![
        LockCase {
            name: "Password",
            lock: LockUi::Password {
                secret: SecretInput::default(),
                error: None,
            },
            modal_title: "Master password",
        },
        LockCase {
            name: "SetupEnter",
            lock: LockUi::SetupEnter {
                secret: SecretInput::default(),
                error: None,
            },
            modal_title: "New master password (min 12 chars)",
        },
        LockCase {
            name: "SetupConfirm",
            lock: LockUi::SetupConfirm {
                first: "x".into(),
                secret: SecretInput::default(),
                error: None,
            },
            modal_title: "Confirm master password",
        },
        LockCase {
            name: "BackupEnter",
            lock: LockUi::BackupEnter {
                secret: SecretInput::default(),
                error: None,
            },
            modal_title: "Backup Code",
        },
        LockCase {
            name: "BackupNew",
            lock: LockUi::BackupNew {
                data: VaultData::default(),
                secret: SecretInput::default(),
                error: None,
            },
            modal_title: "New master password (min 12 chars)",
        },
        LockCase {
            name: "BackupConfirm",
            lock: LockUi::BackupConfirm {
                data: VaultData::default(),
                first: "x".into(),
                secret: SecretInput::default(),
                error: None,
            },
            modal_title: "Confirm new master password",
        },
        LockCase {
            name: "ImportPath",
            lock: LockUi::ImportPath {
                input: String::new(),
                error: None,
            },
            modal_title: "Path to export file",
        },
        LockCase {
            name: "ImportPassphrase",
            lock: LockUi::ImportPassphrase {
                path: "x".into(),
                input: String::new(),
                error: None,
            },
            modal_title: "Export passphrase",
        },
        LockCase {
            name: "ImportNew",
            lock: LockUi::ImportNew {
                data: VaultData::default(),
                secret: SecretInput::default(),
                error: None,
            },
            modal_title: "New master password (min 12 chars)",
        },
        LockCase {
            name: "ImportConfirm",
            lock: LockUi::ImportConfirm {
                data: VaultData::default(),
                first: "x".into(),
                secret: SecretInput::default(),
                error: None,
            },
            modal_title: "Confirm new master password",
        },
        LockCase {
            name: "ImportReplace",
            lock: LockUi::ImportReplace {
                data: VaultData::default(),
                password: "x".into(),
                backup: None,
                error: None,
            },
            modal_title: "Replace Vault?",
        },
    ]
}

fn lock_screen_title(lock: &LockUi) -> &'static str {
    match lock {
        LockUi::Password { .. } => "Vault is locked",
        LockUi::SetupEnter { .. } | LockUi::SetupConfirm { .. } => "Create your vault",
        LockUi::BackupEnter { .. } | LockUi::BackupNew { .. } | LockUi::BackupConfirm { .. } => {
            "Unlock with backup code"
        }
        LockUi::ImportPath { .. }
        | LockUi::ImportPassphrase { .. }
        | LockUi::ImportNew { .. }
        | LockUi::ImportConfirm { .. }
        | LockUi::ImportReplace { .. } => "Import vault",
    }
}

#[test]
fn ascii_art_renders_centered_on_lock_screen() {
    let dir = TestDir::new("ascii-centered");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);
    let width = wordmark_width();
    let art_x = (100 - width as u16) / 2;
    let art_x_usize = art_x as usize;

    for case in lock_cases() {
        let name = case.name;
        let modal_title = case.modal_title;
        let screen_title = lock_screen_title(&case.lock);
        app.mode = Mode::Lock(case.lock);
        let terminal = draw(&mut app, 100, 30);
        let rows = rows_of(&terminal, 30);
        assert!(
            has_wordmark(&rows),
            "{name}: wordmark lines missing: {rows:#?}"
        );

        for (i, line) in WORDMARK.iter().enumerate() {
            let y = 4 + i;
            let actual: String = rows[y].chars().skip(art_x_usize).take(width).collect();
            let expected = format!("{line:<width$}");
            assert_eq!(
                actual, expected,
                "{name}: wordmark row {y} not centered at x={art_x}: {:?}",
                rows[y]
            );
        }
        for (y, row) in rows.iter().enumerate().take(9).skip(4) {
            let chars: Vec<char> = row.chars().collect();
            for (x, ch) in chars.iter().enumerate().skip(1).take(98) {
                if x < art_x_usize || x >= art_x_usize + width {
                    assert_eq!(
                        *ch, ' ',
                        "{name}: row {y} has non-art content at x={x}: {:?}",
                        row
                    );
                }
            }
        }
        let separator: String = rows[9].chars().skip(1).take(98).collect();
        assert!(
            separator.chars().all(|c| c == ' '),
            "{name}: row 9 must be a blank separator: {:?}",
            rows[9]
        );
        assert!(
            rows[10].contains(modal_title),
            "{name}: modal title {modal_title:?} missing at row 10: {:?}",
            rows[10]
        );
        assert!(
            !rows[..10].iter().any(|row| row.contains(modal_title)),
            "{name}: modal title must not appear above row 10"
        );
        assert!(
            rows[1].contains(screen_title),
            "{name}: screen title {screen_title:?} missing at row 1"
        );
        let expected_title_col = 2 + (96 - screen_title.chars().count()) / 2;
        assert!(
            text_col(&rows[1], screen_title).abs_diff(expected_title_col) <= 1,
            "{name}: screen title not centered: {:?}",
            rows[1]
        );
        assert_click_zones_disjoint_in_bounds(&app.click_zones, 100, 30);

        if name == "Password" {
            let cell = terminal.backend().buffer().cell((art_x + 1, 4)).unwrap();
            assert_eq!(cell.fg, Color::Rgb(0x58, 0xa6, 0xff));
            assert_eq!(cell.bg, Color::Rgb(0x0d, 0x11, 0x17));
            assert!(cell.modifier.contains(Modifier::BOLD));
        }

        if name == "ImportReplace" {
            assert!(rows[10].contains("Replace Vault?"));
            assert!(rows.iter().any(|row| row.contains("Replace Vault [y]")));
            assert!(rows.iter().any(|row| row.contains("Cancel [Esc]")));
            assert!(
                rows.iter()
                    .any(|row| row.contains("Import will replace the current Vault."))
            );
            assert!(
                rows.iter()
                    .any(|row| row
                        .contains("Rollback: copy the backup file back to the Vault path."))
            );
            assert!(
                app.click_zones
                    .iter()
                    .any(|(_, action)| matches!(action, ClickAction::LockReplaceConfirm))
            );
            assert!(
                app.click_zones
                    .iter()
                    .any(|(_, action)| matches!(action, ClickAction::LockCancel))
            );
        }
    }
}

#[test]
fn ascii_art_hides_at_minimum_viewport_without_covering_controls() {
    let dir = TestDir::new("ascii-min");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);

    for case in lock_cases() {
        let name = case.name;
        app.mode = Mode::Lock(case.lock);
        let terminal = draw(&mut app, 72, 20);
        let rows = rows_of(&terminal, 20);
        assert!(
            !has_wordmark(&rows),
            "{name}: wordmark must hide at 72x20: {rows:#?}"
        );
        assert!(
            !rows.iter().any(|row| row.contains('…')),
            "{name}: controls truncated at 72x20: {rows:#?}"
        );
        assert_click_zones_disjoint_in_bounds(&app.click_zones, 72, 20);

        match name {
            "Password" => {
                let hint = "Type or Paste | Enter: unlock | Ctrl+B backup | Ctrl+I import";
                let title_row = find_row(&rows, "Vault is locked");
                let modal_row = find_row(&rows, "Master password");
                let field_row = find_row(&rows, "> type or Ctrl+V paste");
                let hint_row = find_row(&rows, hint);
                let paste_row = find_row(&rows, "Paste [Ctrl+V]");
                let backup_row = find_row(&rows, "Use backup code [Ctrl+B]");
                let import_row = find_row(&rows, "Import vault [Ctrl+I]");
                let quit_row = find_row(&rows, "Quit [Ctrl+Q]");
                assert_ne!(title_row, modal_row);
                assert_ne!(title_row, field_row);
                assert_ne!(modal_row, field_row);
                assert_ne!(field_row, hint_row);
                for (label, row) in [
                    ("title", title_row),
                    ("modal", modal_row),
                    ("field", field_row),
                ] {
                    for (button, button_row) in [
                        ("Paste", paste_row),
                        ("backup", backup_row),
                        ("import", import_row),
                        ("Quit", quit_row),
                    ] {
                        assert_ne!(row, button_row, "Password {label} overlaps {button}");
                    }
                }
                for (button, button_row) in [
                    ("Paste", paste_row),
                    ("backup", backup_row),
                    ("import", import_row),
                    ("Quit", quit_row),
                ] {
                    assert_ne!(hint_row, button_row, "Password hint overlaps {button}");
                }
            }
            "SetupEnter" => {
                let title_row = find_row(&rows, "Create your vault");
                let modal_row = find_row(&rows, "New master password (min 12 chars)");
                let field_row = find_row(&rows, "> type or Ctrl+V paste");
                let generate_row = find_row(&rows, "Generate [Ctrl+G]");
                let quit_row = find_row(&rows, "Quit [Ctrl+Q]");
                let paste_row = find_row(&rows, "Paste [Ctrl+V]");
                assert_ne!(title_row, modal_row);
                assert_ne!(title_row, field_row);
                assert_ne!(modal_row, field_row);
                for (name, row) in [
                    ("Generate", generate_row),
                    ("Quit", quit_row),
                    ("Paste", paste_row),
                ] {
                    assert_ne!(title_row, row, "SetupEnter title overlaps {name}");
                    assert_ne!(modal_row, row, "SetupEnter modal overlaps {name}");
                    assert_ne!(field_row, row, "SetupEnter field overlaps {name}");
                }
            }
            _ => {}
        }
    }
}

#[test]
fn ascii_art_uses_active_theme_and_ascii_only() {
    let dir = TestDir::new("ascii-theme");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);
    app.mode = Mode::Lock(LockUi::Password {
        secret: SecretInput::default(),
        error: None,
    });

    let width = wordmark_width();
    let art_x = ((100 - width as u16) / 2) as usize;
    let dark = draw(&mut app, 100, 30);
    let dark_rows = rows_of(&dark, 30);
    assert!(has_wordmark(&dark_rows));
    for line in WORDMARK {
        assert!(line.is_ascii());
    }

    app.config.theme = "github-white".into();
    let light = draw(&mut app, 100, 30);
    let light_rows = rows_of(&light, 30);
    assert!(has_wordmark(&light_rows));
    assert_eq!(dark_rows[4..=8], light_rows[4..=8]);

    let dark_accent = Color::Rgb(0x58, 0xa6, 0xff);
    let dark_bg = Color::Rgb(0x0d, 0x11, 0x17);
    let light_accent = Color::Rgb(0x09, 0x69, 0xda);
    let light_bg = Color::Rgb(0xff, 0xff, 0xff);

    for y in 4..=8u16 {
        let line = WORDMARK[(y - 4) as usize];
        let line_width = line.chars().count();
        for x in art_x..art_x + width {
            let dark_cell = dark.backend().buffer().cell((x as u16, y)).unwrap();
            let light_cell = light.backend().buffer().cell((x as u16, y)).unwrap();
            assert!(
                dark_cell.symbol().is_ascii() && light_cell.symbol().is_ascii(),
                "non-ASCII art cell at ({x},{y}): {:?} / {:?}",
                dark_cell.symbol(),
                light_cell.symbol()
            );
            assert_eq!(dark_cell.symbol(), light_cell.symbol());
            if x - art_x < line_width {
                let expected: String = line.chars().nth(x - art_x).unwrap().to_string();
                assert_eq!(dark_cell.symbol(), expected, "art glyph at ({x},{y})");
                assert_eq!(dark_cell.fg, dark_accent);
                assert_eq!(dark_cell.bg, dark_bg);
                assert!(dark_cell.modifier.contains(Modifier::BOLD));
                assert_eq!(light_cell.fg, light_accent);
                assert_eq!(light_cell.bg, light_bg);
                assert!(light_cell.modifier.contains(Modifier::BOLD));
            } else {
                assert_eq!(dark_cell.symbol(), " ");
                assert_eq!(dark_cell.bg, dark_bg);
                assert_eq!(light_cell.bg, light_bg);
            }
        }
        let dark_art: String = dark_rows[y as usize]
            .chars()
            .skip(art_x)
            .take(width)
            .collect();
        let light_art: String = light_rows[y as usize]
            .chars()
            .skip(art_x)
            .take(width)
            .collect();
        let expected = format!("{:<width$}", line);
        assert_eq!(dark_art, expected, "art row {y}");
        assert_eq!(light_art, expected, "art row {y}");
    }
    assert_eq!(
        dark_rows
            .iter()
            .filter(|row| WORDMARK.iter().any(|line| row.contains(line)))
            .count(),
        WORDMARK.len()
    );
}

#[test]
fn ascii_art_respects_lock_scope() {
    let dir = TestDir::new("ascii-scope");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);

    let (unlocked, codes) = unlocked_data();
    app.mode = Mode::ShowCodes(CodesUi::new(codes, unlocked));
    let terminal = draw(&mut app, 100, 30);
    let rows = rows_of(&terminal, 30);
    assert!(!has_wordmark(&rows));

    let (unlocked, _) = unlocked_data();
    let main = main_mode(&mut app, unlocked);
    main.overlay = Overlay::None;
    let terminal = draw(&mut app, 100, 30);
    let rows = rows_of(&terminal, 30);
    assert!(!has_wordmark(&rows));

    let main = match &mut app.mode {
        Mode::Main(main) => main,
        _ => unreachable!(),
    };
    main.overlay = Overlay::Help;
    let terminal = draw(&mut app, 100, 30);
    let rows = rows_of(&terminal, 30);
    assert!(!has_wordmark(&rows));

    let main = match &mut app.mode {
        Mode::Main(main) => main,
        _ => unreachable!(),
    };
    main.overlay = Overlay::None;
    main.tabs.push(terminal_tab(1, "web-1 (deploy@10.0.0.5)"));
    main.active_tab = Some(0);
    main.terminal_focus = true;
    let terminal = draw(&mut app, 100, 30);
    let rows = rows_of(&terminal, 30);
    assert!(!has_wordmark(&rows));

    app.mode = Mode::Lock(LockUi::Password {
        secret: SecretInput::default(),
        error: None,
    });
    let terminal = draw(&mut app, 100, 30);
    let rows = rows_of(&terminal, 30);
    assert!(has_wordmark(&rows));
    assert!(!app.click_zones.is_empty());
    for (rect, _) in &app.click_zones {
        for y in 4..=8u16 {
            assert!(
                y < rect.y || y >= rect.y + rect.height,
                "click zone {rect:?} intersects art row {y}"
            );
        }
    }
    assert_click_zones_disjoint_in_bounds(&app.click_zones, 100, 30);
}

#[test]
fn help_overlay_keeps_terminal_guidance_visible_at_minimum_viewport() {
    let dir = TestDir::new("help-min");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);
    let (unlocked, _) = unlocked_data();
    let main = main_mode(&mut app, unlocked);
    main.overlay = Overlay::Help;

    let terminal = draw(&mut app, 72, 20);
    let rows = rows_of(&terminal, 20);
    let guidance_row = find_row(
        &rows,
        "Terminal selection: drag selects and copies; Ctrl+Shift+V pastes.",
    );
    let typing_row = find_row(&rows, "Typing returns to live view.");
    let close_row = find_row(&rows, "Close [Esc]");
    assert!(
        rows.iter()
            .any(|row| row.contains("Global: 1-4 modules | Ctrl+L lock | p password")),
        "global shortcuts missing at 72x20: {rows:#?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("Hosts: Enter connect")),
        "host shortcuts missing at 72x20: {rows:#?}"
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("Transfer: Ctrl+D disconnect | Esc cancel")),
        "transfer shortcuts missing at 72x20: {rows:#?}"
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("Terminal: Ctrl+B q close | Ctrl+B l lock")),
        "terminal shortcuts missing at 72x20: {rows:#?}"
    );
    assert!(
        !rows.iter().any(|row| row.contains('…')),
        "help guidance clipped: {rows:#?}"
    );
    assert!(
        typing_row > guidance_row,
        "typing guidance must follow drag guidance: {rows:#?}"
    );
    assert!(
        close_row > typing_row,
        "Close button must not overlap terminal guidance: {rows:#?}"
    );
    assert_click_zones_disjoint_in_bounds(&app.click_zones, 72, 20);

    let close_zone = app
        .click_zones
        .iter()
        .find(|(_, action)| matches!(action, ClickAction::HelpClose))
        .map(|(rect, _)| *rect)
        .expect("Close [Esc] click zone");
    app.handle_mouse(crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: close_zone.x + 1,
        row: close_zone.y,
        modifiers: KeyModifiers::NONE,
    });
    match &app.mode {
        Mode::Main(main) => assert!(matches!(main.overlay, Overlay::None)),
        _ => panic!("expected main"),
    }
}

#[test]
fn ascii_art_revalidates_on_resize() {
    let dir = TestDir::new("ascii-resize");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);
    app.mode = Mode::Lock(LockUi::Password {
        secret: SecretInput::default(),
        error: None,
    });

    for (width, height, visible) in [
        (100, 30, true),
        (100, 25, false),
        (100, 26, true),
        (72, 20, false),
    ] {
        let terminal = draw(&mut app, width, height);
        let rows = rows_of(&terminal, height);
        assert_eq!(
            has_wordmark(&rows),
            visible,
            "wordmark visibility at {width}x{height}: {rows:#?}"
        );
        if visible {
            assert_eq!(
                rows.iter()
                    .filter(|row| WORDMARK.iter().any(|line| row.contains(line)))
                    .count(),
                WORDMARK.len(),
                "wordmark rows at {width}x{height}"
            );
        } else {
            assert!(
                !rows
                    .iter()
                    .any(|row| WORDMARK.iter().any(|line| row.contains(line))),
                "wordmark must be absent at {width}x{height}: {rows:#?}"
            );
        }
        assert!(matches!(&app.mode, Mode::Lock(LockUi::Password { .. })));
    }
}

#[test]
fn readme_banner_matches_tui_wordmark() {
    let readme = include_str!("../../README.md");
    assert!(
        readme.starts_with("# Racktui\n\n```text\n"),
        "README must open with the banner text block"
    );
    let joined = WORDMARK.join("\n");
    assert!(
        readme.contains(&format!("```text\n{joined}\n```")),
        "README banner does not match TUI wordmark"
    );
    for line in WORDMARK {
        assert!(
            readme.contains(line),
            "README missing wordmark line: {line:?}"
        );
    }
}

#[test]
fn lock_password_hint_fits_without_truncation() {
    let dir = TestDir::new("lock-hint");
    let clipboard = FakeClipboard::new();
    let mut app = make_app(&dir, &clipboard);
    app.mode = Mode::Lock(LockUi::Password {
        secret: SecretInput::default(),
        error: None,
    });
    let terminal = draw(&mut app, 72, 20);
    let rows: Vec<String> = (0..20)
        .map(|y| buffer_row(terminal.backend().buffer(), y))
        .collect();
    let hint = "Type or Paste | Enter: unlock | Ctrl+B backup | Ctrl+I import";
    let row = rows
        .iter()
        .find(|row| row.contains("Enter: unlock"))
        .expect("password hint line");
    assert!(row.contains(hint), "truncated hint: {row:?}");
    assert!(!row.contains('…'));
    assert!(
        rows.iter()
            .any(|row| row.contains("Use backup code [Ctrl+B]"))
    );
    assert!(rows.iter().any(|row| row.contains("Import vault [Ctrl+I]")));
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
