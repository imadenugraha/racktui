---
name: Racktui
description: Terminal server management TUI with an encrypted local Vault.
colors:
  dark-bg: "#0D1117"
  dark-surface: "#161B22"
  dark-border: "#30363D"
  dark-text: "#E6EDF3"
  dark-muted: "#8B949E"
  dark-accent: "#58A6FF"
  dark-accent-fg: "#000000"
  dark-button-bg: "#21262D"
  dark-danger: "#F85149"
  dark-danger-fg: "#000000"
  dark-warning: "#D29922"
  dark-warning-fg: "#000000"
  dark-success: "#3FB950"
  dark-brand-bg: "#010409"
  light-bg: "#FFFFFF"
  light-surface: "#F6F8FA"
  light-border: "#D0D7DE"
  light-text: "#1F2328"
  light-muted: "#57606A"
  light-accent: "#0969DA"
  light-accent-fg: "#FFFFFF"
  light-button-bg: "#EAEEF2"
  light-danger: "#CF222E"
  light-danger-fg: "#FFFFFF"
  light-warning: "#9A6700"
  light-warning-fg: "#FFFFFF"
  light-success: "#1A7F37"
  light-brand-bg: "#FFFFFF"
typography:
  body:
    fontFamily: "Terminal monospace"
    fontSize: "1 cell"
    fontWeight: 400
    lineHeight: 1
  title:
    fontFamily: "Terminal monospace"
    fontSize: "1 cell"
    fontWeight: 700
    lineHeight: 1
  label:
    fontFamily: "Terminal monospace"
    fontSize: "1 cell"
    fontWeight: 700
    lineHeight: 1
spacing:
  cell: "1 cell"
  button-gap: "1 cell"
  group-gap: "2 cells"
  panel-pad: "1 cell"
components:
  button-normal:
    backgroundColor: "{colors.dark-button-bg}"
    textColor: "{colors.dark-text}"
    typography: "{typography.body}"
    height: "1 cell"
  button-primary:
    backgroundColor: "{colors.dark-accent}"
    textColor: "{colors.dark-accent-fg}"
    typography: "{typography.label}"
    height: "1 cell"
  button-danger:
    backgroundColor: "{colors.dark-danger}"
    textColor: "{colors.dark-danger-fg}"
    typography: "{typography.label}"
    height: "1 cell"
  button-warning:
    backgroundColor: "{colors.dark-warning}"
    textColor: "{colors.dark-warning-fg}"
    typography: "{typography.label}"
    height: "1 cell"
  panel:
    backgroundColor: "{colors.dark-bg}"
    textColor: "{colors.dark-text}"
    typography: "{typography.body}"
  status-bar:
    backgroundColor: "{colors.dark-surface}"
    textColor: "{colors.dark-text}"
    typography: "{typography.body}"
    height: "1 cell"
  focused-row:
    backgroundColor: "{colors.dark-accent}"
    textColor: "{colors.dark-accent-fg}"
    typography: "{typography.label}"
    height: "1 cell"
  modal:
    backgroundColor: "{colors.dark-bg}"
    textColor: "{colors.dark-text}"
    typography: "{typography.body}"
---

# Design System: Racktui

## Overview
**Creative North Star: "The Quiet Operator Console"**

Racktui is a calm, utilitarian terminal console for one operator managing servers. The interface behaves like a well-lit control desk in a terminal: every cell is text-first, status is explicit, and the next action is visible without decoration. Hierarchy comes from panel borders, one accent color, bold weight, and filled selection/status bars rather than from depth or ornament.

The voice is keyboard-first and honest. Mouse affordances mirror keyboard shortcuts instead of replacing them, errors and security boundaries are stated plainly, and visual restraint keeps Host, Key, Tunnel, Transfer, and terminal content readable at the minimum viewport. Visual anti-references: neon dashboard density, glassmorphism or web-card styling, gradients, shadows, illustrations or decorative art beyond the canonical RACKTUI ASCII wordmark, and decorative animation that competes with terminal output.

