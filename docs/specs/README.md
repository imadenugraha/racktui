# Racktui Specs (SDD)

Spec-Driven Development rule for this repository:

1. **Spec first.** Every behavior change updates or adds a capability spec here
   before implementation.
2. **One vertical slice.** Write one failing test at an agreed public seam, make
   the smallest implementation change to pass it, repeat. Do not batch tests.
3. **Public seams only.** Product behavior specs test the public Rust API by
   importing `racktui::*` from integration tests in `tests/`; do not test
   private helpers or mock internal modules. CI, packaging, and workflow specs
   may use a confirmed process-level seam (a command or workflow artifact)
   instead of `racktui::*` imports, while still testing external behavior
   rather than private helpers.
4. **Keep the map honest.** Each requirement lists the test(s) that prove it.
5. **Refactor separately.** Behavior-changing and refactor commits stay distinct
   in intent so tests remain the spec, not implementation coupling.

## Agreed seams

| Seam | Module | Catches | Misses |
|------|--------|---------|--------|
| Vault | `racktui::crypto` | Encryption, KDF, backup-code rotation, export/import format | UI flow, storage permissions |
| Storage | `racktui::storage` | Atomic writes, `0600` permissions, backups, config, single-instance lock | Encryption correctness |
| Domain | `racktui::domain` | Host filtering, tag/port parsing, known-host verdicts, tunnel rules | Rendering, network I/O |
| SSH/SFTP boundary | `racktui::ssh`, `sftp`, `tunnel` | Auth, host-key prompts, PTY, SFTP operations, port forwarding | Visual layout, animation |
| Clipboard | `racktui::clipboard` | Copy/clear/paste-read policy, backend fallback, timeout, 120-second auto-clear, OSC 52 encoding | Real OS clipboard/terminal support, visual layout |
| App/Forms/UI events | `racktui::app`, `racktui::forms`, `racktui::ui_events` | Lock/main state transitions, keyboard and mouse routing, form modals, terminal workspace lifecycle, copy feedback targets | Rendering geometry and colors, real terminal and SSH I/O, real OS clipboard backends |

## Specs

- [0001-vault.md](0001-vault.md) — encrypted vault, backup codes, export/import
- [0002-storage.md](0002-storage.md) — paths, config, atomic writes, backups, lock
- [0003-domain.md](0003-domain.md) — host filtering, tags/ports, known hosts, tunnels
- [0004-ssh-boundary.md](0004-ssh-boundary.md) — SSH auth, PTY, SFTP, tunnels
- [0005-debian-package.md](0005-debian-package.md) — Debian package build, CLI flags, verification
- [0006-clipboard-auto-clear.md](0006-clipboard-auto-clear.md) — clipboard backends, fallback, 2-minute auto-clear
- [0007-github-actions-security-advisory.md](0007-github-actions-security-advisory.md) — RustSec advisory gate, pinned workflow, exit codes, policy ignores
- [0008-critical-safety-fixes.md](0008-critical-safety-fixes.md) — lock shortcuts, safe Enter defaults, host-key comparison, explicit themes, Import/Export safeguards
- [0009-terminal-workspace-and-codes.md](0009-terminal-workspace-and-codes.md) — visible UI tab, centered copyable Backup Codes, terminal disconnect stays in terminal view
- [0010-github-themes.md](0010-github-themes.md) — explicit GitHub Dark and GitHub White palettes independent of terminal theme
- [0011-form-clipboard-paste.md](0011-form-clipboard-paste.md) — clipboard paste in form fields, visible Paste action, actionable read error
- [0012-sftp-disconnect.md](0012-sftp-disconnect.md) — explicit SFTP disconnect via button or Ctrl+D, cancel active transfer, close SSH handle
- [0013-master-password-entry.md](0013-master-password-entry.md) — keyboard entry, clipboard paste, strong password generation
- [0014-ascii-art.md](0014-ascii-art.md) — centered RACKTUI ASCII wordmark on lock/setup screens and README
- [0015-lock-hint-fit.md](0015-lock-hint-fit.md) — full hint text and 2-line wrap in lock modals
- [0016-github-releases.md](0016-github-releases.md) — tag/manual GitHub Release workflow with tar.gz binary asset
- [0017-terminal-selection.md](0017-terminal-selection.md) — mouse drag Terminal Selection, copy lifecycle, bracketed paste forwarding

## Adding a change

Copy [TEMPLATE.md](TEMPLATE.md), assign requirement IDs (`CAPABILITY-N`), add
Given/When/Then scenarios, then write the first failing test in the matching
`tests/*_spec.rs` file.
