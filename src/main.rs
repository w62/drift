//! Drift — a keyboard-first terminal UI (TUI) for fragmented notes.
//!
//! # Module overview
//! - [`model`]: [`model::Note`] data model, base-36 ID generator, code-aware
//!   `#tag` extractor, timestamp formatting, and starter seed notes.
//! - [`storage`]: Crash-safe `notes.json` persistence, Markdown/JSON export,
//!   JSON backup merge import, and native clipboard integration.
//! - [`editor`]: Unicode-safe multi-line [`editor::TextBuffer`] with visual
//!   line wrapping and cursor projection.
//! - [`markdown`]: Zero-regex Markdown renderer producing width-wrapped
//!   Ratatui `Line`s with syntax-styled code blocks, links, emphasis, and `#tags`.
//! - [`theme`]: Semantic Dark and Light color palettes.
//! - [`app`]: Application state machine, filtering/sorting queries, and modal
//!   keyboard dispatch.
//! - [`ui`]: Ratatui layout, row-accurate virtual card scroller, and overlays.
//!
//! # Terminal lifecycle
//! [`main`] installs a panic hook that disables raw mode and leaves the
//! alternate screen before delegating to the default panic handler, ensuring
//! the user's shell is always restored cleanly on normal exit, error, or panic.

mod app;
mod editor;
mod markdown;
mod model;
mod storage;
mod theme;
mod ui;

use app::App;
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// Parse minimal CLI arguments (`-f`/`--file <path>`, positional `<path>`, or
/// `-h`/`--help`), defaulting to `notes.json` in the current working directory.
fn parse_notes_path() -> PathBuf {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-f" | "--file" => {
                if let Some(p) = args.next() {
                    return PathBuf::from(p);
                }
            }
            "-h" | "--help" => {
                println!("Drift — Keyboard-first fragmented notes TUI\n");
                println!("Usage: drift [--file <path>]\n");
                println!("Options:");
                println!("  -f, --file <path>  Path to notes JSON file (default: notes.json)");
                println!("  -h, --help         Show this help message");
                std::process::exit(0);
            }
            other if !other.starts_with('-') => {
                return PathBuf::from(other);
            }
            _ => {}
        }
    }
    PathBuf::from("notes.json")
}

/// Entrypoint: loads notes, enters raw alternate-screen mode, runs the UI loop,
/// and unconditionally restores terminal state on exit.
fn main() -> io::Result<()> {
    let notes_path = parse_notes_path();
    let mut app = App::load(notes_path);

    // Ensure terminal is cleanly restored even if a panic occurs
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        original_hook(panic_info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let run_res = run_event_loop(&mut terminal, &mut app);

    // Always restore terminal state cleanly
    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();

    run_res
}

/// Main draw-poll-update loop running at a 250ms tick cadence.
///
/// Polling with a short timeout keeps relative timestamps fresh and expires
/// transient toast banners without busy-spinning the CPU. Only
/// [`KeyEventKind::Press`] events are forwarded so key releases/repeats on
/// Windows or enhanced keyboard protocols do not double-trigger actions.
fn run_event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
) -> io::Result<()> {
    let tick_rate = Duration::from_millis(250);

    loop {
        terminal.draw(|frame| ui::draw(frame, app))?;

        if app.should_quit {
            break;
        }

        if event::poll(tick_rate)?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            app.handle_key(key);
        }

        app.tick();
    }

    Ok(())
}
