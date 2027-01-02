use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::support::NoClipboard;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use racktui::app::{ActiveTransfer, App, HostKeyModal, Mode, RunningTunnel, TerminalTab, Unlocked};
use racktui::clipboard::{ClipboardService, SystemClock};
use racktui::crypto::create_vault;
use racktui::model::VaultData;
use racktui::storage::{Config, Paths, write_private};
use racktui::ui_events::{AppEvent, TerminalCmd};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tokio::sync::mpsc;

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "racktui-lock-sessions-{}-{}-{name}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(path.join("config")).unwrap();
        std::fs::create_dir_all(path.join("data")).unwrap();
        Self { path }
    }

    fn paths(&self) -> Paths {
        Paths {
            config_dir: self.path.join("config"),
            data_dir: self.path.join("data"),
        }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn vault_bytes() -> Vec<u8> {
    let (envelope, _key, _codes) =
        create_vault(&VaultData::default(), "correct horse battery").unwrap();
    envelope.to_bytes().unwrap()
}

fn make_app(dir: &TestDir) -> App {
    write_private(&dir.paths().vault(), &vault_bytes()).unwrap();
    let service = ClipboardService::new(vec![Arc::new(NoClipboard)], Box::new(SystemClock::new()))
        .with_timeout(Duration::from_millis(100));
    let (tx, _rx) = mpsc::unbounded_channel();
    App::with_clipboard(
        dir.paths(),
        Config {
            auto_lock_secs: 0,
            ..Config::default()
        },
        tx,
        service,
    )
}

fn unlock_into(app: &mut App) {
    let data = VaultData::default();
    let (envelope, key, _codes) = create_vault(&data, "correct horse battery").unwrap();
    app.enter_main(Unlocked {
        envelope,
        key,
        data,
        status: None,
    });
}

fn press_ctrl(app: &mut App, code: KeyCode) {
    app.handle_input(Event::Key(KeyEvent::new(code, KeyModifiers::CONTROL)));
}

fn terminal_tab(id: u64) -> (TerminalTab, mpsc::UnboundedReceiver<TerminalCmd>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let parser = vt100::Parser::new(
        NonZeroU16::new(24).unwrap(),
        NonZeroU16::new(80).unwrap(),
        200,
    );
    let tab = TerminalTab {
        id,
        title: "tab".into(),
        cmd_tx: Some(tx),
        abort: None,
        parser,
        status: String::new(),
        error: None,
        closed: false,
    };
    (tab, rx)
}

fn rows(terminal: &Terminal<TestBackend>) -> Vec<String> {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect()
        })
        .collect()
}

#[tokio::test]
async fn lock_cancels_terminal_and_pending_connects_but_keeps_active_transfer_and_tunnel() {
    let dir = TestDir::new("detach");
    let mut app = make_app(&dir);
    unlock_into(&mut app);
    let server = crate::support::FakeServer::start().await.unwrap();

    let (cmd_tx, terminal_abort) = racktui::ssh::spawn_terminal(
        1,
        server.host("secret"),
        None,
        vec![server.known_host()],
        app.tx.clone(),
        80,
        24,
    );
    let pending_sftp = tokio::spawn(std::future::pending::<()>());
    let pending_sftp_abort = pending_sftp.abort_handle();
    let active_tunnel = tokio::spawn(std::future::pending::<()>());
    let active_tunnel_abort = active_tunnel.abort_handle();
    let pending_tunnel = tokio::spawn(std::future::pending::<()>());
    let pending_tunnel_abort = pending_tunnel.abort_handle();
    let cancel = Arc::new(AtomicBool::new(false));
    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
    {
        let Mode::Main(main) = &mut app.mode else {
            panic!("expected main");
        };
        main.pending_prompts.push_back(HostKeyModal {
            host_label: "pending".into(),
            address: "127.0.0.1".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            fingerprint: "SHA256:pending".into(),
            trusted_fingerprint: None,
            mismatch: false,
            reply: Some(reply_tx),
        });
        let parser = vt100::Parser::new(
            NonZeroU16::new(24).unwrap(),
            NonZeroU16::new(80).unwrap(),
            200,
        );
        main.tabs.push(TerminalTab {
            id: 1,
            title: "tab".into(),
            cmd_tx: Some(cmd_tx),
            abort: Some(terminal_abort.clone()),
            parser,
            status: String::new(),
            error: None,
            closed: false,
        });
        main.next_tab_id = 2;
        main.transfer.session_id = 5;
        main.transfer.host_id = Some("host-1".into());
        main.transfer.host_label = "host-1".into();
        main.transfer.active = Some(ActiveTransfer {
            label: "download /remote/file".into(),
            bytes: 10,
            total: 100,
            cancel: cancel.clone(),
        });
        main.transfer.connect_abort = Some(pending_sftp_abort.clone());
        main.running_tunnels.insert(
            "tunnel-active".into(),
            RunningTunnel {
                abort: active_tunnel_abort.clone(),
                message: "local 127.0.0.1:1234 -> 127.0.0.1:80".into(),
                active: true,
            },
        );
        main.running_tunnels.insert(
            "tunnel-starting".into(),
            RunningTunnel {
                abort: pending_tunnel_abort.clone(),
                message: "starting...".into(),
                active: false,
            },
        );
    }

    press_ctrl(&mut app, KeyCode::Char('l'));
    tokio::task::yield_now().await;

    assert!(matches!(app.mode, Mode::Lock(_)));
    assert!(
        !reply_rx.await.unwrap_or(false),
        "pending Host Key prompt must be rejected on lock"
    );
    assert!(
        terminal_abort.is_finished(),
        "terminal worker must be cancelled on lock"
    );
    assert!(
        pending_sftp_abort.is_finished(),
        "pending SFTP connect must be cancelled on lock"
    );
    assert!(
        pending_tunnel_abort.is_finished(),
        "not-yet-running tunnel must be cancelled on lock"
    );
    assert!(!cancel.load(Ordering::Relaxed));
    assert!(
        !active_tunnel_abort.is_finished(),
        "active tunnel must survive lock"
    );
    assert_eq!(
        app.detached_background_summary().as_deref(),
        Some("background active: 1 transfer · 1 tunnel")
    );

    active_tunnel.abort();
    app.shutdown();
}

