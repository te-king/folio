//! A model and the server that runs it. Answers arrive in pieces, so that an
//! unwanted one can be abandoned: the server stops when the connection closes.
use crate::{Provider, Request};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fmt,
    io::{BufRead, BufReader, Read},
    path::Path,
    time::Duration,
};
use ureq::{
    http::{Uri, uri::Scheme},
    tls::{RootCerts, TlsConfig},
};

const OLLAMA: &str = "http://127.0.0.1:11434";
/// Of a whole reply, with the protocol around every word.
const MAX_REPLY: u64 = 4 << 20;
/// A model on a slow computer may take a while to load and read a window.
const TIMEOUT: Duration = Duration::from_secs(180);

pub struct Model {
    name: String,
    server: Server,
}
enum Server {
    Ollama {
        url: String,
    },
    /// Anything with `/chat/completions`, as first offered by OpenAI.
    Chat {
        url: String,
        /// Nothing if it is this computer.
        host: Option<String>,
        key: Option<String>,
    },
}

#[derive(Debug)]
pub struct Reply {
    pub text: String,
    pub stats: Stats,
}
/// Measurements, if the server gives any.
#[derive(Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Stats {
    pub prompt_tokens: Option<u64>,
    pub generated_tokens: Option<u64>,
}

impl Model {
    /// Without an address this is a model of Ollama on this computer.
    pub fn new(name: &str, url: Option<&str>, key_file: Option<&Path>) -> Result<Self> {
        let name = name.trim().to_owned();
        ensure!(!name.is_empty(), "The model needs a name");
        let Some(url) = url else {
            ensure!(key_file.is_none(), "A key needs the address of a server");
            // Ollama passes these on to its own servers.
            ensure!(
                !name.to_ascii_lowercase().contains("cloud"),
                "Use a model that Ollama runs on this computer"
            );
            let url = OLLAMA.into();
            return Ok(Self {
                name,
                server: Server::Ollama { url },
            });
        };
        let uri: Uri = url.parse().context("Invalid address of the model")?;
        let host = uri.host().context("The address of the model has no host")?;
        ensure!(
            uri.authority().is_some_and(|a| !a.as_str().contains('@')) && uri.query().is_none(),
            "The address of the model can only have a host, a port and a path"
        );
        let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
        ensure!(
            uri.scheme() == Some(&Scheme::HTTPS) || local && uri.scheme() == Some(&Scheme::HTTP),
            "The address of a model on another computer must start with https://"
        );
        let key = key_file
            .map(|path| -> Result<String> {
                let key = std::fs::read_to_string(path)
                    .with_context(|| format!("Reading the key in {}", path.display()))?;
                let key = key.trim();
                ensure!(
                    !key.is_empty() && key.chars().all(|c| c.is_ascii_graphic()),
                    "{} should hold the key and nothing else",
                    path.display()
                );
                Ok(key.to_owned())
            })
            .transpose()?;
        Ok(Self {
            name,
            server: Server::Chat {
                url: url.trim_end_matches('/').to_owned(),
                host: (!local).then(|| host.to_owned()),
                key,
            },
        })
    }

    /// Where requests go, or nothing if they stay on this computer.
    pub fn host(&self) -> Option<&str> {
        match &self.server {
            Server::Ollama { .. } => None,
            Server::Chat { host, .. } => host.as_deref(),
        }
    }

