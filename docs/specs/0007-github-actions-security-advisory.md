# GitHub Actions Dependency Security Policy

## Problem
Racktui pins many third-party crates in `Cargo.lock`, including cryptography, SSH, and SFTP dependencies. Without an automated policy check, vulnerable or disallowed dependency changes can merge unnoticed and newly published advisories go undetected.

## Constraints
- Use `cargo-deny` with a committed `deny.toml`; keep the check to advisories, bans, and sources (licenses deferred).
- No Python gate, report generator, staleness wrapper, or `.cargo/audit.toml`.
- Workflow only reads repository contents: no `pull_request_target`, no secrets, no write scopes, no cache of advisory data.

## Acceptance Criteria
- **SECADV-1**: `.github/workflows/security-advisory.yml` runs on `pull_request`, pushes to `master`, a daily `schedule`, and `workflow_dispatch`, with `contents: read`, concurrency cancellation, `ubuntu-latest`, bounded job timeouts, `persist-credentials: false`, and no `pull_request_target`, repository secrets, write permissions, or dependency cache.
- **SECADV-2**: The workflow verifies the committed lockfile with `cargo metadata --locked --format-version 1` before checking the dependencies pinned by `Cargo.lock`.
- **SECADV-3**: The workflow installs exactly `cargo-deny` 0.22.3 through full-SHA-pinned `taiki-e/install-action` (`v2.91.13`), and every action reference is pinned to a full commit SHA.
- **SECADV-4**: The dependency job runs `cargo deny check advisories bans sources` directly against the repository `deny.toml`, without ad-hoc `--ignore` flags, Python scripts, JSON reports, artifact uploads, or freshness/staleness wrappers.
- **SECADV-5**: `deny.toml` uses config version 2 with `[advisories] ignore = []`, `[bans]`, and `[sources]` allowing only the crates.io registry with unknown registries and git sources denied.
- **SECADV-6**: A `workflow-lint` job installs pinned actionlint 1.7.12 and the `cargo-deny` job depends on it, so workflow linting precedes the policy check.
- **SECADV-7**: `docs/security-advisory.md` documents the workflow contract, `deny.toml` policy, and exact local reproduction commands (`cargo install cargo-deny --version 0.22.3 --locked --force` and `cargo deny check advisories bans sources`); user-facing README/man references describe `cargo-deny`, not the removed Python gate or `cargo-audit`.
- **SECADV-8**: The legacy Python advisory script (`scripts/security_advisory_gate.py`), `.cargo/audit.toml`, security advisory fixtures/tests, and workflow references to them are removed.

## Test Mapping
- `security_workflow_uses_cargo_deny_and_hardening_contract` (`tests/specs/ci_workflow_spec.rs`) — SECADV-1, SECADV-2, SECADV-3, SECADV-4, SECADV-5, SECADV-6
- `security_policy_config_and_docs_match_cargo_deny` (`tests/specs/ci_workflow_spec.rs`) — SECADV-5, SECADV-7
- `legacy_python_security_gate_is_removed` (`tests/specs/ci_workflow_spec.rs`) — SECADV-4, SECADV-8
