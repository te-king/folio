//! Hold the server response until a desktop action retires the request.
//! Wait for observable socket events rather than guessing worker timings.
use super::*;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, ErrorKind, Read},
    net::{TcpListener, TcpStream},
};

const TIMEOUT: Duration = Duration::from_secs(3);

struct Server(mpsc::Receiver<TcpStream>);

impl Server {
    fn start(desktop: &mut Desktop, requests: usize) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        desktop.model = Some(generation::Worker::on_port(
            "local-test".into(),
            listener.local_addr()?.port(),
        )?);
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            for stream in listener.incoming().take(requests) {
                if tx.send(stream.unwrap()).is_err() {
                    break;
                }
            }
        });
        Ok(Self(rx))
    }

    fn request(&self) -> Result<(TcpStream, Value)> {
        let stream = self.0.recv_timeout(TIMEOUT)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        loop {
            line.clear();
            ensure!(reader.read_line(&mut line)? != 0, "Missing request body");
            if line.trim().is_empty() {
                break;
            }
        }
        let payload = serde_json::Deserializer::from_reader(reader)
            .into_iter::<Value>()
            .next()
            .context("Missing request")??;
        assert_eq!(payload["model"], "local-test");
        Ok((stream, payload))
    }
}

fn closed(mut stream: TcpStream) -> Result<()> {
    match stream.read(&mut [0]) {
        Ok(0) => Ok(()),
        Err(e) if e.kind() == ErrorKind::ConnectionReset => Ok(()),
        result => bail!("The canceled request was still connected: {result:?}"),
    }
}

fn respond(mut stream: TcpStream, html: &str) -> Result<()> {
    let body = json!({"done":true,"response":html}).to_string();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{body}",
        body.len()
    )?;
    Ok(())
}

fn ask(d: &mut Desktop, owner: App) -> Result<()> {
    d.command(owner, "ask", "")?;
    d.command(owner, "generate", "Show just the input")?;
    assert!(d.generating());
    Ok(())
}

#[test]
#[ignore = "requires a local loopback listener"]
fn interaction_model_revision_interrupts_http_and_retry_uses_fresh_values() -> Result<()> {
    let (mut d, owner, plugin) = inspected()?;
    let server = Server::start(&mut d, 2)?;
    ask(&mut d, owner)?;
    let (old, before) = server.request()?;
    notify(&mut d, &plugin, "first")?;
    closed(old)?;
    assert!(!d.generating());
    exchange(&mut d, &plugin, live("second", 29123)?)?;
    ask(&mut d, owner)?;
    let (retry, after) = server.request()?;
    assert_eq!(before, after);
    assert!(!after.to_string().contains("29123"));
    respond(retry, COMPACT)?;
    next(&mut d)?;
    assert!(matches!(d.dialog, Some(Dialog::Review(_))));
    d.command(owner, "accept", "")?;
    let layer = d.layer(owner).unwrap();
    assert_eq!(layer.source, COMPACT);
    assert_eq!(layer.values.get("a1"), Some(29123));
    Ok(())
}

#[test]
#[ignore = "requires a local loopback listener"]
fn interaction_model_cancel_during_body_allows_immediate_retry() -> Result<()> {
    let (mut d, owner, _plugin) = inspected()?;
    let server = Server::start(&mut d, 2)?;
    ask(&mut d, owner)?;
    let (mut old, _) = server.request()?;
    old.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 1000\r\n\r\n{\"response\":\"")?;
    d.command(owner, "cancel", "")?;
    ask(&mut d, owner)?;
    closed(old)?;
    let (retry, _) = server.request()?;
    respond(retry, COMPACT)?;
    next(&mut d)?;
    assert!(matches!(d.dialog, Some(Dialog::Review(_))));
    assert!(!d.poll() && d.error.is_none());
    Ok(())
}

#[test]
#[ignore = "requires a local loopback listener"]
fn interaction_model_disconnect_preset_window_and_desktop_exit_close_http() -> Result<()> {
    enum End {
        Disconnect,
        Preset,
        Exit,
        Shutdown,
    }
    for end in [End::Disconnect, End::Preset, End::Exit, End::Shutdown] {
        let (mut d, owner, plugin) = inspected()?;
        let server = Server::start(&mut d, 1)?;
        ask(&mut d, owner)?;
        let (stream, _) = server.request()?;
        match end {
            End::Disconnect => {
                drop(plugin);
                assert!(next(&mut d).is_err());
                assert!(d.binding(owner).is_none());
            }
            End::Preset => {
                d.command(owner, "print-estimate", "")?;
                assert_eq!(d.layer(owner).unwrap().source, PRINT);
            }
            End::Exit => d.guest_exited(WindowId::first(0)),
            End::Shutdown => drop(d),
        }
        closed(stream)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a local loopback listener"]
fn interaction_model_queued_answer_does_not_consume_the_retry() -> Result<()> {
    let (mut d, _, _plugin) = inspected()?;
    let server = Server::start(&mut d, 2)?;
    ask(&mut d, App::Calendar)?;
    let (first, _) = server.request()?;
    respond(first, "<aside hidden></aside>")?;
    let old = d.rx.recv_timeout(TIMEOUT)?;
    d.command(App::Calendar, "cancel", "")?;
    ask(&mut d, App::Calendar)?;
    let (retry, _) = server.request()?;
    assert!(!d.receive(old)?);
    assert!(d.generating());
    respond(retry, AGENDA)?;
    next(&mut d)?;
    assert!(matches!(d.dialog, Some(Dialog::Review(_))));
    d.command(App::Calendar, "accept", "")?;
    assert_eq!(d.layer(App::Calendar).unwrap().source, AGENDA.trim());
    Ok(())
}

#[test]
#[ignore = "requires a local loopback listener"]
fn interaction_model_repeated_cancellation_never_delivers_a_stale_error() -> Result<()> {
    let (mut d, owner, _plugin) = inspected()?;
    let server = Server::start(&mut d, 9)?;
    for _ in 0..8 {
        ask(&mut d, owner)?;
        let (old, _) = server.request()?;
        d.command(owner, "cancel", "")?;
        closed(old)?;
    }
    ask(&mut d, owner)?;
    let (retry, _) = server.request()?;
    respond(retry, COMPACT)?;
    next(&mut d)?;
    assert!(matches!(d.dialog, Some(Dialog::Review(_))));
    assert!(!d.poll() && d.error.is_none());
    Ok(())
}
