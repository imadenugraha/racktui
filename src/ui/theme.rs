use ratatui::style::{Color, Modifier, Style};

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub(super) bg: Color,
    pub(super) accent: Color,
    pub(super) accent_fg: Color,
    pub(super) text: Color,
    pub(super) muted: Color,
    pub(super) border: Color,
    pub(super) button_bg: Color,
    pub(super) button_fg: Color,
    pub(super) selected_inactive_bg: Color,
    pub(super) selected_inactive_fg: Color,
    pub(super) danger: Color,
    pub(super) danger_fg: Color,
    pub(super) warning: Color,
    pub(super) warning_fg: Color,
    pub(super) success: Color,
    pub(super) status_bg: Color,
    pub(super) status_fg: Color,
    pub(super) brand_bg: Color,
    pub(super) brand_fg: Color,
}

pub(super) const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[derive(Clone, Copy)]
pub(super) enum ButtonKind {
    Normal,
    Primary,
    Danger,
    Warning,
}

impl ButtonKind {
    pub(super) fn colors(self, p: &Palette) -> (Color, Color) {
        match self {
            ButtonKind::Normal => (p.button_bg, p.button_fg),
            ButtonKind::Primary => (p.accent, p.accent_fg),
            ButtonKind::Danger => (p.danger, p.danger_fg),
            ButtonKind::Warning => (p.warning, p.warning_fg),
        }
    }
}

impl Palette {
    fn github_dark() -> Self {
        Self {
            bg: rgb(0x0d1117),
            accent: rgb(0x58a6ff),
            accent_fg: rgb(0x000000),
            text: rgb(0xe6edf3),
            muted: rgb(0x8b949e),
            border: rgb(0x30363d),
            button_bg: rgb(0x21262d),
            button_fg: rgb(0xe6edf3),
            selected_inactive_bg: rgb(0x30363d),
            selected_inactive_fg: rgb(0xe6edf3),
            danger: rgb(0xf85149),
            danger_fg: rgb(0x000000),
            warning: rgb(0xd29922),
            warning_fg: rgb(0x000000),
            success: rgb(0x3fb950),
            status_bg: rgb(0x161b22),
            status_fg: rgb(0xe6edf3),
            brand_bg: rgb(0x010409),
            brand_fg: rgb(0x58a6ff),
        }
    }

    fn github_white() -> Self {
        Self {
            bg: rgb(0xffffff),
            accent: rgb(0x0969da),
            accent_fg: rgb(0xffffff),
            text: rgb(0x1f2328),
            muted: rgb(0x57606a),
            border: rgb(0xd0d7de),
            button_bg: rgb(0xeaeef2),
            button_fg: rgb(0x1f2328),
            selected_inactive_bg: rgb(0xd0d7de),
            selected_inactive_fg: rgb(0x1f2328),
            danger: rgb(0xcf222e),
            danger_fg: rgb(0xffffff),
            warning: rgb(0x9a6700),
            warning_fg: rgb(0xffffff),
            success: rgb(0x1a7f37),
            status_bg: rgb(0xf6f8fa),
            status_fg: rgb(0x1f2328),
            brand_bg: rgb(0xffffff),
            brand_fg: rgb(0x0969da),
        }
    }

    pub(super) fn for_theme(theme: &str) -> Self {
        match theme {
            "github-white" => Self::github_white(),
            _ => Self::github_dark(),
        }
    }

    pub(super) fn selected(&self, focused: bool) -> Style {
        if focused {
            Style::default()
                .bg(self.accent)
                .fg(self.accent_fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .bg(self.selected_inactive_bg)
                .fg(self.selected_inactive_fg)
        }
    }
}
