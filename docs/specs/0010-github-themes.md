# GitHub Terminal Themes

## Purpose
Provide explicit GitHub Dark and GitHub White palettes so Racktui UI contrast does not depend on the user's terminal theme.

## Requirements
- **THEME-1**: Config defaults to `theme=github-dark`; `github-white` selects the light palette, and unknown or legacy values fall back to GitHub Dark.
- **THEME-2**: GitHub Dark paints explicit RGB colors independent of terminal defaults: background `#0D1117`, surface `#161B22`, border `#30363D`, text `#E6EDF3`, muted `#8B949E`, accent `#58A6FF` with black accent text, danger `#F85149`, warning `#D29922`, success `#3FB950`.
- **THEME-3**: GitHub White paints explicit RGB colors: background `#FFFFFF`, surface `#F6F8FA`, border `#D0D7DE`, text `#1F2328`, muted `#57606A`, accent `#0969DA` with white accent text, button fill `#EAEEF2`, danger `#CF222E`, warning `#9A6700`, success `#1A7F37`.
- **THEME-4**: Status bar, top bar, tabs, buttons, modals, backup-code cards, closed-session banners, and terminal-view default background/foreground all derive from the active theme palette.
- **THEME-5**: Text and control fills preserve WCAG AA 4.5:1 contrast in both themes, including status hints, normal buttons, primary buttons, danger/warning buttons, and gauge labels.

## Scenarios
### THEME-1: select theme from config
- **Given** a config with `theme = "github-white"`
- **When** the app loads config and renders
- **Then** the UI uses the GitHub White RGB palette instead of terminal default colors; an unknown value falls back to GitHub Dark.

### THEME-2: dark palette
- **Given** no theme config
- **When** the app renders lock and main views
- **Then** the background is `#0D1117`, bars are `#161B22` with `#E6EDF3` text, and the too-small notice uses `#D29922`.

### THEME-3: light palette
- **Given** `theme = "github-white"`
- **When** the app renders lock and main views
- **Then** the background is `#FFFFFF`, bars are `#F6F8FA` with `#1F2328` text, and the too-small notice uses `#9A6700`.

## Test Mapping
- `paths_layout_and_default_config`, `config_overrides_and_defaults` (`tests/specs/storage_spec.rs`) — THEME-1
- `github_unknown_theme_falls_back_to_dark_palette` (`tests/specs/critical_safety_spec.rs`) — THEME-1
- `github_dark_theme_renders_explicit_dark_palette` (`tests/specs/critical_safety_spec.rs`) — THEME-2, THEME-4, THEME-5
- `github_white_theme_renders_light_palette` (`tests/specs/critical_safety_spec.rs`) — THEME-3, THEME-4, THEME-5
- `github_theme_palettes_meet_wcag_aa` (`tests/specs/critical_safety_spec.rs`) — THEME-4, THEME-5
