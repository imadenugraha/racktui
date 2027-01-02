#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::net::SocketAddr;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use racktui::clipboard::{ClipboardBackend, Clock};
use russh::keys::{Algorithm, HashAlg, PrivateKey};
use russh::server::{Auth, Msg, Server as _, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{
    Attrs, Data, File as SftpFile, FileAttributes, Handle, Name, OpenFlags, SftpHandle, Status,
    StatusCode, Version,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn read_repo_file(relative: &str) -> String {
    let path = repo_root().join(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

pub fn assert_actions_pinned(workflow: &str, minimum: usize) {
    let mut uses_refs = Vec::new();
    for line in workflow.lines() {
        let trimmed = line.trim();
        let rest = trimmed
            .strip_prefix("- uses:")
            .or_else(|| trimmed.strip_prefix("uses:"));
        if let Some(rest) = rest {
            let reference = rest.split('#').next().unwrap().trim();
            uses_refs.push(reference.to_string());
        }
    }
    assert!(
        uses_refs.len() >= minimum,
        "expected at least {minimum} pinned action references, found {uses_refs:?}"
    );
    for reference in uses_refs {
        let (_, pin) = reference
            .split_once('@')
            .unwrap_or_else(|| panic!("action reference is not pinned: {reference}"));
        assert_eq!(pin.len(), 40, "action pin is not a full SHA: {reference}");
        assert!(
            pin.chars().all(|character| character.is_ascii_hexdigit()),
            "action pin is not hex: {reference}"
        );
    }
}

pub struct NoClipboard;

impl ClipboardBackend for NoClipboard {
    fn is_available(&self) -> bool {
        false
    }

    fn write(&self, _text: &str) -> Result<(), String> {
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Clone)]
pub struct FakeClock {
    base: Instant,
    elapsed: Arc<Mutex<Duration>>,
}

impl FakeClock {
    pub fn new() -> Self {
        Self {
            base: Instant::now(),
            elapsed: Arc::new(Mutex::new(Duration::ZERO)),
        }
    }

    pub fn advance(&self, by: Duration) {
        let mut elapsed = self.elapsed.lock().unwrap();
        *elapsed += by;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.base + *self.elapsed.lock().unwrap()
    }
}

#[derive(Default)]
pub struct Gate {
    entered: AtomicUsize,
    released: Mutex<bool>,
    cv: Condvar,
}

impl Gate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn wait(&self) {
        self.entered.fetch_add(1, Ordering::SeqCst);
        let mut released = self.released.lock().unwrap();
        while !*released {
            released = self.cv.wait(released).unwrap();
        }
    }

    pub fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.cv.notify_all();
    }
}

pub struct FakeBackend {
    available: AtomicBool,
    fail_write: AtomicBool,
    write_gate: Mutex<Option<Arc<Gate>>>,
    read_gate: Mutex<Option<Arc<Gate>>>,
    clear_gate: Mutex<Option<Arc<Gate>>>,
    writes_started: AtomicUsize,
    reads_started: AtomicUsize,
    content: Mutex<Option<String>>,
    writes: Mutex<Vec<String>>,
    clears: AtomicUsize,
}

impl FakeBackend {
    pub fn available() -> Arc<Self> {
        Arc::new(Self {
            available: AtomicBool::new(true),
            fail_write: AtomicBool::new(false),
            write_gate: Mutex::new(None),
            read_gate: Mutex::new(None),
            clear_gate: Mutex::new(None),
            writes_started: AtomicUsize::new(0),
            reads_started: AtomicUsize::new(0),
            content: Mutex::new(None),
            writes: Mutex::new(Vec::new()),
            clears: AtomicUsize::new(0),
        })
    }

    pub fn unavailable() -> Arc<Self> {
        let backend = Self::available();
        backend.available.store(false, Ordering::SeqCst);
        backend
    }

    pub fn writes(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }

    pub fn clear_count(&self) -> usize {
        self.clears.load(Ordering::SeqCst)
    }

    pub fn set_available(&self, available: bool) {
        self.available.store(available, Ordering::SeqCst);
    }

    pub fn set_fail_write(&self, fail: bool) {
        self.fail_write.store(fail, Ordering::SeqCst);
    }

    pub fn set_content(&self, content: Option<&str>) {
        *self.content.lock().unwrap() = content.map(str::to_owned);
    }

    pub fn block_writes(&self) -> Arc<Gate> {
        let gate = Gate::new();
        *self.write_gate.lock().unwrap() = Some(gate.clone());
        gate
    }

    pub fn block_reads(&self) -> Arc<Gate> {
        let gate = Gate::new();
        *self.read_gate.lock().unwrap() = Some(gate.clone());
        gate
    }

    pub fn block_clears(&self) -> Arc<Gate> {
        let gate = Gate::new();
        *self.clear_gate.lock().unwrap() = Some(gate.clone());
        gate
    }

    pub fn wait_write_started(&self) -> bool {
        wait_until(|| self.writes_started.load(Ordering::SeqCst) > 0)
    }

    pub fn wait_read_started(&self) -> bool {
        wait_until(|| self.reads_started.load(Ordering::SeqCst) > 0)
    }

    pub fn content(&self) -> Option<String> {
        self.content.lock().unwrap().clone()
    }
}

impl ClipboardBackend for FakeBackend {
    fn is_available(&self) -> bool {
        self.available.load(Ordering::SeqCst)
    }

    fn write(&self, text: &str) -> Result<(), String> {
        self.writes_started.fetch_add(1, Ordering::SeqCst);
        let gate = self.write_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.wait();
        }
        if self.fail_write.load(Ordering::SeqCst) {
            return Err("write failed".into());
        }
        self.writes.lock().unwrap().push(text.to_owned());
        *self.content.lock().unwrap() = Some(text.to_owned());
        Ok(())
    }

    fn read(&self) -> Result<String, String> {
        self.reads_started.fetch_add(1, Ordering::SeqCst);
        let gate = self.read_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.wait();
        }
        self.content
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "clipboard empty".to_string())
    }

    fn clear(&self) -> Result<(), String> {
        let gate = self.clear_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.wait();
        }
        self.clears.fetch_add(1, Ordering::SeqCst);
        *self.content.lock().unwrap() = None;
        Ok(())
    }
}

