//! Evaluate the production FIS contract without a window, GPU or application data.
mod report;
mod score;
mod suite;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use folio_model::Mode as Generation;
use report::{Capture, Report, ResultRow, Run, Summary};
use score::{Outcome, Score, Session};
use std::{fs, path::PathBuf, process::ExitCode, time::Instant};
use suite::{App, Profile, Scenario, VERSION};

#[derive(Parser)]
#[command(
    version,
    about = "Evaluate model-generated Calendar and Files interfaces"
)]
struct Cli {
    #[command(subcommand)]
    command: Mode,
    /// Select a single conversation by its ID.
    #[arg(long, global = true, value_name = "ID")]
    case: Option<String>,
    /// Save a machine-readable report with raw replies. Use - for stdout.
    #[arg(long, global = true, value_name = "PATH")]
    json: Option<PathBuf>,
}
#[derive(Subcommand)]
enum Mode {
    /// Show the built-in conversations and prompts.
    List,
    /// Inspect the app vocabulary and generated instructions without a model.
    Capabilities {
        #[arg(value_enum)]
        app: App,
        /// Choose fis, plan or constrained.
        #[arg(long, default_value = "fis")]
        generation: Generation,
    },
    /// Send synthetic prompts to an installed local model on loopback.
    Run {
        #[arg(long, value_name = "MODEL")]
        ollama: String,
        /// Choose fis, plan or constrained.
        #[arg(long, default_value = "fis")]
        generation: Generation,
    },
    /// Rescore captured replies offline. Never contacts Ollama.
    Replay { file: PathBuf },
}

enum Source {
    Live(String, Generation),
    Replay(Capture),
}

impl Source {
    fn generation(&self) -> Generation {
        match self {
            Self::Live(_, mode) => *mode,
            Self::Replay(capture) => capture.generation,
        }
    }
}

fn describe<S: Profile>(mode: Generation) -> serde_json::Value {
    serde_json::json!({"capabilities":folio_model::catalog::<S>(),
        "generation":mode,"instructions":mode.instructions::<S>()})
}

fn evaluate<S: Profile>(scenario: &Scenario, source: &Source) -> Result<Run> {
    let generation = source.generation();
    let mut session = Session::<S>::new()?;
    let mut turns = vec![];
    let mut blocked = false;
    for (i, turn) in scenario.turns.iter().enumerate() {
        let mut row = ResultRow {
            prompt: turn.prompt,
            response: None,
            decoded: None,
            elapsed_ms: None,
            ollama: None,
            score: Score::new(Outcome::Blocked),
        };
        if !blocked {
            match source {
                Source::Replay(capture) => {
                    row.response = Some(capture.answer(scenario.id, i)?.to_owned())
                }
                Source::Live(model, _) => {
                    eprintln!(
                        "{}  {}/{}  {}",
                        scenario.id,
                        i + 1,
                        scenario.turns.len(),
                        turn.prompt
                    );
                    let instructions = generation.instructions::<S>();
                    let start = Instant::now();
                    let result = folio_ollama::generate(
                        model,
                        turn.prompt,
                        session.current(),
                        &instructions,
                    );
                    row.elapsed_ms = Some(start.elapsed().as_millis() as u64);
                    match result {
                        Ok(reply) => {
                            row.response = Some(reply.response);
                            row.ollama = Some(reply.stats);
                        }
                        Err(e) => row.score = Score::failed(Outcome::Transport, format!("{e:#}")),
                    }
                }
            }
            if let Some(text) = &row.response {
                match generation.decode::<S>(text) {
                    Ok(decoded) => {
                        row.score = session.grade(turn, &decoded)?;
                        if generation != Generation::Fis {
                            row.decoded = Some(decoded);
                        }
                    }
                    Err(err) => row.score = Score::failed(Outcome::InvalidPlan, format!("{err:#}")),
                }
            }
            blocked = !row.score.outcome.passed();
        }
        turns.push(row);
    }
    Ok(Run {
        id: scenario.id,
        app: scenario.app,
        turns,
    })
}

fn main() -> Result<ExitCode> {
    let cli = Cli::parse();
    let cases = suite::scenarios();
    let selected: Vec<_> = cases
        .iter()
        .filter(|c| cli.case.as_ref().is_none_or(|id| c.id == id))
        .collect();
    ensure!(
        !selected.is_empty(),
        "unknown scenario, see folio-eval list"
    );
    let source = match cli.command {
        Mode::List => {
            ensure!(cli.json.is_none(), "--json requires run or replay");
            for case in selected {
                println!("{}", case.id);
                for (i, t) in case.turns.iter().enumerate() {
                    println!("  {}. {}", i + 1, t.prompt);
                }
            }
            return Ok(ExitCode::SUCCESS);
        }
        Mode::Capabilities { app, generation } => {
            ensure!(cli.case.is_none(), "--case does not apply to capabilities");
            let value = match app {
                App::Calendar => describe::<folio_calendar_profile::CalendarSchema>(generation),
                App::Files => describe::<folio_files_profile::FilesSchema>(generation),
            };
            let json = serde_json::to_string_pretty(&value)?;
            if let Some(path) = cli.json.filter(|p| p.as_os_str() != "-") {
                fs::write(path, json + "\n")?;
            } else {
                println!("{json}");
            }
            return Ok(ExitCode::SUCCESS);
        }
        Mode::Replay { file } => {
            let bytes = fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
            let capture: Capture = serde_json::from_slice(&bytes)?;
            capture.validate(&cases)?;
            Source::Replay(capture)
        }
        Mode::Run { ollama, generation } => Source::Live(ollama, generation),
    };
    let scenarios = selected
        .into_iter()
        .map(|s| match s.app {
            App::Calendar => evaluate::<folio_calendar_profile::CalendarSchema>(s, &source),
            App::Files => evaluate::<folio_files_profile::FilesSchema>(s, &source),
        })
        .collect::<Result<Vec<_>>>()?;
    let generation = source.generation();
    let (mode, model) = match source {
        Source::Live(model, _) => ("ollama", Some(model)),
        Source::Replay(_) => ("replay", None),
    };
    let summary = Summary::collect(&scenarios);
    let report = Report {
        suite: VERSION,
        generation,
        mode,
        model,
        summary,
        scenarios,
    };
    if let Some(path) = cli.json {
        let json = serde_json::to_string_pretty(&report)?;
        if path.as_os_str() == "-" {
            println!("{json}");
        } else {
            fs::write(&path, json + "\n").with_context(|| format!("writing {}", path.display()))?;
            report.print();
        }
    } else {
        report.print();
    }
    Ok(if report.summary.transport_errors > 0 {
        ExitCode::from(3)
    } else if report.summary.passed != report.summary.planned {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    })
}