**Key Characteristics:**
- Flat, rectilinear terminal geometry with single-line box borders.
- One configurable accent color for focus, active selection, and primary action.
- The canonical RACKTUI ASCII wordmark is the single brand exception: bold accent on theme background on Lock/setup screens and in the README.
- Monospace-only typography with bold weight as the sole emphasis tool.
- Explicit GitHub Dark and GitHub White RGB palettes independent of the host terminal theme.
- Status and errors always visible in a full-width bottom bar.

## Colors
Two complete palettes are available through `theme` in config: `github-dark` (default; unknown and legacy values fall back here) and `github-white`. Every surface paints explicit RGB colors; the TUI no longer depends on terminal ANSI defaults for UI chrome.

### GitHub Dark
- **Background** (`#0D1117`): viewport, panels, cleared modals, and terminal-view default background.
- **Surface** (`#161B22`): top bar, status bar, and closed-session banners.
- **Border** (`#30363D`): inactive panel borders, gauge track, and unfilled controls.
- **Text** (`#E6EDF3`) / **Muted** (`#8B949E`): primary text and hints at 16.0:1 and 6.2:1 on background.
- **Accent** (`#58A6FF`, black foreground): focus borders, active selection, primary buttons, modal frames, and gauges.
- **Secondary button** (`#21262D` with text `#E6EDF3`), **Brand** (`#010409` with accent text), **Danger** (`#F85149`, black text), **Warning** (`#D29922`, black text), **Success** (`#3FB950`).

### GitHub White
- **Background** (`#FFFFFF`): viewport, panels, cleared modals, and terminal-view default background.
- **Surface** (`#F6F8FA`): top bar, status bar, and closed-session banners.
- **Border** (`#D0D7DE`): inactive panel borders, gauge track, and unfilled controls.
- **Text** (`#1F2328`) / **Muted** (`#57606A`): primary text and hints at 15.8:1 and 6.4:1 on background.
- **Accent** (`#0969DA`, white foreground): focus borders, active selection, primary buttons, modal frames, and gauges.
- **Secondary button** (`#EAEEF2` with text `#1F2328`), **Brand** (`#FFFFFF` with accent text), **Danger** (`#CF222E`, white text), **Warning** (`#9A6700`, white text), **Success** (`#1A7F37`).

### Named Rules
**The One Accent Rule.** The active theme accent marks focus, active selection, primary actions, and modal framing only, except for the canonical RACKTUI ASCII wordmark under The Brand Wordmark Exception Rule; all other structure uses the theme's background, surface, border, text, and muted tokens.

**The Brand Wordmark Exception Rule.** The canonical 5-row RACKTUI ASCII wordmark may use theme accent + bold on theme background above Lock/setup modals and in the README; no other decorative art uses accent.

**The Explicit Palette Rule.** Paint the theme background before every panel and cleared modal; never rely on terminal default colors for Racktui chrome, so light and dark host terminals render the same contrast.

**The Contrast Pair Rule.** Every filled control uses its matching on-color: dark accent/danger/warning use black text, light accent/danger/warning use white text, and both palettes keep text, muted text, buttons, status hints, and gauge labels at WCAG AA 4.5:1 or better.

## Typography
**Display / Body / Label-Mono Fonts:** The terminal's own monospace cell font; 1 cell per glyph, 1 row per line. All hierarchy is achieved through bold weight (ratatui `Modifier::BOLD`) rather than size, tracking, or proportional display faces.

### Hierarchy
- **Title / Brand** (bold, 1 cell): App brand ` racktui `, modal titles, panel focus labels, error lines, and button labels for primary/destructive actions.
- **Body** (regular, 1 cell): Lists, details, help text, forms, terminal buffer, and normal button labels.
- **Muted Label** (regular, 1 cell, theme muted): Hints, auto-lock note, field labels, empty-state hints, and shortcut guidance.

## Layout
The TUI fills the alternate screen and enforces a minimum viewport of 72x20 cells; smaller terminals receive a centered resize notice instead of a degraded interface. Vertical shell: 1-cell top bar, flexible body, 1-cell status bar. Main UI body: fixed 16-cell module sidebar plus flexible content; content splits into panel area and a 1–2 row action bar that wraps action buttons when narrow.

