//! Offline two-client study, sharing one native window.
mod desktop;
use anyhow::Result;
use clap::Parser;
use desktop::Desktop;
use folio_components::AppId;
use folio_ui::{App, Canvas, Decorations};
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Show Calendar and Files under one Folio dock")]
struct Options {
    /// Choose which client receives input first.
    #[arg(long, value_enum, default_value = "calendar")]
    active: AppId,
    #[arg(long, value_name = "WIDTHxHEIGHT", default_value = "1800x960", value_parser = folio_components::parse_size)]
    size: (u32, u32),
    /// Render a deterministic PNG without opening a window.
    #[arg(long, value_name = "FILE.png", conflicts_with = "once")]
    snapshot: Option<PathBuf>,
    /// Present one native frame and exit.
    #[arg(long)]
    once: bool,
}

fn main() -> Result<()> {
    let options = Options::parse();
    let mut desktop = Desktop::new(
        folio_calendar::demo()?,
        folio_files::demo()?,
        options.active,
    );
    if let Some(path) = options.snapshot {
        let mut c = Canvas::default();
        let (w, h) = options.size;
        desktop.draw(&mut c, w.into(), h.into());
        return folio_ui::snapshot(&c, w, h, &path);
    }
    folio_ui::run(
        desktop,
        "Folio Preview",
        options.size,
        Decorations::System,
        options.once,
        None,
    )
}
