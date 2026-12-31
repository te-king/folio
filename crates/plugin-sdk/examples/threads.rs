//! Inspect one Linux process. There are no editable properties or actions.
use folio_plugin_sdk::{
    protocol::{Reply, Request, Snapshot},
    serve,
};

fn main() -> anyhow::Result<()> {
    let mut target = None;
    let mut revision = 0u64;
    serve(move |request| {
        let unavailable = || Reply::Error {
            message: "No readable thread count for this launch".into(),
        };
        let Request::Inspect { pid } = request else {
            return unavailable();
        };
        if *pid == 0 || target.is_some_and(|id| id != *pid) {
            return unavailable();
        }
        target = Some(*pid);
        let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) else {
            return unavailable();
        };
        let Some(count) = status
            .lines()
            .find_map(|s| s.strip_prefix("Threads:")?.trim().parse::<u32>().ok())
        else {
            return unavailable();
        };
        revision += 1;
        Reply::Snapshot(Snapshot {
            title: "Process".into(),
            context: "Linux threads".into(),
            facts: vec![format!("Threads: {count}")],
            revision: revision.to_string(),
            properties: vec![],
            collections: vec![],
            actions: vec![],
            metrics: vec![],
            reversible: false,
        })
    })
}
