//! Evaluate the production HTML contract without a window, GPU or application data.
mod context;
mod native;
mod report;
mod score;
mod suite;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};

use report::{Capture, Report, ResultRow, Run, Summary};
use score::{Outcome, Score};
use std::{fs, path::PathBuf, process::ExitCode, time::Instant};
use suite::{App, Scenario, Suite};

#[derive(Parser)]
#[command(
    version,
    about = "Evaluate model-generated HTML for built-in and inspected native apps"
)]
struct Cli {
    #[command(subcommand)]
    command: Mode,
    /// Select html (default) or native. Replay infers this from the capture.
    #[arg(long, global = true, value_enum)]
    suite: Option<Suite>,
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
    },
    /// Send synthetic prompts to an installed local model on loopback.
    Run {
        #[arg(long, value_name = "MODEL")]
        ollama: String,
    },
    /// Rescore captured replies offline. Never contacts Ollama.
    Replay { file: PathBuf },
}

enum Source {
    Live(String),
    Replay(Capture),
}

fn evaluate(scenario: &Scenario, source: &Source) -> Result<Run> {
    let mut context = context::Context::new(scenario.app)?;
    let mut turns = vec![];
    let mut blocked = false;
    for (i, turn) in scenario.turns.iter().enumerate() {
        let mut row = ResultRow {
            prompt: turn.prompt,
            response: None,
            elapsed_ms: None,
            ollama: None,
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
                    let (instructions, prompt) = context.request(turn.prompt);
                    let start = Instant::now();
                    let result = folio_ollama::Client::default().generate(
                        model,
                        &prompt,
                        &instructions.system,
                        instructions.format.as_ref(),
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
                row.score = score::grade(&mut context, turn, text);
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
    let source = match cli.command {
        Mode::List => {
            ensure!(cli.json.is_none(), "--json requires run or replay");
            None
        }
        Mode::Capabilities { app } => {
            ensure!(
                cli.case.is_none() && cli.suite.is_none(),
                "--case and --suite do not apply to capabilities"
            );
            let context = context::Context::new(app)?;
            let mut value = serde_json::json!({
                "collections": context.collections(),
                "instructions": context.instructions().system,
            });
            if let Some(current) = context.current {
                value["current"] = current.into();
            }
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
            Some(Source::Replay(serde_json::from_slice(&bytes)?))
        }
        Mode::Run { ollama } => Some(Source::Live(ollama)),
    };
    let suite = match &source {
        Some(Source::Replay(capture)) => {
            let suite = capture.suite()?;
            ensure!(
                cli.suite.is_none_or(|s| s == suite),
                "capture suite does not match --suite"
            );
            suite
        }
        _ => cli.suite.unwrap_or_default(),
    };
    let cases = suite.scenarios();
    if let Some(Source::Replay(capture)) = &source {
        capture.validate(&cases)?;
    }
    let selected: Vec<_> = cases
        .iter()
        .filter(|c| cli.case.as_ref().is_none_or(|id| c.id == id))
        .collect();
    ensure!(
        !selected.is_empty(),
        "unknown scenario, see folio-eval list for the selected suite"
    );
    let Some(source) = source else {
        for case in selected {
            println!("{}", case.id);
            for (i, t) in case.turns.iter().enumerate() {
                println!("  {}. {}", i + 1, t.prompt);
            }
        }
        return Ok(ExitCode::SUCCESS);
    };
    let scenarios = selected
        .into_iter()
        .map(|s| evaluate(s, &source))
        .collect::<Result<Vec<_>>>()?;

    let (mode, model) = match source {
        Source::Live(model) => ("ollama", Some(model)),
        Source::Replay(_) => ("replay", None),
    };
    let summary = Summary::collect(&scenarios);
    let report = Report {
        suite: suite.version(),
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
