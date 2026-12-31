//! Opt-in app channels and out-of-process adapters. A registration is
//! consumed by one launch and expires with its first native toplevel.
mod binding;
mod live;
use super::*;
use binding::RevisionSource;
pub use binding::{Binding, RefreshNotice};
pub use folio_interaction::Edit;
use folio_interaction::{Connection, Reply, Request, Snapshot, Values};
use std::{
    num::NonZeroUsize,
    os::unix::net::UnixStream,
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct PluginSpec {
    launch: NonZeroUsize,
    endpoint: Endpoint,
}

impl std::str::FromStr for PluginSpec {
    type Err = anyhow::Error;

    fn from_str(entry: &str) -> Result<Self> {
        let (index, source) = entry
            .split_once('=')
            .context("Use --plugin N=app or N=./path")?;
        let launch = index.parse().context("Expected a 1-based launch number")?;
        let endpoint = match source {
            "app" => Endpoint::App,
            "" => bail!("Expected app or an explicit plugin path"),
            path => Endpoint::Sidecar(path.into()),
        };
        Ok(Self { launch, endpoint })
    }
}

#[derive(Clone)]
enum Endpoint {
    App,
    Sidecar(PathBuf),
}
#[derive(Default)]
pub struct Registrations {
    endpoints: BTreeMap<usize, Endpoint>,
    pub inspect: Option<App>,
}
impl Registrations {
    pub fn new(
        options: Vec<PluginSpec>,
        inspect: Option<NonZeroUsize>,
        count: usize,
    ) -> Result<Self> {
        let mut endpoints = BTreeMap::new();
        for PluginSpec {
            launch,
            mut endpoint,
        } in options
        {
            let index = launch.get() - 1;
            ensure!(
                index < count,
                "Plugin target must be a 1-based --embed number"
            );
            if let Endpoint::Sidecar(path) = &mut endpoint {
                ensure!(
                    path.components().count() > 1 && path.is_file(),
                    "Use an explicit path to a trusted plugin"
                );
                *path = path.canonicalize()?;
            }
            ensure!(
                endpoints.insert(index, endpoint).is_none(),
                "Duplicate plugin for launch {launch}"
            );
        }
        let inspect = inspect
            .map(|n| {
                let index = n.get() - 1;
                ensure!(
                    endpoints.contains_key(&index),
                    "--inspect needs a matching --plugin"
                );
                Ok(App::Guest(folio_wayland::WindowId::first(index)))
            })
            .transpose()?;
        Ok(Self { endpoints, inspect })
    }
    pub fn channels(&self) -> Result<Channels> {
        let mut channels = Channels::default();
        for (&index, endpoint) in &self.endpoints {
            if matches!(endpoint, Endpoint::App) {
                let (local, remote) = UnixStream::pair()?;
                channels.host.insert(index, local);
                channels.guests.insert(index, remote);
            }
        }
        Ok(channels)
    }
}
#[derive(Default)]
pub struct Channels {
    pub host: BTreeMap<usize, UnixStream>,
    pub guests: BTreeMap<usize, UnixStream>,
}
pub struct Plugin {
    pid: u32,
    connection: Connection,
    busy: Option<Flight>,
}
enum Flight {
    Foreground(u64),
    Refresh(u64),
}
#[derive(Debug, PartialEq, Eq)]
pub enum ChangeMode {
    Edit,
    Undo,
    Action(String),
}
pub struct Change {
    pub mode: ChangeMode,
    pub values: Values,
}
pub enum Job {
    Inspect,
    Prepare(Change),
    Apply(Change),
}
pub struct Proposal {
    pub revision: String,
    pub token: String,
    pub note: String,
    pub change: Change,
}
impl Desktop {
    pub fn connect_plugins(
        &mut self,
        display: &folio_wayland::Compositor,
        mut sockets: BTreeMap<usize, UnixStream>,
    ) -> Result<()> {
        for (index, endpoint) in std::mem::take(&mut self.registrations.endpoints) {
            let Some(pid) = display.pid(index) else {
                continue;
            };
            let app = App::Guest(folio_wayland::WindowId::first(index));
            let (tx, wake) = (self.tx.clone(), self.wake.clone());
            let deliver = move |id, result| {
                let _ = tx.send(Message::Plugin(app, id, result));
                wake.wake();
            };
            let connection = match endpoint {
                Endpoint::App => Connection::app(
                    sockets.remove(&index).context("Missing app channel")?,
                    deliver,
                )?,
                Endpoint::Sidecar(path) => Connection::sidecar(&path, deliver)?,
            };
            self.plugins.insert(
                app,
                Plugin {
                    pid,
                    connection,
                    busy: None,
                },
            );
        }
        Ok(())
    }
    pub fn binding(&self, app: App) -> Option<&Binding> {
        self.layer(app)?.binding.as_ref()
    }
    /// Identity of the controls on screen. Only current_inspection can
    /// authorize an operation against the worker's latest observation.
    pub(crate) fn displayed_inspection(&self, app: App) -> Option<u64> {
        self.binding(app).map(|binding| binding.issued_by)
    }

    /// Check both the UI state and the worker's latest observation. A
    /// queued notification must already prevent edits and confirmation.
    pub(super) fn current_inspection(&self, app: App) -> Result<Option<u64>> {
        let Some(binding) = self.binding(app) else {
            return Ok(None);
        };
        ensure!(
            !binding.stale
                && self
                    .plugins
                    .get(&app)
                    .is_some_and(|plugin| plugin.connection.is_current(binding.issued_by)),
            "App controls changed. Wait for refresh or inspect again"
        );
        Ok(Some(binding.issued_by))
    }

    // Even a read can revoke a provider watch. Decide what needs review
    // before changing the dialog or sending anything to the provider.
    fn inspection_change(&mut self, app: App) -> Result<PanelChange> {
        self.idle_plugin(app)?;
        self.current_inspection(app)?;
        Ok(PanelChange::Inspect(self.draft_changes(app, None)))
    }

    pub fn inspect(&mut self, app: App) -> Result<PanelOutcome> {
        let change = self.inspection_change(app)?;
        self.request_panel_change(app, change)
    }

    pub(super) fn send_inspection(&mut self, app: App) -> Result<()> {
        let pid = self
            .plugins
            .get(&app)
            .context("No provider for this window")?
            .pid;
        self.submit(app, Job::Inspect, Request::Inspect { pid })
    }
    fn idle_plugin(&mut self, app: App) -> Result<&mut Plugin> {
        let plugin = self
            .plugins
            .get_mut(&app)
            .context("No provider for this window")?;
        ensure!(
            plugin.busy.is_none() && self.pending.is_none(),
            "Wait for the previous request"
        );
        Ok(plugin)
    }
    fn submit(&mut self, app: App, job: Job, request: Request) -> Result<()> {
        self.revision += 1;
        let id = self.revision;
        let plugin = self.idle_plugin(app)?;
        plugin.connection.send(id, request)?;
        plugin.busy = Some(Flight::Foreground(id));
        self.context = app;
        self.dialog = Some(Dialog::Waiting(id, job));
        Ok(())
    }
    pub(super) fn prepare_change(&mut self, app: App, mode: ChangeMode) -> Result<()> {
        let layer = self.layer(app).context("No active panel")?;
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
        })) = self.dialog.take()
        else {
            bail!("Review the change first")
        };
        ensure!(
            self.context == app
                && self
                    .binding(app)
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
    fn complete_job(&mut self, app: App, id: u64, reply: Reply) -> Result<()> {
        if app != self.context || !matches!(self.dialog,Some(Dialog::Waiting(n,_)) if n==id) {
            return Ok(());
        }
        let Some(Dialog::Waiting(_, job)) = self.dialog.take() else {
            unreachable!()
        };
        let supersedes = matches!(job, Job::Inspect)
            || matches!(reply, Reply::Snapshot(_) | Reply::Executed { .. });
        let result = self.accept_reply(app, id, job, reply);
        // Inspection can retire the previous watch even on failure. A new
        // receipt also supersedes it, even if its readback fails verification.
        if supersedes && result.is_err() && self.binding(app).is_some() {
            self.discard(app);
        }
        result
    }
    fn accept_reply(&mut self, app: App, id: u64, job: Job, reply: Reply) -> Result<()> {
        match (job, reply) {
            (_, Reply::Error { message }) => bail!("{message}"),
            (Job::Inspect, Reply::Snapshot(snapshot)) => {
                self.show_binding(app, Binding::new(id, snapshot))?
            }
            (
                Job::Prepare(change),
                Reply::Prepared {
                    revision,
                    token,
                    note,
                },
            ) => {
                self.current_inspection(app)?;
                ensure!(
                    self.binding(app)
                        .is_some_and(|b| b.snapshot.revision == revision),
                    "Selection expired"
                );
                self.dialog = Some(Dialog::Proposal(Proposal {
                    revision,
                    token,
                    note,
                    change,
                }));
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
                self.replace_binding(app, id, snapshot, RevisionSource::Receipt(undo))?;
            }
            _ => bail!("Unexpected provider response"),
        }
        Ok(())
    }
    /// Snapshot exports have no asynchronous shell poll loop.
    pub fn inspect_for_export(&mut self, app: App) -> Result<()> {
        ensure!(
            self.inspection_change(app)?.drafts().is_empty(),
            "Replacing this panel requires interactive review"
        );
        self.send_inspection(app)?;
        let deadline = Instant::now() + Duration::from_secs(9);
        while matches!(self.dialog, Some(Dialog::Waiting(..))) {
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
    mod subscriptions;
    use super::*;
    use folio_wayland::WindowId;

    #[test]
    fn explicit_per_launch_registration_only() -> Result<()> {
        for source in ["3=app", "1=unknown", "1=./nonexistent-plugin"] {
            assert!(Registrations::new(vec![source.parse()?], None, 2).is_err());
        }
        let spec: PluginSpec = "2=app".parse()?;
        assert!(Registrations::new(vec![spec.clone(), spec.clone()], None, 2).is_err());
        assert!(Registrations::new(vec![spec.clone()], NonZeroUsize::new(1), 2).is_err());
        let regs = Registrations::new(vec![spec], NonZeroUsize::new(2), 2)?;
        let channels = regs.channels()?;
        assert_eq!(regs.inspect, Some(App::Guest(WindowId::first(1))));
        assert_eq!(channels.guests.keys().copied().collect::<Vec<_>>(), vec![1]);
        Ok(())
    }

    fn setup() -> Result<(Desktop, App, UnixStream)> {
        setup_owner(0)
    }

    fn setup_owner(index: usize) -> Result<(Desktop, App, UnixStream)> {
        let mut d = Desktop::new(Mode::Both, "2026-05-13".parse()?, Source::Demo, None, false)?;
        d.windows.launch(["One".into(), "Two".into()], false);
        let owner = App::Guest(WindowId::first(index));
        let (tx, rx) = UnixStream::pair()?;
        rx.set_read_timeout(Some(Duration::from_secs(2)))?;
        let sender = d.tx.clone();
        d.plugins.insert(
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

    fn exchange(d: &mut Desktop, mut socket: &UnixStream, reply: Reply) -> Result<Request> {
        use folio_interaction::Envelope;
        use std::io::{BufRead, BufReader, Write};
        let mut frame = String::new();
        BufReader::new(socket).read_line(&mut frame)?;
        let Envelope::<Request> { id, version, body } = serde_json::from_str(&frame)?;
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
        d.receive(message)?;
        Ok(body)
    }

    fn print_studio() -> serde_json::Result<Snapshot> {
        serde_json::from_str(include_str!("../../../../examples/interaction.json"))
    }

    fn snapshot() -> Result<Reply> {
        Ok(serde_json::from_str(
            r#"{"op":"snapshot","title":"Private","context":"Secret <img>","revision":"secret_id","controls":[{"name":"a1","label":"Cell A1","value":12345,"min":0,"max":99999,"step":1}]}"#,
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
        let id = d.revision;
        d.guest_exited(WindowId::first(0));
        d.plugin_reply(owner, id, snapshot())?;
        assert!(d.binding(owner).is_none() && !d.plugins.contains_key(&owner));
        Ok(())
    }

    #[test]
    fn model_can_recompose_granted_inputs_without_observing_the_snapshot_or_applying() -> Result<()>
    {
        let (mut d, owner, socket) = setup()?;
        d.inspect(owner)?;
        exchange(&mut d, &socket, snapshot()?)?;
        let source = &d.layer(owner).unwrap().source;
        assert!(source.contains("a1"));
        for private in ["Private", "Secret", "Cell A1", "12345", "secret_id"] {
            assert!(!source.contains(private));
        }
        assert!(crate::view::page(&d).contains("Secret &lt;img&gt;"));
        let html = "<aside aria-label='Forecast'><input data-bind='a1'><output data-calc='a1 * 2'>Double</output></aside>";
        assert!(
            d.panel_scope(App::Guest(WindowId::first(1)))
                .parse(html)
                .is_err()
        );
        d.command(owner, "ask", "")?;
        let id = d.begin_generation("Edit this panel")?.id;
        d.receive(Message::Model(id, owner, Ok(html.into())))?;
        d.command(owner, "accept", "")?;
        assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(12345));
        assert!(d.binding(owner).is_some());
        assert!(d.plugins[&owner].busy.is_none());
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
        assert!(d.request_quit().is_err());
        assert!(matches!(d.dialog, Some(Dialog::Waiting(_, Job::Apply(_)))));
        let Reply::Snapshot(mut unchanged) = snapshot()? else {
            unreachable!()
        };
        unchanged.revision = "next".into();
        assert!(exchange(&mut d, &socket, Reply::Snapshot(unchanged)).is_err());
        assert!(d.binding(owner).is_none());
        assert!(d.panel_command(owner, "restore-change", "").is_err());
        assert!(
            d.begin_generation("Restore the old input")?
                .request
                .system
                .contains("Local calculator only")
        );
        Ok(())
    }

    #[test]
    fn documented_proof_layout_uses_the_example_apps_grants() -> Result<()> {
        let snapshot = print_studio()?;
        let inspection = folio_html::Inspection::new(&snapshot)?;
        let panel = inspection
            .scope
            .parse(include_str!("../../../../examples/proof.html"))?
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
        let source = &d.layer(owner).unwrap().source;
        let instructions = d.panel_scope(owner).instructions();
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
            d.panel_scope(App::Guest(WindowId::first(1)))
                .parse(html)
                .is_err()
        );
        d.command(owner, "ask", "")?;
        let id = d.begin_generation("Edit this panel")?.id;
        d.receive(Message::Model(id, owner, Ok(html.into())))?;
        d.command(owner, "accept", "")?;
        assert!(d.plugins[&owner].busy.is_none());
        assert!(d.panel_command(owner, "toggle:color", "").is_err());
        let b = d.binding(owner).unwrap();
        let proposed = b.proposed(d.layer(owner).unwrap());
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
        let Some(Dialog::Proposal(proposal)) = &d.dialog else {
            panic!("Expected review")
        };
        assert_eq!(proposal.change.values.len(), 1);
        assert_eq!(proposal.change.values["pages"], proposed["pages"]);
        d.command(owner, "cancel", "")?;
        assert!(d.command(owner, "confirm-change", "").is_err());
        d.command(owner, "ask", "")?;
        let id = d.begin_generation("Edit this panel")?.id;
        d.receive(Message::Model(
            id,
            owner,
            Ok(r#"<aside aria-label="Subset"><ol data-bind="pages"></ol></aside>"#.into()),
        ))?;
        d.command(owner, "accept", "")?;
        assert!(d.panel_command(owner, "invoke:proof", "").is_err());
        Ok(())
    }
}
