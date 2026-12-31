use std::num::NonZeroU16;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Gauge, Paragraph, Wrap};

use crate::app::*;
use crate::forms::*;
use crate::storage::Config;
use crate::ui_events::{FileEntry, TerminalCmd};

const MIN_WIDTH: u16 = 72;
const MIN_HEIGHT: u16 = 20;

const WORDMARK: [&str; 5] = [
    r" ____       _      ____   _  __  _____   _   _   ___",
    r"|  _ \     / \    / ___| | |/ / |_   _| | | | | |_ _|",
    r"| |_) |   / _ \  | |     | ' /    | |   | | | |  | |",
    r"|  _ <   / ___ \ | |___  | . \    | |   | |_| |  | |",
    r"|_| \_\ /_/   \_\  \____| |_|\_\   |_|    \___/  |___|",
];
const WORDMARK_MIN_HEIGHT: u16 = 26;
const WORDMARK_GAP_ROWS: u16 = 1;

fn wordmark_width() -> u16 {
    WORDMARK
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0) as u16
}

fn wordmark_visible(area: Rect) -> bool {
    area.width >= wordmark_width() && area.height >= WORDMARK_MIN_HEIGHT
}

fn wordmark_top(area: Rect, modal: Rect) -> Option<u16> {
    if !wordmark_visible(area) {
        return None;
    }
    let y = modal
        .y
        .saturating_sub(WORDMARK.len() as u16 + WORDMARK_GAP_ROWS);
    (y > area.y + 1).then_some(y)
}

fn render_lock_wordmark_above(frame: &mut Frame, area: Rect, modal: Rect, p: Palette) {
    let Some(y) = wordmark_top(area, modal) else {
        return;
    };
    let width = wordmark_width();
    let x = area.x + area.width.saturating_sub(width) / 2;
    let style = Style::default()
        .bg(p.bg)
        .fg(p.accent)
        .add_modifier(Modifier::BOLD);
    for (i, line) in WORDMARK.iter().enumerate() {
        frame.buffer_mut().set_string(x, y + i as u16, line, style);
    }
}

#[derive(Clone, Copy)]
struct Palette {
    bg: Color,
    accent: Color,
    accent_fg: Color,
    text: Color,
    muted: Color,
    border: Color,
    button_bg: Color,
    button_fg: Color,
    selected_inactive_bg: Color,
    selected_inactive_fg: Color,
    danger: Color,
    danger_fg: Color,
    warning: Color,
    warning_fg: Color,
    success: Color,
    status_bg: Color,
    status_fg: Color,
    brand_bg: Color,
    brand_fg: Color,
}

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[derive(Clone, Copy)]
enum ButtonKind {
    Normal,
    Primary,
    Danger,
    Warning,
}

impl ButtonKind {
    fn colors(self, p: &Palette) -> (Color, Color) {
        match self {
            ButtonKind::Normal => (p.button_bg, p.button_fg),
            ButtonKind::Primary => (p.accent, p.accent_fg),
            ButtonKind::Danger => (p.danger, p.danger_fg),
            ButtonKind::Warning => (p.warning, p.warning_fg),
        }
    }
}

impl Palette {
    fn github_dark() -> Self {
        Self {
            bg: rgb(0x0d1117),
            accent: rgb(0x58a6ff),
            accent_fg: rgb(0x000000),
            text: rgb(0xe6edf3),
            muted: rgb(0x8b949e),
            border: rgb(0x30363d),
            button_bg: rgb(0x21262d),
            button_fg: rgb(0xe6edf3),
            selected_inactive_bg: rgb(0x30363d),
            selected_inactive_fg: rgb(0xe6edf3),
            danger: rgb(0xf85149),
            danger_fg: rgb(0x000000),
            warning: rgb(0xd29922),
            warning_fg: rgb(0x000000),
            success: rgb(0x3fb950),
            status_bg: rgb(0x161b22),
            status_fg: rgb(0xe6edf3),
            brand_bg: rgb(0x010409),
            brand_fg: rgb(0x58a6ff),
        }
    }

    fn github_white() -> Self {
        Self {
            bg: rgb(0xffffff),
            accent: rgb(0x0969da),
            accent_fg: rgb(0xffffff),
            text: rgb(0x1f2328),
            muted: rgb(0x57606a),
            border: rgb(0xd0d7de),
            button_bg: rgb(0xeaeef2),
            button_fg: rgb(0x1f2328),
            selected_inactive_bg: rgb(0xd0d7de),
            selected_inactive_fg: rgb(0x1f2328),
            danger: rgb(0xcf222e),
            danger_fg: rgb(0xffffff),
            warning: rgb(0x9a6700),
            warning_fg: rgb(0xffffff),
            success: rgb(0x1a7f37),
            status_bg: rgb(0xf6f8fa),
            status_fg: rgb(0x1f2328),
            brand_bg: rgb(0xffffff),
            brand_fg: rgb(0x0969da),
        }
    }

    fn for_theme(theme: &str) -> Self {
        match theme {
            "github-white" => Self::github_white(),
            _ => Self::github_dark(),
        }
    }

    fn selected(&self, focused: bool) -> Style {
        if focused {
            Style::default()
                .bg(self.accent)
                .fg(self.accent_fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .bg(self.selected_inactive_bg)
                .fg(self.selected_inactive_fg)
        }
    }
}

fn centered_rect(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width).max(4);
    let h = height.min(area.height).max(3);
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}

fn modal_block(title: &str, p: Palette) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(p.accent))
        .title(format!(" {title} "))
        .title_style(Style::default().fg(p.accent).add_modifier(Modifier::BOLD))
}

fn clear_modal(frame: &mut Frame, rect: Rect, p: Palette) {
    frame.render_widget(Clear, rect);
    fill_rect(frame, rect, Style::default().bg(p.bg).fg(p.text));
}

