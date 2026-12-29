//! Optional, explicit loopback Ollama adapter. The model supplies view
//! definitions only. No event data, files or shell commands cross this API.
use crate::{Interface, Schema};
use anyhow::{Context, Result, bail, ensure};
use folio_fis::{Patch, Rule, parse};
use folio_ui::Command;
use serde_json::{Value, json};
use std::{collections::BTreeSet, time::Duration};

const CONTROLS: &str = r#"Use one panel#info in #workspace. Give each descendant a unique ID.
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

#[derive(Default)]
pub struct Assistant {
    pub model: Option<String>,
    pending: Option<u64>,
    source: String,
}
impl Assistant {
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
    ) -> Result<Command> {
        let model = self.model.clone().context("No local model configured")?;
        ensure!(
            !self.pending() && !prompt.trim().is_empty(),
            "Enter a request"
        );
        ensure!(
            ui.layout
                .panel
                .as_ref()
                .is_none_or(|p| p.owner == "assistant"),
            "Dismiss the current panel before asking for a new one"
        );
        let current = if ui.has("assistant") {
            self.source.clone()
        } else {
            "none".into()
        };
        let message = prompt.to_owned();
        self.pending = Some(ui.revision);
        Ok(Command::Task(Box::new(move || {
            request_at(11434, &model, &message, &current, guide)
        })))
    }
    pub fn receive<S: Schema>(
        &mut self,
        ui: &mut Interface<S>,
        reply: Result<String>,
    ) -> Result<()> {
        ensure!(
            self.pending.take() == Some(ui.revision),
            "Layers changed. Discarded the stale response."
        );
        let source = reply?;
        apply(ui, &source)?;
        self.source = source;
        Ok(())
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

// Expand without host definitions before checking ancestry. Only the
// application's schema can authorize the resulting feeds and actions.
fn validate(source: &str) -> Result<Patch> {
    ensure!(
        source != "UNSUPPORTED",
        "That request needs a component outside this demo"
    );
    let patch = parse(source)?.expanded()?;
    match &patch {
        Patch::Drop(name) if name == "assistant" => {}
        Patch::Layer(name, ops) if name == "assistant" => {
            let mut subtree = BTreeSet::new();
            for op in ops {
                match op {
                    Rule::Set(id, props)
                        if id == "grid" && props.len() == 1 && props.contains_key("highlight") => {}
                    Rule::Create {
                        kind,
                        id,
                        parent: Some(p),
                        ..
                    } if kind == "panel" && p == "workspace" && id == "info" => {
                        ensure!(subtree.insert(id), "duplicate panel");
                    }
                    Rule::Create {
                        kind,
                        id,
                        parent: Some(p),
                        ..
                    } if subtree.contains(p)
                        && matches!(
                            kind.as_str(),
                            "row"
                                | "column"
                                | "form"
                                | "input"
                                | "toggle"
                                | "choice"
                                | "text"
                                | "metric"
                                | "list"
                                | "button"
                        ) =>
                    {
                        ensure!(subtree.insert(id), "duplicate panel child");
                    }
                    _ => bail!("Model output outside the panel scope"),
                }
            }
            ensure!(!subtree.is_empty(), "Expected a panel");
        }
        _ => bail!("Expected an assistant layer"),
    }
    Ok(patch)
}
pub fn apply<S: Schema>(ui: &mut Interface<S>, source: &str) -> Result<()> {
    let patch = validate(source)?;
    if ui.has("assistant") && matches!(patch, Patch::Layer(..)) {
        ui.transaction(&["@drop assistant;", source])
    } else {
        ui.apply(source)
    }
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
        validate(&patch)?;
        Ok(())
    }
}
