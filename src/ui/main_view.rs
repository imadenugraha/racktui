use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, Borders, Paragraph};

use crate::app::*;
use crate::forms::*;
use crate::storage::Config;

use super::hosts_view::{render_hosts, render_keys, render_tunnels};
use super::overlays::render_overlay;
use super::terminal::render_terminal_view;
use super::theme::{ButtonKind, Palette};
use super::transfer_view::render_transfer;
use super::widgets::{button, duration_label, fill_rect, truncate};

pub(super) fn render_main(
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
