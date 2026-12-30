//! Public vocabulary for one desktop collection. Descriptions are host-owned
//! constants. This catalog contains no application state or user values.
use crate::{Type, widgets::Fields};
use anyhow::{Context, Result, ensure};

pub const PANEL_PARENT: &str = "workspace";
pub const PANEL_ID: &str = "info";
pub const HIGHLIGHT_TARGET: &str = "grid";
pub const PANEL_COMPONENTS: &[&str] = &[
    "row", "column", "text", "metric", "list", "form", "input", "choice", "toggle", "button",
];
pub const MAX_LABEL: usize = 48;

pub struct Capabilities<F: 'static, I: 'static> {
    pub app: &'static str,
    pub restrictions: &'static str,
    /// A profile can narrow the set of supported panel children.
    pub components: &'static [&'static str],
    pub feeds: &'static [FeedSpec<F>],
    /// Canonical feed for the portable $items alias.
    pub items: F,
    pub actions: &'static [ActionSpec<I>],
}

pub struct FeedSpec<F> {
    pub name: &'static str,
    pub label: &'static str,
    pub feed: F,
    pub highlight: bool,
}

pub struct ActionSpec<I> {
    pub name: &'static str,
    pub label: &'static str,
    pub intent: I,
    /// None denotes a direct button. Only a form can submit a signature.
    pub fields: Option<&'static [FieldSpec]>,
}

pub struct FieldSpec {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: Type<'static>,
    /// Whether the form may omit this control entirely.
    pub optional: bool,
    /// Default for generated text inputs. The host validates submitted values.
    pub require_value: bool,
}

impl<F: Copy, I: Copy> Capabilities<F, I> {
    pub fn binding(&self, name: &str) -> Result<&'static FeedSpec<F>> {
        self.feeds
            .iter()
            .find(|f| f.name == name)
            .with_context(|| format!("unsupported feed {name}"))
    }

    pub fn highlight(&self, name: &str) -> Result<F> {
        let spec = self.binding(name)?;
        ensure!(spec.highlight, "cannot highlight {name}");
        Ok(spec.feed)
    }

    pub fn action(&self, name: &str, form: bool) -> Result<&'static ActionSpec<I>> {
        self.actions
            .iter()
            .find(|a| a.name == name && a.fields.is_some() == form)
            .with_context(|| format!("unsupported action or form binding: {name}"))
    }

    pub(crate) fn intent(&self, name: &str, fields: Option<&Fields>) -> Result<I> {
        let action = self.action(name, fields.is_some())?;
        if let (Some(form), Some(signature)) = (fields, action.fields) {
            form.check(signature)?;
        }
        Ok(action.intent)
    }
}
