use std::num::NonZeroU16;

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use crate::app::*;
use crate::ui_events::TerminalCmd;

use super::theme::Palette;
use super::widgets::{centered_rect, clear_modal, fill_rect, modal_block, truncate};

pub(super) fn render_terminal_view(
    main: &mut MainState,
    frame: &mut Frame,
    area: Rect,
    p: Palette,
) {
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