fn truncate(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if s.chars().count() <= max {
        return s.to_string();
    }
    if max <= 1 {
        return "…".into();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

fn truncate_left(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if s.chars().count() <= max {
        return s.to_string();
    }
    if max <= 1 {
        return "…".into();
    }
    let skip = s.chars().count() - (max - 1);
    let mut out = String::from("…");
    out.extend(s.chars().skip(skip));
    out
}

fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let kb = bytes as f64 / 1024.0;
    if kb < 1024.0 {
        return format!("{kb:.1} KB");
    }
    let mb = kb / 1024.0;
    if mb < 1024.0 {
        return format!("{mb:.1} MB");
    }
    format!("{:.1} GB", mb / 1024.0)
}

fn duration_label(secs: u64) -> String {
    if secs == 0 {
        "off".into()
    } else if secs % 60 == 0 {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

fn fill_rect(frame: &mut Frame, rect: Rect, style: Style) {
    let buf = frame.buffer_mut();
    for y in rect.y..rect.y + rect.height {
        for x in rect.x..rect.x + rect.width {
            if let Some(cell) = buf.cell_mut(Position::new(x, y)) {
                cell.set_symbol(" ");
                cell.set_style(style);
            }
        }
    }
}

fn button(
    frame: &mut Frame,
    rect: Rect,
    label: &str,
    zones: &mut Vec<(Rect, ClickAction)>,
    action: ClickAction,
    kind: ButtonKind,
    p: Palette,
) {
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    let (bg, fg) = kind.colors(&p);
    let mut style = Style::default().bg(bg).fg(fg);
    if !matches!(kind, ButtonKind::Normal) {
        style = style.add_modifier(Modifier::BOLD);
    }
    fill_rect(frame, rect, style);
    let text = truncate(label, rect.width as usize);
    let len = text.chars().count() as u16;
    let x = rect.x + rect.width.saturating_sub(len) / 2;
    frame.buffer_mut().set_string(x, rect.y, &text, style);
    zones.push((rect, action));
}

fn render_error_line(frame: &mut Frame, rect: Rect, text: Option<&str>, p: Palette) {
    if let Some(t) = text {
        frame.render_widget(
            Paragraph::new(truncate(t, rect.width as usize))
                .style(Style::default().fg(p.danger).add_modifier(Modifier::BOLD)),
            rect,
        );
    }
}

fn render_buttons_row(
    frame: &mut Frame,
    area: Rect,
    y: u16,
    specs: &[(&str, u16, ClickAction, ButtonKind)],
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    let max_w = area.width.saturating_sub(2);
    if max_w == 0 || specs.is_empty() {
        return;
    }
    let gap = 2u16;
    let mut idx = 0;
    let mut row_y = y;
    while idx < specs.len() {
        if row_y + 1 > area.y + area.height {
            break;
        }
        let mut row: Vec<&(&str, u16, ClickAction, ButtonKind)> = Vec::new();
        let mut total = 0u16;
        while idx < specs.len() {
            let spec = &specs[idx];
            let add = if row.is_empty() {
                spec.1
            } else {
                total + gap + spec.1
            };
            if !row.is_empty() && add > max_w {
                break;
            }
            row.push(spec);
            total = add;
            idx += 1;
        }
        let mut x = area.x + area.width.saturating_sub(total) / 2;
        for (label, w, action, kind) in row {
            button(
                frame,
                Rect::new(x, row_y, *w, 1),
                label,
                zones,
                action.clone(),
                *kind,
                p,
            );
            x += *w + gap;
        }
        row_y += 1;
    }
}

impl App {
    pub fn render(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let p = Palette::for_theme(&self.config.theme);
        fill_rect(frame, area, Style::default().bg(p.bg).fg(p.text));
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            if let Mode::Main(main) = &mut self.mode {
                main.clear_terminal_selection();
                main.terminal_area = Rect::default();
            }
            let msg = format!(
                "Terminal too small\nCurrent: {}x{}\nMinimum: {}x{}\nResize the terminal to continue.",
                area.width, area.height, MIN_WIDTH, MIN_HEIGHT
            );
            frame.render_widget(
                Paragraph::new(msg)
                    .alignment(Alignment::Center)
                    .wrap(Wrap { trim: true })
                    .style(Style::default().bg(p.bg).fg(p.warning)),
                area,
            );
            self.click_zones.clear();
            return;
        }
        let mut zones: Vec<(Rect, ClickAction)> = Vec::new();
        match &mut self.mode {
            Mode::Lock(lock) => render_lock(frame, lock, &mut zones, p),
            Mode::ShowCodes(codes) => {
                render_codes_screen(frame, codes, &mut zones, p);
            }
            Mode::Main(main) => render_main(main, frame, &mut zones, &self.config, p),
        }
        self.click_zones = zones;
    }
}

fn render_lock(
    frame: &mut Frame,
    lock: &mut LockUi,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    let area = frame.area();
    frame.render_widget(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(p.border))
            .title(" racktui "),
        area,
    );
    let title = match lock {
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
    };
    frame.render_widget(
        Paragraph::new(title)
            .style(Style::default().fg(p.accent).add_modifier(Modifier::BOLD))
            .alignment(Alignment::Center),
        Rect::new(area.x + 2, area.y + 1, area.width.saturating_sub(4), 1),
    );
    match lock {
        LockUi::ImportPath { input, error } => {
            let modal = render_text_input_modal(
                frame,
                area,
                "Path to export file",
                input,
                false,
                error.as_deref(),
                "Enter: continue | Esc: back",
                "type a file path",
                p,
            );
            render_lock_wordmark_above(frame, area, modal, p);
            let y = modal.y + modal.height + 1;
            let specs = [
                (
                    "Paste [Ctrl+V]",
                    16,
                    ClickAction::SecretPaste,
                    ButtonKind::Normal,
                ),
                (
                    "Back [Esc]",
                    12,
                    ClickAction::LockCancel,
                    ButtonKind::Normal,
                ),
            ];
            render_buttons_row(frame, area, y, &specs, zones, p);
        }
        LockUi::ImportPassphrase { input, error, .. } => {
            let modal = render_text_input_modal(
                frame,
                area,
                "Export passphrase",
                input,
                true,
                error.as_deref(),
                "Enter: unlock export | Esc: back",
                "type passphrase (hidden)",
                p,
            );
            render_lock_wordmark_above(frame, area, modal, p);
            let y = modal.y + modal.height + 1;
            let specs = [
                (
                    "Paste [Ctrl+V]",
                    16,
                    ClickAction::SecretPaste,
                    ButtonKind::Normal,
                ),
                (
                    "Back [Esc]",
                    12,
                    ClickAction::LockCancel,
                    ButtonKind::Normal,
                ),
            ];
            render_buttons_row(frame, area, y, &specs, zones, p);
        }
        LockUi::ImportReplace { backup, error, .. } => {
            let mut modal = centered_rect(area, 70.min(area.width), 11);
            if wordmark_visible(area) {
                modal.y = modal.y.saturating_add(1);
            }
            clear_modal(frame, modal, p);
            render_lock_wordmark_above(frame, area, modal, p);
            frame.render_widget(modal_block("Replace Vault?", p), modal);
            let inner = Rect::new(
                modal.x + 2,
                modal.y + 1,
                modal.width.saturating_sub(4),
                modal.height.saturating_sub(2),
            );
            let mut lines = vec![
                Line::from("Import will replace the current Vault."),
                Line::from("New Backup Codes will be generated after import."),
                Line::from(""),
            ];
            if let Some(path) = backup {
                lines.push(Line::from(format!("Old Vault backup: {}", path.display())));
            } else {
                lines.push(Line::from("No existing Vault to back up."));
            }
            lines.push(Line::from(
                "Rollback: copy the backup file back to the Vault path.",
            ));
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
            if error.is_some() {
                render_error_line(
                    frame,
                    Rect::new(inner.x, modal.y + modal.height - 2, inner.width, 1),
                    error.as_deref(),
                    p,
                );
            }
            let specs = [
                (
                    "Replace Vault [y]",
                    17,
                    ClickAction::LockReplaceConfirm,
                    ButtonKind::Danger,
                ),
                (
                    "Cancel [Esc]",
                    14,
                    ClickAction::LockCancel,
                    ButtonKind::Normal,
                ),
            ];
            render_buttons_row(frame, area, modal.y + modal.height + 1, &specs, zones, p);
        }
        other => {
            let (prompt, secret, error, hint, can_generate) = match other {
                LockUi::Password { secret, error } => (
                    "Master password",
                    secret,
                    error,
                    "Type or Paste | Enter: unlock | Ctrl+B backup | Ctrl+I import",
                    false,
                ),
                LockUi::SetupEnter { secret, error } => (
                    "New master password (min 12 chars)",
                    secret,
                    error,
                    "Type, Paste [Ctrl+V], or Generate [Ctrl+G] | Enter: continue",
                    true,
                ),
                LockUi::SetupConfirm { secret, error, .. } => (
                    "Confirm master password",
                    secret,
                    error,
                    "Type, Paste [Ctrl+V], or Copy [Ctrl+Y] | Enter: confirm",
                    false,
                ),
                LockUi::BackupEnter { secret, error } => (
                    "Backup Code",
                    secret,
                    error,
                    "Type or Paste [Ctrl+V] | Enter: unlock | Esc: back",
                    false,
                ),
                LockUi::BackupNew { secret, error, .. } => (
                    "New master password (min 12 chars)",
                    secret,
                    error,
                    "Type, Paste [Ctrl+V], or Generate [Ctrl+G] | Enter: continue",
                    true,
                ),
                LockUi::BackupConfirm { secret, error, .. } => (
                    "Confirm new master password",
                    secret,
                    error,
                    "Type, Paste [Ctrl+V], or Copy [Ctrl+Y] | Enter: confirm",
                    false,
                ),
                LockUi::ImportNew { secret, error, .. } => (
                    "New master password (min 12 chars)",
                    secret,
                    error,
                    "Type, Paste [Ctrl+V], or Generate [Ctrl+G] | Enter: continue",
                    true,
                ),
                LockUi::ImportConfirm { secret, error, .. } => (
                    "Confirm new master password",
                    secret,
                    error,
                    "Type, Paste [Ctrl+V], or Copy [Ctrl+Y] | Enter: confirm",
                    false,
                ),
                _ => unreachable!(),
            };
            let generated = secret.generated;
            let modal = render_text_input_modal(
                frame,
                area,
                prompt,
                &secret.text,
                !generated,
                error.as_deref(),
                hint,
                "type or Ctrl+V paste",
                p,
            );
            render_lock_wordmark_above(frame, area, modal, p);
            let y = modal.y + modal.height + 1;
            if y + 1 > area.y + area.height {
                return;
            }
            let mut specs: Vec<(&str, u16, ClickAction, ButtonKind)> = vec![(
                "Paste [Ctrl+V]",
                16,
                ClickAction::SecretPaste,
                ButtonKind::Normal,
            )];
            if can_generate {
                specs.push((
                    "Generate [Ctrl+G]",
                    19,
                    ClickAction::SecretGenerate,
                    ButtonKind::Primary,
                ));
            }
            if generated {
                specs.push((
                    "Copy [Ctrl+Y]",
                    15,
                    ClickAction::SecretCopy,
                    ButtonKind::Normal,
                ));
            }
            match other {
                LockUi::Password { .. } => {
                    specs.push((
                        "Use backup code [Ctrl+B]",
                        26,
                        ClickAction::LockBackup,
                        ButtonKind::Normal,
                    ));
                    specs.push((
                        "Import vault [Ctrl+I]",
                        23,
                        ClickAction::LockImport,
                        ButtonKind::Normal,
                    ));
                    specs.push((
                        "Quit [Ctrl+Q]",
                        15,
                        ClickAction::LockQuit,
                        ButtonKind::Normal,
                    ));
                }
                LockUi::SetupEnter { .. } | LockUi::SetupConfirm { .. } => {
                    specs.push((
                        "Quit [Ctrl+Q]",
                        15,
                        ClickAction::LockQuit,
                        ButtonKind::Normal,
                    ));
                }
                _ => {
                    specs.push((
                        "Back [Esc]",
                        12,
                        ClickAction::LockCancel,
                        ButtonKind::Normal,
                    ));
                }
            }
            render_buttons_row(frame, area, y, &specs, zones, p);
        }
    }
}

fn render_text_input_modal(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    input: &str,
    masked: bool,
    error: Option<&str>,
    hint: &str,
    placeholder: &str,
    p: Palette,
) -> Rect {
    let modal = centered_rect(area, 70, 9);
    clear_modal(frame, modal, p);
    frame.render_widget(modal_block(title, p), modal);
    let inner = Rect::new(
        modal.x + 2,
        modal.y + 1,
        modal.width.saturating_sub(4),
        modal.height.saturating_sub(2),
    );
    let shown = if masked {
        "•".repeat(input.chars().count())
    } else {
        input.to_string()
    };
    let line = if shown.is_empty() {
        Line::from(vec![
            Span::styled(
                "> ",
                Style::default().fg(p.accent).add_modifier(Modifier::BOLD),
            ),
            Span::styled(placeholder, Style::default().fg(p.muted)),
        ])
    } else {
        Line::from(vec![
            Span::styled(
                "> ",
                Style::default().fg(p.accent).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                truncate(&shown, inner.width.saturating_sub(3) as usize),
                Style::default().fg(p.text),
            ),
        ])
    };
    frame.render_widget(
        Paragraph::new(line),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    render_error_line(
        frame,
        Rect::new(inner.x, inner.y + 2, inner.width, 1),
        error,
        p,
    );
    frame.render_widget(
        Paragraph::new(hint)
            .wrap(Wrap { trim: true })
            .style(Style::default().fg(p.muted)),
        Rect::new(inner.x, inner.y + 4, inner.width, 2),
    );
    modal
}

fn render_backup_codes_card(
    frame: &mut Frame,
    area: Rect,
    codes: &[String],
    selected: usize,
    feedback: Option<&(String, bool)>,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    let width = 46.min(area.width.saturating_sub(2)).max(40);
    let height = 14.min(area.height.saturating_sub(4)).max(10);
    let modal = centered_rect(area, width, height);
    clear_modal(frame, modal, p);
    frame.render_widget(modal_block("backup codes", p), modal);
    let inner = Rect::new(
        modal.x + 2,
        modal.y + 1,
        modal.width.saturating_sub(4),
        modal.height.saturating_sub(2),
    );
    frame.render_widget(
        Paragraph::new(truncate(
            "Shown once. Store offline. Single-use.",
            inner.width as usize,
        ))
        .style(Style::default().fg(p.muted)),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    let list_y = inner.y + 1;
    let row_h = inner.height.saturating_sub(2);
    for (i, code) in codes.iter().enumerate() {
        let i_u16 = i as u16;
        if i_u16 >= row_h {
            break;
        }
        let y = list_y + i_u16;
        let is_selected = i == selected.min(codes.len().saturating_sub(1));
        let marker = if is_selected { ">" } else { " " };
        let text = format!("{marker} {:>2}. {code}", i + 1);
        let style = if is_selected {
            p.selected(true)
        } else {
            Style::default().fg(p.text)
        };
        let row = Rect::new(inner.x, y, inner.width, 1);
        frame.render_widget(
            Paragraph::new(truncate(&text, inner.width as usize)).style(style),
            row,
        );
        zones.push((row, ClickAction::CodesSelect(i)));
    }
    let button_y = modal.y + modal.height + 1;
    let specs = [
        (
            "Copy code [c]",
            15,
            ClickAction::CodesCopySelected,
            ButtonKind::Normal,
        ),
        (
            "Copy all [a]",
            13,
            ClickAction::CodesCopyAll,
            ButtonKind::Normal,
        ),
        (
            "Continue [Enter]",
            17,
            ClickAction::CodesContinue,
            ButtonKind::Primary,
        ),
    ];
    render_buttons_row(frame, area, button_y, &specs, zones, p);
    if let Some((text, error)) = feedback
        && inner.height > 0
    {
        let style = if *error {
            Style::default().fg(p.danger).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(p.muted)
        };
        frame.render_widget(
            Paragraph::new(truncate(text, inner.width as usize)).style(style),
            Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1),
        );
    }
}

fn render_codes_screen(
    frame: &mut Frame,
    ui: &mut CodesUi,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    render_backup_codes_card(
        frame,
        frame.area(),
        &ui.codes,
        ui.selected,
        ui.feedback.as_ref(),
        zones,
        p,
    );
}

fn render_main(
    main: &mut MainState,
    frame: &mut Frame,
    zones: &mut Vec<(Rect, ClickAction)>,
    config: &Config,
    p: Palette,
) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(area);
    let top = chunks[0];
    let body = chunks[1];
    let bottom = chunks[2];

    render_top_bar(main, frame, top, zones, p);

    if main.terminal_focus {
        render_terminal_view(main, frame, body, p);
    } else {
        render_ui_body(main, frame, body, zones, config, p);
    }

    // Status bar.
    let (mut hints, scrollback) = if main.terminal_focus {
        let sb = main
            .active_tab
            .and_then(|i| main.tabs.get(i))
            .map(|t| t.parser.screen().scrollback())
            .unwrap_or(0);
        (
            "Ctrl+B u: UI · Ctrl+B n/p: tab · Ctrl+B q: close · Ctrl+B l: lock".to_string(),
            sb,
        )
    } else {
        ("? help  Ctrl+L lock".to_string(), 0)
    };
    if scrollback > 0 {
        hints = format!("scrollback {scrollback} (wheel down to live) | {hints}");
    }
    render_status_bar(frame, bottom, &main.status, main.status_error, &hints, p);

    if !matches!(main.overlay, Overlay::None) {
        zones.clear();
    }
    render_overlay(main, frame, area, zones, p);
}

fn render_status_bar(
    frame: &mut Frame,
    rect: Rect,
    message: &str,
    error: bool,
    hints: &str,
    p: Palette,
) {
    let (bg, fg) = if error {
        (p.danger, p.danger_fg)
    } else {
        (p.status_bg, p.status_fg)
    };
    fill_rect(frame, rect, Style::default().bg(bg).fg(fg));
    let full = truncate(&format!(" {message}"), rect.width as usize);
    let hint_text = format!("{hints} ");
    let hint_w = hint_text.chars().count() as u16;
    let msg_w = full.chars().count() as u16;
    if !error && hint_w + msg_w + 3 <= rect.width {
        frame
            .buffer_mut()
            .set_string(rect.x, rect.y, &full, Style::default().bg(bg).fg(fg));
        let hx = rect.x + rect.width - hint_w;
        frame
            .buffer_mut()
            .set_string(hx, rect.y, &hint_text, Style::default().bg(bg).fg(p.muted));
    } else {
        frame.buffer_mut().set_string(
            rect.x,
            rect.y,
            &truncate(&format!(" {message}"), rect.width as usize),
            Style::default().bg(bg).fg(fg).add_modifier(if error {
                Modifier::BOLD
            } else {
                Modifier::empty()
            }),
        );
    }
}

fn render_top_bar(
    main: &MainState,
    frame: &mut Frame,
    area: Rect,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    fill_rect(
        frame,
        area,
        Style::default().bg(p.status_bg).fg(p.status_fg),
    );
    let mut x = area.x;
    let brand = " racktui ";
    let brand_w = brand.chars().count() as u16;
    if x + brand_w <= area.x + area.width {
        frame.buffer_mut().set_string(
            x,
            area.y,
            brand,
            Style::default()
                .bg(p.brand_bg)
                .fg(p.brand_fg)
                .add_modifier(Modifier::BOLD),
        );
        zones.push((Rect::new(x, area.y, brand_w, 1), ClickAction::UiTab));
        x += brand_w;
    }
    let ui_label = " UI ";
    let ui_w = ui_label.chars().count() as u16;
    if x + ui_w <= area.x + area.width {
        let style = if main.terminal_focus {
            Style::default().bg(p.status_bg).fg(p.status_fg)
        } else {
            Style::default()
                .bg(p.accent)
                .fg(p.accent_fg)
                .add_modifier(Modifier::BOLD)
        };
        frame.buffer_mut().set_string(x, area.y, ui_label, style);
        zones.push((Rect::new(x, area.y, ui_w, 1), ClickAction::UiTab));
        x += ui_w;
    }
    for (i, tab) in main.tabs.iter().enumerate() {
        let base = if tab.error.is_some() {
            format!("! {} ", tab.title)
        } else if tab.closed {
            format!("{} [closed] ", tab.title)
        } else {
            format!("{} ", tab.title)
        };
        let w = base.chars().count() as u16;
        if x + w > area.x + area.width {
            break;
        }
        let active = main.terminal_focus && main.active_tab == Some(i);
        let style = if active {
            Style::default()
                .bg(p.accent)
                .fg(p.accent_fg)
                .add_modifier(Modifier::BOLD)
        } else if tab.error.is_some() {
            Style::default()
                .bg(p.danger)
                .fg(p.danger_fg)
                .add_modifier(Modifier::BOLD)
        } else if tab.closed {
            Style::default().bg(p.bg).fg(p.muted)
        } else {
            Style::default().bg(p.status_bg).fg(p.status_fg)
        };
        frame.buffer_mut().set_string(x, area.y, &base, style);
        zones.push((Rect::new(x, area.y, w, 1), ClickAction::Tab(i)));
        x += w;
    }
}

fn render_ui_body(
    main: &mut MainState,
    frame: &mut Frame,
    body: Rect,
    zones: &mut Vec<(Rect, ClickAction)>,
    config: &Config,
    p: Palette,
) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(16), Constraint::Min(20)])
        .split(body);
    let side = cols[0];
    let content = cols[1];
    render_sidebar(main, frame, side, zones, config, p);

    let action_h = action_rows_needed(main, content.width);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(action_h)])
        .split(content);
    let content_area = rows[0];
    let action_area = rows[1];
    match main.module {
        0 => render_hosts(main, frame, content_area, zones, p),
        1 => render_keys(main, frame, content_area, zones, p),
        2 => render_tunnels(main, frame, content_area, zones, p),
        3 => render_transfer(main, frame, content_area, zones, p),
        _ => {}
    }
    render_action_bar(main, frame, action_area, zones, p);
}

