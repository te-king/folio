//! Bounded, versioned sidecar framing. Providers own identity, permissions,
//! validation of edits, single-use tokens and verification of side effects.
use anyhow::{Result, ensure};
pub use folio_interaction as protocol;
use protocol::{Envelope, MAX_FRAME, Reply, Request, VERSION};
use std::io::{self, BufRead, Read, Write};

pub fn serve(handle: impl FnMut(&Request) -> Reply) -> Result<()> {
    run(io::stdin().lock(), io::stdout().lock(), handle)
}

fn run(
    mut input: impl BufRead,
    mut output: impl Write,
    mut handle: impl FnMut(&Request) -> Reply,
) -> Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if input
            .by_ref()
            .take((MAX_FRAME + 1) as u64)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok(());
        }
        ensure!(
            line.len() <= MAX_FRAME && line.ends_with(b"\n"),
            "Invalid request frame"
        );
        let request: Envelope<Request> = serde_json::from_slice(&line)?;
        ensure!(request.version == VERSION, "Unsupported protocol");
        let body = handle(&request.body);
        body.validate(&request.body)?;
        let mut reply = serde_json::to_vec(&Envelope {
            version: VERSION,
            id: request.id,
            body,
        })?;
        reply.push(b'\n');
        ensure!(reply.len() <= MAX_FRAME, "Oversized reply");
        output.write_all(&reply)?;
        output.flush()?;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn echoes_request_id_and_rejects_invalid_frames() -> Result<()> {
        let input = b"{\"version\":1,\"id\":9,\"body\":{\"op\":\"inspect\",\"pid\":1}}\n";
        let mut out = vec![];
        run(&input[..], &mut out, |_| Reply::Error {
            message: "Unavailable".into(),
        })?;
        assert_eq!(serde_json::from_slice::<Envelope<Reply>>(&out)?.id, 9);
        for bad in [
            &input[..input.len() - 1],
            &vec![b'x'; MAX_FRAME + 1],
            b"{}\n",
        ] {
            assert!(
                run(bad, io::sink(), |_| panic!(
                    "invalid request reached provider"
                ))
                .is_err()
            );
        }
        Ok(())
    }
}
