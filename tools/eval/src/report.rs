use crate::{
    score::{Outcome, Score},
    suite::{App, VERSION},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
pub struct Report {
    pub suite: &'static str,
    pub generation: folio_model::Mode,
    pub mode: &'static str,
    pub model: Option<String>,
    pub summary: Summary,
    pub scenarios: Vec<Run>,
}

#[derive(Serialize)]
pub struct Run {
    pub id: &'static str,
    pub app: App,
    pub turns: Vec<ResultRow>,
}

#[derive(Serialize)]
pub struct ResultRow {
    pub prompt: &'static str,
    pub response: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decoded: Option<String>,
    pub elapsed_ms: Option<u64>,
    pub ollama: Option<folio_ollama::Stats>,
    #[serde(flatten)]
    pub score: Score,
}

#[derive(Default, Serialize)]
pub struct Summary {
    pub conversations: usize,
    pub completed: usize,
    pub planned: usize,
    pub blocked: usize,
    pub transport_errors: usize,
    pub passed: usize,
    pub follow_ups: usize,
    pub follow_ups_attempted: usize,
    pub follow_ups_passed: usize,
    pub generated_tokens: Option<u64>,
    pub prompt_tokens: Option<u64>,
    pub invalid_plans: usize,
    pub fis_replies: usize,
    pub parsed: usize,
    pub in_scope: usize,
    pub valid: usize,
    pub expected_refusals: usize,
    pub unexpected_refusals: usize,
    pub median_ms: Option<u64>,
    pub p95_ms: Option<u64>,
}

impl Summary {
    pub fn collect(runs: &[Run]) -> Self {
        use Outcome::*;
        let mut timings = vec![];
        let mut s = Self {
            conversations: runs.len(),
            ..Self::default()
        };
        for run in runs {
            s.completed += usize::from(run.turns.iter().all(|r| r.score.outcome.passed()));
            for (i, row) in run.turns.iter().enumerate() {
                let outcome = row.score.outcome;
                s.planned += 1;
                s.passed += usize::from(outcome.passed());
                if i > 0 {
                    s.follow_ups += 1;
                    s.follow_ups_attempted += usize::from(outcome != Blocked);
                    s.follow_ups_passed += usize::from(outcome.passed());
                }
                match outcome {
                    Blocked => s.blocked += 1,
                    Transport => s.transport_errors += 1,
                    InvalidPlan => s.invalid_plans += 1,
                    ExpectedRefusal => s.expected_refusals += 1,
                    UnexpectedRefusal => s.unexpected_refusals += 1,
                    Syntax | Scope | Profile | Mismatch | Pass => {
                        s.fis_replies += 1;
                        s.parsed += usize::from(outcome != Syntax);
                        s.in_scope += usize::from(!matches!(outcome, Syntax | Scope));
                        s.valid += usize::from(matches!(outcome, Pass | Mismatch));
                    }
                }
                if let Some(ms) = row.elapsed_ms
                    && row.response.is_some()
                {
                    timings.push(ms);
                }
            }
        }
        // Never turn missing token counts into zero tokens.
        let replies = runs
            .iter()
            .flat_map(|r| &r.turns)
            .filter_map(|r| r.ollama.as_ref());
        if replies.clone().next().is_some() {
            s.generated_tokens = replies.clone().map(|r| r.eval_count).sum();
            s.prompt_tokens = replies.map(|r| r.prompt_eval_count).sum();
        }
        timings.sort_unstable();
        let n = timings.len();
        if n > 0 {
            s.median_ms = Some(timings[(n - 1) / 2].midpoint(timings[n / 2]));
            s.p95_ms = Some(timings[(95 * n).div_ceil(100) - 1]);
        }
        s
    }
}
impl Report {
    pub fn print(&self) {
        let s = &self.summary;
        println!(
            "{}  {}  {:?}  {}",
            self.suite,
            self.mode,
            self.generation,
            self.model.as_deref().unwrap_or("offline")
        );
        for run in &self.scenarios {
            for (i, row) in run.turns.iter().enumerate() {
                let duration = row
                    .elapsed_ms
                    .map(|ms| format!("{ms} ms"))
                    .unwrap_or_default();
                print!(
                    "{:<22} {:>2}  {:<19} {:>10}",
                    run.id,
                    i + 1,
                    format!("{:?}", row.score.outcome),
                    duration
                );
                if let Some(detail) = &row.score.detail {
                    print!("  {}", detail.escape_debug());
                }
                println!();
            }
        }
        println!(
            "Conversations {}/{}   Turns {}/{}   Follow-ups {}/{} ({} attempted)   Blocked {}   Transport errors {}",
            s.completed,
            s.conversations,
            s.passed,
            s.planned,
            s.follow_ups_passed,
            s.follow_ups,
            s.follow_ups_attempted,
            s.blocked,
            s.transport_errors
        );
        println!(
            "Invalid plans {}   FIS replies {}   Parsed {}   In scope {}   App-valid {}   Refusals {} expected, {} unexpected",
            s.invalid_plans,
            s.fis_replies,
            s.parsed,
            s.in_scope,
            s.valid,
            s.expected_refusals,
            s.unexpected_refusals
        );
        if let (Some(prompt), Some(generated)) = (s.prompt_tokens, s.generated_tokens) {
            println!("Ollama tokens   prompt {prompt}   generated {generated}");
        }
        if let (Some(median), Some(p95)) = (s.median_ms, s.p95_ms) {
            println!("Response time   median {median} ms   p95 {p95} ms");
        }
    }
}

// A capture carries replies, never trusted scores or timing measurements.
#[derive(Deserialize)]
pub struct Capture {
    #[serde(default)]
    pub generation: folio_model::Mode,
    suite: String,
    scenarios: Vec<Conversation>,
}
#[derive(Deserialize)]
struct Conversation {
    id: String,
    turns: Vec<Answer>,
}
#[derive(Deserialize)]
struct Answer {
    prompt: Option<String>,
    response: Option<String>,
}
impl Capture {
    pub fn validate(&self, cases: &[crate::suite::Scenario]) -> Result<()> {
        ensure!(self.suite == VERSION, "expected suite {VERSION}");
        let mut seen = std::collections::BTreeSet::new();
        for run in &self.scenarios {
            ensure!(seen.insert(&run.id), "duplicate scenario {}", run.id);
            let case = cases
                .iter()
                .find(|case| case.id == run.id)
                .ok_or_else(|| anyhow::anyhow!("unknown scenario {}", run.id))?;
            ensure!(
                case.turns.len() == run.turns.len(),
                "wrong turn count in {}",
                run.id
            );
            for (t, reply) in case.turns.iter().zip(&run.turns) {
                ensure!(
                    reply.prompt.as_ref().is_none_or(|p| p == t.prompt),
                    "prompt mismatch in {}",
                    run.id
                );
            }
        }
        Ok(())
    }
    pub fn answer(&self, id: &str, i: usize) -> Result<&str> {
        let run = self
            .scenarios
            .iter()
            .find(|run| id == run.id)
            .ok_or_else(|| anyhow::anyhow!("missing scenario {id}"))?;
        run.turns[i]
            .response
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("missing response for {id}, turn {}", i + 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(outcome: Outcome, ms: u64, tokens: Option<u64>) -> ResultRow {
        let received = !matches!(outcome, Outcome::Transport | Outcome::Blocked);
        ResultRow {
            prompt: "test",
            response: received.then(String::new),
            decoded: None,
            elapsed_ms: (outcome != Outcome::Blocked).then_some(ms),
            ollama: received.then(|| {
                serde_json::from_value(json!({
                    "eval_count": tokens, "prompt_eval_count": 12
                }))
                .unwrap()
            }),
            score: Score::new(outcome),
        }
    }

    #[test]
    fn timings_and_token_counts_describe_only_received_generations() {
        let mut runs = [
            Run {
                id: "test",
                app: App::Files,
                turns: vec![
                    row(Outcome::Pass, 300, Some(9)),
                    row(Outcome::Mismatch, 10, Some(2)),
                    row(Outcome::Blocked, 0, None),
                ],
            },
            Run {
                id: "offline",
                app: App::Calendar,
                turns: vec![row(Outcome::Transport, 90_000, None)],
            },
        ];
        let summary = Summary::collect(&runs);
        assert_eq!((summary.median_ms, summary.p95_ms), (Some(155), Some(300)));
        assert_eq!(summary.follow_ups_attempted, 1);
        assert_eq!(summary.follow_ups, 2);
        assert_eq!(summary.transport_errors, 1);
        assert_eq!(summary.generated_tokens, Some(11));
        assert_eq!(summary.prompt_tokens, Some(24));

        runs[1].turns[0] = row(Outcome::ExpectedRefusal, 120, None);
        let summary = Summary::collect(&runs);
        assert_eq!(summary.completed, 1);
        assert_eq!(summary.median_ms, Some(120));
        assert_eq!(summary.generated_tokens, None);
        assert_eq!(summary.prompt_tokens, Some(36));
    }
}
