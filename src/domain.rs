//! Pure domain rules shared by the TUI, network boundary, and tests.

use anyhow::{Result, bail};

use crate::model::{KnownHost, Tunnel, TunnelKind, VaultData};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKeyVerdict {
    Trusted,
    Unknown,
    Mismatch,
}

pub fn visible_host_indices(
    data: &VaultData,
    selected_folder: Option<&str>,
    filter: &str,
) -> Vec<usize> {
    let q = filter.to_lowercase();
    data.hosts
        .iter()
        .enumerate()
        .filter(|(_, h)| {
            if let Some(folder) = selected_folder
                && h.folder_id.as_deref() != Some(folder)
            {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            h.label.to_lowercase().contains(&q)
                || h.address.to_lowercase().contains(&q)
                || h.user.to_lowercase().contains(&q)
                || h.tags.iter().any(|t| t.to_lowercase().contains(&q))
        })
        .map(|(i, _)| i)
        .collect()
}

pub fn parse_tags(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in s.split(',') {
        let t = part.trim();
        if !t.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    }
    out
}

pub fn parse_port(s: &str, allow_zero: bool) -> Result<u16> {
    let n: u32 = s
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid port '{s}'"))?;
    if n == 0 && !allow_zero {
        bail!("port must be 1-65535");
    }
    if n > 65535 {
        bail!("port must be 1-65535");
    }
    Ok(n as u16)
}

pub fn host_key_verdict(
    known: &[KnownHost],
    address: &str,
    port: u16,
    key_type: &str,
    fingerprint: &str,
) -> HostKeyVerdict {
    let same_key: Vec<&KnownHost> = known
        .iter()
        .filter(|k| k.address == address && k.port == port && k.key_type == key_type)
        .collect();
    if same_key.iter().any(|k| k.fingerprint == fingerprint) {
        HostKeyVerdict::Trusted
    } else if !same_key.is_empty() {
        HostKeyVerdict::Mismatch
    } else {
        HostKeyVerdict::Unknown
    }
}

pub fn trust_known_host(known: &mut Vec<KnownHost>, new: KnownHost) {
    known.retain(|k| {
        !(k.address == new.address && k.port == new.port && k.key_type == new.key_type)
    });
    known.push(new);
}

pub fn validate_tunnel(tunnel: &Tunnel, hosts: &[crate::model::Host]) -> Result<()> {
    if tunnel.name.trim().is_empty() {
        bail!("tunnel name is required");
    }
    if !hosts.iter().any(|h| h.id == tunnel.host_id) {
        bail!("selected host no longer exists");
    }
    if tunnel.bind_addr.trim().is_empty() {
        bail!("bind address is required");
    }
    if matches!(tunnel.kind, TunnelKind::Local | TunnelKind::Remote) {
        if tunnel.target_host.trim().is_empty() {
            bail!("target host is required");
        }
        if tunnel.target_port == 0 {
            bail!("target port is required");
        }
    }
    Ok(())
}

pub fn tunnel_route(tunnel: &Tunnel) -> String {
    match tunnel.kind {
        TunnelKind::Dynamic => format!("socks5 {}:{}", tunnel.bind_addr, tunnel.bind_port),
        _ => format!(
            "{}:{} -> {}:{}",
            tunnel.bind_addr, tunnel.bind_port, tunnel.target_host, tunnel.target_port
        ),
    }
}