fn render_sidebar(
    main: &MainState,
    frame: &mut Frame,
    side: Rect,
    zones: &mut Vec<(Rect, ClickAction)>,
    config: &Config,
    p: Palette,
) {
    frame.render_widget(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(p.border))
            .title(" modules "),
        side,
    );
    let inner = Rect::new(
        side.x + 1,
        side.y + 1,
        side.width.saturating_sub(2),
        side.height.saturating_sub(2),
    );
    let items = [
        ("Hosts", main.data.hosts.len()),
        ("Keys", main.data.keys.len()),
        ("Tunnels", main.data.tunnels.len()),
        ("Transfer", 0),
    ];
    for (i, (name, count)) in items.iter().enumerate() {
        let y = inner.y + i as u16;
        if y >= inner.y + inner.height {
            break;
        }
        let rect = Rect::new(inner.x, y, inner.width, 1);
        let selected = main.module == i;
        let label = if i == 3 {
            format!("{} {}", if selected { ">" } else { " " }, name)
        } else {
            format!("{} {} ({})", if selected { ">" } else { " " }, name, count)
        };
        let style = if selected {
            p.selected(true)
        } else {
            Style::default().fg(p.text)
        };
        frame.render_widget(
            Paragraph::new(truncate(&label, inner.width as usize)).style(style),
            rect,
        );
        zones.push((rect, ClickAction::Sidebar(i)));
    }

    if inner.height >= 12 {
        let buttons = [
            (
                "Password [p]".to_string(),
                ClickAction::Cmd(UiCommand::PasswordChange),
            ),
            ("Export".to_string(), ClickAction::Cmd(UiCommand::Export)),
            (
                "Lock [Ctrl+L]".to_string(),
                ClickAction::Cmd(UiCommand::Lock),
            ),
            ("Help [?]".to_string(), ClickAction::Cmd(UiCommand::Help)),
            ("Quit [q]".to_string(), ClickAction::Cmd(UiCommand::Quit)),
        ];
        let start_y = inner.y + inner.height - buttons.len() as u16;
        let note_y = start_y.saturating_sub(1);
        if note_y > inner.y + 4 {
            frame.render_widget(
                Paragraph::new(format!(
                    "auto-lock {}",
                    duration_label(config.auto_lock_secs)
                ))
                .style(Style::default().fg(p.muted)),
                Rect::new(inner.x, note_y, inner.width, 1),
            );
        }
        for (i, (label, action)) in buttons.into_iter().enumerate() {
            let y = start_y + i as u16;
            button(
                frame,
                Rect::new(inner.x, y, inner.width, 1),
                &label,
                zones,
                action,
                ButtonKind::Normal,
                p,
            );
        }
    }
}

