use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use racktui::app::{ActiveTransfer, App, Mode, Overlay, Unlocked};
use racktui::clipboard::{ClipboardBackend, ClipboardService, SystemClock};
use racktui::crypto::create_vault;
use racktui::model::VaultData;
use racktui::storage::{Config, Paths};
use racktui::ui_events::{AppEvent, FileEntry};
use tokio::sync::mpsc;

struct FakeClipboard;

impl ClipboardBackend for FakeClipboard {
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
            "racktui-sftp-disconnect-{}-{}-{name}",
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

fn make_app(dir: &TestDir) -> App {
    let service =
        ClipboardService::new(vec![Arc::new(FakeClipboard)], Box::new(SystemClock::new()))
            .with_timeout(Duration::from_millis(200));
    let (tx, _rx) = mpsc::unbounded_channel();
    let mut app = App::with_clipboard(
        dir.paths(),
        Config {
            auto_lock_secs: 0,
            ..Config::default()
        },
        tx,
        service,
    );
    let data = VaultData::default();
    let (envelope, key, _codes) = create_vault(&data, "correct horse battery").unwrap();
    app.enter_main(Unlocked {
        envelope,
        key,
        data,
        status: None,
    });
    app
}

#[test]
fn sftp_disconnect_without_session_reports_error() {
    let dir = TestDir::new("no-session");
    let mut app = make_app(&dir);
    {
        let Mode::Main(main) = &mut app.mode else {
            panic!("expected main");
        };
        main.module = 3;
        main.set_status("ready");
        main.transfer.remote_path = "/keep".into();
        main.transfer.remote_entries = vec![
            FileEntry {
                name: "one.txt".into(),
                is_dir: false,
                size: 1,
            },
            FileEntry {
                name: "two.txt".into(),
                is_dir: false,
                size: 2,
            },
        ];
        main.transfer.remote_sel = 1;
        main.transfer.focus_local = false;
    }

    // Undocumented uppercase D must not trigger a disconnect.
    app.handle_input(Event::Key(KeyEvent::new(
        KeyCode::Char('D'),
        KeyModifiers::NONE,
    )));
    {
        let Mode::Main(main) = &app.mode else {
            panic!("expected main");
        };
        assert_eq!(main.status, "ready");
        assert!(!main.status_error);
        assert_eq!(main.transfer.session_id, 0);
    }

    let before = {
        let Mode::Main(main) = &app.mode else {
            panic!("expected main");
        };
        (
            main.transfer.session_id,
            main.transfer.host_id.clone(),
            main.transfer.connecting,
            main.transfer.remote_path.clone(),
            main.transfer.remote_entries.clone(),
            main.transfer.remote_sel,
            main.transfer.focus_local,
        )
    };
    app.handle_input(Event::Key(KeyEvent::new(
        KeyCode::Char('d'),
        KeyModifiers::CONTROL,
    )));
    let Mode::Main(main) = &app.mode else {
        panic!("expected main");
    };
    assert!(main.status.contains("not connected to a host"));
    assert!(main.status_error);
    assert_eq!(main.transfer.session_id, before.0);
    assert_eq!(main.transfer.host_id, before.1);
    assert_eq!(main.transfer.connecting, before.2);
    assert_eq!(main.transfer.remote_path, before.3);
    assert_eq!(main.transfer.remote_entries.len(), before.4.len());
    assert_eq!(main.transfer.remote_entries[0].name, before.4[0].name);
    assert_eq!(main.transfer.remote_sel, before.5);
    assert_eq!(main.transfer.focus_local, before.6);
    assert!(main.transfer.handle.is_none());
    assert!(main.transfer.active.is_none());
}

#[test]
fn sftp_disconnect_ignores_stale_events_after_reconnect() {
    let dir = TestDir::new("stale-events");
    let mut app = make_app(&dir);
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let Mode::Main(main) = &mut app.mode else {
            panic!("expected main");
        };
        main.module = 3;
        main.status = "clean".into();
        main.status_error = false;
        main.transfer.session_id = 10;
        main.transfer.host_id = Some("host-a".into());
        main.transfer.host_label = "host-a-label".into();
        main.transfer.connecting = true;
        main.transfer.remote_path = "/keep".into();
        main.transfer.remote_entries = vec![FileEntry {
            name: "keep.txt".into(),
            is_dir: false,
            size: 9,
        }];
        main.transfer.remote_sel = 0;
        main.transfer.focus_local = false;
        main.transfer.active = Some(ActiveTransfer {
            label: "upload".into(),
            bytes: 1,
            total: 10,
            cancel: cancel.clone(),
        });
    }

    let stale = 9;
    app.handle_event(AppEvent::SftpConnected {
        session_id: stale,
        host_id: "host-a".into(),
        result: Err("stale connect".into()),
    });
    app.handle_event(AppEvent::SftpListed {
        session_id: stale,
        path: "/stale".into(),
        entries: Some(vec![FileEntry {
            name: "stale.txt".into(),
            is_dir: false,
            size: 1,
        }]),
        error: None,
    });
    app.handle_event(AppEvent::SftpOpDone {
        session_id: stale,
        ok: true,
        message: "stale op".into(),
    });
    app.handle_event(AppEvent::UploadCheck {
        session_id: stale,
        local_path: "/tmp/a".into(),
        remote_path: "/remote/a".into(),
        exists: false,
        error: None,
    });
    app.handle_event(AppEvent::TransferProgress {
        session_id: stale,
        bytes: 7,
        total: 10,
    });
    app.handle_event(AppEvent::TransferDone {
        session_id: stale,
        ok: true,
        message: "stale done".into(),
    });

    {
        let Mode::Main(main) = &app.mode else {
            panic!("expected main");
        };
        assert_eq!(main.status, "clean");
        assert!(!main.status_error);
        assert_eq!(main.transfer.session_id, 10);
        assert!(main.transfer.connecting);
        assert_eq!(main.transfer.host_id.as_deref(), Some("host-a"));
        assert_eq!(main.transfer.host_label, "host-a-label");
        assert_eq!(main.transfer.remote_path, "/keep");
        assert_eq!(main.transfer.remote_entries.len(), 1);
        assert_eq!(main.transfer.remote_entries[0].name, "keep.txt");
        assert_eq!(main.transfer.remote_sel, 0);
        assert!(!main.transfer.focus_local);
        assert!(matches!(main.overlay, Overlay::None));
        assert!(main.pending_transfer.is_none());
        let active = main.transfer.active.as_ref().expect("active transfer");
        assert_eq!(active.bytes, 1);
        assert_eq!(active.total, 10);
        assert!(!cancel.load(Ordering::Relaxed));
    }

    // Events for the current session still apply without a real SSH handle.
    app.handle_event(AppEvent::TransferProgress {
        session_id: 10,
        bytes: 6,
        total: 10,
    });
    {
        let Mode::Main(main) = &app.mode else {
            panic!("expected main");
        };
        let active = main.transfer.active.as_ref().expect("active transfer");
        assert_eq!(active.bytes, 6);
        assert_eq!(active.total, 10);
    }
    app.handle_event(AppEvent::SftpConnected {
        session_id: 10,
        host_id: "host-a".into(),
        result: Err("boom".into()),
    });
    {
        let Mode::Main(main) = &app.mode else {
            panic!("expected main");
        };
        assert!(!main.transfer.connecting);
        assert!(main.transfer.handle.is_none());
        assert!(main.status_error);
        assert!(main.status.contains("sftp connection failed: boom"));
        assert_eq!(main.transfer.session_id, 10);
    }
}
