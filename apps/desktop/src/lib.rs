//! One document for the desktop. Only trusted Rust templates produce DOM.
mod host;
mod icons;
mod state;
mod view;
mod windows;
use anyhow::{Result, ensure};
use clap::{Parser, ValueEnum};
use folio_calendar::Date;
use folio_files::storage::Source;
/// An assistant target. A slot may be reused after closing, whereas
/// the shell allocates a fresh WindowId on every open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum App {
    Calendar,
    Files,
    FilesWindow(u8),
    Guest(folio_wayland::WindowId),
    Local,
}
const MAX_FILES_WINDOWS: u8 = 8;
impl App {
    /// A launcher can create a new window. Other dock entries identify
    /// running instances and disappear with their windows.
    fn has_launcher(self) -> bool {
        matches!(self, Self::Calendar | Self::Files)
    }

    fn owner(self) -> windows::Content {
        match self {
            Self::Guest(id) => windows::Content::Native(id),
            Self::Local => windows::Content::Tool(self),
            _ => windows::Content::Builtin(self),
        }
    }
    fn key(self) -> String {
        match self {
            Self::Guest(id) => format!("guest-{id}"),
            Self::FilesWindow(n) => format!("files-{n}"),
            _ => name(self).into(),
        }
    }
    fn from_key(key: &str) -> Option<Self> {
        match key {
            "calendar" => Some(Self::Calendar),
            "files" => Some(Self::Files),
            "local" => Some(Self::Local),
            key if key.starts_with("guest-") => {
                Some(Self::Guest(key.strip_prefix("guest-")?.parse().ok()?))
            }
            _ => {
                let n = key.strip_prefix("files-")?.parse().ok()?;
                (2..=MAX_FILES_WINDOWS)
                    .contains(&n)
                    .then_some(Self::FilesWindow(n))
            }
        }
    }
    fn capabilities(self) -> folio_html::Capabilities {
        match self {
            Self::Calendar => folio_html::Capabilities::Calendar,
            Self::Guest(_) | Self::Local => folio_html::Capabilities::Local,
            Self::Files | Self::FilesWindow(_) => folio_html::Capabilities::Files,
        }
    }
}
use std::{ffi::OsString, fs, path::PathBuf};

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Calendar,
    Files,
    Both,
}

impl Mode {
    fn initial_app(self) -> App {
        match self {
            Self::Files => App::Files,
            Self::Calendar | Self::Both => App::Calendar,
        }
    }
}

#[derive(Parser)]
#[command(version, about = "Folio desktop • native HTML and CSS on Blitz")]
struct Options {
    /// Open one window or the paired desktop.
    #[arg(long, value_enum)]
    app: Option<Mode>,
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
    #[arg(long, default_value = "2026-05-13")]
    date: Date,
    /// Browse this directory read-only in Files. Defaults to sample content.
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
    /// Stable layout label per --embed, in order. Supply all labels before the first --embed.
    #[arg(long = "client-id", value_name = "LABEL")]
    client_ids: Vec<String>,
    /// Opt in a launch by 1-based index. Use N=app or N=./trusted-executable.
    #[arg(long = "plugin", value_name = "N=PROVIDER")]
    plugins: Vec<state::interaction::PluginSpec>,
    /// Inspect the selected launch on startup and show its app controls.
    #[arg(long, value_name = "N", conflicts_with = "panel")]
    inspect: Option<std::num::NonZeroUsize>,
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
pub fn run(default: Mode) -> Result<()> {
    let options = Options::parse();
    let clients = commands(&options.embed)?;
    let launches = windows::Launches::new(&clients, &options.client_ids)?;
    let registrations =
        state::interaction::Registrations::new(options.plugins, options.inspect, clients.len())?;
    let embedding = !clients.is_empty();
    let standalone = options.panel.is_some()
        && options.panel_placement == state::Presentation::Window
        && options.app.is_none()
        && default == Mode::Both
        && !embedding;
    let guest_target = embedding
        && options.app.is_none()
        && options.panel_placement != state::Presentation::Inline;
    let include_app = options.app.is_some() || (options.panel.is_some() && !guest_target);
    let mode = options
        .app
        .unwrap_or(if embedding && default == Mode::Both {
            Mode::Calendar
        } else {
            default
        });
    let paired = if embedding {
        clients.len() > 1 || include_app
    } else {
        mode == Mode::Both && !standalone
    };
    let (w, h) = options
        .size
        .unwrap_or(if paired { (1600, 880) } else { (1280, 800) });
    ensure!(options.date.year() > 0, "Use a date in years 1–9999");
    let source = match options.root {
        Some(p) => Source::disk(&p)?,
        None => Source::Demo,
    };
    let live = options.snapshot.is_none() && options.html.is_none();
    let mut context = mode.initial_app();
    let mut windows = windows::WindowBindings::new(mode, context);
    if standalone {
        windows.launch([], false);
        context = App::Local;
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
        windows.launch(titles, include_app);
    }
    let area = windows::Area::new(w as i32, h as i32);
    windows.shell.resize(area);
    let mut layout = if standalone {
        None
    } else if let Some(path) = options.layout {
        Some(windows::LayoutSession::open(
            path,
            launches,
            live,
            options.cascade,
        )?)
    } else if live
        && !options.no_layout
        && let Some(path) = windows::LayoutSession::default_path(mode, embedding, include_app)
    {
        match windows::LayoutSession::open(path, launches, true, options.cascade) {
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
        windows.shell.float(&[]);
    } else if let Some(layout) = &mut layout {
        layout.restore(&mut windows, area);
        if let Some(requested) = options.app {
            windows.request_builtins(requested);
        } else if !embedding && default != Mode::Both {
            windows.request_builtins(default);
        }
        if options.panel.is_none()
            && let Some(app) = windows.recent_builtin()
        {
            context = app;
        }
    }
    if options.panel.is_some() && !standalone {
        if guest_target {
            context = App::Guest(folio_wayland::WindowId::first(0));
        }
        windows.activate(context.owner());
    }

    // Start app controllers only after launch options and the saved layout
    // have determined which windows actually exist.
    let mut state =
        state::Desktop::from_windows(windows, context, options.date, source, options.model, live)?;
    state.registrations = registrations;
    state.default_presentation = options.panel_placement;
    state.anchor = options.anchor;
    if let Some(path) = options.panel {
        use std::io::Read;
        let mut src = String::new();
        fs::File::open(path)?
            .take((folio_html::MAX_HTML + 1) as u64)
            .read_to_string(&mut src)?;
        state.install(context, src)?;
    }

    if live {
        return host::launch(state, w, h, &clients, layout);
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

fn name(app: App) -> &'static str {
    match app {
        App::Calendar => "calendar",
        App::Guest(_) => "application",
        App::Local => "local",
        App::Files | App::FilesWindow(_) => "files",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_syntax_is_checked_by_clap() {
        for spec in ["0=app", "app", "1=", "bad=./tool"] {
            assert!(Options::try_parse_from(["folio", "--plugin", spec]).is_err());
        }
        assert!(Options::try_parse_from(["folio", "--inspect", "0"]).is_err());
        assert!(
            Options::try_parse_from(["folio", "--plugin", "2=./x=y", "--plugin", "1=app"]).is_ok()
        );
    }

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
            "--app",
            "files",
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
