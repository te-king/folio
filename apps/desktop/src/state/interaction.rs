//! Opt-in app channels and out-of-process adapters. A registration is
//! consumed by one launch and expires with its first native toplevel.
mod binding;
use super::*;
pub use crate::panels::{Binding, ChangeMode, Edit, Job, Proposal};
#[cfg(test)]
use folio_interaction::Snapshot;
use folio_interaction::{Reply, Request};
use std::{
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

pub use crate::plugins::Registrations;
use crate::plugins::{Connection, Endpoint};
pub struct Plugin {
    pid: u32,
    connection: Connection,
    busy: Option<u64>,
}
/// Providers named at launch and the connections to the running ones.
#[derive(Default)]
pub struct Plugins {
    pub registrations: Registrations,
    connections: BTreeMap<App, Plugin>,
}
impl Plugins {
    /// Returns a message when an optional provider did not start.
    pub fn connect(
        &mut self,
        display: &folio_wayland::Compositor,
        mut sockets: BTreeMap<usize, UnixStream>,
        outbox: &Outbox,
    ) -> Result<Option<String>> {
        let mut warning = None;
        for (index, endpoint) in self.registrations.take_endpoints() {
            let Some(pid) = display.pid(index) else {
                continue;
            };
            let app = App::Guest(folio_wayland::WindowId::first(index));
            let outbox = outbox.clone();
            let deliver = move |id, result| {
                outbox.send(Message::Plugin(app, id, result));
            };
            let connection = match endpoint {
                Endpoint::App => Connection::app(
                    sockets.remove(&index).context("Missing app channel")?,
                    deliver,
                )?,
                Endpoint::Sidecar(path) => match Connection::sidecar(&path, deliver) {
                    Ok(connection) => connection,
                    Err(error) if self.registrations.inspect != Some(index) => {
                        let message =
                            format!("Plugin for launch {} disabled. {error:#}", index + 1);
                        eprintln!("{message}");
                        warning = Some(message);
                        continue;
                    }
                    Err(error) => return Err(error),
                },
            };
            self.connections.insert(
                app,
                Plugin {
                    pid,
                    connection,
                    busy: None,
                },
            );
        }
        Ok(warning)
    }
    pub fn connected(&self, app: App) -> bool {
        self.connections.contains_key(&app)
    }
    pub fn disconnect(&mut self, app: App) {
        self.connections.remove(&app);
    }
    fn get_mut(&mut self, app: App) -> Result<&mut Plugin> {
        self.connections
            .get_mut(&app)
            .context("No provider for this window")
    }
    /// Whether this reply answers the request in flight. A failed connection
    /// is dropped.
    fn finish(&mut self, app: App, id: u64, connected: bool) -> bool {
        let Some(plugin) = self.connections.get_mut(&app) else {
            return false;
        };
        if plugin.busy != Some(id) {
            return false;
        }
        plugin.busy = None;
        if !connected {
            self.disconnect(app);
        }
        true
    }
}
impl Desktop {
    pub fn binding(&self, app: App) -> Option<&Binding> {
        self.panels.get(app)?.binding.as_ref()
    }
    /// What a panel for this app may show and change in it.
    pub fn grants(&self, app: App) -> Vec<folio_html::Grant> {
        self.binding(app).map_or_else(Vec::new, Binding::grants)
    }
    pub fn inspect(&mut self, app: App) -> Result<()> {
        let pid = self.plugins.get_mut(app)?.pid;
        self.submit(app, Job::Inspect, Request::Inspect { pid })
    }
    fn submit(&mut self, app: App, job: Job, request: Request) -> Result<()> {
        let id = self.next_request();
        let generating = matches!(
            self.dialog,
            Some(Modal {
                kind: Dialog::Ask { pending: Some(_) },
                ..
            })
        );
        let plugin = self.plugins.get_mut(app)?;
        ensure!(
            plugin.busy.is_none() && !generating,
            "Wait for the previous request"
        );
        plugin.connection.send(id, request)?;
        plugin.busy = Some(id);
        self.open_dialog(app, Dialog::Waiting(id, job));
        Ok(())
    }
    pub(super) fn prepare_change(&mut self, app: App, mode: ChangeMode) -> Result<()> {
        let layer = self.panels.get(app).context("No active panel")?;
        let (change, request) = layer
            .binding
            .as_ref()
            .context("Missing grant")?
            .prepare(layer, mode)?;
        self.submit(app, Job::Prepare(change), request)
    }
    pub(super) fn apply_change(&mut self, app: App) -> Result<()> {
        let Some(Dialog::Proposal(Proposal {
            revision,
            token,
            change,
            ..
        })) = self.take_dialog()
        else {
            bail!("Review the change first")
        };
        ensure!(
            self.binding(app)
                .is_some_and(|b| b.snapshot.revision == revision),
            "The panel has changed"
        );
        let request = match &change.mode {
            ChangeMode::Action(action) => Request::ApplyAction {
                revision,
                token,
                action: action.clone(),
            },
            _ => Request::Apply { revision, token },
        };
        self.submit(app, Job::Apply(change), request)
    }
    pub(super) fn plugin_reply(&mut self, app: App, id: u64, result: Result<Reply>) -> Result<()> {
        if !self.plugins.finish(app, id, result.is_ok()) {
            return Ok(());
        }
        // Ignore a reply that no dialog is waiting for.
        if !matches!(&self.dialog, Some(Modal { owner, kind: Dialog::Waiting(n, _) }) if *owner == app && *n == id)
        {
            return Ok(());
        }
        let Some(Dialog::Waiting(_, job)) = self.take_dialog() else {
            unreachable!()
        };
        let reply = result.context(if matches!(job, Job::Apply(_)) {
            "Lost contact during apply. Check the app before retrying"
        } else {
            "Plugin disconnected. Reopen the app to reconnect"
        })?;
        match (job, reply) {
            (_, Reply::Error { message }) => bail!("{message}"),
            (Job::Inspect, Reply::Snapshot(snapshot)) => {
                self.show_binding(app, Binding::new(snapshot, None), false)?
            }
            (
                Job::Prepare(change),
                Reply::Prepared {
                    revision,
                    token,
                    note,
                },
            ) => {
                ensure!(
                    self.binding(app)
                        .is_some_and(|b| b.snapshot.revision == revision),
                    "Selection expired"
                );
                self.open_dialog(
                    app,
                    Dialog::Proposal(Proposal {
                        revision,
                        token,
                        note,
                        change,
                    }),
                );
            }
            (Job::Apply(change), response) => {
                let old = &self.binding(app).context("Missing target")?.snapshot;
                let (snapshot, undo) = match (&change.mode, response) {
                    (
                        ChangeMode::Action(name),
                        Reply::Executed {
                            action, snapshot, ..
                        },
                    ) if name == &action => (snapshot, None),
                    (ChangeMode::Edit | ChangeMode::Undo, Reply::Snapshot(snapshot)) => {
                        ensure!(
                            old.same_target(&snapshot) && snapshot.values() == change.values,
                            "Change could not be verified. Check the app and refresh"
                        );
                        let undo = (old.reversible
                            && snapshot.reversible
                            && change.mode == ChangeMode::Edit)
                            .then(|| old.values());
                        (snapshot, undo)
                    }
                    _ => bail!("Unexpected receipt. Check the app and refresh"),
                };
                ensure!(
                    old.same_schema(&snapshot) && old.revision != snapshot.revision,
                    "Target changed. Check the app and refresh"
                );
                self.show_binding(app, Binding::new(snapshot, undo), true)?;
            }
            _ => bail!("Unexpected provider response"),
        }
        Ok(())
    }
    /// Snapshot exports have no asynchronous shell poll loop.
    pub fn inspect_for_export(&mut self, app: App) -> Result<()> {
        self.inspect(app)?;
        let deadline = Instant::now() + Duration::from_secs(9);
        while matches!(
            self.dialog,
            Some(Modal {
                kind: Dialog::Waiting(..),
                ..
            })
        ) {
            let msg = self
                .rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))?;
            self.receive(msg)?;
        }
        ensure!(self.binding(app).is_some(), "Inspection failed");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_wayland::WindowId;

    #[test]
    fn explicit_per_launch_registration_only() -> Result<()> {
        for source in ["0=app", "3=app", "app", "1=", "1=unknown"] {
            assert!(Registrations::parse(vec![source.into()], None, 2).is_err());
        }
        assert!(Registrations::parse(vec!["1=app".into(), "1=app".into()], None, 2).is_err());
        assert!(Registrations::parse(vec!["2=app".into()], Some(1), 2).is_err());
        let regs = Registrations::parse(vec!["2=app".into()], Some(2), 2)?;
        let channels = regs.channels()?;
        assert_eq!(regs.inspect, Some(1));
        assert_eq!(channels.guests.keys().copied().collect::<Vec<_>>(), vec![1]);
        Ok(())
    }

    fn setup() -> Result<(Desktop, App, UnixStream)> {
        let mut d = Desktop::new(crate::state::sample(), None, false)?;
        d.windows.launch(["One".into(), "Two".into()], false);
        let owner = App::Guest(WindowId::first(0));
        let (tx, rx) = UnixStream::pair()?;
        rx.set_read_timeout(Some(Duration::from_secs(2)))?;
        let sender = d.outbox.clone();
        d.plugins.connections.insert(
            owner,
            Plugin {
                pid: 11,
                connection: Connection::app(tx, move |id, result| {
                    let _ = sender.send(Message::Plugin(owner, id, result));
                })?,
                busy: None,
            },
        );
        Ok((d, owner, rx))
    }

    fn exchange(d: &mut Desktop, mut socket: &UnixStream, reply: Reply) -> Result<()> {
        use folio_interaction::Envelope;
        use std::io::{BufRead, BufReader, Write};
        let mut frame = String::new();
        BufReader::new(socket).read_line(&mut frame)?;
        let Envelope::<Request> { id, version, .. } = serde_json::from_str(&frame)?;
        writeln!(
            socket,
            "{}",
            serde_json::to_string(&Envelope {
                version,
                id,
                body: reply
            })?
        )?;
        let message = d.rx.recv_timeout(Duration::from_secs(2))?;
        d.receive(message)
    }

    fn snapshot() -> Result<Reply> {
        Ok(serde_json::from_str(
            r#"{"op":"snapshot","title":"Private","context":"Secret <img>","revision":"secret_id","properties":[{"type":"integer","name":"a1","label":"Cell A1","value":12345,"min":0,"max":99999,"step":1}]}"#,
        )?)
    }

    #[test]
    fn late_replies_do_not_reopen_panels_or_grant_another_window_access() -> Result<()> {
        let (mut d, owner, socket) = setup()?;
        d.inspect(owner)?;
        d.command(owner, "cancel", "")?;
        exchange(&mut d, &socket, snapshot()?)?;
        assert!(d.binding(owner).is_none());
        assert!(d.inspect(App::Guest(WindowId::first(1))).is_err());
        d.inspect(owner)?;
        let id = d.requests;
        d.guest_exited(WindowId::first(0));
        d.plugin_reply(owner, id, snapshot())?;
        assert!(d.binding(owner).is_none() && !d.plugins.connected(owner));
        Ok(())
    }

    #[test]
    fn model_can_recompose_granted_inputs_without_observing_the_snapshot_or_applying() -> Result<()>
    {
        let (mut d, owner, socket) = setup()?;
        d.inspect(owner)?;
        exchange(&mut d, &socket, snapshot()?)?;
        let source = &d.panels.get(owner).unwrap().source;
        assert!(source.contains("a1"));
        for private in ["Private", "Secret", "Cell A1", "12345", "secret_id"] {
            assert!(!source.contains(private));
        }
        assert!(crate::view::page(&d).contains("Secret &lt;img&gt;"));
        let html = "<aside aria-label='Forecast'><input data-bind='a1'><output data-calc='a1 * 2'>Double</output></aside>";
        assert!(
            d.parse_proposal(App::Guest(WindowId::first(1)), html)
                .is_err()
        );
        let request = d.wait_for_model(owner);
        d.receive(Message::Model(request, owner, Ok(html.into())))?;
        d.command(owner, "accept", "")?;
        assert_eq!(d.panels.get(owner).unwrap().values.get("a1"), Some(12345));
        assert!(d.binding(owner).is_some());
        assert!(d.plugins.connections[&owner].busy.is_none());
        assert!(d.command(owner, "confirm-change", "").is_err());
        d.panel_command(owner, "increase:a1", "")?;
        d.panel_command(owner, "preview-change", "")?;
        exchange(
            &mut d,
            &socket,
            Reply::Prepared {
                revision: "secret_id".into(),
                token: "one".into(),
                note: "Review".into(),
            },
        )?;
        d.command(owner, "confirm-change", "")?;
        d.command(owner, "cancel", "")?;
        assert!(matches!(d.open(), Some(Dialog::Waiting(_, Job::Apply(_)))));
        let Reply::Snapshot(mut unchanged) = snapshot()? else {
            unreachable!()
        };
        unchanged.revision = "next".into();
        assert!(exchange(&mut d, &socket, Reply::Snapshot(unchanged)).is_err());
        assert!(d.binding(owner).unwrap().undo.is_none());
        Ok(())
    }

    #[test]
    fn documented_proof_layout_uses_the_example_apps_grants() -> Result<()> {
        let snapshot: Snapshot =
            serde_json::from_str(include_str!("../../../../examples/interaction.json"))?;
        snapshot.validate()?;
        let grants = Binding::new(snapshot, None).grants();
        let panel = folio_html::parse(include_str!("../../../../examples/proof.html"), &grants)?
            .context("Expected a proof panel")?;
        let names: Vec<_> = panel
            .blocks
            .iter()
            .filter_map(|block| block.binding_name())
            .collect();
        assert_eq!(
            names,
            [
                "job", "paper", "duplex", "copies", "sections", "proof", "proofs"
            ]
        );
        Ok(())
    }

    #[test]
    fn generated_layout_only_exposes_granted_arguments_and_keeps_row_content_private() -> Result<()>
    {
        use folio_interaction::Value;
        let (mut d, owner, socket) = setup()?;
        d.inspect(owner)?;
        let reply = serde_json::from_str(
            r#"{
           "op":"snapshot","revision":"private-revision","title":"Private title","context":"Private context",
           "properties":[
             {"type":"boolean","name":"color","label":"Full colour","value":true},
             {"type":"text","name":"name","label":"Project","value":"Private name","max_length":32}],
           "collections":[{"name":"pages","label":"Pages","items":[{"id":"private-id","label":"<script>private page</script>"}],"selection":{"mode":"multiple","selected":[]}}],
           "actions":[{"name":"proof","label":"Proof preview","inputs":["pages"]}]
        }"#,
        )?;
        exchange(&mut d, &socket, reply)?;
        let binding = d.binding(owner).unwrap();
        let source = &d.panels.get(owner).unwrap().source;
        let instructions = folio_html::Instructions::new(&binding.grants());
        for private in ["private", "Private", "Full colour", "Proof preview"] {
            assert!(!instructions.system.contains(private));
            assert!(!source.contains(private));
        }
        let page = crate::view::page(&d);
        assert!(page.contains("&lt;script&gt;private page&lt;/script&gt;"));
        assert!(!page.contains("private-id"));
        d.panel_command(owner, "toggle:color", "")?;
        d.panel_command(owner, "pick:pages:0", "")?;
        let html = r#"<aside aria-label="Proof"><ol data-bind="pages"></ol><button data-invoke="proof"></button></aside>"#;
        assert!(
            d.parse_proposal(App::Guest(WindowId::first(1)), html)
                .is_err()
        );
        let request = d.wait_for_model(owner);
        d.receive(Message::Model(request, owner, Ok(html.into())))?;
        d.command(owner, "accept", "")?;
        assert!(d.plugins.connections[&owner].busy.is_none());
        assert!(d.panel_command(owner, "toggle:color", "").is_err());
        let b = d.binding(owner).unwrap();
        let proposed = b.proposed(d.panels.get(owner).unwrap());
        assert_eq!(proposed["color"], Value::Boolean(true));
        assert_eq!(
            proposed["pages"],
            Value::Selection(vec!["private-id".into()])
        );
        d.panel_command(owner, "invoke:proof", "")?;
        exchange(
            &mut d,
            &socket,
            Reply::Prepared {
                revision: "private-revision".into(),
                token: "single".into(),
                note: "Generate only".into(),
            },
        )?;
        let Some(Dialog::Proposal(proposal)) = d.open() else {
            panic!("Expected review")
        };
        assert_eq!(proposal.change.values.len(), 1);
        assert_eq!(proposal.change.values["pages"], proposed["pages"]);
        d.command(owner, "cancel", "")?;
        assert!(d.command(owner, "confirm-change", "").is_err());
        let request = d.wait_for_model(owner);
        d.receive(Message::Model(
            request,
            owner,
            Ok(r#"<aside aria-label="Subset"><ol data-bind="pages"></ol></aside>"#.into()),
        ))?;
        d.command(owner, "accept", "")?;
        assert!(d.panel_command(owner, "invoke:proof", "").is_err());
        Ok(())
    }

    #[test]
    fn guest_exit_during_apply_warns_before_retry() -> Result<()> {
        let (mut d, owner, socket) = setup()?;
        d.inspect(owner)?;
        exchange(&mut d, &socket, snapshot()?)?;
        d.panel_command(owner, "increase:a1", "")?;
        d.panel_command(owner, "preview-change", "")?;
        exchange(
            &mut d,
            &socket,
            Reply::Prepared {
                revision: "secret_id".into(),
                token: "one".into(),
                note: "Review".into(),
            },
        )?;
        d.command(owner, "confirm-change", "")?;
        assert!(matches!(d.open(), Some(Dialog::Waiting(_, Job::Apply(_)))));
        let mut request = String::new();
        use std::io::{BufRead, BufReader};
        BufReader::new(&socket).read_line(&mut request)?;
        assert!(request.contains("apply"));
        d.guest_exited(WindowId::first(0));
        assert!(matches!(d.open(), Some(Dialog::OutcomeUnknown)));
        assert!(crate::view::page(&d).contains("Check the app before retrying"));
        d.command(d.target(), "cancel", "")?;
        assert!(d.dialog.is_none());
        Ok(())
    }
}
