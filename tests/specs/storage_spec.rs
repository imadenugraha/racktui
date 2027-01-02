use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use racktui::crypto::{Envelope, Wrap};
use racktui::storage::{InstanceLock, Paths, parse_config_template, write_private};

struct TestPaths {
    base: PathBuf,
    paths: Paths,
}

impl TestPaths {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "racktui-test-{}-{}-{}",
            name,
            std::process::id(),
            nanos
        ));
        let paths = Paths {
            config_dir: base.join("config"),
            data_dir: base.join("data"),
        };
        paths.ensure_dirs().unwrap();
        Self { base, paths }
    }
}

impl Drop for TestPaths {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

#[test]
fn paths_layout_and_default_config() {
    let t = TestPaths::new("layout");
    assert_eq!(t.paths.vault(), t.paths.data_dir.join("vault"));
    assert_eq!(t.paths.config(), t.paths.config_dir.join("config.toml"));
    assert_eq!(t.paths.lock(), t.paths.data_dir.join("racktui.lock"));
    assert!(t.paths.data_dir.is_dir());
    assert!(t.paths.config_dir.is_dir());

    let cfg = t.paths.load_config();
    assert_eq!(cfg.auto_lock_secs, 300);
    assert!(cfg.mouse);
    assert_eq!(cfg.theme, "github-dark");
    assert!(cfg.last_local_dir.is_none());
}

#[test]
fn config_overrides_and_defaults() {
    let t = TestPaths::new("config");
    fs::write(t.paths.config(), parse_config_template()).unwrap();
    let cfg = t.paths.load_config();
    assert_eq!(cfg.auto_lock_secs, 300);
    assert!(cfg.mouse);

    fs::write(
        t.paths.config(),
        "auto_lock_secs = 60\nmouse = false\ntheme = \"github-white\"\n",
    )
    .unwrap();
    let cfg = t.paths.load_config();
    assert_eq!(cfg.auto_lock_secs, 60);
    assert!(!cfg.mouse);
    assert_eq!(cfg.theme, "github-white");
    assert!(cfg.last_local_dir.is_none());

    fs::write(t.paths.config(), "not valid toml = [").unwrap();
    let cfg = t.paths.load_config();
    assert_eq!(cfg.auto_lock_secs, 300);
}

#[test]
fn write_private_sets_0600_and_is_atomic() {
    let t = TestPaths::new("write");
    let path = t.paths.data_dir.join("secret.bin");
    let tmp = path.with_extension("tmp");

    write_private(&path, b"first-secret").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"first-secret");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!tmp.exists());

    assert_eq!(
        fs::read_dir(&t.paths.data_dir).unwrap().count(),
        1,
        "write_private must not leave temp siblings"
    );

    write_private(&path, b"second").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"second");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!tmp.exists());
    assert_eq!(fs::read_dir(&t.paths.data_dir).unwrap().count(), 1);
}

#[test]
fn write_private_succeeds_with_leftover_temp_file() {
    let t = TestPaths::new("leftover");
    let path = t.paths.data_dir.join("secret.bin");
    let stale = t.paths.data_dir.join("secret.tmp");
    fs::write(&stale, b"partial").unwrap();

    write_private(&path, b"complete").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"complete");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read(&stale).unwrap(), b"partial");
    let mut names: Vec<_> = fs::read_dir(&t.paths.data_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["secret.bin", "secret.tmp"]);
}

#[test]
fn write_private_keeps_existing_file_when_temp_creation_fails() {
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let t = TestPaths::new("readonly");
    let path = t.paths.data_dir.join("secret.bin");
    write_private(&path, b"original").unwrap();
    let dir_perms = fs::metadata(&t.paths.data_dir).unwrap().permissions();
    fs::set_permissions(&t.paths.data_dir, fs::Permissions::from_mode(0o500)).unwrap();
    let result = write_private(&path, b"replacement");
    fs::set_permissions(&t.paths.data_dir, dir_perms).unwrap();

    assert!(result.is_err());
    assert_eq!(fs::read(&path).unwrap(), b"original");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read_dir(&t.paths.data_dir).unwrap().count(), 1);
}

