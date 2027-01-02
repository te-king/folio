//! The accessibility bus, and the few AT-SPI calls that reading needs.
use crate::{
    element::{Kind, MAX_VALUE, MULTI_LINE, Node, SHOWING, Snapshot},
    watch::Target,
};
use anyhow::{Context, Result, bail};
use futures_util::future::{join, join_all};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};
use zbus::{
    Connection, MatchRule, MessageStream,
    message::Type,
    zvariant::{DynamicDeserialize, DynamicType, OwnedObjectPath, OwnedValue},
};

const REGISTRY: &str = "org.a11y.atspi.Registry";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const COMPONENT: &str = "org.a11y.atspi.Component";
const TEXT: &str = "org.a11y.atspi.Text";
/// Positions from the top left of the window.
const IN_WINDOW: u32 = 1;
/// A program that is busy for longer than this is read again later.
const REPLY: Duration = Duration::from_secs(1);
const MAX_NODES: usize = 3000;
const MAX_CHILDREN: i32 = 300;
const MAX_IDS: usize = 50_000;
/// How many objects to ask about at once.
const BATCH: usize = 64;
/// The events that programs should send, by the start of their name.
const EVENTS: [&str; 7] = [
    "object:children-changed",
    "object:property-change",
    "object:selection-changed",
    "object:state-changed",
    "object:text-changed",
    "object:text-caret-moved",
    "object:visible-data-changed",
];

/// The name of a program on the bus, and the path of one of its objects.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Object {
    program: String,
    path: OwnedObjectPath,
}

#[derive(Clone, Debug)]
pub struct Window {
    object: Object,
    /// Its toolkit does not say which fields hide what is typed.
    leaks: bool,
}

/// The numbers of objects, so that each keeps its own from one reading to the
/// next. Another watch never uses the same ones.
#[derive(Default)]
pub struct Ids(HashMap<Object, u32>);
impl Ids {
    fn get(&mut self, object: &Object) -> u32 {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        if let Some(&id) = self.0.get(object) {
            return id;
        }
        // Long lists make new objects as they scroll.
        if self.0.len() >= MAX_IDS {
            self.0.clear();
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.0.insert(object.clone(), id);
        id
    }
}

/// Why there is no window to read.
#[derive(Debug, PartialEq, Eq)]
pub enum Missing {
    Program,
    /// Several windows could be the one.
    Unclear,
}

pub struct Bus(Connection);
impl Bus {
    pub async fn open() -> Result<Self> {
        let session = zbus::connection::Builder::session()?
            .method_timeout(Duration::from_secs(5))
            .build()
            .await?;
        // This starts the accessibility bus if it is not running yet.
        let reply = session
            .call_method(
                Some("org.a11y.Bus"),
                "/org/a11y/bus",
                Some("org.a11y.Bus"),
                "GetAddress",
                &(),
            )
            .await
            .context("This desktop has no accessibility service")?;
        let address: String = reply.body().deserialize()?;
        let bus = zbus::connection::Builder::address(address.as_str())?
            .method_timeout(REPLY)
            .build()
            .await?;
        Ok(Self(bus))
    }

