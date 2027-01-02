use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use crate::ui_events::TerminalCmd;

use super::*;

impl App {
    pub(super) fn handle_prefix_key(&mut self, key: KeyEvent) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        main.clear_terminal_selection();
        match key.code {
            KeyCode::Char('l') => {
                self.lock();
                return;
            }
            KeyCode::Char('u') => {
                main.terminal_focus = false;
                return;
            }
            KeyCode::Char('q') => {
                if let Some(idx) = main.active_tab {
                    if idx < main.tabs.len() {
                        let tab = main.tabs.remove(idx);
                        if let Some(tx) = tab.cmd_tx {
                            let _ = tx.send(TerminalCmd::Close);
                        }
                        if main.tabs.is_empty() {
                            main.active_tab = None;
                            main.terminal_focus = false;
                        } else if idx >= main.tabs.len() {
                            main.active_tab = Some(main.tabs.len() - 1);
                        }
                    }
                }
                return;
            }
            KeyCode::Char('n') => {
                if !main.tabs.is_empty() {
                    let cur = main.active_tab.unwrap_or(0);
                    main.active_tab = Some((cur + 1) % main.tabs.len());
                    main.terminal_focus = true;
                }
                return;
            }
            KeyCode::Char('p') => {
                if !main.tabs.is_empty() {
                    let cur = main.active_tab.unwrap_or(0);
                    main.active_tab = Some((cur + main.tabs.len() - 1) % main.tabs.len());
                    main.terminal_focus = true;
                }
                return;
            }
            KeyCode::Char(c @ '1'..='9') => {
                let idx = (c as usize) - ('1' as usize);
                if idx < main.tabs.len() {
                    main.active_tab = Some(idx);
                    main.terminal_focus = true;
                }
                return;
            }
            KeyCode::Char('b') => {
                if main.terminal_focus {
                    self.send_terminal_data(vec![0x02]);
                }
                return;
            }
            KeyCode::Esc => return,
            _ => {}
        }
        if main.terminal_focus {
            self.send_terminal_data(vec![0x02]);
        }
    }

    pub(super) fn send_terminal_data(&mut self, data: Vec<u8>) {
        if let Mode::Main(main) = &mut self.mode {
            main.clear_terminal_selection();
            if let Some(idx) = main.active_tab {
                if let Some(tab) = main.tabs.get(idx) {
                    if let Some(tx) = &tab.cmd_tx {
                        let _ = tx.send(TerminalCmd::Data(data));
                    }
                }
            }
        }
    }

    pub(super) fn handle_terminal_key(&mut self, key: KeyEvent) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('b') {
            main.prefix_pending = true;
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('l') {
            // not intercepted; goes to remote as Ctrl+L
        }
        let bytes = key_to_terminal_bytes(key);
        if !bytes.is_empty() {
            if let Mode::Main(main) = &mut self.mode {
                if let Some(idx) = main.active_tab {
                    if let Some(tab) = main.tabs.get_mut(idx) {
                        tab.parser.screen_mut().set_scrollback(0);
                    }
                }
            }
            self.send_terminal_data(bytes);
        }
    }

    fn scroll_active_terminal(&mut self, delta: i32) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        main.clear_terminal_selection();
        let Some(idx) = main.active_tab else {
            return;
        };
        let Some(tab) = main.tabs.get_mut(idx) else {
            return;
        };
        let screen = tab.parser.screen_mut();
        let max = screen.scrollback_len();
        let cur = screen.scrollback();
        let next = if delta > 0 {
            (cur + delta as usize).min(max)
        } else {
            cur.saturating_sub((-delta) as usize)
        };
        screen.set_scrollback(next);
    }

    fn terminal_cell_pos(&self, mouse: &MouseEvent, clamp_to_area: bool) -> Option<TerminalPos> {
        let Mode::Main(main) = &self.mode else {
            return None;
        };
        let area = main.terminal_area;
        if area.width == 0 || area.height == 0 {
            return None;
        }
        if !clamp_to_area && !area.contains((mouse.column, mouse.row).into()) {
            return None;
        }
        let tab = main.active_tab.and_then(|idx| main.tabs.get(idx))?;
        let (rows, cols) = tab.parser.screen().size();
        let max_row = rows
            .get()
            .saturating_sub(1)
            .min(area.height.saturating_sub(1));
        let max_col = cols
            .get()
            .saturating_sub(1)
            .min(area.width.saturating_sub(1));
        let row = mouse.row.saturating_sub(area.y).min(max_row);
        let col = mouse.column.saturating_sub(area.x).min(max_col);
        Some(TerminalPos { row, col })
    }

    fn start_terminal_selection(&mut self, mouse: MouseEvent) {
        let Some(pos) = self.terminal_cell_pos(&mouse, false) else {
            return;
        };
        if let Mode::Main(main) = &mut self.mode {
            main.terminal_selection = Some(TerminalSelection {
                anchor: pos,
                focus: pos,
                dragging: true,
                moved: false,
            });
        }
    }

    fn drag_terminal_selection(&mut self, mouse: MouseEvent) {
        let Some(pos) = self.terminal_cell_pos(&mouse, true) else {
            return;
        };
        if let Mode::Main(main) = &mut self.mode
            && let Some(selection) = main.terminal_selection.as_mut()
            && selection.dragging
        {
            selection.focus = pos;
            selection.moved = true;
        }
    }

    fn finish_terminal_selection(&mut self, mouse: MouseEvent) {
        let Some(pos) = self.terminal_cell_pos(&mouse, true) else {
            return;
        };
        let text = {
            let Mode::Main(main) = &mut self.mode else {
                return;
            };
            let Some(mut selection) = main.terminal_selection else {
                return;
            };
            if !selection.dragging {
                return;
            }
            selection.focus = pos;
            selection.dragging = false;
            if !selection.moved {
                main.clear_terminal_selection();
                None
            } else {
                let Some(tab) = main.active_tab.and_then(|idx| main.tabs.get(idx)) else {
                    main.clear_terminal_selection();
                    return;
                };
                let text = selection.text(tab.parser.screen());
                if text.trim().is_empty() {
                    main.clear_terminal_selection();
                    None
                } else {
                    main.terminal_selection = Some(selection);
                    Some(text)
                }
            }
        };
        let Some(text) = text else {
            return;
        };
        let token = self.clipboard.copy(&text);
        self.pending_copy = Some(PendingCopy {
            token,
            target: CopyTarget::Main("Terminal Selection copied to clipboard; clears in 2 minutes"),
        });
        if let Mode::Main(main) = &mut self.mode {
            main.set_status("copying Terminal Selection...");
        }
    }

    pub(super) fn handle_terminal_mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.scroll_active_terminal(3);
                return;
            }
            MouseEventKind::ScrollDown => {
                self.scroll_active_terminal(-3);
                return;
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                self.drag_terminal_selection(mouse);
                return;
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.finish_terminal_selection(mouse);
                return;
            }
            MouseEventKind::Down(MouseButton::Left) => {}
            _ => return,
        }
        if let Mode::Main(main) = &mut self.mode {
            main.clear_terminal_selection();
        }
        let pos = (mouse.column, mouse.row);
        let zones = self.click_zones.clone();
        for (rect, action) in zones.iter().rev() {
            if rect.contains(pos.into()) {
                match action {
                    ClickAction::UiTab => {
                        if let Mode::Main(main) = &mut self.mode {
                            main.terminal_focus = false;
                            main.last_activity = Instant::now();
                        }
                    }
                    ClickAction::Tab(idx) => {
                        if let Mode::Main(main) = &mut self.mode {
                            if *idx < main.tabs.len() {
                                main.active_tab = Some(*idx);
                                main.terminal_focus = true;
                                main.last_activity = Instant::now();
                            }
                        }
                    }
                    _ => {}
                }
                return;
            }
        }
        self.start_terminal_selection(mouse);
    }
}

