use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use russh::client::{self, Handle};
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::AgentClient;
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, Disconnect};
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;
use zeroize::Zeroize;

use crate::domain::{HostKeyVerdict, host_key_verdict};
use crate::model::{AuthMethod, Host, KnownHost, SshKeyRecord};
use crate::ui_events::{AppEvent, TerminalCmd};

#[derive(Clone)]
pub struct RemoteForwardTarget {
    pub host: String,
    pub port: u16,
}

pub struct SshHandler {
    pub app_tx: mpsc::UnboundedSender<AppEvent>,
    pub host_label: String,
    pub address: String,
    pub port: u16,
    pub known: Vec<KnownHost>,
    pub remote_forward_target: Option<RemoteForwardTarget>,
}

impl client::Handler for SshHandler {
    type Error = anyhow::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool> {
        let key = server_public_key.public_key();
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        let key_type = key.algorithm().to_string();
        let verdict = host_key_verdict(
            &self.known,
            &self.address,
            self.port,
            &key_type,
            &fingerprint,
        );
        if verdict == HostKeyVerdict::Trusted {
            return Ok(true);
        }
        let mismatch = verdict == HostKeyVerdict::Mismatch;
        let trusted_fingerprint = self
            .known
            .iter()
            .find(|k| k.address == self.address && k.port == self.port && k.key_type == key_type)
            .map(|k| k.fingerprint.clone());
        let (reply_tx, reply_rx) = oneshot::channel();
        let _ = self.app_tx.send(AppEvent::HostKeyPrompt {
            host_label: self.host_label.clone(),
            address: self.address.clone(),
            port: self.port,
            key_type,
            fingerprint,
            trusted_fingerprint,
            mismatch,
            reply: reply_tx,
        });
        Ok(reply_rx.await.unwrap_or(false))
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<russh::client::Msg>,
        _connected_address: &str,
        _connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: russh::ChannelOpenHandleInner<russh::client::Msg>,
        _session: &mut client::Session,
    ) -> Result<()> {
        let Some(target) = self.remote_forward_target.clone() else {
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            if let Ok(mut tcp) =
                tokio::net::TcpStream::connect((target.host.as_str(), target.port)).await
            {
                let mut stream = channel.into_stream();
                let _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream).await;
            }
        });
        Ok(())
    }
}

pub async fn authenticate(
    handle: &mut Handle<SshHandler>,
    host: &Host,
    key: Option<&SshKeyRecord>,
) -> Result<()> {
    match host.auth {
        AuthMethod::Key => {
            let rec = key.ok_or_else(|| anyhow!("host has no key selected"))?;
            let private = PrivateKey::from_openssh(&rec.private_key)?;
            let private = if private.is_encrypted() {
                let pass = rec
                    .passphrase
                    .as_deref()
                    .ok_or_else(|| anyhow!("key is encrypted and has no passphrase stored"))?;
                private.decrypt(pass)?
            } else {
                private
            };
            let hash = handle.best_supported_rsa_hash().await?.flatten();
            let result = handle
                .authenticate_publickey(
                    host.user.clone(),
                    PrivateKeyWithHashAlg::new(Arc::new(private), hash),
                )
                .await?;
            if !result.success() {
                bail!("public key authentication failed");
            }
        }
        AuthMethod::Password => {
            let password = host
                .password
                .as_deref()
                .ok_or_else(|| anyhow!("host has no password stored"))?;
            let result = handle
                .authenticate_password(host.user.clone(), password)
                .await?;
            if !result.success() {
                bail!("password authentication failed");
            }
        }
        AuthMethod::Agent => {
            let mut agent = AgentClient::connect_env()
                .await
                .map_err(|e| anyhow!("ssh-agent unavailable: {e}"))?;
            let identities = agent
                .request_identities()
                .await
                .map_err(|e| anyhow!("ssh-agent identities failed: {e}"))?;
            let mut ok = false;
            for identity in identities {
                if let AgentIdentity::PublicKey { key, .. } = identity {
                    match handle
                        .authenticate_publickey_with(host.user.clone(), key, None, &mut agent)
                        .await
                    {
                        Ok(result) if result.success() => {
                            ok = true;
                            break;
                        }
                        _ => continue,
                    }
                }
            }
            if !ok {
                bail!("ssh-agent authentication failed");
            }
        }
    }
    Ok(())
}

