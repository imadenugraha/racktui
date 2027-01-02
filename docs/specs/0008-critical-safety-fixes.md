# Critical Interaction Safety

## Purpose
Make security-critical lock, Vault replacement, host-key trust, and export flows keyboard-operable, hard to trigger by accident, readable in the explicit GitHub themes, and explicit about consequences.

## Requirements
- **CSF-1**: Lock, Backup Code, Import, Generate, Copy, Paste, and Quit actions are reachable from the keyboard and their buttons label the shortcuts, including the Change Password overlay buttons.
- **CSF-2**: Destructive confirmations and Host Key trust accept only explicit `y`/`Y` as yes; Enter, Esc, and `n` reject or cancel.
- **CSF-3**: Host Key mismatch prompts show the previously trusted fingerprint beside the new fingerprint; trust is saved only when the live SSH reply accepts it.
- **CSF-4**: The TUI renders explicit GitHub Dark and GitHub White theme palettes behind panels, modals, lists, status bars, and terminal-view defaults instead of relying on terminal defaults, so contrast stays readable on light and dark terminals; button fills use matching foreground text and gauge labels stay readable.
- **CSF-5**: Import creates and shows a backup before overwriting the Vault, requires a separate replacement confirmation, aborts without overwrite if backup fails, and reports the backup path and rollback hint after import.
- **CSF-6**: Export asks for the passphrase twice, rejects mismatches without writing the export, supports clipboard paste in forms, warns that the passphrase cannot be recovered, and keeps the export path in status.

## Scenarios
### CSF-1: lock-screen keyboard actions
- **Given** the Vault is locked or the Change Password overlay is open
- **When** the user presses Ctrl+B, Ctrl+I, Ctrl+G, Ctrl+Y, Ctrl+V, or Ctrl+Q
- **Then** the matching Backup Code, Import, Generate, Copy, Paste, or Quit action runs, and buttons show their shortcut labels.

### CSF-2: Enter is safe
- **Given** a delete confirmation or Host Key prompt is open
- **When** the user presses Enter
- **Then** the action is not confirmed; only `y`/`Y` confirms.

### CSF-3: host-key mismatch comparison
- **Given** a Known Host fingerprint already exists for the address, port, and key type
- **When** a different server key of the same key type triggers a mismatch prompt
- **Then** the modal shows both trusted and new fingerprints and saving trust requires a live accepted reply.

### CSF-4: explicit GitHub theme readability
- **Given** the terminal uses a light or dark background
- **When** the TUI renders panels, lists, status bar, or modals with the active `github-dark` or `github-white` theme
- **Then** every surface uses the active explicit palette (`#0D1117` for GitHub Dark, `#FFFFFF` for GitHub White) with matching foreground text and readable gauge labels.

### CSF-5: Import replacement confirmation
- **Given** Import has a valid export and matching new Master Password
- **When** the user confirms the new password
- **Then** the old Vault is backed up first and a confirmation screen names the replacement and backup path before the Vault is written.

### CSF-6: Export passphrase confirmation
- **Given** the user is entering an export passphrase
- **When** the confirmation field differs
- **Then** no export file is written and the form reports that passphrases do not match.

## Test Mapping
- `lock_screen_shortcuts_route_recovery_generate_copy_paste_and_quit` (`tests/specs/critical_safety_spec.rs`) — CSF-1
- `change_password_overlay_buttons_show_shortcuts` (`tests/specs/critical_safety_spec.rs`) — CSF-1
- `enter_rejects_delete_and_host_key_trust_while_y_confirms` (`tests/specs/critical_safety_spec.rs`) — CSF-2
- `import_requires_replacement_confirmation_and_backs_up_first` (`tests/specs/critical_safety_spec.rs`) — CSF-2, CSF-5
- `unknown_host_key_prompt_accept_reject_and_known_host` (`tests/specs/ssh_boundary_spec.rs`) — CSF-3
- `enter_rejects_delete_and_host_key_trust_while_y_confirms` (`tests/specs/critical_safety_spec.rs`) — CSF-3
- `github_dark_theme_renders_explicit_dark_palette` (`tests/specs/critical_safety_spec.rs`) — CSF-4
- `github_white_theme_renders_light_palette` (`tests/specs/critical_safety_spec.rs`) — CSF-4
- `github_theme_palettes_meet_wcag_aa` (`tests/specs/critical_safety_spec.rs`) — CSF-4
- `import_backup_failure_aborts_without_overwrite` (`tests/specs/critical_safety_spec.rs`) — CSF-5
- `export_passphrase_requires_matching_confirmation_and_writes_file` (`tests/specs/critical_safety_spec.rs`) — CSF-6
