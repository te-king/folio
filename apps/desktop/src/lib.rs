//! One document for the desktop. Only trusted Rust templates produce DOM.
mod app;
mod clock;
mod config;
mod document;
mod files;
mod glass;
mod host;
mod panels;
mod plugins;
mod programs;
mod state;
mod view;
mod widgets;
mod windows;
use anyhow::{Context, Result, ensure};
use app::App;
use clap::Parser;
use config::Config;
use folio_files::storage::Source;
use std::{ffi::OsString, fs, path::PathBuf};

#[derive(Parser)]
#[command(version, about = "Folio desktop • native HTML and CSS on Blitz")]
struct Options {
    /// Read settings from this file instead of ~/.config/folio/config.toml.
    #[arg(long, value_name = "FILE")]
    config: Option<PathBuf>,
    /// Open Files alongside embedded programs.
    #[arg(long)]
    files: bool,
    /// Start with overlapping windows instead of responsive tiles.
    #[arg(long)]
    cascade: bool,
    /// Load and save this workspace file. Exports only read it.
    #[arg(long, value_name = "FILE")]
    layout: Option<PathBuf>,
    /// Disable automatic workspace restore and saving.
    #[arg(long, conflicts_with = "layout")]
    no_layout: bool,
    /// Logical dimensions, e.g. 1440x900 or 390x844.
    #[arg(long,value_parser=size)]
    size: Option<(u32, u32)>,
    /// Browse this directory read-only in Files. Defaults to your home folder.
    #[arg(long)]
    root: Option<PathBuf>,
    /// Start with a validated HTML aside. Use --panel-placement window alone for a local tool.
    #[arg(long)]
    panel: Option<PathBuf>,
    /// Show a panel inline, over its owner, or in a separate shell window.
    #[arg(long,value_enum,default_value_t=state::Presentation::Inline)]
    panel_placement: state::Presentation,
    /// Corner of the owner for floating panels.
    #[arg(long,value_enum,default_value_t=state::Anchor::TopRight)]
    anchor: state::Anchor,
    /// Enable generation via an installed local Ollama model.
    #[arg(long)]
    model: Option<String>,
    /// Write a headless native render.
    #[arg(long)]
    snapshot: Option<PathBuf>,
    /// Export a static self-contained HTML document.
    #[arg(long)]
    html: Option<PathBuf>,
    /// Opt in a launch by 1-based index. Use N=app, N=./trusted-executable or N=manifest:./file.json.
    #[arg(long = "plugin", value_name = "N=PROVIDER")]
    plugins: Vec<String>,
    /// Inspect the selected launch on startup and show its app controls.
    #[arg(long, value_name = "N", conflicts_with = "panel")]
    inspect: Option<usize>,
    /// Launch a Wayland app. Repeat --embed for another app. Put Folio options first.
    #[arg(long, num_args=1.., allow_hyphen_values=true, conflicts_with="html",value_name="COMMAND")]
    embed: Vec<OsString>,
}
fn size(value: &str) -> Result<(u32, u32), String> {
    let (w, h) = value.split_once('x').ok_or("Expected WIDTHxHEIGHT")?;
    match (w.parse(), h.parse()) {
        (Ok(w @ 320..=4096), Ok(h @ 480..=4096)) => Ok((w, h)),
        _ => Err("Use widths 320–4096 and heights 480–4096".into()),
    }
}

