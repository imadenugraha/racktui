use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::support::{FakeBackend, FakeClock};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use racktui::app::{App, MainState, Mode, TerminalTab, Unlocked};
use racktui::clipboard::{ClipboardBackend, ClipboardService};
use racktui::crypto::create_vault;
use racktui::forms::ClickAction;
use racktui::model::VaultData;
use racktui::storage::{Config, Paths};
use racktui::ui_events::{AppEvent, TerminalCmd};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use tokio::sync::mpsc;

const ACCENT_BG: Color = Color::Rgb(0x58, 0xa6, 0xff);

struct Harness {
    base: PathBuf,
    app: App,
    clock: FakeClock,
    backend: Arc<FakeBackend>,
    _rx: mpsc::UnboundedReceiver<AppEvent>,
}

impl Harness {
    fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "racktui-terminal-selection-{}-{}",
            std::process::id(),
            nanos
        ));
        let paths = Paths {
            config_dir: base.join("config"),
            data_dir: base.join("data"),
        };
        paths.ensure_dirs().unwrap();

        let clock = FakeClock::new();
        let backend = FakeBackend::available();
        let service = ClipboardService::new(
            vec![backend.clone() as Arc<dyn ClipboardBackend>],
            Box::new(clock.clone()),
        )
        .with_timeout(Duration::from_millis(200));
        let (tx, rx) = mpsc::unbounded_channel();
        let mut app = App::with_clipboard(
            paths,
            Config {
                auto_lock_secs: 0,
                ..Config::default()
            },
            tx,
            service,
        );
        let data = VaultData::default();
        let (envelope, key, _codes) = create_vault(&data, "correct horse battery").unwrap();
        std::fs::write(app.paths.vault(), envelope.to_bytes().unwrap()).unwrap();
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
            backend,
            _rx: rx,
        }
    }

    fn push_terminal(&mut self, id: u64, content: &[u8]) -> mpsc::UnboundedReceiver<TerminalCmd> {
        let mut parser = vt100::Parser::new(
            NonZeroU16::new(22).unwrap(),
            NonZeroU16::new(80).unwrap(),
            2000,
        );
        parser.process(content);
        let (tx, rx) = mpsc::unbounded_channel();
        if let Mode::Main(main) = &mut self.app.mode {
            main.tabs.push(TerminalTab {
                id,
                title: format!("tab-{id}"),
                cmd_tx: Some(tx),
                abort: None,
                parser,
                status: String::new(),
                error: None,
                closed: false,
            });
            main.active_tab = Some(main.tabs.len() - 1);
            main.terminal_focus = true;
        }
        rx
    }

    fn main_state(&self) -> &MainState {
        match &self.app.mode {
            Mode::Main(main) => main,
            _ => panic!("expected main mode"),
        }
    }

    fn status(&self) -> String {
        self.main_state().status.clone()
    }

    fn status_error(&self) -> bool {
        self.main_state().status_error
    }

    fn mouse(&mut self, kind: MouseEventKind, col: u16, row: u16) {
        self.app.handle_input(Event::Mouse(MouseEvent {
            kind,
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }));
    }

    fn drag(&mut self, start_col: u16, start_row: u16, end_col: u16, end_row: u16) {
        self.mouse(
            MouseEventKind::Down(MouseButton::Left),
            start_col,
            start_row,
        );
        self.mouse(MouseEventKind::Drag(MouseButton::Left), end_col, end_row);
        self.mouse(MouseEventKind::Up(MouseButton::Left), end_col, end_row);
    }

    fn pump_until(&mut self, mut condition: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            self.app.on_tick();
            if condition(self) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for app tick");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn pump_copy_success(&mut self, expected: &str) -> String {
        self.pump_until(|h| {
            h.backend.writes().iter().any(|text| text == expected)
                && !h.status_error()
                && h.status().contains("copied")
                && h.status().contains("2 minutes")
                && !h.status().contains(expected)
        });
        self.status()
    }

    fn click_zone(&mut self, matches_action: impl Fn(&ClickAction) -> bool) {
        let rect = self
            .app
            .click_zones
            .iter()
            .find(|(_, action)| matches_action(action))
            .map(|(rect, _)| *rect)
            .expect("click zone");
        self.mouse(MouseEventKind::Down(MouseButton::Left), rect.x + 1, rect.y);
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn draw(app: &mut App, width: u16, height: u16) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    terminal
}

fn cell_bg(terminal: &Terminal<TestBackend>, x: u16, y: u16) -> Color {
    terminal.backend().buffer().cell((x, y)).unwrap().bg
}

