//! Shared desktop launch options and FIS transport for native apps.
use anyhow::{Context, Result};
use clap::{Arg, ArgAction, ArgMatches, Args, Command, FromArgMatches, Parser};
use folio_ui::{App, Canvas};
use std::{fs, path::PathBuf};

#[derive(Args)]
struct Common {
    /// Load a replacement base sheet.
    #[arg(long, value_name = "FILE")]
    base: Option<PathBuf>,
    /// Apply a FIS directive in command-line order. May be repeated.
    #[arg(long, value_name = "FILE")]
    patch: Vec<PathBuf>,
    /// Read additional FIS directives from standard input.
    #[arg(long)]
    stdin: bool,
    /// Run as a standalone client without the desktop and dock.
    #[arg(long)]
    window: bool,
    /// Set the initial width and height.
    #[arg(long, value_name = "WIDTHxHEIGHT", default_value = "1280x800", value_parser = parse_size)]
    size: (u32, u32),
    /// Enable Ask Folio with a locally installed Ollama model.
    #[arg(long, value_name = "MODEL")]
    ollama: Option<String>,
    /// Render a PNG and exit without opening a window.
    #[arg(long, value_name = "FILE.png", conflicts_with = "once")]
    snapshot: Option<PathBuf>,
    /// Present one native frame and exit.
    #[arg(long)]
    once: bool,
}

fn parse_size(value: &str) -> Result<(u32, u32), &'static str> {
    let (w, h) = value.split_once('x').ok_or("use WIDTHxHEIGHT")?;
    match (w.parse(), h.parse()) {
        (Ok(w @ 360..=4096), Ok(h @ 480..=4096)) => Ok((w, h)),
        _ => Err("size must be 360x480 through 4096x4096"),
    }
}

/// One built-in layer exposed by an app as a valueless long option.
pub struct Preset {
    pub flag: &'static str,
    pub help: &'static str,
    pub source: &'static str,
}

fn command<A: Parser>(presets: &[Preset]) -> Command {
    Common::augment_args(A::command())
        .args_override_self(true)
        .args(presets.iter().map(|p| {
            // Append an implicit value so clap records each occurrence, including
            // multiple uses of a preset separated by a patch that drops it.
            Arg::new(p.flag)
                .long(p.flag)
                .help(p.help)
                .num_args(0)
                .action(ArgAction::Append)
                .default_missing_value(p.flag)
        }))
}

enum Layer {
    File(PathBuf),
    Builtin(&'static str),
}

pub struct Launch {
    pub base: String,
    pub desktop: bool,
    pub model: Option<String>,
    patches: Vec<Layer>,
    width: u32,
    height: u32,
    snapshot: Option<PathBuf>,
    once: bool,
    stream: bool,
}
impl Launch {
    pub fn interactive(&self) -> bool {
        !self.once && self.snapshot.is_none()
    }
    pub fn parse<A: Parser>(base: &str, presets: &[Preset]) -> Result<(Self, A)> {
        let matches = command::<A>(presets).get_matches();
        let app = A::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
        Ok((Self::from_matches(base, presets, &matches)?, app))
    }