pub async fn connect(
    host: &Host,
    key: Option<&SshKeyRecord>,
    known: &[KnownHost],
    app_tx: mpsc::UnboundedSender<AppEvent>,
    remote_forward_target: Option<RemoteForwardTarget>,
) -> Result<Arc<Handle<SshHandler>>> {
    let mut cfg = client::Config::default();
    cfg.inactivity_timeout = None;
    cfg.keepalive_interval = Some(Duration::from_secs(30));
    cfg.keepalive_max = 3;
    cfg.nodelay = true;
    let config = Arc::new(cfg);
    let handler = SshHandler {
        app_tx,
        host_label: host.label.clone(),
        address: host.address.clone(),
        port: host.port,
        known: known.to_vec(),
        remote_forward_target,
    };
    let mut handle = client::connect(config, (host.address.as_str(), host.port), handler)
        .await
        .map_err(|e| anyhow!("connect {}:{} failed: {e}", host.address, host.port))?;
    authenticate(&mut handle, host, key).await?;
    Ok(Arc::new(handle))
}

pub fn spawn_terminal(
    tab_id: u64,
    mut host: Host,
    mut key: Option<SshKeyRecord>,
    known: Vec<KnownHost>,
    app_tx: mpsc::UnboundedSender<AppEvent>,
    cols: u16,
    rows: u16,
) -> (mpsc::UnboundedSender<TerminalCmd>, AbortHandle) {
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<TerminalCmd>();
    let join = tokio::spawn(async move {
        let _ = app_tx.send(AppEvent::TerminalStatus {
            tab_id,
            message: format!(
                "connecting to {}@{}:{}...",
                host.user, host.address, host.port
            ),
        });
        let connected = connect(&host, key.as_ref(), &known, app_tx.clone(), None).await;
        if let Some(password) = &mut host.password {
            password.zeroize();
        }
        if let Some(key) = &mut key {
            key.private_key.zeroize();
            if let Some(passphrase) = &mut key.passphrase {
                passphrase.zeroize();
            }
        }
        let handle = match connected {
            Ok(h) => h,
            Err(e) => {
                let _ = app_tx.send(AppEvent::TerminalError {
                    tab_id,
                    message: format!("{e:#}"),
                });
                return;
            }
        };
        let mut channel = match handle.channel_open_session().await {
            Ok(c) => c,
            Err(e) => {
                let _ = app_tx.send(AppEvent::TerminalError {
                    tab_id,
                    message: format!("open channel failed: {e}"),
                });
                return;
            }
        };
        if let Err(e) = channel
            .request_pty(false, "xterm-256color", cols as u32, rows as u32, 0, 0, &[])
            .await
        {
            let _ = app_tx.send(AppEvent::TerminalError {
                tab_id,
                message: format!("request pty failed: {e}"),
            });
            return;
        }
        if let Err(e) = channel.request_shell(true).await {
            let _ = app_tx.send(AppEvent::TerminalError {
                tab_id,
                message: format!("request shell failed: {e}"),
            });
            return;
        }
        let _ = app_tx.send(AppEvent::TerminalStatus {
            tab_id,
            message: String::new(),
        });
        loop {
            tokio::select! {
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(TerminalCmd::Data(bytes)) => {
                            if channel.data_bytes(bytes).await.is_err() { break; }
                        }
                        Some(TerminalCmd::Resize(c, r)) => {
                            let _ = channel.window_change(c as u32, r as u32, 0, 0).await;
                        }
                        Some(TerminalCmd::Close) | None => {
                            let _ = channel.eof().await;
                            let _ = channel.close().await;
                            break;
                        }
                    }
                }
                msg = channel.wait() => {
                    match msg {
                        Some(ChannelMsg::Data { data }) => {
                            let _ = app_tx.send(AppEvent::TerminalData { tab_id, data: data.to_vec() });
                        }
                        Some(ChannelMsg::ExtendedData { data, .. }) => {
                            let _ = app_tx.send(AppEvent::TerminalData { tab_id, data: data.to_vec() });
                        }
                        Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
        let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
        let _ = app_tx.send(AppEvent::TerminalClosed { tab_id });
    });
    (cmd_tx, join.abort_handle())
}
