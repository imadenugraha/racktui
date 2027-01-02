use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VaultData {
    #[serde(default)]
    pub hosts: Vec<Host>,
    #[serde(default)]
    pub folders: Vec<Folder>,
    #[serde(default)]
    pub keys: Vec<SshKeyRecord>,
    #[serde(default)]
    pub tunnels: Vec<Tunnel>,
    #[serde(default)]
    pub known_hosts: Vec<KnownHost>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Host {
    pub id: String,
    pub label: String,
    pub address: String,
    pub port: u16,
    pub user: String,
    pub auth: AuthMethod,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub key_id: Option<String>,
    #[serde(default)]
    pub folder_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl Drop for Host {
    fn drop(&mut self) {
        self.id.zeroize();
        self.label.zeroize();
        self.address.zeroize();
        self.user.zeroize();
        if let Some(password) = &mut self.password {
            password.zeroize();
        }
        if let Some(key_id) = &mut self.key_id {
            key_id.zeroize();
        }
        if let Some(folder_id) = &mut self.folder_id {
            folder_id.zeroize();
        }
        for tag in &mut self.tags {
            tag.zeroize();
        }
    }
}

impl Host {
    pub fn new(label: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            label,
            address: String::new(),
            port: 22,
            user: String::new(),
            auth: AuthMethod::Key,
            password: None,
            key_id: None,
            folder_id: None,
            tags: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMethod {
    Key,
    Password,
    Agent,
}

impl AuthMethod {
    pub fn label(self) -> &'static str {
        match self {
            AuthMethod::Key => "key",
            AuthMethod::Password => "password",
            AuthMethod::Agent => "agent",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folder {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<String>,
}

impl Folder {
    pub fn new(name: String, parent_id: Option<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            parent_id,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshKeyRecord {
    pub id: String,
    pub name: String,
    pub algorithm: String,
    pub private_key: String,
    pub public_key: String,
    #[serde(default)]
    pub passphrase: Option<String>,
}

impl Drop for SshKeyRecord {
    fn drop(&mut self) {
        self.id.zeroize();
        self.name.zeroize();
        self.algorithm.zeroize();
        self.private_key.zeroize();
        self.public_key.zeroize();
        if let Some(passphrase) = &mut self.passphrase {
            passphrase.zeroize();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelKind {
    Local,
    Remote,
    Dynamic,
}

impl TunnelKind {
    pub fn label(self) -> &'static str {
        match self {
            TunnelKind::Local => "local",
            TunnelKind::Remote => "remote",
            TunnelKind::Dynamic => "dynamic",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tunnel {
    pub id: String,
    pub name: String,
    pub host_id: String,
    pub kind: TunnelKind,
    pub bind_addr: String,
    pub bind_port: u16,
    #[serde(default)]
    pub target_host: String,
    #[serde(default)]
    pub target_port: u16,
}

impl Tunnel {
    pub fn new(name: String, host_id: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            host_id,
            kind: TunnelKind::Local,
            bind_addr: "127.0.0.1".into(),
            bind_port: 8080,
            target_host: "127.0.0.1".into(),
            target_port: 80,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownHost {
    pub address: String,
    pub port: u16,
    pub key_type: String,
    pub fingerprint: String,
}

impl Drop for VaultData {
    fn drop(&mut self) {
        for h in &mut self.hosts {
            h.id.zeroize();
            h.label.zeroize();
            h.address.zeroize();
            h.user.zeroize();
            if let Some(p) = &mut h.password {
                p.zeroize();
            }
            if let Some(k) = &mut h.key_id {
                k.zeroize();
            }
            if let Some(f) = &mut h.folder_id {
                f.zeroize();
            }
            for t in &mut h.tags {
                t.zeroize();
            }
        }
        for f in &mut self.folders {
            f.id.zeroize();
            f.name.zeroize();
            if let Some(p) = &mut f.parent_id {
                p.zeroize();
            }
        }
        for k in &mut self.keys {
            k.id.zeroize();
            k.name.zeroize();
            k.algorithm.zeroize();
            k.private_key.zeroize();
            k.public_key.zeroize();
            if let Some(p) = &mut k.passphrase {
                p.zeroize();
            }
        }
        for t in &mut self.tunnels {
            t.id.zeroize();
            t.name.zeroize();
            t.host_id.zeroize();
            t.bind_addr.zeroize();
            t.target_host.zeroize();
        }
        for k in &mut self.known_hosts {
            k.address.zeroize();
            k.key_type.zeroize();
            k.fingerprint.zeroize();
        }
    }
}
