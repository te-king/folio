//! Press, write or set something in a program's window, and print what came
//! of it. `act PID TITLE press|write|set LABEL [VALUE]`
use anyhow::{Context, Result, bail};
use folio_context::{Change, Seen, Target, Watch};
use std::{sync::mpsc, time::Duration};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [pid, title, action, label, value @ ..] = &*args else {
        bail!("act PID TITLE press|write|set LABEL [VALUE]")
    };
    let value = value.first().cloned().unwrap_or_default();
    let change = match action.as_str() {
        "press" => Change::Press,
        "write" => Change::Write(value),
        "set" => Change::Set(value.parse()?),
        _ => bail!("Unknown action"),
    };
    let target = Target {
        pid: pid.parse()?,
        title: title.clone(),
    };
    let (tx, seen) = mpsc::channel();
    let watch = Watch::start(target, move |seen| {
        let _ = tx.send(seen);
    })?;
    let find = |seen| match seen {
        Seen::Window(window) => window
            .elements
            .iter()
            .find(|e| e.ability().is_some() && e.label == *label)
            .cloned(),
        _ => None,
    };
    let element = loop {
        let seen = seen.recv_timeout(Duration::from_secs(8));
        if let Some(element) = find(seen.context("There is no such element")?) {
            break element;
        }
    };
    println!("{element:?}");
    let (tx, done) = mpsc::channel();
    watch.act(element, change, move |result| {
        let _ = tx.send(result);
    });
    println!("{:?}", done.recv()?);
    while let Ok(seen) = seen.recv_timeout(Duration::from_secs(1)) {
        if let Some(element) = find(seen) {
            println!("{element:?}");
        }
    }
    Ok(())
}
