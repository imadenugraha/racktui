use std::num::NonZeroU16;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent};

use crate::model::*;
use crate::sftp;
use crate::ssh;

use super::*;

impl App {
    fn host_form(main: &MainState, host: Option<&Host>) -> FormState {
        let default_folder = host
            .and_then(|h| h.folder_id.clone())
            .or_else(|| main.selected_folder.clone())
            .unwrap_or_default();
        let fields = vec![
            FormField::text("label", host.map(|h| h.label.clone()).unwrap_or_default()),
            FormField::text(
                "address",
                host.map(|h| h.address.clone()).unwrap_or_default(),
            ),
            FormField::text(
                "port",
                host.map(|h| h.port.to_string())
                    .unwrap_or_else(|| "22".into()),
            ),
            FormField::text("user", host.map(|h| h.user.clone()).unwrap_or_default()),
            FormField::choice(
                "auth",
                choice_options(&[("key", "key"), ("password", "password"), ("agent", "agent")]),
                host.map(|h| h.auth.label()).unwrap_or("key"),
            ),
            FormField::masked(
                "password",
                host.and_then(|h| h.password.clone()).unwrap_or_default(),
            ),
            FormField::choice(
                "key",
                main.key_options(),
                host.and_then(|h| h.key_id.clone()).unwrap_or_default(),
            ),
            FormField::choice("folder", main.folder_options(), default_folder),
            FormField::text("tags", host.map(|h| h.tags.join(", ")).unwrap_or_default()),
        ];
        let (title, purpose) = match host {
            Some(h) => (
                format!("Edit host {}", h.label),
                FormPurpose::EditHost(h.id.clone()),
            ),
            None => ("New host".into(), FormPurpose::NewHost),
        };
        FormState::new(title, purpose, fields)
    }

