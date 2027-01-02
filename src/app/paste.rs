use anyhow::Result;
use zeroize::Zeroizing;

use crate::clipboard::ClipboardReadError;
use crate::crypto::generate_master_password;

use super::*;

impl App {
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

    pub(super) fn paste_into_form(&mut self) {
        if self.paste_target() == Some(PasteTarget::FormField) {
            self.request_clipboard_paste(PasteTarget::FormField);
        }
    }

    pub(super) fn handle_paste(&mut self, text: &str) {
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

    pub(super) fn apply_paste(
        &mut self,
        target: PasteTarget,
        result: Result<String, ClipboardReadError>,
    ) {
        match result {
            Ok(raw) => {
                let raw = Zeroizing::new(raw);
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

    pub(super) fn handle_secret_action(&mut self, action: SecretAction) {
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
                    Mode::Lock(lock) => lock
                        .secret()
                        .map(|secret| Zeroizing::new(secret.text.clone())),
                    Mode::Main(main) => match &main.overlay {
                        Overlay::ChangePassword(flow) => {
                            Some(Zeroizing::new(flow.secret.text.clone()))
                        }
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
}
