# AGENTS.md

Guidance for AI coding agents working in this repository.

## Project Snapshot

Racktui is a Rust terminal UI for managing servers from one local encrypted Vault. It combines Host, Folder, Tag, Key, Known Host, Tunnel, and SFTP File Transfer management with embedded SSH terminal tabs.

- Language/toolchain: Rust 1.89, edition 2024 (`Cargo.toml`).
- Runtime model: Tokio async workers plus a synchronous ratatui/crossterm event loop.
- Main crates: `ratatui`, `crossterm`, `tokio`, `russh`, `russh-sftp`, `vt100`, `argon2`, `chacha20poly1305`, `serde`, `toml`, `zeroize`.
- Binary and library share the same package: `src/main.rs` starts the CLI/TUI; `src/lib.rs` exports the testable modules.
- User-facing docs are mostly Indonesian; specs are English; existing ADRs may be Indonesian. Follow the language of the file being edited.
- Canonical domain terms live in `GLOSSARY.md`. Use them exactly (for example **Vault**, **Master Password**, **Backup Code**, **Host**, **Key**, **Tunnel**, **Export**, **Import**, **Terminal Selection**).

## Current Architecture

### Runtime Flow

`src/main.rs`:

1. Handles non-interactive CLI flags (`--version`/`-V`, `--help`/`-h`) before touching the Vault or terminal.
2. Enables raw mode, then calls `terminal::init_terminal_output` for alternate screen, bracketed paste, and optional mouse capture (`config.mouse`).
3. Reads crossterm input events on a background thread and sends them over an unbounded channel.
4. Runs a `tokio::select!` loop that merges:
   - terminal input events -> `App::handle_input`
   - background async events (`AppEvent`) -> `App::handle_event`
   - a 200 ms tick -> `App::on_tick` (clipboard expiry polling, pending prompts, auto-lock)
5. Draws `App::render` after every event/tick, then shuts down and restores the terminal on exit.

The UI event loop MUST stay non-blocking. Network, SFTP, tunnel, and clipboard work runs in background tasks/threads and reports back through channels/events.

### Modules

| Module | Responsibility |
|---|---|
| `src/app/` | Application state machine (`Mode::Lock`, `Mode::ShowCodes`, `Mode::Main`), split by feature: `mod.rs`/`state.rs` (state, re-exports, detached runtime), `auth.rs` (lock/setup/import/export flows), `hosts.rs`, `keys.rs`, `tunnels.rs`, `transfer.rs`, `terminal.rs`, `forms.rs`, `paste.rs`, `codes.rs`, `input.rs`, `events.rs`. Preserves all public `racktui::app::*` paths. |
| `src/ui/` | Pure ratatui rendering from `App`/`MainState`, split into `mod.rs`, `theme.rs`, `widgets.rs`, `lock.rs`, `main_view.rs`, `hosts_view.rs`, `transfer_view.rs`, `terminal.rs`, `overlays.rs`; GitHub Dark/GitHub White palettes; minimum viewport 72x20; populates `click_zones` every frame and updates terminal viewport geometry/parser size. |
| `src/forms.rs` | Form state and field kinds (`Text`, `Masked`, `Choice`), zeroizing `SecretInput`/masked fields, form purposes, confirm/conflict modals, `ClickAction`, `UiCommand`, pending transfer actions. |
| `src/ui_events.rs` | Boundary message types: `TerminalCmd` (UI -> terminal task), `AppEvent` (workers -> app), `FileEntry`, event sender alias. |
| `src/model.rs` | Serde data model stored in the Vault: hosts, folders, keys, tunnels, known hosts, auth methods, tunnel kinds; per-record secret zeroization on drop. |
| `src/crypto.rs` | Single-file Vault envelope: Argon2id KDF, XChaCha20-Poly1305 AEAD, random vault key with fail-closed `mlock`/zeroize, 10 single-use Backup Code wraps, password rotation, Export/Import payload creation. |
| `src/storage.rs` | XDG paths, `Config` (`auto_lock_secs`, `mouse`, `theme`, `last_local_dir`), unique temp + file/directory fsync atomic mode-`0600` writes, single-instance lock, core-dump disable. Corrupted/unsupported Vault bytes fail parse without overwriting. |
| `src/domain.rs` | Pure rules shared by UI, network, and tests: host filtering, tag/port parsing, Known Host verdicts scoped by address+port+key_type, tunnel validation. |
| `src/ssh.rs` | Async russh connections, authentication (Key/Password/Agent), explicit Known Host prompt flow (per key type), remote forwarding hook, embedded PTY terminal spawning (`spawn_terminal` returns sender + abort handle). |
| `src/sftp.rs` | Async SFTP connect (returns abort handle)/list/upload/download/rename/delete/mkdir operations and disconnect handling. |
| `src/tunnel.rs` | Local, remote, and dynamic/SOCKS5 port forwarding using SSH connections. |
| `src/clipboard.rs` | `ClipboardService`: bounded background copy/clear/paste-read with zeroized payload copies, Wayland (`wl-copy`/`wl-paste`), X11 (`xclip`/`xsel`), OSC 52 fallback, 120-second auto-clear, lock/exit clear, injectable `ClipboardBackend` and `Clock` seams. |
| `src/terminal.rs` | Terminal setup/restore command output to a generic `Write`: alternate screen, bracketed paste, optional mouse capture enable/disable, cursor restore. |
| `src/main.rs` | CLI entrypoint and terminal event loop; uses `terminal::init_terminal_output`/`restore_terminal_output` around raw-mode setup and shutdown. |
| `tests/specs/` | Single integration test crate (`main.rs` + one module per `*_spec.rs`) with shared `support/` fixtures; includes process/workflow contract specs. |

