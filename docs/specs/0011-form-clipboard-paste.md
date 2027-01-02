# Form Clipboard Paste

## Purpose
Make clipboard paste work and be discoverable in all text and masked fields of Host and other TUI forms, especially the Host address field.

## Requirements
- **FORMCLIP-1**: Every text/masked form field accepts pasted text through terminal paste events and `Ctrl+V`/`Ctrl+Shift+V`.
- **FORMCLIP-2**: Form modals show a visible `Paste [Ctrl+V]` action and shortcut hint; clicking it pastes clipboard text into the focused text/masked field.
- **FORMCLIP-3**: Pasted text trims trailing newline characters and clears the form error on success.
- **FORMCLIP-4**: When no clipboard read backend is available, the form shows an actionable error that mentions terminal paste (`Ctrl+Shift+V`) and installing `wl-clipboard`/`xclip`, without exposing clipboard contents.
- **FORMCLIP-5**: Wayland clipboard read is available when `wl-paste` exists even if `wl-copy` is absent.

## Scenarios
### FORMCLIP-1: paste Host address
- **Given** the New Host form is open and the address field is focused
- **When** the user pastes from the clipboard via `Ctrl+V` or a terminal paste event
- **Then** the address field contains the pasted text.

### FORMCLIP-2: click Paste
- **Given** a form field contains text and the clipboard contains an address
- **When** the user clicks `Paste [Ctrl+V]`
- **Then** the clipboard text is appended to the focused field.

### FORMCLIP-4: actionable paste failure
- **Given** no clipboard read backend is available
- **When** the user tries to paste into a form field
- **Then** the form shows an error naming terminal paste (`Ctrl+Shift+V`) and `wl-clipboard`/`xclip` without exposing clipboard contents.

### FORMCLIP-5: Wayland paste-only availability
- **Given** `wl-paste` is available and `wl-copy` is absent
- **When** the clipboard backend checks read availability
- **Then** paste reads are accepted.

## Test Mapping
- `new_host_address_pastes_from_clipboard` (`tests/specs/ui_redesign_spec.rs`) — FORMCLIP-1, FORMCLIP-2, FORMCLIP-3
- `lock_import_fields_accept_clipboard_paste` (`tests/specs/ui_redesign_spec.rs`) — FORMCLIP-1, FORMCLIP-2, FORMCLIP-3
- `form_paste_failure_shows_actionable_error_and_success_clears_it` (`tests/specs/ui_redesign_spec.rs`) — FORMCLIP-1, FORMCLIP-2, FORMCLIP-3, FORMCLIP-4
- `clipboard_read_async_returns_first_available_backend_content` (`tests/specs/clipboard_spec.rs`) — FORMCLIP-1
- `wayland_availability_accepts_paste_only` (`src/clipboard.rs` unit test) — FORMCLIP-5