pub fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[derive(Clone)]
struct FakeSshServer {
    root: PathBuf,
    forward_result: Arc<Mutex<Option<Vec<u8>>>>,
    forward_requests: Arc<Mutex<Vec<(String, u32)>>>,
}

impl russh::server::Server for FakeSshServer {
    type Handler = FakeSession;

    fn new_client(&mut self, _: Option<SocketAddr>) -> Self::Handler {
        FakeSession {
            channels: HashMap::new(),
            sftp_channels: HashSet::new(),
            root: self.root.clone(),
            forward_result: self.forward_result.clone(),
            forward_requests: self.forward_requests.clone(),
        }
    }
}

struct FakeSession {
    channels: HashMap<ChannelId, Channel<Msg>>,
    sftp_channels: HashSet<ChannelId>,
    root: PathBuf,
    forward_result: Arc<Mutex<Option<Vec<u8>>>>,
    forward_requests: Arc<Mutex<Vec<(String, u32)>>>,
}

impl russh::server::Handler for FakeSession {
    type Error = anyhow::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        if user == "tester" && password == "secret" {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::Reject {
                proceed_with_methods: None,
                partial_success: false,
            })
        }
    }

    async fn auth_publickey(
        &mut self,
        _user: &str,
        _key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: russh::server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _col_width: u32,
        _row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        let _ = session.data(channel, b"SHELL_READY\r\n$ ".to_vec());
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        channel: ChannelId,
        _col_width: u32,
        _row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if self.sftp_channels.contains(&channel) || !self.channels.contains_key(&channel) {
            return Ok(());
        }
        let mut out = b"ECHO:".to_vec();
        out.extend_from_slice(data);
        let _ = session.data(channel, out);
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel_id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if name == "sftp" {
            self.sftp_channels.insert(channel_id);
            let Some(channel) = self.channels.remove(&channel_id) else {
                return Ok(());
            };
            session.channel_success(channel_id)?;
            let handler = FakeSftp::new(self.root.clone());
            russh_sftp::server::run(channel.into_stream(), handler).await;
        } else {
            session.channel_failure(channel_id)?;
        }
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: russh::server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        let host = host_to_connect.to_string();
        tokio::spawn(async move {
            if let Ok(mut tcp) =
                tokio::net::TcpStream::connect((host.as_str(), port_to_connect as u16)).await
            {
                let mut stream = channel.into_stream();
                let _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream).await;
            }
        });
        Ok(())
    }

    async fn tcpip_forward(
        &mut self,
        address: &str,
        port: &mut u32,
        session: &mut Session,
    ) -> Result<bool, Self::Error> {
        let handle = session.handle();
        let port_value = *port;
        let address = address.to_string();
        self.forward_requests
            .lock()
            .unwrap()
            .push((address.clone(), port_value));
        let result = self.forward_result.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            match handle
                .channel_open_forwarded_tcpip("127.0.0.1", port_value, "127.0.0.1", 12345)
                .await
            {
                Ok(mut ch) => {
                    let _ = ch.data_bytes(b"remotetest".to_vec()).await;
                    while let Some(msg) = ch.wait().await {
                        if let russh::ChannelMsg::Data { data } = msg {
                            *result.lock().unwrap() = Some(data.to_vec());
                            break;
                        }
                    }
                }
                Err(e) => {
                    *result.lock().unwrap() = Some(format!("ERR {e}").into_bytes());
                }
            }
        });
        Ok(true)
    }
}

