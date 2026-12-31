use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "racktui-cli-test-{}-{}-{}",
            name,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(path.join("home")).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn home(&self) -> PathBuf {
        self.path.join("home")
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_cli(dir: &TestDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_racktui"))
        .args(args)
        .current_dir(dir.path())
        .env("HOME", dir.home())
        .env("XDG_CONFIG_HOME", dir.path().join("xdg-config"))
        .env("XDG_DATA_HOME", dir.path().join("xdg-data"))
        .env("XDG_CACHE_HOME", dir.path().join("xdg-cache"))
        .env("XDG_STATE_HOME", dir.path().join("xdg-state"))
        .env_remove("XDG_RUNTIME_DIR")
        .output()
        .expect("run racktui")
}

fn assert_no_xdg_state(dir: &TestDir) {
    for path in [
        dir.path().join("xdg-config"),
        dir.path().join("xdg-data"),
        dir.path().join("xdg-cache"),
        dir.path().join("xdg-state"),
        dir.home().join(".config"),
        dir.home().join(".local"),
    ] {
        assert!(
            !path.exists(),
            "CLI must not create or touch {}",
            path.display()
        );
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn terminal_initialization_enables_mouse_capture_when_configured() {
    use racktui::terminal::{init_terminal_output, restore_terminal_output};

    const ENABLE_MOUSE_CAPTURE: &str = "\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1015h\x1b[?1006h";
    const DISABLE_MOUSE_CAPTURE: &str = "\x1b[?1006l\x1b[?1015l\x1b[?1003l\x1b[?1002l\x1b[?1000l";

    let mut with_mouse = Vec::new();
    init_terminal_output(&mut with_mouse, true).unwrap();
    let with_mouse = String::from_utf8(with_mouse).unwrap();
    assert!(
        with_mouse.contains(ENABLE_MOUSE_CAPTURE),
        "mouse=true must enable mouse capture:\n{with_mouse:?}"
    );
    assert!(with_mouse.contains("\x1b[?1049h"));
    assert!(with_mouse.contains("\x1b[?2004h"));

    let mut without_mouse = Vec::new();
    init_terminal_output(&mut without_mouse, false).unwrap();
    let without_mouse = String::from_utf8(without_mouse).unwrap();
    assert!(
        !without_mouse.contains("?100"),
        "mouse=false must not enable mouse capture:\n{without_mouse:?}"
    );
    assert!(without_mouse.contains("\x1b[?1049h"));
    assert!(without_mouse.contains("\x1b[?2004h"));

    let mut restored_with_mouse = Vec::new();
    restore_terminal_output(&mut restored_with_mouse, true).unwrap();
    let restored_with_mouse = String::from_utf8(restored_with_mouse).unwrap();
    assert!(
        restored_with_mouse.contains(DISABLE_MOUSE_CAPTURE),
        "restore with mouse=true must disable mouse capture:\n{restored_with_mouse:?}"
    );
    assert!(restored_with_mouse.contains("\x1b[?2004l"));
    assert!(restored_with_mouse.contains("\x1b[?1049l"));
    assert!(restored_with_mouse.contains("\x1b[?25h"));

    let mut restored_without_mouse = Vec::new();
    restore_terminal_output(&mut restored_without_mouse, false).unwrap();
    let restored_without_mouse = String::from_utf8(restored_without_mouse).unwrap();
    assert!(
        !restored_without_mouse.contains("?100"),
        "restore with mouse=false must not disable mouse capture:\n{restored_without_mouse:?}"
    );
}

#[test]
fn version_flags_print_package_version_without_touching_xdg_state() {
    let dir = TestDir::new("version");
    for flag in ["--version", "-V"] {
        let run = run_cli(&dir, &[flag]);
        assert_eq!(
            run.status.code(),
            Some(0),
            "{flag} stderr: {}",
            stderr(&run)
        );
        assert_eq!(
            stdout(&run),
            format!("racktui {}\n", env!("CARGO_PKG_VERSION")),
            "{flag}"
        );
        assert!(run.stderr.is_empty(), "{flag} stderr: {}", stderr(&run));
        assert_no_xdg_state(&dir);
    }
}

#[test]
fn unknown_arguments_fail_fast_without_touching_xdg_state() {
    let dir = TestDir::new("unknown");
    for (args, bad) in [
        (&["--no-such-flag"][..], "--no-such-flag"),
        (&["unexpected"][..], "unexpected"),
        (&["--version", "extra"][..], "extra"),
        (&["--bogus", "second"][..], "--bogus"),
        (&["--version", "--help"][..], "--help"),
    ] {
        let run = run_cli(&dir, args);
        assert!(
            !run.status.success(),
            "{args:?} should exit non-zero, stderr: {}",
            stderr(&run)
        );
        assert!(
            stdout(&run).is_empty(),
            "{args:?} must not write stdout: {}",
            stdout(&run)
        );
        let err = stderr(&run);
        assert!(
            err.contains("error") && err.contains(bad) && err.contains("Usage"),
            "{args:?} stderr missing concise error/usage:\n{err}"
        );
        if args == ["--bogus", "second"] {
            assert!(
                !err.contains("second"),
                "must report first offending argument, not later arg:\n{err}"
            );
        }
        assert_no_xdg_state(&dir);
    }
}

#[test]
fn help_flags_print_usage_and_paths_without_touching_xdg_state() {
    let dir = TestDir::new("help");
    for flag in ["--help", "-h"] {
        let run = run_cli(&dir, &[flag]);
        assert_eq!(
            run.status.code(),
            Some(0),
            "{flag} stderr: {}",
            stderr(&run)
        );
        assert!(run.stderr.is_empty(), "{flag} stderr: {}", stderr(&run));
        let out = stdout(&run);
        for expected in [
            "Usage:",
            "Launch",
            "--version",
            "-V",
            "--help",
            "-h",
            "~/.config/racktui/config.toml",
            "~/.local/share/racktui/vault",
            "XDG",
        ] {
            assert!(
                out.contains(expected),
                "{flag} help missing {expected}:\n{out}"
            );
        }
        assert_no_xdg_state(&dir);
    }
}
