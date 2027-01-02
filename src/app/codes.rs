use crossterm::event::{KeyCode, KeyEvent};
use zeroize::Zeroizing;

use super::*;

fn move_code_selection(codes: &[String], selected: &mut usize, delta: i32) {
    if codes.is_empty() {
        *selected = 0;
        return;
    }
    let len = codes.len() as i32;
    *selected = ((*selected as i32 + delta).rem_euclid(len)) as usize;
}

impl App {
    pub(super) fn dismiss_codes(&mut self) {
        let mode = std::mem::replace(
            &mut self.mode,
            Mode::Lock(LockUi::Password {
                secret: SecretInput::default(),
                error: None,
            }),
        );
        if let Mode::ShowCodes(mut codes) = mode {
            if let Some(next) = codes.next.take() {
                self.enter_main(next);
            }
        } else {
            self.mode = mode;
        }
    }

    pub(super) fn handle_show_codes_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Enter => self.dismiss_codes(),
            code => self.handle_codes_key(code),
        }
    }

    pub(super) fn handle_show_codes_overlay_key(&mut self, key: KeyEvent) {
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

    pub(super) fn set_codes_feedback(&mut self, message: String, error: bool) {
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
    ) -> Option<(Zeroizing<String>, usize, usize)> {
        if codes.is_empty() {
            return None;
        }
        let idx = selected.min(codes.len() - 1);
        let text = if all {
            Zeroizing::new(codes.join("\n"))
        } else {
            Zeroizing::new(codes[idx].clone())
        };
        Some((text, idx, codes.len()))
    }

    pub(super) fn copy_backup_codes(&mut self, all: bool) {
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
}
