# Changelog

All notable changes to Racktui are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