struct FakeSftp {
    root: PathBuf,
    next: u64,
    files: HashMap<String, File>,
    dirs: HashMap<String, (Vec<SftpFile>, bool)>,
}

impl FakeSftp {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            next: 1,
            files: HashMap::new(),
            dirs: HashMap::new(),
        }
    }

    fn resolve(&self, p: &str) -> PathBuf {
        let mut out = PathBuf::new();
        for part in p.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    out.pop();
                }
                x => out.push(x),
            }
        }
        self.root.join(out)
    }

    fn abs(&self, p: &str) -> String {
        let mut parts: Vec<&str> = Vec::new();
        for part in p.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                x => parts.push(x),
            }
        }
        format!("/{}", parts.join("/"))
    }

    fn attrs(meta: &std::fs::Metadata) -> FileAttributes {
        let is_dir = meta.is_dir();
        FileAttributes {
            size: Some(meta.len()),
            permissions: Some(if is_dir { 0o040755 } else { 0o100644 }),
            ..Default::default()
        }
    }

    fn ok(id: u32) -> Status {
        Status {
            id,
            status_code: StatusCode::Ok,
            error_message: "Ok".into(),
            language_tag: "en-US".into(),
        }
    }
}

impl russh_sftp::server::Handler for FakeSftp {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<Version, Self::Error> {
        Ok(Version::new())
    }

    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, Self::Error> {
        Ok(Name {
            id,
            files: vec![SftpFile::dummy(self.abs(&path))],
        })
    }

    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        let meta = std::fs::metadata(self.resolve(&path)).map_err(|_| StatusCode::NoSuchFile)?;
        Ok(Attrs {
            id,
            attrs: Self::attrs(&meta),
        })
    }

    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        self.stat(id, path).await
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        let key = String::from_utf8_lossy(handle.as_bytes()).to_string();
        let file = self.files.get(&key).ok_or(StatusCode::NoSuchFile)?;
        let meta = file.metadata().map_err(|_| StatusCode::Failure)?;
        Ok(Attrs {
            id,
            attrs: Self::attrs(&meta),
        })
    }

    async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, Self::Error> {
        let real = self.resolve(&path);
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&real).map_err(|_| StatusCode::NoSuchFile)? {
            let entry = entry.map_err(|_| StatusCode::Failure)?;
            let meta = entry.metadata().map_err(|_| StatusCode::Failure)?;
            let filename = entry.file_name().to_string_lossy().to_string();
            files.push(SftpFile::new(filename, Self::attrs(&meta)));
        }
        let handle = format!("dir:{}", self.next);
        self.next += 1;
        self.dirs.insert(handle.clone(), (files, false));
        Ok(Handle {
            id,
            handle: handle.into(),
        })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
        let key = String::from_utf8_lossy(handle.as_bytes()).to_string();
        let Some((files, sent)) = self.dirs.get_mut(&key) else {
            return Err(StatusCode::NoSuchFile);
        };
        if *sent {
            return Err(StatusCode::Eof);
        }
        *sent = true;
        Ok(Name {
            id,
            files: std::mem::take(files),
        })
    }

    async fn open(
        &mut self,
        id: u32,
        filename: String,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let real = self.resolve(&filename);
        let mut opts = OpenOptions::new();
        opts.read(pflags.contains(OpenFlags::READ));
        opts.write(pflags.contains(OpenFlags::WRITE));
        opts.create(pflags.contains(OpenFlags::CREATE));
        opts.truncate(pflags.contains(OpenFlags::TRUNCATE));
        if let Some(parent) = real.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let file = opts.open(&real).map_err(|_| StatusCode::NoSuchFile)?;
        let handle = format!("file:{}", self.next);
        self.next += 1;
        self.files.insert(handle.clone(), file);
        Ok(Handle {
            id,
            handle: handle.into(),
        })
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
        let key = String::from_utf8_lossy(handle.as_bytes()).to_string();
        self.files.remove(&key);
        self.dirs.remove(&key);
        Ok(Self::ok(id))
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let key = String::from_utf8_lossy(handle.as_bytes()).to_string();
        let file = self.files.get(&key).ok_or(StatusCode::NoSuchFile)?;
        let mut buf = vec![0u8; len as usize];
        let n = file
            .read_at(&mut buf, offset)
            .map_err(|_| StatusCode::Failure)?;
        if n == 0 {
            return Err(StatusCode::Eof);
        }
        buf.truncate(n);
        Ok(Data { id, data: buf })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        let key = String::from_utf8_lossy(handle.as_bytes()).to_string();
        let file = self.files.get(&key).ok_or(StatusCode::NoSuchFile)?;
        file.write_all_at(&data, offset)
            .map_err(|_| StatusCode::Failure)?;
        Ok(Self::ok(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: String,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        std::fs::create_dir(self.resolve(&path)).map_err(|_| StatusCode::Failure)?;
        Ok(Self::ok(id))
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
        std::fs::remove_dir(self.resolve(&path)).map_err(|_| StatusCode::Failure)?;
        Ok(Self::ok(id))
    }

    async fn remove(&mut self, id: u32, filename: String) -> Result<Status, Self::Error> {
        std::fs::remove_file(self.resolve(&filename)).map_err(|_| StatusCode::Failure)?;
        Ok(Self::ok(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: String,
        newpath: String,
    ) -> Result<Status, Self::Error> {
        std::fs::rename(self.resolve(&oldpath), self.resolve(&newpath))
            .map_err(|_| StatusCode::Failure)?;
        Ok(Self::ok(id))
    }
}

pub struct FakeServer {
    pub port: u16,
    pub fingerprint: String,
    pub root: PathBuf,
    pub forward_result: Arc<Mutex<Option<Vec<u8>>>>,
    pub forward_requests: Arc<Mutex<Vec<(String, u32)>>>,
    task: JoinHandle<()>,
    _root_guard: TempDir,
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeServer {
    pub async fn start() -> anyhow::Result<Self> {
        let root_guard = TempDir::new("ssh-server-root");
        let root = root_guard.path.clone();
        std::fs::write(root.join("hello.txt"), b"hello remote")?;

        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
        let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();

        let mut config = russh::server::Config::default();
        config.keys = vec![key];
        config.auth_rejection_time = Duration::from_millis(30);
        config.auth_rejection_time_initial = Some(Duration::ZERO);
        config.inactivity_timeout = Some(Duration::from_secs(30));

        let forward_result = Arc::new(Mutex::new(None));
        let forward_requests = Arc::new(Mutex::new(Vec::new()));
        let mut server = FakeSshServer {
            root: root.clone(),
            forward_result: forward_result.clone(),
            forward_requests: forward_requests.clone(),
        };
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let task = tokio::spawn(async move {
            let _ = server.run_on_socket(Arc::new(config), &listener).await;
        });

        Ok(Self {
            port,
            fingerprint,
            root,
            forward_result,
            forward_requests,
            task,
            _root_guard: root_guard,
        })
    }

    pub fn known_host(&self) -> racktui::model::KnownHost {
        racktui::model::KnownHost {
            address: "127.0.0.1".into(),
            port: self.port,
            key_type: "ssh-ed25519".into(),
            fingerprint: self.fingerprint.clone(),
        }
    }

    pub fn host(&self, password: &str) -> racktui::model::Host {
        let mut host = racktui::model::Host::new("fake-host".into());
        host.address = "127.0.0.1".into();
        host.port = self.port;
        host.user = "tester".into();
        host.auth = racktui::model::AuthMethod::Password;
        host.password = Some(password.into());
        host
    }
}

pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "racktui-boundary-{}-{}-{}",
            name,
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub async fn spawn_echo_server() -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                loop {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let mut out = b"echo:".to_vec();
                            out.extend_from_slice(&buf[..n]);
                            if sock.write_all(&out).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        }
    });
    (addr, task)
}
