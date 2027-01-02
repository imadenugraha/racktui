use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use super::*;

impl App {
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
