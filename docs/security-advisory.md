# Security advisory gate

The `Security advisory` workflow runs the RustSec advisory gate against the
committed `Cargo.lock` on pull requests, pushes to `master`, a daily schedule,
and manual `workflow_dispatch`. It uses least-privilege `contents: read`
permissions, pinned actions and `cargo-audit` 0.23.0, fetches a fresh advisory
database into a runner-temp path, and fails closed if the tool or database is
unavailable.

## Local reproduction

Install the pinned tool and run the same entry point as CI:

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

Run the gate contract tests with:

```sh
cargo test --test security_advisory_spec
```

## Policy and exit codes

- Vulnerabilities fail the gate with exit code `1`.
- Warnings (unmaintained, unsound, yanked) are reported in the summary,
  annotations, and JSON report but do not fail the gate.
- Ignored advisories must be listed in `.cargo/audit.toml` with a rationale in
  review; they are still reported as ignored in the summary.
- Infrastructure, tool, or advisory database failures fail closed with exit
  code `2`, distinct from vulnerability findings.

## Workflow validation

The `workflow-lint` job installs SHA-256-verified actionlint `1.7.12` and lints
`.github/workflows`. The `security_advisory_spec` tests also assert the
workflow hardening contract locally.