struct ActionSpec {
    label: &'static str,
    cmd: UiCommand,
    kind: ButtonKind,
}

fn action_specs(main: &MainState) -> Vec<ActionSpec> {
    let normal = ButtonKind::Normal;
    let primary = ButtonKind::Primary;
    match main.module {
        0 => {
            if main.folder_focus {
                let mut v = vec![ActionSpec {
                    label: "New folder [f]",
                    cmd: UiCommand::HostNewFolder,
                    kind: normal,
                }];
                if main.selected_folder.is_some() {
                    v.push(ActionSpec {
                        label: "Rename [r]",
                        cmd: UiCommand::HostFolderRename,
                        kind: normal,
                    });
                    v.push(ActionSpec {
                        label: "Delete [x]",
                        cmd: UiCommand::HostFolderDelete,
                        kind: normal,
                    });
                }
                v.push(ActionSpec {
                    label: "New host [n]",
                    cmd: UiCommand::HostNew,
                    kind: primary,
                });
                v.push(ActionSpec {
                    label: "Filter [/]",
                    cmd: UiCommand::HostFilter,
                    kind: normal,
                });
                v
            } else {
                vec![
                    ActionSpec {
                        label: "Connect [Enter]",
                        cmd: UiCommand::HostConnect,
                        kind: primary,
                    },
                    ActionSpec {
                        label: "SFTP [s]",
                        cmd: UiCommand::HostSftp,
                        kind: normal,
                    },
                    ActionSpec {
                        label: "New [n]",
                        cmd: UiCommand::HostNew,
                        kind: normal,
                    },
                    ActionSpec {
                        label: "Edit [e]",
                        cmd: UiCommand::HostEdit,
                        kind: normal,
                    },
                    ActionSpec {
                        label: "Delete [d]",
                        cmd: UiCommand::HostDelete,
                        kind: normal,
                    },
                    ActionSpec {
                        label: "Reveal [r]",
                        cmd: UiCommand::HostReveal,
                        kind: normal,
                    },
                    ActionSpec {
                        label: "Copy [y]",
                        cmd: UiCommand::HostCopyPassword,
                        kind: normal,
                    },
                    ActionSpec {
                        label: "Filter [/]",
                        cmd: UiCommand::HostFilter,
                        kind: normal,
                    },
                ]
            }
        }
        1 => vec![
            ActionSpec {
                label: "Generate [n]",
                cmd: UiCommand::KeyGenerate,
                kind: primary,
            },
            ActionSpec {
                label: "Import [i]",
                cmd: UiCommand::KeyImport,
                kind: normal,
            },
            ActionSpec {
                label: "Reveal [r]",
                cmd: UiCommand::KeyReveal,
                kind: normal,
            },
            ActionSpec {
                label: "Copy public [c]",
                cmd: UiCommand::KeyCopyPublic,
                kind: normal,
            },
            ActionSpec {
                label: "Copy private [y]",
                cmd: UiCommand::KeyCopyPrivate,
                kind: normal,
            },
            ActionSpec {
                label: "Delete [d]",
                cmd: UiCommand::KeyDelete,
                kind: normal,
            },
        ],
        2 => vec![
            ActionSpec {
                label: "Start/Stop [Enter]",
                cmd: UiCommand::TunnelToggle,
                kind: primary,
            },
            ActionSpec {
                label: "New [n]",
                cmd: UiCommand::TunnelNew,
                kind: normal,
            },
            ActionSpec {
                label: "Edit [e]",
                cmd: UiCommand::TunnelEdit,
                kind: normal,
            },
            ActionSpec {
                label: "Delete [d]",
                cmd: UiCommand::TunnelDelete,
                kind: normal,
            },
        ],
        3 => {
            let connected = main.transfer.handle.is_some() || main.transfer.connecting;
            let mut actions = vec![if connected {
                ActionSpec {
                    label: "Disconnect [Ctrl+D]",
                    cmd: UiCommand::TransferDisconnect,
                    kind: normal,
                }
            } else {
                ActionSpec {
                    label: "Connect [c]",
                    cmd: UiCommand::TransferConnect,
                    kind: primary,
                }
            }];
            actions.extend([
                ActionSpec {
                    label: "Upload [u]",
                    cmd: UiCommand::TransferUpload,
                    kind: normal,
                },
                ActionSpec {
                    label: "Download [d]",
                    cmd: UiCommand::TransferDownload,
                    kind: normal,
                },
                ActionSpec {
                    label: "Mkdir [m]",
                    cmd: UiCommand::TransferMkdir,
                    kind: normal,
                },
                ActionSpec {
                    label: "Rename [r]",
                    cmd: UiCommand::TransferRename,
                    kind: normal,
                },
                ActionSpec {
                    label: "Delete [x]",
                    cmd: UiCommand::TransferDelete,
                    kind: normal,
                },
                ActionSpec {
                    label: "Pane [Tab]",
                    cmd: UiCommand::TransferSwitchPane,
                    kind: normal,
                },
                ActionSpec {
                    label: "Cancel [Esc]",
                    cmd: UiCommand::TransferCancel,
                    kind: normal,
                },
            ]);
            actions
        }
        _ => Vec::new(),
    }
}

fn action_rows_needed(main: &MainState, width: u16) -> u16 {
    let mut row = 1u16;
    let mut x = 0u16;
    for spec in action_specs(main) {
        let w = spec.label.chars().count() as u16;
        if x > 0 && x + w > width {
            row += 1;
            x = 0;
        }
        x += w + 1;
    }
    row.min(2)
}

