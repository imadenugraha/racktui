use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

const FIXTURES: &str = "tests/fixtures/security_advisory";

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
            "racktui-security-test-{}-{}-{}",
            name,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn python3() -> &'static str {
    if Path::new("/usr/bin/python3").exists() {
        "/usr/bin/python3"
    } else {
        "python3"
    }
}

fn write_executable(path: &Path, content: &str) {
    fs::write(path, content).unwrap();
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}

fn install_fake_cargo(bin_dir: &Path) {
    write_executable(
        &bin_dir.join("cargo"),
        r#"#!/bin/sh
if [ -n "${FAKE_CARGO_LOG:-}" ]; then
    printf 'cwd=%s\n' "$PWD" >> "$FAKE_CARGO_LOG"
    printf '%s\n' "$*" >> "$FAKE_CARGO_LOG"
fi
if [ -n "${FAKE_CARGO_STDERR:-}" ]; then
    printf '%s\n' "$FAKE_CARGO_STDERR" >&2
fi
if [ -n "${FAKE_CARGO_STDOUT:-}" ]; then
    /bin/cat "$FAKE_CARGO_STDOUT"
fi
exit "${FAKE_CARGO_EXIT:-0}"
"#,
    );
}

fn write_ignore_policy(dir: &TestDir, ids: &[&str]) {
    let cargo_dir = dir.path().join(".cargo");
    fs::create_dir_all(&cargo_dir).unwrap();
    let items = ids
        .iter()
        .map(|id| format!("\"{id}\""))
        .collect::<Vec<_>>()
        .join(", ");
    fs::write(
        cargo_dir.join("audit.toml"),
        format!("[advisories]\nignore = [{items}]\n"),
    )
    .unwrap();
}

