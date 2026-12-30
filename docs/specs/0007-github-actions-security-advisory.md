## Problem Statement

Racktui bergantung pada banyak crate Rust (termasuk crate kriptografi, SSH, SFTP, dan parsing) yang bisa punya security advisory baru kapan saja. Saat ini tidak ada GitHub Actions yang memeriksa advisory RustSec terhadap dependency yang terkunci, sehingga vulnerability bisa lolos di PR, baru diketahui setelah rilis, atau tidak terdeteksi sama sekali karena tidak ada jadwal pengecekan. Tidak ada juga jaminan bahwa CI gagal saat advisory berbahaya muncul atau bahwa database advisory yang dipakai benar-benar segar.

## Solution

Tambahkan GitHub Actions workflow untuk security advisory yang menjalankan audit RustSec terhadap dependency yang terkunci pada setiap pull request, push ke branch utama, jadwal berkala, dan manual dispatch. Workflow memakai permission minimal, action yang di-pin, tool audit yang di-pin, database advisory yang selalu segar, gagal tertutup jika database tidak bisa diambil, dan gagal jika ada vulnerability yang tidak di-ignore secara eksplisit. Hasil audit diringkas di job summary dan artifact mesin, dengan anotasi yang menyebut ID advisory, crate, versi, dan versi perbaikan tanpa membocorkan secret.

## Requirements

- **SECADV-1**: The workflow runs on pull requests, pushes to `master`, a daily schedule, and `workflow_dispatch` with read-only `contents: read` permissions, concurrency cancellation, an Ubuntu runner with a bounded timeout, no `pull_request_target`, no secrets, no write scopes, and no advisory caching.
- **SECADV-2**: The workflow verifies lockfile freshness with `cargo metadata --locked --format-version 1` (without `--no-deps`) and audits direct and transitive dependencies pinned by the committed `Cargo.lock`.
- **SECADV-3**: The workflow fetches a fresh RustSec advisory database into a fresh runner-temp path on every run before auditing, fails closed if fetching fails, and passes that fresh git snapshot to the gate in offline mode.
- **SECADV-4**: CI installs exactly `cargo-audit` 0.23.0 through a full-SHA-pinned setup action (`taiki-e/install-action` v2.91.13); checkout and artifact upload actions are also full-SHA pinned.
- **SECADV-5**: The `workflow-lint` job runs actionlint and the workflow hardening contract checks, and `rustsec-audit` depends on `workflow-lint` so lint/contract validation precedes audit.
- **SECADV-6**: A clean lockfile passes with exit code 0, a readable summary/report listing database commit, timestamp, and advisory count, and annotated/reported findings without secrets.
- **SECADV-7**: Unignored vulnerability findings fail with exit code 1 and report advisory ID, crate, installed version, and patched versions in the summary, annotations, and JSON artifact.
- **SECADV-8**: Unmaintained, unsound, yanked, and notice warnings are reported in the summary, annotations, and JSON artifact without failing the gate.
- **SECADV-9**: The gate owns ignore filtering from the committed `.cargo/audit.toml` policy while `cargo-audit` reports raw findings from a clean working directory; ignored findings pass but remain visible with ID, crate, installed version, patched versions, and `ignored` status; malformed policy fails closed; CI never uses ad-hoc `--ignore`.
- **SECADV-10**: Infrastructure, tool, policy, advisory-database, and output-write failures fail closed with exit code 2 distinct from vulnerability exit code 1, with concise stderr/summary when writable and no traceback, including failures during infrastructure-failure handling.
- **SECADV-11**: Online mode fails closed with exit code 2 when the audit report lacks non-null database commit/timestamp metadata or reports zero advisories.
- **SECADV-12**: Offline mode fails closed with exit code 2 when the local advisory database is missing, empty, unreadable, lacks determinable git version metadata, reports zero advisories, or is older than the documented 7-day staleness threshold; a fresh git snapshot is accepted.
- **SECADV-13**: Offline mode records the local git database commit and update timestamp in the summary, report, and logs even when `cargo-audit` leaves database metadata null.
- **SECADV-14**: A documented local reproduction command mirrors the workflow gate, pinned tool version, policy, offline staleness rules, and exit codes; documentation matches actual behavior.
- **SECADV-15**: The security gate stays self-contained in CI/workflow/script/docs without changing application Rust modules or existing product tests, and without automatic issue/PR creation or repository writes.
- **SECADV-16**: The machine-readable JSON report is uploaded as an artifact with retention even when the gate fails, and summary/report/annotation output never exposes secrets.
- **SECADV-17**: Spec 0007 lists requirement IDs mapped to actual tests, and `docs/specs/README.md` Rule 3 distinguishes product public-Rust-API seams from confirmed process-level seams for CI/packaging/workflow specs.