    pub fn generate(&self, request: &Request, stopped: &dyn Fn() -> bool) -> Result<Reply> {
        // Trust what the rest of the system trusts.
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            // Never carry the key or a window to an address that nobody chose.
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(TIMEOUT));
        let config = if self.host().is_none() {
            config.proxy(None)
        } else {
            config
        };
        let agent: ureq::Agent = config.build().into();
        let (post, body) = match &self.server {
            Server::Ollama { url } => (
                agent.post(format!("{url}/api/generate")),
                json!({
                    "model": self.name, "stream": true, "think": false,
                    "system": request.system, "prompt": request.prompt,
                    // Ollama silently drops the start of a prompt that does not
                    // fit, and its default can be too small for a window.
                    "options": {"temperature": 0, "num_predict": 1024, "num_ctx": 8192},
                }),
            ),
            Server::Chat { url, key, .. } => {
                let post = agent.post(format!("{url}/chat/completions"));
                let post = match key {
                    Some(key) => post.header("Authorization", format!("Bearer {key}")),
                    None => post,
                };
                // Servers disagree on what else a request can hold.
                let body = json!({
                    "model": self.name, "stream": true,
                    "messages": [
                        {"role": "system", "content": request.system},
                        {"role": "user", "content": request.prompt},
                    ],
                });
                (post, body)
            }
        };
        let mut reply = post
            .send_json(body)
            .with_context(|| format!("Could not reach {self}"))?;
        if !reply.status().is_success() {
            let status = reply.status();
            let body = reply.body_mut().with_config().limit(1 << 16);
            let detail = body
                .read_json::<Value>()
                .ok()
                .and_then(|body| problem(&body))
                .unwrap_or_else(|| status.to_string());
            bail!("No answer from {self}: {detail}");
        }
        self.read(reply.into_body().into_reader(), stopped)
    }

    fn read(&self, reply: impl Read, stopped: &dyn Fn() -> bool) -> Result<Reply> {
        let mut text = String::new();
        let mut stats = Stats::default();
        let mut complete = false;
        for line in BufReader::new(reply.take(MAX_REPLY)).lines() {
            let line = line.with_context(|| format!("{self} stopped in the middle"))?;
            ensure!(!stopped(), "No longer needed");
            let line = match &self.server {
                Server::Ollama { .. } => line.as_str(),
                // Other lines of an event stream say nothing about the answer.
                Server::Chat { .. } => line.strip_prefix("data:").unwrap_or_default(),
            };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if line == "[DONE]" {
                break;
            }
            let part: Value = serde_json::from_str(line)
                .with_context(|| format!("Unexpected answer from {self}"))?;
            if let Some(problem) = problem(&part) {
                bail!("No answer from {self}: {problem}");
            }
            let (piece, reason, usage) = match &self.server {
                Server::Ollama { .. } => (
                    &part["response"],
                    &part["done_reason"],
                    (&part["prompt_eval_count"], &part["eval_count"]),
                ),
                Server::Chat { .. } => (
                    &part["choices"][0]["delta"]["content"],
                    &part["choices"][0]["finish_reason"],
                    (
                        &part["usage"]["prompt_tokens"],
                        &part["usage"]["completion_tokens"],
                    ),
                ),
            };
            text.push_str(piece.as_str().unwrap_or_default());
            ensure!(
                text.len() <= 2 * folio_html::MAX_HTML && reason != "length",
                "The answer from {self} is too long"
            );
            complete |= part["done"] == true || reason.is_string();
            stats.prompt_tokens = usage.0.as_u64().or(stats.prompt_tokens);
            stats.generated_tokens = usage.1.as_u64().or(stats.generated_tokens);
        }
        ensure!(complete, "{self} stopped in the middle");
        Ok(Reply {
            text: text.trim().to_owned(),
            stats,
        })
    }
}
/// The name, and the host if it is another computer. Never the key.
impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)?;
        match self.host() {
            Some(host) => write!(f, " at {host}"),
            None => Ok(()),
        }
    }
}
impl Provider for Model {
    fn answer(&self, request: &Request, stopped: &dyn Fn() -> bool) -> Result<String> {
        Ok(self.generate(request, stopped)?.text)
    }
}