fn render_action_bar(
    main: &MainState,
    frame: &mut Frame,
    rect: Rect,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    let mut x = rect.x;
    let mut y = rect.y;
    for spec in action_specs(main) {
        let w = spec.label.chars().count() as u16;
        if x > rect.x && x + w > rect.x + rect.width {
            y += 1;
            x = rect.x;
        }
        if y >= rect.y + rect.height || x + w > rect.x + rect.width {
            break;
        }
        button(
            frame,
            Rect::new(x, y, w, 1),
            spec.label,
            zones,
            ClickAction::Cmd(spec.cmd),
            spec.kind,
            p,
        );
        x += w + 1;
    }
}

fn empty_state(frame: &mut Frame, area: Rect, title: &str, hint: &str, p: Palette) {
    let lines = vec![
        Line::from(Span::styled(
            title,
            Style::default().fg(p.text).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(hint.to_string(), Style::default().fg(p.muted))),
    ];
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

fn render_hosts(
    main: &mut MainState,
    frame: &mut Frame,
    area: Rect,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    if area.width >= 86 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(20),
                Constraint::Percentage(45),
                Constraint::Min(24),
            ])
            .split(area);
        render_folders(main, frame, cols[0], zones, p);
        render_host_list(main, frame, cols[1], zones, p);
        render_host_details(main, frame, cols[2], p);
    } else {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(18), Constraint::Min(20)])
            .split(area);
        render_folders(main, frame, cols[0], zones, p);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(5), Constraint::Length(10)])
            .split(cols[1]);
        render_host_list(main, frame, rows[0], zones, p);
        render_host_details(main, frame, rows[1], p);
    }
}

fn render_folders(
    main: &mut MainState,
    frame: &mut Frame,
    rect: Rect,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(if main.folder_focus {
            Style::default().fg(p.accent)
        } else {
            Style::default().fg(p.border)
        })
        .title(" folders ");
    frame.render_widget(block, rect);
    let inner = Rect::new(
        rect.x + 1,
        rect.y + 1,
        rect.width.saturating_sub(2),
        rect.height.saturating_sub(2),
    );
    let tree = main.folder_tree();
    let selected_idx = tree
        .iter()
        .position(|(id, _)| id == &main.selected_folder)
        .unwrap_or(0);
    let start = visible_start(selected_idx, tree.len(), inner.height as usize);
    for (row, (idx, (id, label))) in tree
        .iter()
        .enumerate()
        .skip(start)
        .take(inner.height as usize)
        .enumerate()
    {
        let y = inner.y + row as u16;
        let row_rect = Rect::new(inner.x, y, inner.width, 1);
        let count = if id.is_none() {
            main.data.hosts.len()
        } else {
            main.data
                .hosts
                .iter()
                .filter(|h| h.folder_id == *id)
                .count()
        };
        let text = format!("{label} ({count})");
        let style = if idx == selected_idx {
            p.selected(main.folder_focus)
        } else {
            Style::default().fg(p.text)
        };
        frame.render_widget(
            Paragraph::new(truncate(&text, inner.width as usize)).style(style),
            row_rect,
        );
        zones.push((row_rect, ClickAction::Folder(id.clone())));
    }
}

fn render_host_list(
    main: &mut MainState,
    frame: &mut Frame,
    rect: Rect,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    let filter_title = if main.filter_editing {
        format!(" hosts / {}_ ", truncate(&main.filter, 24))
    } else if !main.filter.is_empty() {
        format!(" hosts / {} ", truncate(&main.filter, 24))
    } else {
        " hosts ".to_string()
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(if !main.folder_focus {
            Style::default().fg(p.accent)
        } else {
            Style::default().fg(p.border)
        })
        .title(filter_title);
    frame.render_widget(block, rect);
    let inner = Rect::new(
        rect.x + 1,
        rect.y + 1,
        rect.width.saturating_sub(2),
        rect.height.saturating_sub(2),
    );
    let vis = main.visible_host_indices();
    if vis.is_empty() {
        let hint = if main.data.hosts.is_empty() {
            "Press n or click New to create your first host."
        } else {
            "No host matches this folder or filter."
        };
        empty_state(frame, inner, "No hosts here", hint, p);
        return;
    }
    if main.host_sel >= vis.len() {
        main.host_sel = vis.len() - 1;
    }
    let start = visible_start(main.host_sel, vis.len(), inner.height as usize);
    for (row, pos) in (start..vis.len()).take(inner.height as usize).enumerate() {
        let host = &main.data.hosts[vis[pos]];
        let y = inner.y + row as u16;
        let row_rect = Rect::new(inner.x, y, inner.width, 1);
        let port = if host.port == 22 {
            String::new()
        } else {
            format!(":{}", host.port)
        };
        let label = format!("{}  {}@{}{}", host.label, host.user, host.address, port);
        let style = if pos == main.host_sel {
            p.selected(!main.folder_focus)
        } else {
            Style::default().fg(p.text)
        };
        frame.render_widget(
            Paragraph::new(truncate(&label, inner.width as usize)).style(style),
            row_rect,
        );
        zones.push((row_rect, ClickAction::HostRow(host.id.clone())));
    }
}

fn render_host_details(main: &mut MainState, frame: &mut Frame, rect: Rect, p: Palette) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(p.border))
        .title(" details ");
    frame.render_widget(block, rect);
    let inner = Rect::new(
        rect.x + 1,
        rect.y + 1,
        rect.width.saturating_sub(2),
        rect.height.saturating_sub(2),
    );
    if let Some(host) = main.selected_host().cloned() {
        let key_name = host
            .key_id
            .as_ref()
            .and_then(|id| main.data.keys.iter().find(|k| &k.id == id))
            .map(|k| k.name.clone())
            .unwrap_or_else(|| "-".into());
        let disclosed = matches!(
            &main.reveal,
            Some((RevealTarget::HostPassword(id), _)) if id == &host.id
        );
        let password_line = match (&host.password, disclosed) {
            (Some(pw), true) if !pw.is_empty() => Line::from(format!("password: {pw}")),
            (Some(pw), false) if !pw.is_empty() => Line::from("password: ••••••••"),
            _ => Line::from("password: -"),
        };
        let addr = if host.port == 22 {
            host.address.clone()
        } else {
            format!("{}:{}", host.address, host.port)
        };
        let lines = vec![
            Line::from(format!("label: {}", host.label)),
            Line::from(format!("address: {addr}")),
            Line::from(format!("user: {}", host.user)),
            Line::from(format!("auth: {}", host.auth.label())),
            Line::from(format!("key: {key_name}")),
            Line::from(format!(
                "folder: {}",
                main.folder_name_path(host.folder_id.as_deref())
            )),
            Line::from(format!(
                "tags: {}",
                if host.tags.is_empty() {
                    "-".into()
                } else {
                    host.tags.join(", ")
                }
            )),
            password_line,
        ];
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
    } else {
        empty_state(
            frame,
            inner,
            "No host selected",
            "Choose a host, or press n to create one.",
            p,
        );
    }
}

fn render_keys(
    main: &mut MainState,
    frame: &mut Frame,
    area: Rect,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    let (list_area, detail_area) = if area.width >= 62 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(38), Constraint::Percentage(62)])
            .split(area);
        (cols[0], cols[1])
    } else {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(40), Constraint::Percentage(60)])
            .split(area);
        (rows[0], rows[1])
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(p.accent))
        .title(" keys ");
    frame.render_widget(block, list_area);
    let inner = Rect::new(
        list_area.x + 1,
        list_area.y + 1,
        list_area.width.saturating_sub(2),
        list_area.height.saturating_sub(2),
    );
    if main.data.keys.is_empty() {
        empty_state(
            frame,
            inner,
            "No keys yet",
            "Press n to generate Ed25519 or i to import a key.",
            p,
        );
    } else {
        if main.key_sel >= main.data.keys.len() {
            main.key_sel = main.data.keys.len() - 1;
        }
        let start = visible_start(main.key_sel, main.data.keys.len(), inner.height as usize);
        for (row, idx) in (start..main.data.keys.len())
            .take(inner.height as usize)
            .enumerate()
        {
            let k = &main.data.keys[idx];
            let row_rect = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
            let label = format!("{}  [{}]", k.name, k.algorithm);
            let style = if idx == main.key_sel {
                p.selected(true)
            } else {
                Style::default().fg(p.text)
            };
            frame.render_widget(
                Paragraph::new(truncate(&label, inner.width as usize)).style(style),
                row_rect,
            );
            zones.push((row_rect, ClickAction::KeyRow(k.id.clone())));
        }
    }
    let detail = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(p.border))
        .title(" key detail ");
    frame.render_widget(detail, detail_area);
    let inner = Rect::new(
        detail_area.x + 1,
        detail_area.y + 1,
        detail_area.width.saturating_sub(2),
        detail_area.height.saturating_sub(2),
    );
    if let Some(k) = main.selected_key().cloned() {
        let disclosed = matches!(
            &main.reveal,
            Some((RevealTarget::KeyPrivate(id), _)) if id == &k.id
        );
        let mut lines = vec![
            Line::from(format!("name: {}", k.name)),
            Line::from(format!("algorithm: {}", k.algorithm)),
            Line::from(format!(
                "passphrase stored: {}",
                if k.passphrase.is_some() { "yes" } else { "no" }
            )),
            Line::from(""),
            Line::from(Span::styled(
                "public key:",
                Style::default().fg(p.accent).add_modifier(Modifier::BOLD),
            )),
            Line::from(k.public_key.clone()),
            Line::from(""),
            Line::from(Span::styled(
                "private key:",
                Style::default().fg(p.accent).add_modifier(Modifier::BOLD),
            )),
        ];
        if disclosed {
            lines.push(Line::from(k.private_key.clone()));
        } else {
            lines.push(Line::from("••••••••"));
        }
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
    } else {
        empty_state(
            frame,
            inner,
            "No key selected",
            "Select a key from the list.",
            p,
        );
    }
}

