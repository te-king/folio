//! Optional, explicit loopback Ollama adapter. The model supplies view
//! definitions only. No event data, files or shell commands cross this API.
use crate::{HitMap, Interface, Schema};
use anyhow::{Context, Result, ensure};
use folio_runtime::assistant::{Request, Resolution};
use folio_ui::Command;
use serde_json::{Value, json};
use std::time::Duration;

const CONTROLS: &str = r#"Use one panel#info in #workspace. Give each descendant a unique ID.
When refining a task, preserve form and control IDs, field names, choices and actions.
You can nest row and column (optional gap 0..24), text, metric, list, button, and form.
Rows wrap automatically. Direct children of a row may set basis (preferred width 80..640) and grow (share of extra width 1..12, default 1).
$items denotes the current visible collection. Here is an interactive search example:
@layer assistant {
  @component Submit(caption) {
    button { label: %caption; action: submit; primary: true; }
  }
  @create panel#info in #workspace {
    title: "Search";
    form#search {
      submit: filter;
      input#term { name: query; label: "Contains"; placeholder: "Type a few letters"; }
      row#actions {
        button#clear { label: "Clear filter"; action: clearFilter; }
        Submit#go { caption: "Search"; }
      }
    }
    text#heading { value: "Matches"; heading: true; }
    list#results { items: $items; limit: 4; }
  }
}
Do not nest forms. A form needs a submit button. Optional action: reset; clears only the form.
Only use the specified fields and actions. Use short text (48 characters maximum).
Only #grid highlight may be overridden. Do not change or remove existing nodes."#;

pub struct Reply {
    pub id: u64,
    pub result: Result<String>,
}

#[derive(Default)]
pub struct Assistant {
    sequence: u64,
    pub model: Option<String>,
    pending: Option<Request>,
}
impl Assistant {
    pub fn pending_id(&self) -> Option<u64> {
        self.pending.as_ref().map(|_| self.sequence)
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn ready(&self) -> bool {
        self.model.is_some() && !self.pending()
    }
    pub fn request<S: Schema>(
        &mut self,
        ui: &Interface<S>,
        guide: &'static str,
        prompt: &str,
    ) -> Result<Box<dyn FnOnce() -> Reply + Send>> {
        let model = self.model.clone().context("No local model configured")?;
        ensure!(
            !self.pending() && !prompt.trim().is_empty(),
            "Enter a request"
        );
        ensure!(ui.offer.is_none(), "Review the pending change first");
        self.pending = Some(ui.begin_request(ui.forms.stamp())?);
        let current = ui.assistant_source().unwrap_or("none").to_owned();
        let message = prompt.to_owned();
        self.sequence += 1;
        let id = self.sequence;
        Ok(Box::new(move || Reply {
            id,
            result: request_at(11434, &model, &message, &current, guide),
        }))
    }
    /// Match the ticket before taking the pending request. A duplicate
    /// completion cannot consume a newer request or disturb its editor.
    pub fn deliver<S: Schema, A, M>(
        &mut self,
        ui: &mut Interface<S>,
        hits: &mut HitMap<A>,
        notice: &mut String,
        reply: Reply,
    ) -> Command<M> {
        if self.pending_id() != Some(reply.id) {
            return Command::Ignore;
        }
        let revision = ui.revision;
        match self.receive(ui, reply) {
            Ok(()) => notice.clear(),
            Err(e) => *notice = format!("{e:#}"),
        }
        if ui.kept_targets_since(revision) {
            Command::Redraw
        } else {
            hits.finish(Command::Redraw)
        }
    }
    fn receive<S: Schema>(&mut self, ui: &mut Interface<S>, reply: Reply) -> Result<()> {
        let request = self.pending.take().context("Unexpected model response")?;
        match ui.resolve(request, ui.forms.stamp(), &reply.result?)? {
            Resolution::Publish(proposal) => ui.publish(proposal.transition),
            Resolution::Review(proposal) => ui.offer = Some(proposal),
        }
        Ok(())
    }
}

impl<S: Schema> Interface<S> {
    pub fn has_offer(&self) -> bool {
        self.offer.is_some()
    }

    pub fn keep_draft(&mut self) {
        self.offer = None;
    }

    pub fn accept_change(&mut self) {
        if let Some(proposal) = self.offer.take() {
            self.publish(proposal.transition);
        }
    }
}

fn request_at(port: u16, model: &str, request: &str, current: &str, guide: &str) -> Result<String> {
    ensure!(
        !model.is_empty() && !model.contains("cloud"),
        "Use an installed local Ollama model"
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(90)))
        .build()
        .into();
    let mut reply = agent
        .post(format!("http://127.0.0.1:{port}/api/generate"))
        .send_json(
            json!({"model":model,"stream":false,"system":format!("{guide}\n{CONTROLS}"),
        "prompt":format!("Current panel definition: {current}\nRequest: {request}"),
        "options":{"temperature":0,"num_predict":1024}}),
        )
        .context("Local Ollama request failed. Check the server and installed model")?;
    let body: Value = reply.body_mut().with_config().limit(65536).read_json()?;
    ensure!(body["done"] == true, "Incomplete Ollama reply");
    Ok(body["response"]
        .as_str()
        .context("Missing FIS response")?
        .trim()
        .into())
}

/// An explicit host operation, with no asynchronous request in flight.
pub fn apply<S: Schema>(ui: &mut Interface<S>, source: &str) -> Result<()> {
    ui.publish(ui.propose(source)?.transition);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const RESPONSE: &str = "@drop assistant;";
    #[test]
    #[ignore = "requires local loopback socket"]
    fn loopback_protocol() -> Result<()> {
        use std::{
            io::{BufRead, Read, Write},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let worker = std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut r = std::io::BufReader::new(&client);
            let mut size = 0;
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            assert!(line.starts_with("POST /api/generate "));
            loop {
                line.clear();
                r.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(s) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    size = s.trim().parse().unwrap()
                }
            }
            let mut bytes = vec![0; size];
            r.read_exact(&mut bytes).unwrap();
            let payload: Value = serde_json::from_slice(&bytes).unwrap();
            assert!(
                payload["prompt"]
                    .as_str()
                    .unwrap()
                    .contains("My next two events")
            );
            assert_eq!(payload["stream"], false);
            let system = payload["system"].as_str().unwrap();
            assert!(system.contains("FIS test") && system.contains("submit: filter"));
            let body = json!({"response":RESPONSE,"done":true}).to_string();
            write!(client,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        });
        let patch = request_at(port, "test", "My next two events", "none", "FIS test")?;
        worker.join().unwrap();
        assert_eq!(patch, RESPONSE);
        folio_runtime::assistant::validate_scope(&patch)?;
        Ok(())
    }
}
