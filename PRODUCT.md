# Product

<!-- impeccable:product-schema 1 -->

## Platform

terminal

## Users

Single system administrator or developer managing personal or work servers from a Linux/Unix terminal. The job is to store server access and run SSH sessions, tunnels, and file transfers from one terminal application without handing access data to a third party.

## Product Purpose

Racktui stores Host, Key, Tunnel, and Known Host data in one locally encrypted Vault and runs SSH, port forwarding, and SFTP File Transfer from the same TUI. Success means the user can manage servers quickly and safely from a terminal while keeping all access data local and under their control.

## Positioning

One local encrypted Vault plus the full server workflow in one terminal UI. Unlike hosted server-management services, Racktui has no third-party storage or processing of server access data.

## Operating Context

- Terminal TUI on Linux/Unix; requires a TTY and a terminal at least 72x20.
- Modules: Hosts, Keys, Tunnels, Transfer (SFTP), and embedded SSH terminals.
- XDG config/data directories; one instance lock; Debian package target.
- Optional clipboard backends: Wayland (`wl-copy`/`wl-paste`), X11 (`xclip`/`xsel`), and OSC 52 terminal fallback.
- User-facing README and glossary use Indonesian; specs are written in English; existing ADRs are Indonesian and ADR language follows the existing files (Indonesian or English as written).

## Capabilities and Constraints

- Rust 1.89+ application (edition 2024); TUI built with ratatui/crossterm and embedded PTY terminal tabs (prefix `Ctrl+B`).
- Single Vault file encrypted with AEAD (XChaCha20-Poly1305) and key derivation via Argon2id; atomic writes with mode `0600`.
- Master Password is never stored, cannot be recovered, and must be at least 12 characters.
- Each Vault has 10 single-use Backup Codes; using one forces a new Master Password and regenerates all codes.
- Vault data covers Hosts (folder, tags, password/SSH key auth), Keys (generate/import), Tunnels (local, remote, dynamic/SOCKS5), and Known Hosts.
- Export contains Vault data without Backup Codes and uses a separate passphrase; Import replaces the Vault after confirmation with an automatic backup.
- Locking clears the Vault key and Clipboard, closes SSH terminal sessions and pending connects, and rejects pending Host Key prompts. Active File Transfers and running Tunnels intentionally keep running in the background with their task SSH handles/secrets in memory; their results are held until the next unlock, and exiting the application stops them.
- Clipboard copy uses optional native/OSC 52 backends, auto-clears after 2 minutes, and clears immediately on lock or exit; clipboard payloads are never logged or shown in status.
- Terminal view supports linear mouse-drag Terminal Selection with automatic clipboard copy on release, plus bracketed paste forwarding when the remote terminal enables that mode.
- Master Password and Backup Code fields accept keyboard input, clipboard paste, and strong-password generation on new-password screens.
- Readme/GLOSSARY terminology is canonical: Vault, Master Password, Backup Code, Locked/Unlocked, Host, Folder, Tag, Key, Known Host, Tunnel, File Transfer, Export, Import.

## Brand Commitments

- Name: Racktui.
- Local-first, personal-tool philosophy: server access data stays in a local encrypted Vault and is never handed to a third-party service.
- Security behavior must be explicit and honest; failures or limits are surfaced to the user rather than hidden.

## Evidence on Hand

- `README.md` — product overview, features, usage, security notes.
- `GLOSSARY.md` — canonical domain terms.
- `docs/specs/` — capability specs and test mappings.
- `docs/adr/` — architecture decisions for single Vault, embedded PTY, and Backup Code recovery.
- `racktui.1` — CLI and security man page.
- No marketing assets, screenshots, testimonials, or external benchmarks exist in the repository.

## Product Principles

1. Keep access data local and encrypted; never depend on third-party storage or processing.
2. Put the complete server workflow — access data, SSH, tunnels, and transfers — in one terminal interface.
3. Treat security guarantees as visible product behavior, with clear limits and recovery paths.
4. Use one canonical domain vocabulary across UI, docs, and specs.

## Accessibility & Inclusion

- Terminal UI enforces a minimum 72x20 viewport and presents resize guidance when smaller.
- Mouse support is optional and can be disabled in config; keyboard operation remains available.
