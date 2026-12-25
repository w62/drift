//! Drift — a keyboard-first terminal UI (TUI) for fragmented notes with
//! local-first multi-device sync via `drift-sync`.
//!
//! # Module overview
//! - [`drift_core`]: Shared Rust core library (domain model with sync
//!   tombstones, `#tag` extraction, search/filter/sort queries, JSON/Markdown
//!   storage, LWW sync engine, and C FFI for future mobile clients).
//! - [`clipboard`]: Native desktop clipboard integration (`arboard` + `pbcopy`).
//! - [`editor`]: Unicode-safe multi-line [`editor::TextBuffer`] with visual
//!   line wrapping and cursor projection.
//! - [`markdown`]: Zero-regex Markdown renderer producing width-wrapped
//!   Ratatui `Line`s with syntax-styled code blocks, links, emphasis, and `#tags`.
//! - [`theme`]: Semantic Dark and Light color palettes.
//! - [`app`]: Application state machine, background HTTP sync worker, and modal
//!   keyboard dispatch.
//! - [`ui`]: Ratatui layout, row-accurate virtual card scroller, and overlays.
//!
//! # Syncing with `drift-sync`
//! Pass `--sync-url http://127.0.0.1:8787` (or set `DRIFT_SYNC_URL` and
//! `DRIFT_SYNC_TOKEN`) to synchronize notes automatically with `drift-sync`
//! and any other connected Drift devices.

mod app;
mod clipboard;
mod editor;
mod markdown;
mod theme;
mod ui;

use app::{App, SyncConfig};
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

struct CliOptions {
    file_path: PathBuf,
    sync_config: Option<SyncConfig>,
}

/// Parse CLI arguments and `DRIFT_SYNC_URL` / `DRIFT_SYNC_TOKEN` env vars.
fn parse_cli() -> CliOptions {
    let mut file_path = PathBuf::from("notes.json");
    let mut sync_url = std::env::var("DRIFT_SYNC_URL")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let mut sync_token = std::env::var("DRIFT_SYNC_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty());

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-f" | "--file" => {
                if let Some(p) = args.next() {
                    file_path = PathBuf::from(p);
                }
            }
            "--sync-url" => {
                if let Some(url) = args.next() {
                    sync_url = if url.trim().is_empty() {
                        None
                    } else {
                        Some(url)
                    };
                }
            }
            "--sync-token" => {
                if let Some(tok) = args.next() {
                    sync_token = if tok.trim().is_empty() {
                        None
                    } else {
                        Some(tok)
                    };
                }
            }
            "-h" | "--help" => {
                println!("Drift — Keyboard-first fragmented notes TUI\n");
                println!("Usage: drift [--file <path>] [--sync-url <url>] [--sync-token <token>]\n");
                println!("Options:");
                println!("  -f, --file <path>      Path to local notes JSON file (default: notes.json)");
                println!("  --sync-url <url>       Base URL of drift-sync server (env: DRIFT_SYNC_URL)");
                println!("  --sync-token <token>   Bearer token for drift-sync (env: DRIFT_SYNC_TOKEN)");
                println!("  -h, --help             Show this help message");
                std::process::exit(0);
            }
            other if !other.starts_with('-') => {
                file_path = PathBuf::from(other);
            }
            _ => {}
        }
    }

    let sync_config = sync_url.map(|url| SyncConfig {
        url,
        token: sync_token,
    });

    CliOptions {
        file_path,
        sync_config,
    }
}

/// Entrypoint: loads notes, enters raw alternate-screen mode, runs the UI loop,
/// and unconditionally restores terminal state on exit.
fn main() -> io::Result<()> {
    let cli = parse_cli();
    let mut app = App::load(cli.file_path, cli.sync_config);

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
