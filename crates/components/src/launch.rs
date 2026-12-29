//! Shared desktop launch options and FIS transport for native apps.
use anyhow::{Context, Result, ensure};
use folio_ui::{App, Canvas};
use std::{fs, path::PathBuf};

pub struct Launch {
    pub base: String,
    pub desktop: bool,
    pub model: Option<String>,
    patches: Vec<String>,
    width: u32,
    height: u32,
    snapshot: Option<PathBuf>,
    once: bool,
    stream: bool,
}
impl Launch {
    pub fn parse(
        base: &str,
        usage: &str,
        mut extra: impl FnMut(&str, &mut dyn FnMut() -> Result<String>, &mut Vec<String>) -> Result<()>,
    ) -> Result<Option<Self>> {
        let mut base = base.to_owned();
        let mut patches = vec![];
        let (mut width, mut height) = (1280u32, 800u32);
        let mut snapshot = None;
        let mut model = None;
        let (mut stream, mut desktop, mut once) = (false, true, false);
        let mut args = std::env::args().skip(1);
        while let Some(a) = args.next() {
            let mut value = || {
                args.next()
                    .with_context(|| format!("missing value for {a}"))
            };
            match a.as_str() {
                "--ollama" => model = Some(value()?),

                "--size" => {
                    let v = value()?;
                    let (w, h) = v.split_once('x').context("use WIDTHxHEIGHT")?;
                    width = w.parse()?;
                    height = h.parse()?
                }
                "--base" => base = fs::read_to_string(value()?)?,
                "--patch" => patches.push(fs::read_to_string(value()?)?),
                "--snapshot" => snapshot = Some(PathBuf::from(value()?)),
                "--stdin" => stream = true,
                "--window" => desktop = false,
                "--once" => once = true,
                "--help" | "-h" => {
                    println!(
                        "{usage} [--window] [--size WIDTHxHEIGHT] [--base FILE] [--patch FILE ...] [--stdin] [--ollama LOCAL_MODEL] [--snapshot FILE.png | --once]"
                    );
                    return Ok(None);
                }
                _ => extra(&a, &mut value, &mut patches)?,
            }
        }
        ensure!(
            (360..=4096).contains(&width) && (480..=4096).contains(&height),
            "size must be 360x480 through 4096x4096"
        );

        ensure!(!(snapshot.is_some() && once), "choose --snapshot or --once");
        Ok(Some(Self {
            base,
            desktop,
            model,
            patches,
            width,
            height,
            snapshot,
            once,
            stream,
        }))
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
            apply(&mut app, &patch)?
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
