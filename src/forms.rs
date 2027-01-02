use std::path::PathBuf;

use zeroize::Zeroize;

#[derive(Debug, Clone, Default)]
pub struct SecretInput {
    pub text: String,
    pub generated: bool,
}

impl SecretInput {
    pub fn generated(password: String) -> Self {
        Self {
            text: password,
            generated: true,
        }
    }

    pub fn push_char(&mut self, c: char) {
        self.text.push(c);
        self.generated = false;
    }

    pub fn backspace(&mut self) {
        self.text.pop();
        self.generated = false;
    }

    pub fn paste(&mut self, text: &str) {
        self.text.push_str(text);
        self.generated = false;
    }

    pub fn take_text(&mut self) -> String {
        std::mem::take(&mut self.text)
    }
}

impl Drop for SecretInput {
    fn drop(&mut self) {
        self.text.zeroize();
    }
}

#[derive(Debug, Clone)]
pub struct ChoiceOption {
    pub label: String,
    pub value: String,
}

impl ChoiceOption {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum FieldKind {
    Text,
    Masked,
    Choice(Vec<ChoiceOption>),
}

#[derive(Debug, Clone)]
pub struct FormField {
    pub label: String,
    pub value: String,
    pub kind: FieldKind,
}

impl Drop for FormField {
    fn drop(&mut self) {
        self.value.zeroize();
    }
}

impl FormField {
    pub fn text(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            kind: FieldKind::Text,
        }
    }
    pub fn masked(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            kind: FieldKind::Masked,
        }
    }
    pub fn choice(
        label: impl Into<String>,
        options: Vec<ChoiceOption>,
        value: impl Into<String>,
    ) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            kind: FieldKind::Choice(options),
        }
    }

    pub fn display_value(&self) -> String {
        match &self.kind {
            FieldKind::Masked => {
                if self.value.is_empty() {
                    String::new()
                } else {
                    "•".repeat(self.value.chars().count())
                }
            }
            FieldKind::Choice(options) => options
                .iter()
                .find(|o| o.value == self.value)
                .map(|o| o.label.clone())
                .unwrap_or_else(|| "(none)".into()),
            FieldKind::Text => self.value.clone(),
        }
    }

    pub fn cycle_choice(&mut self, delta: i32) {
        if let FieldKind::Choice(options) = &self.kind {
            if options.is_empty() {
                return;
            }
            let idx = options
                .iter()
                .position(|o| o.value == self.value)
                .unwrap_or(0) as i32;
            let next = (idx + delta).rem_euclid(options.len() as i32) as usize;
            self.value = options[next].value.clone();
        }
    }
}

#[derive(Debug, Clone)]
pub enum FormPurpose {
    NewHost,
    EditHost(String),
    NewFolder(Option<String>),
    RenameFolder(String),
    GenerateKey,
    ImportKey,
    NewTunnel,
    EditTunnel(String),
    SftpMkdir,
    SftpRenameLocal(PathBuf),
    SftpRenameRemote(String),
    TransferConnectHost,
    ExportPath,
    ExportPassphrase(PathBuf),
}

#[derive(Debug, Clone)]
pub struct FormState {
    pub title: String,
    pub purpose: FormPurpose,
    pub fields: Vec<FormField>,
    pub focus: usize,
    pub error: Option<String>,
}

impl FormState {
    pub fn new(title: impl Into<String>, purpose: FormPurpose, fields: Vec<FormField>) -> Self {
        Self {
            title: title.into(),
            purpose,
            fields,
            focus: 0,
            error: None,
        }
    }

    pub fn value(&self, idx: usize) -> &str {
        self.fields.get(idx).map(|f| f.value.as_str()).unwrap_or("")
    }

    pub fn cycle(&mut self, delta: i32) {
        if let Some(field) = self.fields.get_mut(self.focus) {
            field.cycle_choice(delta);
        }
    }

    pub fn move_focus(&mut self, delta: i32) {
        if self.fields.is_empty() {
            return;
        }
        let len = self.fields.len() as i32;
        self.focus = ((self.focus as i32 + delta).rem_euclid(len)) as usize;
    }
}

#[derive(Debug, Clone)]
pub struct ConfirmModal {
    pub title: String,
    pub message: String,
    pub action: ConfirmAction,
}

#[derive(Debug, Clone)]
pub enum ConfirmAction {
    DeleteHost(String),
    DeleteKey(String),
    DeleteTunnel(String),
    DeleteFolder(String),
    SftpDeleteLocal(PathBuf),
    SftpDeleteRemote { path: String, is_dir: bool },
    ExportOverwrite(PathBuf),
}

#[derive(Debug, Clone)]
pub enum PendingTransfer {
    Upload { local: String, remote: String },
    Download { remote: String, local: String },
}

#[derive(Debug, Clone)]
pub struct ConflictModal {
    pub message: String,
}

#[derive(Debug, Clone, Copy)]
pub enum UiCommand {
    HostConnect,
    HostSftp,
    HostNew,
    HostEdit,
    HostDelete,
    HostNewFolder,
    HostFolderRename,
    HostFolderDelete,
    HostFilter,
    HostReveal,
    HostCopyPassword,
    KeyGenerate,
    KeyImport,
    KeyReveal,
    KeyCopyPublic,
    KeyCopyPrivate,
    KeyDelete,
    TunnelToggle,
    TunnelNew,
    TunnelEdit,
    TunnelDelete,
    TransferConnect,
    TransferDisconnect,
    TransferUpload,
    TransferDownload,
    TransferMkdir,
    TransferRename,
    TransferDelete,
    TransferCancel,
    TransferSwitchPane,
    Help,
    Lock,
    Quit,
    PasswordChange,
    Export,
}

#[derive(Debug, Clone)]
pub enum ClickAction {
    Cmd(UiCommand),
    UiTab,
    CodesSelect(usize),
    CodesCopySelected,
    CodesCopyAll,
    SecretGenerate,
    SecretPaste,
    SecretCopy,
    LockBackup,
    LockImport,
    LockReplaceConfirm,
    LockQuit,
    LockCancel,
    ConfirmYes,
    ConfirmNo,
    ModalCancel,
    FormField(usize),
    FormPaste,
    FormSubmit,
    FormCancel,
    Sidebar(usize),
    Folder(Option<String>),
    HostRow(String),
    KeyRow(String),
    TunnelRow(String),
    LocalEntry(usize),
    RemoteEntry(usize),
    Tab(usize),
    ConflictOverwrite,
    ConflictSkip,
    ConflictCancel,
    CodesContinue,
    HostKeyYes,
    HostKeyNo,
    HelpClose,
}