## User Stories

1. As a Racktui maintainer, I want the security advisory check to run automatically on every pull request so that vulnerable dependency changes are blocked before merge.
2. As a Racktui maintainer, I want the check to run on every push to the default branch so that direct pushes and merge commits are also audited.
3. As a Racktui maintainer, I want the check to run on a schedule even when there are no code changes so that newly published advisories against existing dependencies are discovered promptly.
4. As a Racktui maintainer, I want to trigger the check manually via workflow dispatch so that I can verify a dependency update or advisory ignore immediately.
5. As a Racktui maintainer, I want the audit to use the committed lockfile so that CI tests exactly the dependency versions intended for release.
6. As a Racktui maintainer, I want the audit to cover direct and transitive dependencies so that a vulnerable crate pulled in indirectly cannot hide behind a safe direct dependency.
7. As a Racktui maintainer, I want the audit to use the RustSec advisory database so that findings map to well-known advisory IDs and patched version information.
8. As a Racktui maintainer, I want the job to fail on vulnerabilities so that a red check is visible and blocks merge when required by branch protection.
9. As a Racktui maintainer, I want the job summary to list each finding with advisory ID, crate name, installed version, and patched version so that I can assess and fix it quickly.
10. As a Racktui maintainer, I want the job to upload a machine-readable audit report as an artifact so that release tooling or future automation can inspect findings.
11. As a Racktui maintainer, I want unmaintained, unsound, or yanked warnings to be reported so that dependency health is visible even when no CVE is involved.
12. As a Racktui maintainer, I want the failure policy for vulnerability findings to be unambiguous and fail closed so that warnings cannot accidentally let a known vulnerability pass as green.
13. As a Racktui maintainer, I want explicitly ignored advisories to require a documented, reviewed entry so that temporary risk acceptance is deliberate and visible.
14. As a Racktui maintainer, I want ignored advisories still shown in the summary as ignored so that suppressors are auditable rather than silent.
15. As a Racktui maintainer, I want the job to fail closed when the advisory database cannot be fetched or is stale so that a network problem cannot masquerade as a clean audit.
16. As a Racktui maintainer, I want the advisory database fetched fresh on every run so that cached data cannot hide a newly published advisory.
17. As a Racktui maintainer, I want the audit tool version pinned so that a new tool release cannot silently change exit codes or output format.
18. As a Racktui maintainer, I want third-party GitHub Actions pinned to immutable commits/releases so that a compromised action tag cannot run arbitrary code in this repository.
19. As a Racktui maintainer, I want workflow permissions restricted to read-only repository contents with no write scopes or repository secrets so that pull request runs cannot modify the repo.
20. As a Racktui maintainer, I want fork pull requests to run safely without privileged write permissions or pull_request_target so that untrusted PR code cannot exfiltrate secrets or abuse write tokens.
21. As a Racktui maintainer, I want the workflow to run on least-privilege GitHub-hosted Ubuntu runners with a bounded job timeout so that a hung audit cannot occupy a runner indefinitely.
22. As a Racktui maintainer, I want concurrent runs on the same ref cancelled when superseded so that obsolete PR/push runs do not waste minutes or produce stale statuses.
23. As a Racktui maintainer, I want the audit step to avoid exposing credentials or secret values in logs, annotations, summaries, or artifacts so that CI output is safe to share.
24. As a Racktui contributor, I want a clear failure message that names the advisory and remediation version so that I know what to upgrade without guessing.
25. As a Racktui contributor, I want the check to run independently of the full test suite so that security feedback is fast and a test failure does not hide an advisory failure.
26. As a Racktui contributor, I want the workflow to have a local reproduction command documented so that I can run the same advisory gate before pushing.
27. As a Racktui maintainer, I want the workflow configuration statically validated in CI or locally so that YAML syntax, expression, and shell errors are caught before GitHub runs it.
28. As a Racktui maintainer, I want existing Rust unit/integration tests to remain unchanged and unaffected by the new workflow so that security tooling does not fork product behavior.
29. As a Racktui maintainer, I want the workflow to work whether the repository is public or private and whether the PR comes from a branch or fork so that the security gate is reliable in normal collaboration.
30. As a Racktui maintainer, I want a scheduled failure to be visible in the Actions tab without automatically creating spam issues or PRs so that notification behavior stays predictable.
31. As a Racktui maintainer, I want the advisory database snapshot/version used by a run recorded in the log so that a past failure or success can be reproduced.
32. As a Racktui maintainer, I want audit failures to have distinct exit behavior from tool/database failures so that triage can tell a real vulnerability apart from infrastructure trouble.
33. As a Racktui maintainer, I want an offline/air-gapped fallback command to be possible using a local advisory database snapshot without changing workflow semantics, so that audits remain possible when network access is restricted.
34. As a Racktui maintainer, I want the spec and workflow to use RustSec advisory terminology consistently so that documentation and CI stay understandable.
35. As a Racktui maintainer, I want the workflow change to be self-contained and not require editing application Rust modules, so that the security gate can be added with zero product risk.

