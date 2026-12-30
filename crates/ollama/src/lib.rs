//! The desktop and the headless evaluator send identical, bounded requests.
//! Only the approved guide, previous generated source and prompt go on the wire.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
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

/// Optional server measurements. Ollama reports its durations in nanoseconds.
#[derive(Debug, Deserialize, Serialize)]
pub struct Stats {
    pub model: Option<String>,
    pub done_reason: Option<String>,
    pub prompt_eval_count: Option<u64>,
    pub eval_count: Option<u64>,
    pub load_duration: Option<u64>,
    pub prompt_eval_duration: Option<u64>,
    pub eval_duration: Option<u64>,
    pub total_duration: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct Generation {
    done: bool,
    pub response: String,
    #[serde(flatten)]
    pub stats: Stats,
}

pub fn generate(
    model: &str,
    prompt: &str,
    current: Option<&str>,
    guide: &str,
) -> Result<Generation> {
    request_at(11434, model, prompt, current.unwrap_or("none"), guide)
}

fn request_at(
    port: u16,
    model: &str,
    request: &str,
    current: &str,
    guide: &str,
) -> Result<Generation> {
    ensure!(
        !model.trim().is_empty() && !model.to_ascii_lowercase().contains("cloud"),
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
    let mut body: Generation = reply.body_mut().with_config().limit(65536).read_json()?;
    ensure!(body.done, "Incomplete Ollama reply");
    body.response = body.response.trim().to_owned();
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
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
            assert_eq!(payload["options"]["temperature"], 0);
            assert_eq!(payload["options"]["num_predict"], 1024);
            assert_eq!(
                payload["prompt"],
                "Current panel definition: none\nRequest: My next two events"
            );
            let system = payload["system"].as_str().unwrap();
            assert!(system.contains("FIS test") && system.contains("submit: filter"));
            let body =
                json!({"response":RESPONSE,"done":true,"eval_count":11, "total_duration":42})
                    .to_string();
            write!(client,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        });
        let patch = request_at(port, "test", "My next two events", "none", "FIS test")?;
        worker.join().unwrap();
        assert_eq!(patch.response, RESPONSE);
        assert_eq!(patch.stats.eval_count, Some(11));
        assert_eq!(patch.stats.total_duration, Some(42));
        assert_eq!(patch.stats.prompt_eval_count, None);
        Ok(())
    }
}
