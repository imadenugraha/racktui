use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent};

use super::*;

impl App {
    pub(super) fn handle_keys_key(&mut self, key: KeyEvent) {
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
                        action: ConfirmAction::DeleteKey(k.id.clone()),
                    });
                } else {
                    main.set_error("no key selected");
                }
            }
            KeyCode::Char('r') | KeyCode::Enter => {
                if let Some(k) = main.selected_key().cloned() {
                    let target = RevealTarget::KeyPrivate(k.id.clone());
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
}