#[tokio::test]
async fn detached_transfer_and_tunnel_events_replay_after_unlock_and_lock_screen_shows_indicator() {
    let dir = TestDir::new("replay");
    let mut app = make_app(&dir);
    unlock_into(&mut app);
    let active_tunnel = tokio::spawn(std::future::pending::<()>());
    let active_tunnel_abort = active_tunnel.abort_handle();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let Mode::Main(main) = &mut app.mode else {
            panic!("expected main");
        };
        main.transfer.session_id = 3;
        main.transfer.host_id = Some("host-1".into());
        main.transfer.host_label = "host-1".into();
        main.transfer.active = Some(ActiveTransfer {
            label: "download /remote/file".into(),
            bytes: 0,
            total: 100,
            cancel,
        });
        main.running_tunnels.insert(
            "tunnel-1".into(),
            RunningTunnel {
                abort: active_tunnel_abort.clone(),
                message: "local 127.0.0.1:1234 -> 127.0.0.1:80".into(),
                active: true,
            },
        );
    }

    press_ctrl(&mut app, KeyCode::Char('l'));
    assert!(matches!(app.mode, Mode::Lock(_)));

    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    let rendered = rows(&terminal);
    assert!(
        rendered
            .iter()
            .any(|row| row.contains("background active: 1 transfer · 1 tunnel")),
        "lock screen missing detached indicator: {rendered:#?}"
    );

    app.handle_event(AppEvent::TransferProgress {
        session_id: 3,
        bytes: 50,
        total: 100,
    });
    app.handle_event(AppEvent::TunnelStatus {
        id: "tunnel-1".into(),
        running: true,
        message: "local 127.0.0.1:4321 -> 127.0.0.1:80".into(),
    });
    app.handle_event(AppEvent::TransferDone {
        session_id: 3,
        ok: true,
        message: "downloaded /tmp/file".into(),
    });

    unlock_into(&mut app);
    let Mode::Main(main) = &app.mode else {
        panic!("expected main after unlock");
    };
    assert!(main.transfer.active.is_none());
    assert_eq!(main.transfer.session_id, 3);
    assert_eq!(main.status, "downloaded /tmp/file");
    let tunnel = main.running_tunnels.get("tunnel-1").unwrap();
    assert!(tunnel.active);
    assert_eq!(tunnel.message, "local 127.0.0.1:4321 -> 127.0.0.1:80");
    assert_eq!(app.detached_background_summary(), None);

    active_tunnel.abort();
    app.shutdown();
}

#[tokio::test]
async fn auto_lock_keeps_detached_work_and_replays_error_events() {
    let dir = TestDir::new("auto-lock");
    let mut app = make_app(&dir);
    app.config.auto_lock_secs = 1;
    unlock_into(&mut app);
    let active_tunnel = tokio::spawn(std::future::pending::<()>());
    let active_tunnel_abort = active_tunnel.abort_handle();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let Mode::Main(main) = &mut app.mode else {
            panic!("expected main");
        };
        main.last_activity = Instant::now() - Duration::from_secs(2);
        main.transfer.session_id = 3;
        main.transfer.host_id = Some("host-1".into());
        main.transfer.host_label = "host-1".into();
        main.transfer.active = Some(ActiveTransfer {
            label: "download /remote/file".into(),
            bytes: 0,
            total: 100,
            cancel,
        });
        main.running_tunnels.insert(
            "tunnel-1".into(),
            RunningTunnel {
                abort: active_tunnel_abort.clone(),
                message: "running".into(),
                active: true,
            },
        );
    }
    app.on_tick();
    assert!(matches!(app.mode, Mode::Lock(_)));
    assert_eq!(
        app.detached_background_summary().as_deref(),
        Some("background active: 1 transfer · 1 tunnel")
    );

    app.handle_event(AppEvent::TransferDone {
        session_id: 3,
        ok: false,
        message: "timeout".into(),
    });
    unlock_into(&mut app);
    {
        let Mode::Main(main) = &app.mode else {
            panic!("expected main after auto-lock");
        };
        assert!(main.transfer.active.is_none());
        assert!(main.status_error);
        assert!(
            main.status.contains("transfer failed: timeout"),
            "status: {}",
            main.status
        );
        assert!(main.running_tunnels.contains_key("tunnel-1"));
    }

    {
        let Mode::Main(main) = &mut app.mode else {
            panic!("expected main");
        };
        main.last_activity = Instant::now() - Duration::from_secs(2);
    }
    app.on_tick();
    assert!(matches!(app.mode, Mode::Lock(_)));
    app.handle_event(AppEvent::TunnelStatus {
        id: "tunnel-1".into(),
        running: false,
        message: "boom".into(),
    });
    unlock_into(&mut app);
    let Mode::Main(main) = &app.mode else {
        panic!("expected main after second auto-lock");
    };
    assert!(main.running_tunnels.is_empty());
    assert_eq!(
        main.tunnel_notes.get("tunnel-1").map(String::as_str),
        Some("boom")
    );
    assert!(main.status_error);
    assert!(
        main.status.contains("tunnel error: boom"),
        "status: {}",
        main.status
    );

    active_tunnel_abort.abort();
    app.shutdown();
    tokio::task::yield_now().await;
    assert!(active_tunnel.is_finished());
}

