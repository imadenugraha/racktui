# Security advisory gate

The `Security advisory` workflow runs the RustSec advisory gate against the
committed `Cargo.lock` on pull requests, pushes to `master`, a daily schedule,
and manual `workflow_dispatch`. It uses least-privilege `contents: read`
permissions, full-SHA-pinned actions, and installs exactly `cargo-audit` 0.23.0
through the pinned `taiki-e/install-action` action (`v2.91.13` at commit
`fe39cc19c8f6b1bc171c48a13a5da942d7cdecbd`). No cache is used for advisory
data.

Before auditing, the workflow verifies the committed lockfile with
`cargo metadata --locked --format-version 1`, fails the job if fetching the
fresh RustSec advisory database fails, and clones
`https://github.com/rustsec/advisory-db.git` into a fresh
`$RUNNER_TEMP/rustsec-advisory-db` path. The gate then runs in offline mode
against that snapshot. The `rustsec-audit` job depends on `workflow-lint`, which
runs actionlint and the workflow hardening contract tests first.

## Local reproduction

Install the pinned tool and run the same entry point as CI (online mode, which
lets `cargo-audit` fetch/update its advisory database):

```sh
cargo install cargo-audit --version 0.23.0 --locked --force
python3 scripts/security_advisory_gate.py --lockfile Cargo.lock
```

Optional summary and machine-readable report files:

```sh
python3 scripts/security_advisory_gate.py \
  --lockfile Cargo.lock \
  --summary /tmp/security-summary.md \
  --report /tmp/security-report.json
```

Offline/air-gapped mode with a local advisory database snapshot:

```sh
python3 scripts/security_advisory_gate.py \
  --lockfile Cargo.lock \
  --offline --db /path/to/advisory-db
```

An offline snapshot must be a git clone with a determinable `HEAD` commit and
commit timestamp no older than 7 days, and the audit report must contain
non-empty advisory data (positive advisory count). Missing, empty, unversioned,
unreadable, or stale snapshots fail closed with exit code `2`. The gate records
the database commit and update timestamp in the summary, report, and logs even
when `cargo-audit --no-fetch` returns null database metadata; it derives them
from the local git advisory database.

Run the gate contract tests with:

```sh
cargo test --test security_advisory_spec
```

## Policy and exit codes

- Exit code `0`: pass (no vulnerabilities; warnings and ignored advisories are
  reported).
- Exit code `1`: one or more unignored vulnerability findings.
- Exit code `2`: infrastructure, tool, policy, advisory database, or output
  write failure. The gate fails closed, prints a concise error to stderr (no
  traceback), and writes an infrastructure-error summary/report when those
  output paths are writable. Online mode fails closed if the audit report lacks
  non-null database commit metadata or reports zero advisories.
- Warnings (unmaintained, unsound, yanked) are reported in the summary,
  annotations, and JSON report but do not fail the gate.
- The gate owns ignore filtering from the committed `.cargo/audit.toml` policy
  at `<lockfile-dir>/.cargo/audit.toml` (falling back to the current directory
  policy when the lockfile directory has none). The format is a list of
  advisory IDs:

  ```toml
  [advisories]
  ignore = ["RUSTSEC-YYYY-NNNN"]
  ```

  `cargo-audit` is run from a clean temporary working directory so repository
  config cannot pre-filter findings; CI never passes ad-hoc `--ignore` flags.
  Ignored findings are still reported in the summary and report with advisory
  ID, crate, installed version, patched versions, and `ignored` status; they do
  not fail the gate. Every ignored entry requires a documented rationale in
  review (owner, why the risk is accepted, expiry), not just the ID.
  Malformed policy fails closed with exit code `2`.

## Workflow validation

The `workflow-lint` job installs SHA-256-verified actionlint `1.7.12`, lints
`.github/workflows`, and runs the workflow hardening contract tests. The
`security_advisory_spec` tests also assert the workflow hardening contract
locally, including lockfile freshness, pinned tool installation, fresh database
fetch, and read-only permissions.