    async fn call<B, R>(&self, on: &Object, interface: &str, method: &str, body: &B) -> Result<R>
    where
        B: serde::ser::Serialize + DynamicType,
        R: for<'a> DynamicDeserialize<'a>,
    {
        let program = Some(on.program.as_str());
        let reply = self
            .0
            .call_method(program, &on.path, Some(interface), method, body)
            .await?;
        Ok(reply.body().deserialize()?)
    }
    async fn property<T>(&self, on: &Object, interface: &str, name: &str) -> Result<T>
    where
        T: TryFrom<OwnedValue>,
        T::Error: Into<zbus::zvariant::Error>,
    {
        let value: OwnedValue = self
            .call(
                on,
                "org.freedesktop.DBus.Properties",
                "Get",
                &(interface, name),
            )
            .await?;
        Ok(value.try_into().map_err(Into::into)?)
    }
    async fn children(&self, of: &Object) -> Result<Vec<Object>> {
        let list: Vec<(String, OwnedObjectPath)> =
            self.call(of, ACCESSIBLE, "GetChildren", &()).await?;
        Ok(list
            .into_iter()
            .map(|(program, path)| Object { program, path })
            .collect())
    }
    async fn pid(&self, program: &str) -> Option<u32> {
        let bus = Object {
            program: "org.freedesktop.DBus".into(),
            path: OwnedObjectPath::try_from("/org/freedesktop/DBus").ok()?,
        };
        let (method, name) = ("GetConnectionUnixProcessID", (program,));
        self.call(&bus, &bus.program, method, &name).await.ok()
    }

    /// The window that the target names.
    pub async fn find(&self, target: &Target) -> Result<std::result::Result<Window, Missing>> {
        let registry = Object {
            program: REGISTRY.into(),
            path: OwnedObjectPath::try_from(ROOT)?,
        };
        let programs = self.children(&registry).await?;
        let pids = join_all(programs.iter().map(|p| self.pid(&p.program))).await;
        let mut same = Vec::new();
        let mut below = Vec::new();
        for (program, pid) in programs.into_iter().zip(pids) {
            match pid {
                Some(pid) if pid == target.pid => same.push(program),
                Some(pid) if descends(pid, target.pid) => below.push(program),
                _ => {}
            }
        }
        // A script may have started the program that has the window. It can also
        // have started others that nobody asked to watch, so only a window with
        // the right title will do.
        let started = same.is_empty();
        let mut windows = Vec::new();
        for program in if started { below } else { same } {
            let leaks = self.leaks(&program).await;
            for object in self.children(&program).await.unwrap_or_default() {
                let name: String = self
                    .property(&object, ACCESSIBLE, "Name")
                    .await
                    .unwrap_or_default();
                windows.push((Window { object, leaks }, name));
            }
        }
        let titled: Vec<_> = windows
            .iter()
            .filter(|(_, name)| !name.is_empty() && *name == target.title)
            .collect();
        Ok(match (&*titled, &*windows) {
            ([(window, _)], _) => Ok(window.clone()),
            ([], [(window, _)]) if !started => Ok(window.clone()),
            ([], []) => Err(Missing::Program),
            ([], _) if started => Err(Missing::Program),
            _ => Err(Missing::Unclear),
        })
    }

    /// GTK 4 before 4.18 gives the real text of an entry that shows dots.
    async fn leaks(&self, program: &Object) -> bool {
        let application = "org.a11y.atspi.Application";
        let (name, version) = join(
            self.property::<String>(program, application, "ToolkitName"),
            self.property::<String>(program, application, "Version"),
        )
        .await;
        leaks(&name.unwrap_or_default(), &version.unwrap_or_default())
    }

    /// Everything that the window's program reports from now on.
    pub async fn listen(&self, window: &Window) -> Result<MessageStream> {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(window.object.program.as_str())?
            .build();
        let events = MessageStream::for_match_rule(rule, &self.0, Some(256)).await?;
        // Toolkits stay quiet until someone asks. The registry passes this on.
        let registry = Object {
            program: REGISTRY.into(),
            path: OwnedObjectPath::try_from("/org/a11y/atspi/registry")?,
        };
        for event in EVENTS {
            let none: [&str; 0] = [];
            let body = (event, none.as_slice(), window.object.program.as_str());
            let _: () = self
                .call(&registry, REGISTRY, "RegisterEvent", &body)
                .await?;
        }
        Ok(events)
    }

