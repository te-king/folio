//! One document for the desktop. Only trusted Rust templates produce DOM.
mod host;
mod icons;
mod state;
mod view;
use anyhow::{Result, ensure};
use clap::{Parser, ValueEnum};
use folio_calendar::Date;
use folio_files::storage::Source;
use folio_html::App;
use std::{fs, path::PathBuf};

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Calendar,
    Files,
    Both,
}

#[derive(Parser)]
#[command(version, about = "Folio desktop • native HTML and CSS on Blitz")]
struct Options {
    /// Open one window or the paired desktop.
    #[arg(long, value_enum)]
    app: Option<Mode>,
    /// Logical dimensions, e.g. 1440x900 or 390x844.
    #[arg(long,value_parser=size)]
    size: Option<(u32, u32)>,
    #[arg(long, default_value = "2026-05-13")]
    date: Date,
    /// Browse this directory read-only in Files. Defaults to sample content.
    #[arg(long)]
    root: Option<PathBuf>,
    /// Start with a validated HTML aside in the active client.
    #[arg(long)]
    panel: Option<PathBuf>,
    /// Enable generation via an installed local Ollama model.
    #[arg(long)]
    model: Option<String>,
    /// Write a headless native render.
    #[arg(long)]
    snapshot: Option<PathBuf>,
    /// Export a static self-contained HTML document.
    #[arg(long)]
    html: Option<PathBuf>,
}
fn size(value: &str) -> Result<(u32, u32), String> {
    let (w, h) = value.split_once('x').ok_or("Expected WIDTHxHEIGHT")?;
    match (w.parse(), h.parse()) {
        (Ok(w @ 320..=4096), Ok(h @ 480..=4096)) => Ok((w, h)),
        _ => Err("Use widths 320–4096 and heights 480–4096".into()),
    }
}

pub fn run(default: Mode) -> Result<()> {
    let options = Options::parse();
    let mode = options.app.unwrap_or(default);
    let (w, h) = options.size.unwrap_or(if mode == Mode::Both {
        (1600, 880)
    } else {
        (1280, 800)
    });
    ensure!(options.date.year() > 0, "Use a date in years 1–9999");
    let source = match options.root {
        Some(p) => Source::disk(&p)?,
        None => Source::Demo,
    };
    let live = options.snapshot.is_none() && options.html.is_none();
    let mut state = state::Desktop::new(mode, options.date, source, options.model, live)?;
    if let Some(path) = options.panel {
        use std::io::Read;
        let mut src = String::new();
        fs::File::open(path)?
            .take((folio_html::MAX_HTML + 1) as u64)
            .read_to_string(&mut src)?;
        state.install(state.active, src)?;
    }
    if live {
        return host::launch(state, w, h);
    }
    let page = view::page(&mut state);
    if let Some(path) = options.html {
        fs::write(path, &page)?;
    }
    if let Some(path) = options.snapshot {
        host::snapshot(&page, w, h, &path)?;
    }
    Ok(())
}

fn name(app: App) -> &'static str {
    match app {
        App::Calendar => "calendar",
        App::Files => "files",
    }
}
