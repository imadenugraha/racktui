use std::collections::{HashMap, VecDeque};
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use directories::BaseDirs;
use ratatui::layout::Rect;
use russh::client::Handle;
use russh::keys::ssh_key::LineEnding;
use russh::keys::{Algorithm, PrivateKey};
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use crate::clipboard::{
    ClipboardEvent, ClipboardReadError, ClipboardService, CopyToken, PasteToken,
};
use crate::crypto::{
    Envelope, MIN_PASSWORD_LEN, VaultKey, create_export, create_vault, generate_master_password,
};
use crate::domain::{parse_port, parse_tags, trust_known_host, validate_tunnel};
use crate::forms::*;
use crate::model::*;
use crate::sftp;
use crate::ssh::{self, SshHandler};
use crate::storage::{self, Config, Paths};
use crate::tunnel;
use crate::ui_events::{AppEvent, EventTx, FileEntry, TerminalCmd};

pub struct Unlocked {
    pub envelope: Envelope,
    pub key: VaultKey,
    pub data: VaultData,
    pub status: Option<String>,
}

pub struct CodesUi {
    pub codes: Vec<String>,
    pub next: Unlocked,
    pub selected: usize,
    pub feedback: Option<(String, bool)>,
}

impl CodesUi {
    pub fn new(codes: Vec<String>, next: Unlocked) -> Self {
        Self {
            codes,
            next,
            selected: 0,
            feedback: None,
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

impl LockUi {
    fn secret_mut(&mut self) -> Option<&mut SecretInput> {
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

    fn secret(&self) -> Option<&SecretInput> {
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

    fn can_generate(&self) -> bool {
        matches!(
            self,
            LockUi::SetupEnter { .. } | LockUi::BackupNew { .. } | LockUi::ImportNew { .. }
        )
    }

    fn clear_error(&mut self) {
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

    fn set_error(&mut self, message: String) {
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

enum SecretAction {
    Generate,
    Paste,
    Copy,
}

fn move_code_selection(codes: &[String], selected: &mut usize, delta: i32) {
    if codes.is_empty() {
        *selected = 0;
        return;
    }
    let len = codes.len() as i32;
    *selected = ((*selected as i32 + delta).rem_euclid(len)) as usize;
}

fn confirm_secret(first: &str, generated: bool) -> SecretInput {
    if generated {
        SecretInput::generated(first.to_string())
    } else {
        SecretInput::default()
    }
}

fn export_passphrase_form(path: PathBuf) -> FormState {
    FormState::new(
        "Export passphrase (cannot be recovered)",
        FormPurpose::ExportPassphrase(path),
        vec![
            FormField::masked("passphrase (min 12)", ""),
            FormField::masked("confirm passphrase", ""),
        ],
    )
}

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

pub struct TerminalTab {
    pub id: u64,
    pub title: String,
    pub cmd_tx: Option<mpsc::UnboundedSender<TerminalCmd>>,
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
    fn normalized(&self) -> (TerminalPos, TerminalPos) {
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

    fn text(&self, screen: &vt100::Screen) -> String {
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
    fn new(config: &Config) -> Self {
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

    fn reload_local(&mut self) {
        self.local_entries = sftp::list_local(&self.local_dir).unwrap_or_default();
        if self.local_sel >= self.local_entries.len() {
            self.local_sel = self.local_entries.len().saturating_sub(1);
        }
    }

    fn transfer_reset(&mut self) -> Option<Arc<Handle<SshHandler>>> {
        self.session_id = self.session_id.wrapping_add(1);
        if let Some(active) = self.active.take() {
            active.cancel.store(true, Ordering::Relaxed);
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
            children.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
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
        }
        for (_, running) in self.running_tunnels.drain() {
            running.abort.abort();
        }
        if let Some(active) = &self.transfer.active {
            active.cancel.store(true, Ordering::Relaxed);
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

enum CopyTarget {
    Main(&'static str),
    Secret,
    CodesCode(usize),
    CodesAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteTarget {
    LockSecret,
    LockImportPath,
    LockImportPassphrase,
    ChangePassword,
    FormField,
}

struct PendingCopy {
    token: CopyToken,
    target: CopyTarget,
}

pub struct App {
    pub paths: Paths,
    pub config: Config,
    pub tx: EventTx,
    pub mode: Mode,
    pub should_quit: bool,
    pub click_zones: Vec<(Rect, ClickAction)>,
    clipboard: ClipboardService,
    pending_copy: Option<PendingCopy>,
    pub pending_paste: VecDeque<(PasteToken, PasteTarget)>,
}

impl App {
    pub fn new(paths: Paths, config: Config, tx: EventTx) -> Self {
        Self::with_clipboard(paths, config, tx, ClipboardService::system())
    }

    pub fn with_clipboard(
        paths: Paths,
        config: Config,
        tx: EventTx,
        clipboard: ClipboardService,
    ) -> Self {
        let has_vault = paths.vault().exists();
        let mode = if has_vault {
            Mode::Lock(LockUi::Password {
                secret: SecretInput::default(),
                error: None,
            })
        } else {
            Mode::Lock(LockUi::SetupEnter {
                secret: SecretInput::default(),
                error: None,
            })
        };
        Self {
            paths,
            config,
            tx,
            mode,
            should_quit: false,
            click_zones: Vec::new(),
            clipboard,
            pending_copy: None,
            pending_paste: VecDeque::new(),
        }
    }

    fn base_dirs() -> Option<BaseDirs> {
        BaseDirs::new()
    }

    fn expand_path(input: &str) -> PathBuf {
        let trimmed = input.trim();
        if trimmed == "~" {
            if let Some(d) = Self::base_dirs() {
                return d.home_dir().to_path_buf();
            }
        }
        if let Some(rest) = trimmed.strip_prefix("~/") {
            if let Some(d) = Self::base_dirs() {
                return d.home_dir().join(rest);
            }
        }
        PathBuf::from(trimmed)
    }

    pub fn load_envelope(&self) -> Result<Envelope> {
        let bytes = std::fs::read(self.paths.vault())?;
        Envelope::parse(&bytes)
    }

    pub fn enter_main(&mut self, unlocked: Unlocked) {
        let main = MainState::new(unlocked, &self.config);
        self.mode = Mode::Main(main);
        self.pending_copy = None;
        self.pending_paste.clear();
    }

    pub fn shutdown(&mut self) {
        if let Mode::Main(main) = &mut self.mode {
            main.close_all_network();
        }
        self.clipboard.clear();
        self.pending_copy = None;
        self.pending_paste.clear();
        self.clipboard.flush();
    }

    fn request_quit(&mut self) {
        self.clipboard.clear();
        self.pending_copy = None;
        self.pending_paste.clear();
        self.should_quit = true;
    }

    fn lock(&mut self) {
        if let Mode::Main(main) = &mut self.mode {
            main.close_all_network();
        }
        self.clipboard.clear();
        self.pending_copy = None;
        self.pending_paste.clear();
        let lock = match self.load_envelope() {
            Ok(_) => LockUi::Password {
                secret: SecretInput::default(),
                error: None,
            },
            Err(e) => LockUi::Password {
                secret: SecretInput::default(),
                error: Some(format!("cannot read vault: {e:#}")),
            },
        };
        self.mode = Mode::Lock(lock);
    }

    pub fn submit_lock(&mut self) {
        self.pending_paste.clear();
        let mode = std::mem::replace(
            &mut self.mode,
            Mode::Lock(LockUi::Password {
                secret: SecretInput::default(),
                error: None,
            }),
        );
        match mode {
            Mode::Lock(lock) => self.handle_lock_submit(lock),
            other => self.mode = other,
        }
    }

    fn handle_lock_submit(&mut self, lock: LockUi) {
        match lock {
            LockUi::Password { secret, .. } => {
                let result = self
                    .load_envelope()
                    .and_then(|env| env.unlock_password(&secret.text).map(|(k, d)| (env, k, d)));
                match result {
                    Ok((envelope, key, data)) => {
                        self.enter_main(Unlocked {
                            envelope,
                            key,
                            data,
                            status: Some("vault unlocked".into()),
                        });
                    }
                    Err(e) => {
                        self.mode = Mode::Lock(LockUi::Password {
                            secret: SecretInput::default(),
                            error: Some(format!("{e:#}")),
                        });
                    }
                }
            }
            LockUi::SetupEnter { secret, .. } => {
                if secret.text.chars().count() < MIN_PASSWORD_LEN {
                    self.mode = Mode::Lock(LockUi::SetupEnter {
                        secret,
                        error: Some(format!(
                            "master password must be at least {MIN_PASSWORD_LEN} characters"
                        )),
                    });
                } else {
                    let first = secret.text;
                    let confirm = confirm_secret(&first, secret.generated);
                    self.mode = Mode::Lock(LockUi::SetupConfirm {
                        first,
                        secret: confirm,
                        error: None,
                    });
                }
            }
            LockUi::SetupConfirm { first, secret, .. } => {
                if secret.text != first {
                    self.mode = Mode::Lock(LockUi::SetupConfirm {
                        first,
                        secret: SecretInput::default(),
                        error: Some("passwords do not match".into()),
                    });
                    return;
                }
                let data = VaultData::default();
                match create_vault(&data, &secret.text) {
                    Ok((env, key, codes)) => {
                        let bytes = match env.to_bytes() {
                            Ok(b) => b,
                            Err(e) => {
                                self.mode = Mode::Lock(LockUi::SetupConfirm {
                                    first,
                                    secret: SecretInput::default(),
                                    error: Some(format!("{e:#}")),
                                });
                                return;
                            }
                        };
                        if let Err(e) = storage::write_private(&self.paths.vault(), &bytes) {
                            self.mode = Mode::Lock(LockUi::SetupConfirm {
                                first,
                                secret: SecretInput::default(),
                                error: Some(format!("save vault failed: {e:#}")),
                            });
                            return;
                        }
                        self.mode = Mode::ShowCodes(CodesUi::new(
                            codes,
                            Unlocked {
                                envelope: env,
                                key,
                                data,
                                status: Some("vault created".into()),
                            },
                        ));
                    }
                    Err(e) => {
                        self.mode = Mode::Lock(LockUi::SetupConfirm {
                            first,
                            secret: SecretInput::default(),
                            error: Some(format!("{e:#}")),
                        });
                    }
                }
            }
            LockUi::BackupEnter { secret, .. } => {
                let result = self
                    .load_envelope()
                    .and_then(|env| env.unlock_backup_code(&secret.text));
                match result {
                    Ok((_old_key, data, _idx)) => {
                        self.mode = Mode::Lock(LockUi::BackupNew {
                            data,
                            secret: SecretInput::default(),
                            error: None,
                        });
                    }
                    Err(e) => {
                        self.mode = Mode::Lock(LockUi::BackupEnter {
                            secret: SecretInput::default(),
                            error: Some(format!("{e:#}")),
                        });
                    }
                }
            }
            LockUi::BackupNew { data, secret, .. } => {
                if secret.text.chars().count() < MIN_PASSWORD_LEN {
                    self.mode = Mode::Lock(LockUi::BackupNew {
                        data,
                        secret,
                        error: Some(format!(
                            "master password must be at least {MIN_PASSWORD_LEN} characters"
                        )),
                    });
                } else {
                    let first = secret.text;
                    let confirm = confirm_secret(&first, secret.generated);
                    self.mode = Mode::Lock(LockUi::BackupConfirm {
                        data,
                        first,
                        secret: confirm,
                        error: None,
                    });
                }
            }
            LockUi::BackupConfirm {
                data,
                first,
                secret,
                ..
            } => {
                if secret.text != first {
                    self.mode = Mode::Lock(LockUi::BackupConfirm {
                        data,
                        first,
                        secret: SecretInput::default(),
                        error: Some("passwords do not match".into()),
                    });
                    return;
                }
                match create_vault(&data, &secret.text) {
                    Ok((env, key, codes)) => {
                        if let Err(e) = env
                            .to_bytes()
                            .and_then(|b| Ok(storage::write_private(&self.paths.vault(), &b)?))
                        {
                            self.mode = Mode::Lock(LockUi::BackupConfirm {
                                data,
                                first,
                                secret: SecretInput::default(),
                                error: Some(format!("save vault failed: {e:#}")),
                            });
                            return;
                        }
                        self.mode = Mode::ShowCodes(CodesUi::new(
                            codes,
                            Unlocked {
                                envelope: env,
                                key,
                                data,
                                status: Some(
                                    "backup code used; master password and codes rotated".into(),
                                ),
                            },
                        ));
                    }
                    Err(e) => {
                        self.mode = Mode::Lock(LockUi::BackupConfirm {
                            data,
                            first,
                            secret: SecretInput::default(),
                            error: Some(format!("{e:#}")),
                        });
                    }
                }
            }
            LockUi::ImportPath { input, .. } => {
                let path = Self::expand_path(&input);
                match Envelope::parse(&match std::fs::read(&path) {
                    Ok(b) => b,
                    Err(e) => {
                        self.mode = Mode::Lock(LockUi::ImportPath {
                            input,
                            error: Some(format!("read {}: {e}", path.display())),
                        });
                        return;
                    }
                }) {
                    Ok(env) if env.kind == "export" => {
                        self.mode = Mode::Lock(LockUi::ImportPassphrase {
                            path,
                            input: String::new(),
                            error: None,
                        });
                    }
                    Ok(_) => {
                        self.mode = Mode::Lock(LockUi::ImportPath {
                            input,
                            error: Some("file is not a racktui export".into()),
                        });
                    }
                    Err(e) => {
                        self.mode = Mode::Lock(LockUi::ImportPath {
                            input,
                            error: Some(format!("{e:#}")),
                        });
                    }
                }
            }
            LockUi::ImportPassphrase { path, input, .. } => {
                let result = std::fs::read(&path)
                    .map_err(anyhow::Error::from)
                    .and_then(|b| Envelope::parse(&b))
                    .and_then(|env| env.unlock_password(&input).map(|(_k, d)| d));
                match result {
                    Ok(data) => {
                        self.mode = Mode::Lock(LockUi::ImportNew {
                            data,
                            secret: SecretInput::default(),
                            error: None,
                        });
                    }
                    Err(e) => {
                        self.mode = Mode::Lock(LockUi::ImportPassphrase {
                            path,
                            input: String::new(),
                            error: Some(format!("{e:#}")),
                        });
                    }
                }
            }
            LockUi::ImportNew { data, secret, .. } => {
                if secret.text.chars().count() < MIN_PASSWORD_LEN {
                    self.mode = Mode::Lock(LockUi::ImportNew {
                        data,
                        secret,
                        error: Some(format!(
                            "master password must be at least {MIN_PASSWORD_LEN} characters"
                        )),
                    });
                } else {
                    let first = secret.text;
                    let confirm = confirm_secret(&first, secret.generated);
                    self.mode = Mode::Lock(LockUi::ImportConfirm {
                        data,
                        first,
                        secret: confirm,
                        error: None,
                    });
                }
            }
            LockUi::ImportConfirm {
                data,
                first,
                secret,
                ..
            } => {
                if secret.text != first {
                    self.mode = Mode::Lock(LockUi::ImportConfirm {
                        data,
                        first,
                        secret: SecretInput::default(),
                        error: Some("passwords do not match".into()),
                    });
                    return;
                }
                let backup = match self.paths.backup_vault() {
                    Ok(backup) => backup,
                    Err(e) => {
                        self.mode = Mode::Lock(LockUi::ImportConfirm {
                            data,
                            first,
                            secret: SecretInput::default(),
                            error: Some(format!("backup failed; import aborted: {e:#}")),
                        });
                        return;
                    }
                };
                self.mode = Mode::Lock(LockUi::ImportReplace {
                    data,
                    password: first,
                    backup,
                    error: None,
                });
            }
            LockUi::ImportReplace {
                data,
                password,
                backup,
                ..
            } => match create_vault(&data, &password) {
                Ok((env, key, codes)) => {
                    let write = env
                        .to_bytes()
                        .and_then(|b| Ok(storage::write_private(&self.paths.vault(), &b)?));
                    if let Err(e) = write {
                        self.mode = Mode::Lock(LockUi::ImportReplace {
                            data,
                            password,
                            backup,
                            error: Some(format!("save vault failed: {e:#}")),
                        });
                        return;
                    }
                    let status = match backup {
                        Some(p) => format!(
                            "vault imported; old Vault backed up to {} (copy it back to rollback)",
                            p.display()
                        ),
                        None => "vault imported".into(),
                    };
                    self.mode = Mode::ShowCodes(CodesUi::new(
                        codes,
                        Unlocked {
                            envelope: env,
                            key,
                            data,
                            status: Some(status),
                        },
                    ));
                }
                Err(e) => {
                    self.mode = Mode::Lock(LockUi::ImportReplace {
                        data,
                        password,
                        backup,
                        error: Some(format!("{e:#}")),
                    });
                }
            },
        }
    }

    pub fn handle_input(&mut self, event: crossterm::event::Event) {
        match event {
            crossterm::event::Event::Key(key) => {
                if key.kind != crossterm::event::KeyEventKind::Press {
                    return;
                }
                self.handle_key(key);
            }
            crossterm::event::Event::Mouse(mouse) => self.handle_mouse(mouse),
            crossterm::event::Event::Paste(text) => self.handle_paste(&text),
            _ => {}
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            if let Mode::Main(main) = &self.mode {
                if main.terminal_focus {
                    // goes to remote below
                } else {
                    self.request_quit();
                    return;
                }
            } else {
                self.request_quit();
                return;
            }
        }
        match &self.mode {
            Mode::Lock(_) => {
                self.handle_lock_key(key);
                return;
            }
            Mode::ShowCodes(_) => self.handle_show_codes_key(key),
            Mode::Main(_) => self.handle_main_key(key),
        }
    }

    fn handle_lock_key(&mut self, key: KeyEvent) {
        let mut submit = false;
        let mut replace: Option<LockUi> = None;
        let mut secret_action: Option<SecretAction> = None;
        let mut quit = false;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if ctrl && key.code == KeyCode::Char('q') {
            self.request_quit();
            return;
        }
        if let Mode::Lock(lock) = &mut self.mode {
            match lock {
                LockUi::ImportPath { input, error } => match key.code {
                    KeyCode::Char('v' | 'V') if ctrl => {
                        secret_action = Some(SecretAction::Paste);
                    }
                    KeyCode::Esc => {
                        replace = Some(LockUi::Password {
                            secret: SecretInput::default(),
                            error: None,
                        });
                    }
                    KeyCode::Enter => submit = true,
                    KeyCode::Backspace => {
                        input.pop();
                    }
                    KeyCode::Char(c) => {
                        if !ctrl && !alt {
                            input.push(c);
                            *error = None;
                        }
                    }
                    _ => {}
                },
                LockUi::ImportPassphrase { input, error, .. } => match key.code {
                    KeyCode::Char('v' | 'V') if ctrl => {
                        secret_action = Some(SecretAction::Paste);
                    }
                    KeyCode::Esc => {
                        replace = Some(LockUi::ImportPath {
                            input: String::new(),
                            error: None,
                        });
                    }
                    KeyCode::Enter => submit = true,
                    KeyCode::Backspace => {
                        input.pop();
                    }
                    KeyCode::Char(c) => {
                        if !ctrl && !alt {
                            input.push(c);
                            *error = None;
                        }
                    }
                    _ => {}
                },
                LockUi::ImportReplace { .. } => match key.code {
                    KeyCode::Char('y') | KeyCode::Char('Y') => submit = true,
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('n') | KeyCode::Char('N') => {
                        replace = Some(LockUi::Password {
                            secret: SecretInput::default(),
                            error: None,
                        });
                    }
                    _ => {}
                },
                other => {
                    if ctrl && key.code == KeyCode::Char('q') {
                        quit = true;
                    } else if ctrl && matches!(key.code, KeyCode::Char('v') | KeyCode::Char('V')) {
                        secret_action = Some(SecretAction::Paste);
                    } else if ctrl && key.code == KeyCode::Char('g') {
                        if other.can_generate() {
                            secret_action = Some(SecretAction::Generate);
                        }
                    } else if ctrl && key.code == KeyCode::Char('y') {
                        if other.secret().is_some_and(|secret| !secret.text.is_empty()) {
                            secret_action = Some(SecretAction::Copy);
                        }
                    } else if ctrl && key.code == KeyCode::Char('b') {
                        if matches!(other, LockUi::Password { .. }) {
                            replace = Some(LockUi::BackupEnter {
                                secret: SecretInput::default(),
                                error: None,
                            });
                        }
                    } else if ctrl && key.code == KeyCode::Char('i') {
                        if matches!(other, LockUi::Password { .. }) {
                            replace = Some(LockUi::ImportPath {
                                input: String::new(),
                                error: None,
                            });
                        }
                    } else {
                        if let Some(secret) = other.secret_mut() {
                            match key.code {
                                KeyCode::Enter => submit = true,
                                KeyCode::Backspace => {
                                    secret.backspace();
                                    other.clear_error();
                                }
                                KeyCode::Char(c) if !ctrl && !alt => {
                                    secret.push_char(c);
                                    other.clear_error();
                                }
                                _ => {}
                            }
                        }
                        if key.code == KeyCode::Esc
                            && matches!(
                                other,
                                LockUi::BackupEnter { .. }
                                    | LockUi::BackupNew { .. }
                                    | LockUi::BackupConfirm { .. }
                                    | LockUi::ImportNew { .. }
                                    | LockUi::ImportConfirm { .. }
                            )
                        {
                            replace = Some(LockUi::Password {
                                secret: SecretInput::default(),
                                error: None,
                            });
                        }
                    }
                }
            }
        }
        if quit {
            self.request_quit();
        } else if let Some(action) = secret_action {
            self.handle_secret_action(action);
        } else if let Some(next) = replace {
            self.pending_paste.clear();
            self.mode = Mode::Lock(next);
        } else if submit {
            self.submit_lock();
        }
    }

    fn paste_target(&self) -> Option<PasteTarget> {
        match &self.mode {
            Mode::Lock(lock) => match lock {
                LockUi::ImportPath { .. } => Some(PasteTarget::LockImportPath),
                LockUi::ImportPassphrase { .. } => Some(PasteTarget::LockImportPassphrase),
                _ if lock.secret().is_some() => Some(PasteTarget::LockSecret),
                _ => None,
            },
            Mode::Main(main) => match &main.overlay {
                Overlay::ChangePassword(_) => Some(PasteTarget::ChangePassword),
                Overlay::Form(form)
                    if matches!(
                        form.fields.get(form.focus).map(|f| &f.kind),
                        Some(FieldKind::Text | FieldKind::Masked)
                    ) =>
                {
                    Some(PasteTarget::FormField)
                }
                _ => None,
            },
            Mode::ShowCodes(_) => None,
        }
    }

    fn request_clipboard_paste(&mut self, target: PasteTarget) {
        let token = self.clipboard.read_async();
        self.pending_paste.push_back((token, target));
    }

    fn paste_into_form(&mut self) {
        if self.paste_target() == Some(PasteTarget::FormField) {
            self.request_clipboard_paste(PasteTarget::FormField);
        }
    }

    fn handle_paste(&mut self, text: &str) {
        let to_terminal = matches!(
            &self.mode,
            Mode::Main(main) if matches!(main.overlay, Overlay::None) && main.terminal_focus
        );
        if to_terminal {
            let mut bracketed = false;
            if let Mode::Main(main) = &mut self.mode
                && let Some(idx) = main.active_tab
                && let Some(tab) = main.tabs.get_mut(idx)
            {
                bracketed = tab.parser.screen().bracketed_paste();
                tab.parser.screen_mut().set_scrollback(0);
            }
            let mut bytes = Vec::with_capacity(text.len() + 12);
            if bracketed {
                bytes.extend_from_slice(b"\x1b[200~");
            }
            bytes.extend_from_slice(text.as_bytes());
            if bracketed {
                bytes.extend_from_slice(b"\x1b[201~");
            }
            self.send_terminal_data(bytes);
            return;
        }
        let text = text.trim_end_matches(['\r', '\n']);
        match &mut self.mode {
            Mode::Lock(lock) => match lock {
                LockUi::ImportPath { input, error } => {
                    input.push_str(text);
                    *error = None;
                }
                LockUi::ImportPassphrase { input, error, .. } => {
                    input.push_str(text);
                    *error = None;
                }
                _ => {
                    if let Some(secret) = lock.secret_mut() {
                        secret.paste(text);
                    }
                    lock.clear_error();
                }
            },
            Mode::Main(main) => match &mut main.overlay {
                Overlay::ChangePassword(flow) => {
                    flow.secret.paste(text);
                    flow.error = None;
                }
                Overlay::Form(form) => {
                    if let Some(f) = form.fields.get_mut(form.focus)
                        && matches!(f.kind, FieldKind::Text | FieldKind::Masked)
                    {
                        f.value.push_str(text);
                        form.error = None;
                    }
                }
                _ => {}
            },
            Mode::ShowCodes(_) => {}
        }
    }

    fn apply_paste(&mut self, target: PasteTarget, result: Result<String, ClipboardReadError>) {
        match result {
            Ok(raw) => {
                let text = raw.trim_end_matches(['\r', '\n']);
                match target {
                    PasteTarget::LockSecret => {
                        if let Mode::Lock(lock) = &mut self.mode
                            && let Some(secret) = lock.secret_mut()
                        {
                            secret.paste(text);
                            lock.clear_error();
                        }
                    }
                    PasteTarget::LockImportPath => {
                        if let Mode::Lock(LockUi::ImportPath { input, error }) = &mut self.mode {
                            input.push_str(text);
                            *error = None;
                        }
                    }
                    PasteTarget::LockImportPassphrase => {
                        if let Mode::Lock(LockUi::ImportPassphrase { input, error, .. }) =
                            &mut self.mode
                        {
                            input.push_str(text);
                            *error = None;
                        }
                    }
                    PasteTarget::ChangePassword => {
                        if let Mode::Main(main) = &mut self.mode
                            && let Overlay::ChangePassword(flow) = &mut main.overlay
                        {
                            flow.secret.paste(text);
                            flow.error = None;
                        }
                    }
                    PasteTarget::FormField => {
                        if let Mode::Main(main) = &mut self.mode
                            && let Overlay::Form(form) = &mut main.overlay
                            && let Some(f) = form.fields.get_mut(form.focus)
                            && matches!(f.kind, FieldKind::Text | FieldKind::Masked)
                        {
                            f.value.push_str(text);
                            form.error = None;
                        }
                    }
                }
            }
            Err(e) => {
                let message = e.to_string();
                match target {
                    PasteTarget::LockSecret => {
                        if let Mode::Lock(lock) = &mut self.mode
                            && lock.secret().is_some()
                        {
                            lock.set_error(message);
                        }
                    }
                    PasteTarget::LockImportPath => {
                        if let Mode::Lock(LockUi::ImportPath { error, .. }) = &mut self.mode {
                            *error = Some(message);
                        }
                    }
                    PasteTarget::LockImportPassphrase => {
                        if let Mode::Lock(LockUi::ImportPassphrase { error, .. }) = &mut self.mode {
                            *error = Some(message);
                        }
                    }
                    PasteTarget::ChangePassword => {
                        if let Mode::Main(main) = &mut self.mode
                            && let Overlay::ChangePassword(flow) = &mut main.overlay
                        {
                            flow.error = Some(message);
                        }
                    }
                    PasteTarget::FormField => {
                        if let Mode::Main(main) = &mut self.mode
                            && let Overlay::Form(form) = &mut main.overlay
                        {
                            form.error = Some(message);
                        }
                    }
                }
            }
        }
    }

    fn handle_secret_action(&mut self, action: SecretAction) {
        match action {
            SecretAction::Generate => match &mut self.mode {
                Mode::Lock(lock) => {
                    if lock.can_generate() {
                        if let Some(secret) = lock.secret_mut() {
                            *secret = SecretInput::generated(generate_master_password());
                        }
                        lock.clear_error();
                    }
                }
                Mode::Main(main) => {
                    if let Overlay::ChangePassword(flow) = &mut main.overlay
                        && flow.step == PwStep::New
                    {
                        flow.secret = SecretInput::generated(generate_master_password());
                        flow.error = None;
                    }
                }
                Mode::ShowCodes(_) => {}
            },
            SecretAction::Paste => {
                if let Some(target) = self.paste_target() {
                    self.request_clipboard_paste(target);
                }
            }
            SecretAction::Copy => {
                let text = match &self.mode {
                    Mode::Lock(lock) => lock.secret().map(|secret| secret.text.clone()),
                    Mode::Main(main) => match &main.overlay {
                        Overlay::ChangePassword(flow) => Some(flow.secret.text.clone()),
                        _ => None,
                    },
                    Mode::ShowCodes(_) => None,
                };
                if let Some(text) = text.filter(|text| !text.is_empty()) {
                    let token = self.clipboard.copy(&text);
                    self.pending_copy = Some(PendingCopy {
                        token,
                        target: CopyTarget::Secret,
                    });
                }
            }
        }
    }

    fn dismiss_codes(&mut self) {
        let mode = std::mem::replace(
            &mut self.mode,
            Mode::Lock(LockUi::Password {
                secret: SecretInput::default(),
                error: None,
            }),
        );
        if let Mode::ShowCodes(codes) = mode {
            self.enter_main(codes.next);
        } else {
            self.mode = mode;
        }
    }

    fn handle_show_codes_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Enter => self.dismiss_codes(),
            code => self.handle_codes_key(code),
        }
    }

    fn handle_show_codes_overlay_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Enter => {
                if let Mode::Main(main) = &mut self.mode {
                    main.overlay = Overlay::None;
                }
            }
            code => self.handle_codes_key(code),
        }
    }

    fn handle_codes_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Up => self.move_codes_selection(-1),
            KeyCode::Down => self.move_codes_selection(1),
            KeyCode::Char('c') | KeyCode::Char('C') => self.copy_backup_codes(false),
            KeyCode::Char('a') | KeyCode::Char('A') => self.copy_backup_codes(true),
            _ => {}
        }
    }

    fn move_codes_selection(&mut self, delta: i32) {
        match &mut self.mode {
            Mode::ShowCodes(ui) => move_code_selection(&ui.codes, &mut ui.selected, delta),
            Mode::Main(main) => {
                if let Overlay::ShowCodes(overlay) = &mut main.overlay {
                    move_code_selection(&overlay.codes, &mut overlay.selected, delta);
                }
            }
            Mode::Lock(_) => {}
        }
    }

    fn set_codes_feedback(&mut self, message: String, error: bool) {
        match &mut self.mode {
            Mode::ShowCodes(ui) => ui.feedback = Some((message, error)),
            Mode::Main(main) => {
                if let Overlay::ShowCodes(overlay) = &mut main.overlay {
                    overlay.feedback = Some((message, error));
                }
            }
            Mode::Lock(_) => {}
        }
    }

    fn backup_codes_payload(
        codes: &[String],
        selected: usize,
        all: bool,
    ) -> Option<(String, usize, usize)> {
        if codes.is_empty() {
            return None;
        }
        let idx = selected.min(codes.len() - 1);
        let text = if all {
            codes.join("\n")
        } else {
            codes[idx].clone()
        };
        Some((text, idx, codes.len()))
    }

    fn copy_backup_codes(&mut self, all: bool) {
        let payload = match &self.mode {
            Mode::ShowCodes(ui) => Self::backup_codes_payload(&ui.codes, ui.selected, all),
            Mode::Main(main) => match &main.overlay {
                Overlay::ShowCodes(overlay) => {
                    Self::backup_codes_payload(&overlay.codes, overlay.selected, all)
                }
                _ => None,
            },
            Mode::Lock(_) => None,
        };
        let Some((text, selected_idx, count)) = payload else {
            return;
        };
        let token = self.clipboard.copy(&text);
        let target = if all {
            CopyTarget::CodesAll
        } else {
            CopyTarget::CodesCode(selected_idx)
        };
        self.pending_copy = Some(PendingCopy { token, target });
        let message = if all {
            format!("copying all {count} Backup Codes...")
        } else {
            format!("copying Backup Code {}...", selected_idx + 1)
        };
        self.set_codes_feedback(message, false);
    }

    fn handle_main_key(&mut self, key: KeyEvent) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        main.last_activity = Instant::now();

        // Overlays that capture keys first.
        let overlay_kind = match &main.overlay {
            Overlay::None => 0,
            Overlay::Help => 1,
            Overlay::ShowCodes(_) => 2,
            Overlay::ChangePassword(_) => 3,
            Overlay::Form(_) => 4,
            Overlay::Confirm(_) => 5,
            Overlay::HostKey(_) => 6,
            Overlay::Conflict(_) => 7,
        };
        if overlay_kind != 0 {
            self.handle_main_overlay_key(key);
            return;
        }

        // Ctrl+B prefix from UI: focus terminal / switch tabs / lock.
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('b') {
            main.prefix_pending = true;
            return;
        }
        if main.prefix_pending {
            main.prefix_pending = false;
            self.handle_prefix_key(key);
            return;
        }
        if main.terminal_focus {
            self.handle_terminal_key(key);
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('l') {
            self.lock();
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('e') {
            main.overlay = Overlay::Form(FormState::new(
                "Export vault to...",
                FormPurpose::ExportPath,
                vec![FormField::text("path", "~/racktui-export.rtvault")],
            ));
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('d') {
            if main.module == 3 {
                main.disconnect_sftp();
            }
            return;
        }
        if main.filter_editing {
            match key.code {
                KeyCode::Enter => {
                    main.filter_editing = false;
                }
                KeyCode::Esc => {
                    main.filter.clear();
                    main.filter_editing = false;
                    main.host_sel = 0;
                }
                KeyCode::Backspace => {
                    main.filter.pop();
                    main.host_sel = 0;
                }
                KeyCode::Char(c) => {
                    if !key.modifiers.contains(KeyModifiers::CONTROL) {
                        main.filter.push(c);
                        main.host_sel = 0;
                    }
                }
                _ => {}
            }
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return;
        }
        match key.code {
            KeyCode::Char('q') => {
                self.request_quit();
                return;
            }
            KeyCode::Char('?') => {
                main.overlay = Overlay::Help;
                return;
            }
            KeyCode::Char('1') => main.module = 0,
            KeyCode::Char('2') => main.module = 1,
            KeyCode::Char('3') => main.module = 2,
            KeyCode::Char('4') => main.module = 3,
            KeyCode::Char('p') => {
                main.overlay = Overlay::ChangePassword(ChangePwFlow {
                    step: PwStep::Current,
                    secret: SecretInput::default(),
                    first_new: String::new(),
                    error: None,
                });
                return;
            }
            _ => {}
        }
        match main.module {
            0 => self.handle_hosts_key(key),
            1 => self.handle_keys_key(key),
            2 => self.handle_tunnels_key(key),
            3 => self.handle_transfer_key(key),
            _ => {}
        }
    }

    fn handle_prefix_key(&mut self, key: KeyEvent) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        main.clear_terminal_selection();
        match key.code {
            KeyCode::Char('l') => {
                self.lock();
                return;
            }
            KeyCode::Char('u') => {
                main.terminal_focus = false;
                return;
            }
            KeyCode::Char('q') => {
                if let Some(idx) = main.active_tab {
                    if idx < main.tabs.len() {
                        let tab = main.tabs.remove(idx);
                        if let Some(tx) = tab.cmd_tx {
                            let _ = tx.send(TerminalCmd::Close);
                        }
                        if main.tabs.is_empty() {
                            main.active_tab = None;
                            main.terminal_focus = false;
                        } else if idx >= main.tabs.len() {
                            main.active_tab = Some(main.tabs.len() - 1);
                        }
                    }
                }
                return;
            }
            KeyCode::Char('n') => {
                if !main.tabs.is_empty() {
                    let cur = main.active_tab.unwrap_or(0);
                    main.active_tab = Some((cur + 1) % main.tabs.len());
                    main.terminal_focus = true;
                }
                return;
            }
            KeyCode::Char('p') => {
                if !main.tabs.is_empty() {
                    let cur = main.active_tab.unwrap_or(0);
                    main.active_tab = Some((cur + main.tabs.len() - 1) % main.tabs.len());
                    main.terminal_focus = true;
                }
                return;
            }
            KeyCode::Char(c @ '1'..='9') => {
                let idx = (c as usize) - ('1' as usize);
                if idx < main.tabs.len() {
                    main.active_tab = Some(idx);
                    main.terminal_focus = true;
                }
                return;
            }
            KeyCode::Char('b') => {
                if main.terminal_focus {
                    self.send_terminal_data(vec![0x02]);
                }
                return;
            }
            KeyCode::Esc => return,
            _ => {}
        }
        if main.terminal_focus {
            self.send_terminal_data(vec![0x02]);
        }
    }

    fn send_terminal_data(&mut self, data: Vec<u8>) {
        if let Mode::Main(main) = &mut self.mode {
            main.clear_terminal_selection();
            if let Some(idx) = main.active_tab {
                if let Some(tab) = main.tabs.get(idx) {
                    if let Some(tx) = &tab.cmd_tx {
                        let _ = tx.send(TerminalCmd::Data(data));
                    }
                }
            }
        }
    }

    fn handle_terminal_key(&mut self, key: KeyEvent) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('b') {
            main.prefix_pending = true;
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('l') {
            // not intercepted; goes to remote as Ctrl+L
        }
        let bytes = key_to_terminal_bytes(key);
        if !bytes.is_empty() {
            if let Mode::Main(main) = &mut self.mode {
                if let Some(idx) = main.active_tab {
                    if let Some(tab) = main.tabs.get_mut(idx) {
                        tab.parser.screen_mut().set_scrollback(0);
                    }
                }
            }
            self.send_terminal_data(bytes);
        }
    }

    fn scroll_active_terminal(&mut self, delta: i32) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        main.clear_terminal_selection();
        let Some(idx) = main.active_tab else {
            return;
        };
        let Some(tab) = main.tabs.get_mut(idx) else {
            return;
        };
        let screen = tab.parser.screen_mut();
        let max = screen.scrollback_len();
        let cur = screen.scrollback();
        let next = if delta > 0 {
            (cur + delta as usize).min(max)
        } else {
            cur.saturating_sub((-delta) as usize)
        };
        screen.set_scrollback(next);
    }

    fn terminal_cell_pos(&self, mouse: &MouseEvent, clamp_to_area: bool) -> Option<TerminalPos> {
        let Mode::Main(main) = &self.mode else {
            return None;
        };
        let area = main.terminal_area;
        if area.width == 0 || area.height == 0 {
            return None;
        }
        if !clamp_to_area && !area.contains((mouse.column, mouse.row).into()) {
            return None;
        }
        let tab = main.active_tab.and_then(|idx| main.tabs.get(idx))?;
        let (rows, cols) = tab.parser.screen().size();
        let max_row = rows
            .get()
            .saturating_sub(1)
            .min(area.height.saturating_sub(1));
        let max_col = cols
            .get()
            .saturating_sub(1)
            .min(area.width.saturating_sub(1));
        let row = mouse.row.saturating_sub(area.y).min(max_row);
        let col = mouse.column.saturating_sub(area.x).min(max_col);
        Some(TerminalPos { row, col })
    }

    fn start_terminal_selection(&mut self, mouse: MouseEvent) {
        let Some(pos) = self.terminal_cell_pos(&mouse, false) else {
            return;
        };
        if let Mode::Main(main) = &mut self.mode {
            main.terminal_selection = Some(TerminalSelection {
                anchor: pos,
                focus: pos,
                dragging: true,
                moved: false,
            });
        }
    }

    fn drag_terminal_selection(&mut self, mouse: MouseEvent) {
        let Some(pos) = self.terminal_cell_pos(&mouse, true) else {
            return;
        };
        if let Mode::Main(main) = &mut self.mode
            && let Some(selection) = main.terminal_selection.as_mut()
            && selection.dragging
        {
            selection.focus = pos;
            selection.moved = true;
        }
    }

    fn finish_terminal_selection(&mut self, mouse: MouseEvent) {
        let Some(pos) = self.terminal_cell_pos(&mouse, true) else {
            return;
        };
        let text = {
            let Mode::Main(main) = &mut self.mode else {
                return;
            };
            let Some(mut selection) = main.terminal_selection else {
                return;
            };
            if !selection.dragging {
                return;
            }
            selection.focus = pos;
            selection.dragging = false;
            if !selection.moved {
                main.clear_terminal_selection();
                None
            } else {
                let Some(tab) = main.active_tab.and_then(|idx| main.tabs.get(idx)) else {
                    main.clear_terminal_selection();
                    return;
                };
                let text = selection.text(tab.parser.screen());
                if text.trim().is_empty() {
                    main.clear_terminal_selection();
                    None
                } else {
                    main.terminal_selection = Some(selection);
                    Some(text)
                }
            }
        };
        let Some(text) = text else {
            return;
        };
        let token = self.clipboard.copy(&text);
        self.pending_copy = Some(PendingCopy {
            token,
            target: CopyTarget::Main("Terminal Selection copied to clipboard; clears in 2 minutes"),
        });
        if let Mode::Main(main) = &mut self.mode {
            main.set_status("copying Terminal Selection...");
        }
    }

    fn handle_terminal_mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.scroll_active_terminal(3);
                return;
            }
            MouseEventKind::ScrollDown => {
                self.scroll_active_terminal(-3);
                return;
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                self.drag_terminal_selection(mouse);
                return;
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.finish_terminal_selection(mouse);
                return;
            }
            MouseEventKind::Down(MouseButton::Left) => {}
            _ => return,
        }
        if let Mode::Main(main) = &mut self.mode {
            main.clear_terminal_selection();
        }
        let pos = (mouse.column, mouse.row);
        let zones = self.click_zones.clone();
        for (rect, action) in zones.iter().rev() {
            if rect.contains(pos.into()) {
                match action {
                    ClickAction::UiTab => {
                        if let Mode::Main(main) = &mut self.mode {
                            main.terminal_focus = false;
                            main.last_activity = Instant::now();
                        }
                    }
                    ClickAction::Tab(idx) => {
                        if let Mode::Main(main) = &mut self.mode {
                            if *idx < main.tabs.len() {
                                main.active_tab = Some(*idx);
                                main.terminal_focus = true;
                                main.last_activity = Instant::now();
                            }
                        }
                    }
                    _ => {}
                }
                return;
            }
        }
        self.start_terminal_selection(mouse);
    }

    fn handle_main_overlay_key(&mut self, key: KeyEvent) {
        if let Mode::Main(main) = &self.mode
            && matches!(main.overlay, Overlay::ShowCodes(_))
        {
            self.handle_show_codes_overlay_key(key);
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('v') | KeyCode::Char('V'))
            && matches!(&self.mode, Mode::Main(main) if matches!(main.overlay, Overlay::Form(_)))
        {
            self.paste_into_form();
            return;
        }
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        match &mut main.overlay {
            Overlay::Help => {
                if matches!(
                    key.code,
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') | KeyCode::Char('?')
                ) {
                    self.pending_paste.clear();
                    main.overlay = Overlay::None;
                }
            }
            Overlay::ShowCodes(_) => {}
            Overlay::ChangePassword(_) => {
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                let alt = key.modifiers.contains(KeyModifiers::ALT);
                let mut secret_action: Option<SecretAction> = None;
                let mut submit = false;
                if let Overlay::ChangePassword(flow) = &mut main.overlay {
                    if key.code == KeyCode::Esc {
                        self.pending_paste.clear();
                        main.overlay = Overlay::None;
                    } else if ctrl && matches!(key.code, KeyCode::Char('v') | KeyCode::Char('V')) {
                        secret_action = Some(SecretAction::Paste);
                    } else if ctrl && key.code == KeyCode::Char('g') {
                        if flow.step == PwStep::New {
                            secret_action = Some(SecretAction::Generate);
                        }
                    } else if ctrl && key.code == KeyCode::Char('y') {
                        if !flow.secret.text.is_empty() {
                            secret_action = Some(SecretAction::Copy);
                        }
                    } else {
                        match key.code {
                            KeyCode::Enter => submit = true,
                            KeyCode::Backspace => {
                                flow.secret.backspace();
                                flow.error = None;
                            }
                            KeyCode::Char(c) if !ctrl && !alt => {
                                flow.secret.push_char(c);
                                flow.error = None;
                            }
                            _ => {}
                        }
                    }
                }
                if let Some(action) = secret_action {
                    self.handle_secret_action(action);
                } else if submit {
                    self.submit_change_password_step();
                }
            }
            Overlay::Form(_) => {
                if let Overlay::Form(form) = &mut main.overlay {
                    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                    match key.code {
                        KeyCode::Esc => {
                            self.pending_paste.clear();
                            main.overlay = Overlay::None;
                            return;
                        }
                        KeyCode::Enter => {
                            self.submit_current_form();
                            return;
                        }
                        KeyCode::Tab | KeyCode::Down => {
                            form.move_focus(1);
                            return;
                        }
                        KeyCode::BackTab | KeyCode::Up => {
                            form.move_focus(-1);
                            return;
                        }
                        KeyCode::Left => {
                            form.cycle(-1);
                            return;
                        }
                        KeyCode::Right => {
                            form.cycle(1);
                            return;
                        }
                        KeyCode::Backspace => {
                            if let Some(f) = form.fields.get_mut(form.focus) {
                                if matches!(f.kind, FieldKind::Text | FieldKind::Masked) {
                                    f.value.pop();
                                    form.error = None;
                                }
                            }
                            return;
                        }
                        KeyCode::Char(c) => {
                            if ctrl {
                                return;
                            }
                            if let Some(f) = form.fields.get_mut(form.focus) {
                                if matches!(f.kind, FieldKind::Text | FieldKind::Masked) {
                                    f.value.push(c);
                                    form.error = None;
                                } else {
                                    // Space cycles choice too.
                                    if c == ' ' {
                                        form.cycle(1);
                                    }
                                }
                            }
                            return;
                        }
                        _ => {}
                    }
                }
            }
            Overlay::Confirm(_) => {
                let yes = matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y'));
                let no = matches!(
                    key.code,
                    KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Enter
                );
                if yes {
                    self.confirm_modal_yes();
                } else if no {
                    main.overlay = Overlay::None;
                }
            }
            Overlay::HostKey(_) => {
                let yes = matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y'));
                let no = matches!(
                    key.code,
                    KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Enter
                );
                if yes {
                    self.host_key_modal_answer(true);
                } else if no {
                    self.host_key_modal_answer(false);
                }
            }
            Overlay::Conflict(_) => {
                let overwrite = matches!(key.code, KeyCode::Char('o') | KeyCode::Char('O'));
                let skip = matches!(key.code, KeyCode::Char('s') | KeyCode::Char('S'));
                let cancel = matches!(
                    key.code,
                    KeyCode::Esc | KeyCode::Char('c') | KeyCode::Char('C')
                );
                if overwrite {
                    self.conflict_overwrite();
                } else if skip {
                    self.conflict_skip();
                } else if cancel {
                    main.overlay = Overlay::None;
                    main.pending_transfer = None;
                }
            }
            Overlay::None => {}
        }
    }

    fn handle_main_overlay_mouse(&mut self, mouse: MouseEvent) {
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return;
        }
        let pos = (mouse.column, mouse.row);
        let zones = self.click_zones.clone();
        let mut action = None;
        for (rect, act) in zones.iter().rev() {
            if rect.contains(pos.into()) {
                action = Some(act.clone());
                break;
            }
        }
        let Some(action) = action else { return };
        match action {
            ClickAction::SecretGenerate => self.handle_secret_action(SecretAction::Generate),
            ClickAction::SecretPaste => self.handle_secret_action(SecretAction::Paste),
            ClickAction::SecretCopy => self.handle_secret_action(SecretAction::Copy),
            ClickAction::FormField(i) => {
                if let Mode::Main(main) = &mut self.mode {
                    if let Overlay::Form(f) = &mut main.overlay {
                        if f.focus == i
                            && matches!(
                                f.fields.get(i).map(|x| &x.kind),
                                Some(FieldKind::Choice(_))
                            )
                        {
                            f.cycle(1);
                        } else {
                            f.focus = i;
                        }
                    }
                }
            }
            ClickAction::FormPaste => self.paste_into_form(),
            ClickAction::FormSubmit => self.submit_current_form(),
            ClickAction::FormCancel => {
                self.pending_paste.clear();
                if let Mode::Main(main) = &mut self.mode {
                    main.overlay = Overlay::None;
                }
            }
            ClickAction::ConfirmYes => self.confirm_modal_yes(),
            ClickAction::ConfirmNo => {
                if let Mode::Main(main) = &mut self.mode {
                    main.overlay = Overlay::None;
                }
            }
            ClickAction::HostKeyYes => self.host_key_modal_answer(true),
            ClickAction::HostKeyNo => self.host_key_modal_answer(false),
            ClickAction::ConflictOverwrite => self.conflict_overwrite(),
            ClickAction::ConflictSkip => self.conflict_skip(),
            ClickAction::ConflictCancel => {
                if let Mode::Main(main) = &mut self.mode {
                    main.overlay = Overlay::None;
                    main.pending_transfer = None;
                }
            }
            ClickAction::CodesSelect(i) => {
                if let Mode::Main(main) = &mut self.mode {
                    if let Overlay::ShowCodes(overlay) = &mut main.overlay {
                        if i < overlay.codes.len() {
                            overlay.selected = i;
                        }
                    }
                }
            }
            ClickAction::CodesCopySelected => self.copy_backup_codes(false),
            ClickAction::CodesCopyAll => self.copy_backup_codes(true),
            ClickAction::CodesContinue => {
                if let Mode::ShowCodes(_) = &self.mode {
                    self.dismiss_codes();
                } else if let Mode::Main(main) = &mut self.mode {
                    main.overlay = Overlay::None;
                }
            }
            ClickAction::HelpClose | ClickAction::ModalCancel => {
                if let Mode::Main(main) = &mut self.mode {
                    if matches!(main.overlay, Overlay::ChangePassword(_) | Overlay::Help) {
                        self.pending_paste.clear();
                        main.overlay = Overlay::None;
                    }
                }
            }
            _ => {}
        }
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) {
        if let Mode::Main(main) = &mut self.mode {
            main.last_activity = Instant::now();
        }
        match &self.mode {
            Mode::Main(main) if !matches!(main.overlay, Overlay::None) => {
                self.handle_main_overlay_mouse(mouse);
                return;
            }
            Mode::Main(main) if main.terminal_focus => {
                self.handle_terminal_mouse(mouse);
                return;
            }
            _ => {}
        }
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let pos = (mouse.column, mouse.row);
                let zones = self.click_zones.clone();
                let mut action = None;
                for (rect, act) in zones.iter().rev() {
                    if rect.contains(pos.into()) {
                        action = Some(act.clone());
                        break;
                    }
                }
                let Some(action) = action else { return };
                self.handle_click_action(action);
            }
            MouseEventKind::ScrollDown => self.handle_scroll(1),
            MouseEventKind::ScrollUp => self.handle_scroll(-1),
            _ => {}
        }
    }

    fn handle_click_action(&mut self, action: ClickAction) {
        match action {
            ClickAction::Cmd(cmd) => {
                self.handle_ui_command(cmd);
            }
            ClickAction::SecretGenerate => self.handle_secret_action(SecretAction::Generate),
            ClickAction::SecretPaste => self.handle_secret_action(SecretAction::Paste),
            ClickAction::SecretCopy => self.handle_secret_action(SecretAction::Copy),
            ClickAction::LockBackup => {
                self.pending_paste.clear();
                self.mode = Mode::Lock(LockUi::BackupEnter {
                    secret: SecretInput::default(),
                    error: None,
                });
            }
            ClickAction::LockImport => {
                self.pending_paste.clear();
                self.mode = Mode::Lock(LockUi::ImportPath {
                    input: String::new(),
                    error: None,
                });
            }
            ClickAction::LockReplaceConfirm => self.submit_lock(),
            ClickAction::LockQuit => self.request_quit(),
            ClickAction::LockCancel => {
                self.pending_paste.clear();
                let has_vault = self.paths.vault().exists();
                self.mode = Mode::Lock(if has_vault {
                    LockUi::Password {
                        secret: SecretInput::default(),
                        error: None,
                    }
                } else {
                    LockUi::SetupEnter {
                        secret: SecretInput::default(),
                        error: None,
                    }
                });
            }
            ClickAction::CodesSelect(i) => {
                if let Mode::ShowCodes(ui) = &mut self.mode {
                    if i < ui.codes.len() {
                        ui.selected = i;
                    }
                }
            }
            ClickAction::CodesCopySelected => self.copy_backup_codes(false),
            ClickAction::CodesCopyAll => self.copy_backup_codes(true),
            ClickAction::CodesContinue => self.dismiss_codes(),
            ClickAction::UiTab => {
                if let Mode::Main(main) = &mut self.mode {
                    main.terminal_focus = false;
                    main.last_activity = Instant::now();
                }
            }
            _ => self.handle_main_click_action(action),
        }
    }

    fn handle_ui_command(&mut self, cmd: UiCommand) {
        if let Mode::Main(main) = &mut self.mode {
            main.last_activity = Instant::now();
        }
        match cmd {
            UiCommand::HostConnect => {
                if let Mode::Main(main) = &mut self.mode {
                    main.folder_focus = false;
                }
                self.connect_host_terminal();
            }
            UiCommand::HostSftp => {
                if let Mode::Main(main) = &mut self.mode {
                    main.folder_focus = false;
                }
                self.connect_host_sftp();
            }
            UiCommand::HostReveal => {
                if let Mode::Main(main) = &mut self.mode {
                    main.folder_focus = false;
                }
                self.handle_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
            }
            UiCommand::HostCopyPassword => {
                if let Mode::Main(main) = &mut self.mode {
                    main.folder_focus = false;
                }
                self.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
            }
            UiCommand::TransferDisconnect => {
                if let Mode::Main(main) = &mut self.mode {
                    main.disconnect_sftp();
                }
            }
            UiCommand::Lock => self.lock(),
            UiCommand::Quit => self.request_quit(),
            UiCommand::Help => {
                if let Mode::Main(main) = &mut self.mode {
                    main.overlay = Overlay::Help;
                }
            }
            other => {
                let (code, mods) = match other {
                    UiCommand::HostNew => (KeyCode::Char('n'), KeyModifiers::NONE),
                    UiCommand::HostEdit => (KeyCode::Char('e'), KeyModifiers::NONE),
                    UiCommand::HostDelete => (KeyCode::Char('d'), KeyModifiers::NONE),
                    UiCommand::HostNewFolder => (KeyCode::Char('f'), KeyModifiers::NONE),
                    UiCommand::HostFolderRename => (KeyCode::Char('r'), KeyModifiers::NONE),
                    UiCommand::HostFolderDelete => (KeyCode::Char('x'), KeyModifiers::NONE),
                    UiCommand::HostFilter => (KeyCode::Char('/'), KeyModifiers::NONE),
                    UiCommand::KeyGenerate => (KeyCode::Char('n'), KeyModifiers::NONE),
                    UiCommand::KeyImport => (KeyCode::Char('i'), KeyModifiers::NONE),
                    UiCommand::KeyReveal => (KeyCode::Char('r'), KeyModifiers::NONE),
                    UiCommand::KeyCopyPublic => (KeyCode::Char('c'), KeyModifiers::NONE),
                    UiCommand::KeyCopyPrivate => (KeyCode::Char('y'), KeyModifiers::NONE),
                    UiCommand::KeyDelete => (KeyCode::Char('d'), KeyModifiers::NONE),
                    UiCommand::TunnelToggle => (KeyCode::Enter, KeyModifiers::NONE),
                    UiCommand::TunnelNew => (KeyCode::Char('n'), KeyModifiers::NONE),
                    UiCommand::TunnelEdit => (KeyCode::Char('e'), KeyModifiers::NONE),
                    UiCommand::TunnelDelete => (KeyCode::Char('d'), KeyModifiers::NONE),
                    UiCommand::TransferConnect => (KeyCode::Char('c'), KeyModifiers::NONE),
                    UiCommand::TransferUpload => (KeyCode::Char('u'), KeyModifiers::NONE),
                    UiCommand::TransferDownload => (KeyCode::Char('d'), KeyModifiers::NONE),
                    UiCommand::TransferMkdir => (KeyCode::Char('m'), KeyModifiers::NONE),
                    UiCommand::TransferRename => (KeyCode::Char('r'), KeyModifiers::NONE),
                    UiCommand::TransferDelete => (KeyCode::Char('x'), KeyModifiers::NONE),
                    UiCommand::TransferCancel => (KeyCode::Esc, KeyModifiers::NONE),
                    UiCommand::TransferSwitchPane => (KeyCode::Tab, KeyModifiers::NONE),
                    UiCommand::PasswordChange => (KeyCode::Char('p'), KeyModifiers::NONE),
                    UiCommand::Export => (KeyCode::Char('e'), KeyModifiers::CONTROL),
                    _ => return,
                };
                self.handle_key(KeyEvent::new(code, mods));
            }
        }
    }

    fn handle_main_click_action(&mut self, action: ClickAction) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        main.last_activity = Instant::now();
        match action {
            ClickAction::UiTab => {
                main.terminal_focus = false;
            }
            ClickAction::Sidebar(i) => {
                main.module = i.min(3);
                main.terminal_focus = false;
            }
            ClickAction::Tab(i) => {
                if i < main.tabs.len() {
                    main.active_tab = Some(i);
                    main.terminal_focus = true;
                }
            }
            ClickAction::Folder(id) => {
                main.selected_folder = id;
                main.folder_focus = true;
                main.host_sel = 0;
            }
            ClickAction::HostRow(id) => {
                main.folder_focus = false;
                let idxs = main.visible_host_indices();
                if let Some(pos) = idxs.iter().position(|i| {
                    main.data.hosts.get(*i).map(|h| h.id.as_str()) == Some(id.as_str())
                }) {
                    main.host_sel = pos;
                }
            }
            ClickAction::KeyRow(id) => {
                if let Some(pos) = main.data.keys.iter().position(|k| k.id == id) {
                    main.key_sel = pos;
                }
            }
            ClickAction::TunnelRow(id) => {
                if let Some(pos) = main.data.tunnels.iter().position(|t| t.id == id) {
                    main.tunnel_sel = pos;
                }
            }
            ClickAction::LocalEntry(i) => {
                main.transfer.focus_local = true;
                if i < main.transfer.local_entries.len() {
                    main.transfer.local_sel = i;
                }
            }
            ClickAction::RemoteEntry(i) => {
                main.transfer.focus_local = false;
                if i < main.transfer.remote_entries.len() {
                    main.transfer.remote_sel = i;
                }
            }
            ClickAction::FormField(i) => {
                if let Overlay::Form(form) = &mut main.overlay {
                    form.focus = i;
                }
            }
            ClickAction::FormPaste => self.paste_into_form(),
            ClickAction::FormSubmit => self.submit_current_form(),
            ClickAction::FormCancel => {
                self.pending_paste.clear();
                main.overlay = Overlay::None;
            }
            ClickAction::ConfirmYes => self.confirm_modal_yes(),
            ClickAction::ConfirmNo => main.overlay = Overlay::None,
            _ => {}
        }
    }

    fn handle_scroll(&mut self, dir: i32) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if !matches!(main.overlay, Overlay::None) {
            return;
        }
        match main.module {
            0 => {
                if main.folder_focus {
                    let len = main.folder_tree().len() as i32;
                    let cur = main
                        .folder_tree()
                        .iter()
                        .position(|(id, _)| id == &main.selected_folder)
                        .unwrap_or(0) as i32;
                    let next = (cur + dir).clamp(0, len - 1) as usize;
                    main.selected_folder = main.folder_tree()[next].0.clone();
                    main.host_sel = 0;
                } else {
                    let len = main.visible_host_indices().len() as i32;
                    if len > 0 {
                        main.host_sel = (main.host_sel as i32 + dir).clamp(0, len - 1) as usize;
                    }
                }
            }
            1 => {
                let len = main.data.keys.len() as i32;
                if len > 0 {
                    main.key_sel = (main.key_sel as i32 + dir).clamp(0, len - 1) as usize;
                }
            }
            2 => {
                let len = main.data.tunnels.len() as i32;
                if len > 0 {
                    main.tunnel_sel = (main.tunnel_sel as i32 + dir).clamp(0, len - 1) as usize;
                }
            }
            3 => {
                if main.transfer.focus_local {
                    let len = main.transfer.local_entries.len() as i32;
                    if len > 0 {
                        main.transfer.local_sel =
                            (main.transfer.local_sel as i32 + dir).clamp(0, len - 1) as usize;
                    }
                } else {
                    let len = main.transfer.remote_entries.len() as i32;
                    if len > 0 {
                        main.transfer.remote_sel =
                            (main.transfer.remote_sel as i32 + dir).clamp(0, len - 1) as usize;
                    }
                }
            }
            _ => {}
        }
    }
}

fn key_to_terminal_bytes(key: KeyEvent) -> Vec<u8> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let mut out = Vec::new();
    if alt {
        out.push(0x1b);
    }
    match key.code {
        KeyCode::Char(c) => {
            if ctrl {
                let b = (c.to_ascii_lowercase() as u8) & 0x1f;
                out.push(b);
            } else {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
        KeyCode::Enter => out.push(b'\r'),
        KeyCode::Backspace => out.push(0x7f),
        KeyCode::Tab => out.push(b'\t'),
        KeyCode::BackTab => out.extend_from_slice(b"\x1b[Z"),
        KeyCode::Esc => out.push(0x1b),
        KeyCode::Up => out.extend_from_slice(b"\x1b[A"),
        KeyCode::Down => out.extend_from_slice(b"\x1b[B"),
        KeyCode::Right => out.extend_from_slice(b"\x1b[C"),
        KeyCode::Left => out.extend_from_slice(b"\x1b[D"),
        KeyCode::Home => out.extend_from_slice(b"\x1b[H"),
        KeyCode::End => out.extend_from_slice(b"\x1b[F"),
        KeyCode::PageUp => out.extend_from_slice(b"\x1b[5~"),
        KeyCode::PageDown => out.extend_from_slice(b"\x1b[6~"),
        KeyCode::Delete => out.extend_from_slice(b"\x1b[3~"),
        KeyCode::Insert => out.extend_from_slice(b"\x1b[2~"),
        KeyCode::F(n) => {
            let seq = match n {
                1 => "\x1bOP",
                2 => "\x1bOQ",
                3 => "\x1bOR",
                4 => "\x1bOS",
                5 => "\x1b[15~",
                6 => "\x1b[17~",
                7 => "\x1b[18~",
                8 => "\x1b[19~",
                9 => "\x1b[20~",
                10 => "\x1b[21~",
                11 => "\x1b[23~",
                12 => "\x1b[24~",
                _ => "",
            };
            out.extend_from_slice(seq.as_bytes());
        }
        _ => {}
    }
    out
}

fn choice_options(values: &[(&str, &str)]) -> Vec<ChoiceOption> {
    values
        .iter()
        .map(|(label, value)| ChoiceOption::new(*label, *value))
        .collect()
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

impl App {
    fn persist_config(&self) {
        if let Ok(s) = toml::to_string(&self.config) {
            let _ = std::fs::write(self.paths.config(), s);
        }
    }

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

    fn tunnel_form(main: &MainState, tunnel: Option<&Tunnel>) -> FormState {
        let first_host = main
            .data
            .hosts
            .first()
            .map(|h| h.id.clone())
            .unwrap_or_default();
        let fields = vec![
            FormField::text("name", tunnel.map(|t| t.name.clone()).unwrap_or_default()),
            FormField::choice(
                "host",
                main.host_options(),
                tunnel.map(|t| t.host_id.clone()).unwrap_or(first_host),
            ),
            FormField::choice(
                "kind",
                choice_options(&[
                    ("local", "local"),
                    ("remote", "remote"),
                    ("dynamic", "dynamic"),
                ]),
                tunnel.map(|t| t.kind.label()).unwrap_or("local"),
            ),
            FormField::text(
                "bind addr",
                tunnel
                    .map(|t| t.bind_addr.clone())
                    .unwrap_or_else(|| "127.0.0.1".into()),
            ),
            FormField::text(
                "bind port",
                tunnel
                    .map(|t| t.bind_port.to_string())
                    .unwrap_or_else(|| "8080".into()),
            ),
            FormField::text(
                "target host",
                tunnel
                    .map(|t| t.target_host.clone())
                    .unwrap_or_else(|| "127.0.0.1".into()),
            ),
            FormField::text(
                "target port",
                tunnel
                    .map(|t| t.target_port.to_string())
                    .unwrap_or_else(|| "80".into()),
            ),
        ];
        let (title, purpose) = match tunnel {
            Some(t) => (
                format!("Edit tunnel {}", t.name),
                FormPurpose::EditTunnel(t.id.clone()),
            ),
            None => ("New tunnel".into(), FormPurpose::NewTunnel),
        };
        FormState::new(title, purpose, fields)
    }

    fn handle_hosts_key(&mut self, key: KeyEvent) {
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

    fn connect_host_terminal(&mut self) {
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

    fn connect_host_sftp(&mut self) {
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

    fn handle_keys_key(&mut self, key: KeyEvent) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        match key.code {
            KeyCode::Up => {
                main.key_sel = main.key_sel.saturating_sub(1);
            }
            KeyCode::Down => {
                if main.key_sel + 1 < main.data.keys.len() {
                    main.key_sel += 1;
                }
            }
            KeyCode::Char('n') => {
                main.overlay = Overlay::Form(FormState::new(
                    "Generate Ed25519 key",
                    FormPurpose::GenerateKey,
                    vec![FormField::text("name", "")],
                ));
            }
            KeyCode::Char('i') => {
                main.overlay = Overlay::Form(FormState::new(
                    "Import key from file",
                    FormPurpose::ImportKey,
                    vec![
                        FormField::text("name", ""),
                        FormField::text("path", "~/.ssh/id_ed25519"),
                        FormField::masked("passphrase (optional)", ""),
                    ],
                ));
            }
            KeyCode::Char('d') => {
                if let Some(k) = main.selected_key().cloned() {
                    main.overlay = Overlay::Confirm(ConfirmModal {
                        title: "Delete key".into(),
                        message: format!(
                            "Delete key '{}'? Hosts using it will lose their key.",
                            k.name
                        ),
                        action: ConfirmAction::DeleteKey(k.id),
                    });
                } else {
                    main.set_error("no key selected");
                }
            }
            KeyCode::Char('r') | KeyCode::Enter => {
                if let Some(k) = main.selected_key().cloned() {
                    let target = RevealTarget::KeyPrivate(k.id);
                    if main.reveal.as_ref().map(|(t, _)| t) == Some(&target) {
                        main.reveal = None;
                    } else {
                        main.reveal = Some((target, Instant::now() + Duration::from_secs(15)));
                    }
                }
            }
            KeyCode::Char('c') => {
                if let Some(k) = main.selected_key().cloned() {
                    let token = self.clipboard.copy(&k.public_key);
                    self.pending_copy = Some(PendingCopy {
                        token,
                        target: CopyTarget::Main(
                            "Key public copied to clipboard; clears in 2 minutes",
                        ),
                    });
                    main.set_status("copying Key public...");
                } else {
                    main.set_error("no key selected");
                }
            }
            KeyCode::Char('y') => {
                if let Some(k) = main.selected_key().cloned() {
                    let token = self.clipboard.copy(&k.private_key);
                    self.pending_copy = Some(PendingCopy {
                        token,
                        target: CopyTarget::Main(
                            "Key private copied to clipboard; clears in 2 minutes",
                        ),
                    });
                    main.set_status("copying Key private...");
                } else {
                    main.set_error("no key selected");
                }
            }
            _ => {}
        }
    }

    fn handle_tunnels_key(&mut self, key: KeyEvent) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        match key.code {
            KeyCode::Up => {
                main.tunnel_sel = main.tunnel_sel.saturating_sub(1);
            }
            KeyCode::Down => {
                if main.tunnel_sel + 1 < main.data.tunnels.len() {
                    main.tunnel_sel += 1;
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(t) = main.selected_tunnel().cloned() {
                    self.toggle_tunnel(&t.id);
                } else {
                    main.set_error("no tunnel selected");
                }
            }
            KeyCode::Char('n') => {
                if main.data.hosts.is_empty() {
                    main.set_error("add a host before creating tunnels");
                } else {
                    let form = Self::tunnel_form(main, None);
                    main.overlay = Overlay::Form(form);
                }
            }
            KeyCode::Char('e') => {
                if let Some(t) = main.selected_tunnel().cloned() {
                    if main.data.hosts.is_empty() {
                        main.set_error("add a host before creating tunnels");
                    } else {
                        let form = Self::tunnel_form(main, Some(&t));
                        main.overlay = Overlay::Form(form);
                    }
                } else {
                    main.set_error("no tunnel selected");
                }
            }
            KeyCode::Char('d') => {
                if let Some(t) = main.selected_tunnel().cloned() {
                    main.overlay = Overlay::Confirm(ConfirmModal {
                        title: "Delete tunnel".into(),
                        message: format!("Delete tunnel '{}'?", t.name),
                        action: ConfirmAction::DeleteTunnel(t.id),
                    });
                } else {
                    main.set_error("no tunnel selected");
                }
            }
            _ => {}
        }
    }

    fn toggle_tunnel(&mut self, id: &str) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if let Some(running) = main.running_tunnels.remove(id) {
            running.abort.abort();
            main.tunnel_notes.remove(id);
            main.set_status("tunnel stopped");
            return;
        }
        let Some(tunnel) = main.data.tunnels.iter().find(|t| t.id == id).cloned() else {
            return;
        };
        let Some(host) = main
            .data
            .hosts
            .iter()
            .find(|h| h.id == tunnel.host_id)
            .cloned()
        else {
            main.set_error("tunnel host not found");
            return;
        };
        let key = host
            .key_id
            .as_ref()
            .and_then(|kid| main.data.keys.iter().find(|k| &k.id == kid).cloned());
        let known = main.data.known_hosts.clone();
        let abort = tunnel::spawn_tunnel(tunnel.clone(), host, key, known, self.tx.clone());
        main.tunnel_notes.remove(id);
        main.running_tunnels.insert(
            id.to_string(),
            RunningTunnel {
                abort,
                message: "starting...".into(),
            },
        );
        main.set_status(format!("starting tunnel '{}'", tunnel.name));
    }

    fn handle_transfer_key(&mut self, key: KeyEvent) {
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

    fn start_download(&mut self, remote: String, local: String) {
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

    fn start_upload(&mut self, local: String, remote: String) {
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

    fn conflict_overwrite(&mut self) {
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

    fn conflict_skip(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        main.overlay = Overlay::None;
        main.pending_transfer = None;
        main.set_status("skipped existing file");
    }

    fn submit_current_form(&mut self) {
        self.pending_paste.clear();
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        let Overlay::Form(form) = &main.overlay else {
            return;
        };
        let mut form = form.clone();
        main.overlay = Overlay::None;
        match self.apply_form(&form) {
            Ok(()) => {}
            Err(e) => {
                form.error = Some(format!("{e:#}"));
                if let Mode::Main(main) = &mut self.mode {
                    main.overlay = Overlay::Form(form);
                }
            }
        }
    }

    fn apply_form(&mut self, form: &FormState) -> Result<()> {
        let purpose = form.purpose.clone();
        let val = |i: usize| form.value(i).trim().to_string();
        match purpose {
            FormPurpose::NewHost | FormPurpose::EditHost(_) => {
                let label = val(0);
                let address = val(1);
                let port = parse_port(&val(2), false)?;
                let user = val(3);
                let auth = match val(4).as_str() {
                    "password" => AuthMethod::Password,
                    "agent" => AuthMethod::Agent,
                    _ => AuthMethod::Key,
                };
                let password = if form.value(5).is_empty() {
                    None
                } else {
                    Some(form.value(5).to_string())
                };
                let key_id = if val(6).is_empty() {
                    None
                } else {
                    Some(val(6))
                };
                let folder_id = if val(7).is_empty() {
                    None
                } else {
                    Some(val(7))
                };
                let tags = parse_tags(&val(8));
                if label.is_empty() {
                    bail!("label is required");
                }
                if address.is_empty() {
                    bail!("address is required");
                }
                if user.is_empty() {
                    bail!("user is required");
                }
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                if let FormPurpose::EditHost(id) = &purpose {
                    let host = main
                        .data
                        .hosts
                        .iter_mut()
                        .find(|h| &h.id == id)
                        .ok_or_else(|| anyhow!("host not found"))?;
                    host.label = label;
                    host.address = address;
                    host.port = port;
                    host.user = user;
                    host.auth = auth;
                    host.password = password;
                    host.key_id = key_id;
                    host.folder_id = folder_id;
                    host.tags = tags;
                    let id = host.id.clone();
                    main.save_or_error(&self.paths, "host updated");
                    if let Some(pos) = main
                        .visible_host_indices()
                        .iter()
                        .position(|i| main.data.hosts[*i].id == id)
                    {
                        main.host_sel = pos;
                    }
                } else {
                    let mut host = Host::new(label);
                    host.address = address;
                    host.port = port;
                    host.user = user;
                    host.auth = auth;
                    host.password = password;
                    host.key_id = key_id;
                    host.folder_id = folder_id.clone();
                    host.tags = tags;
                    let id = host.id.clone();
                    main.data.hosts.push(host);
                    if folder_id.is_some() {
                        main.selected_folder = folder_id;
                    }
                    main.save_or_error(&self.paths, "host added");
                    if let Some(pos) = main
                        .visible_host_indices()
                        .iter()
                        .position(|i| main.data.hosts[*i].id == id)
                    {
                        main.host_sel = pos;
                    }
                }
                Ok(())
            }
            FormPurpose::NewFolder(parent) => {
                let name = val(0);
                if name.is_empty() {
                    bail!("folder name is required");
                }
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                let dup = main
                    .data
                    .folders
                    .iter()
                    .any(|f| f.parent_id == parent && f.name.eq_ignore_ascii_case(&name));
                if dup {
                    bail!("folder already exists here");
                }
                let folder = Folder::new(name.clone(), parent.clone());
                let id = folder.id.clone();
                main.data.folders.push(folder);
                main.selected_folder = Some(id);
                main.folder_focus = true;
                main.save_or_error(&self.paths, "folder created");
                Ok(())
            }
            FormPurpose::RenameFolder(id) => {
                let name = val(0);
                if name.is_empty() {
                    bail!("folder name is required");
                }
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                let parent = main
                    .data
                    .folders
                    .iter()
                    .find(|f| f.id == id)
                    .and_then(|f| f.parent_id.clone());
                let dup = main.data.folders.iter().any(|f| {
                    f.id != id && f.parent_id == parent && f.name.eq_ignore_ascii_case(&name)
                });
                if dup {
                    bail!("folder already exists here");
                }
                if let Some(f) = main.data.folders.iter_mut().find(|f| f.id == id) {
                    f.name = name;
                }
                main.save_or_error(&self.paths, "folder renamed");
                Ok(())
            }
            FormPurpose::GenerateKey => {
                let name = val(0);
                if name.is_empty() {
                    bail!("key name is required");
                }
                let mut rng = rand::rng();
                let key = PrivateKey::random(&mut rng, Algorithm::Ed25519)?;
                let private = key.to_openssh(LineEnding::LF)?.to_string();
                let public = key.public_key().to_openssh()?;
                let rec = SshKeyRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    name,
                    algorithm: key.algorithm().to_string(),
                    private_key: private,
                    public_key: public,
                    passphrase: None,
                };
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                main.data.keys.push(rec);
                main.key_sel = main.data.keys.len() - 1;
                main.save_or_error(&self.paths, "key generated");
                Ok(())
            }
            FormPurpose::ImportKey => {
                let name = val(0);
                if name.is_empty() {
                    bail!("key name is required");
                }
                let path = Self::expand_path(&val(1));
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| anyhow!("read {}: {e}", path.display()))?;
                let mut key = PrivateKey::from_openssh(&text)
                    .map_err(|e| anyhow!("unsupported/invalid private key: {e}"))?;
                let passphrase = if form.value(2).is_empty() {
                    None
                } else {
                    Some(form.value(2).to_string())
                };
                if key.is_encrypted() {
                    let pass = passphrase
                        .as_deref()
                        .ok_or_else(|| anyhow!("key is encrypted; passphrase required"))?;
                    key = key
                        .decrypt(pass.as_bytes())
                        .map_err(|_| anyhow!("wrong passphrase for key"))?;
                }
                let public = key.public_key().to_openssh()?;
                let rec = SshKeyRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    name,
                    algorithm: key.algorithm().to_string(),
                    private_key: text,
                    public_key: public,
                    passphrase,
                };
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                main.data.keys.push(rec);
                main.key_sel = main.data.keys.len() - 1;
                main.save_or_error(&self.paths, "key imported");
                Ok(())
            }
            FormPurpose::NewTunnel | FormPurpose::EditTunnel(_) => {
                let name = val(0);
                let host_id = val(1);
                let kind = match val(2).as_str() {
                    "remote" => TunnelKind::Remote,
                    "dynamic" => TunnelKind::Dynamic,
                    _ => TunnelKind::Local,
                };
                let bind_addr = val(3);
                let bind_port = parse_port(&val(4), true)?;
                let target_host = val(5);
                let target_port = parse_port(&val(6), true)?;
                if host_id.is_empty() {
                    bail!("host is required");
                }
                let mut candidate = Tunnel::new(name, host_id);
                candidate.kind = kind;
                candidate.bind_addr = bind_addr;
                candidate.bind_port = bind_port;
                candidate.target_host = target_host;
                candidate.target_port = target_port;
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                if let FormPurpose::EditTunnel(id) = &purpose {
                    let existing = main
                        .data
                        .tunnels
                        .iter()
                        .find(|t| &t.id == id)
                        .ok_or_else(|| anyhow!("tunnel not found"))?;
                    if main.running_tunnels.contains_key(&existing.id) {
                        bail!("stop the tunnel before editing it");
                    }
                    candidate.id = existing.id.clone();
                }
                validate_tunnel(&candidate, &main.data.hosts)?;
                if let FormPurpose::EditTunnel(_) = &purpose {
                    if let Some(t) = main.data.tunnels.iter_mut().find(|t| t.id == candidate.id) {
                        *t = candidate;
                    }
                } else {
                    main.data.tunnels.push(candidate);
                    main.tunnel_sel = main.data.tunnels.len() - 1;
                }
                main.save_or_error(&self.paths, "tunnel saved");
                Ok(())
            }
            FormPurpose::SftpMkdir => {
                let name = val(0);
                if name.is_empty() {
                    bail!("directory name is required");
                }
                if name.contains('/') {
                    bail!("name must not contain '/'");
                }
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                let Some(handle) = main.transfer.handle.clone() else {
                    bail!("not connected to a host");
                };
                let path = sftp::join_path(&main.transfer.remote_path, &name);
                sftp::spawn_op(
                    main.transfer.session_id,
                    handle,
                    sftp::SftpOp::Mkdir(path),
                    self.tx.clone(),
                );
                main.set_status(format!("creating directory {name}..."));
                Ok(())
            }
            FormPurpose::SftpRenameLocal(path) => {
                let name = val(0);
                if name.is_empty() || name.contains('/') {
                    bail!("invalid name");
                }
                let target = path
                    .parent()
                    .map(|p| p.join(&name))
                    .ok_or_else(|| anyhow!("invalid path"))?;
                if target.exists() {
                    bail!("target already exists");
                }
                std::fs::rename(&path, &target)?;
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                main.transfer.reload_local();
                main.set_status(format!("renamed to {}", target.display()));
                Ok(())
            }
            FormPurpose::SftpRenameRemote(old) => {
                let name = val(0);
                if name.is_empty() || name.contains('/') {
                    bail!("invalid name");
                }
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                let Some(handle) = main.transfer.handle.clone() else {
                    bail!("not connected to a host");
                };
                let parent = sftp::parent_path(&old);
                let target = sftp::join_path(&parent, &name);
                sftp::spawn_op(
                    main.transfer.session_id,
                    handle,
                    sftp::SftpOp::Rename(old, target),
                    self.tx.clone(),
                );
                main.set_status("renaming...");
                Ok(())
            }
            FormPurpose::TransferConnectHost => {
                let host_id = val(0);
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                let Some(host) = main.data.hosts.iter().find(|h| h.id == host_id).cloned() else {
                    bail!("host not found");
                };
                let key = host
                    .key_id
                    .as_ref()
                    .and_then(|id| main.data.keys.iter().find(|k| &k.id == id).cloned());
                let known = main.data.known_hosts.clone();
                let old_handle = main.transfer.transfer_reset();
                main.pending_transfer = None;
                main.transfer.host_id = Some(host.id.clone());
                main.transfer.host_label = host.label.clone();
                main.transfer.connecting = true;
                let session_id = main.transfer.session_id;
                main.set_status(format!("connecting sftp to {}...", host.label));
                sftp::spawn_connect(session_id, old_handle, host, key, known, self.tx.clone());
                Ok(())
            }
            FormPurpose::ExportPath => {
                let raw = val(0);
                if raw.is_empty() {
                    bail!("path is required");
                }
                let path = Self::expand_path(&raw);
                if path.exists() {
                    let Mode::Main(main) = &mut self.mode else {
                        bail!("not unlocked")
                    };
                    main.overlay = Overlay::Confirm(ConfirmModal {
                        title: "Overwrite export".into(),
                        message: format!("{} already exists. Overwrite?", path.display()),
                        action: ConfirmAction::ExportOverwrite(path),
                    });
                } else {
                    let Mode::Main(main) = &mut self.mode else {
                        bail!("not unlocked")
                    };
                    main.overlay = Overlay::Form(export_passphrase_form(path));
                }
                Ok(())
            }
            FormPurpose::ExportPassphrase(path) => {
                let pass = form.value(0).to_string();
                if pass.chars().count() < MIN_PASSWORD_LEN {
                    bail!("passphrase must be at least {MIN_PASSWORD_LEN} characters");
                }
                if pass != form.value(1) {
                    bail!("passphrases do not match");
                }
                let Mode::Main(main) = &self.mode else {
                    bail!("not unlocked")
                };
                let env = create_export(&main.data, &pass)?;
                let bytes = env.to_bytes()?;
                storage::write_private(&path, &bytes)?;
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                main.set_status(format!("exported vault to {}", path.display()));
                Ok(())
            }
        }
    }

    fn confirm_modal_yes(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        let action = match std::mem::replace(&mut main.overlay, Overlay::None) {
            Overlay::Confirm(c) => c.action,
            _ => return,
        };
        match action {
            ConfirmAction::DeleteHost(id) => {
                main.data.hosts.retain(|h| h.id != id);
                let len = main.visible_host_indices().len();
                main.host_sel = main.host_sel.min(len.saturating_sub(1));
                main.save_or_error(&self.paths, "host deleted");
            }
            ConfirmAction::DeleteKey(id) => {
                main.data.keys.retain(|k| k.id != id);
                for h in &mut main.data.hosts {
                    if h.key_id.as_deref() == Some(id.as_str()) {
                        h.key_id = None;
                    }
                }
                main.key_sel = main.key_sel.min(main.data.keys.len().saturating_sub(1));
                main.save_or_error(&self.paths, "key deleted");
            }
            ConfirmAction::DeleteTunnel(id) => {
                if let Some(running) = main.running_tunnels.remove(&id) {
                    running.abort.abort();
                }
                main.tunnel_notes.remove(&id);
                main.data.tunnels.retain(|t| t.id != id);
                main.tunnel_sel = main
                    .tunnel_sel
                    .min(main.data.tunnels.len().saturating_sub(1));
                main.save_or_error(&self.paths, "tunnel deleted");
            }
            ConfirmAction::DeleteFolder(id) => {
                let has_children = main
                    .data
                    .folders
                    .iter()
                    .any(|f| f.parent_id.as_deref() == Some(id.as_str()));
                let has_hosts = main
                    .data
                    .hosts
                    .iter()
                    .any(|h| h.folder_id.as_deref() == Some(id.as_str()));
                if has_children || has_hosts {
                    main.set_error("folder is not empty");
                } else {
                    main.data.folders.retain(|f| f.id != id);
                    main.selected_folder = None;
                    main.host_sel = 0;
                    main.save_or_error(&self.paths, "folder deleted");
                }
            }
            ConfirmAction::SftpDeleteLocal(path) => {
                let res = if path.is_dir() {
                    std::fs::remove_dir(&path)
                } else {
                    std::fs::remove_file(&path)
                };
                match res {
                    Ok(()) => {
                        main.transfer.reload_local();
                        main.set_status(format!("deleted {}", path.display()));
                    }
                    Err(e) => main.set_error(format!("delete failed: {e}")),
                }
            }
            ConfirmAction::SftpDeleteRemote { path, is_dir } => {
                let Some(handle) = main.transfer.handle.clone() else {
                    main.set_error("not connected to a host");
                    return;
                };
                let op = if is_dir {
                    sftp::SftpOp::DeleteDir(path)
                } else {
                    sftp::SftpOp::DeleteFile(path)
                };
                sftp::spawn_op(main.transfer.session_id, handle, op, self.tx.clone());
            }
            ConfirmAction::ExportOverwrite(path) => {
                main.overlay = Overlay::Form(export_passphrase_form(path));
            }
        }
    }

    fn host_key_modal_answer(&mut self, accept: bool) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        let modal = match std::mem::replace(&mut main.overlay, Overlay::None) {
            Overlay::HostKey(m) => m,
            _ => return,
        };
        let delivered = modal
            .reply
            .map(|reply| reply.send(accept).is_ok())
            .unwrap_or(false);
        if accept {
            if !delivered {
                main.set_error(format!(
                    "host key not trusted for {}:{}: connection closed; retry",
                    modal.address, modal.port
                ));
                self.show_next_prompt();
                return;
            }
            trust_known_host(
                &mut main.data.known_hosts,
                KnownHost {
                    address: modal.address.clone(),
                    port: modal.port,
                    key_type: modal.key_type.clone(),
                    fingerprint: modal.fingerprint.clone(),
                },
            );
            main.save_or_error(
                &self.paths,
                format!("trusted host key for {}:{}", modal.address, modal.port),
            );
        } else {
            main.set_error(format!(
                "host key rejected for {}:{}",
                modal.address, modal.port
            ));
        }
        self.show_next_prompt();
    }

    fn show_next_prompt(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if matches!(main.overlay, Overlay::None) {
            if let Some(next) = main.pending_prompts.pop_front() {
                main.overlay = Overlay::HostKey(next);
            }
        }
    }

    fn submit_change_password_step(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        let Overlay::ChangePassword(flow) = &mut main.overlay else {
            return;
        };
        let step = flow.step;
        let input = flow.secret.text.clone();
        let generated = flow.secret.generated;
        match step {
            PwStep::Current => match main.envelope.unlock_password(&input) {
                Ok(_) => {
                    flow.step = PwStep::New;
                    flow.secret = SecretInput::default();
                    flow.error = None;
                }
                Err(_) => {
                    flow.error = Some("wrong master password".into());
                    flow.secret = SecretInput::default();
                }
            },
            PwStep::New => {
                if input.chars().count() < MIN_PASSWORD_LEN {
                    flow.error = Some(format!(
                        "master password must be at least {MIN_PASSWORD_LEN} characters"
                    ));
                    return;
                }
                flow.first_new = input;
                flow.step = PwStep::Confirm;
                flow.secret = confirm_secret(&flow.first_new, generated);
                flow.error = None;
            }
            PwStep::Confirm => {
                if input != flow.first_new {
                    flow.error = Some("passwords do not match".into());
                    flow.secret = SecretInput::default();
                    return;
                }
                let new_pw = input;
                match main.envelope.reencrypt(&main.data, &new_pw) {
                    Ok((env, key, codes)) => {
                        let write = env
                            .to_bytes()
                            .and_then(|b| Ok(storage::write_private(&self.paths.vault(), &b)?));
                        match write {
                            Ok(()) => {
                                main.envelope = env;
                                main.key = key;
                                main.overlay = Overlay::ShowCodes(CodesOverlay::new(codes));
                                main.set_status("master password changed; save new backup codes");
                            }
                            Err(e) => {
                                if let Overlay::ChangePassword(flow) = &mut main.overlay {
                                    flow.error = Some(format!("save vault failed: {e:#}"));
                                }
                            }
                        }
                    }
                    Err(e) => {
                        if let Overlay::ChangePassword(flow) = &mut main.overlay {
                            flow.error = Some(format!("{e:#}"));
                        }
                    }
                }
            }
        }
    }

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
                if let Mode::Main(main) = &mut self.mode {
                    if let Some(tab) = main.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.status = message.clone();
                    }
                    if message.is_empty() {
                        main.set_status("terminal connected");
                    }
                }
            }
            AppEvent::TerminalError { tab_id, message } => {
                if let Mode::Main(main) = &mut self.mode {
                    if let Some(tab) = main.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.error = Some(message.clone());
                        tab.closed = true;
                        tab.cmd_tx = None;
                    }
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
                if let Mode::Main(main) = &mut self.mode {
                    if running {
                        if let Some(r) = main.running_tunnels.get_mut(&id) {
                            r.message = message.clone();
                        }
                        main.set_status(format!("tunnel running: {message}"));
                    } else {
                        main.running_tunnels.remove(&id);
                        main.tunnel_notes.insert(id, message.clone());
                        main.set_error(format!("tunnel error: {message}"));
                    }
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
                    {
                        if let Some((_, target)) = self.pending_paste.remove(pos) {
                            self.apply_paste(target, result);
                        }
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
        if let Mode::Main(main) = &mut self.mode {
            if matches!(main.overlay, Overlay::None) && !main.pending_prompts.is_empty() {
                if let Some(next) = main.pending_prompts.pop_front() {
                    main.overlay = Overlay::HostKey(next);
                }
            }
        }
        let lock_now = if let Mode::Main(main) = &mut self.mode {
            if let Some((_, until)) = &main.reveal {
                if Instant::now() >= *until {
                    main.reveal = None;
                }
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
