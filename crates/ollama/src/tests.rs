use super::*;
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
};

const RESPONSE: &str = "<aside hidden></aside>";
const PROMPT: &str = "Current panel definition: none\nRequest: My next two events";

fn request(format: Option<Value>) -> ModelRequest {
    ModelRequest {
        prompt: PROMPT.into(),
        system: "HTML test".into(),
        format,
    }
}

fn exchange(
    status: &'static str,
    body: impl ToString,
    format: Option<Value>,
) -> Result<Generation> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = body.to_string();
    let expected = format.clone();
    let worker = std::thread::spawn(move || -> Result<()> {
        let (mut stream, _) = listener.accept()?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        let mut reader = BufReader::new(&stream);
        let mut size = None;
        let mut line = String::new();
        reader.read_line(&mut line)?;
        assert!(line.starts_with("POST /api/generate "));
        loop {
            line.clear();
            ensure!(reader.read_line(&mut line)? > 0, "Missing headers");
            if line.trim().is_empty() {
                break;
            }
            if let Some(s) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                size = Some(s.trim().parse()?);
            }
        }
        let mut bytes = vec![0; size.context("Missing request length")?];
        reader.read_exact(&mut bytes)?;
        let payload: Value = serde_json::from_slice(&bytes)?;
        let mut expected_payload = json!({
            "stream": false,
            "model": "test",
            "options": {"temperature": 0, "num_predict": 1024},
            "prompt": PROMPT,
            "system": "HTML test",
        });
        if let Some(format) = expected {
            expected_payload["format"] = format;
        }
        assert_eq!(payload, expected_payload);
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )?;
        Ok(())
    });
    let result = Client::loopback(port).generate("test", &request(format));
    worker.join().unwrap().expect("loopback fixture failed");
    result
}

#[test]
#[ignore = "requires local loopback socket"]
fn loopback_protocol() -> Result<()> {
    for format in [None, Some(json!({"type":"object"}))] {
        let body = json!({"response":RESPONSE,"done":true,"eval_count":11, "total_duration":42});
        let patch = exchange("200 OK", body, format)?;
        assert_eq!(patch.response, RESPONSE);
        assert_eq!(patch.stats.eval_count, Some(11));
        assert_eq!(patch.stats.total_duration, Some(42));
        assert_eq!(patch.stats.prompt_eval_count, None);
    }
    Ok(())
}

#[test]
#[ignore = "requires local loopback socket"]
fn loopback_protocol_rejects_redirects_incomplete_and_oversized_replies() {
    let valid = json!({"response":RESPONSE,"done":true});
    assert!(exchange("307 Temporary Redirect\r\nLocation: /other", valid, None).is_err());
    assert!(exchange("200 OK", "{invalid", None).is_err());
    let partial = json!({"response":RESPONSE,"done":false});
    assert!(exchange("200 OK", partial, None).is_err());
    let oversized = json!({"response":"a".repeat(65536),"done":true});
    assert!(exchange("200 OK", oversized, None).is_err());
}

#[test]
#[ignore = "requires local loopback socket"]
fn loopback_protocol_shutdown_before_connect_rejects_all_clones() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let client = Client::loopback(listener.local_addr()?.port());
    client.clone().shutdown();
    assert!(client.generate("test", &request(None)).is_err());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    Ok(())
}

#[test]
fn reject_cloud_and_empty_models_before_using_the_network() {
    for model in ["", "   ", "model:ClOuD"] {
        let error = Client::loopback(0)
            .generate(model, &request(None))
            .unwrap_err();
        assert_eq!(error.to_string(), "Use an installed local Ollama model");
    }
}