Hosts module adapts at 86 cells width: wide layout uses 20-cell Folders, 45% Host list, and minimum 24-cell Details; narrow layout uses 18-cell Folders with Host list and a 10-row Details panel stacked to its right. Panels use 1-cell borders and 1-cell inner padding; buttons are packed 1 cell apart in action bars and 2 cells apart in centered modal button rows. Modals are centered overlays with typical widths 40–78 cells and heights 5–20 cells depending on content (forms `field count + 6`, confirmations 9, secret input 9, help 20 sized to keep all shortcut guidance visible at 72x20).

## Elevation & Depth
No shadows, blur, z-index depth, or rounded elevation vocabulary. Layering is structural and flat: panels sit directly on the theme background with single-line borders; focused panels brighten their border to accent; selected rows and filled status bars use solid background fills; modals clear their rectangle (`Clear`) and draw an accent box border with a bold accent title.

**Shadow Vocabulary:** none. Depth is expressed only by border color, solid background fill, bold weight, and modal clearing.

### Named Rules
**The Borders, Not Shadows Rule.** Separation is drawn with 1-cell box borders and solid cell fills; never simulate elevation with gaps, gradients, or shadow characters.

## Shapes
Pure rectilinear cell geometry. Panels, modals, and buttons are hard rectangles built from single-line box-drawing borders (`Borders::ALL`) or filled 1-row bars; no rounded corners, diagonal cuts, or mixed border weights. Selection highlights span the full width of a row as a flat bar. Text overflows are clipped with an ellipsis (`…`) rather than wrapped inside list rows; modals wrap paragraphs where prose needs it. Progress uses a 1-row ratatui gauge in accent over the theme border track.

## Components
- **Buttons:** 1-row filled rectangles sized to label width. Normal buttons use theme button fill with body text; Primary buttons use accent fill with matching accent text and bold; Danger buttons use danger fill with matching danger text and bold; Warning uses warning fill with matching warning text and bold. Click zones are the full button rectangle; keyboard shortcuts are shown in labels like `Connect [Enter]` and lock-screen or Change Password overlay actions like `Paste [Ctrl+V]`, `Generate [Ctrl+G]`, `Copy [Ctrl+Y]`, `Use backup code [Ctrl+B]`, `Import vault [Ctrl+I]`, and `Cancel [Esc]`. The Change Password overlay uses `Paste [Ctrl+V]`, `Generate [Ctrl+G]` on the new-password step, and `Copy [Ctrl+Y]` when a password is generated. No hover or disabled visual states exist in the TUI; focus is indicated by border/row styling.
- **Panels:** Full-height or content-fit boxed sections with 1-cell border, inner padding of 1 cell, and a space-padded title such as ` hosts ` or ` details `. Unfocused borders use theme border; the focused panel border switches to accent. Titles use theme text (or accent on modals) and bold on modal titles.
- **Sidebar Navigation:** Fixed 16-cell panel titled ` modules ` listing Hosts, Keys, Tunnels, and Transfer with counts; selected row is a full-width accent bar with bold matching accent text. Below the list, a vertical stack of normal action buttons (Master Password, Export, Lock, Help, Quit) and a muted `auto-lock <duration>` note appear when height permits.
- **Action Bar:** 1–2 rows of packed text buttons at the bottom of module content; contextual primary action (Connect, Generate, Start/Stop, Connect) uses Primary style and the rest use Normal style.
- **Lists and Rows:** 1-row selectable entries; selected focused row uses accent background with matching bold accent text, selected unfocused row uses theme inactive-selection fill/text; unselected rows use theme text on the theme background. Empty states show a bold title, blank line, and muted hint.
- **Forms and Modals:** Centered cleared box with accent border and bold accent title. Form fields use a 20-cell muted label column, focused value rendered bold on theme button fill with theme text, inline error line in bold danger, muted shortcut hint, and bottom Save (Primary) / Cancel (Normal) buttons. Confirmation modals use wrapped body text and Yes (Danger) / No (Normal) buttons.
- **Backup Codes Card:** One shared centered overlay (46x14 cells when space allows) for first-run setup, Backup Code rotation, Import, and Change Master Password; vertically and horizontally centered with the theme background cleared. Contains one muted hint line, ten selectable single-column code rows with a `>` marker and accent selection bar, a button row `Copy code [c]`, `Copy all [a]`, `Continue [Enter]`, and a one-line non-secret copy/error feedback area inside the card below the buttons.
- **Status Bar:** Full-width 1-row footer. Normal state uses theme surface fill with theme text message and muted right-aligned hints; error state switches to danger fill with bold matching danger text and hides hints.
- **Top Bar:** 1-row theme surface bar with a brand-backed accent bold block, a first-class clickable `UI` tab, and terminal tabs. When the UI owns focus the `UI` tab uses accent fill with bold accent text and terminal tabs use surface fill with text; when a terminal owns focus the `UI` tab uses surface fill and the active terminal tab is accent fill. Errored tabs use danger fill with matching danger text and `!`; closed tabs use background fill with muted text and `[closed]`. Brand and `UI` tab are both click targets returning to the UI.
- **Lock ASCII Wordmark:** Canonical 5-row RACKTUI ASCII wordmark, at most 56 columns wide, centered directly above the input modal with one blank row between wordmark and modal. Appears only on Lock mode screens; hidden below 26 rows or width <54. Rendered accent bold on the theme background with ASCII characters only, no click zones, and no focus. The README uses the same block.
- **Lock Background Notice:** When a detached File Transfer or Tunnel is still running while the Vault is locked, the lock screen shows one centered muted line below the title with active counts, for example `background active: 1 transfer · 1 tunnel`. The notice is informational only and has no click zone or controls.
- **Terminal View:** Embedded VT100 buffer rendered with the theme palette mapping: ANSI 0–15 and RGB colors stay as emitted, while terminal-default foreground/background resolve to the active theme text/background. Connection failure/terminal modals reuse the accent modal frame. A closed session stays focused and shows a full-width bottom banner: `Session closed. Ctrl+B u: UI | Ctrl+B q: close tab`. Linear mouse-drag **Terminal Selection** paints selected cells with the active accent background and matching accent text, copies on release through the clipboard service, and clears on the next click, drag, key input, paste, wheel scroll, switch, resize, or new active-tab output.

