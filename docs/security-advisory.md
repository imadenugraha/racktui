# Dependency security policy

The `Security advisory` workflow runs `cargo-deny` against the committed
`Cargo.lock` on pull requests, pushes to `master`, a daily schedule
(`17 3 * * *`), and manual `workflow_dispatch`. It uses `contents: read`
permissions, cancels superseded runs, pins actions to full commit SHAs, and
installs exactly `cargo-deny` 0.22.3 through the pinned
`taiki-e/install-action` action (`v2.91.13` at commit
`fe39cc19c8f6b1bc171c48a13a5da942d7cdecbd`).

The `workflow-lint` job installs SHA-256-verified actionlint 1.7.12 and lints
`.github/workflows`; the `cargo-deny` job depends on it, installs Rust 1.89.0,
verifies the committed lockfile with `cargo metadata --locked --format-version 1`,
and runs:

```sh
cargo deny check advisories bans sources
```

## Policy (`deny.toml`)

- **advisories**: config version 2 with `ignore = []`. Vulnerabilities fail;
  cargo-deny warning defaults (such as yanked crates) are reported. Ignored
  advisories require a reviewed rationale (owner, why accepted, expiry); do not
  pass ad-hoc `--ignore` flags in CI.
- **bans**: duplicate versions are warnings; no banned crates are configured.
- **sources**: only the crates.io registry is allowed; unknown registries and
  git sources are denied.
- **licenses**: deferred and not checked yet.

No Python gate, report artifact, or advisory-database staleness wrapper is
used; `cargo-deny` fetches the RustSec database itself on every run.

## Local reproduction

Install the pinned tool and run the same check as CI:

```sh
cargo install cargo-deny --version 0.22.3 --locked --force
cargo deny check advisories bans sources
```

Run the workflow/config contract tests with:

```sh
cargo test --locked --test specs ci_workflow_spec
```
