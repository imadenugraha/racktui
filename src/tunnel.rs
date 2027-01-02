use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use russh::client::Handle;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{AbortHandle, JoinSet};

use crate::model::{Host, KnownHost, SshKeyRecord, Tunnel, TunnelKind};
use crate::ssh::{self, RemoteForwardTarget, SshHandler};
use crate::ui_events::{AppEvent, EventTx};

pub fn spawn_tunnel(
    tunnel: Tunnel,
    host: Host,
    key: Option<SshKeyRecord>,
    known: Vec<KnownHost>,
    tx: EventTx,
) -> AbortHandle {
    let join = tokio::spawn(async move {
        let result = run_tunnel(&tunnel, host, key, known, tx.clone()).await;
        if let Err(e) = result {
            let _ = tx.send(AppEvent::TunnelStatus {
                id: tunnel.id.clone(),
                running: false,
                message: format!("{e:#}"),
            });
        }
    });
    join.abort_handle()
}

async fn run_tunnel(
    tunnel: &Tunnel,
    host: Host,
    key: Option<SshKeyRecord>,
    known: Vec<KnownHost>,
    tx: EventTx,
) -> Result<()> {
    let remote_target = if tunnel.kind == TunnelKind::Remote {
        Some(RemoteForwardTarget {
            host: tunnel.target_host.clone(),
            port: tunnel.target_port,
        })
    } else {
        None
    };
    let handle = ssh::connect(&host, key.as_ref(), &known, tx.clone(), remote_target).await?;
    drop(key);
    drop(host);
    match tunnel.kind {
        TunnelKind::Remote => {
            let addr = if tunnel.bind_addr.is_empty() {
                "127.0.0.1".to_string()
            } else {
                tunnel.bind_addr.clone()
            };
            let actual = handle
                .tcpip_forward(addr.clone(), tunnel.bind_port as u32)
                .await
                .map_err(|e| anyhow!("remote forward request failed: {e}"))?;
            let port = if tunnel.bind_port == 0 {
                actual
            } else {
                tunnel.bind_port as u32
            };
            let _ = tx.send(AppEvent::TunnelStatus {
                id: tunnel.id.clone(),
                running: true,
                message: format!(
                    "remote {addr}:{port} -> {}:{}",
                    tunnel.target_host, tunnel.target_port
                ),
            });
            std::future::pending::<()>().await;
            Ok(())
        }
        TunnelKind::Local => {
            let listener = TcpListener::bind((tunnel.bind_addr.as_str(), tunnel.bind_port))
                .await
                .with_context(|| format!("bind {}:{}", tunnel.bind_addr, tunnel.bind_port))?;
            let local = listener.local_addr()?;
            let _ = tx.send(AppEvent::TunnelStatus {
                id: tunnel.id.clone(),
                running: true,
                message: format!(
                    "local {local} -> {}:{}",
                    tunnel.target_host, tunnel.target_port
                ),
            });
            accept_local(
                listener,
                handle,
                tunnel.target_host.clone(),
                tunnel.target_port,
            )
            .await;
            Ok(())
        }
        TunnelKind::Dynamic => {
            let listener = TcpListener::bind((tunnel.bind_addr.as_str(), tunnel.bind_port))
                .await
                .with_context(|| format!("bind {}:{}", tunnel.bind_addr, tunnel.bind_port))?;
            let local = listener.local_addr()?;
            let _ = tx.send(AppEvent::TunnelStatus {
                id: tunnel.id.clone(),
                running: true,
                message: format!("socks5 {local}"),
            });
            accept_dynamic(listener, handle).await;
            Ok(())
        }
    }
}

async fn accept_local(
    listener: TcpListener,
    handle: Arc<Handle<SshHandler>>,
    target_host: String,
    target_port: u16,
) {
    let mut set = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((mut tcp, peer)) = accepted else { break };
                let handle = handle.clone();
                let target_host = target_host.clone();
                set.spawn(async move {
                    if let Ok(channel) = handle
                        .channel_open_direct_tcpip(target_host, target_port as u32, "127.0.0.1", peer.port() as u32)
                        .await
                    {
                        let mut stream = channel.into_stream();
                        let _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream).await;
                    }
                });
            }
            Some(_) = set.join_next() => {}
        }
    }
}

async fn accept_dynamic(listener: TcpListener, handle: Arc<Handle<SshHandler>>) {
    let mut set = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((tcp, _)) = accepted else { break };
                let handle = handle.clone();
                set.spawn(async move {
                    let _ = handle_socks(tcp, handle).await;
                });
            }
            Some(_) = set.join_next() => {}
        }
    }
}

async fn handle_socks(mut tcp: TcpStream, handle: Arc<Handle<SshHandler>>) -> Result<()> {
    let mut head = [0u8; 2];
    tcp.read_exact(&mut head).await?;
    if head[0] != 5 {
        bail!("not socks5");
    }
    let mut methods = vec![0u8; head[1] as usize];
    tcp.read_exact(&mut methods).await?;
    tcp.write_all(&[5, 0]).await?;
    let mut req = [0u8; 4];
    tcp.read_exact(&mut req).await?;
    if req[0] != 5 || req[1] != 1 {
        let _ = tcp.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await;
        bail!("unsupported socks command");
    }
    let host = match req[3] {
        1 => {
            let mut raw = [0u8; 4];
            tcp.read_exact(&mut raw).await?;
            Ipv4Addr::from(raw).to_string()
        }
        3 => {
            let mut len = [0u8; 1];
            tcp.read_exact(&mut len).await?;
            let mut raw = vec![0u8; len[0] as usize];
            tcp.read_exact(&mut raw).await?;
            String::from_utf8(raw)?
        }
        4 => {
            let mut raw = [0u8; 16];
            tcp.read_exact(&mut raw).await?;
            Ipv6Addr::from(raw).to_string()
        }
        _ => {
            let _ = tcp.write_all(&[5, 8, 0, 1, 0, 0, 0, 0, 0, 0]).await;
            bail!("bad address type");
        }
    };
    let mut port_raw = [0u8; 2];
    tcp.read_exact(&mut port_raw).await?;
    let port = u16::from_be_bytes(port_raw);
    let channel = match handle
        .channel_open_direct_tcpip(host, port as u32, "127.0.0.1", 0)
        .await
    {
        Ok(c) => c,
        Err(e) => {
            let _ = tcp.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await;
            bail!("direct tcpip failed: {e}");
        }
    };
    tcp.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    let mut stream = channel.into_stream();
    tokio::io::copy_bidirectional(&mut tcp, &mut stream).await?;
    Ok(())
}
