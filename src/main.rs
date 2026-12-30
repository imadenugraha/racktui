use std::io::stdout;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use racktui::app::App;
use racktui::storage::{self, InstanceLock, Paths};
use racktui::ui_events::AppEvent;

fn init_terminal(mouse: bool) -> Result<Terminal<CrosstermBackend<std::io::Stdout>>> {
    enable_raw_mode()?;
    let mut out = stdout();
    execute!(out, EnterAlternateScreen)?;
    if mouse {
        execute!(out, EnableMouseCapture)?;
    }
    let backend = CrosstermBackend::new(out);
    let terminal = Terminal::new(backend)?;
    Ok(terminal)
}

fn restore_terminal(mouse: bool) {
    if mouse {
        let _ = execute!(stdout(), DisableMouseCapture);
    }
    let _ = execute!(stdout(), LeaveAlternateScreen, crossterm::cursor::Show);
    let _ = disable_raw_mode();
}

async fn event_loop(
    app: &mut App,
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    mut input_rx: mpsc::UnboundedReceiver<Event>,
    mut app_rx: mpsc::UnboundedReceiver<AppEvent>,
) -> Result<()> {
    terminal.draw(|frame| app.render(frame))?;
    let mut tick = tokio::time::interval(Duration::from_millis(200));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            Some(event) = input_rx.recv() => app.handle_input(event),
            Some(event) = app_rx.recv() => app.handle_event(event),
            _ = tick.tick() => app.on_tick(),
        }
        terminal.draw(|frame| app.render(frame))?;
        if app.should_quit {
            break;
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    storage::disable_core_dumps();
    let paths = Paths::discover()?;
    paths.ensure_dirs()?;
    if !paths.config().exists() {
        let _ =
            storage::write_private(&paths.config(), storage::parse_config_template().as_bytes());
    }
    let _instance_lock = InstanceLock::acquire(&paths)?;
    let config = paths.load_config();

    let (app_tx, app_rx) = mpsc::unbounded_channel::<AppEvent>();
    let (input_tx, input_rx) = mpsc::unbounded_channel::<Event>();
    std::thread::spawn(move || {
        loop {
            match event::read() {
                Ok(ev) => {
                    if input_tx.send(ev).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    let mut app = App::new(paths, config.clone(), app_tx);
    let mut terminal = init_terminal(config.mouse)?;
    let result = event_loop(&mut app, &mut terminal, input_rx, app_rx).await;
    if let racktui::app::Mode::Main(main) = &mut app.mode {
        main.close_all_network();
    }
    storage::clear_clipboard();
    restore_terminal(config.mouse);
    result
}
