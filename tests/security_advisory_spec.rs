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

struct GateRun {
    output: Output,
    summary: String,
    report: Option<serde_json::Value>,
}

fn run_gate(
    dir: &TestDir,
    fixture: Option<&str>,
    extra_args: &[&str],
    fake_exit: i32,
    include_fake_cargo: bool,
) -> GateRun {
    run_gate_with_env(dir, fixture, extra_args, fake_exit, include_fake_cargo, &[])
}

fn run_gate_with_env(
    dir: &TestDir,
    fixture: Option<&str>,
    extra_args: &[&str],
    fake_exit: i32,
    include_fake_cargo: bool,
    extra_env: &[(&str, &str)],
) -> GateRun {
    let bin_dir = dir.path().join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let lockfile = dir.path().join("Cargo.lock");
    fs::write(&lockfile, "# fixture lockfile\nversion = 4\n").unwrap();
    let summary_path = dir.path().join("summary.md");
    let report_path = dir.path().join("report.json");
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
        .args(extra_args)
        .current_dir(repo_root())
        .env("GITHUB_ACTIONS", "true")
        .env("FAKE_CARGO_EXIT", fake_exit.to_string())
        .env("FAKE_CARGO_LOG", &log_path);

    if include_fake_cargo {
        install_fake_cargo(&bin_dir);
        let original_path = std::env::var("PATH").unwrap_or_default();
        command.env("PATH", format!("{}:{}", bin_dir.display(), original_path));
    } else {
        command.env("PATH", &bin_dir);
    }

    if let Some(fixture_name) = fixture {
        command.env(
            "FAKE_CARGO_STDOUT",
            repo_root().join(FIXTURES).join(fixture_name),
        );
    }
    for (key, value) in extra_env {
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

fn stdout(run: &GateRun) -> String {
    String::from_utf8_lossy(&run.output.stdout).into_owned()
}

fn stderr(run: &GateRun) -> String {
    String::from_utf8_lossy(&run.output.stderr).into_owned()
}

fn exit_code(run: &GateRun) -> i32 {
    run.output.status.code().expect("exit code")
}

#[test]
fn clean_lockfile_passes_with_clean_summary_and_report() {
    let dir = TestDir::new("clean");
    let run = run_gate(&dir, Some("clean.json"), &[], 0, true);

    assert_eq!(exit_code(&run), 0, "stderr: {}", stderr(&run));
    assert!(run.summary.contains("RustSec security advisory audit"));
    assert!(run.summary.contains("PASS"));
    assert!(run.summary.contains("No vulnerabilities"));
    assert!(
        run.summary
            .contains("3231c6234257742c4c9db43aa07cf9eaad7f9279")
    );

    let report = run.report.expect("JSON report artifact");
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
    let run = run_gate(&dir, Some("vulnerable.json"), &[], 1, true);

    assert_eq!(exit_code(&run), 1, "stderr: {}", stderr(&run));
    assert!(run.summary.contains("FAIL"));
    for expected in ["RUSTSEC-2026-0001", "vulnerable-crate", "1.2.3", ">= 1.2.4"] {
        assert!(
            run.summary.contains(expected),
            "summary missing {expected}:\n{}",
            run.summary
        );
    }

    let out = stdout(&run);
    assert!(out.contains("::error"));
    assert!(out.contains("RUSTSEC-2026-0001"));
    assert!(out.contains("vulnerable-crate"));
    assert!(out.contains("1.2.3"));
    assert!(out.contains(">= 1.2.4"));

    let report = run.report.expect("JSON report artifact");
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
    let run = run_gate(&dir, Some("warning.json"), &[], 0, true);

    assert_eq!(exit_code(&run), 0, "stderr: {}", stderr(&run));
    assert!(run.summary.contains("PASS"));
    assert!(run.summary.contains("Warnings"));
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
            run.summary.contains(expected),
            "summary missing {expected}:\n{}",
            run.summary
        );
    }

    let out = stdout(&run);
    assert!(out.contains("::warning"));
    assert!(out.contains("RUSTSEC-2026-0003"));
    assert!(out.contains("old-crate"));

    let report = run.report.expect("JSON report artifact");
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
fn ignored_advisory_is_reported_as_ignored_and_passes() {
    let dir = TestDir::new("ignored");
    let run = run_gate(&dir, Some("ignored.json"), &[], 0, true);

    assert_eq!(exit_code(&run), 0, "stderr: {}", stderr(&run));
    assert!(run.summary.contains("PASS"));
    assert!(run.summary.contains("Ignored advisories"));
    assert!(run.summary.contains("RUSTSEC-2026-0004"));

    let report = run.report.expect("JSON report artifact");
    assert_eq!(report["status"], "pass");
    assert_eq!(report["exit_code"], 0);
    assert_eq!(report["ignored"], serde_json::json!(["RUSTSEC-2026-0004"]));
    assert_eq!(report["vulnerabilities"].as_array().unwrap().len(), 0);
}

#[test]
fn infrastructure_failures_fail_closed_with_distinct_exit_code() {
    let dir = TestDir::new("infra-db");
    let run = run_gate_with_env(
        &dir,
        None,
        &[],
        1,
        true,
        &[(
            "FAKE_CARGO_STDERR",
            "error: couldn't fetch advisory database: network unreachable",
        )],
    );
    assert_eq!(exit_code(&run), 2, "stderr: {}", stderr(&run));
    assert!(run.summary.contains("ERROR"));
    assert!(run.summary.contains("infrastructure"));
    assert!(run.summary.contains("advisory database"));
    assert!(stdout(&run).contains("::error"));
    let report = run
        .report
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
    let corrupt_path = corrupt.to_str().unwrap().to_string();
    let run = run_gate_with_env(
        &dir,
        None,
        &[],
        0,
        true,
        &[("FAKE_CARGO_STDOUT", &corrupt_path)],
    );
    assert_eq!(exit_code(&run), 2, "stderr: {}", stderr(&run));
    assert!(run.summary.contains("ERROR"));
    let report = run.report.expect("JSON report artifact on corrupt output");
    assert_eq!(report["status"], "infrastructure_error");
    assert_eq!(report["exit_code"], 2);

    let dir = TestDir::new("infra-missing-tool");
    let run = run_gate(&dir, None, &[], 0, false);
    assert_eq!(exit_code(&run), 2, "stderr: {}", stderr(&run));
    assert!(run.summary.contains("ERROR"));
    let report = run.report.expect("JSON report artifact on missing tool");
    assert_eq!(report["status"], "infrastructure_error");
    assert_eq!(report["exit_code"], 2);
    assert!(report["error"].as_str().unwrap().contains("cargo"));
}

#[test]
fn audit_uses_fresh_database_by_default_and_accepts_local_offline_snapshot() {
    let dir = TestDir::new("fresh-db");
    let run = run_gate(&dir, Some("clean.json"), &[], 0, true);
    assert_eq!(exit_code(&run), 0, "stderr: {}", stderr(&run));
    let log = fs::read_to_string(dir.path().join("cargo.log")).unwrap();
    assert!(log.contains("audit --json --file"));
    assert!(!log.contains("--no-fetch"));
    assert!(!log.contains("--ignore"));

    let dir = TestDir::new("offline-db");
    let db = dir.path().join("advisory-db");
    fs::create_dir_all(&db).unwrap();
    let db_arg = db.to_str().unwrap().to_string();
    let run = run_gate(
        &dir,
        Some("clean.json"),
        &["--offline", "--db", &db_arg],
        0,
        true,
    );
    assert_eq!(exit_code(&run), 0, "stderr: {}", stderr(&run));
    let log = fs::read_to_string(dir.path().join("cargo.log")).unwrap();
    assert!(log.contains(&format!("--db {db_arg}")));
    assert!(log.contains("--no-fetch"));

    let dir = TestDir::new("offline-missing-db");
    let missing = dir.path().join("missing-db");
    let missing_arg = missing.to_str().unwrap().to_string();
    let run = run_gate(
        &dir,
        Some("clean.json"),
        &["--offline", "--db", &missing_arg],
        0,
        true,
    );
    assert_eq!(exit_code(&run), 2, "stderr: {}", stderr(&run));
    assert!(run.summary.contains("ERROR"));
    assert!(run.summary.contains("advisory database"));
    assert!(!dir.path().join("cargo.log").exists());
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
        "cargo install cargo-audit --version 0.23.0 --locked",
        "cargo metadata --locked",
        "scripts/security_advisory_gate.py",
        "--lockfile Cargo.lock",
        "--db \"$RUNNER_TEMP/rustsec-advisory-db\"",
        "--summary \"$GITHUB_STEP_SUMMARY\"",
        "--report security-advisory-report.json",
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
    assert!(uses_refs.len() >= 2, "expected pinned action references");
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
    assert!(docs.to_lowercase().contains("exit code"));
}