fn run_git(db: &Path, args: &[&str], date: Option<&str>) -> Output {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(db)
        .args(["-c", "user.name=Racktui Test"])
        .args(["-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args);
    if let Some(date) = date {
        command.env("GIT_AUTHOR_DATE", date);
        command.env("GIT_COMMITTER_DATE", date);
    }
    command.output().expect("run git")
}

fn init_uncommitted_git_db(dir: &TestDir, name: &str) -> PathBuf {
    let db = dir.path().join(name);
    fs::create_dir_all(&db).unwrap();
    let output = run_git(&db, &["init", "-q"], None);
    assert!(
        output.status.success(),
        "git init failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    db
}

fn init_advisory_git_db(dir: &TestDir, name: &str, commit_date: Option<&str>) -> PathBuf {
    let db = init_uncommitted_git_db(dir, name);
    fs::create_dir_all(db.join("crates")).unwrap();
    fs::write(db.join("README.md"), "fixture advisory database\n").unwrap();
    let output = run_git(&db, &["add", "."], None);
    assert!(
        output.status.success(),
        "git add failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = run_git(
        &db,
        &["commit", "-q", "-m", "fixture advisory db"],
        commit_date,
    );
    assert!(
        output.status.success(),
        "git commit failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    db
}

fn git_output(db: &Path, args: &[&str]) -> String {
    let output = run_git(db, args, None);
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn write_fixture_variant(
    dir: &TestDir,
    fixture_name: &str,
    variant_name: &str,
    edit: impl FnOnce(&mut serde_json::Value),
) -> PathBuf {
    let source = repo_root().join(FIXTURES).join(fixture_name);
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(source).unwrap()).unwrap();
    edit(&mut value);
    let output_path = dir.path().join(format!("{variant_name}.json"));
    fs::write(&output_path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    output_path
}

struct GateOptions {
    fixture: Option<String>,
    stdout_file: Option<PathBuf>,
    args: Vec<String>,
    fake_exit: i32,
    include_fake_cargo: bool,
    env: Vec<(String, String)>,
    summary_path: Option<PathBuf>,
    report_path: Option<PathBuf>,
}

impl Default for GateOptions {
    fn default() -> Self {
        Self {
            fixture: None,
            stdout_file: None,
            args: Vec::new(),
            fake_exit: 0,
            include_fake_cargo: true,
            env: Vec::new(),
            summary_path: None,
            report_path: None,
        }
    }
}

impl GateOptions {
    fn fixture(name: &str) -> Self {
        Self {
            fixture: Some(name.to_string()),
            ..Self::default()
        }
    }

    fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    fn with_fake_exit(mut self, code: i32) -> Self {
        self.fake_exit = code;
        self
    }

    fn without_fake_cargo(mut self) -> Self {
        self.include_fake_cargo = false;
        self
    }

    fn with_stdout_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.stdout_file = Some(path.into());
        self
    }

    fn with_env(mut self, key: &str, value: impl Into<String>) -> Self {
        self.env.push((key.to_string(), value.into()));
        self
    }

    fn with_summary_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.summary_path = Some(path.into());
        self
    }

    fn with_report_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.report_path = Some(path.into());
        self
    }
}

struct GateRun {
    output: Output,
    summary: String,
    report: Option<serde_json::Value>,
}

impl GateRun {
    fn exit_code(&self) -> i32 {
        self.output.status.code().expect("exit code")
    }

    fn stdout(&self) -> String {
        String::from_utf8_lossy(&self.output.stdout).into_owned()
    }

    fn stderr(&self) -> String {
        String::from_utf8_lossy(&self.output.stderr).into_owned()
    }

    fn summary(&self) -> &str {
        &self.summary
    }

    fn report(&self) -> Option<&serde_json::Value> {
        self.report.as_ref()
    }
}

fn run_gate(dir: &TestDir, options: GateOptions) -> GateRun {
    let bin_dir = dir.path().join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let lockfile = dir.path().join("Cargo.lock");
    fs::write(&lockfile, "# fixture lockfile\nversion = 4\n").unwrap();
    let summary_path = options
        .summary_path
        .unwrap_or_else(|| dir.path().join("summary.md"));
    let report_path = options
        .report_path
        .unwrap_or_else(|| dir.path().join("report.json"));
    let log_path = dir.path().join("cargo.log");

    let mut command = Command::new(python3());
    command
        .arg(repo_root().join("scripts/security_advisory_gate.py"))
        .arg("--lockfile")
        .arg(&lockfile)
        .arg("--summary")
        .arg(&summary_path)
        .arg("--report")
        .arg(&report_path)
        .args(&options.args)
        .current_dir(repo_root())
        .env("GITHUB_ACTIONS", "true")
        .env("FAKE_CARGO_EXIT", options.fake_exit.to_string())
        .env("FAKE_CARGO_LOG", &log_path);

    if options.include_fake_cargo {
        install_fake_cargo(&bin_dir);
        let original_path = std::env::var("PATH").unwrap_or_default();
        command.env("PATH", format!("{}:{}", bin_dir.display(), original_path));
    } else {
        command.env("PATH", &bin_dir);
    }

    if let Some(fixture_name) = options.fixture {
        command.env(
            "FAKE_CARGO_STDOUT",
            repo_root().join(FIXTURES).join(fixture_name),
        );
    }
    if let Some(stdout_file) = options.stdout_file {
        command.env("FAKE_CARGO_STDOUT", stdout_file);
    }
    for (key, value) in options.env {
        command.env(key, value);
    }

    let output = command.output().expect("run security advisory gate");
    let summary = fs::read_to_string(&summary_path).unwrap_or_default();
    let report = fs::read_to_string(&report_path)
        .ok()
        .and_then(|json| serde_json::from_str(&json).ok());
    GateRun {
        output,
        summary,
        report,
    }
}

#[test]
fn clean_lockfile_passes_with_clean_summary_and_report() {
    let dir = TestDir::new("clean");
    let run = run_gate(&dir, GateOptions::fixture("clean.json"));

    assert_eq!(run.exit_code(), 0, "stderr: {}", run.stderr());
    assert!(run.summary().contains("RustSec security advisory audit"));
    assert!(run.summary().contains("PASS"));
    assert!(run.summary().contains("No vulnerabilities"));
    assert!(
        run.summary()
            .contains("3231c6234257742c4c9db43aa07cf9eaad7f9279")
    );

    let report = run.report().expect("JSON report artifact");
    assert_eq!(report["status"], "pass");
    assert_eq!(report["exit_code"], 0);
    assert_eq!(report["vulnerabilities"].as_array().unwrap().len(), 0);
    assert_eq!(report["warnings"].as_array().unwrap().len(), 0);
    assert_eq!(report["ignored"].as_array().unwrap().len(), 0);
    assert_eq!(
        report["database"]["last-commit"],
        "3231c6234257742c4c9db43aa07cf9eaad7f9279"
    );
}

#[test]
fn vulnerable_lockfile_fails_with_advisory_details_and_annotations() {
    let dir = TestDir::new("vulnerable");
    let run = run_gate(
        &dir,
        GateOptions::fixture("vulnerable.json").with_fake_exit(1),
    );

    assert_eq!(run.exit_code(), 1, "stderr: {}", run.stderr());
    assert!(run.summary().contains("FAIL"));
    for expected in ["RUSTSEC-2026-0001", "vulnerable-crate", "1.2.3", ">= 1.2.4"] {
        assert!(
            run.summary().contains(expected),
            "summary missing {expected}:\n{}",
            run.summary()
        );
    }

    let out = run.stdout();
    assert!(out.contains("::error"));
    assert!(out.contains("RUSTSEC-2026-0001"));
    assert!(out.contains("vulnerable-crate"));
    assert!(out.contains("1.2.3"));
    assert!(out.contains(">= 1.2.4"));

    let report = run.report().expect("JSON report artifact");
    assert_eq!(report["status"], "vulnerable");
    assert_eq!(report["exit_code"], 1);
    let vulnerabilities = report["vulnerabilities"].as_array().unwrap();
    assert_eq!(vulnerabilities.len(), 1);
    assert_eq!(vulnerabilities[0]["id"], "RUSTSEC-2026-0001");
    assert_eq!(vulnerabilities[0]["crate"], "vulnerable-crate");
    assert_eq!(vulnerabilities[0]["version"], "1.2.3");
    assert_eq!(
        vulnerabilities[0]["patched"],
        serde_json::json!([">= 1.2.4"])
    );
}

#[test]
fn warnings_are_reported_without_failing_the_gate() {
    let dir = TestDir::new("warnings");
    let run = run_gate(&dir, GateOptions::fixture("warning.json"));

    assert_eq!(run.exit_code(), 0, "stderr: {}", run.stderr());
    assert!(run.summary().contains("PASS"));
    assert!(run.summary().contains("Warnings"));
    for expected in [
        "RUSTSEC-2026-0003",
        "old-crate",
        "0.1.0",
        ">= 0.2.0",
        "unmaintained",
        "yanked-crate",
        "0.2.0",
        "yanked",
    ] {
        assert!(
            run.summary().contains(expected),
            "summary missing {expected}:\n{}",
            run.summary()
        );
    }

    let out = run.stdout();
    assert!(out.contains("::warning"));
    assert!(out.contains("RUSTSEC-2026-0003"));
    assert!(out.contains("old-crate"));

    let report = run.report().expect("JSON report artifact");
    assert_eq!(report["status"], "pass");
    assert_eq!(report["exit_code"], 0);
    assert_eq!(report["vulnerabilities"].as_array().unwrap().len(), 0);
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 2);
    let unmaintained = warnings
        .iter()
        .find(|warning| warning["kind"] == "unmaintained")
        .expect("unmaintained warning");
    assert_eq!(unmaintained["id"], "RUSTSEC-2026-0003");
    assert_eq!(unmaintained["crate"], "old-crate");
    assert_eq!(unmaintained["version"], "0.1.0");
    assert_eq!(unmaintained["patched"], serde_json::json!([">= 0.2.0"]));
    let yanked = warnings
        .iter()
        .find(|warning| warning["kind"] == "yanked")
        .expect("yanked warning");
    assert_eq!(yanked["crate"], "yanked-crate");
    assert_eq!(yanked["version"], "0.2.0");
}

#[test]
fn ignored_advisory_is_filtered_by_gate_and_reported_with_details() {
    let dir = TestDir::new("ignored");
    write_ignore_policy(&dir, &["RUSTSEC-2026-0004"]);
    let run = run_gate(&dir, GateOptions::fixture("ignored.json").with_fake_exit(1));

    assert_eq!(run.exit_code(), 0, "stderr: {}", run.stderr());
    assert!(run.summary().contains("PASS"));
    assert!(run.summary().contains("Ignored advisories"));
    for expected in [
        "RUSTSEC-2026-0004",
        "ignored-crate",
        "2.0.0",
        ">= 2.0.1",
        "ignored",
    ] {
        assert!(
            run.summary().contains(expected),
            "summary missing {expected}:\n{}",
            run.summary()
        );
    }
    let out = run.stdout();
    assert!(
        !out.contains("::error"),
        "ignored advisory must not fail: {out}"
    );
    let log = fs::read_to_string(dir.path().join("cargo.log")).unwrap();
    assert!(!log.contains("--ignore"));
    assert!(
        !log.contains(&format!("cwd={}\n", dir.path().display())),
        "cargo audit must not run where the repo audit policy can pre-filter:\n{log}"
    );

    let report = run.report().expect("JSON report artifact");
    assert_eq!(report["status"], "pass");
    assert_eq!(report["exit_code"], 0);
    assert_eq!(report["vulnerabilities"].as_array().unwrap().len(), 0);
    let ignored = report["ignored"].as_array().unwrap();
    assert_eq!(ignored.len(), 1);
    assert_eq!(ignored[0]["id"], "RUSTSEC-2026-0004");
    assert_eq!(ignored[0]["crate"], "ignored-crate");
    assert_eq!(ignored[0]["version"], "2.0.0");
    assert_eq!(ignored[0]["patched"], serde_json::json!([">= 2.0.1"]));
    assert_eq!(ignored[0]["ignored"], true);
    assert_eq!(ignored[0]["status"], "ignored");
}

#[test]
fn invalid_ignore_policy_fails_closed() {
    let dir = TestDir::new("invalid-policy");
    let cargo_dir = dir.path().join(".cargo");
    fs::create_dir_all(&cargo_dir).unwrap();
    fs::write(cargo_dir.join("audit.toml"), "[advisories\nignore = [\n").unwrap();
    let run = run_gate(&dir, GateOptions::fixture("clean.json"));
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    assert!(
        run.summary().to_lowercase().contains("policy")
            || run.summary().to_lowercase().contains("audit.toml"),
        "summary:\n{}",
        run.summary()
    );
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
    assert!(!dir.path().join("cargo.log").exists());
}

#[test]
fn infrastructure_failures_fail_closed_with_distinct_exit_code() {
    let dir = TestDir::new("infra-db");
    let run = run_gate(
        &dir,
        GateOptions::default().with_fake_exit(1).with_env(
            "FAKE_CARGO_STDERR",
            "error: couldn't fetch advisory database: network unreachable",
        ),
    );
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    assert!(run.summary().contains("infrastructure"));
    assert!(run.summary().contains("advisory database"));
    assert!(run.stdout().contains("::error"));
    let report = run
        .report()
        .expect("JSON report artifact on infrastructure failure");
    assert_eq!(report["status"], "infrastructure_error");
    assert_eq!(report["exit_code"], 2);
    assert!(
        report["error"]
            .as_str()
            .unwrap()
            .contains("advisory database")
    );

    let dir = TestDir::new("infra-corrupt-json");
    let corrupt = dir.path().join("corrupt.json");
    fs::write(&corrupt, "{ not valid json").unwrap();
    let run = run_gate(
        &dir,
        GateOptions::default().with_env("FAKE_CARGO_STDOUT", corrupt.to_str().unwrap().to_string()),
    );
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    let report = run
        .report()
        .expect("JSON report artifact on corrupt output");
    assert_eq!(report["status"], "infrastructure_error");
    assert_eq!(report["exit_code"], 2);

    let dir = TestDir::new("infra-missing-tool");
    let run = run_gate(&dir, GateOptions::default().without_fake_cargo());
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    let report = run.report().expect("JSON report artifact on missing tool");
    assert_eq!(report["status"], "infrastructure_error");
    assert_eq!(report["exit_code"], 2);
    assert!(report["error"].as_str().unwrap().contains("cargo"));
}

#[test]
fn audit_uses_fresh_database_by_default_and_accepts_local_offline_snapshot() {
    let dir = TestDir::new("fresh-db");
    let run = run_gate(&dir, GateOptions::fixture("clean.json"));
    assert_eq!(run.exit_code(), 0, "stderr: {}", run.stderr());
    let log = fs::read_to_string(dir.path().join("cargo.log")).unwrap();
    assert!(log.contains("audit --json --file"));
    assert!(!log.contains("--no-fetch"));
    assert!(!log.contains("--ignore"));
    let repo_cwd = format!("cwd={}\n", repo_root().display());
    assert!(
        !log.contains(&repo_cwd),
        "cargo audit must run from a clean cwd, not repo root:\n{log}"
    );

    let dir = TestDir::new("offline-db");
    let db = init_advisory_git_db(&dir, "advisory-db", None);
    let db_arg = db.to_str().unwrap().to_string();
    let run = run_gate(
        &dir,
        GateOptions::fixture("clean.json").with_args(["--offline", "--db", &db_arg]),
    );
    assert_eq!(run.exit_code(), 0, "stderr: {}", run.stderr());
    let log = fs::read_to_string(dir.path().join("cargo.log")).unwrap();
    assert!(log.contains(&format!("--db {db_arg}")));
    assert!(log.contains("--no-fetch"));

    let dir = TestDir::new("offline-missing-db");
    let missing = dir.path().join("missing-db");
    let missing_arg = missing.to_str().unwrap().to_string();
    let run = run_gate(
        &dir,
        GateOptions::fixture("clean.json").with_args(["--offline", "--db", &missing_arg]),
    );
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    assert!(run.summary().contains("advisory database"));
    assert!(!dir.path().join("cargo.log").exists());
}

#[test]
fn offline_mode_rejects_empty_and_unversioned_databases() {
    let dir = TestDir::new("offline-empty-db");
    let empty = dir.path().join("empty-db");
    fs::create_dir_all(&empty).unwrap();
    let empty_arg = empty.to_str().unwrap().to_string();
    let run = run_gate(
        &dir,
        GateOptions::fixture("clean.json").with_args(["--offline", "--db", &empty_arg]),
    );
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    assert!(
        run.summary().to_lowercase().contains("advisory database"),
        "summary:\n{}",
        run.summary()
    );
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
    assert!(!dir.path().join("cargo.log").exists());

    let dir = TestDir::new("offline-unversioned-db");
    let unversioned = dir.path().join("unversioned-db");
    fs::create_dir_all(&unversioned).unwrap();
    fs::write(unversioned.join("README.md"), "not a git database\n").unwrap();
    let unversioned_arg = unversioned.to_str().unwrap().to_string();
    let run = run_gate(
        &dir,
        GateOptions::fixture("clean.json").with_args(["--offline", "--db", &unversioned_arg]),
    );
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    assert!(
        run.summary().to_lowercase().contains("metadata"),
        "summary:\n{}",
        run.summary()
    );
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
    assert!(!dir.path().join("cargo.log").exists());

    let dir = TestDir::new("offline-uncommitted-db");
    let uncommitted = init_uncommitted_git_db(&dir, "uncommitted-db");
    let uncommitted_arg = uncommitted.to_str().unwrap().to_string();
    let run = run_gate(
        &dir,
        GateOptions::fixture("clean.json").with_args(["--offline", "--db", &uncommitted_arg]),
    );
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
    assert!(!dir.path().join("cargo.log").exists());
}

#[test]
fn offline_mode_rejects_stale_database_snapshot() {
    let dir = TestDir::new("offline-stale-db");
    let db = init_advisory_git_db(&dir, "advisory-db", Some("2020-01-01T00:00:00Z"));
    let db_arg = db.to_str().unwrap().to_string();
    let run = run_gate(
        &dir,
        GateOptions::fixture("clean.json").with_args(["--offline", "--db", &db_arg]),
    );
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    assert!(
        run.summary().to_lowercase().contains("stale"),
        "summary:\n{}",
        run.summary()
    );
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
    assert!(!dir.path().join("cargo.log").exists());
}

#[test]
fn offline_mode_rejects_empty_advisory_database_count() {
    let dir = TestDir::new("offline-zero-count");
    let db = init_advisory_git_db(&dir, "advisory-db", None);
    let fixture = write_fixture_variant(&dir, "clean.json", "zero-count", |report| {
        report["database"]["advisory-count"] = serde_json::json!(0);
    });
    let db_arg = db.to_str().unwrap().to_string();
    let run = run_gate(
        &dir,
        GateOptions::default()
            .with_stdout_file(fixture)
            .with_args(["--offline", "--db", &db_arg]),
    );
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    assert!(
        run.summary().to_lowercase().contains("advisory"),
        "summary:\n{}",
        run.summary()
    );
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
    let report = run.report().expect("JSON report artifact");
    assert_eq!(report["status"], "infrastructure_error");
    assert_eq!(report["exit_code"], 2);
}

#[test]
fn offline_mode_records_git_database_metadata_when_tool_report_omits_it() {
    let dir = TestDir::new("offline-metadata");
    let db = init_advisory_git_db(&dir, "advisory-db", None);
    let commit = git_output(&db, &["rev-parse", "HEAD"]);
    let updated = git_output(&db, &["show", "-s", "--format=%cI", "HEAD"]);
    let fixture = write_fixture_variant(&dir, "clean.json", "null-metadata", |report| {
        report["database"]["last-commit"] = serde_json::Value::Null;
        report["database"]["last-updated"] = serde_json::Value::Null;
    });
    let db_arg = db.to_str().unwrap().to_string();
    let run = run_gate(
        &dir,
        GateOptions::default()
            .with_stdout_file(fixture)
            .with_args(["--offline", "--db", &db_arg]),
    );
    assert_eq!(run.exit_code(), 0, "stderr: {}", run.stderr());
    assert!(run.summary().contains("PASS"));
    assert!(
        run.summary().contains(&commit),
        "summary:\n{}",
        run.summary()
    );
    assert!(
        run.summary().contains(&updated),
        "summary:\n{}",
        run.summary()
    );
    assert!(
        run.summary().contains("1712"),
        "summary:\n{}",
        run.summary()
    );
    let out = run.stdout();
    assert!(out.contains(&commit), "stdout:\n{out}");
    assert!(out.contains("1712"), "stdout:\n{out}");

    let report = run.report().expect("JSON report artifact");
    assert_eq!(report["database"]["last-commit"], commit);
    assert_eq!(report["database"]["last-updated"], updated);
    assert_eq!(report["database"]["advisory-count"], 1712);
    assert!(report["tool_report"]["database"]["last-commit"].is_null());
}

#[test]
fn online_mode_rejects_missing_database_commit_and_empty_advisories() {
    let dir = TestDir::new("online-null-commit");
    let fixture = write_fixture_variant(&dir, "clean.json", "null-commit", |report| {
        report["database"]["last-commit"] = serde_json::Value::Null;
    });
    let run = run_gate(&dir, GateOptions::default().with_stdout_file(fixture));
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    assert!(
        run.summary().to_lowercase().contains("database"),
        "summary:\n{}",
        run.summary()
    );
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
    let report = run.report().expect("JSON report artifact");
    assert_eq!(report["status"], "infrastructure_error");
    assert_eq!(report["exit_code"], 2);

    let dir = TestDir::new("online-zero-count");
    let fixture = write_fixture_variant(&dir, "clean.json", "zero-count", |report| {
        report["database"]["advisory-count"] = serde_json::json!(0);
    });
    let run = run_gate(&dir, GateOptions::default().with_stdout_file(fixture));
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(run.summary().contains("ERROR"));
    assert!(
        run.summary().to_lowercase().contains("advisory"),
        "summary:\n{}",
        run.summary()
    );
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
}

#[test]
fn output_write_failures_fail_closed_without_traceback() {
    let dir = TestDir::new("output-summary-fail");
    let bad_summary = dir.path().join("missing-summary-dir/summary.md");
    let run = run_gate(
        &dir,
        GateOptions::fixture("clean.json").with_summary_path(&bad_summary),
    );
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(!bad_summary.exists());
    assert!(
        run.stderr().contains("failed to write") && run.stderr().contains("summary"),
        "stderr:\n{}",
        run.stderr()
    );
    assert_eq!(
        run.stderr().matches("failed to write summary").count(),
        1,
        "stderr should report the summary write failure once:\n{}",
        run.stderr()
    );
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
    assert!(run.stdout().contains("ERROR"));
    let report = run
        .report()
        .expect("infrastructure failure report when only summary write fails");
    assert_eq!(report["status"], "infrastructure_error");
    assert_eq!(report["exit_code"], 2);

    let dir = TestDir::new("output-report-fail");
    let bad_report = dir.path().join("missing-report-dir/report.json");
    let run = run_gate(
        &dir,
        GateOptions::fixture("vulnerable.json")
            .with_fake_exit(1)
            .with_report_path(&bad_report),
    );
    assert_eq!(
        run.exit_code(),
        2,
        "report write failure must not become vulnerability exit code 1; stderr:\n{}",
        run.stderr()
    );
    assert!(!bad_report.exists());
    assert!(
        run.stderr().contains("failed to write") && run.stderr().contains("report"),
        "stderr:\n{}",
        run.stderr()
    );
    assert_eq!(
        run.stderr().matches("failed to write report").count(),
        1,
        "stderr should report the report write failure once:\n{}",
        run.stderr()
    );
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
    assert!(
        run.summary().contains("ERROR"),
        "summary:\n{}",
        run.summary()
    );
    assert!(run.stdout().contains("ERROR"));

    let dir = TestDir::new("output-directory-path");
    let blocking_path = dir.path().join("summary-is-a-directory");
    fs::create_dir_all(&blocking_path).unwrap();
    let run = run_gate(
        &dir,
        GateOptions::fixture("clean.json").with_summary_path(&blocking_path),
    );
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
    assert!(run.stdout().contains("ERROR"));

    let dir = TestDir::new("output-infra-fail");
    let bad_summary = dir.path().join("no-summary-dir/summary.md");
    let bad_report = dir.path().join("no-report-dir/report.json");
    let run = run_gate(
        &dir,
        GateOptions::default()
            .with_fake_exit(1)
            .with_env(
                "FAKE_CARGO_STDERR",
                "error: couldn't fetch advisory database: network unreachable",
            )
            .with_summary_path(&bad_summary)
            .with_report_path(&bad_report),
    );
    assert_eq!(run.exit_code(), 2, "stderr: {}", run.stderr());
    assert!(
        !run.stderr().contains("Traceback"),
        "stderr:\n{}",
        run.stderr()
    );
    assert!(run.stderr().contains("write"), "stderr:\n{}", run.stderr());
    assert!(run.stdout().contains("ERROR"));
    assert!(run.stdout().contains("advisory database"));
}

#[test]
fn spec_requirements_are_mapped_to_tests_and_process_seam_is_documented() {
    let readme = read_repo_file("docs/specs/README.md");
    assert!(readme.contains("CI, packaging, and workflow specs"));
    assert!(readme.contains("process-level seam"));
    assert!(readme.contains("racktui::*"));

    let spec = read_repo_file("docs/specs/0007-github-actions-security-advisory.md");
    assert!(spec.contains("## Requirements"));
    assert!(spec.contains("## Test Mapping"));
    let (requirements_section, mapping_section) = spec
        .split_once("## Test Mapping")
        .expect("spec has Test Mapping section");
    let requirement_ids: Vec<&str> = requirements_section
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- **"))
        .filter_map(|rest| rest.split("**").next())
        .filter(|id| id.starts_with("SECADV-"))
        .collect();
    assert!(!requirement_ids.is_empty(), "spec has requirement IDs");

    let test_source = read_repo_file("tests/specs/security_advisory_spec.rs");
    for id in requirement_ids {
        let mapping_line = mapping_section
            .lines()
            .find(|line| {
                line.split_once(" — ")
                    .map(|(_, ids)| ids.split(',').any(|item| item.trim() == id))
                    .unwrap_or(false)
            })
            .unwrap_or_else(|| panic!("missing Test Mapping entry for {id}"));
        let test_names: Vec<&str> = mapping_line.split('`').skip(1).step_by(2).collect();
        assert!(!test_names.is_empty(), "no tests mapped for {id}");
        for test_name in test_names {
            assert!(
                test_source.contains(&format!("fn {test_name}(")),
                "mapped test {test_name} for {id} does not exist"
            );
        }
    }
}

fn read_repo_file(relative: &str) -> String {
    let path = repo_root().join(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

#[test]
fn workflow_and_policy_enforce_security_hardening_contract() {
    let workflow = read_repo_file(".github/workflows/security-advisory.yml");
    for required in [
        "pull_request:",
        "push:",
        "branches: [master]",
        "schedule:",
        "workflow_dispatch:",
        "concurrency:",
        "cancel-in-progress: true",
        "permissions:",
        "contents: read",
        "runs-on: ubuntu-latest",
        "timeout-minutes:",
        "cron:",
        "persist-credentials: false",
        "needs: workflow-lint",
        "cargo metadata --locked --format-version 1",
        "uses: taiki-e/install-action@fe39cc19c8f6b1bc171c48a13a5da942d7cdecbd",
        "# v2.91.13",
        "tool: cargo-audit@0.23.0",
        "git clone --depth 1 https://github.com/rustsec/advisory-db.git \"$RUNNER_TEMP/rustsec-advisory-db\"",
        "scripts/security_advisory_gate.py",
        "--lockfile Cargo.lock",
        "--offline",
        "--db \"$RUNNER_TEMP/rustsec-advisory-db\"",
        "--summary \"$GITHUB_STEP_SUMMARY\"",
        "--report security-advisory-report.json",
        "cargo test --locked --test security_advisory_spec workflow_and_policy_enforce_security_hardening_contract -- --exact",
        "if: always()",
        "retention-days:",
        "actionlint",
        "1.7.12",
    ] {
        assert!(
            workflow.contains(required),
            "workflow missing required hardening/scaffolding: {required}"
        );
    }
    assert!(!workflow.contains("pull_request_target"));
    assert!(!workflow.contains("secrets."));
    assert!(!workflow.contains(": write"));
    assert!(!workflow.contains("actions/cache"));
    assert!(!workflow.contains("--no-fetch"));
    assert!(!workflow.contains("--no-deps"));
    assert!(!workflow.contains("cargo install"));
    assert!(!workflow.contains("--ignore"));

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
    assert!(uses_refs.len() >= 3, "expected pinned action references");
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

    let policy = read_repo_file(".cargo/audit.toml");
    assert!(policy.contains("[advisories]"));
    assert!(policy.contains("ignore = []"));
    assert!(policy.to_lowercase().contains("rationale"));

    let docs = read_repo_file("docs/security-advisory.md");
    assert!(docs.contains("python3 scripts/security_advisory_gate.py"));
    assert!(docs.contains("--offline --db"));
    assert!(docs.contains("0.23.0"));
    assert!(docs.contains("taiki-e/install-action"));
    assert!(docs.contains("7 days"));
    assert!(docs.to_lowercase().contains("exit code"));
    assert!(docs.to_lowercase().contains("ignored"));
}