## Do's and Don'ts
### Do:
- **Do** use the active theme accent only for focus, active selection, primary actions, modal framing, and the canonical RACKTUI ASCII wordmark.
- **Do** render the canonical RACKTUI ASCII wordmark as bold accent on the theme background above Lock/setup modals and in the README.
- **Do** draw every panel and modal with single-line `Borders::ALL` and 1-cell inner padding.
- **Do** keep button labels short and include the exact keyboard shortcut in brackets where one exists.
- **Do** show every status and error in the bottom status bar; use danger fill plus bold for errors.
- **Do** use `…` truncation for overflowing list rows and keep critical guidance visible at 72x20.
- **Do** keep one monospace terminal cell grid and use bold weight for emphasis.
- **Do** paint the explicit theme background before panels and cleared modals so light and dark host terminals keep identical contrast.
- **Do** show both trusted and new fingerprints with an out-of-band verification warning on Host Key mismatch, and default Enter/Esc to safe rejection on destructive and trust prompts.
- **Do** use the theme's matching on-color for every accent, danger, warning, button, status, and gauge fill.

### Don't:
- **Don't** add gradients, shadows, rounded corners, or neon dashboard decoration; don't add illustrations or decorative art beyond the canonical RACKTUI ASCII wordmark.
- **Don't** use semantic colors (danger, warning, success) for ordinary navigation or status text.
- **Don't** introduce proportional fonts, icons that depend on image assets, or non-terminal typography scales.
- **Don't** create mouse-only interactions; keyboard shortcuts remain the primary path and click zones mirror them. Exception: Terminal Selection uses mouse drag because terminal text selection has no keyboard selection mode.
- **Don't** hide errors in transient status text; errors keep the full-width status bar visible.
- **Don't** hardcode ANSI color names for UI chrome; use the active GitHub Dark or GitHub White palette tokens.
