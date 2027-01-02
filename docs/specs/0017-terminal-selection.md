# Terminal Selection

## Purpose
Allow mouse drag selection of visible text in the embedded SSH terminal, copy it through the existing clipboard lifecycle, and paste it safely into the terminal without losing mouse click zones or scrollback scrolling.

## Requirements
- **TSEL-1**: In a focused terminal view, left-button drag creates one linear Terminal Selection over the visible terminal viewport (including visible scrollback) and highlights it with the active theme accent while mouse capture stays enabled, so top-bar tab clicks and wheel scrollback continue to work. Selection is linear only: no rectangular or column selection, no edge auto-scroll, and no keyboard selection mode.
- **TSEL-2**: Releasing the mouse after a drag over non-empty text copies the selected text automatically through `ClipboardService` (2-minute auto-clear, clear on Vault lock/exit) and reports only non-secret pending/success/error status; a single click or an empty or whitespace-only selection copies nothing.
- **TSEL-3**: A Terminal Selection stays highlighted after copy until cleared by a new click or drag, terminal input, paste, wheel scroll, tab/UI switch (mouse or keyboard), resize (including resizing below the minimum viewport), or new output on the active terminal tab.
- **TSEL-4**: Terminal paste sends text unchanged when the remote terminal has not enabled bracketed paste mode, and wraps it with `ESC[200~` and `ESC[201~` when the remote terminal has enabled bracketed paste mode; no new paste shortcut is added and `Ctrl+V` remains terminal input.

## Scenarios
### TSEL-1: drag-select visible terminal text
- **Given** a focused SSH terminal shows text and mouse support is enabled
- **When** the user drags left-button across visible terminal cells
- **Then** a linear highlight covers the dragged range, with no rectangular/column selection or edge auto-scroll, and top-bar clicks and wheel scrollback still work.

### TSEL-1: copy visible scrollback text
- **Given** the terminal viewport is scrolled into scrollback
- **When** the user drags across the visible rows
- **Then** the selected visible text is copied.

### TSEL-2: copy on mouse release
- **Given** a terminal drag spans non-empty text
- **When** the user releases the left button
- **Then** the text is copied through `ClipboardService` with the standard 2-minute clear lifecycle and non-secret status.

### TSEL-2: ignore single click and blank/whitespace-only drag
- **Given** the terminal view is focused
- **When** the user clicks once, drags across only blank cells (including across multiple rows), or drags across whitespace-only cells
- **Then** no clipboard copy happens and the selection is discarded.

### TSEL-3: clear selection on next action
- **Given** a Terminal Selection has been copied and remains highlighted
- **When** the user clicks or drags again, types, pastes, scrolls, switches tab or UI by mouse or keyboard, resizes (including below the minimum viewport), or the active tab receives new output
- **Then** the highlight disappears and stale selection or terminal geometry cannot be reused.

### TSEL-4: paste with and without bracketed paste mode
- **Given** the terminal view is focused with the remote bracketed paste mode disabled or enabled
- **When** the terminal delivers a paste event
- **Then** the text is sent raw when disabled and wrapped with `ESC[200~`/`ESC[201~` when enabled.

## Test Mapping
- `terminal_drag_copies_linear_selection_through_clipboard_and_highlights_it` (`tests/specs/terminal_selection_spec.rs`) — TSEL-1, TSEL-2
- `terminal_selection_copies_visible_scrollback_text` (`tests/specs/terminal_selection_spec.rs`) — TSEL-1, TSEL-2
- `terminal_single_click_and_blank_drag_do_not_copy` (`tests/specs/terminal_selection_spec.rs`) — TSEL-2 (covers single click and multi-row blank/whitespace-only drags)
- `terminal_selection_clears_on_typing_wheel_paste_output_and_resize` (`tests/specs/terminal_selection_spec.rs`) — TSEL-3
- `terminal_tab_and_ui_clicks_still_work_and_clear_selection` (`tests/specs/terminal_selection_spec.rs`) — TSEL-1, TSEL-3
- `terminal_new_click_or_drag_clears_selection` (`tests/specs/terminal_selection_spec.rs`) — TSEL-3
- `terminal_resize_below_minimum_clears_selection` (`tests/specs/terminal_selection_spec.rs`) — TSEL-3
- `terminal_keyboard_tab_switch_clears_selection` (`tests/specs/terminal_selection_spec.rs`) — TSEL-3
- `terminal_selection_copy_clears_after_two_minutes_and_on_lock` (`tests/specs/terminal_selection_spec.rs`) — TSEL-2
- `terminal_selection_copy_clears_on_exit` (`tests/specs/terminal_selection_spec.rs`) — TSEL-2
- `terminal_selection_copy_failure_shows_non_secret_error` (`tests/specs/terminal_selection_spec.rs`) — TSEL-2
- `terminal_initialization_enables_mouse_capture_when_configured` (`tests/specs/cli_spec.rs`) — TSEL-1
- `terminal_paste_wraps_only_when_remote_bracketed_paste_is_enabled` (`tests/specs/terminal_selection_spec.rs`) — TSEL-4
