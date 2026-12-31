//! Immutable registration table shared by command routing and presentation.
use anyhow::{Result, ensure};
use folio_app::{AppId, Descriptor, InstanceId};
pub struct Registry<T>(Vec<(&'static Descriptor, T)>);
impl<T> Registry<T> {
    pub fn new(entries: impl IntoIterator<Item = (&'static Descriptor, T)>) -> Result<Self> {
        let mut items = Vec::new();
        let mut names = std::collections::HashSet::new();
        for (desc, handler) in entries {
            let name = desc.id.0;
            ensure!(
                !name.is_empty()
                    && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
                    && !matches!(name, "guest" | "local" | "both")
                    && desc.slots > 0,
                "Invalid application ID or slot count"
            );
            ensure!(names.insert(name), "Duplicate application {name}");
            items.push((desc, handler));
        }
        Ok(Self(items))
    }
    pub fn iter(&self) -> impl Iterator<Item = (&'static Descriptor, &T)> {
        self.0.iter().map(|(d, h)| (*d, h))
    }
    pub fn get(&self, id: AppId) -> Option<(&'static Descriptor, &T)> {
        self.iter().find(|(d, _)| d.id == id)
    }
    pub fn resolve(&self, key: &str) -> Option<InstanceId> {
        let (name, slot) = match key.split_once('-') {
            None => (key, 1),
            Some((name, n)) => {
                let slot = n.parse::<u8>().ok()?;
                if slot < 2 || slot.to_string() != n {
                    return None;
                }
                (name, slot)
            }
        };
        let (d, _) = self
            .iter()
            .find(|(d, _)| d.id.0 == name && slot <= d.slots)?;
        Some(InstanceId { app: d.id, slot })
    }
    pub fn vacant(&self, id: AppId, occupied: impl Fn(InstanceId) -> bool) -> Option<InstanceId> {
        let (d, _) = self.get(id)?;
        (2..=d.slots)
            .map(|slot| InstanceId { app: id, slot })
            .find(|&i| !occupied(i))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    static EXAMPLE: Descriptor = Descriptor {
        id: AppId("example"),
        title: "Example",
        icon: "paper",
        slots: 2,
        presets: &[],
    };
    #[test]
    fn validates_names_and_reuses_slots() {
        assert!(Registry::new([(&EXAMPLE, ()), (&EXAMPLE, ())]).is_err());
        let r = Registry::new([(&EXAMPLE, ())]).unwrap();
        let id = r.vacant(EXAMPLE.id, |_| false).unwrap();
        assert_eq!(r.resolve(&id.key()), Some(id));
        assert!(r.vacant(EXAMPLE.id, |s| s == id).is_none());
        for key in ["example-1", "example-02", "example-3", "other"] {
            assert!(r.resolve(key).is_none());
        }
    }
}
