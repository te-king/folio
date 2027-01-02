//! Print what Folio would see of a program: `look PID [TITLE]`.
use folio_context::{Seen, Target, Watch};
use std::sync::mpsc;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let pid = args.next().unwrap_or_default().parse()?;
    let title = args.next().unwrap_or_default();
    let (tx, rx) = mpsc::channel();
    let start = std::time::Instant::now();
    let _watch = Watch::start(Target { pid, title }, move |seen| {
        let _ = tx.send(seen);
    })?;
    for seen in rx {
        println!("--- {} ms", start.elapsed().as_millis());
        let Seen::Window(window) = seen else {
            println!("{seen:?}");
            continue;
        };
        print!("{}", window.describe(usize::MAX));
    }
    Ok(())
}
