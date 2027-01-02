use std::path::PathBuf;
use std::sync::atomic::Ordering;

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use directories::BaseDirs;
use zeroize::Zeroize;

use crate::crypto::{Envelope, MIN_PASSWORD_LEN, create_vault};
use crate::model::*;
use crate::sftp;
use crate::storage::{self, Paths};

use super::*;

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
            detached: DetachedRuntime::default(),
            next_tab_id: 1,
            next_sftp_session: 0,
        }
    }

    fn base_dirs() -> Option<BaseDirs> {
        BaseDirs::new()
    }

    pub(super) fn expand_path(input: &str) -> PathBuf {
        let trimmed = input.trim();
        if trimmed == "~"
            && let Some(d) = Self::base_dirs()
        {
            return d.home_dir().to_path_buf();
        }
        if let Some(rest) = trimmed.strip_prefix("~/")
            && let Some(d) = Self::base_dirs()
        {
            return d.home_dir().join(rest);
        }
        PathBuf::from(trimmed)
    }

    pub fn load_envelope(&self) -> Result<Envelope> {
        let bytes = std::fs::read(self.paths.vault())?;
        Envelope::parse(&bytes)
    }

    pub fn enter_main(&mut self, unlocked: Unlocked) {
        let mut main = MainState::new(unlocked, &self.config);
        main.next_tab_id = self.next_tab_id.max(1);
        if let Some(transfer) = self.detached.transfer.take() {
            main.transfer = transfer;
        } else {
            main.transfer.session_id = self.next_sftp_session;
        }
        main.running_tunnels = std::mem::take(&mut self.detached.tunnels);
        main.tunnel_notes = std::mem::take(&mut self.detached.tunnel_notes);
        for (is_error, message) in std::mem::take(&mut self.detached.messages) {
            if is_error {
                main.set_error(message);
            } else {
                main.set_status(message);
            }
        }
        self.mode = Mode::Main(main);
        self.pending_copy = None;
        self.pending_paste.clear();
    }

    pub fn shutdown(&mut self) {
        if let Mode::Main(main) = &mut self.mode {
            main.close_all_network();
        } else if let Mode::ShowCodes(codes) = &mut self.mode {
            for code in &mut codes.codes {
                code.zeroize();
            }
        }
        if let Some(mut transfer) = self.detached.transfer.take() {
            if let Some(active) = &transfer.active {
                active.cancel.store(true, Ordering::Relaxed);
            }
            if let Some(abort) = transfer.connect_abort.take() {
                abort.abort();
            }
            transfer.handle = None;
        }
        for (_, running) in self.detached.tunnels.drain() {
            running.abort.abort();
        }
        self.detached.tunnel_notes.clear();
        self.detached.messages.clear();
        self.clipboard.clear();
        self.pending_copy = None;
        self.pending_paste.clear();
        self.clipboard.flush();
    }

    pub(super) fn request_quit(&mut self) {
        self.clipboard.clear();
        self.pending_copy = None;
        self.pending_paste.clear();
        self.should_quit = true;
    }

    pub(super) fn lock(&mut self) {
        if let Mode::Main(main) = &mut self.mode {
            let max_tab_id = main
                .tabs
                .iter()
                .map(|tab| tab.id.saturating_add(1))
                .max()
                .unwrap_or(1);
            self.next_tab_id = self
                .next_tab_id
                .max(main.next_tab_id)
                .max(max_tab_id)
                .max(1);
            self.next_sftp_session = self
                .next_sftp_session
                .max(main.transfer.session_id.saturating_add(1));

            for tab in &mut main.tabs {
                if let Some(tx) = &tab.cmd_tx {
                    let _ = tx.send(crate::ui_events::TerminalCmd::Close);
                }
                if let Some(abort) = tab.abort.take() {
                    abort.abort();
                }
            }
            main.tabs.clear();
            main.active_tab = None;
            main.terminal_focus = false;
            main.terminal_selection = None;
            main.overlay = Overlay::None;
            main.pending_prompts.clear();
            main.pending_transfer = None;

            if main.transfer.active.is_some() {
                debug_assert!(self.detached.transfer.is_none());
                if let Some(abort) = main.transfer.connect_abort.take() {
                    abort.abort();
                }
                let transfer =
                    std::mem::replace(&mut main.transfer, TransferState::new(&self.config));
                self.detached.transfer = Some(transfer);
            } else {
                if let Some(abort) = main.transfer.connect_abort.take() {
                    abort.abort();
                }
                if let Some(handle) = main.transfer.handle.take() {
                    sftp::spawn_disconnect(handle);
                }
            }

            for (id, running) in std::mem::take(&mut main.running_tunnels) {
                if running.active {
                    self.detached.tunnels.insert(id, running);
                } else {
                    running.abort.abort();
                }
            }
            self.detached
                .tunnel_notes
                .extend(std::mem::take(&mut main.tunnel_notes));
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

    fn handle_lock_submit(&mut self, mut lock: LockUi) {
        match &mut lock {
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
                    let secret = std::mem::take(secret);
                    self.mode = Mode::Lock(LockUi::SetupEnter {
                        secret,
                        error: Some(format!(
                            "master password must be at least {MIN_PASSWORD_LEN} characters"
                        )),
                    });
                } else {
                    let generated = secret.generated;
                    let first = secret.take_text();
                    let confirm = confirm_secret(&first, generated);
                    self.mode = Mode::Lock(LockUi::SetupConfirm {
                        first,
                        secret: confirm,
                        error: None,
                    });
                }
            }
            LockUi::SetupConfirm { first, secret, .. } => {
                let mut first = std::mem::take(first);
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
                        first.zeroize();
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
                let data = std::mem::take(data);
                if secret.text.chars().count() < MIN_PASSWORD_LEN {
                    let secret = std::mem::take(secret);
                    self.mode = Mode::Lock(LockUi::BackupNew {
                        data,
                        secret,
                        error: Some(format!(
                            "master password must be at least {MIN_PASSWORD_LEN} characters"
                        )),
                    });
                } else {
                    let generated = secret.generated;
                    let first = secret.take_text();
                    let confirm = confirm_secret(&first, generated);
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
                let data = std::mem::take(data);
                let mut first = std::mem::take(first);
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
                            .and_then(|b| storage::write_private(&self.paths.vault(), &b))
                        {
                            self.mode = Mode::Lock(LockUi::BackupConfirm {
                                data,
                                first,
                                secret: SecretInput::default(),
                                error: Some(format!("save vault failed: {e:#}")),
                            });
                            return;
                        }
                        first.zeroize();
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
                let path = Self::expand_path(input);
                let input = std::mem::take(input);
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
                let path = std::mem::take(path);
                let result = std::fs::read(&path)
                    .map_err(anyhow::Error::from)
                    .and_then(|b| Envelope::parse(&b))
                    .and_then(|env| env.unlock_password(input).map(|(_k, d)| d));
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
                let data = std::mem::take(data);
                if secret.text.chars().count() < MIN_PASSWORD_LEN {
                    let secret = std::mem::take(secret);
                    self.mode = Mode::Lock(LockUi::ImportNew {
                        data,
                        secret,
                        error: Some(format!(
                            "master password must be at least {MIN_PASSWORD_LEN} characters"
                        )),
                    });
                } else {
                    let generated = secret.generated;
                    let first = secret.take_text();
                    let confirm = confirm_secret(&first, generated);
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
                let data = std::mem::take(data);
                let first = std::mem::take(first);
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
            } => {
                let data = std::mem::take(data);
                let mut password = std::mem::take(password);
                let backup = backup.take();
                match create_vault(&data, &password) {
                    Ok((env, key, codes)) => {
                        let write = env
                            .to_bytes()
                            .and_then(|b| storage::write_private(&self.paths.vault(), &b));
                        if let Err(e) = write {
                            self.mode = Mode::Lock(LockUi::ImportReplace {
                                data,
                                password,
                                backup,
                                error: Some(format!("save vault failed: {e:#}")),
                            });
                            return;
                        }
                        password.zeroize();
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
                }
            }
        }
    }

    pub(super) fn handle_lock_key(&mut self, key: KeyEvent) {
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
                    KeyCode::Char(c) if !ctrl && !alt => {
                        input.push(c);
                        *error = None;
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
                    KeyCode::Char(c) if !ctrl && !alt => {
                        input.push(c);
                        *error = None;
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
}
