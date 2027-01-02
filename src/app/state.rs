use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use directories::BaseDirs;
use ratatui::layout::Rect;
use russh::client::Handle;
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use anyhow::Result;
use zeroize::Zeroize;

use crate::crypto::{Envelope, VaultKey};
use crate::forms::*;
use crate::model::*;
use crate::sftp;
use crate::ssh::SshHandler;
use crate::storage::{self, Config, Paths};
use crate::ui_events::{FileEntry, TerminalCmd};

pub struct Unlocked {
    pub envelope: Envelope,
    pub key: VaultKey,
    pub data: VaultData,
    pub status: Option<String>,
}

pub struct CodesUi {
    pub codes: Vec<String>,
    pub next: Option<Unlocked>,
    pub selected: usize,
    pub feedback: Option<(String, bool)>,
}

impl CodesUi {
    pub fn new(codes: Vec<String>, next: Unlocked) -> Self {
        Self {
            codes,
            next: Some(next),
            selected: 0,
            feedback: None,
        }
    }
}

impl Drop for CodesUi {
    fn drop(&mut self) {
        for code in &mut self.codes {
            code.zeroize();
        }
    }
}

#[derive(Debug, Clone)]
pub struct CodesOverlay {
    pub codes: Vec<String>,
    pub selected: usize,
    pub feedback: Option<(String, bool)>,
}

impl CodesOverlay {
    pub fn new(codes: Vec<String>) -> Self {
        Self {
            codes,
            selected: 0,
            feedback: None,
        }
    }
}

impl Drop for CodesOverlay {
    fn drop(&mut self) {
        for code in &mut self.codes {
            code.zeroize();
        }
    }
}

pub enum LockUi {
    Password {
        secret: SecretInput,
        error: Option<String>,
    },
    SetupEnter {
        secret: SecretInput,
        error: Option<String>,
    },
    SetupConfirm {
        first: String,
        secret: SecretInput,
        error: Option<String>,
    },
    BackupEnter {
        secret: SecretInput,
        error: Option<String>,
    },
    BackupNew {
        data: VaultData,
        secret: SecretInput,
        error: Option<String>,
    },
    BackupConfirm {
        data: VaultData,
        first: String,
        secret: SecretInput,
        error: Option<String>,
    },
    ImportPath {
        input: String,
        error: Option<String>,
    },
    ImportPassphrase {
        path: PathBuf,
        input: String,
        error: Option<String>,
    },
    ImportNew {
        data: VaultData,
        secret: SecretInput,
        error: Option<String>,
    },
    ImportConfirm {
        data: VaultData,
        first: String,
        secret: SecretInput,
        error: Option<String>,
    },
    ImportReplace {
        data: VaultData,
        password: String,
        backup: Option<PathBuf>,
        error: Option<String>,
    },
}

impl Drop for LockUi {
    fn drop(&mut self) {
        match self {
            LockUi::SetupConfirm { first, .. }
            | LockUi::BackupConfirm { first, .. }
            | LockUi::ImportConfirm { first, .. } => first.zeroize(),
            LockUi::ImportPassphrase { input, .. } => input.zeroize(),
            LockUi::ImportReplace { password, .. } => password.zeroize(),
            _ => {}
        }
    }
}

impl LockUi {
    pub(super) fn secret_mut(&mut self) -> Option<&mut SecretInput> {
        match self {
            LockUi::Password { secret, .. }
            | LockUi::SetupEnter { secret, .. }
            | LockUi::SetupConfirm { secret, .. }
            | LockUi::BackupEnter { secret, .. }
            | LockUi::BackupNew { secret, .. }
            | LockUi::BackupConfirm { secret, .. }
            | LockUi::ImportNew { secret, .. }
            | LockUi::ImportConfirm { secret, .. } => Some(secret),
            _ => None,
        }
    }

    pub(super) fn secret(&self) -> Option<&SecretInput> {
        match self {
            LockUi::Password { secret, .. }
            | LockUi::SetupEnter { secret, .. }
            | LockUi::SetupConfirm { secret, .. }
            | LockUi::BackupEnter { secret, .. }
            | LockUi::BackupNew { secret, .. }
            | LockUi::BackupConfirm { secret, .. }
            | LockUi::ImportNew { secret, .. }
            | LockUi::ImportConfirm { secret, .. } => Some(secret),
            _ => None,
        }
    }

    pub(super) fn can_generate(&self) -> bool {
        matches!(
            self,
            LockUi::SetupEnter { .. } | LockUi::BackupNew { .. } | LockUi::ImportNew { .. }
        )
    }

