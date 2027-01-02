# Terminal Workspace and Backup Codes

## Purpose
Make the UI a visible, first-class workspace next to terminal tabs, show Backup Codes in one centered copyable card, and keep a disconnected terminal tab focused with a clear closed-session banner.

## Requirements
- **UIR-1**: The top bar shows a clickable `UI` tab before terminal tabs; active styling follows focus, `Ctrl+B u` returns to the UI, and terminal hints name `Ctrl+B u: UI`, tab, close, and lock actions.
- **UIR-2**: First-run setup, Backup Code rotation, Import, and Change Master Password use one shared Backup Codes card centered horizontally and vertically, with ten selectable single-column code rows and all action buttons and feedback fitting at the minimum 72x20 viewport and staying centered on wider terminals.
- **UIR-3**: The card copies the selected Backup Code with `c`/`Copy code [c]` and all codes joined by newlines with `a`/`Copy all [a]` through the existing clipboard service with its 2-minute auto-clear; non-secret success or failure feedback appears inside the card, copying does not dismiss the card, and `Enter`/`Continue [Enter]` dismisses it.
- **UIR-4**: When an SSH terminal session disconnects or errors, the terminal tab remains open and focused with its active tab unchanged, a persistent `Session closed. Ctrl+B u: UI | Ctrl+B q: close tab` banner shows in the terminal view, and the `UI` tab and `Ctrl+B u` still return to the UI explicitly.
- **UIR-5**: The workspace tab and Backup Code card use the active GitHub Dark or GitHub White explicit palette with one accent color, single-line borders, and bold labels, with no new visual identity or decorative motion.

## Scenarios
### UIR-1: return to UI from a terminal tab
- **Given** an SSH terminal tab is focused
- **When** the user clicks the `UI` tab in the top bar or presses `Ctrl+B u`
- **Then** the UI becomes active and terminal hints show `Ctrl+B u: UI`, tab, close, and lock shortcuts.

### UIR-2: centered Backup Codes card
- **Given** Backup Codes are shown on first-run setup, rotation, Import, or Change Master Password
- **When** the TUI renders at 72x20 or a wider viewport
- **Then** the shared card is horizontally and vertically centered, all ten codes and action buttons are visible, and feedback fits without clipping.

### UIR-3: copy Backup Codes with feedback inside the card
- **Given** the Backup Codes card is open
- **When** the user selects a code and presses `c`, presses `a`, or clicks `Copy code [c]`/`Copy all [a]`
- **Then** the matching payload is copied through the clipboard service with 2-minute auto-clear, the card stays open, and non-secret feedback appears inside the card.

### UIR-4: terminal disconnect stays focused
- **Given** an SSH terminal tab is open and focused
- **When** the session closes unexpectedly or with an error
- **Then** the tab stays open and focused with the `Session closed.` banner, and the `UI` tab or `Ctrl+B u` still returns to the UI explicitly.

### UIR-5: theme consistency
- **Given** `theme` is `github-dark` or `github-white`
- **When** the top bar and Backup Codes card render
- **Then** they use the active theme palette, one accent color, single-line borders, and bold labels.

## Test Mapping
- `terminal_ui_switcher_is_visible_clickable_and_keyboard_accessible` (`tests/specs/ui_redesign_spec.rs`) — UIR-1, UIR-5
- `backup_codes_modal_centers_copies_selected_and_all_codes` (`tests/specs/ui_redesign_spec.rs`) — UIR-2, UIR-3, UIR-5
- `disconnect_keeps_terminal_tab_focused_and_shows_closed_state` (`tests/specs/ui_redesign_spec.rs`) — UIR-4
