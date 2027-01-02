# Master Password Entry

## Purpose
Enter every Master Password and Backup Code field by physical keyboard, paste from the clipboard, or generate a strong Master Password when creating a new one.

## Requirements
- **MPE-1**: All Master Password and Backup Code fields accept normal keyboard typing (characters, Backspace, Enter, Esc) with no mouse-only on-screen keyboard.
- **MPE-2**: Every Master Password field accepts paste from the system clipboard via Ctrl+V and a Paste button; unavailable clipboard backends report a non-secret error.
- **MPE-3**: New-Master-Password fields (Vault setup, rotation after Backup Code use, Change Master Password new step, Import new password) offer Generate for a 20-character password with uppercase, lowercase, digits, and symbols.
- **MPE-4**: A generated Master Password is shown in clear text with a Copy button, and the following confirmation step is pre-filled with the same value.
- **MPE-5**: Backup Code entry uses keyboard typing; backup codes themselves are unchanged.

## Scenarios
### MPE-1: type a master password
- **Given** the Vault is locked
- **When** the user types the Master Password and presses Enter
- **Then** the Vault unlocks without any mouse click.

### MPE-2: paste a master password
- **Given** a Master Password is in the system clipboard
- **When** the user presses Ctrl+V or clicks Paste on a Master Password field
- **Then** the pasted text is inserted into the field.

### MPE-3: generate a strong master password
- **Given** the Vault setup or new-password screen
- **When** the user clicks Generate
- **Then** the field is filled with a 20-character password containing all required character classes and shown in clear text.

### MPE-4: copy and confirm a generated password
- **Given** a generated Master Password is shown
- **When** the user clicks Copy and submits the field
- **Then** the password is copied to the clipboard and the confirmation field is pre-filled with the same password.

### MPE-5: enter a Backup Code
- **Given** the Vault is locked and the Backup Code prompt is open
- **When** the user types a Backup Code and presses Enter
- **Then** the Backup Code field accepts keyboard typing through the same secret input used for Master Password entry.

## Test Mapping
- `master_password_fields_accept_keyboard_entry` (`tests/specs/critical_safety_spec.rs`) — MPE-1
- `lock_screen_shortcuts_route_recovery_generate_copy_paste_and_quit` (`tests/specs/critical_safety_spec.rs`) — MPE-2, MPE-4, MPE-5
- `form_paste_failure_shows_actionable_error_and_success_clears_it` (`tests/specs/ui_redesign_spec.rs`) — MPE-2
- `clipboard_read_async_returns_first_available_backend_content` (`tests/specs/clipboard_spec.rs`) — MPE-2
- `generate_master_password_meets_strength_rules` (`tests/specs/vault_spec.rs`) — MPE-3
- `generated_password_prefills_confirmation_step` (`tests/specs/critical_safety_spec.rs`) — MPE-4
- Backup Code entry uses the same keyboard secret input, covered by `master_password_fields_accept_keyboard_entry` and `lock_screen_shortcuts_route_recovery_generate_copy_paste_and_quit` — MPE-5
