//! Script the loopback model at the HTTP boundary for both state and UI tests.
use super::{Desktop, generation};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::Duration,
};

pub(crate) const TIMEOUT: Duration = Duration::from_secs(3);

pub(crate) struct Server(mpsc::Receiver<TcpStream>);

impl Server {
    pub(crate) fn start(desktop: &mut Desktop, requests: usize) -> Result<Self> {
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

    pub(crate) fn request(&self) -> Result<(TcpStream, Value)> {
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

pub(crate) fn closed(mut stream: TcpStream) -> Result<()> {
    match stream.read(&mut [0]) {
        Ok(0) => Ok(()),
        Err(e) if e.kind() == ErrorKind::ConnectionReset => Ok(()),
        result => bail!("The canceled request was still connected: {result:?}"),
    }
}

pub(crate) fn respond(mut stream: TcpStream, html: &str) -> Result<()> {
    let body = json!({"done":true,"response":html}).to_string();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{body}",
        body.len()
    )?;
    Ok(())
}
