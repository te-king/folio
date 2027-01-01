//! Stable names and reusable application slots. A shell window has a separate lifetime.
mod registry;
pub use registry::Registry;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AppId(pub &'static str);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct InstanceId {
    pub app: AppId,
    pub slot: u8,
}
impl InstanceId {
    pub const fn primary(app: AppId) -> Self {
        Self { app, slot: 1 }
    }
    pub fn key(self) -> String {
        if self.slot == 1 {
            self.app.0.into()
        } else {
            format!("{}-{}", self.app.0, self.slot)
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct Preset {
    pub command: &'static str,
    pub label: &'static str,
    pub source: &'static str,
}
pub struct Descriptor {
    pub id: AppId,
    pub title: &'static str,
    pub icon: &'static str,
    pub slots: u8,
    pub presets: &'static [Preset],
}