fn key_to_terminal_bytes(key: KeyEvent) -> Vec<u8> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let mut out = Vec::new();
    if alt {
        out.push(0x1b);
    }
    match key.code {
        KeyCode::Char(c) => {
            if ctrl {
                let b = (c.to_ascii_lowercase() as u8) & 0x1f;
                out.push(b);
            } else {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
        KeyCode::Enter => out.push(b'\r'),
        KeyCode::Backspace => out.push(0x7f),
        KeyCode::Tab => out.push(b'\t'),
        KeyCode::BackTab => out.extend_from_slice(b"\x1b[Z"),
        KeyCode::Esc => out.push(0x1b),
        KeyCode::Up => out.extend_from_slice(b"\x1b[A"),
        KeyCode::Down => out.extend_from_slice(b"\x1b[B"),
        KeyCode::Right => out.extend_from_slice(b"\x1b[C"),
        KeyCode::Left => out.extend_from_slice(b"\x1b[D"),
        KeyCode::Home => out.extend_from_slice(b"\x1b[H"),
        KeyCode::End => out.extend_from_slice(b"\x1b[F"),
        KeyCode::PageUp => out.extend_from_slice(b"\x1b[5~"),
        KeyCode::PageDown => out.extend_from_slice(b"\x1b[6~"),
        KeyCode::Delete => out.extend_from_slice(b"\x1b[3~"),
        KeyCode::Insert => out.extend_from_slice(b"\x1b[2~"),
        KeyCode::F(n) => {
            let seq = match n {
                1 => "\x1bOP",
                2 => "\x1bOQ",
                3 => "\x1bOR",
                4 => "\x1bOS",
                5 => "\x1b[15~",
                6 => "\x1b[17~",
                7 => "\x1b[18~",
                8 => "\x1b[19~",
                9 => "\x1b[20~",
                10 => "\x1b[21~",
                11 => "\x1b[23~",
                12 => "\x1b[24~",
                _ => "",
            };
            out.extend_from_slice(seq.as_bytes());
        }
        _ => {}
    }
    out
}