    pub async fn read(&self, window: &Window, ids: &mut Ids) -> Result<Snapshot> {
        let Window {
            object: root,
            leaks,
        } = window;
        let (_, _, width, height) = self.extents(root).await.unwrap_or_default();
        let area = (width, height);
        let mut nodes: Vec<Node> = Vec::new();
        let mut partial = false;
        let mut seen = HashSet::from([root.clone()]);
        // One level of the tree at a time, each object with its parent.
        let mut level = vec![(root.clone(), None)];
        while !level.is_empty() {
            let mut next = Vec::new();
            for batch in level.chunks(BATCH) {
                let found = join_all(
                    batch
                        .iter()
                        .map(|(object, _)| self.node(object, area, *leaks)),
                )
                .await;
                for ((object, parent), found) in batch.iter().zip(found) {
                    let Some((mut node, children, all)) = found else {
                        // It can go away while the rest is read.
                        if parent.is_none() {
                            bail!("The window has gone");
                        }
                        continue;
                    };
                    if parent.is_some() && !node.is(SHOWING) {
                        continue;
                    }
                    if nodes.len() == MAX_NODES {
                        return Ok(Snapshot::new(&nodes, true));
                    }
                    partial |= !all;
                    node.id = ids.get(object);
                    let index = nodes.len();
                    nodes.push(node);
                    if let Some(parent) = *parent {
                        let parent: &mut Node = &mut nodes[parent];
                        parent.children.push(index);
                    }
                    for child in children {
                        // Another program's window can be embedded in this one.
                        if child.program == object.program && seen.insert(child.clone()) {
                            next.push((child, Some(index)));
                        }
                    }
                }
            }
            level = next;
        }
        Ok(Snapshot::new(&nodes, partial))
    }

    /// An object, its children, and whether those are all of them.
    async fn node(
        &self,
        object: &Object,
        area: (i32, i32),
        leaks: bool,
    ) -> Option<(Node, Vec<Object>, bool)> {
        let (role, states) = join(
            self.call::<_, u32>(object, ACCESSIBLE, "GetRole", &()),
            self.call::<_, Vec<u32>>(object, ACCESSIBLE, "GetState", &()),
        )
        .await;
        let (role, states) = (role.ok()?, states.ok()?);
        let states = states
            .iter()
            .take(2)
            .enumerate()
            .fold(0, |all, (i, &part)| all | u64::from(part) << (32 * i));
        let mut node = Node {
            role,
            states,
            ..Node::default()
        };
        let (name, count) = join(
            self.property::<String>(object, ACCESSIBLE, "Name"),
            self.property::<i32>(object, ACCESSIBLE, "ChildCount"),
        )
        .await;
        node.name = name.unwrap_or_default();
        let count = count.unwrap_or(0);
        let kind = Kind::from_role(role);
        // A list can have thousands of rows, most of them out of sight.
        let mut children = match count {
            _ if kind == Some(Kind::Password) => vec![],
            ..=0 => vec![],
            1..=MAX_CHILDREN => self.children(object).await.unwrap_or_default(),
            _ => {
                let first = self.first_in_view(object).await;
                let first = first.clamp(0, count - MAX_CHILDREN);
                let each = (first..first + MAX_CHILDREN).map(async |i| {
                    let (program, path): (String, OwnedObjectPath) = self
                        .call(object, ACCESSIBLE, "GetChildAtIndex", &(i,))
                        .await
                        .ok()?;
                    Some(Object { program, path })
                });
                join_all(each).await.into_iter().flatten().collect()
            }
        };
        if let Some(kind) = kind {
            if kind.has_number() {
                let value = "org.a11y.atspi.Value";
                let number = self.property::<f64>(object, value, "CurrentValue").await;
                node.value = number
                    .ok()
                    .map(|n| format!("{}", (n * 1000.).round() / 1000.));
            } else if kind == Kind::Field && leaks && !node.is(MULTI_LINE) {
                node.withheld = true;
            } else if kind == Kind::Field || kind.has_text() && children.is_empty() {
                let text = self.text(object).await.unwrap_or_default();
                // A rich editor keeps its text in objects inside it.
                if children.is_empty() || !text.is_empty() && !text.contains('\u{fffc}') {
                    node.value = Some(text);
                    children.clear();
                }
            } else if kind.scrolls()
                && let Ok((x, y, w, h)) = self.extents(object).await
                && (w, h) != (0, 0)
                && area != (0, 0)
                && (x + w <= 0 || y + h <= 0 || x >= area.0 || y >= area.1)
            {
                // Some toolkits say that every row is showing.
                node.states &= !(1 << SHOWING);
            }
        }
        Some((node, children, count <= MAX_CHILDREN))
    }

