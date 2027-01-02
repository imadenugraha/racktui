use std::collections::{HashMap, VecDeque};

use ratatui::layout::Rect;

use crate::clipboard::{ClipboardService, CopyToken, PasteToken};
use crate::forms::*;
use crate::storage::{Config, Paths};
use crate::ui_events::EventTx;

mod auth;
mod codes;
mod events;
mod forms;
mod hosts;
mod input;
mod keys;
mod paste;
mod state;
mod terminal;
mod transfer;
mod tunnels;

pub use state::*;

enum SecretAction {
    Generate,
    Paste,
    Copy,
}

fn confirm_secret(first: &str, generated: bool) -> SecretInput {
    if generated {
        SecretInput::generated(first.to_string())
    } else {
        SecretInput::default()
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

pub(crate) enum DetachedMessage {
    Status(String),
    Error(String),
}

#[derive(Default)]
pub(crate) struct DetachedRuntime {
    pub(crate) transfer: Option<TransferState>,
    pub(crate) tunnels: HashMap<String, RunningTunnel>,
    pub(crate) tunnel_notes: HashMap<String, String>,
    pub(crate) messages: VecDeque<DetachedMessage>,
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
    pub(crate) detached: DetachedRuntime,
    pub(crate) next_tab_id: u64,
    pub(crate) next_sftp_session: u64,
}

impl App {
    fn persist_config(&self) {
        if let Ok(s) = toml::to_string(&self.config) {
            let _ = std::fs::write(self.paths.config(), s);
        }
    }

    pub fn detached_background_summary(&self) -> Option<String> {
        let transfers = usize::from(
            self.detached
                .transfer
                .as_ref()
                .is_some_and(|transfer| transfer.active.is_some()),
        );
        let tunnels = self
            .detached
            .tunnels
            .values()
            .filter(|tunnel| tunnel.active)
            .count();
        let count = |n: usize, singular: &str, plural: &str| {
            (n > 0).then(|| format!("{n} {}", if n == 1 { singular } else { plural }))
        };
        let parts: Vec<String> = [
            count(transfers, "transfer", "transfers"),
            count(tunnels, "tunnel", "tunnels"),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| format!("background active: {}", parts.join(" · ")))
    }
}

fn choice_options(values: &[(&str, &str)]) -> Vec<ChoiceOption> {
    values
        .iter()
        .map(|(label, value)| ChoiceOption::new(*label, *value))
        .collect()
}