    fn from_matches(base: &str, presets: &[Preset], matches: &ArgMatches) -> Result<Self> {
        let common = Common::from_arg_matches(matches)?;
        let base = match common.base {
            Some(path) => fs::read_to_string(&path)
                .with_context(|| format!("reading base sheet {}", path.display()))?,
            None => base.to_owned(),
        };
        // Layer order is semantic. A user patch can depend on a preset or vice versa.
        let indices = |name: &str| matches.indices_of(name).into_iter().flatten();
        let mut layers: Vec<_> = indices("patch")
            .zip(common.patch.into_iter().map(Layer::File))
            .collect();
        for p in presets {
            layers.extend(indices(p.flag).map(|i| (i, Layer::Builtin(p.source))));
        }
        layers.sort_by_key(|(i, _)| *i);
        Ok(Self {
            base,
            desktop: !common.window,
            model: common.ollama,
            patches: layers.into_iter().map(|(_, src)| src).collect(),
            width: common.size.0,
            height: common.size.1,
            snapshot: common.snapshot,
            once: common.once,
            stream: common.stdin,
        })
    }
    pub fn start<A: App>(
        self,
        mut app: A,
        title: &str,
        apply: fn(&mut A, &str) -> Result<()>,
    ) -> Result<()> {
        let Self {
            desktop,
            patches,
            width,
            height,
            snapshot,
            once,
            stream,
            ..
        } = self;
        for patch in patches {
            match patch {
                Layer::Builtin(source) => apply(&mut app, source)?,
                Layer::File(path) => {
                    let source = fs::read_to_string(&path)
                        .with_context(|| format!("reading patch {}", path.display()))?;
                    apply(&mut app, &source)
                        .with_context(|| format!("applying patch {}", path.display()))?;
                }
            }
        }
        if stream && (snapshot.is_some() || once) {
            let mut failure = None;
            folio_fis::read_stream(std::io::stdin().lock(), |source| {
                failure = apply(&mut app, &source).err();
                failure.is_none()
            })?;
            if let Some(err) = failure {
                return Err(err);
            }
        }
        if let Some(path) = snapshot {
            let mut c = Canvas::default();
            app.draw(&mut c, width as f64, height as f64);
            return folio_ui::snapshot(&c, width, height, &path);
        }
        let source: Option<folio_ui::Source> = if stream && !once {
            Some(Box::new(|send| {
                if let Err(err) = folio_fis::read_stream(std::io::stdin().lock(), send) {
                    eprintln!("FIS input stopped: {err:#}")
                }
            }))
        } else {
            None
        };
        folio_ui::run(app, title, (width, height), desktop, once, source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::error::ErrorKind;

    #[derive(Parser)]
    struct Demo {
        #[arg(long)]
        name: Option<String>,
    }
    const PRESETS: &[Preset] = &[
        Preset {
            flag: "find",
            help: "Open search",
            source: "find",
        },
        Preset {
            flag: "compact",
            help: "Compact search",
            source: "compact",
        },
    ];

    #[test]
    fn interleaved_layer_order_survives_clap() -> Result<()> {
        let matches = command::<Demo>(PRESETS).try_get_matches_from([
            "demo",
            "--patch=a",
            "--find",
            "--name",
            "a name",
            "--compact",
            "--patch",
            "b",
            "--find",
            "--patch=c",
        ])?;
        let launch = Launch::from_matches("base", PRESETS, &matches)?;
        let layers: Vec<_> = launch
            .patches
            .iter()
            .map(|p| match p {
                Layer::File(f) => f.to_str().unwrap(),
                Layer::Builtin(s) => s,
            })
            .collect();
        assert_eq!(layers, ["a", "find", "compact", "b", "find", "c"]);
        assert_eq!(
            Demo::from_arg_matches(&matches)?.name.as_deref(),
            Some("a name")
        );
        Ok(())
    }
    #[test]
    fn validates_common_arguments_before_launch() -> Result<()> {
        let parse = |args: &[&str]| command::<Demo>(PRESETS).try_get_matches_from(args);
        let defaults = Launch::from_matches("base", PRESETS, &parse(&["demo"])?)?;
        assert_eq!((defaults.width, defaults.height), (1280, 800));
        assert!(defaults.desktop && defaults.patches.is_empty());
        let repeated = parse(&[
            "demo",
            "--size",
            "360x480",
            "--size=800x600",
            "--window",
            "--window",
        ])?;
        let selected = Launch::from_matches("base", PRESETS, &repeated)?;
        assert_eq!((selected.width, selected.height), (800, 600));
        assert!(!selected.desktop);
        for size in ["360x480", "4096x4096"] {
            parse(&["demo", "--size", size])?;
        }
        for size in ["360", "360x479", "x480", "359x480", "4097x480", "360x4097"] {
            assert_eq!(
                parse(&["demo", "--size", size]).unwrap_err().kind(),
                ErrorKind::ValueValidation
            );
        }
        assert_eq!(
            parse(&["demo", "--once", "--snapshot", "out.png"])
                .unwrap_err()
                .kind(),
            ErrorKind::ArgumentConflict
        );
        assert_eq!(
            parse(&["demo", "--help"]).unwrap_err().kind(),
            ErrorKind::DisplayHelp
        );
        assert!(parse(&["demo", "--unknown"]).is_err());
        assert!(parse(&["demo", "--patch"]).is_err());
        Ok(())
    }
}