fn render_tunnels(
    main: &mut MainState,
    frame: &mut Frame,
    area: Rect,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    frame.render_widget(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(p.accent))
            .title(" tunnels "),
        area,
    );
    let inner = Rect::new(
        area.x + 1,
        area.y + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(2),
    );
    if main.data.tunnels.is_empty() {
        let hint = if main.data.hosts.is_empty() {
            "Add a host first, then create a tunnel."
        } else {
            "Press n or click New to create a tunnel."
        };
        empty_state(frame, inner, "No tunnels yet", hint, p);
        return;
    }
    if main.tunnel_sel >= main.data.tunnels.len() {
        main.tunnel_sel = main.data.tunnels.len() - 1;
    }
    let start = visible_start(
        main.tunnel_sel,
        main.data.tunnels.len(),
        inner.height as usize,
    );
    for (row, idx) in (start..main.data.tunnels.len())
        .take(inner.height as usize)
        .enumerate()
    {
        let t = &main.data.tunnels[idx];
        let host = main
            .data
            .hosts
            .iter()
            .find(|h| h.id == t.host_id)
            .map(|h| h.label.clone())
            .unwrap_or_else(|| "?".into());
        let (status, status_color) = if let Some(r) = main.running_tunnels.get(&t.id) {
            if r.message.starts_with("starting") {
                ("starting", p.warning)
            } else {
                ("running", p.success)
            }
        } else if main.tunnel_notes.contains_key(&t.id) {
            ("error", p.danger)
        } else {
            ("stopped", p.muted)
        };
        let route = crate::domain::tunnel_route(t);
        let left = format!("{} [{}] via {} | {}", t.name, t.kind.label(), host, route);
        let row_rect = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
        let style = if idx == main.tunnel_sel {
            p.selected(true)
        } else {
            Style::default().fg(p.text)
        };
        let status_w = 8u16;
        let left_w = inner.width.saturating_sub(status_w + 1);
        if left_w > 0 {
            frame.render_widget(
                Paragraph::new(truncate(&left, left_w as usize)).style(style),
                Rect::new(row_rect.x, row_rect.y, left_w, 1),
            );
        }
        let status_style = if idx == main.tunnel_sel {
            p.selected(true)
        } else {
            Style::default()
                .fg(status_color)
                .add_modifier(Modifier::BOLD)
        };
        frame.render_widget(
            Paragraph::new(format!("{status:>8}")).style(status_style),
            Rect::new(
                inner.x + inner.width.saturating_sub(status_w),
                inner.y + row as u16,
                status_w.min(inner.width),
                1,
            ),
        );
        zones.push((row_rect, ClickAction::TunnelRow(t.id.clone())));
    }
}

fn render_transfer(
    main: &mut MainState,
    frame: &mut Frame,
    area: Rect,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    let layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(4),
            Constraint::Length(1),
        ])
        .split(area);
    let (conn_text, conn_color) = if main.transfer.connecting {
        (
            format!("SFTP: {} — connecting...", main.transfer.host_label),
            p.warning,
        )
    } else if main.transfer.handle.is_some() {
        (
            format!("SFTP: {} — connected", main.transfer.host_label),
            p.success,
        )
    } else {
        (
            "SFTP: not connected — choose Connect to pick a host".to_string(),
            p.muted,
        )
    };
    frame.render_widget(
        Paragraph::new(truncate(&conn_text, layout[0].width as usize))
            .style(Style::default().fg(conn_color).add_modifier(Modifier::BOLD)),
        layout[0],
    );
    let pane_areas = if layout[1].width >= 66 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(layout[1]);
        (cols[0], cols[1])
    } else {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(layout[1]);
        (rows[0], rows[1])
    };
    let local_title = format!(
        " local: {} ",
        truncate_left(&main.transfer.local_dir.to_string_lossy(), 38)
    );
    frame.render_widget(
        Block::default()
            .borders(Borders::ALL)
            .border_style(if main.transfer.focus_local {
                Style::default().fg(p.accent)
            } else {
                Style::default().fg(p.border)
            })
            .title(local_title),
        pane_areas.0,
    );
    let inner = Rect::new(
        pane_areas.0.x + 1,
        pane_areas.0.y + 1,
        pane_areas.0.width.saturating_sub(2),
        pane_areas.0.height.saturating_sub(2),
    );
    render_entries(
        frame,
        inner,
        &main.transfer.local_entries,
        main.transfer.local_sel,
        main.transfer.focus_local,
        p,
        |i| ClickAction::LocalEntry(i),
        zones,
        "This directory is empty.",
    );

    let remote_title = if main.transfer.handle.is_some() || main.transfer.connecting {
        format!(
            " remote: {} ",
            truncate_left(&main.transfer.remote_path, 38)
        )
    } else {
        " remote ".into()
    };
    frame.render_widget(
        Block::default()
            .borders(Borders::ALL)
            .border_style(if !main.transfer.focus_local {
                Style::default().fg(p.accent)
            } else {
                Style::default().fg(p.border)
            })
            .title(remote_title),
        pane_areas.1,
    );
    let inner = Rect::new(
        pane_areas.1.x + 1,
        pane_areas.1.y + 1,
        pane_areas.1.width.saturating_sub(2),
        pane_areas.1.height.saturating_sub(2),
    );
    if main.transfer.remote_entries.is_empty() {
        let msg = if main.transfer.connecting {
            "Connecting..."
        } else if main.transfer.handle.is_none() {
            "Not connected.\nChoose Connect to pick a host."
        } else {
            "Loading..."
        };
        frame.render_widget(
            Paragraph::new(msg)
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(p.muted)),
            inner,
        );
    } else {
        render_entries(
            frame,
            inner,
            &main.transfer.remote_entries,
            main.transfer.remote_sel,
            !main.transfer.focus_local,
            p,
            |i| ClickAction::RemoteEntry(i),
            zones,
            "This directory is empty.",
        );
    }

    if let Some(active) = &main.transfer.active {
        let ratio = if active.total > 0 {
            (active.bytes as f64 / active.total as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pct = (ratio * 100.0).round() as u32;
        let label = format!(
            "{}  {} / {}  {}%  |  Esc cancel",
            active.label,
            human_size(active.bytes),
            human_size(active.total),
            pct
        );
        frame.render_widget(
            Gauge::default()
                .gauge_style(Style::default().fg(p.accent).bg(p.border))
                .ratio(ratio)
                .label(Span::styled(
                    truncate(&label, layout[2].width as usize),
                    Style::default()
                        .fg(p.accent_fg)
                        .bg(p.accent)
                        .add_modifier(Modifier::BOLD),
                )),
            layout[2],
        );
    } else {
        frame.render_widget(
            Paragraph::new(format!(
                "Focused pane: {}",
                if main.transfer.focus_local {
                    "local"
                } else {
                    "remote"
                }
            ))
            .style(Style::default().fg(p.muted)),
            layout[2],
        );
    }
}

fn render_entries<F: Fn(usize) -> ClickAction>(
    frame: &mut Frame,
    inner: Rect,
    entries: &[FileEntry],
    selected: usize,
    focused: bool,
    p: Palette,
    action: F,
    zones: &mut Vec<(Rect, ClickAction)>,
    empty_msg: &str,
) {
    if entries.is_empty() {
        frame.render_widget(
            Paragraph::new(empty_msg).style(Style::default().fg(p.muted)),
            inner,
        );
        return;
    }
    let sel = selected.min(entries.len().saturating_sub(1));
    let start = visible_start(sel, entries.len(), inner.height as usize);
    for (row, idx) in (start..entries.len())
        .take(inner.height as usize)
        .enumerate()
    {
        let entry = &entries[idx];
        let y = inner.y + row as u16;
        let row_rect = Rect::new(inner.x, y, inner.width, 1);
        let selected_row = idx == sel;
        let style = if selected_row {
            p.selected(focused)
        } else {
            Style::default().fg(p.text)
        };
        let name = if entry.is_dir {
            format!("{}/", entry.name)
        } else {
            entry.name.clone()
        };
        let size = if entry.is_dir {
            String::new()
        } else {
            human_size(entry.size)
        };
        let size_w = size.chars().count() as u16;
        let name_w = inner
            .width
            .saturating_sub(if size_w > 0 { size_w + 1 } else { 0 });
        frame.render_widget(
            Paragraph::new(truncate(&name, name_w as usize)).style(style),
            Rect::new(row_rect.x, y, name_w, 1),
        );
        if size_w > 0 && inner.width > size_w {
            let size_style = if selected_row {
                style
            } else {
                Style::default().fg(p.muted)
            };
            frame.render_widget(
                Paragraph::new(size).style(size_style),
                Rect::new(inner.x + inner.width - size_w, y, size_w, 1),
            );
        }
        zones.push((row_rect, action(idx)));
    }
}

fn visible_start(selected: usize, len: usize, height: usize) -> usize {
    if height == 0 || len <= height {
        return 0;
    }
    if selected >= height {
        (selected + 1).saturating_sub(height)
    } else {
        0
    }
}

fn render_terminal_view(main: &mut MainState, frame: &mut Frame, area: Rect, p: Palette) {
    main.terminal_area = area;
    let Some(idx) = main.active_tab else {
        main.clear_terminal_selection();
        frame.render_widget(
            Paragraph::new("No terminal tab. Select a host and connect.")
                .style(Style::default().fg(p.muted)),
            area,
        );
        return;
    };
    let inner = area;
    if inner.width < 2 || inner.height < 2 {
        main.clear_terminal_selection();
        return;
    }
    let rows = inner.height;
    let cols = inner.width;
    let current_size = main.tabs.get(idx).map(|tab| {
        let (cur_rows, cur_cols) = tab.parser.screen().size();
        (cur_rows.get(), cur_cols.get())
    });
    let resized = current_size != Some((rows, cols));
    if resized {
        main.clear_terminal_selection();
    }
    let selection = main.terminal_selection;
    let Some(tab) = main.tabs.get_mut(idx) else {
        return;
    };
    if resized {
        tab.parser.set_size(
            NonZeroU16::new(rows.max(1)).unwrap(),
            NonZeroU16::new(cols.max(1)).unwrap(),
        );
        if let Some(tx) = &tab.cmd_tx {
            let _ = tx.send(TerminalCmd::Resize(cols, rows));
        }
    }
    {
        let screen = tab.parser.screen();
        let buf = frame.buffer_mut();
        for row in 0..rows {
            for col in 0..cols {
                let x = inner.x + col;
                let y = inner.y + row;
                if x >= buf.area.right() || y >= buf.area.bottom() {
                    continue;
                }
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                let contents = cell.contents();
                let sym = if contents.is_empty() { " " } else { contents };
                let mut fg = vt_color(cell.fgcolor(), p.text);
                let mut bg = vt_color(cell.bgcolor(), p.bg);
                if cell.inverse() {
                    std::mem::swap(&mut fg, &mut bg);
                }
                let mut style = Style::default().fg(fg).bg(bg);
                if cell.bold() {
                    style = style.add_modifier(Modifier::BOLD);
                }
                if cell.underline() {
                    style = style.add_modifier(Modifier::UNDERLINED);
                }
                if cell.italic() {
                    style = style.add_modifier(Modifier::ITALIC);
                }
                if selection.is_some_and(|sel| sel.contains(row, col)) {
                    style = style.fg(p.accent_fg).bg(p.accent);
                }
                if let Some(target) = buf.cell_mut(Position::new(x, y)) {
                    target.set_symbol(sym);
                    target.set_style(style);
                }
            }
        }
        if main.terminal_focus && tab.error.is_none() && !tab.closed && !screen.hide_cursor() {
            let (cr, cc) = screen.cursor_position();
            if cr < rows && cc < cols {
                frame.set_cursor_position((inner.x + cc, inner.y + cr));
            }
        }
    }
    if let Some(err) = &tab.error {
        let modal = centered_rect(inner, inner.width.min(72), 8);
        clear_modal(frame, modal, p);
        frame.render_widget(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(p.danger))
                .title(" connection failed ")
                .title_style(Style::default().fg(p.danger).add_modifier(Modifier::BOLD)),
            modal,
        );
        frame.render_widget(
            Paragraph::new(err.clone())
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(p.text)),
            Rect::new(
                modal.x + 2,
                modal.y + 1,
                modal.width.saturating_sub(4),
                modal.height.saturating_sub(2),
            ),
        );
    } else if !tab.status.is_empty() && !tab.closed {
        let modal = centered_rect(inner, inner.width.min(52), 5);
        clear_modal(frame, modal, p);
        frame.render_widget(modal_block("terminal", p), modal);
        frame.render_widget(
            Paragraph::new(tab.status.clone()).style(Style::default().fg(p.text)),
            Rect::new(modal.x + 2, modal.y + 1, modal.width.saturating_sub(4), 1),
        );
    } else if tab.closed {
        let banner = Rect::new(
            inner.x,
            inner.y + inner.height.saturating_sub(1),
            inner.width,
            1,
        );
        fill_rect(
            frame,
            banner,
            Style::default().bg(p.status_bg).fg(p.status_fg),
        );
        frame.render_widget(
            Paragraph::new(truncate(
                "Session closed. Ctrl+B u: UI | Ctrl+B q: close tab",
                inner.width as usize,
            ))
            .style(Style::default().bg(p.status_bg).fg(p.status_fg)),
            banner,
        );
    }
}