### State and Security Invariants

- One encrypted Vault file contains all access data. The Master Password is never stored and cannot be recovered; Backup Codes are the only recovery path. Format changes before 1.0.0 are allowed only with a clear unsupported-version error and never overwrite the old file; there is no automatic migration.
- Vault writes use a unique `0600` temp file, file fsync, atomic rename, parent-directory fsync, and cleanup on failure; core dumps are disabled. `VaultKey::new` fails closed when `mlock` fails. App-owned secret copies (`VaultData`/model clones, plaintext buffers, KEK/DEK temporaries, forms, clipboard worker payloads, lock-flow passwords) are zeroized on drop/after use; `mlock` covers the 32-byte vault key only.
- **Locked** drops the unlocked `MainState`/`VaultKey`, closes SSH terminal sessions, cancels pending terminal/SFTP connects, rejects pending Host Key prompts, and clears the clipboard immediately. Active **File Transfer** and running **Tunnel** tasks are the deliberate exception: they stay running in the background with their SSH handles/needed secrets in memory across manual and auto lock, results/errors are retained and shown after the next unlock, the lock screen shows a background-active indicator, and `shutdown()`/app exit stops them. Monotonic tab/session IDs and event guards keep stale worker events from mutating later unlock generations.
- Clipboard payloads are never logged or shown in status text. Clipboard copy uses the shared 2-minute auto-clear lifecycle, including Terminal Selection copies.
- Known Host verdicts are per address+port+key_type; changed keys of the same type block connection until explicitly confirmed, while trusting one key type preserves other trusted key types. Destructive and trust prompts default to safe rejection.
- Embedded terminal tabs use `vt100::Parser`; terminal paste respects remote bracketed paste mode (`ESC[200~`/`ESC[201~`) when enabled. Terminal Selection is linear, mouse-drag only, visible-viewport only, and copies on release.
- Keyboard operation is primary; mouse actions mirror keyboard paths where possible. The only deliberate mouse-only selection path is Terminal Selection in the terminal view.
- UI chrome uses explicit theme palette tokens, not terminal default colors.
- Dependency security uses `cargo-deny` (`advisories`, `bans`, `sources`) with committed `deny.toml`; the Python advisory gate and `.cargo/audit.toml` are gone. CI runs `fmt`, warning-free `clippy -- -D warnings`, and tests on Rust 1.89.0; the separate security workflow runs `cargo deny` on PR/push/daily/manual.

## Development Method

### 1. Spec-Driven Development (SDD)

Repository SDD rules are in `docs/specs/README.md`:

1. **Spec first.** For every behavior change, add or update a capability spec in `docs/specs/` before implementation. New and materially changed specs use `docs/specs/TEMPLATE.md`: Problem, Constraints, Acceptance Criteria with stable IDs, and Test Mapping; keep them concise (1–2 pages), Given/When/Then is optional. Existing specs are not rewritten for style only.
2. **One vertical slice.** Write a failing integration test at an agreed public seam first, make the smallest implementation change to pass, then repeat. Do not batch unrelated tests.
3. **Public seams only.** Product behavior tests import `racktui::*` public APIs from modules under `tests/specs/*_spec.rs` (single integration crate `tests/specs/main.rs`). Do not test private helpers or mock internal modules. CI/packaging/workflow specs may use confirmed process seams (command/workflow artifact).
4. **Keep the map honest.** Update `docs/specs/README.md` and each spec's Test Mapping with the exact test name and file for every requirement.
5. **Refactor separately.** Keep behavior changes and pure refactors distinct in intent.

Agreed public test seams are listed in `docs/specs/README.md`. Fake SSH/SFTP servers, fake clipboard backends, and fake clocks live under `tests/specs/support/`.