    pub(super) fn handle_hosts_key(&mut self, key: KeyEvent) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        match key.code {
            KeyCode::Tab => {
                main.folder_focus = !main.folder_focus;
                return;
            }
            KeyCode::Up => {
                if main.folder_focus {
                    let tree = main.folder_tree();
                    let cur = tree
                        .iter()
                        .position(|(id, _)| id == &main.selected_folder)
                        .unwrap_or(0);
                    let next = cur.saturating_sub(1);
                    main.selected_folder = tree[next].0.clone();
                    main.host_sel = 0;
                } else {
                    main.host_sel = main.host_sel.saturating_sub(1);
                }
                return;
            }
            KeyCode::Down => {
                if main.folder_focus {
                    let tree = main.folder_tree();
                    let cur = tree
                        .iter()
                        .position(|(id, _)| id == &main.selected_folder)
                        .unwrap_or(0);
                    let next = (cur + 1).min(tree.len().saturating_sub(1));
                    main.selected_folder = tree[next].0.clone();
                    main.host_sel = 0;
                } else if main.host_sel + 1 < main.visible_host_indices().len() {
                    main.host_sel += 1;
                }
                return;
            }
            KeyCode::Enter | KeyCode::Right => {
                if main.folder_focus {
                    main.folder_focus = false;
                } else {
                    self.connect_host_terminal();
                }
                return;
            }
            KeyCode::Left => {
                main.folder_focus = true;
                return;
            }
            KeyCode::Char('n') => {
                let form = Self::host_form(main, None);
                main.overlay = Overlay::Form(form);
                return;
            }
            KeyCode::Char('e') => {
                if let Some(host) = main.selected_host().cloned() {
                    let form = Self::host_form(main, Some(&host));
                    main.overlay = Overlay::Form(form);
                } else {
                    main.set_error("no host selected");
                }
                return;
            }
            KeyCode::Char('d') => {
                if let Some(host) = main.selected_host().cloned() {
                    main.overlay = Overlay::Confirm(ConfirmModal {
                        title: "Delete host".into(),
                        message: format!("Delete host '{}'? This cannot be undone.", host.label),
                        action: ConfirmAction::DeleteHost(host.id),
                    });
                } else {
                    main.set_error("no host selected");
                }
                return;
            }
            KeyCode::Char('s') => {
                self.connect_host_sftp();
                return;
            }
            KeyCode::Char('r') => {
                if main.folder_focus {
                    if let Some(fid) = main.selected_folder.clone() {
                        if let Some(f) = main.data.folders.iter().find(|f| f.id == fid) {
                            main.overlay = Overlay::Form(FormState::new(
                                "Rename folder",
                                FormPurpose::RenameFolder(fid),
                                vec![FormField::text("name", f.name.clone())],
                            ));
                        }
                    }
                } else if let Some(host) = main.selected_host().cloned() {
                    if host.password.as_deref().unwrap_or("").is_empty() {
                        main.set_error("host has no stored password");
                    } else {
                        let target = RevealTarget::HostPassword(host.id.clone());
                        if main.reveal.as_ref().map(|(t, _)| t) == Some(&target) {
                            main.reveal = None;
                        } else {
                            main.reveal = Some((target, Instant::now() + Duration::from_secs(15)));
                        }
                    }
                }
                return;
            }
            KeyCode::Char('f') => {
                main.overlay = Overlay::Form(FormState::new(
                    "New folder",
                    FormPurpose::NewFolder(main.selected_folder.clone()),
                    vec![FormField::text("name", "")],
                ));
                return;
            }
            KeyCode::Char('x') => {
                if main.folder_focus {
                    if let Some(fid) = main.selected_folder.clone() {
                        let name = main.folder_name_path(Some(&fid));
                        main.overlay = Overlay::Confirm(ConfirmModal {
                            title: "Delete folder".into(),
                            message: format!("Delete folder '{name}'?"),
                            action: ConfirmAction::DeleteFolder(fid),
                        });
                    } else {
                        main.set_error("cannot delete All Hosts");
                    }
                }
                return;
            }
            KeyCode::Char('/') => {
                main.filter_editing = true;
                return;
            }
            KeyCode::Char('y') => {
                if let Some(host) = main.selected_host().cloned() {
                    if let Some(pw) = host.password.filter(|p| !p.is_empty()) {
                        let token = self.clipboard.copy(&pw);
                        self.pending_copy = Some(PendingCopy {
                            token,
                            target: CopyTarget::Main(
                                "Host password copied to clipboard; clears in 2 minutes",
                            ),
                        });
                        main.set_status("copying Host password...");
                    } else {
                        main.set_error("host has no stored password");
                    }
                }
                return;
            }
            _ => {}
        }
    }

    pub(super) fn connect_host_terminal(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        let Some(host) = main.selected_host().cloned() else {
            main.set_error("no host selected");
            return;
        };
        let key = host
            .key_id
            .as_ref()
            .and_then(|id| main.data.keys.iter().find(|k| &k.id == id).cloned());
        let known = main.data.known_hosts.clone();
        let (cols, rows) = crossterm::terminal::size().unwrap_or((100, 30));
        let term_rows = rows.saturating_sub(4).max(5);
        let term_cols = cols.saturating_sub(2).max(20);
        let tab_id = main.next_tab_id;
        main.next_tab_id += 1;
        let parser = vt100::Parser::new(
            NonZeroU16::new(term_rows.max(1)).unwrap(),
            NonZeroU16::new(term_cols.max(1)).unwrap(),
            2000,
        );
        let title = format!("{} ({}@{})", host.label, host.user, host.address);
        let cmd_tx = ssh::spawn_terminal(
            tab_id,
            host,
            key,
            known,
            self.tx.clone(),
            term_cols,
            term_rows,
        );
        main.tabs.push(TerminalTab {
            id: tab_id,
            title,
            cmd_tx: Some(cmd_tx),
            parser,
            status: "connecting...".into(),
            error: None,
            closed: false,
        });
        main.active_tab = Some(main.tabs.len() - 1);
        main.terminal_focus = true;
        main.set_status("connecting...");
    }

    pub(super) fn connect_host_sftp(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if main.transfer.active.is_some() {
            main.set_error("transfer in progress; cancel it first");
            return;
        }
        let Some(host) = main.selected_host().cloned() else {
            main.set_error("no host selected");
            return;
        };
        let key = host
            .key_id
            .as_ref()
            .and_then(|id| main.data.keys.iter().find(|k| &k.id == id).cloned());
        let known = main.data.known_hosts.clone();
        let old_handle = main.transfer.transfer_reset();
        main.pending_transfer = None;
        main.module = 3;
        main.transfer.host_id = Some(host.id.clone());
        main.transfer.host_label = host.label.clone();
        main.transfer.connecting = true;
        let session_id = main.transfer.session_id;
        main.set_status(format!("connecting sftp to {}...", host.label));
        sftp::spawn_connect(session_id, old_handle, host, key, known, self.tx.clone());
    }
}
