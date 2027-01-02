use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::support::{FakeServer, TempDir, spawn_echo_server};
use racktui::model::TunnelKind;
use racktui::sftp::{self, SftpOp};
use racktui::ssh;
use racktui::tunnel;
use racktui::ui_events::{AppEvent, TerminalCmd};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::timeout;

async fn recv_event(rx: &mut UnboundedReceiver<AppEvent>) -> AppEvent {
    timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("timed out waiting for AppEvent")
        .expect("event channel closed")
}

#[tokio::test]
async fn sftp_disconnect_closes_ssh_handle() {
    let server = FakeServer::start().await.unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let handle = ssh::connect(
        &server.host("secret"),
        None,
        &[server.known_host()],
        tx,
        None,
    )
    .await
    .unwrap();
    assert!(!handle.is_closed());
    sftp::spawn_disconnect(handle.clone());
    timeout(Duration::from_secs(2), async {
        while !handle.is_closed() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("handle did not close after sftp disconnect");
}

#[tokio::test]
async fn sftp_reconnect_disconnects_old_handle_before_connect() {
    let server = FakeServer::start().await.unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let old = ssh::connect(
        &server.host("secret"),
        None,
        &[server.known_host()],
        tx.clone(),
        None,
    )
    .await
    .unwrap();
    assert!(!old.is_closed());

    let host = server.host("secret");
    let host_id = host.id.clone();
    sftp::spawn_connect(
        2,
        Some(old.clone()),
        host,
        None,
        vec![server.known_host()],
        tx,
    );

    loop {
        if let AppEvent::SftpConnected {
            session_id,
            host_id: got_host_id,
            result,
        } = recv_event(&mut rx).await
        {
            assert_eq!(session_id, 2);
            assert_eq!(got_host_id, host_id);
            let new = result.expect("new sftp connect failed");
            assert!(
                old.is_closed(),
                "old handle must be closed before new SftpConnected"
            );
            assert!(!new.is_closed());
            sftp::spawn_disconnect(new);
            break;
        }
    }
}

#[tokio::test]
async fn password_auth_connect_and_wrong_password_rejected() {
    let server = FakeServer::start().await.unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

    let ok = ssh::connect(
        &server.host("secret"),
        None,
        &[server.known_host()],
        tx.clone(),
        None,
    )
    .await;
    assert!(ok.is_ok());

    let bad = ssh::connect(
        &server.host("wrong"),
        None,
        &[server.known_host()],
        tx,
        None,
    )
    .await;
    assert!(bad.is_err());
}

#[tokio::test]
async fn private_key_auth_connect() {
    use racktui::model::{AuthMethod, SshKeyRecord};
    use russh::keys::ssh_key::LineEnding;
    use russh::keys::{Algorithm, PrivateKey};

    let server = FakeServer::start().await.unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let record = SshKeyRecord {
        id: "key-1".into(),
        name: "test-key".into(),
        algorithm: key.algorithm().to_string(),
        private_key: key.to_openssh(LineEnding::LF).unwrap().to_string(),
        public_key: key.public_key().to_openssh().unwrap(),
        passphrase: None,
    };
    let mut host = server.host("");
    host.auth = AuthMethod::Key;
    host.password = None;
    host.key_id = Some(record.id.clone());

    let handle = ssh::connect(&host, Some(&record), &[server.known_host()], tx, None).await;
    assert!(handle.is_ok());
}

#[tokio::test]
async fn unknown_host_key_prompt_accept_reject_and_known_host() {
    let server = FakeServer::start().await.unwrap();

    // Unknown host, accepted.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let host = server.host("secret");
    let tx_task = tx.clone();
    let task = tokio::spawn(async move { ssh::connect(&host, None, &[], tx_task, None).await });
    match recv_event(&mut rx).await {
        AppEvent::HostKeyPrompt {
            host_label,
            address,
            port,
            key_type,
            fingerprint,
            trusted_fingerprint,
            mismatch,
            reply,
            ..
        } => {
            assert_eq!(host_label, "fake-host");
            assert_eq!(address, "127.0.0.1");
            assert_eq!(port, server.port);
            assert_eq!(key_type, server.known_host().key_type);
            assert_eq!(fingerprint, server.fingerprint);
            assert_eq!(trusted_fingerprint, None);
            assert!(!mismatch);
            reply.send(true).unwrap();
        }
        _ => panic!("expected HostKeyPrompt"),
    }
    assert!(task.await.unwrap().is_ok());

    // Unknown host, rejected.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let host = server.host("secret");
    let task = tokio::spawn(async move { ssh::connect(&host, None, &[], tx, None).await });
    match recv_event(&mut rx).await {
        AppEvent::HostKeyPrompt { reply, .. } => {
            reply.send(false).unwrap();
        }
        _ => panic!("expected HostKeyPrompt"),
    }
    assert!(task.await.unwrap().is_err());

    // Known matching host: connects without a prompt.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let result = timeout(
        Duration::from_secs(3),
        ssh::connect(
            &server.host("secret"),
            None,
            &[server.known_host()],
            tx,
            None,
        ),
    )
    .await
    .expect("connect timeout");
    assert!(result.is_ok());
    assert!(
        timeout(Duration::from_millis(100), rx.recv())
            .await
            .is_err()
    );

    // Changed host key: mismatch prompt.
    let mut changed = server.known_host();
    changed.fingerprint = "SHA256:old-fingerprint".into();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let host = server.host("secret");
    let task = tokio::spawn(async move { ssh::connect(&host, None, &[changed], tx, None).await });
    match recv_event(&mut rx).await {
        AppEvent::HostKeyPrompt {
            fingerprint,
            trusted_fingerprint,
            mismatch,
            reply,
            ..
        } => {
            assert!(mismatch);
            assert_eq!(fingerprint, server.fingerprint);
            assert_eq!(
                trusted_fingerprint.as_deref(),
                Some("SHA256:old-fingerprint")
            );
            reply.send(false).unwrap();
        }
        _ => panic!("expected HostKeyPrompt"),
    }
    assert!(task.await.unwrap().is_err());
}

#[tokio::test]
async fn known_host_with_other_key_type_prompts_as_unknown() {
    let server = FakeServer::start().await.unwrap();
    let mut other_type = server.known_host();
    other_type.key_type = "ssh-rsa".into();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let host = server.host("secret");
    let task =
        tokio::spawn(async move { ssh::connect(&host, None, &[other_type], tx, None).await });
    match recv_event(&mut rx).await {
        AppEvent::HostKeyPrompt {
            key_type,
            fingerprint,
            trusted_fingerprint,
            mismatch,
            reply,
            ..
        } => {
            assert_eq!(key_type, "ssh-ed25519");
            assert_eq!(fingerprint, server.fingerprint);
            assert_eq!(trusted_fingerprint, None);
            assert!(!mismatch);
            reply.send(true).unwrap();
        }
        _ => panic!("expected HostKeyPrompt"),
    }
    assert!(task.await.unwrap().is_ok());
}

#[tokio::test]
async fn terminal_pty_echo_and_close() {
    let server = FakeServer::start().await.unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (cmd_tx, _abort) = ssh::spawn_terminal(
        7,
        server.host("secret"),
        None,
        vec![server.known_host()],
        tx,
        80,
        24,
    );

    let mut ready = false;
    let mut echoed = false;
    while !(ready && echoed) {
        match recv_event(&mut rx).await {
            AppEvent::TerminalData { tab_id, data } => {
                assert_eq!(tab_id, 7);
                let text = String::from_utf8_lossy(&data);
                if text.contains("SHELL_READY") && !ready {
                    ready = true;
                    cmd_tx.send(TerminalCmd::Data(b"hello".to_vec())).unwrap();
                }
                if text.contains("ECHO:hello") {
                    echoed = true;
                }
            }
            AppEvent::TerminalError { message, .. } => panic!("terminal error: {message}"),
            _ => {}
        }
    }

    cmd_tx.send(TerminalCmd::Close).unwrap();
    loop {
        if let AppEvent::TerminalClosed { tab_id } = recv_event(&mut rx).await {
            assert_eq!(tab_id, 7);
            break;
        }
    }
}

#[tokio::test]
async fn sftp_upload_download_list_rename_delete() {
    let server = FakeServer::start().await.unwrap();
    let local_dir = TempDir::new("sftp-local");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

    let handle = ssh::connect(
        &server.host("secret"),
        None,
        &[server.known_host()],
        tx.clone(),
        None,
    )
    .await
    .unwrap();

    // List remote home.
    sftp::spawn_list_remote(1, handle.clone(), ".".into(), tx.clone());
    loop {
        if let AppEvent::SftpListed {
            session_id,
            path,
            entries,
            error,
        } = recv_event(&mut rx).await
        {
            assert_eq!(session_id, 1);
            assert!(error.is_none(), "list error: {error:?}");
            assert_eq!(path, "/");
            let entries = entries.unwrap();
            assert!(entries.iter().any(|e| e.name == "hello.txt" && !e.is_dir));
            break;
        }
    }

    // Upload.
    let local_upload = local_dir.path.join("upload.bin");
    std::fs::write(&local_upload, b"upload-data").unwrap();
    sftp::spawn_upload(
        1,
        handle.clone(),
        local_upload.to_string_lossy().to_string(),
        "/upload.bin".into(),
        Arc::new(AtomicBool::new(false)),
        tx.clone(),
    );
    loop {
        if let AppEvent::TransferDone {
            session_id,
            ok,
            message,
        } = recv_event(&mut rx).await
        {
            assert_eq!(session_id, 1);
            assert!(ok, "upload failed: {message}");
            break;
        }
    }
    assert_eq!(
        std::fs::read(server.root.join("upload.bin")).unwrap(),
        b"upload-data"
    );

    // Download.
    let local_download = local_dir.path.join("download.bin");
    sftp::spawn_download(
        1,
        handle.clone(),
        "/hello.txt".into(),
        local_download.to_string_lossy().to_string(),
        Arc::new(AtomicBool::new(false)),
        tx.clone(),
    );
    loop {
        if let AppEvent::TransferDone {
            session_id,
            ok,
            message,
        } = recv_event(&mut rx).await
        {
            assert_eq!(session_id, 1);
            assert!(ok, "download failed: {message}");
            break;
        }
    }
    assert_eq!(std::fs::read(&local_download).unwrap(), b"hello remote");

    // mkdir.
    sftp::spawn_op(
        1,
        handle.clone(),
        SftpOp::Mkdir("/newdir".into()),
        tx.clone(),
    );
    wait_sftp_op(&mut rx).await;
    assert!(server.root.join("newdir").is_dir());

    // rename.
    sftp::spawn_op(
        1,
        handle.clone(),
        SftpOp::Rename("/upload.bin".into(), "/renamed.txt".into()),
        tx.clone(),
    );
    wait_sftp_op(&mut rx).await;
    assert!(server.root.join("renamed.txt").is_file());
    assert!(!server.root.join("upload.bin").exists());

    // delete file.
    sftp::spawn_op(
        1,
        handle.clone(),
        SftpOp::DeleteFile("/renamed.txt".into()),
        tx.clone(),
    );
    wait_sftp_op(&mut rx).await;
    assert!(!server.root.join("renamed.txt").exists());

    // delete dir.
    sftp::spawn_op(1, handle, SftpOp::DeleteDir("/newdir".into()), tx);
    wait_sftp_op(&mut rx).await;
    assert!(!server.root.join("newdir").exists());
}

async fn wait_sftp_op(rx: &mut UnboundedReceiver<AppEvent>) {
    loop {
        if let AppEvent::SftpOpDone {
            session_id,
            ok,
            message,
        } = recv_event(rx).await
        {
            assert_eq!(session_id, 1);
            assert!(ok, "sftp op failed: {message}");
            return;
        }
    }
}

async fn wait_tunnel_running(rx: &mut UnboundedReceiver<AppEvent>) -> String {
    loop {
        match recv_event(rx).await {
            AppEvent::TunnelStatus {
                running: true,
                message,
                ..
            } => return message,
            AppEvent::TunnelStatus {
                running: false,
                message,
                ..
            } => panic!("tunnel failed: {message}"),
            AppEvent::HostKeyPrompt { .. } => panic!("unexpected host key prompt"),
            _ => {}
        }
    }
}

#[tokio::test]
async fn local_and_dynamic_tunnel_forward_data() {
    let server = FakeServer::start().await.unwrap();
    let (echo_addr, echo_task) = spawn_echo_server().await;
    let host = server.host("secret");
    let known = server.known_host();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut local = racktui::model::Tunnel::new("local".into(), host.id.clone());
    local.kind = TunnelKind::Local;
    local.bind_addr = "127.0.0.1".into();
    local.bind_port = 0;
    local.target_host = "127.0.0.1".into();
    local.target_port = echo_addr.port();
    let abort = tunnel::spawn_tunnel(local, host.clone(), None, vec![known.clone()], tx.clone());
    let msg = wait_tunnel_running(&mut rx).await;
    let bind: std::net::SocketAddr = msg.split_whitespace().nth(1).unwrap().parse().unwrap();
    let mut sock = TcpStream::connect(bind).await.unwrap();
    sock.write_all(b"ping").await.unwrap();
    let mut buf = [0u8; 64];
    let n = timeout(Duration::from_secs(3), sock.read(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&buf[..n], b"echo:ping");
    drop(sock);
    abort.abort();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut dynamic = racktui::model::Tunnel::new("dynamic".into(), host.id.clone());
    dynamic.kind = TunnelKind::Dynamic;
    dynamic.bind_addr = "127.0.0.1".into();
    dynamic.bind_port = 0;
    let abort = tunnel::spawn_tunnel(dynamic, host, None, vec![known], tx);
    let msg = wait_tunnel_running(&mut rx).await;
    assert!(msg.starts_with("socks5 "));
    let bind: std::net::SocketAddr = msg.split_whitespace().nth(1).unwrap().parse().unwrap();
    let mut sock = TcpStream::connect(bind).await.unwrap();
    sock.write_all(&[5, 1, 0]).await.unwrap();
    let mut greeting = [0u8; 2];
    sock.read_exact(&mut greeting).await.unwrap();
    assert_eq!(greeting, [5, 0]);
    let mut req = vec![5, 1, 0, 1];
    req.extend_from_slice(&[127, 0, 0, 1]);
    req.extend_from_slice(&echo_addr.port().to_be_bytes());
    sock.write_all(&req).await.unwrap();
    let mut reply = [0u8; 10];
    sock.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply[0], 5);
    assert_eq!(reply[1], 0);
    sock.write_all(b"socks").await.unwrap();
    let mut buf = [0u8; 64];
    let n = timeout(Duration::from_secs(3), sock.read(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&buf[..n], b"echo:socks");
    drop(sock);
    abort.abort();
    echo_task.abort();
}

#[tokio::test]
async fn remote_forward_requests_tcpip_forward() {
    let server = FakeServer::start().await.unwrap();
    let (echo_addr, echo_task) = spawn_echo_server().await;
    let host = server.host("secret");
    let known = server.known_host();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

    let mut remote = racktui::model::Tunnel::new("remote".into(), host.id.clone());
    remote.kind = TunnelKind::Remote;
    remote.bind_addr = "127.0.0.1".into();
    remote.bind_port = 2402;
    remote.target_host = "127.0.0.1".into();
    remote.target_port = echo_addr.port();
    let abort = tunnel::spawn_tunnel(remote, host, None, vec![known], tx);
    let msg = wait_tunnel_running(&mut rx).await;
    assert!(msg.starts_with("remote "), "unexpected status: {msg}");

    let mut received = None;
    for _ in 0..100 {
        if let Some(v) = server.forward_result.lock().unwrap().clone() {
            received = Some(v);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(received.as_deref(), Some(b"echo:remotetest".as_slice()));
    let requests = server.forward_requests.lock().unwrap().clone();
    assert_eq!(requests, vec![("127.0.0.1".to_string(), 2402)]);
    abort.abort();
    echo_task.abort();
}
