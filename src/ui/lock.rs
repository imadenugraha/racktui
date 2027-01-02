use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use crate::app::{CodesUi, LockUi};
use crate::forms::ClickAction;

use super::theme::{ButtonKind, Palette};
use super::widgets::{
    centered_rect, clear_modal, modal_block, render_buttons_row, render_error_line, truncate,
};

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

pub(super) fn render_lock(
    frame: &mut Frame,
    lock: &mut LockUi,
    zones: &mut Vec<(Rect, ClickAction)>,
    p: Palette,
    detached_notice: Option<&str>,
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
    if let Some(notice) = detached_notice {
        let width = area.width.saturating_sub(4);
        frame.render_widget(
            Paragraph::new(truncate(notice, width as usize))
                .style(Style::default().fg(p.muted))
                .alignment(Alignment::Center),
            Rect::new(area.x + 2, area.y + 2, width, 1),
        );
    }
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

#[allow(clippy::too_many_arguments)] // Rendering helper needs frame, geometry, input state, and palette.
pub(super) fn render_text_input_modal(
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

pub(super) fn render_backup_codes_card(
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

pub(super) fn render_codes_screen(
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