    /// The left, top, width and height of an object.
    async fn extents(&self, object: &Object) -> Result<(i32, i32, i32, i32)> {
        self.call(object, COMPONENT, "GetExtents", &(IN_WINDOW,))
            .await
    }
    /// Roughly where the visible part of a long list starts.
    async fn first_in_view(&self, list: &Object) -> i32 {
        let Ok((x, y, _, height)) = self.extents(list).await else {
            return 0;
        };
        let rows = (0..8).map(async |part| {
            let at = (x + 8, y + 4 + height * part / 8, IN_WINDOW);
            let (program, path): (String, OwnedObjectPath) = self
                .call(list, COMPONENT, "GetAccessibleAtPoint", &at)
                .await
                .ok()?;
            let row = Object { program, path };
            let index: i32 = self
                .call(&row, ACCESSIBLE, "GetIndexInParent", &())
                .await
                .ok()?;
            Some(index)
        });
        let found: Vec<_> = join_all(rows).await.into_iter().flatten().collect();
        // A header can be the first child wherever the list is scrolled to.
        let middle = found.get(found.len() / 2).copied().unwrap_or(0);
        middle - MAX_CHILDREN / 2
    }

    /// The part around the text cursor if the text is long.
    async fn text(&self, object: &Object) -> Result<String> {
        let length: i32 = self.property(object, TEXT, "CharacterCount").await?;
        let max = MAX_VALUE as i32;
        let start = if length > max {
            let caret: i32 = self.property(object, TEXT, "CaretOffset").await?;
            (caret - max / 2).clamp(0, length - max)
        } else {
            0
        };
        let range = (start, length.min(start + max));
        let text: String = self.call(object, TEXT, "GetText", &range).await?;
        let before = if start > 0 { "…" } else { "" };
        let after = if range.1 < length { "…" } else { "" };
        Ok(format!("{before}{text}{after}"))
    }
}

fn leaks(toolkit: &str, version: &str) -> bool {
    let mut parts = version.split('.').map(|part| part.parse().unwrap_or(0));
    let version: (u32, u32) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    toolkit.eq_ignore_ascii_case("gtk") && ((4, 0)..(4, 18)).contains(&version)
}

/// Whether `ancestor` started the process, directly or not.
fn descends(mut pid: u32, ancestor: u32) -> bool {
    for _ in 0..64 {
        let parent = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| {
                // The name before the parent's ID can contain anything.
                let (_, rest) = stat.rsplit_once(')')?;
                rest.split_whitespace().nth(1)?.parse().ok()
            });
        match parent {
            Some(parent) if parent == ancestor => return true,
            Some(parent) if parent > 1 => pid = parent,
            _ => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_text_is_not_safe_with_an_older_gtk() {
        for (toolkit, version, expected) in [
            ("GTK", "4.14.5", true),
            ("GTK", "4.17.90", true),
            ("GTK", "4.18.0", false),
            ("gtk", "3.24.41", false),
            ("Qt", "6.4.2", false),
            ("", "", false),
        ] {
            assert_eq!(leaks(toolkit, version), expected, "{toolkit} {version}");
        }
    }

    #[test]
    fn a_process_descends_from_what_started_it() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let own = std::process::id();
        assert!(descends(child.id(), own));
        assert!(!descends(own, child.id()) && !descends(own, own));
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