/// The message of `{"error": "…"}` or `{"error": {"message": "…"}}`.
fn problem(reply: &Value) -> Option<String> {
    let error = reply.get("error").filter(|e| !e.is_null())?;
    let message = error.as_str().or_else(|| error["message"].as_str());
    let message = message.unwrap_or("unknown error");
    Some(
        message
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, net::TcpListener, sync::mpsc, thread};

    const NEVER: &dyn Fn() -> bool = &|| false;

    fn request() -> Request {
        Request {
            system: "Rules".into(),
            prompt: "My next two events".into(),
        }
    }
    /// Answer one request, and return its head and body.
    fn serve(status: &str, reply: String) -> (u16, thread::JoinHandle<(String, Value)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let head = format!("HTTP/1.1 {status}\r\nConnection: close\r\n\r\n");
        let server = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let received = receive(&client);
            write!(client, "{head}{reply}").unwrap();
            received
        });
        (port, server)
    }
    fn receive(client: &std::net::TcpStream) -> (String, Value) {
        let mut reader = BufReader::new(client);
        let (mut head, mut size) = (String::new(), 0);
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            let line = line.to_ascii_lowercase();
            if let Some(n) = line.strip_prefix("content-length:") {
                size = n.trim().parse().unwrap();
            }
            head.push_str(&line);
        }
        let mut body = vec![0; size];
        reader.read_exact(&mut body).unwrap();
        (head, serde_json::from_slice(&body).unwrap())
    }
    fn ollama(port: u16) -> Model {
        let mut model = Model::new("small", None, None).unwrap();
        model.server = Server::Ollama {
            url: format!("http://127.0.0.1:{port}"),
        };
        model
    }
    fn chat(port: u16, key: Option<&Path>) -> Model {
        let url = format!("http://127.0.0.1:{port}/v1/");
        Model::new("small", Some(&url), key).unwrap()
    }
    fn read(model: &Model, reply: &str) -> Result<Reply> {
        model.read(reply.as_bytes(), NEVER)
    }

    #[test]
    fn only_chosen_places_get_requests() {
        let new = |url| Model::new("small", url, None);
        assert_eq!(new(None).unwrap().host(), None);
        for url in [
            "http://localhost:8080/v1",
            "http://[::1]:80",
            "https://127.0.0.1",
        ] {
            assert_eq!(new(Some(url)).unwrap().host(), None, "{url}");
        }
        let far = new(Some("https://models.example.com/v1")).unwrap();
        assert_eq!(far.host(), Some("models.example.com"));
        assert_eq!(far.to_string(), "small at models.example.com");
        for url in [
            "http://models.example.com/v1",
            "http://localhost.example.com",
            "https://me:secret@models.example.com",
            "https://models.example.com/v1?key=secret",
            "models.example.com",
            "/v1",
            "ftp://localhost",
        ] {
            assert!(new(Some(url)).is_err(), "{url}");
        }
        assert!(Model::new("big:120b-cloud", None, None).is_err());
        assert!(Model::new(" ", None, None).is_err());
    }

    #[test]
    fn incomplete_and_failed_answers_are_errors() {
        let (ollama, chat) = (ollama(1), chat(1, None));
        let end = "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n";
        let word = "data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}\n\n";
        let usage =
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":7,\"completion_tokens\":2}}\n\n";
        let reply = read(
            &chat,
            &format!(": hello\n\n{word}{word}{end}{usage}data: [DONE]\n\n"),
        );
        let reply = reply.unwrap();
        assert_eq!(reply.text, "HiHi");
        assert_eq!(reply.stats.prompt_tokens, Some(7));
        assert_eq!(reply.stats.generated_tokens, Some(2));
        for (model, reply, reason) in [
            (&chat, word.to_owned(), "middle"),
            (&chat, format!("{word}data: [DONE]\n"), "middle"),
            (
                &chat,
                format!("{word}{}", end.replace("stop", "length")),
                "too long",
            ),
            (&chat, word.repeat(5000), "too long"),
            (
                &chat,
                "data: {\"error\":{\"message\":\"Busy\"}}\n".into(),
                "Busy",
            ),
            (&chat, "data: nonsense\n".into(), "Unexpected"),
            (
                &ollama,
                "{\"response\":\"Hi\",\"done\":false}\n".into(),
                "middle",
            ),
            (
                &ollama,
                "{\"error\":\"Out of memory\"}\n".into(),
                "Out of memory",
            ),
        ] {
            let error = format!("{:#}", read(model, &reply).unwrap_err());
            assert!(error.contains(reason), "{error}");
        }
    }

    #[test]
    #[ignore = "requires local loopback socket"]
    fn loopback_protocol_of_ollama() -> Result<()> {
        let reply = ["Hel", "lo "].map(|s| format!("{}\n", json!({"response": s, "done": false})));
        let end = json!({"response": "", "done": true, "done_reason": "stop", "eval_count": 11});
        let (port, server) = serve("200 OK", format!("{}{end}\n", reply.concat()));
        let reply = ollama(port).generate(&request(), NEVER)?;
        assert_eq!(reply.text, "Hello");
        assert_eq!(reply.stats.generated_tokens, Some(11));
        assert_eq!(reply.stats.prompt_tokens, None);
        let (head, body) = server.join().unwrap();
        assert!(head.starts_with("post /api/generate "));
        assert_eq!(body["model"], "small");
        assert_eq!(body["system"], "Rules");
        assert_eq!(body["prompt"], "My next two events");

        let missing = json!({"error": "model not found"}).to_string();
        let (port, _server) = serve("404 Not Found", missing);
        let error = ollama(port).generate(&request(), NEVER).unwrap_err();
        assert!(error.to_string().contains("model not found"), "{error}");
        Ok(())
    }

    #[test]
    #[ignore = "requires local loopback socket"]
    fn loopback_protocol_of_other_servers() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("folio-key-{}", std::process::id()));
        std::fs::write(&dir, "secret-key\n")?;
        let part = json!({"choices": [{"delta": {"content": "Hi"}, "finish_reason": "stop"}]});
        let (port, server) = serve("200 OK", format!("data: {part}\n\ndata: [DONE]\n\n"));
        let model = chat(port, Some(&dir));
        std::fs::remove_file(&dir)?;
        assert_eq!(model.generate(&request(), NEVER)?.text, "Hi");
        let (head, body) = server.join().unwrap();
        assert!(head.starts_with("post /v1/chat/completions "));
        assert!(head.contains("authorization: bearer secret-key"));
        assert_eq!(body["messages"][0]["content"], "Rules");
        assert_eq!(body["messages"][1]["content"], "My next two events");

        // A redirect could take the key elsewhere.
        let (port, server) = serve("302 Found\r\nLocation: http://127.0.0.1:1/", String::new());
        assert!(chat(port, None).generate(&request(), NEVER).is_err());
        server.join().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires local loopback socket"]
    fn loopback_protocol_ends_when_the_answer_is_not_wanted() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let (closed, wait) = mpsc::channel();
        thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            receive(&client);
            let _ = write!(client, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            while writeln!(client, "{}", json!({"response": " ", "done": false})).is_ok() {
                thread::sleep(Duration::from_millis(5));
            }
            closed.send(()).unwrap();
        });
        let calls = std::cell::Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 3
        };
        assert!(ollama(port).generate(&request(), &stop).is_err());
        wait.recv_timeout(Duration::from_secs(5))?;
        Ok(())
    }
}
