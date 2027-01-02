# ASCII Brand Wordmark

## Purpose
Show a distinctive RACKTUI ASCII wordmark on Lock mode screens when the terminal has room, and reuse the same canonical wordmark as the README banner without affecting controls or CLI behavior.

## Requirements
- **WMK-1**: The product uses one canonical 5-row, at most 56-column ASCII wordmark that clearly spells `RACKTUI`, is ASCII-only (no Unicode, box art, emoji, or Nerd Font glyphs, no tabs, trailing spaces trimmed), and is shared by the TUI and README from a single source of record.
- **WMK-2**: The wordmark renders only on Lock mode screens for all 11 `LockUi` variants (`Vault is locked`, `Create your vault`, `Unlock with backup code`, `Import vault`), centered horizontally directly above the input modal with one blank row between the art and the modal; the art has no click zones and no keyboard focus.
- **WMK-3**: The wordmark is visible only when viewport width is at least 54 columns and height is at least 26 rows. It is hidden at 72x20 and any smaller viewport, and visibility is re-evaluated every render on resize. When shown, the ImportReplace modal shift keeps all controls visible. Existing title, field, and buttons remain visible unchanged; lock hint fit is not part of this spec and is governed by 0015.
- **WMK-4**: The wordmark renders in the active theme accent color with the bold modifier on the active theme background in both GitHub Dark and GitHub White, with no hardcoded ANSI colors, no animation, and no additional colors.
- **WMK-5**: The README contains the same canonical ASCII block directly below the `# Racktui` heading inside a `text` fenced code block.
- **WMK-6**: CLI `--version` and `--help` output, and all non-lock screens (`ShowCodes`, main UI, overlays, terminal view), do not render the wordmark.

Canonical wordmark:

```text
 ____       _      ____   _  __  _____   _   _   ___
|  _ \     / \    / ___| | |/ / |_   _| | | | | |_ _|
| |_) |   / _ \  | |     | ' /    | |   | | | |  | |
|  _ <   / ___ \ | |___  | . \    | |   | |_| |  | |
|_| \_\ /_/   \_\  \____| |_|\_\   |_|    \___/  |___|
```

## Scenarios
### WMK-1: canonical ASCII wordmark
- **Given** the repository source and README contain the wordmark
- **When** the mark is inspected for size and characters
- **Then** it is a single 5-row block of at most 56 columns spelling `RACKTUI` using printable ASCII only, and TUI and README share the same canonical content.

### WMK-2: centered wordmark on every lock variant
- **Given** a Lock mode screen in any of the 11 `LockUi` variants at a roomy viewport such as 100x30
- **When** the app renders
- **Then** the canonical wordmark appears centered horizontally directly above the input modal with one blank row gap, and it creates no click zones or keyboard focus.

### WMK-3: viewport gating and resize
- **Given** a Lock mode screen at 72x20 or at 53 columns wide or 25 rows tall
- **When** the app renders
- **Then** the wordmark is hidden, while the title, field, and buttons remain visible; at a qualifying viewport it appears, the ImportReplace modal shift keeps controls visible, and resizing across the threshold updates visibility on the next render. Hint fit is governed by 0015.

### WMK-4: theme styling
- **Given** a Lock mode screen at a qualifying viewport with GitHub Dark or GitHub White active
- **When** the app renders the wordmark
- **Then** the art uses the active theme accent foreground, bold modifier, and active theme background, without hardcoded ANSI colors, extra colors, or animation.

### WMK-5: README banner
- **Given** the repository README
- **When** a reader views the top of the README
- **Then** the same canonical ASCII block appears directly below `# Racktui` in a `text` fenced code block.

### WMK-6: lock-only scope and CLI unaffected
- **Given** the CLI is invoked with `--version` or `--help`, or the app renders ShowCodes, the main UI, an overlay, or the terminal view
- **When** output or the screen is inspected
- **Then** no wordmark appears; CLI output still prints package version or usage and paths without touching XDG state.

## Test Mapping
- `ascii_art_renders_centered_on_lock_screen` (`tests/specs/ui_redesign_spec.rs`) — WMK-2
- `ascii_art_hides_at_minimum_viewport_without_covering_controls` (`tests/specs/ui_redesign_spec.rs`) — WMK-3
- `ascii_art_uses_active_theme_and_ascii_only` (`tests/specs/ui_redesign_spec.rs`) — WMK-1, WMK-4
- `ascii_art_respects_lock_scope` (`tests/specs/ui_redesign_spec.rs`) — WMK-2, WMK-6
- `ascii_art_revalidates_on_resize` (`tests/specs/ui_redesign_spec.rs`) — WMK-3
- `readme_banner_matches_tui_wordmark` (`tests/specs/ui_redesign_spec.rs`) — WMK-1, WMK-5
- `version_flags_print_package_version_without_touching_xdg_state` (`tests/specs/cli_spec.rs`) — WMK-6
- `help_flags_print_usage_and_paths_without_touching_xdg_state` (`tests/specs/cli_spec.rs`) — WMK-6
