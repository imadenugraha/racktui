# Changelog

All notable changes to Racktui are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.0.0] - 2027-01-02

### Added

- Lock background notice: the lock screen shows active detached File Transfer/Tunnel counts.
- `docs/specs/0018-ci-pipeline.md`, `docs/specs/0019-lock-session-boundaries.md`, and compact spec template; `docs/security-audit.md` records 1.0 readiness findings and residual risks.
- GitHub Actions CI workflow running formatting, warning-free Clippy, and tests on Rust 1.89.0; `cargo-deny` dependency policy (`deny.toml`) replacing the Python advisory gate.
- Single integration test crate (`tests/specs/main.rs` + per-spec modules) with shared support fixtures.

### Changed

- Split `src/app.rs` and `src/ui.rs` into feature modules under `src/app/` and `src/ui/` while preserving public `racktui::app::*` and `racktui::ui::*` paths.
- Locking closes terminal sessions, cancels pending terminal/SFTP connects, rejects pending Host Key prompts, and clears the clipboard; active File Transfers and running Tunnels intentionally continue in the background with results replayed after unlock, and stale events from prior unlock generations are ignored.
- Known Host trust/verdict is scoped per `address:port:key_type`; trusting one key type preserves other trusted key types.
- Version bumped from `0.2.0` to `1.0.0` for the first compatibility release after the security and engineering readiness phases.

### Fixed

- Zeroized app-owned secret copies (Vault plaintext buffers, KEK/DEK temporaries, model/form/lock-flow passwords, clipboard workers/read payloads, paste-read results, copy payloads, terminal/tunnel connect clones).
- `VaultKey` memory locking now fails closed when `mlock` fails instead of silently degrading.
- Vault writes use a unique same-directory temp file, file fsync, atomic rename, parent-directory fsync, and temp cleanup on failure; corrupted or unsupported-version Vault bytes fail clearly without overwriting the file.
- Envelope parsing rejects duplicate and out-of-range Backup Code wrap IDs.
- Eliminated all Clippy warnings; CI enforces `clippy --locked --all-targets -- -D warnings`.

### Removed

- Python security advisory wrapper (`scripts/security_advisory_gate.py`), `.cargo/audit.toml`, and their old fixtures/tests; advisory policy now uses `cargo-deny` (`advisories`, `bans`, `sources`).
- Legacy top-level `src/app.rs` and `src/ui.rs` file layout and per-file integration test binaries.

### Documentation

- Updated `README.md`, `racktui.1`, `AGENTS.md`, `GLOSSARY.md`, `PRODUCT.md`, `DESIGN.md`, `docs/security-advisory.md`, and capability specs for lock boundaries, known-host key types, storage/secret handling, cargo-deny, CI, compact specs, and test layout.
- Added `docs/adr/0004-v1-release-with-p2-deferred.md` recording explicit approval for the 1.0.0 release with P2 deferred, and `docs/specs/0020-secret-handling.md`.
- Filled the Apache-2.0 `LICENSE` copyright placeholder.

## [0.2.0] - 2026-12-31

### Added

- Terminal Selection in the embedded SSH terminal view: left-button drag selects visible linear text, highlights it with the active theme accent, and copies it automatically on release through `ClipboardService` with the existing 2-minute auto-clear and lock/exit clearing lifecycle. Empty trimmed selections and single clicks copy nothing.
- Bracketed paste forwarding: paste into the embedded terminal sends text unchanged when remote bracketed paste mode is off, and wraps it with `ESC[200~`/`ESC[201~` when the remote shell enables that mode.
- Terminal setup/restore output seam in `src/terminal.rs` (`init_terminal_output` and `restore_terminal_output`), wired into `src/main.rs`, with a `tests/cli_spec.rs` test proving mouse capture is enabled only when configured and disabled on restore.
- `AGENTS.md` with the current architecture, spec-driven development workflow, verification commands, mandatory Semantic Versioning and changelog rules, hard-violation remediation rules, and ask-user-when-confused escalation guidance.
- `CHANGELOG.md` tracking all changes after version `0.1.0`.
- `docs/specs/0017-terminal-selection.md` with requirements, scenarios, and test mapping for Terminal Selection and terminal paste behavior.
- `tests/terminal_selection_spec.rs` covering linear selection, visible scrollback selection, clipboard lifecycle, failure status, selection clearing, tab/UI clicks, and bracketed paste.

### Changed

- Terminal Selection clears on new click/drag, terminal input, paste, wheel scroll, tab/UI switch, resize, or new output on the active tab.
- User documentation now describes Terminal Selection and terminal paste behavior in `README.md`, `racktui.1`, `DESIGN.md`, `PRODUCT.md`, `GLOSSARY.md`, and `docs/specs/README.md`; `README.md` also adds the Gitdiagram architecture badge and syncs Debian/GitHub Release version examples to `0.2.0`.
- Version bumped from `0.1.0` to `0.2.0` for the backward-compatible Terminal Selection feature and terminal setup seam.
