//! Built-in registration is the only place that connects app descriptors to host adapters.
use crate::{
    state::actions::{self, Action},
    windows::Content,
};
use folio_app::{Descriptor, InstanceId};
use folio_calendar::application as calendar;
use folio_files::application as files;
use folio_html::Capabilities;
use folio_runtime::Registry;
use std::sync::LazyLock;

type Factory = fn() -> Box<dyn folio_ui::SessionApp>;
pub struct Handler {
    pub create: Option<Factory>,
    pub capabilities: Capabilities,
    pub view: fn(&crate::state::Desktop, App) -> crate::view::Body,
    pub decode: fn(&[&str]) -> anyhow::Result<Action>,
}
pub static APPS: LazyLock<Registry<Handler>> = LazyLock::new(|| {
    assert_eq!(files::DESCRIPTOR.slots, folio_layout::MAX_FILES_WINDOWS);
    Registry::new([
        (
            &files::DESCRIPTOR,
            Handler {
                create: None,
                capabilities: Capabilities::Files,
                view: crate::view::files,
                decode: actions::files,
            },
        ),
        (
            &calendar::DESCRIPTOR,
            Handler {
                create: None,
                capabilities: Capabilities::Calendar,
                view: crate::view::calendar,
                decode: |args| calendar::decode(args).map(Action::Calendar),
            },
        ),
        session(&folio_notes::DESCRIPTOR, || {
            Box::new(folio_notes::Notes::default())
        }),
    ])
    .expect("valid built-in registrations")
});

/// A reusable assistant target. Shell window IDs change on every open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum App {
    Builtin(InstanceId),
    Guest(folio_wayland::WindowId),
    Local,
}
impl App {
    pub const CALENDAR: Self = Self::Builtin(InstanceId::primary(calendar::ID));
    pub const FILES: Self = Self::Builtin(InstanceId::primary(files::ID));
    pub fn files(slot: u8) -> Self {
        Self::Builtin(InstanceId {
            app: files::ID,
            slot,
        })
    }
    pub fn extra_slot(self) -> Option<u8> {
        match self {
            Self::Builtin(i) if i.slot > 1 => Some(i.slot),
            _ => None,
        }
    }
    pub fn registration(self) -> Option<(&'static Descriptor, &'static Handler)> {
        let Self::Builtin(i) = self else { return None };
        APPS.get(i.app)
    }
    pub fn owner(self) -> Content {
        match self {
            Self::Guest(id) => Content::Native(id),
            Self::Local => Content::Tool(self),
            Self::Builtin(_) => Content::Builtin(self),
        }
    }
    pub fn key(self) -> String {
        match self {
            Self::Guest(id) => format!("guest-{id}"),
            Self::Builtin(i) => i.key(),
            Self::Local => "local".into(),
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "local" => Some(Self::Local),
            key if key.starts_with("guest-") => {
                let (client, number) = key.strip_prefix("guest-")?.split_once('-')?;
                Some(Self::Guest(folio_wayland::WindowId {
                    client: client.parse().ok()?,
                    number: number.parse().ok()?,
                }))
            }

            _ => APPS.resolve(key).map(Self::Builtin),
        }
    }
    pub fn capabilities(self) -> Capabilities {
        self.registration()
            .map_or(Capabilities::Local, |(_, h)| h.capabilities)
    }
}

fn session(desc: &'static Descriptor, create: Factory) -> (&'static Descriptor, Handler) {
    assert_eq!(desc.slots, 1);
    (
        desc,
        Handler {
            create: Some(create),
            capabilities: Capabilities::Local,
            view: |state, app| {
                let parts = state.sessions[&app].view();
                crate::view::Body {
                    toolbar: parts.toolbar,
                    rail: parts.rail,
                    search: None,
                    section: crate::view::Section::Markup(parts.section),
                }
            },
            decode: |args| match args {
                ["app", command] => Ok(Action::Session((*command).to_owned())),
                _ => anyhow::bail!("Unknown session command"),
            },
        },
    )
}
