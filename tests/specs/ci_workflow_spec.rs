use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn repo_path(relative: &str) -> PathBuf {
    repo_root().join(relative)
}

fn read_repo_file(relative: &str) -> String {
    let path = repo_path(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn assert_actions_pinned(workflow: &str, minimum: usize) {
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

#[test]
fn security_workflow_uses_cargo_deny_and_hardening_contract() {
    let workflow = read_repo_file(".github/workflows/security-advisory.yml");
    for required in [
        "name: Security advisory",
        "pull_request:",
        "push:",
        "branches: [master]",
        "schedule:",
        "cron:",
        "workflow_dispatch:",
        "permissions:",
        "contents: read",
        "concurrency:",
        "cancel-in-progress: true",
        "runs-on: ubuntu-latest",
        "timeout-minutes:",
        "persist-credentials: false",
        "needs: workflow-lint",
        "rustup toolchain install 1.89.0 --profile minimal --no-self-update",
        "cargo metadata --locked --format-version 1",
        "uses: taiki-e/install-action@fe39cc19c8f6b1bc171c48a13a5da942d7cdecbd # v2.91.13",
        "tool: cargo-deny@0.22.3",
        "cargo deny check advisories bans sources",
        "actionlint",
        "1.7.12",
    ] {
        assert!(
            workflow.contains(required),
            "security workflow missing required content: {required}"
        );
    }
    for forbidden in [
        "pull_request_target",
        "secrets.",
        ": write",
        "actions/cache",
        "python3",
        "security_advisory_gate",
        "cargo-audit",
        "audit.toml",
        "upload-artifact",
        "--ignore",
        "git clone",
    ] {
        assert!(
            !workflow.contains(forbidden),
            "security workflow must not contain: {forbidden}"
        );
    }
    assert_actions_pinned(&workflow, 3);
}

#[test]
fn security_policy_config_and_docs_match_cargo_deny() {
    let policy = read_repo_file("deny.toml");
    for required in [
        "[advisories]",
        "version = 2",
        "ignore = []",
        "[bans]",
        "[sources]",
        "unknown-registry = \"deny\"",
        "unknown-git = \"deny\"",
        "allow-registry = [\"https://github.com/rust-lang/crates.io-index\"]",
        "allow-git = []",
    ] {
        assert!(policy.contains(required), "deny.toml missing: {required}");
    }
    assert!(
        !policy.to_lowercase().contains("[licenses]"),
        "licenses check is deferred and should not be enabled yet"
    );

    let docs = read_repo_file("docs/security-advisory.md");
    for required in [
        "cargo install cargo-deny --version 0.22.3 --locked --force",
        "cargo deny check advisories bans sources",
        "cargo test --locked --test specs ci_workflow_spec",
        "0.22.3",
        "taiki-e/install-action",
        "deny.toml",
        "cargo metadata --locked --format-version 1",
    ] {
        assert!(
            docs.contains(required),
            "docs/security-advisory.md missing: {required}"
        );
    }
    for forbidden in [
        "security_advisory_gate.py",
        "cargo-audit",
        ".cargo/audit.toml",
    ] {
        assert!(
            !docs.contains(forbidden),
            "docs/security-advisory.md still references legacy gate: {forbidden}"
        );
    }

    let readme = read_repo_file("README.md");
    assert!(readme.contains("cargo-deny"));
    assert!(readme.contains("cargo deny check advisories bans sources"));
    assert!(readme.contains("deny.toml"));
    assert!(!readme.contains("security_advisory_gate.py"));
    assert!(!readme.contains("cargo-audit"));

    let man = read_repo_file("racktui.1");
    assert!(man.contains("cargo-deny"));
    assert!(!man.contains("security_advisory_gate.py"));
    assert!(!man.contains("cargo-audit"));
}

#[test]
fn legacy_python_security_gate_is_removed() {
    for removed in [
        "scripts/security_advisory_gate.py",
        ".cargo/audit.toml",
        "tests/security_advisory_spec.rs",
        "tests/fixtures/security_advisory",
    ] {
        assert!(!repo_path(removed).exists(), "{removed} should be removed");
    }
}

#[test]
fn ci_workflow_runs_fmt_clippy_and_tests_on_pinned_rust() {
    let workflow = read_repo_file(".github/workflows/ci.yml");
    for required in [
        "name: CI",
        "pull_request:",
        "push:",
        "branches: [master]",
        "workflow_dispatch:",
        "permissions:",
        "contents: read",
        "concurrency:",
        "cancel-in-progress: true",
        "runs-on: ubuntu-latest",
        "timeout-minutes:",
        "persist-credentials: false",
        "rustup toolchain install 1.89.0 --profile minimal --no-self-update",
        "rustup default 1.89.0",
        "cargo fmt --all -- --check",
        "cargo clippy --locked --all-targets -- -D warnings",
        "cargo test --locked --all-targets",
    ] {
        assert!(
            workflow.contains(required),
            "ci workflow missing required content: {required}"
        );
    }
    for forbidden in [
        "pull_request_target",
        "secrets.",
        ": write",
        "actions/cache",
        "cargo deny",
        "cargo-deny",
        "security-advisory.yml",
    ] {
        assert!(
            !workflow.contains(forbidden),
            "ci workflow must not contain: {forbidden}"
        );
    }
    assert!(
        workflow
            .contains("uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1")
    );
    assert_actions_pinned(&workflow, 1);
}

#[test]
fn spec_docs_use_compact_template_and_index_workflows() {
    let template = read_repo_file("docs/specs/TEMPLATE.md");
    for heading in [
        "## Problem",
        "## Constraints",
        "## Acceptance Criteria",
        "## Test Mapping",
    ] {
        assert!(template.contains(heading), "template missing: {heading}");
    }
    assert!(!template.contains("## Scenarios"));
    assert!(!template.contains("**Given**"));

    let rules = read_repo_file("docs/specs/README.md");
    for required in [
        "Spec first",
        "Requirement IDs and Test Mapping",
        "Given/When/Then scenarios are optional",
        "process-level seam",
        "racktui::*",
        "0007-github-actions-security-advisory.md",
        "0018-ci-pipeline.md",
    ] {
        assert!(rules.contains(required), "spec README missing: {required}");
    }

    let test_source = read_repo_file("tests/specs/ci_workflow_spec.rs");
    for spec_file in [
        "docs/specs/0007-github-actions-security-advisory.md",
        "docs/specs/0018-ci-pipeline.md",
    ] {
        let spec = read_repo_file(spec_file);
        for heading in [
            "## Problem",
            "## Constraints",
            "## Acceptance Criteria",
            "## Test Mapping",
        ] {
            assert!(spec.contains(heading), "{spec_file} missing: {heading}");
        }
        assert!(
            !spec.contains("## Scenarios"),
            "{spec_file} still has Scenarios"
        );
        let (requirements_section, mapping_section) = spec
            .split_once("## Test Mapping")
            .unwrap_or_else(|| panic!("{spec_file} has no Test Mapping section"));
        let requirement_ids: Vec<&str> = requirements_section
            .lines()
            .filter_map(|line| line.trim().strip_prefix("- **"))
            .filter_map(|rest| rest.split("**").next())
            .collect();
        assert!(
            !requirement_ids.is_empty(),
            "{spec_file} has no requirement IDs"
        );
        for id in requirement_ids {
            let mapping_line = mapping_section
                .lines()
                .find(|line| {
                    line.split_once(" — ")
                        .map(|(_, ids)| ids.split(',').any(|item| item.trim() == id))
                        .unwrap_or(false)
                })
                .unwrap_or_else(|| panic!("{spec_file} has no Test Mapping entry for {id}"));
            let test_names: Vec<&str> = mapping_line
                .split('`')
                .skip(1)
                .step_by(2)
                .filter(|segment| !segment.contains('/') && !segment.ends_with(".rs"))
                .collect();
            assert!(!test_names.is_empty(), "no tests mapped for {id}");
            for test_name in test_names {
                assert!(
                    test_source.contains(&format!("fn {test_name}(")),
                    "mapped test {test_name} for {id} does not exist"
                );
            }
        }
    }
}