#[test]
fn terminal_drag_copies_linear_selection_through_clipboard_and_highlights_it() {
    let mut h = Harness::new();
    h.push_terminal(1, b"alpha beta\r\nsecond line");
    let _ = draw(&mut h.app, 80, 24);

    // Terminal view body starts at row 1, col 0.
    h.drag(6, 1, 10, 2);
    assert!(h.status().contains("copying Terminal Selection..."));
    assert!(!h.status().contains("beta"));
    assert!(!h.status().contains("second line"));
    let status = h.pump_copy_success("beta\nsecond line");
    assert!(status.contains("Terminal Selection"));
    assert!(!status.contains("beta"));
    assert!(!status.contains("second line"));
    assert_eq!(
        h.backend.writes().last().map(String::as_str),
        Some("beta\nsecond line")
    );

    let terminal = draw(&mut h.app, 80, 24);
    assert_eq!(cell_bg(&terminal, 6, 1), ACCENT_BG);
    assert_ne!(cell_bg(&terminal, 0, 1), ACCENT_BG);
}

#[test]
fn terminal_selection_copies_visible_scrollback_text() {
    let mut h = Harness::new();
    let mut content = String::new();
    for i in 0..25 {
        content.push_str(&format!("line{i:02}\r\n"));
    }
    h.push_terminal(1, content.as_bytes());
    let _ = draw(&mut h.app, 80, 24);
    h.mouse(MouseEventKind::ScrollUp, 0, 1);
    h.mouse(MouseEventKind::ScrollUp, 0, 1);
    let screen = h.main_state().tabs[0].parser.screen();
    assert!(screen.scrollback() > 0);
    assert_eq!(screen.scrollback(), screen.scrollback_len());

    h.drag(0, 1, 5, 1);
    h.pump_copy_success("line00");
}

