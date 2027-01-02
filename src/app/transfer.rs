use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::event::{KeyCode, KeyEvent};

use crate::sftp;

use super::*;

impl App {
    pub(super) fn handle_transfer_key(&mut self, key: KeyEvent) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if key.code == KeyCode::Esc {
            if let Some(active) = &main.transfer.active {
                active.cancel.store(true, Ordering::Relaxed);
                main.set_status("cancelling transfer...");
            }
            return;
        }
        match key.code {
            KeyCode::Tab => {
                main.transfer.focus_local = !main.transfer.focus_local;
                return;
            }
            KeyCode::Char('c') => {
                if main.data.hosts.is_empty() {
                    main.set_error("no hosts defined");
                } else {
                    let form = FormState::new(
                        "Connect SFTP to host",
                        FormPurpose::TransferConnectHost,
                        vec![FormField::choice(
                            "host",
                            main.host_options(),
                            main.data.hosts[0].id.clone(),
                        )],
                    );
                    main.overlay = Overlay::Form(form);
                }
                return;
            }
            KeyCode::Up | KeyCode::Down => {
                let delta: i32 = if key.code == KeyCode::Up { -1 } else { 1 };
                if main.transfer.focus_local {
                    let len = main.transfer.local_entries.len() as i32;
                    if len > 0 {
                        main.transfer.local_sel =
                            (main.transfer.local_sel as i32 + delta).clamp(0, len - 1) as usize;
                    }
                } else {
                    let len = main.transfer.remote_entries.len() as i32;
                    if len > 0 {
                        main.transfer.remote_sel =
                            (main.transfer.remote_sel as i32 + delta).clamp(0, len - 1) as usize;
                    }
                }
                return;
            }
            KeyCode::Left | KeyCode::Backspace => {
                if main.transfer.focus_local {
                    let parent = sftp::local_parent(&main.transfer.local_dir);
                    main.transfer.local_dir = parent;
                    main.transfer.local_sel = 0;
                    main.transfer.reload_local();
                    self.config.last_local_dir =
                        Some(main.transfer.local_dir.to_string_lossy().to_string());
                    self.persist_config();
                } else if main.transfer.handle.is_some() {
                    let parent = sftp::parent_path(&main.transfer.remote_path);
                    main.transfer.remote_path = parent.clone();
                    main.transfer.remote_sel = 0;
                    let handle = main.transfer.handle.clone().unwrap();
                    sftp::spawn_list_remote(
                        main.transfer.session_id,
                        handle,
                        parent,
                        self.tx.clone(),
                    );
                }
                return;
            }
            KeyCode::Enter | KeyCode::Right => {
                self.transfer_activate_selected();
                return;
            }
            KeyCode::Char('u') => {
                self.transfer_upload_selected();
                return;
            }
            KeyCode::Char('d') => {
                self.transfer_download_selected();
                return;
            }
            KeyCode::Char('m') => {
                if main.transfer.handle.is_some() {
                    main.overlay = Overlay::Form(FormState::new(
                        "Create remote directory",
                        FormPurpose::SftpMkdir,
                        vec![FormField::text("name", "")],
                    ));
                } else {
                    main.set_error("not connected to a host");
                }
                return;
            }
            KeyCode::Char('r') => {
                self.transfer_rename_selected();
                return;
            }
            KeyCode::Char('x') => {
                self.transfer_delete_selected();
                return;
            }
            _ => {}
        }
    }

    fn transfer_activate_selected(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if main.transfer.focus_local {
            let Some(entry) = main
                .transfer
                .local_entries
                .get(main.transfer.local_sel)
                .cloned()
            else {
                return;
            };
            if entry.is_dir {
                let next = if entry.name == ".." {
                    sftp::local_parent(&main.transfer.local_dir)
                } else {
                    main.transfer.local_dir.join(&entry.name)
                };
                main.transfer.local_dir = next;
                main.transfer.local_sel = 0;
                main.transfer.reload_local();
                self.config.last_local_dir =
                    Some(main.transfer.local_dir.to_string_lossy().to_string());
                self.persist_config();
            } else {
                self.transfer_upload_selected();
            }
        } else {
            let Some(entry) = main
                .transfer
                .remote_entries
                .get(main.transfer.remote_sel)
                .cloned()
            else {
                return;
            };
            if entry.is_dir {
                let next = if entry.name == ".." {
                    sftp::parent_path(&main.transfer.remote_path)
                } else {
                    sftp::join_path(&main.transfer.remote_path, &entry.name)
                };
                if let Some(handle) = main.transfer.handle.clone() {
                    main.transfer.remote_path = next.clone();
                    main.transfer.remote_sel = 0;
                    sftp::spawn_list_remote(
                        main.transfer.session_id,
                        handle,
                        next,
                        self.tx.clone(),
                    );
                }
            } else {
                self.transfer_download_selected();
            }
        }
    }

    fn transfer_upload_selected(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        let Some(handle) = main.transfer.handle.clone() else {
            main.set_error("not connected to a host");
            return;
        };
        if main.transfer.active.is_some() {
            main.set_error("transfer already active; Esc to cancel");
            return;
        }
        let Some(entry) = main
            .transfer
            .local_entries
            .get(main.transfer.local_sel)
            .cloned()
        else {
            main.set_error("no local file selected");
            return;
        };
        if entry.is_dir {
            main.set_error("directories not supported; open the directory first");
            return;
        }
        let local = main
            .transfer
            .local_dir
            .join(&entry.name)
            .to_string_lossy()
            .to_string();
        let remote = sftp::join_path(&main.transfer.remote_path, &entry.name);
        main.set_status(format!("checking remote {}...", remote));
        sftp::spawn_check_upload(
            main.transfer.session_id,
            handle,
            local,
            remote,
            self.tx.clone(),
        );
    }

    fn transfer_download_selected(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if main.transfer.handle.is_none() {
            main.set_error("not connected to a host");
            return;
        }
        if main.transfer.active.is_some() {
            main.set_error("transfer already active; Esc to cancel");
            return;
        }
        let Some(entry) = main
            .transfer
            .remote_entries
            .get(main.transfer.remote_sel)
            .cloned()
        else {
            main.set_error("no remote file selected");
            return;
        };
        if entry.is_dir {
            main.set_error("directories not supported; open the directory first");
            return;
        }
        let local_path = main.transfer.local_dir.join(&entry.name);
        let remote = sftp::join_path(&main.transfer.remote_path, &entry.name);
        if local_path.exists() {
            main.pending_transfer = Some(PendingTransfer::Download {
                remote: remote.clone(),
                local: local_path.to_string_lossy().to_string(),
            });
            main.overlay = Overlay::Conflict(ConflictModal {
                message: format!("Local file exists: {}", local_path.display()),
            });
        } else {
            self.start_download(remote, local_path.to_string_lossy().to_string());
        }
    }

    fn transfer_rename_selected(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if main.transfer.focus_local {
            let Some(entry) = main
                .transfer
                .local_entries
                .get(main.transfer.local_sel)
                .cloned()
            else {
                return;
            };
            if entry.name == ".." {
                return;
            }
            let path = main.transfer.local_dir.join(&entry.name);
            main.overlay = Overlay::Form(FormState::new(
                "Rename local item",
                FormPurpose::SftpRenameLocal(path),
                vec![FormField::text("new name", entry.name)],
            ));
        } else {
            if main.transfer.handle.is_none() {
                main.set_error("not connected to a host");
                return;
            }
            let Some(entry) = main
                .transfer
                .remote_entries
                .get(main.transfer.remote_sel)
                .cloned()
            else {
                return;
            };
            if entry.name == ".." {
                return;
            }
            let path = sftp::join_path(&main.transfer.remote_path, &entry.name);
            main.overlay = Overlay::Form(FormState::new(
                "Rename remote item",
                FormPurpose::SftpRenameRemote(path),
                vec![FormField::text("new name", entry.name)],
            ));
        }
    }

    fn transfer_delete_selected(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if main.transfer.focus_local {
            let Some(entry) = main
                .transfer
                .local_entries
                .get(main.transfer.local_sel)
                .cloned()
            else {
                return;
            };
            if entry.name == ".." {
                return;
            }
            let path = main.transfer.local_dir.join(&entry.name);
            main.overlay = Overlay::Confirm(ConfirmModal {
                title: "Delete local item".into(),
                message: format!("Delete {}?", path.display()),
                action: ConfirmAction::SftpDeleteLocal(path),
            });
        } else {
            if main.transfer.handle.is_none() {
                main.set_error("not connected to a host");
                return;
            }
            let Some(entry) = main
                .transfer
                .remote_entries
                .get(main.transfer.remote_sel)
                .cloned()
            else {
                return;
            };
            if entry.name == ".." {
                return;
            }
            let path = sftp::join_path(&main.transfer.remote_path, &entry.name);
            main.overlay = Overlay::Confirm(ConfirmModal {
                title: "Delete remote item".into(),
                message: format!("Delete {}?", path),
                action: ConfirmAction::SftpDeleteRemote {
                    path,
                    is_dir: entry.is_dir,
                },
            });
        }
    }

    pub(super) fn start_download(&mut self, remote: String, local: String) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if main.transfer.active.is_some() {
            main.set_error("transfer already active; Esc to cancel");
            return;
        }
        let Some(handle) = main.transfer.handle.clone() else {
            main.set_error("not connected to a host");
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        main.transfer.active = Some(ActiveTransfer {
            label: format!("download {}", remote),
            bytes: 0,
            total: 0,
            cancel: cancel.clone(),
        });
        main.pending_transfer = None;
        main.overlay = Overlay::None;
        main.set_status(format!("downloading {remote}..."));
        sftp::spawn_download(
            main.transfer.session_id,
            handle,
            remote,
            local,
            cancel,
            self.tx.clone(),
        );
    }

    pub(super) fn start_upload(&mut self, local: String, remote: String) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if main.transfer.active.is_some() {
            main.set_error("transfer already active; Esc to cancel");
            return;
        }
        let Some(handle) = main.transfer.handle.clone() else {
            main.set_error("not connected to a host");
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        main.transfer.active = Some(ActiveTransfer {
            label: format!("upload {}", local),
            bytes: 0,
            total: 0,
            cancel: cancel.clone(),
        });
        main.pending_transfer = None;
        main.overlay = Overlay::None;
        main.set_status(format!("uploading {local}..."));
        sftp::spawn_upload(
            main.transfer.session_id,
            handle,
            local,
            remote,
            cancel,
            self.tx.clone(),
        );
    }

    pub(super) fn conflict_overwrite(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        main.overlay = Overlay::None;
        let Some(pending) = main.pending_transfer.take() else {
            return;
        };
        match pending {
            PendingTransfer::Upload { local, remote } => self.start_upload(local, remote),
            PendingTransfer::Download { remote, local } => self.start_download(remote, local),
        }
    }

    pub(super) fn conflict_skip(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        main.overlay = Overlay::None;
        main.pending_transfer = None;
        main.set_status("skipped existing file");
    }
}
