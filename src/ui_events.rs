use std::sync::Arc;

use russh::client::Handle;
use tokio::sync::{mpsc, oneshot};

use crate::ssh::SshHandler;

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Debug)]
pub enum TerminalCmd {
    Data(Vec<u8>),
    Resize(u16, u16),
    Close,
}

pub enum AppEvent {
    HostKeyPrompt {
        host_label: String,
        address: String,
        port: u16,
        key_type: String,
        fingerprint: String,
        trusted_fingerprint: Option<String>,
        mismatch: bool,
        reply: oneshot::Sender<bool>,
    },
    TerminalStatus {
        tab_id: u64,
        message: String,
    },
    TerminalError {
        tab_id: u64,
        message: String,
    },
    TerminalData {
        tab_id: u64,
        data: Vec<u8>,
    },
    TerminalClosed {
        tab_id: u64,
    },
    TunnelStatus {
        id: String,
        running: bool,
        message: String,
    },
    SftpConnected {
        session_id: u64,
        host_id: String,
        result: Result<Arc<Handle<SshHandler>>, String>,
    },
    SftpListed {
        session_id: u64,
        path: String,
        entries: Option<Vec<FileEntry>>,
        error: Option<String>,
    },
    SftpOpDone {
        session_id: u64,
        ok: bool,
        message: String,
    },
    UploadCheck {
        session_id: u64,
        local_path: String,
        remote_path: String,
        exists: bool,
        error: Option<String>,
    },
    TransferProgress {
        session_id: u64,
        bytes: u64,
        total: u64,
    },
    TransferDone {
        session_id: u64,
        ok: bool,
        message: String,
    },
}

pub type EventTx = mpsc::UnboundedSender<AppEvent>;