## Implementation Decisions

- One GitHub Actions workflow owns the security advisory gate; job runs on `ubuntu-latest` with a bounded timeout and `--locked` dependency resolution against the committed lockfile.
- Triggers: `pull_request`, `push` to the default branch, a documented recurring `schedule` (daily or weekly; chosen to discover advisories promptly without excessive noise), and `workflow_dispatch`. Concurrency cancels in-progress runs for the same ref; permissions are `contents: read` only, with no secrets and no write scopes.
- Use pinned RustSec tooling (`cargo-audit` 0.23.0) installed via the full-SHA-pinned `taiki-e/install-action` (v2.91.13) with `tool: cargo-audit@0.23.0`; rerun reproducibility comes from the lockfile and tool pin. The workflow verifies the committed lockfile with `cargo metadata --locked --format-version 1`, then explicitly clones a fresh RustSec advisory database into a fresh runner-temp path before auditing; a fetch failure fails the step before audit, caching is bypassed, and the gate validates the local git snapshot (including a 7-day staleness window) in offline mode.
- Audit policy: findings classified as vulnerabilities fail the job; warnings (unmaintained/unsound/yanked notices as reported by the tool) are reported in the summary and in the JSON artifact. The gate itself reads the committed `.cargo/audit.toml` ignore list while running `cargo-audit` from a clean temporary working directory so findings are raw; ignored findings pass but remain visible with ID, crate, installed version, patched versions, and ignored status. Malformed policy fails closed; no ad-hoc `--ignore` flags are used in CI. The exact exit behavior is wrapped by a thin audit entry point so vulnerability findings (`1`) and tool/database/policy/output failures (`2`) have distinct exit codes/messages; online mode fails closed when report database commit metadata is missing or advisory count is zero.
- Reporting: human-readable summary written to the GitHub Actions job summary with advisory ID, package, installed version, patched version(s), and ignored/test status; machine-readable JSON uploaded as an artifact with retention aligned to normal CI artifacts. No repository secrets or environment secrets are referenced or printed.
- Workflow hardening: third-party actions pinned to full-length commit SHAs (or immutable release SHAs with comments), `pull_request` rather than `pull_request_target`, minimal `permissions`, `persist-credentials: false` for checkout, no cache of advisory database, and no automatic issue/PR creation or repository writes on failure.
- A single documented local command mirrors the workflow audit step (same lockfile, same tool version/policy, support for a local advisory database path/offline mode) so contributors can reproduce results before pushing.
- The workflow is self-contained CI configuration plus optional helper script; no application modules, Vault/Storage/Domain/SSH product behavior, or existing test suites are changed.
- Static workflow validation runs as part of the security/CI checks in the `workflow-lint` job using actionlint and the workflow hardening contract tests, so invalid YAML, expressions, shell syntax, or unsafe permission patterns fail before GitHub executes them; `rustsec-audit` declares `needs: workflow-lint` so validation completes before the audit.

## Testing Decisions

