//! Optional, explicit loopback Ollama adapter. The model supplies view
//! definitions only. No event data, files or shell commands cross this API.
use crate::sheet::Interface;
use anyhow::{Context, Result, bail, ensure};
use folio_fis::{Patch, Rule, parse};
use serde_json::{Value, json};
use std::time::Duration;

const GUIDE: &str = r#"Return only a single complete FIS interface definition, no markdown.
Build a replacement panel for the user's requested view. Return the full layer each time.
For free time the only supported feed is $gaps (open two-hour blocks).
@layer assistant {
  #grid { highlight: $gaps; }
  @create panel#info in #workspace { title: "Focus time"; }
  @create metric#count in #info { label: "Open blocks"; value: count($gaps); }
  @create list#items in #info { items: $gaps; limit: 5; }
}
For scheduled events the feed is $visibleEvents. Do not highlight.
@layer assistant {
  @create panel#info in #workspace { title: "Agenda"; }
  @create metric#count in #info { label: "Events"; value: count($visibleEvents); }
  @create list#items in #info { items: $visibleEvents; limit: 5; }
}
Use the exact IDs and grammar. You can change the title, label or limit (1 through 10).
Omit the metric for a list only or omit the list for a count only.
To close your panel return @drop assistant;
You cannot modify events or access their details. For unsupported requests return UNSUPPORTED."#;
pub fn generate(model: &str, request: &str, current: &str) -> Result<String> {
    request_at(11434, model, request, current)
}
fn request_at(port: u16, model: &str, request: &str, current: &str) -> Result<String> {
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
        .send_json(json!({"model":model,"stream":false,"system":GUIDE,
        "prompt":format!("Current panel definition: {current}\nRequest: {request}"),
        "options":{"temperature":0,"num_predict":512}}))
        .context("Local Ollama request failed. Check the server and installed model")?;
    let body: Value = reply.body_mut().with_config().limit(65536).read_json()?;
    ensure!(body["done"] == true, "Incomplete Ollama reply");
    Ok(body["response"]
        .as_str()
        .context("Missing FIS response")?
        .trim()
        .into())
}

pub fn validate(source: &str) -> Result<()> {
    ensure!(
        source != "UNSUPPORTED",
        "That request needs a component outside this demo"
    );
    match parse(source)? {
        Patch::Drop(name) if name == "assistant" => Ok(()),
        Patch::Layer(name, ops) if name == "assistant" => {
            let mut root = false;
            for op in ops {
                match op {
                    Rule::Set(id, props)
                        if id == "grid" && props.len() == 1 && props.contains_key("highlight") => {}
                    Rule::Create {
                        kind,
                        id,
                        parent: Some(p),
                        ..
                    } if kind == "panel" && p == "workspace" && id == "info" => root = true,
                    Rule::Create {
                        kind,
                        id,
                        parent: Some(p),
                        ..
                    } if p == "info"
                        && ((kind == "metric" && id == "count")
                            || (kind == "list" && id == "items")) => {}
                    _ => bail!("Model output outside the panel scope"),
                }
            }
            ensure!(root, "Expected a panel");
            Ok(())
        }
        _ => bail!("Expected an assistant layer"),
    }
}
pub fn apply(ui: &mut Interface, source: &str) -> Result<()> {
    validate(source)?;
    if ui.has("assistant") && source.starts_with("@layer") {
        ui.transaction(&["@drop assistant;", source])
    } else {
        ui.apply(source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::BASE;
    const RESPONSE: &str = r#"@layer assistant {
        @create panel#info in #workspace {title: "Today";}
        @create list#items in #info {items: $visibleEvents; limit: 2;}
    }"#;
    #[test]
    fn assistant_has_its_own_scope() {
        let mut ui = Interface::new(BASE).unwrap();
        apply(&mut ui, RESPONSE).unwrap();
        for bad in [
            "@drop base;",
            "@drop agenda;",
            "@layer assistant { @remove #info; }",
            "@layer assistant { #bar { actions: [search]; } }",
            &RESPONSE.replace("visibleEvents", "unknown"),
        ] {
            assert!(apply(&mut ui, bad).is_err());
            assert_eq!(ui.layers(), "base → assistant");
        }
        apply(&mut ui, &RESPONSE.replace("Today", "New title")).unwrap();
        assert_eq!(ui.layout.panel.as_ref().unwrap().title, "New title");
        apply(&mut ui, "@drop assistant;").unwrap();
        assert!(ui.layout.panel.is_none());
    }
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
            let body = json!({"response":RESPONSE,"done":true}).to_string();
            write!(client,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        });
        let patch = request_at(port, "test", "My next two events", "none")?;
        worker.join().unwrap();
        let mut ui = Interface::new(BASE)?;
        apply(&mut ui, &patch)?;
        assert_eq!(ui.layers(), "base → assistant");
        Ok(())
    }
}
