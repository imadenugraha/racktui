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
| Clipboard | `racktui::clipboard` | Copy/clear policy, backend fallback, timeout, 120-second auto-clear, OSC 52 encoding | Real OS clipboard/terminal support, visual layout |

## Specs

- [0001-vault.md](0001-vault.md) — encrypted vault, backup codes, export/import
- [0002-storage.md](0002-storage.md) — paths, config, atomic writes, backups, lock
- [0003-domain.md](0003-domain.md) — host filtering, tags/ports, known hosts, tunnels
- [0004-ssh-boundary.md](0004-ssh-boundary.md) — SSH auth, PTY, SFTP, tunnels
- [0005-debian-package.md](0005-debian-package.md) — Debian package build, CLI flags, verification
- [0006-clipboard-auto-clear.md](0006-clipboard-auto-clear.md) — clipboard backends, fallback, 2-minute auto-clear

## Adding a change

Copy [TEMPLATE.md](TEMPLATE.md), assign requirement IDs (`CAPABILITY-N`), add
Given/When/Then scenarios, then write the first failing test in the matching
`tests/*_spec.rs` file.
