use ratatui::Frame;
use ratatui::layout::Alignment;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::{Paragraph, Wrap};

use crate::app::*;
use crate::forms::*;

mod hosts_view;
mod lock;
mod main_view;
mod overlays;
mod terminal;
mod theme;
mod transfer_view;
mod widgets;

use lock::{render_codes_screen, render_lock};
use main_view::render_main;
use theme::Palette;
use widgets::fill_rect;

const MIN_WIDTH: u16 = 72;
const MIN_HEIGHT: u16 = 20;

impl App {
    pub fn render(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let p = Palette::for_theme(&self.config.theme);
        fill_rect(frame, area, Style::default().bg(p.bg).fg(p.text));
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            if let Mode::Main(main) = &mut self.mode {
                main.clear_terminal_selection();
                main.terminal_area = Rect::default();
            }
            let msg = format!(
                "Terminal too small\nCurrent: {}x{}\nMinimum: {}x{}\nResize the terminal to continue.",
                area.width, area.height, MIN_WIDTH, MIN_HEIGHT
            );
            frame.render_widget(
                Paragraph::new(msg)
                    .alignment(Alignment::Center)
                    .wrap(Wrap { trim: true })
                    .style(Style::default().bg(p.bg).fg(p.warning)),
                area,
            );
            self.click_zones.clear();
            return;
        }
        let mut zones: Vec<(Rect, ClickAction)> = Vec::new();
        let detached_notice = self.detached_background_summary();
        match &mut self.mode {
            Mode::Lock(lock) => render_lock(frame, lock, &mut zones, p, detached_notice.as_deref()),
            Mode::ShowCodes(codes) => {
                render_codes_screen(frame, codes, &mut zones, p);
            }
            Mode::Main(main) => render_main(main, frame, &mut zones, &self.config, p),
        }
        self.click_zones = zones;
    }
}