#[test]
fn terminal_single_click_and_blank_drag_do_not_copy() {
    let mut h = Harness::new();
    h.push_terminal(1, b"alpha\r\n   \r\n   ");
    let _ = draw(&mut h.app, 80, 24);

    h.mouse(MouseEventKind::Down(MouseButton::Left), 0, 1);
    h.mouse(MouseEventKind::Up(MouseButton::Left), 0, 1);
    assert!(h.main_state().terminal_selection.is_none());

    // Blank cells below the single text row.
    h.mouse(MouseEventKind::Down(MouseButton::Left), 0, 6);
    h.mouse(MouseEventKind::Drag(MouseButton::Left), 5, 6);
    h.mouse(MouseEventKind::Up(MouseButton::Left), 5, 6);
    assert!(h.main_state().terminal_selection.is_none());

    // Blank drag spanning multiple rows.
    h.mouse(MouseEventKind::Down(MouseButton::Left), 0, 6);
    h.mouse(MouseEventKind::Drag(MouseButton::Left), 5, 7);
    h.mouse(MouseEventKind::Up(MouseButton::Left), 5, 7);
    assert!(h.main_state().terminal_selection.is_none());

    // Explicit whitespace cells spanning multiple rows.
    h.mouse(MouseEventKind::Down(MouseButton::Left), 0, 2);
    h.mouse(MouseEventKind::Drag(MouseButton::Left), 2, 3);
    h.mouse(MouseEventKind::Up(MouseButton::Left), 2, 3);
    assert!(h.main_state().terminal_selection.is_none());

    for _ in 0..5 {
        h.app.on_tick();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(h.backend.writes().is_empty());
}

#[test]
fn terminal_selection_clears_on_typing_wheel_paste_output_and_resize() {
    let mut h = Harness::new();
    h.push_terminal(1, b"alpha beta");
    let _ = draw(&mut h.app, 80, 24);

    let select_and_check = |h: &mut Harness| {
        h.drag(0, 1, 4, 1);
        h.pump_copy_success("alpha");
        let terminal = draw(&mut h.app, 80, 24);
        assert_eq!(cell_bg(&terminal, 0, 1), ACCENT_BG);
    };
    let assert_cleared = |h: &mut Harness| {
        let terminal = draw(&mut h.app, 80, 24);
        assert_ne!(cell_bg(&terminal, 0, 1), ACCENT_BG);
    };

    select_and_check(&mut h);
    h.mouse(MouseEventKind::ScrollDown, 0, 1);
    assert_cleared(&mut h);

    select_and_check(&mut h);
    h.app.handle_input(Event::Key(KeyEvent::new(
        KeyCode::Char('x'),
        KeyModifiers::NONE,
    )));
    assert_cleared(&mut h);

    select_and_check(&mut h);
    h.app.handle_input(Event::Paste("zz".into()));
    assert_cleared(&mut h);

    select_and_check(&mut h);
    h.app.handle_event(AppEvent::TerminalData {
        tab_id: 1,
        data: b"!".to_vec(),
    });
    assert_cleared(&mut h);

    select_and_check(&mut h);
    let terminal = draw(&mut h.app, 80, 20);
    assert_ne!(cell_bg(&terminal, 0, 1), ACCENT_BG);
}

#[test]
fn terminal_new_click_or_drag_clears_selection() {
    let mut h = Harness::new();
    h.push_terminal(1, b"alpha beta");
    let _ = draw(&mut h.app, 80, 24);

    h.drag(0, 1, 4, 1);
    h.pump_copy_success("alpha");
    let terminal = draw(&mut h.app, 80, 24);
    assert_eq!(cell_bg(&terminal, 0, 1), ACCENT_BG);

    // New click clears the previous highlight.
    h.mouse(MouseEventKind::Down(MouseButton::Left), 20, 1);
    h.mouse(MouseEventKind::Up(MouseButton::Left), 20, 1);
    assert!(h.main_state().terminal_selection.is_none());
    let terminal = draw(&mut h.app, 80, 24);
    assert_ne!(cell_bg(&terminal, 0, 1), ACCENT_BG);
    assert_eq!(h.backend.writes(), vec!["alpha".to_string()]);

    // New drag on blank cells replaces and clears the previous highlight.
    h.drag(0, 1, 4, 1);
    h.pump_copy_success("alpha");
    let terminal = draw(&mut h.app, 80, 24);
    assert_eq!(cell_bg(&terminal, 0, 1), ACCENT_BG);
    h.drag(0, 6, 3, 6);
    assert!(h.main_state().terminal_selection.is_none());
    let terminal = draw(&mut h.app, 80, 24);
    assert_ne!(cell_bg(&terminal, 0, 1), ACCENT_BG);
    assert_eq!(h.backend.writes().len(), 2);
}

#[test]
fn terminal_resize_below_minimum_clears_selection() {
    let mut h = Harness::new();
    h.push_terminal(1, b"alpha");
    let _ = draw(&mut h.app, 80, 24);

    h.drag(0, 1, 4, 1);
    h.pump_copy_success("alpha");
    let terminal = draw(&mut h.app, 80, 24);
    assert_eq!(cell_bg(&terminal, 0, 1), ACCENT_BG);

    let _ = draw(&mut h.app, 60, 16);
    assert!(h.main_state().terminal_selection.is_none());

    let terminal = draw(&mut h.app, 80, 24);
    assert_ne!(cell_bg(&terminal, 0, 1), ACCENT_BG);
}

#[test]
fn terminal_keyboard_tab_switch_clears_selection() {
    let mut h = Harness::new();
    h.push_terminal(1, b"alpha");
    h.push_terminal(2, b"beta");
    let _ = draw(&mut h.app, 80, 24);
    assert_eq!(h.main_state().active_tab, Some(1));

    h.drag(0, 1, 4, 1);
    h.pump_copy_success("beta");
    let terminal = draw(&mut h.app, 80, 24);
    assert_eq!(cell_bg(&terminal, 0, 1), ACCENT_BG);

    h.app.handle_input(Event::Key(KeyEvent::new(
        KeyCode::Char('b'),
        KeyModifiers::CONTROL,
    )));
    h.app.handle_input(Event::Key(KeyEvent::new(
        KeyCode::Char('p'),
        KeyModifiers::NONE,
    )));
    assert_eq!(h.main_state().active_tab, Some(0));
    assert!(h.main_state().terminal_selection.is_none());
    let terminal = draw(&mut h.app, 80, 24);
    assert_ne!(cell_bg(&terminal, 0, 1), ACCENT_BG);

    h.drag(0, 1, 4, 1);
    h.pump_copy_success("alpha");
    let terminal = draw(&mut h.app, 80, 24);
    assert_eq!(cell_bg(&terminal, 0, 1), ACCENT_BG);

    h.app.handle_input(Event::Key(KeyEvent::new(
        KeyCode::Char('b'),
        KeyModifiers::CONTROL,
    )));
    h.app.handle_input(Event::Key(KeyEvent::new(
        KeyCode::Char('2'),
        KeyModifiers::NONE,
    )));
    assert_eq!(h.main_state().active_tab, Some(1));
    assert!(h.main_state().terminal_selection.is_none());
    let terminal = draw(&mut h.app, 80, 24);
    assert_ne!(cell_bg(&terminal, 0, 1), ACCENT_BG);
}

#[test]
fn terminal_tab_and_ui_clicks_still_work_and_clear_selection() {
    let mut h = Harness::new();
    h.push_terminal(1, b"alpha");
    h.push_terminal(2, b"beta");
    let terminal = draw(&mut h.app, 80, 24);
    assert_eq!(terminal.backend().buffer().area.width, 80);
    assert_eq!(h.main_state().active_tab, Some(1));

    h.drag(0, 1, 4, 1);
    h.pump_copy_success("beta");
    let terminal = draw(&mut h.app, 80, 24);
    assert_eq!(cell_bg(&terminal, 0, 1), ACCENT_BG);
    h.click_zone(|action| matches!(action, ClickAction::Tab(0)));
    let main = h.main_state();
    assert!(main.terminal_focus);
    assert_eq!(main.active_tab, Some(0));
    assert!(main.terminal_selection.is_none());
    let terminal = draw(&mut h.app, 80, 24);
    assert_ne!(cell_bg(&terminal, 0, 1), ACCENT_BG);

    h.drag(0, 1, 4, 1);
    h.pump_copy_success("alpha");
    let terminal = draw(&mut h.app, 80, 24);
    assert_eq!(cell_bg(&terminal, 0, 1), ACCENT_BG);
    h.click_zone(|action| matches!(action, ClickAction::UiTab));
    assert!(!h.main_state().terminal_focus);
    assert!(h.main_state().terminal_selection.is_none());
    let _ = draw(&mut h.app, 80, 24);
    h.click_zone(|action| matches!(action, ClickAction::Tab(1)));
    assert!(h.main_state().terminal_focus);
    assert_eq!(h.main_state().active_tab, Some(1));
    let terminal = draw(&mut h.app, 80, 24);
    assert_ne!(cell_bg(&terminal, 0, 1), ACCENT_BG);
}

#[test]
fn terminal_selection_copy_clears_after_two_minutes_and_on_lock() {
    let mut h = Harness::new();
    h.push_terminal(1, b"alpha");
    let _ = draw(&mut h.app, 80, 24);

    h.drag(0, 1, 4, 1);
    h.pump_copy_success("alpha");
    assert_eq!(h.backend.clear_count(), 0);

    h.clock.advance(Duration::from_secs(119));
    h.app.on_tick();
    assert_eq!(h.backend.clear_count(), 0);

    h.clock.advance(Duration::from_secs(1));
    h.pump_until(|h| h.backend.clear_count() == 1 && h.status().contains("clipboard cleared"));
    assert!(!h.status().contains("alpha"));

    h.drag(0, 1, 4, 1);
    h.pump_copy_success("alpha");
    h.app.handle_input(Event::Key(KeyEvent::new(
        KeyCode::Char('b'),
        KeyModifiers::CONTROL,
    )));
    h.app.handle_input(Event::Key(KeyEvent::new(
        KeyCode::Char('l'),
        KeyModifiers::NONE,
    )));
    h.pump_until(|h| h.backend.clear_count() >= 2);
}

#[test]
fn terminal_selection_copy_clears_on_exit() {
    let mut h = Harness::new();
    h.push_terminal(1, b"alpha");
    let _ = draw(&mut h.app, 80, 24);

    h.drag(0, 1, 4, 1);
    h.pump_copy_success("alpha");
    assert_eq!(h.backend.clear_count(), 0);
    assert_eq!(h.backend.content(), Some("alpha".to_string()));

    h.app.shutdown();
    assert_eq!(h.backend.clear_count(), 1);
    assert_eq!(h.backend.content(), None);

    h.clock.advance(Duration::from_secs(120));
    h.app.on_tick();
    assert_eq!(h.backend.clear_count(), 1);
}

#[test]
fn terminal_selection_copy_failure_shows_non_secret_error() {
    let mut h = Harness::new();
    h.backend.set_fail_write(true);
    h.push_terminal(1, b"secret-token");
    let _ = draw(&mut h.app, 80, 24);

    h.drag(0, 1, 11, 1);
    h.pump_until(|h| h.status_error() && h.status().contains("clipboard copy failed"));
    assert!(!h.status().contains("secret-token"));

    h.clock.advance(Duration::from_secs(121));
    h.app.on_tick();
    assert_eq!(h.backend.clear_count(), 0);
}

#[test]
fn terminal_paste_wraps_only_when_remote_bracketed_paste_is_enabled() {
    let mut h = Harness::new();
    let mut rx = h.push_terminal(1, b"");
    let _ = draw(&mut h.app, 80, 24);

    h.app.handle_input(Event::Paste("echo hi".into()));
    assert!(matches!(
        rx.try_recv(),
        Ok(TerminalCmd::Data(bytes)) if bytes == b"echo hi"
    ));

    if let Mode::Main(main) = &mut h.app.mode {
        main.tabs[0].parser.process(b"\x1b[?2004h");
        assert!(main.tabs[0].parser.screen().bracketed_paste());
    }
    h.app.handle_input(Event::Paste("echo hi".into()));
    assert!(matches!(
        rx.try_recv(),
        Ok(TerminalCmd::Data(bytes)) if bytes == b"\x1b[200~echo hi\x1b[201~"
    ));

    h.app.handle_input(Event::Key(KeyEvent::new(
        KeyCode::Char('v'),
        KeyModifiers::CONTROL,
    )));
    assert!(matches!(
        rx.try_recv(),
        Ok(TerminalCmd::Data(bytes)) if bytes == [0x16]
    ));
}
