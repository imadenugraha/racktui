use std::time::{Duration, Instant};

use crate::clipboard::ClipboardEvent;
use crate::sftp;
use crate::ui_events::AppEvent;

use super::*;

impl App {
    pub fn handle_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::HostKeyPrompt {
                host_label,
                address,
                port,
                key_type,
                fingerprint,
                trusted_fingerprint,
                mismatch,
                reply,
            } => {
                let modal = HostKeyModal {
                    host_label,
                    address,
                    port,
                    key_type,
                    fingerprint,
                    trusted_fingerprint,
                    mismatch,
                    reply: Some(reply),
                };
                if let Mode::Main(main) = &mut self.mode {
                    if matches!(main.overlay, Overlay::None) && main.pending_prompts.is_empty() {
                        main.overlay = Overlay::HostKey(modal);
                    } else {
                        main.pending_prompts.push_back(modal);
                    }
                } else {
                    // Vault locked while connecting: reject.
                    if let Some(r) = modal.reply {
                        let _ = r.send(false);
                    }
                }
            }
            AppEvent::TerminalStatus { tab_id, message } => {
                if let Mode::Main(main) = &mut self.mode
                    && let Some(tab) = main.tabs.iter_mut().find(|t| t.id == tab_id)
                {
                    tab.status = message.clone();
                    if message.is_empty() {
                        main.set_status("terminal connected");
                    }
                }
            }
            AppEvent::TerminalError { tab_id, message } => {
                if let Mode::Main(main) = &mut self.mode
                    && let Some(tab) = main.tabs.iter_mut().find(|t| t.id == tab_id)
                {
                    tab.error = Some(message.clone());
                    tab.closed = true;
                    tab.cmd_tx = None;
                    tab.abort = None;
                    main.set_error(format!("connection error: {message}"));
                }
            }
            AppEvent::TerminalData { tab_id, data } => {
                if let Mode::Main(main) = &mut self.mode {
                    let active = main
                        .active_tab
                        .and_then(|idx| main.tabs.get(idx))
                        .is_some_and(|tab| tab.id == tab_id);
                    if let Some(tab) = main.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.parser.process(&data);
                        tab.status.clear();
                    }
                    if active {
                        main.clear_terminal_selection();
                    }
                }
            }
            AppEvent::TerminalClosed { tab_id } => {
                if let Mode::Main(main) = &mut self.mode {
                    let mut title = None;
                    if let Some(tab) = main.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.closed = true;
                        tab.cmd_tx = None;
                        tab.abort = None;
                        if tab.status.is_empty() {
                            tab.status = "session closed".into();
                        }
                        title = Some(tab.title.clone());
                    }
                    if let Some(title) = title {
                        main.set_status(format!("session closed ({title})"));
                    }
                }
            }
            AppEvent::TunnelStatus {
                id,
                running,
                message,
            } => {
                if matches!(self.mode, Mode::Main(_)) {
                    if let Mode::Main(main) = &mut self.mode {
                        if running {
                            if let Some(r) = main.running_tunnels.get_mut(&id) {
                                r.message = message.clone();
                                r.active = true;
                                main.set_status(format!("tunnel running: {message}"));
                            }
                        } else if main.running_tunnels.remove(&id).is_some() {
                            main.tunnel_notes.insert(id, message.clone());
                            main.set_error(format!("tunnel error: {message}"));
                        }
                    }
                } else if running {
                    if let Some(r) = self.detached.tunnels.get_mut(&id) {
                        r.message = message;
                        r.active = true;
                    }
                } else if self.detached.tunnels.remove(&id).is_some() {
                    self.detached.tunnel_notes.insert(id, message.clone());
                    self.detached
                        .messages
                        .push_back(DetachedMessage::Error(format!("tunnel error: {message}")));
                }
            }
            AppEvent::SftpConnected {
                session_id,
                host_id,
                result,
            } => {
                let Mode::Main(main) = &mut self.mode else {
                    if let Ok(handle) = result {
                        sftp::spawn_disconnect(handle);
                    }
                    return;
                };
                if session_id != main.transfer.session_id
                    || main.transfer.host_id.as_deref() != Some(host_id.as_str())
                {
                    if let Ok(handle) = result {
                        sftp::spawn_disconnect(handle);
                    }
                    return;
                }
                main.transfer.connecting = false;
                main.transfer.connect_abort = None;
                match result {
                    Ok(handle) => {
                        main.transfer.handle = Some(handle.clone());
                        main.set_status(format!("sftp connected to {}", main.transfer.host_label));
                        sftp::spawn_list_remote(session_id, handle, ".".into(), self.tx.clone());
                    }
                    Err(e) => {
                        main.transfer.handle = None;
                        main.set_error(format!("sftp connection failed: {e}"));
                    }
                }
            }
            AppEvent::SftpListed {
                session_id,
                path,
                entries,
                error,
            } => {
                if let Mode::Main(main) = &mut self.mode
                    && session_id == main.transfer.session_id
                    && main.transfer.handle.is_some()
                {
                    if let Some(err) = error {
                        main.set_error(format!("remote list failed: {err}"));
                    } else if let Some(entries) = entries {
                        main.transfer.remote_path = path;
                        main.transfer.remote_entries = entries;
                        if main.transfer.remote_sel >= main.transfer.remote_entries.len() {
                            main.transfer.remote_sel =
                                main.transfer.remote_entries.len().saturating_sub(1);
                        }
                    }
                }
            }
            AppEvent::SftpOpDone {
                session_id,
                ok,
                message,
            } => {
                if let Mode::Main(main) = &mut self.mode
                    && session_id == main.transfer.session_id
                    && main.transfer.handle.is_some()
                {
                    if ok {
                        main.set_status(message);
                        if let Some(handle) = main.transfer.handle.clone() {
                            let path = main.transfer.remote_path.clone();
                            sftp::spawn_list_remote(session_id, handle, path, self.tx.clone());
                        }
                    } else {
                        main.set_error(message);
                    }
                }
            }
            AppEvent::UploadCheck {
                session_id,
                local_path,
                remote_path,
                exists,
                error,
            } => {
                if let Mode::Main(main) = &mut self.mode
                    && session_id == main.transfer.session_id
                    && main.transfer.handle.is_some()
                {
                    if let Some(err) = error {
                        main.set_error(format!("upload check failed: {err}"));
                    } else if exists {
                        main.pending_transfer = Some(PendingTransfer::Upload {
                            local: local_path.clone(),
                            remote: remote_path.clone(),
                        });
                        main.overlay = Overlay::Conflict(ConflictModal {
                            message: format!("Remote file exists: {remote_path}"),
                        });
                    } else {
                        self.start_upload(local_path, remote_path);
                    }
                }
            }
            AppEvent::TransferProgress {
                session_id,
                bytes,
                total,
            } => {
                if let Mode::Main(main) = &mut self.mode
                    && session_id == main.transfer.session_id
                {
                    if let Some(active) = &mut main.transfer.active {
                        active.bytes = bytes;
                        active.total = total;
                    }
                } else if let Some(transfer) = self.detached.transfer.as_mut()
                    && session_id == transfer.session_id
                    && let Some(active) = &mut transfer.active
                {
                    active.bytes = bytes;
                    active.total = total;
                }
            }
            AppEvent::TransferDone {
                session_id,
                ok,
                message,
            } => {
                if let Mode::Main(main) = &mut self.mode
                    && session_id == main.transfer.session_id
                    && main.transfer.handle.is_some()
                {
                    main.transfer.active = None;
                    if ok {
                        main.set_status(message);
                        main.transfer.reload_local();
                        if let Some(handle) = main.transfer.handle.clone() {
                            let path = main.transfer.remote_path.clone();
                            sftp::spawn_list_remote(session_id, handle, path, self.tx.clone());
                        }
                    } else {
                        main.set_error(format!("transfer failed: {message}"));
                    }
                } else if let Some(transfer) = self.detached.transfer.as_mut()
                    && session_id == transfer.session_id
                    && (transfer.handle.is_some() || transfer.active.is_some())
                {
                    transfer.active = None;
                    if ok {
                        transfer.reload_local();
                        self.detached
                            .messages
                            .push_back(DetachedMessage::Status(message));
                    } else {
                        self.detached
                            .messages
                            .push_back(DetachedMessage::Error(format!(
                                "transfer failed: {message}"
                            )));
                    }
                }
            }
        }
    }

    fn handle_clipboard_events(&mut self) {
        for event in self.clipboard.poll_events() {
            match event {
                ClipboardEvent::Copied(token) => {
                    let pending = if self
                        .pending_copy
                        .as_ref()
                        .is_some_and(|pending| pending.token == token)
                    {
                        self.pending_copy.take()
                    } else {
                        None
                    };
                    if let Some(pending) = pending {
                        match pending.target {
                            CopyTarget::Main(message) => {
                                if let Mode::Main(main) = &mut self.mode {
                                    main.set_status(message);
                                }
                            }
                            CopyTarget::Secret => {
                                if let Mode::Lock(lock) = &mut self.mode {
                                    if lock.secret().is_some() {
                                        lock.clear_error();
                                    }
                                } else if let Mode::Main(main) = &mut self.mode
                                    && let Overlay::ChangePassword(flow) = &mut main.overlay
                                {
                                    flow.error = None;
                                }
                            }
                            CopyTarget::CodesCode(index) => {
                                self.set_codes_feedback(
                                    format!(
                                        "Backup Code {} copied; clears in 2 minutes",
                                        index + 1
                                    ),
                                    false,
                                );
                            }
                            CopyTarget::CodesAll => {
                                self.set_codes_feedback(
                                    "All Backup Codes copied; clears in 2 minutes".into(),
                                    false,
                                );
                            }
                        }
                    }
                }
                ClipboardEvent::CopyFailed { token, error } => {
                    let pending = if self
                        .pending_copy
                        .as_ref()
                        .is_some_and(|pending| pending.token == token)
                    {
                        self.pending_copy.take()
                    } else {
                        None
                    };
                    if let Some(pending) = pending {
                        match pending.target {
                            CopyTarget::Main(_) => {
                                if let Mode::Main(main) = &mut self.mode {
                                    main.set_error(error.to_string());
                                }
                            }
                            CopyTarget::Secret => {
                                let message = error.to_string();
                                if let Mode::Lock(lock) = &mut self.mode {
                                    if lock.secret().is_some() {
                                        lock.set_error(message);
                                    }
                                } else if let Mode::Main(main) = &mut self.mode
                                    && let Overlay::ChangePassword(flow) = &mut main.overlay
                                {
                                    flow.error = Some(message);
                                }
                            }
                            CopyTarget::CodesCode(_) | CopyTarget::CodesAll => {
                                self.set_codes_feedback(error.to_string(), true);
                            }
                        }
                    }
                }
                ClipboardEvent::Pasted { token, result } => {
                    if let Some(pos) = self
                        .pending_paste
                        .iter()
                        .position(|(pending, _)| pending == &token)
                        && let Some((_, target)) = self.pending_paste.remove(pos)
                    {
                        self.apply_paste(target, result);
                    }
                }
                ClipboardEvent::Cleared => {
                    if let Mode::Main(main) = &mut self.mode {
                        main.set_status("clipboard cleared");
                    }
                    self.set_codes_feedback("clipboard cleared".into(), false);
                }
            }
        }
    }

    pub fn on_tick(&mut self) {
        if self.clipboard.poll_expiry() {
            if let Mode::Main(main) = &mut self.mode {
                main.set_status("clipboard cleared");
            }
            self.set_codes_feedback("clipboard cleared".into(), false);
        }
        self.handle_clipboard_events();
        if let Mode::Main(main) = &mut self.mode
            && matches!(main.overlay, Overlay::None)
            && !main.pending_prompts.is_empty()
            && let Some(next) = main.pending_prompts.pop_front()
        {
            main.overlay = Overlay::HostKey(next);
        }
        let lock_now = if let Mode::Main(main) = &mut self.mode {
            if let Some((_, until)) = &main.reveal
                && Instant::now() >= *until
            {
                main.reveal = None;
            }
            self.config.auto_lock_secs > 0
                && main.last_activity.elapsed() >= Duration::from_secs(self.config.auto_lock_secs)
        } else {
            false
        };
        if lock_now {
            self.lock();
        }
    }
}