- A good test verifies the advisory gate's external contract: given a lockfile and advisory database/tool state, the gate exits/passes/fails with the right summary/annotations and distinct failure classes; it does not test internal implementation details of YAML or script structure unnecessarily.
- Highest feasible seam is the workflow's audit entry point (a single command/job step) invoked locally and by GitHub Actions. Tests exercise that entry point with controlled inputs rather than mocking internal functions:
  - clean lockfile with no advisories passes with exit 0 and a clean summary;
  - lockfile fixture containing a known vulnerable crate/version fails with the vulnerability exit code (distinct from the infrastructure exit code) and reports advisory ID/crate/patched version;
  - ignored advisory entry is reported as ignored and passes only under the documented policy;
  - unavailable/corrupt advisory database fails closed with the infrastructure exit code, distinct from vulnerability failure;
  - tool output containing warnings reports them without treating them as vulnerabilities under the chosen policy.
- Workflow configuration is statically validated with `actionlint` (and shellcheck integration if available) during local/CI verification; tests assert required triggers, read-only permissions, pinned action references, timeout, and absence of `pull_request_target`/secrets as the workflow contract.
- GitHub-hosted integration verification is a manual/scheduled smoke run via `workflow_dispatch` and a test PR/push verifying the check appears and blocks when required; scheduled cron syntax is covered by actionlint and one observed scheduled run when the repository is hosted on GitHub.
- Prior art: existing integration specs in this repository test public seams with fixture inputs and injected/fake boundaries; the audit entry point follows the same fixture-driven, external-behavior approach with advisory database/tool fixtures. Existing product tests remain untouched and continue to run independently.

## Test Mapping

- `workflow_and_policy_enforce_security_hardening_contract` — SECADV-1, SECADV-2, SECADV-4, SECADV-5
- `audit_uses_fresh_database_by_default_and_accepts_local_offline_snapshot` — SECADV-3, SECADV-12
- `clean_lockfile_passes_with_clean_summary_and_report` — SECADV-6, SECADV-16
- `vulnerable_lockfile_fails_with_advisory_details_and_annotations` — SECADV-7
- `warnings_are_reported_without_failing_the_gate` — SECADV-8
- `ignored_advisory_is_filtered_by_gate_and_reported_with_details`, `invalid_ignore_policy_fails_closed` — SECADV-9
- `infrastructure_failures_fail_closed_with_distinct_exit_code`, `output_write_failures_fail_closed_without_traceback` — SECADV-10
- `online_mode_rejects_missing_database_commit_and_empty_advisories` — SECADV-11
- `offline_mode_rejects_empty_and_unversioned_databases`, `offline_mode_rejects_stale_database_snapshot`, `offline_mode_rejects_empty_advisory_database_count` — SECADV-12
- `offline_mode_records_git_database_metadata_when_tool_report_omits_it` — SECADV-13
- `workflow_and_policy_enforce_security_hardening_contract` — SECADV-14, SECADV-15, SECADV-16
- `spec_requirements_are_mapped_to_tests_and_process_seam_is_documented` — SECADV-17

## Out of Scope

- Creating, editing, or publishing GitHub Security Advisories through the GitHub API, or automatically opening GitHub issues/PRs on findings.
- Dependabot configuration/auto-PRs, CodeQL/SAST, secret scanning, dependency review action, SBOM generation, license/source policy enforcement (cargo-deny bans/sources), or container/OS package vulnerability scanning.
- Automatically upgrading or patching dependencies; the workflow only reports and gates.
- Setting branch protection or required status checks in repository settings.
- Signed artifacts, SLSA provenance, runner self-hosting, or non-GitHub CI providers.
- Scanning application logic for vulnerabilities (the gate audits dependency security advisories, not Racktui code).
- Modifying the Debian package workflow/spec or app behavior.

## Further Notes

- Current repository has no existing GitHub Actions workflows; this spec introduces the first CI workflow and establishes its hardening conventions for future workflows.
- The advisory gate is intentionally separate from the full test suite so a failing test does not mask an advisory failure and vice versa.
- Network access to fetch the RustSec advisory database is a runtime requirement of the scheduled/PR job; fail-closed behavior is deliberate, and the documented offline command exists for environments that cannot reach the network.
- Terms follow repository glossary where applicable; this spec concerns dependency security advisories and does not change Vault, Host, Key, Tunnel, File Transfer, Export, or Import semantics.
