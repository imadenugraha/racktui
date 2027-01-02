use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, anyhow, bail};
use russh::Disconnect;
use russh::client::Handle;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::OpenFlags;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::AbortHandle;

use crate::model::{Host, KnownHost, SshKeyRecord};
use crate::ssh::{self, SshHandler};
use crate::ui_events::{AppEvent, EventTx, FileEntry};

pub async fn open_sftp(handle: &Arc<Handle<SshHandler>>) -> Result<SftpSession> {
    let channel = handle
        .channel_open_session()
        .await
        .map_err(|e| anyhow!("open sftp channel: {e}"))?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| anyhow!("request sftp subsystem: {e}"))?;
    SftpSession::new(channel.into_stream())
        .await
        .map_err(|e| anyhow!("start sftp session: {e}"))
}

pub fn spawn_disconnect(handle: Arc<Handle<SshHandler>>) {
    tokio::spawn(async move {
        let _ = handle
            .disconnect(Disconnect::ByApplication, "sftp disconnected", "en")
            .await;
    });
}

pub fn spawn_connect(
    session_id: u64,
    old_handle: Option<Arc<Handle<SshHandler>>>,
    host: Host,
    key: Option<SshKeyRecord>,
    known: Vec<KnownHost>,
    tx: EventTx,
) -> AbortHandle {
    let host_id = host.id.clone();
    let join = tokio::spawn(async move {
        if let Some(old) = old_handle {
            let _ = old
                .disconnect(Disconnect::ByApplication, "sftp disconnected", "en")
                .await;
        }
        let result = match ssh::connect(&host, key.as_ref(), &known, tx.clone(), None).await {
            Ok(h) => Ok(h),
            Err(e) => Err(format!("{e:#}")),
        };
        let _ = tx.send(AppEvent::SftpConnected {
            session_id,
            host_id,
            result,
        });
    });
    join.abort_handle()
}

pub fn list_local(path: &Path) -> Result<Vec<FileEntry>> {
    let mut entries = vec![FileEntry {
        name: "..".into(),
        is_dir: true,
        size: 0,
    }];
    for entry in std::fs::read_dir(path).with_context(|| format!("read {}", path.display()))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let meta = entry.metadata()?;
        entries.push(FileEntry {
            name,
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
        });
    }
    sort_entries(&mut entries);
    Ok(entries)
}

fn sort_entries(entries: &mut [FileEntry]) {
    let rest = if entries.first().map(|e| e.name.as_str()) == Some("..") {
        &mut entries[1..]
    } else {
        entries
    };
    rest.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

pub fn spawn_list_remote(
    session_id: u64,
    handle: Arc<Handle<SshHandler>>,
    path: String,
    tx: EventTx,
) {
    tokio::spawn(async move {
        match list_remote_inner(&handle, &path).await {
            Ok((resolved, entries)) => {
                let _ = tx.send(AppEvent::SftpListed {
                    session_id,
                    path: resolved,
                    entries: Some(entries),
                    error: None,
                });
            }
            Err(e) => {
                let _ = tx.send(AppEvent::SftpListed {
                    session_id,
                    path,
                    entries: None,
                    error: Some(format!("{e:#}")),
                });
            }
        }
    });
}

async fn list_remote_inner(
    handle: &Arc<Handle<SshHandler>>,
    path: &str,
) -> Result<(String, Vec<FileEntry>)> {
    let sftp = open_sftp(handle).await?;
    let resolved = sftp
        .canonicalize(path)
        .await
        .unwrap_or_else(|_| path.to_string());
    let mut entries = vec![FileEntry {
        name: "..".into(),
        is_dir: true,
        size: 0,
    }];
    let dir = sftp
        .read_dir(resolved.clone())
        .await
        .map_err(|e| anyhow!("read_dir {resolved}: {e}"))?;
    for entry in dir {
        entries.push(FileEntry {
            name: entry.file_name(),
            is_dir: entry.file_type().is_dir(),
            size: entry.metadata().len(),
        });
    }
    sort_entries(&mut entries);
    Ok((resolved, entries))
}

pub async fn remote_exists(handle: &Arc<Handle<SshHandler>>, path: &str) -> Result<bool> {
    let sftp = open_sftp(handle).await?;
    Ok(sftp.try_exists(path).await.unwrap_or(false))
}

pub fn spawn_check_upload(
    session_id: u64,
    handle: Arc<Handle<SshHandler>>,
    local_path: String,
    remote_path: String,
    tx: EventTx,
) {
    tokio::spawn(async move {
        match remote_exists(&handle, &remote_path).await {
            Ok(exists) => {
                let _ = tx.send(AppEvent::UploadCheck {
                    session_id,
                    local_path,
                    remote_path,
                    exists,
                    error: None,
                });
            }
            Err(e) => {
                let _ = tx.send(AppEvent::UploadCheck {
                    session_id,
                    local_path,
                    remote_path,
                    exists: false,
                    error: Some(format!("{e:#}")),
                });
            }
        }
    });
}

pub fn spawn_download(
    session_id: u64,
    handle: Arc<Handle<SshHandler>>,
    remote_path: String,
    local_path: String,
    cancel: Arc<AtomicBool>,
    tx: EventTx,
) {
    tokio::spawn(async move {
        let res =
            download_inner(session_id, &handle, &remote_path, &local_path, &cancel, &tx).await;
        match res {
            Ok(()) => {
                let _ = tx.send(AppEvent::TransferDone {
                    session_id,
                    ok: true,
                    message: format!("downloaded {}", local_path),
                });
            }
            Err(e) => {
                let _ = std::fs::remove_file(&local_path);
                let _ = tx.send(AppEvent::TransferDone {
                    session_id,
                    ok: false,
                    message: format!("{e:#}"),
                });
            }
        }
    });
}

async fn download_inner(
    session_id: u64,
    handle: &Arc<Handle<SshHandler>>,
    remote_path: &str,
    local_path: &str,
    cancel: &Arc<AtomicBool>,
    tx: &EventTx,
) -> Result<()> {
    let sftp = open_sftp(handle).await?;
    let mut remote = sftp
        .open(remote_path)
        .await
        .map_err(|e| anyhow!("open remote {remote_path}: {e}"))?;
    let total = remote.metadata().await.map(|m| m.len()).unwrap_or(0);
    let mut local = tokio::fs::File::create(local_path)
        .await
        .with_context(|| format!("create local {local_path}"))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    let _ = tx.send(AppEvent::TransferProgress {
        session_id,
        bytes: 0,
        total,
    });
    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        let n = remote
            .read(&mut buf)
            .await
            .map_err(|e| anyhow!("read remote: {e}"))?;
        if n == 0 {
            break;
        }
        local
            .write_all(&buf[..n])
            .await
            .with_context(|| format!("write local {local_path}"))?;
        done += n as u64;
        let _ = tx.send(AppEvent::TransferProgress {
            session_id,
            bytes: done,
            total,
        });
    }
    local.flush().await?;
    Ok(())
}