#[tokio::test]
async fn shutdown_stops_detached_work_and_stale_generation_events_are_ignored() {
    let dir = TestDir::new("shutdown-stale");
    let mut app = make_app(&dir);
    unlock_into(&mut app);
    let active_tunnel = tokio::spawn(std::future::pending::<()>());
    let active_tunnel_abort = active_tunnel.abort_handle();
    let cancel = Arc::new(AtomicBool::new(false));
    let _tab_rx;
    {
        let Mode::Main(main) = &mut app.mode else {
            panic!("expected main");
        };
        let (tab, rx) = terminal_tab(4);
        _tab_rx = rx;
        main.tabs.push(tab);
        main.next_tab_id = 5;
        main.transfer.session_id = 7;
        main.transfer.host_id = Some("old-host".into());
        main.transfer.active = Some(ActiveTransfer {
            label: "upload".into(),
            bytes: 0,
            total: 100,
            cancel: cancel.clone(),
        });
        main.running_tunnels.insert(
            "tunnel-1".into(),
            RunningTunnel {
                abort: active_tunnel_abort.clone(),
                message: "running".into(),
                active: true,
            },
        );
    }
    press_ctrl(&mut app, KeyCode::Char('l'));

    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
    app.handle_event(AppEvent::HostKeyPrompt {
        host_label: "old".into(),
        address: "127.0.0.1".into(),
        port: 22,
        key_type: "ssh-ed25519".into(),
        fingerprint: "SHA256:old".into(),
        trusted_fingerprint: None,
        mismatch: false,
        reply: reply_tx,
    });
    assert!(
        !reply_rx.await.unwrap(),
        "locked Vault must reject Host Key prompt"
    );

    app.shutdown();
    tokio::task::yield_now().await;
    assert!(cancel.load(Ordering::Relaxed));
    assert!(active_tunnel_abort.is_finished());
    assert_eq!(app.detached_background_summary(), None);

    // Unlock without detached work: identifiers advance and stale events are ignored.
    let dir2 = TestDir::new("stale");
    let mut app = make_app(&dir2);
    unlock_into(&mut app);
    let pending_sftp = tokio::spawn(std::future::pending::<()>());
    let pending_sftp_abort = pending_sftp.abort_handle();
    {
        let Mode::Main(main) = &mut app.mode else {
            panic!("expected main");
        };
        let (tab, _rx) = terminal_tab(4);
        main.tabs.push(tab);
        main.next_tab_id = 5;
        main.transfer.session_id = 7;
        main.transfer.host_id = Some("old-host".into());
        main.transfer.connect_abort = Some(pending_sftp_abort.clone());
    }
    press_ctrl(&mut app, KeyCode::Char('l'));
    tokio::task::yield_now().await;
    assert!(
        pending_sftp_abort.is_finished(),
        "pending SFTP connect without an active transfer must be cancelled on lock"
    );
    unlock_into(&mut app);
    let Mode::Main(main) = &app.mode else {
        panic!("expected main");
    };
    assert!(main.next_tab_id >= 5);
    assert!(main.transfer.session_id >= 8);
    let status_before = main.status.clone();
    app.handle_event(AppEvent::SftpConnected {
        session_id: 7,
        host_id: "old-host".into(),
        result: Err("stale connect".into()),
    });
    app.handle_event(AppEvent::TerminalError {
        tab_id: 4,
        message: "stale terminal".into(),
    });
    app.handle_event(AppEvent::TerminalStatus {
        tab_id: 4,
        message: String::new(),
    });
    app.handle_event(AppEvent::TunnelStatus {
        id: "old-tunnel".into(),
        running: false,
        message: "stale tunnel".into(),
    });
    let Mode::Main(main) = &app.mode else {
        panic!("expected main");
    };
    assert_eq!(main.status, status_before);
    assert!(!main.status_error);
    app.shutdown();
}
