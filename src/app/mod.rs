use std::collections::VecDeque;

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
    fn persist_config(&self) {
        if let Ok(s) = toml::to_string(&self.config) {
            let _ = std::fs::write(self.paths.config(), s);
        }
    }
}

fn choice_options(values: &[(&str, &str)]) -> Vec<ChoiceOption> {
    values
        .iter()
        .map(|(label, value)| ChoiceOption::new(*label, *value))
        .collect()
}