fn vt_color(c: vt100::Color, default: Color) -> Color {
    match c {
        vt100::Color::Default => default,
        vt100::Color::Idx(i) => match i {
            0 => Color::Black,
            1 => Color::Red,
            2 => Color::Green,
            3 => Color::Yellow,
            4 => Color::Blue,
            5 => Color::Magenta,
            6 => Color::Cyan,
            7 => Color::Gray,
            8 => Color::DarkGray,
            9 => Color::LightRed,
            10 => Color::LightGreen,
            11 => Color::LightYellow,
            12 => Color::LightBlue,
            13 => Color::LightMagenta,
            14 => Color::LightCyan,
            15 => Color::White,
            n => Color::Indexed(n),
        },
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

fn render_overlay(
    main: &mut MainState,
    frame: &mut Frame,
    area: Rect,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
) {
    match &mut main.overlay {
        Overlay::None => {}
        Overlay::Help => {
            let modal = centered_rect(area, 74, 20);
            clear_modal(frame, modal, p);
            frame.render_widget(modal_block("help / shortcuts", p), modal);
            let inner = Rect::new(
                modal.x + 2,
                modal.y + 1,
                modal.width.saturating_sub(4),
                modal.height.saturating_sub(4),
            );
            let lines = [
                "Global: 1-4 modules | Ctrl+L lock | p password",
                "Global: Ctrl+E export | ? help | q quit",
                "Hosts: Enter connect | s SFTP | n new | e edit | d delete",
                "Hosts: f folder | / filter | r reveal/rename | y copy password",
                "Keys: n generate | i import | r reveal",
                "Keys: c copy public | y copy private | d delete",
                "Tunnels: Enter/Space start/stop | n new | e edit | d delete",
                "Transfer: Tab pane | Enter open/transfer | u upload | d download",
                "Transfer: m mkdir | r rename | x delete | c connect",
                "Transfer: Ctrl+D disconnect | Esc cancel",
                "Terminal: Ctrl+B n/p or 1-9 tabs | Ctrl+B u UI",
                "Terminal: Ctrl+B q close | Ctrl+B l lock",
                "",
                "Mouse: click rows/tabs/buttons; wheel scrolls lists/scrollback.",
                "Terminal selection: drag selects and copies; Ctrl+Shift+V pastes.",
                "Typing returns to live view.",
            ];
            frame.render_widget(
                Paragraph::new(lines.join("\n"))
                    .wrap(Wrap { trim: false })
                    .style(Style::default().fg(p.text)),
                inner,
            );
            let bw = 13u16;
            let rect = Rect::new(
                inner.x + inner.width.saturating_sub(bw) / 2,
                modal.y + modal.height - 2,
                bw,
                1,
            );
            button(
                frame,
                rect,
                "Close [Esc]",
                zones,
                ClickAction::HelpClose,
                ButtonKind::Primary,
                p,
            );
        }
        Overlay::ShowCodes(overlay) => {
            render_backup_codes_card(
                frame,
                area,
                &overlay.codes,
                overlay.selected,
                overlay.feedback.as_ref(),
                zones,
                p,
            );
        }
        Overlay::Form(form) => {
            let n = form.fields.len() as u16;
            let modal = centered_rect(area, 76.min(area.width.saturating_sub(2)), n + 6);
            clear_modal(frame, modal, p);
            frame.render_widget(modal_block(&form.title.clone(), p), modal);
            let inner = Rect::new(
                modal.x + 2,
                modal.y + 1,
                modal.width.saturating_sub(4),
                modal.height.saturating_sub(2),
            );
            let label_w = 20u16.min(inner.width / 3);
            for (i, field) in form.fields.iter().enumerate() {
                let y = inner.y + i as u16;
                if y >= inner.y + inner.height.saturating_sub(2) {
                    break;
                }
                let focused = i == form.focus;
                let rect = Rect::new(inner.x, y, inner.width, 1);
                frame.render_widget(
                    Paragraph::new(truncate(&format!("{}:", field.label), label_w as usize))
                        .style(Style::default().fg(if focused { p.accent } else { p.muted })),
                    Rect::new(rect.x, y, label_w, 1),
                );
                let value_rect =
                    Rect::new(rect.x + label_w, y, rect.width.saturating_sub(label_w), 1);
                let style = if focused {
                    Style::default()
                        .bg(p.button_bg)
                        .fg(p.button_fg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(p.text)
                };
                let val = match &field.kind {
                    FieldKind::Choice(_) => format!("< {} >", field.display_value()),
                    _ => field.display_value(),
                };
                frame.render_widget(
                    Paragraph::new(truncate(&val, value_rect.width as usize)).style(style),
                    value_rect,
                );
                zones.push((rect, ClickAction::FormField(i)));
            }
            render_error_line(
                frame,
                Rect::new(inner.x, inner.y + n, inner.width, 1),
                form.error.as_deref(),
                p,
            );
            frame.render_widget(
                Paragraph::new(truncate(
                    "Tab next | < > choice | Ctrl+V paste | Enter save | Esc cancel",
                    inner.width as usize,
                ))
                .style(Style::default().fg(p.muted)),
                Rect::new(inner.x, inner.y + n + 1, inner.width, 1),
            );
            let bw = 14u16;
            let y = modal.y + modal.height - 2;
            button(
                frame,
                Rect::new(inner.x, y, bw, 1),
                "Save [Enter]",
                zones,
                ClickAction::FormSubmit,
                ButtonKind::Primary,
                p,
            );
            button(
                frame,
                Rect::new(inner.x + bw + 2, y, bw, 1),
                "Cancel [Esc]",
                zones,
                ClickAction::FormCancel,
                ButtonKind::Normal,
                p,
            );
            let paste_w = 15u16;
            if inner.width > bw * 2 + 4 + paste_w {
                button(
                    frame,
                    Rect::new(inner.x + inner.width - paste_w, y, paste_w, 1),
                    "Paste [Ctrl+V]",
                    zones,
                    ClickAction::FormPaste,
                    ButtonKind::Normal,
                    p,
                );
            }
        }
        Overlay::Confirm(confirm) => {
            let modal = centered_rect(area, 62.min(area.width.saturating_sub(2)), 9);
            clear_modal(frame, modal, p);
            frame.render_widget(modal_block(&confirm.title.clone(), p), modal);
            let inner = Rect::new(
                modal.x + 2,
                modal.y + 1,
                modal.width.saturating_sub(4),
                modal.height.saturating_sub(3),
            );
            frame.render_widget(
                Paragraph::new(confirm.message.clone())
                    .wrap(Wrap { trim: true })
                    .style(Style::default().fg(p.text)),
                inner,
            );
            let y = modal.y + modal.height - 2;
            let bw = 12u16;
            let start = modal.x + modal.width.saturating_sub(bw * 2 + 3) / 2;
            button(
                frame,
                Rect::new(start, y, bw, 1),
                "Yes [y]",
                zones,
                ClickAction::ConfirmYes,
                ButtonKind::Danger,
                p,
            );
            button(
                frame,
                Rect::new(start + bw + 3, y, bw, 1),
                "No [n/Esc]",
                zones,
                ClickAction::ConfirmNo,
                ButtonKind::Normal,
                p,
            );
        }
        Overlay::HostKey(hk) => {
            let modal = centered_rect(area, 76.min(area.width.saturating_sub(2)), 14);
            clear_modal(frame, modal, p);
            let title = if hk.mismatch {
                "HOST KEY CHANGED"
            } else {
                "UNKNOWN HOST KEY"
            };
            frame.render_widget(modal_block(title, p), modal);
            let inner = Rect::new(
                modal.x + 2,
                modal.y + 1,
                modal.width.saturating_sub(4),
                modal.height.saturating_sub(4),
            );
            let mut lines = vec![
                Line::from(format!(
                    "host: {} ({}:{})",
                    hk.host_label, hk.address, hk.port
                )),
                Line::from(format!("key type: {}", hk.key_type)),
                Line::from(""),
            ];
            if hk.mismatch {
                if let Some(trusted) = &hk.trusted_fingerprint {
                    lines.push(Line::from(Span::styled(
                        format!("trusted: {trusted}"),
                        Style::default().fg(p.muted),
                    )));
                }
                lines.push(Line::from(Span::styled(
                    format!("new:     {}", hk.fingerprint),
                    Style::default().fg(p.warning).add_modifier(Modifier::BOLD),
                )));
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    "WARNING: server key changed. Possible MITM attack.",
                    Style::default().fg(p.danger).add_modifier(Modifier::BOLD),
                )));
                lines.push(Line::from(
                    "Compare BOTH fingerprints with the server out of band.",
                ));
            } else {
                lines.push(Line::from(Span::styled(
                    format!("fingerprint: {}", hk.fingerprint),
                    Style::default().fg(p.warning).add_modifier(Modifier::BOLD),
                )));
                lines.push(Line::from(""));
                lines.push(Line::from(
                    "First connection to this host (trust on first use).",
                ));
                lines.push(Line::from(
                    "Only trust if you verified this fingerprint out of band.",
                ));
            }
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
            let y = modal.y + modal.height - 2;
            let bw = 14u16;
            let start = modal.x + modal.width.saturating_sub(bw * 2 + 3) / 2;
            button(
                frame,
                Rect::new(start, y, bw, 1),
                "Trust [y]",
                zones,
                ClickAction::HostKeyYes,
                if hk.mismatch {
                    ButtonKind::Danger
                } else {
                    ButtonKind::Warning
                },
                p,
            );
            button(
                frame,
                Rect::new(start + bw + 3, y, bw, 1),
                "Reject [n/Esc]",
                zones,
                ClickAction::HostKeyNo,
                ButtonKind::Normal,
                p,
            );
        }
        Overlay::Conflict(conflict) => {
            let modal = centered_rect(area, 66.min(area.width.saturating_sub(2)), 9);
            clear_modal(frame, modal, p);
            frame.render_widget(modal_block("File exists", p), modal);
            let inner = Rect::new(
                modal.x + 2,
                modal.y + 1,
                modal.width.saturating_sub(4),
                modal.height.saturating_sub(4),
            );
            frame.render_widget(
                Paragraph::new(format!(
                    "{}\n\nChoose overwrite, skip, or cancel.",
                    conflict.message
                ))
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(p.text)),
                inner,
            );
            let y = modal.y + modal.height - 2;
            let bw = 15u16;
            let start = modal.x + modal.width.saturating_sub(bw * 3 + 4) / 2;
            button(
                frame,
                Rect::new(start, y, bw, 1),
                "Overwrite [o]",
                zones,
                ClickAction::ConflictOverwrite,
                ButtonKind::Danger,
                p,
            );
            button(
                frame,
                Rect::new(start + bw + 2, y, bw, 1),
                "Skip [s]",
                zones,
                ClickAction::ConflictSkip,
                ButtonKind::Normal,
                p,
            );
            button(
                frame,
                Rect::new(start + (bw + 2) * 2, y, bw, 1),
                "Cancel [Esc]",
                zones,
                ClickAction::ConflictCancel,
                ButtonKind::Normal,
                p,
            );
        }
        Overlay::ChangePassword(flow) => {
            let title = match flow.step {
                PwStep::Current => "Change master password — current password",
                PwStep::New => "Change master password — new password (min 12)",
                PwStep::Confirm => "Change master password — confirm new password",
            };
            let hint = match flow.step {
                PwStep::Current => "Type or Paste [Ctrl+V] | Enter: continue | Esc: cancel",
                PwStep::New => "Type, Paste [Ctrl+V], or Generate [Ctrl+G] | Enter: continue",
                PwStep::Confirm => "Type, Paste [Ctrl+V], or Copy [Ctrl+Y] | Enter: confirm",
            };
            let modal = render_text_input_modal(
                frame,
                area,
                title,
                &flow.secret.text,
                !flow.secret.generated,
                flow.error.as_deref(),
                hint,
                "type or Ctrl+V paste",
                p,
            );
            let y = modal.y + modal.height + 1;
            let mut specs: Vec<(&str, u16, ClickAction, ButtonKind)> = vec![(
                "Paste [Ctrl+V]",
                16,
                ClickAction::SecretPaste,
                ButtonKind::Normal,
            )];
            if flow.step == PwStep::New {
                specs.push((
                    "Generate [Ctrl+G]",
                    19,
                    ClickAction::SecretGenerate,
                    ButtonKind::Primary,
                ));
            }
            if flow.secret.generated {
                specs.push((
                    "Copy [Ctrl+Y]",
                    15,
                    ClickAction::SecretCopy,
                    ButtonKind::Normal,
                ));
            }
            specs.push((
                "Cancel [Esc]",
                14,
                ClickAction::ModalCancel,
                ButtonKind::Normal,
            ));
            render_buttons_row(frame, area, y, &specs, zones, p);
        }
    }
}
