use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};

use crate::forms::ClickAction;

use super::theme::{ButtonKind, Palette};

pub(super) fn centered_rect(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width).max(4);
    let h = height.min(area.height).max(3);
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}

pub(super) fn modal_block(title: &str, p: Palette) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(p.accent))
        .title(format!(" {title} "))
        .title_style(Style::default().fg(p.accent).add_modifier(Modifier::BOLD))
}

pub(super) fn clear_modal(frame: &mut Frame, rect: Rect, p: Palette) {
    frame.render_widget(Clear, rect);
    fill_rect(frame, rect, Style::default().bg(p.bg).fg(p.text));
}

pub(super) fn truncate(s: &str, max: usize) -> String {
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

pub(super) fn truncate_left(s: &str, max: usize) -> String {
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

pub(super) fn human_size(bytes: u64) -> String {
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

pub(super) fn duration_label(secs: u64) -> String {
    if secs == 0 {
        "off".into()
    } else if secs % 60 == 0 {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

pub(super) fn fill_rect(frame: &mut Frame, rect: Rect, style: Style) {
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

pub(super) fn button(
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

pub(super) fn render_error_line(frame: &mut Frame, rect: Rect, text: Option<&str>, p: Palette) {
    if let Some(t) = text {
        frame.render_widget(
            Paragraph::new(truncate(t, rect.width as usize))
                .style(Style::default().fg(p.danger).add_modifier(Modifier::BOLD)),
            rect,
        );
    }
}

pub(super) fn render_buttons_row(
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

pub(super) fn empty_state(frame: &mut Frame, area: Rect, title: &str, hint: &str, p: Palette) {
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

pub(super) fn visible_start(selected: usize, len: usize, height: usize) -> usize {
    if height == 0 || len <= height {
        return 0;
    }
    if selected >= height {
        (selected + 1).saturating_sub(height)
    } else {
        0
    }
}
