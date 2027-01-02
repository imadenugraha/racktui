use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use crate::app::*;
use crate::forms::*;

use super::lock::{render_backup_codes_card, render_text_input_modal};
use super::theme::{ButtonKind, Palette};
use super::widgets::{
    button, centered_rect, clear_modal, modal_block, render_buttons_row, render_error_line,
    truncate,
};

pub(super) fn render_overlay(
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
