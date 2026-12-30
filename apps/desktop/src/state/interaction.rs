//! Opt-in app channels and out-of-process adapters. A registration is
//! consumed by one launch and expires with its first native toplevel.
use super::*;
use folio_interaction::{Connection, Reply, Request, Snapshot, Values};
use std::{
    os::unix::net::UnixStream,
    path::PathBuf,
    time::{Duration, Instant},
};

pub enum Endpoint {
    App,
    Sidecar(PathBuf),
}
#[derive(Default)]
pub struct Registrations {
    endpoints: BTreeMap<usize, Endpoint>,
    pub inspect: Option<App>,
}
impl Registrations {
    pub fn parse(options: Vec<String>, inspect: Option<usize>, count: usize) -> Result<Self> {
        let mut endpoints = BTreeMap::new();
        for entry in options {
            let (index, source) = entry
                .split_once('=')
                .context("Use --plugin N=app or N=./path")?;
            let number: usize = index.parse()?;
            ensure!(
                (1..=count).contains(&number),
                "Plugin target must be a 1-based --embed number"
            );
            let endpoint = if source == "app" {
                Endpoint::App
            } else {
                let path = PathBuf::from(source);
                ensure!(
                    path.components().count() > 1 && path.is_file(),
                    "Use an explicit path to a trusted plugin"
                );
                Endpoint::Sidecar(path.canonicalize()?)
            };
            ensure!(
                endpoints.insert(number - 1, endpoint).is_none(),
                "Duplicate plugin for launch {number}"
            );
        }
        let inspect = inspect
            .map(|n| {
                ensure!(
                    n > 0 && endpoints.contains_key(&(n - 1)),
                    "--inspect needs a matching --plugin"
                );
                Ok(App::Guest(folio_wayland::WindowId::first(n - 1)))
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
    busy: Option<u64>,
}
pub struct Binding {
    pub snapshot: Snapshot,
    pub undo: Option<Values>,
}
impl Binding {
    fn numbers(&self) -> Vec<folio_html::Number> {
        self.snapshot
            .controls
            .iter()
            .map(|c| folio_html::Number {
                name: c.name.clone(),
                label: c.label.clone(),
                min: c.min,
                max: c.max,
                step: c.step,
                initial: c.value,
            })
            .collect()
    }
    pub fn proposed(&self, layer: &Layer) -> Values {
        self.snapshot
            .controls
            .iter()
            .map(|c| (c.name.clone(), layer.values.get(&c.name).unwrap_or(c.value)))
            .collect()
    }
}
pub enum Job {
    Inspect,
    Prepare { values: Values, restoring: bool },
    Apply { values: Values, restoring: bool },
}
pub struct Proposal {
    pub revision: String,
    pub token: String,
    pub note: String,
    pub values: Values,
    pub restoring: bool,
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
    pub fn inspect(&mut self, app: App) -> Result<()> {
        let pid = self
            .plugins
            .get(&app)
            .context("No provider for this window")?
            .pid;
        self.submit(app, Job::Inspect, Request::Inspect { pid })
    }
    fn submit(&mut self, app: App, job: Job, request: Request) -> Result<()> {
        let plugin = self
            .plugins
            .get_mut(&app)
            .context("No provider for this window")?;
        ensure!(
            plugin.busy.is_none() && self.pending.is_none(),
            "Wait for the previous request"
        );
        self.revision += 1;
        let id = self.revision;
        plugin.connection.send(id, request)?;
        plugin.busy = Some(id);
        self.context = app;
        self.dialog = Some(Dialog::Waiting(id, job));
        Ok(())
    }
    pub(super) fn prepare_change(&mut self, app: App, restoring: bool) -> Result<()> {
        let layer = self.layer(app).context("No active panel")?;
        let binding = layer.binding.as_ref().context("No bound controls")?;
        let values = if restoring {
            binding.undo.clone().context("No undo available")?
        } else {
            binding.proposed(layer)
        };
        let request = binding.snapshot.prepare(&values)?;
        self.submit(app, Job::Prepare { values, restoring }, request)
    }
    pub(super) fn apply_change(&mut self, app: App) -> Result<()> {
        let Some(Dialog::Proposal(p)) = self.dialog.take() else {
            bail!("Review the change first")
        };
        ensure!(
            self.binding(app)
                .is_some_and(|b| b.snapshot.revision == p.revision),
            "The panel has changed"
        );
        self.submit(
            app,
            Job::Apply {
                values: p.values,
                restoring: p.restoring,
            },
            Request::Apply {
                revision: p.revision,
                token: p.token,
            },
        )
    }
    pub(super) fn plugin_reply(&mut self, app: App, id: u64, result: Result<Reply>) -> Result<()> {
        let Some(plugin) = self.plugins.get_mut(&app) else {
            return Ok(());
        };
        if plugin.busy != Some(id) {
            return Ok(());
        }
        plugin.busy = None;
        if result.is_err() {
            self.plugins.remove(&app);
        }
        if app != self.context || !matches!(self.dialog,Some(Dialog::Waiting(n,_)) if n==id) {
            return Ok(());
        }
        let Some(Dialog::Waiting(_, job)) = self.dialog.take() else {
            unreachable!()
        };
        let reply = result.context(if matches!(job, Job::Apply { .. }) {
            "Lost contact during apply. Check the app before retrying"
        } else {
            "Plugin disconnected. Reopen the app to reconnect"
        })?;
        match (job, reply) {
            (_, Reply::Error { message }) => bail!("{message}"),
            (Job::Inspect, Reply::Snapshot(snapshot)) => self.show_binding(
                app,
                Binding {
                    snapshot,
                    undo: None,
                },
                false,
            )?,
            (
                Job::Prepare { values, restoring },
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
                self.dialog = Some(Dialog::Proposal(Proposal {
                    revision,
                    token,
                    note,
                    values,
                    restoring,
                }));
            }
            (Job::Apply { values, restoring }, Reply::Snapshot(snapshot)) => {
                let old = &self.binding(app).context("Missing target")?.snapshot;
                ensure!(
                    old.same_target(&snapshot) && values == snapshot.values(),
                    "Change could not be verified. Check the app and refresh"
                );
                let undo =
                    (old.reversible && snapshot.reversible && !restoring).then(|| old.values());
                self.show_binding(app, Binding { snapshot, undo }, true)?;
            }
            _ => bail!("Unexpected provider response"),
        }
        Ok(())
    }
    fn show_binding(&mut self, app: App, binding: Binding, reuse: bool) -> Result<()> {
        // Only validated identifiers appear in model-facing source. Selection
        // descriptions, values, labels and review tokens remain local.
        let mut default = String::from("<aside aria-label=\"App controls\">");
        if binding.snapshot.controls.is_empty() {
            default.push_str("<p>Read-only view</p>");
        }
        for c in &binding.snapshot.controls {
            default.push_str(&format!("<input data-bind=\"{}\">", c.name));
        }
        default.push_str("</aside>");
        let source = if reuse {
            self.layer(app).context("Missing panel")?.source.clone()
        } else {
            default.clone()
        };
        let mut panel =
            folio_html::parse_bound(&source, &binding.numbers())?.context("Missing panel")?;
        if source == default {
            panel.title.clone_from(&binding.snapshot.title);
            for m in &binding.snapshot.metrics {
                panel.add_local_metric(&m.expression, m.label.clone())?;
            }
        }
        self.publish(app, source, Some(panel));
        let layer = self.layers.get_mut(&app).unwrap();
        layer.values = folio_html::Values::new(&layer.panel, None);
        layer.binding = Some(binding);
        self.context = app;
        self.windows.activate(self.panel_target(app));
        Ok(())
    }
    pub(super) fn parse_proposal(&self, app: App, html: &str) -> Result<Option<Panel>> {
        if let Some(binding) = self.binding(app) {
            folio_html::parse_bound(html, &binding.numbers())
        } else {
            folio_html::parse(app.capabilities(), html)
        }
    }
    pub(super) fn accept_proposal(&mut self, app: App, src: String, panel: Option<Panel>) {
        let binding = self.layers.get_mut(&app).and_then(|l| l.binding.take());
        self.publish(app, src, panel);
        if let Some(layer) = self.layers.get_mut(&app) {
            layer.binding = binding.filter(|b| {
                b.snapshot
                    .controls
                    .iter()
                    .any(|c| layer.values.get(&c.name).is_some())
            });
        }
    }
    /// Snapshot exports have no asynchronous shell poll loop.
    pub fn inspect_for_export(&mut self, app: App) -> Result<()> {
        self.inspect(app)?;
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
        assert_eq!(regs.inspect, Some(App::Guest(WindowId::first(1))));
        assert_eq!(channels.guests.keys().copied().collect::<Vec<_>>(), vec![1]);
        Ok(())
    }

    fn setup() -> Result<(Desktop, App, UnixStream)> {
        let mut d = Desktop::new(Mode::Both, "2026-05-13".parse()?, Source::Demo, None, false)?;
        d.windows.launch(["One".into(), "Two".into()], false);
        let owner = App::Guest(WindowId::first(0));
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
            d.parse_proposal(App::Guest(WindowId::first(1)), html)
                .is_err()
        );
        d.command(owner, "ask", "")?;
        d.pending = Some((owner, 70));
        d.receive(Message::Model(70, owner, Ok(html.into())))?;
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
        assert!(matches!(
            d.dialog,
            Some(Dialog::Waiting(_, Job::Apply { .. }))
        ));
        let Reply::Snapshot(mut unchanged) = snapshot()? else {
            unreachable!()
        };
        unchanged.revision = "next".into();
        assert!(exchange(&mut d, &socket, Reply::Snapshot(unchanged)).is_err());
        assert!(d.binding(owner).unwrap().undo.is_none());
        Ok(())
    }
}