// After the first --embed everything is a client argument, except a new
// --embed delimiter. Keep argv as OS strings: no shell or string reparsing.
fn commands(args: &[OsString]) -> Result<Vec<&[OsString]>> {
    if args.is_empty() {
        return Ok(vec![]);
    }
    let groups: Vec<_> = args.split(|arg| arg == "--embed").collect();
    ensure!(
        groups.iter().all(|g| !g.is_empty()),
        "Each --embed needs a program"
    );
    Ok(groups)
}
pub fn run() -> Result<()> {
    let options = Options::parse();
    let mut problem = None;
    let config = match &options.config {
        Some(path) => Config::read(path)?.context("The settings file does not exist")?,
        // A mistake in the file should not keep the desktop from starting.
        None => Config::default_path()
            .map_or(Ok(None), |path| Config::read(&path))
            .unwrap_or_else(|e| {
                problem = Some(format!("{e:#}"));
                None
            })
            .unwrap_or_default(),
    };
    if let Some(problem) = &problem {
        eprintln!("{problem}");
    }
    let keyboard = config.keyboard();
    let clients = commands(&options.embed)?;
    let registrations =
        state::interaction::Registrations::parse(options.plugins, options.inspect, clients.len())?;
    let embedding = !clients.is_empty();
    let standalone = options.panel.is_some()
        && options.panel_placement == state::Presentation::Window
        && !options.files
        && !embedding;
    let guest_target =
        embedding && !options.files && options.panel_placement != state::Presentation::Inline;
    let include_files = options.files || (options.panel.is_some() && !guest_target);
    let paired = clients.len() + usize::from(include_files) > 1;
    let (w, h) = options
        .size
        .unwrap_or(if paired { (1600, 880) } else { (1280, 800) });
    let root = options
        .root
        .or(config.root)
        .or_else(std::env::home_dir)
        .unwrap_or_else(|| "/".into());
    let source = Source::open(&root)?;
    let live = options.snapshot.is_none() && options.html.is_none();
    let mut state = state::Desktop::new(source, options.model.or(config.model), live)?;
    state.error = problem;
    state.keyboard = keyboard;
    state.blur = config.blur.unwrap_or(true);
    if let Some(terminal) = config.terminal {
        state.programs.set_terminal(terminal);
    }
    state.plugins.registrations = registrations;
    state.panels.placement = options.panel_placement;
    state.panels.anchor = options.anchor;
    if standalone {
        state.windows.launch([], false);
    }
    if embedding {
        let titles = clients.iter().map(|args| {
            let program = &args[0];
            std::path::Path::new(program)
                .file_name()
                .unwrap_or(program)
                .to_string_lossy()
                .split(['-', '_'])
                .map(|part| {
                    let mut chars = part.chars();
                    chars
                        .next()
                        .map(|c| format!("{}{}", c.to_uppercase(), chars.as_str()))
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join(" ")
        });
        state.windows.launch(titles, include_files);
    }
    let area = windows::Area::new(w as i32, h as i32);
    state.windows.shell.resize(area);
    let mut layout = if standalone {
        None
    } else if let Some(path) = options.layout {
        Some(windows::LayoutSession::open(
            path,
            &clients,
            live,
            options.cascade,
        )?)
    } else if live
        && !options.no_layout
        && let Some(path) = windows::LayoutSession::default_path()
    {
        match windows::LayoutSession::open(path, &clients, true, options.cascade) {
            Ok(file) => Some(file),
            Err(e) => {
                eprintln!("Workspace persistence disabled. {e:#}");
                None
            }
        }
    } else {
        None
    };
    if options.cascade {
        state.windows.shell.float(&[]);
    } else if let Some(layout) = &mut layout {
        layout.restore(&mut state.windows);
    }
    state.open_restored()?;
    if let Some(path) = options.panel {
        use std::io::Read;
        let mut src = String::new();
        fs::File::open(path)?
            .take((folio_html::MAX_HTML + 1) as u64)
            .read_to_string(&mut src)?;
        let app = if guest_target {
            App::Guest(folio_wayland::WindowId::first(0))
        } else if standalone {
            App::Local
        } else {
            App::FILES
        };
        if !standalone {
            state.windows.activate(app.owner());
        }
        state.install(app, src)?;
    }

    if live {
        // Programs named on the command line replace the usual ones.
        let startup = if embedding || standalone {
            vec![]
        } else {
            config.startup
        };
        return host::launch(state, w, h, &clients, &startup, layout);
    }
    state.prepare_previews();
    if let Some(path) = options.html {
        fs::write(path, view::page(&state))?;
    }
    if let Some(path) = options.snapshot {
        host::snapshot(state, w, h, &path, &clients, layout)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_embed_preserves_argv_and_rejects_empty_groups() {
        let options = Options::try_parse_from([
            "folio",
            "--embed",
            "first",
            "--flag",
            "a b",
            "--embed",
            "second",
            "--option=x",
        ])
        .unwrap();
        let commands = commands(&options.embed).unwrap();
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0], ["first", "--flag", "a b"]);
        assert_eq!(commands[1], ["second", "--option=x"]);
        assert!(super::commands(&["first".into(), "--embed".into()]).is_err());
    }
    #[test]
    fn embed_owns_the_remaining_arguments_and_cannot_export_html() {
        let options = Options::try_parse_from([
            "folio",
            "--files",
            "--embed",
            "editor",
            "--disable-server",
            "a b.html",
        ])
        .unwrap();
        assert_eq!(options.embed, ["editor", "--disable-server", "a b.html"]);
        assert!(Options::try_parse_from(["folio", "--embed"]).is_err());
        assert!(
            Options::try_parse_from(["folio", "--html", "out.html", "--embed", "editor"]).is_err()
        );
    }
}