### 2. Domain, Design, and Docs

- Use canonical terms from `GLOSSARY.md` in code, UI, specs, and docs. Add a new glossary term when a new domain concept is resolved.
- Update `DESIGN.md` and `PRODUCT.md` when UI behavior, layout, interaction, or product capabilities change.
- Update user docs when behavior changes: `README.md` (Indonesian), `racktui.1` man page, and relevant `docs/specs/*.md`.
- Add an ADR only when a decision is hard to reverse, surprising without context, and the result of a real trade-off.
- Keep security behavior explicit and honest; surface failures instead of hiding them.

### 3. Verification

Run the relevant checks before finishing:

```sh
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo deny check advisories bans sources
```

`Makefile` equivalents: `make fmt-check`, `make test`, `make check`, `make clippy`. Clippy must stay warning-free (CI uses `-D warnings`); do not weaken lint checks. Debian packaging changes additionally require `make deb` or container verification as documented in `README.md` and `docs/specs/0005-debian-package.md`.

Keep changes minimal and consistent with surrounding code. Do not add undocumented dependencies or alter Debian runtime dependencies without updating the packaging spec and verifier. Preserve existing comments unless asked to remove them.

### 4. Review, Hard Violations, and Escalation

- **Hard violations are blocking.** AI/agents MUST avoid hard violations and MUST NOT leave any hard violation unresolved before commit or push. Hard violations include documented-standard breaches, failing tests, spec/requirement mismatches, actual correctness/security/data-loss bugs, and version/changelog rule breaches. Baseline code-smell findings are judgement calls unless a documented repository standard makes them hard.
- If a review or self-check finds a hard violation, fix it and re-run verification. Do not dismiss, suppress, ignore, or bypass it. If fixing it requires a product decision or would exceed the requested scope, stop and ask the user before proceeding.
- **Ask the user when confused.** If AI/agents are confused, instructions conflict, requirements are ambiguous, facts are missing, or a decision affects behavior, security, scope, or versioning, stop and ask the user a concise question with context, options, and a recommendation. Do not guess, invent requirements, or silently choose.
- Look up facts yourself when possible (read the repository, docs, tests, and tool output). The remaining decisions belong to the user; wait for the answer before acting.

## Versioning and Changelog (Mandatory)

This project MUST use [Semantic Versioning 2.0.0](https://semver.org/) for every change after version `0.1.0`.

### Rules

1. **Version source of truth:** `[package].version` in `Cargo.toml`. Keep the root `racktui` package version in `Cargo.lock` in sync.
2. **Every change bumps the version** according to SemVer:
   - MAJOR (`X.0.0`): incompatible public API or breaking changes once at `1.0.0+`.
   - MINOR (`X.Y.0`): backward-compatible new functionality.
   - PATCH (`X.Y.Z`): backward-compatible bug fixes and documentation/tooling corrections.
   - While still in `0.y.z` initial development, treat new functionality or breaking changes as a MINOR bump (`0.(y+1).0`) and backward-compatible fixes as a PATCH bump (`0.y.(z+1)`). Do not reset or reuse an existing version.
   - Graduating `0.y.z` to `1.0.0` requires explicit user approval, an ADR recording the compatibility commitment and deferred scope, and a matching changelog entry.
3. **All changes after version `0.1.0` MUST be recorded in `CHANGELOG.md`.** No change is complete until its changelog entry exists. Include feature, fix, security, packaging, documentation, and repository-governance changes.
4. **Changelog format:** keep the newest version at the top. Each version section has an ISO date (`YYYY-MM-DD`) and categorized bullets such as `Added`, `Changed`, `Fixed`, `Removed`, `Security`, and `Documentation`. Mention user-visible behavior and any notable internal/tooling changes. Do not rewrite released changelog history except to correct factual errors.
5. **Release tags:** tags use `v<version>` and MUST exactly match `Cargo.toml` (for example `v1.0.0` for version `1.0.0`). The GitHub Release workflow enforces this match before building/publishing.
6. **Do not leave unreleased changes undocumented.** If a change is made after `0.1.0` and before a release, bump the next SemVer version and document it in `CHANGELOG.md` as part of the change.

### Definition of Done

A change is done only when:

- spec and failing test were added/updated first (for behavior changes),
- implementation and public-seam tests pass,
- docs/glossary/man page are updated when behavior or interface changed,
- `Cargo.toml` and `Cargo.lock` versions follow SemVer,
- `CHANGELOG.md` contains an entry for the change,
- `cargo fmt --all -- --check`, `cargo test --locked --all-targets`, and `cargo clippy --locked --all-targets -- -D warnings` have been run.