    pub(super) fn clear_error(&mut self) {
        let (LockUi::Password { error, .. }
        | LockUi::SetupEnter { error, .. }
        | LockUi::SetupConfirm { error, .. }
        | LockUi::BackupEnter { error, .. }
        | LockUi::BackupNew { error, .. }
        | LockUi::BackupConfirm { error, .. }
        | LockUi::ImportPath { error, .. }
        | LockUi::ImportPassphrase { error, .. }
        | LockUi::ImportNew { error, .. }
        | LockUi::ImportConfirm { error, .. }
        | LockUi::ImportReplace { error, .. }) = self;
        *error = None;
    }

    pub(super) fn set_error(&mut self, message: String) {
        let (LockUi::Password { error, .. }
        | LockUi::SetupEnter { error, .. }
        | LockUi::SetupConfirm { error, .. }
        | LockUi::BackupEnter { error, .. }
        | LockUi::BackupNew { error, .. }
        | LockUi::BackupConfirm { error, .. }
        | LockUi::ImportPath { error, .. }
        | LockUi::ImportPassphrase { error, .. }
        | LockUi::ImportNew { error, .. }
        | LockUi::ImportConfirm { error, .. }
        | LockUi::ImportReplace { error, .. }) = self;
        *error = Some(message);
    }
}

#[allow(clippy::large_enum_variant)] // Single app state; boxing would only add indirection.
pub enum Mode {
    Lock(LockUi),
    ShowCodes(CodesUi),
    Main(MainState),
}

pub struct HostKeyModal {
    pub host_label: String,
    pub address: String,
    pub port: u16,
    pub key_type: String,
    pub fingerprint: String,
    pub trusted_fingerprint: Option<String>,
    pub mismatch: bool,
    pub reply: Option<oneshot::Sender<bool>>,
}