pub fn spawn_upload(
    session_id: u64,
    handle: Arc<Handle<SshHandler>>,
    local_path: String,
    remote_path: String,
    cancel: Arc<AtomicBool>,
    tx: EventTx,
) {
    tokio::spawn(async move {
        let res = upload_inner(session_id, &handle, &local_path, &remote_path, &cancel, &tx).await;
        match res {
            Ok(()) => {
                let _ = tx.send(AppEvent::TransferDone {
                    session_id,
                    ok: true,
                    message: format!("uploaded {}", remote_path),
                });
            }
            Err(e) => {
                if let Ok(sftp) = open_sftp(&handle).await {
                    let _ = sftp.remove_file(&remote_path).await;
                }
                let _ = tx.send(AppEvent::TransferDone {
                    session_id,
                    ok: false,
                    message: format!("{e:#}"),
                });
            }
        }
    });
}

async fn upload_inner(
    session_id: u64,
    handle: &Arc<Handle<SshHandler>>,
    local_path: &str,
    remote_path: &str,
    cancel: &Arc<AtomicBool>,
    tx: &EventTx,
) -> Result<()> {
    let mut local = tokio::fs::File::open(local_path)
        .await
        .with_context(|| format!("open local {local_path}"))?;
    let total = local.metadata().await.map(|m| m.len()).unwrap_or(0);
    let sftp = open_sftp(handle).await?;
    let mut remote = sftp
        .open_with_flags(
            remote_path,
            OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
        )
        .await
        .map_err(|e| anyhow!("open remote {remote_path}: {e}"))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    let _ = tx.send(AppEvent::TransferProgress {
        session_id,
        bytes: 0,
        total,
    });
    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        let n = local
            .read(&mut buf)
            .await
            .with_context(|| format!("read local {local_path}"))?;
        if n == 0 {
            break;
        }
        remote
            .write_all(&buf[..n])
            .await
            .map_err(|e| anyhow!("write remote: {e}"))?;
        done += n as u64;
        let _ = tx.send(AppEvent::TransferProgress {
            session_id,
            bytes: done,
            total,
        });
    }
    remote
        .flush()
        .await
        .map_err(|e| anyhow!("flush remote: {e}"))?;
    Ok(())
}

pub enum SftpOp {
    Mkdir(String),
    DeleteFile(String),
    DeleteDir(String),
    Rename(String, String),
}

pub fn spawn_op(session_id: u64, handle: Arc<Handle<SshHandler>>, op: SftpOp, tx: EventTx) {
    tokio::spawn(async move {
        let result: Result<String> = async {
            let sftp = open_sftp(&handle).await?;
            match op {
                SftpOp::Mkdir(path) => {
                    sftp.create_dir(&path)
                        .await
                        .map_err(|e| anyhow!("mkdir failed: {e}"))?;
                    Ok(format!("created {path}"))
                }
                SftpOp::DeleteFile(path) => {
                    sftp.remove_file(&path)
                        .await
                        .map_err(|e| anyhow!("delete failed: {e}"))?;
                    Ok(format!("deleted {path}"))
                }
                SftpOp::DeleteDir(path) => {
                    sftp.remove_dir(&path)
                        .await
                        .map_err(|e| anyhow!("rmdir failed: {e}"))?;
                    Ok(format!("removed {path}"))
                }
                SftpOp::Rename(from, to) => {
                    sftp.rename(&from, &to)
                        .await
                        .map_err(|e| anyhow!("rename failed: {e}"))?;
                    Ok(format!("renamed {from} -> {to}"))
                }
            }
        }
        .await;
        let _ = tx.send(AppEvent::SftpOpDone {
            session_id,
            ok: result.is_ok(),
            message: match result {
                Ok(m) => m,
                Err(e) => format!("{e:#}"),
            },
        });
    });
}

pub fn parent_path(path: &str) -> String {
    if path == "/" || path.is_empty() {
        return "/".into();
    }
    match path.rsplit_once('/') {
        Some(("", _)) => "/".into(),
        Some((parent, _)) => parent.to_string(),
        None => ".".into(),
    }
}

pub fn join_path(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

pub fn local_parent(path: &Path) -> PathBuf {
    path.parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("/"))
}
