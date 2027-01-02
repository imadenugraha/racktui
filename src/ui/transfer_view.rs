use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, Gauge, Paragraph, Wrap};

use crate::app::*;
use crate::forms::*;
use crate::ui_events::FileEntry;

use super::theme::Palette;
use super::widgets::{human_size, truncate, truncate_left, visible_start};

pub(super) fn render_transfer(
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
        ClickAction::LocalEntry,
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
            ClickAction::RemoteEntry,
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

#[allow(clippy::too_many_arguments)] // Rendering helper needs frame, entries, selection, palette, and click zones.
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