pub enum Overlay {
    None,
    Form(FormState),
    Confirm(ConfirmModal),
    HostKey(HostKeyModal),
    Conflict(ConflictModal),
    ChangePassword(ChangePwFlow),
    ShowCodes(CodesOverlay),
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PwStep {
    Current,
    New,
    Confirm,
}

pub struct ChangePwFlow {
    pub step: PwStep,
    pub secret: SecretInput,
    pub first_new: String,
    pub error: Option<String>,
}

impl Drop for ChangePwFlow {
    fn drop(&mut self) {
        self.first_new.zeroize();
    }
}

pub struct TerminalTab {
    pub id: u64,
    pub title: String,
    pub cmd_tx: Option<mpsc::UnboundedSender<TerminalCmd>>,
    pub abort: Option<AbortHandle>,
    pub parser: vt100::Parser,
    pub status: String,
    pub error: Option<String>,
    pub closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalPos {
    pub row: u16,
    pub col: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSelection {
    pub anchor: TerminalPos,
    pub focus: TerminalPos,
    pub dragging: bool,
    pub moved: bool,
}

impl TerminalSelection {
    pub(super) fn normalized(&self) -> (TerminalPos, TerminalPos) {
        if (self.anchor.row, self.anchor.col) <= (self.focus.row, self.focus.col) {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    pub fn contains(&self, row: u16, col: u16) -> bool {
        let (start, end) = self.normalized();
        if row < start.row || row > end.row {
            return false;
        }
        if start.row == end.row {
            return col >= start.col && col <= end.col;
        }
        if row == start.row {
            return col >= start.col;
        }
        if row == end.row {
            return col <= end.col;
        }
        true
    }

    pub(super) fn text(&self, screen: &vt100::Screen) -> String {
        let (start, end) = self.normalized();
        let end_col = end.col.saturating_add(1);
        screen.contents_between(start.row, start.col, end.row, end_col)
    }
}

pub struct ActiveTransfer {
    pub label: String,
    pub bytes: u64,
    pub total: u64,
    pub cancel: Arc<AtomicBool>,
}

pub struct TransferState {
    pub session_id: u64,
    pub host_id: Option<String>,
    pub host_label: String,
    pub handle: Option<Arc<Handle<SshHandler>>>,
    pub connect_abort: Option<AbortHandle>,
    pub connecting: bool,
    pub local_dir: PathBuf,
    pub local_entries: Vec<FileEntry>,
    pub local_sel: usize,
    pub remote_path: String,
    pub remote_entries: Vec<FileEntry>,
    pub remote_sel: usize,
    pub focus_local: bool,
    pub active: Option<ActiveTransfer>,
}

impl TransferState {
    pub(super) fn new(config: &Config) -> Self {
        let home = BaseDirs::new()
            .map(|b| b.home_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("/"));
        let local_dir = config
            .last_local_dir
            .as_ref()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or(home);
        let local_entries = sftp::list_local(&local_dir).unwrap_or_default();
        Self {
            session_id: 0,
            host_id: None,
            host_label: String::new(),
            handle: None,
            connect_abort: None,
            connecting: false,
            local_dir,
            local_entries,
            local_sel: 0,
            remote_path: ".".into(),
            remote_entries: Vec::new(),
            remote_sel: 0,
            focus_local: true,
            active: None,
        }
    }

    pub(super) fn reload_local(&mut self) {
        self.local_entries = sftp::list_local(&self.local_dir).unwrap_or_default();
        if self.local_sel >= self.local_entries.len() {
            self.local_sel = self.local_entries.len().saturating_sub(1);
        }
    }

    pub(super) fn transfer_reset(&mut self) -> Option<Arc<Handle<SshHandler>>> {
        self.session_id = self.session_id.wrapping_add(1);
        if let Some(active) = self.active.take() {
            active.cancel.store(true, Ordering::Relaxed);
        }
        if let Some(abort) = self.connect_abort.take() {
            abort.abort();
        }
        self.connecting = false;
        self.host_id = None;
        self.host_label.clear();
        self.remote_path = ".".into();
        self.remote_entries.clear();
        self.remote_sel = 0;
        self.focus_local = true;
        self.handle.take()
    }
}

pub struct RunningTunnel {
    pub abort: AbortHandle,
    pub message: String,
    pub active: bool,
}

pub struct MainState {
    pub envelope: Envelope,
    pub key: VaultKey,
    pub data: VaultData,
    pub module: usize,
    pub status: String,
    pub status_error: bool,
    pub last_activity: Instant,
    pub reveal: Option<(RevealTarget, Instant)>,
    pub selected_folder: Option<String>,
    pub folder_focus: bool,
    pub host_sel: usize,
    pub filter: String,
    pub filter_editing: bool,
    pub key_sel: usize,
    pub tunnel_sel: usize,
    pub running_tunnels: HashMap<String, RunningTunnel>,
    pub tunnel_notes: HashMap<String, String>,
    pub transfer: TransferState,
    pub tabs: Vec<TerminalTab>,
    pub active_tab: Option<usize>,
    pub terminal_focus: bool,
    pub terminal_area: Rect,
    pub terminal_selection: Option<TerminalSelection>,
    pub prefix_pending: bool,
    pub next_tab_id: u64,
    pub overlay: Overlay,
    pub pending_prompts: VecDeque<HostKeyModal>,
    pub pending_transfer: Option<PendingTransfer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevealTarget {
    HostPassword(String),
    KeyPrivate(String),
}

impl MainState {
    pub fn new(unlocked: Unlocked, config: &Config) -> Self {
        let mut status = unlocked.status.unwrap_or_default();
        if status.is_empty() {
            status = "unlocked".into();
        }
        Self {
            envelope: unlocked.envelope,
            key: unlocked.key,
            data: unlocked.data,
            module: 0,
            status,
            status_error: false,
            last_activity: Instant::now(),
            reveal: None,
            selected_folder: None,
            folder_focus: true,
            host_sel: 0,
            filter: String::new(),
            filter_editing: false,
            key_sel: 0,
            tunnel_sel: 0,
            running_tunnels: HashMap::new(),
            tunnel_notes: HashMap::new(),
            transfer: TransferState::new(config),
            tabs: Vec::new(),
            active_tab: None,
            terminal_focus: false,
            terminal_area: Rect::default(),
            terminal_selection: None,
            prefix_pending: false,
            next_tab_id: 1,
            overlay: Overlay::None,
            pending_prompts: VecDeque::new(),
            pending_transfer: None,
        }
    }

    pub fn save(&mut self, paths: &Paths) -> Result<()> {
        let env = self.envelope.with_data(&self.data, &self.key)?;
        storage::write_private(&paths.vault(), &env.to_bytes()?)?;
        self.envelope = env;
        Ok(())
    }

    pub fn folder_tree(&self) -> Vec<(Option<String>, String)> {
        let mut out = vec![(None, "All Hosts".to_string())];
        fn walk(
            data: &VaultData,
            parent: Option<&str>,
            depth: usize,
            out: &mut Vec<(Option<String>, String)>,
        ) {
            let mut children: Vec<&Folder> = data
                .folders
                .iter()
                .filter(|f| f.parent_id.as_deref() == parent)
                .collect();
            children.sort_by_key(|a| a.name.to_lowercase());
            for f in children {
                out.push((
                    Some(f.id.clone()),
                    format!("{}{}", "  ".repeat(depth), f.name),
                ));
                walk(data, Some(&f.id), depth + 1, out);
            }
        }
        walk(&self.data, None, 0, &mut out);
        out
    }

    pub fn folder_name_path(&self, id: Option<&str>) -> String {
        let mut parts = Vec::new();
        let mut cur = id;
        let mut guard = 0;
        while let Some(cid) = cur {
            if guard > 64 {
                break;
            }
            guard += 1;
            if let Some(f) = self.data.folders.iter().find(|f| f.id == cid) {
                parts.push(f.name.clone());
                cur = f.parent_id.as_deref();
            } else {
                break;
            }
        }
        parts.reverse();
        if parts.is_empty() {
            "(root)".into()
        } else {
            parts.join("/")
        }
    }

    pub fn visible_host_indices(&self) -> Vec<usize> {
        crate::domain::visible_host_indices(
            &self.data,
            self.selected_folder.as_deref(),
            &self.filter,
        )
    }

    pub fn selected_host(&self) -> Option<&Host> {
        let idxs = self.visible_host_indices();
        idxs.get(self.host_sel)
            .and_then(|i| self.data.hosts.get(*i))
    }

    pub fn selected_key(&self) -> Option<&SshKeyRecord> {
        self.data.keys.get(self.key_sel)
    }

    pub fn selected_tunnel(&self) -> Option<&Tunnel> {
        self.data.tunnels.get(self.tunnel_sel)
    }

    pub fn clear_terminal_selection(&mut self) {
        self.terminal_selection = None;
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_error = false;
    }

    pub fn set_error(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_error = true;
    }

    pub fn save_or_error(&mut self, paths: &Paths, ok_msg: impl Into<String>) {
        match self.save(paths) {
            Ok(()) => self.set_status(ok_msg),
            Err(e) => self.set_error(format!("save failed: {e:#}")),
        }
    }

    pub fn close_all_network(&mut self) {
        for tab in &mut self.tabs {
            if let Some(tx) = &tab.cmd_tx {
                let _ = tx.send(TerminalCmd::Close);
            }
            if let Some(abort) = &tab.abort {
                abort.abort();
            }
        }
        for (_, running) in self.running_tunnels.drain() {
            running.abort.abort();
        }
        if let Some(active) = &self.transfer.active {
            active.cancel.store(true, Ordering::Relaxed);
        }
        if let Some(abort) = self.transfer.connect_abort.take() {
            abort.abort();
        }
        self.transfer.handle = None;
    }

    pub fn disconnect_sftp(&mut self) -> bool {
        let had_session = self.transfer.handle.is_some()
            || self.transfer.connecting
            || self.transfer.host_id.is_some();
        if !had_session {
            self.set_error("not connected to a host");
            return false;
        }
        let cancelled = self.transfer.active.is_some();
        let old_handle = self.transfer.transfer_reset();
        if let Some(handle) = old_handle {
            sftp::spawn_disconnect(handle);
        }
        self.pending_transfer = None;
        if cancelled {
            self.set_status("SFTP disconnected; transfer cancelled");
        } else {
            self.set_status("SFTP disconnected");
        }
        true
    }
}

impl MainState {
    pub fn key_options(&self) -> Vec<ChoiceOption> {
        let mut v = vec![ChoiceOption::new("(none)", "")];
        v.extend(
            self.data
                .keys
                .iter()
                .map(|k| ChoiceOption::new(k.name.clone(), k.id.clone())),
        );
        v
    }
    pub fn folder_options(&self) -> Vec<ChoiceOption> {
        let mut v = vec![ChoiceOption::new("(root)", "")];
        for (id, label) in self.folder_tree().into_iter().skip(1) {
            if let Some(id) = id {
                v.push(ChoiceOption::new(label, id));
            }
        }
        v
    }
    pub fn host_options(&self) -> Vec<ChoiceOption> {
        self.data
            .hosts
            .iter()
            .map(|h| {
                ChoiceOption::new(
                    format!("{} ({}@{})", h.label, h.user, h.address),
                    h.id.clone(),
                )
            })
            .collect()
    }
}
