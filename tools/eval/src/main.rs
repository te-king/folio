//! Evaluate the production HTML contract without a window, GPU or application data.
mod report;
mod score;
mod suite;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use folio_assistant::{Model, Request};

use report::{Capture, Report, ResultRow, Run, Summary};
use score::{Outcome, Score};
use std::{fs, path::PathBuf, process::ExitCode, time::Instant};
use suite::{App, Scenario, VERSION};

#[derive(Parser)]
#[command(version, about = "Evaluate the panels a model writes")]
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
    /// Show what a model is told about a window, without using one.
    Instructions {
        #[arg(value_enum)]
        app: App,
    },
    /// Send synthetic prompts to a model of Ollama, or of another server.
    Run {
        model: String,
        /// A server with an OpenAI-compatible API.
        #[arg(long)]
        url: Option<String>,
        /// A file that holds the key for the server.
        #[arg(long, requires = "url", value_name = "FILE")]
        key_file: Option<PathBuf>,
    },
    /// Rescore captured replies offline. Never contacts a model.
    Replay { file: PathBuf },
}

enum Source {
    Live(Model),
    Replay(Capture),
}

fn evaluate(scenario: &Scenario, source: &Source) -> Result<Run> {
    let app = scenario.app;
    let mut current = None;
    let mut turns = vec![];
    let mut blocked = false;
    for (i, turn) in scenario.turns.iter().enumerate() {
        let mut row = ResultRow {
            prompt: turn.prompt,
            response: None,

            elapsed_ms: None,
            stats: None,
            score: Score::new(Outcome::Blocked),
        };
        if !blocked {
            match source {
                Source::Replay(capture) => {
                    row.response = Some(capture.answer(scenario.id, i)?.to_owned())
                }
                Source::Live(model) => {
                    eprintln!(
                        "{}  {}/{}  {}",
                        scenario.id,
                        i + 1,
                        scenario.turns.len(),
                        turn.prompt
                    );
                    let instructions =
                        folio_html::Instructions::new(&app.grants(), turn.window.is_some());
                    let start = Instant::now();
                    let result = model.generate(
                        &Request {
                            system: instructions.system,
                            prompt: folio_html::prompt(
                                turn.prompt,
                                current.as_deref(),
                                turn.window,
                            ),
                        },
                        &|| false,
                    );
                    row.elapsed_ms = Some(start.elapsed().as_millis() as u64);
                    match result {
                        Ok(reply) => {
                            row.response = Some(reply.text);
                            row.stats = Some(reply.stats);
                        }
                        Err(e) => row.score = Score::failed(Outcome::Transport, format!("{e:#}")),
                    }
                }
            }
            if let Some(text) = &row.response {
                row.score = score::grade(app, turn, text);
                if row.score.outcome == Outcome::Pass {
                    current = if matches!(turn.goal, suite::Goal::Dismiss) {
                        None
                    } else {
                        Some(text.clone())
                    };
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
        Mode::Instructions { app } => {
            ensure!(
                cli.case.is_none() && cli.json.is_none(),
                "--case and --json do not apply to instructions"
            );
            println!(
                "{}",
                folio_html::Instructions::new(&app.grants(), false).system
            );
            return Ok(ExitCode::SUCCESS);
        }
        Mode::Replay { file } => {
            let bytes = fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
            let capture: Capture = serde_json::from_slice(&bytes)?;
            capture.validate(&cases)?;
            Source::Replay(capture)
        }
        Mode::Run {
            model,
            url,
            key_file,
        } => Source::Live(Model::new(&model, url.as_deref(), key_file.as_deref())?),
    };
    let scenarios = selected
        .into_iter()
        .map(|s| evaluate(s, &source))
        .collect::<Result<Vec<_>>>()?;

    let (mode, model) = match source {
        Source::Live(model) => ("live", Some(model.to_string())),
        Source::Replay(_) => ("replay", None),
    };
    let summary = Summary::collect(&scenarios);
    let report = Report {
        suite: VERSION,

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
