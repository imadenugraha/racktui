# Lock Hint Fit

## Purpose
Keep keyboard hints under lock and Change-Password secret input fields fully readable at the 72x20 minimum viewport. Allow hint wrapping instead of ellipsis truncation.

## Requirements
- **HINT-1**: Master Password lock hint is `Type or Paste | Enter: unlock | Ctrl+B backup | Ctrl+I import` and renders fully (no `…`) at 72x20. Action buttons still show explicit shortcuts (`Paste [Ctrl+V]`, `Use backup code [Ctrl+B]`, `Import vault [Ctrl+I]`, `Quit [Ctrl+Q]`).
- **HINT-2**: Shared lock and Change-Password text-input modal renders its hint as a wrapped Paragraph up to 2 rows inside modal inner width instead of single-line truncation. Hints never clip and do not overlap fields, errors, or borders.
- **HINT-3**: Existing Generate, Copy, Import, and Change Password hints remain visible, and controls stay inside 72x20.

## Scenarios
### HINT-1: lock hint fits at minimum viewport
- **Given** the Vault is locked and the viewport is 72x20
- **When** the lock screen renders
- **Then** the Master Password hint shows all four segments with no `…`
- **And** action buttons show `Paste [Ctrl+V]`, `Use backup code [Ctrl+B]`, `Import vault [Ctrl+I]`, and `Quit [Ctrl+Q]`.

### HINT-2: modal hint wraps without overlap
- **Given** a lock or Change-Password text-input modal at 72x20
- **When** the modal renders a hint longer than its inner width
- **Then** the hint wraps into at most 2 rows inside the modal inner width
- **And** it does not clip or overlap fields, errors, or borders.

### HINT-3: existing hints and controls stay visible
- **Given** Generate, Copy, Import, or Change Password flows at 72x20
- **When** each flow renders
- **Then** its hint remains visible without truncation
- **And** all controls stay inside 72x20.

## Test Mapping
- `lock_password_hint_fits_without_truncation` (`tests/specs/ui_redesign_spec.rs`) — HINT-1, HINT-2, HINT-3
