use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use crate::app::*;
use crate::forms::*;

use super::theme::Palette;
use super::widgets::{empty_state, truncate, visible_start};

pub(super) fn render_hosts(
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

pub(super) fn render_keys(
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

pub(super) fn render_tunnels(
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