#[test]
fn write_private_removes_temp_when_rename_fails() {
    let t = TestPaths::new("rename-fail");
    let target = t.paths.data_dir.join("vault");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("sentinel"), b"keep").unwrap();

    assert!(write_private(&target, b"secret").is_err());
    assert_eq!(fs::read(target.join("sentinel")).unwrap(), b"keep");
    let mut names: Vec<_> = fs::read_dir(&t.paths.data_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["vault"]);
}

#[test]
fn write_private_write_failure_helper() {
    let Some(target) = std::env::var_os("RACKTUI_WRITE_FAIL_TARGET") else {
        return;
    };
    // Ignore SIGXFSZ so exceeding RLIMIT_FSIZE returns EFBIG from write instead
    // of terminating the child process; the limit affects only this process.
    unsafe {
        libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
    }
    let limit = libc::rlimit {
        rlim_cur: 4096,
        rlim_max: 4096,
    };
    assert_eq!(
        unsafe { libc::setrlimit(libc::RLIMIT_FSIZE, &limit) },
        0,
        "setrlimit failed"
    );
    let bytes = vec![0x5a; 64 * 1024];
    assert!(
        write_private(Path::new(&target), &bytes).is_err(),
        "write beyond RLIMIT_FSIZE must fail"
    );
}

#[test]
fn write_private_write_failure_keeps_existing_file_and_cleans_temp() {
    let t = TestPaths::new("write-fail");
    let path = t.paths.data_dir.join("vault");
    write_private(&path, b"original").unwrap();
    let exe = std::env::current_exe().unwrap();
    let status = Command::new(exe)
        .args([
            "--exact",
            "storage_spec::write_private_write_failure_helper",
            "--nocapture",
        ])
        .env("RACKTUI_WRITE_FAIL_TARGET", &path)
        .status()
        .unwrap();
    assert!(status.success(), "write-failure helper failed: {status}");
    assert_eq!(fs::read(&path).unwrap(), b"original");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let names: Vec<_> = fs::read_dir(&t.paths.data_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["vault"], "temp file leaked after write failure");
}

#[test]
fn corrupted_vault_bytes_fail_parse_without_overwriting() {
    let t = TestPaths::new("corrupt");
    let vault = t.paths.vault();
    let wrong_version = Envelope {
        magic: "racktui-vault".into(),
        version: 2,
        kind: "vault".into(),
        salt: String::new(),
        password_wrap: Wrap {
            nonce: String::new(),
            ciphertext: String::new(),
        },
        backup_wraps: Vec::new(),
        data_nonce: String::new(),
        data_ciphertext: String::new(),
    };
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (b"garbage bytes".to_vec(), "invalid vault format"),
        (
            b"{\"magic\":\"racktui-vault\",\"version\":1".to_vec(),
            "invalid vault format",
        ),
        (
            serde_json::to_vec(&wrong_version).unwrap(),
            "unsupported vault version 2",
        ),
    ];

    for (bytes, expected) in cases {
        write_private(&vault, &bytes).unwrap();
        let before = fs::read(&vault).unwrap();
        let err = Envelope::parse(&before).unwrap_err();
        assert!(
            err.to_string().contains(expected),
            "expected {expected:?}, got {err:#}"
        );
        assert_eq!(fs::read(&vault).unwrap(), before);
        assert_eq!(
            fs::metadata(&vault).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn backup_vault_copies_existing_vault() {
    let t = TestPaths::new("backup");
    assert!(t.paths.backup_vault().unwrap().is_none());

    write_private(&t.paths.vault(), b"encrypted-vault-bytes").unwrap();
    let backup = t.paths.backup_vault().unwrap().expect("backup path");
    assert!(backup.starts_with(&t.paths.data_dir));
    let name = backup.file_name().unwrap().to_string_lossy();
    assert!(name.starts_with("vault.bak-"));
    assert_eq!(fs::read(&backup).unwrap(), b"encrypted-vault-bytes");
    assert_eq!(
        fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn instance_lock_is_exclusive_until_dropped() {
    let t = TestPaths::new("lock");
    let first = InstanceLock::acquire(&t.paths).unwrap();
    assert!(InstanceLock::acquire(&t.paths).is_err());
    drop(first);
    let second = InstanceLock::acquire(&t.paths).unwrap();
    drop(second);
}
