//! The same authority builds a turn and validates its proposed replacement.
//! Only the resulting request may leave the host.
use super::{Capabilities, Grant, Instructions, MAX_HTML, Panel};
use anyhow::{Result, ensure};

/// An inspected app can use its own bindings and local calculations. It
/// never inherits a built-in app's feeds or forms, even with no bindings.
pub enum PanelScope {
    Profile(Capabilities),
    Inspected(Vec<Grant>),
}

/// Owned input for a single turn. No snapshot, review token or widget state.
#[derive(Debug, PartialEq, Eq)]
pub struct ModelRequest {
    pub prompt: String,
    pub system: String,
    pub format: Option<serde_json::Value>,
}

/// Refusal leaves the accepted panel untouched. An edit still needs review,
/// including an explicit dismissal (`Edit(None)`).
#[derive(Debug, PartialEq, Eq)]
pub enum ModelReply {
    Refused,
    Edit(Option<Panel>),
}

impl PanelScope {
    pub fn instructions(&self) -> Instructions {
        match self {
            Self::Profile(profile) => profile.instructions(),
            Self::Inspected(grants) => Instructions::for_grants(grants),
        }
    }

    pub fn collections(&self) -> Vec<&str> {
        match self {
            Self::Profile(profile) => profile.feeds().iter().map(|(name, _)| *name).collect(),
            Self::Inspected(grants) => grants
                .iter()
                .filter_map(|g| match g {
                    Grant::Collection { name, .. } => Some(name.as_str()),
                    _ => None,
                })
                .collect(),
        }
    }

    /// Use the source of the installed panel or a validated preview.
    /// Rendered values and the host's draft state stay private.
    pub fn request(&self, request: &str, current: Option<&str>) -> Result<ModelRequest> {
        ensure!(
            !request.trim().is_empty() && request.len() <= 1024,
            "Enter a short request"
        );
        let current = current.unwrap_or("none");
        ensure!(current.len() <= MAX_HTML, "Panel is too long");
        let Instructions { system, format } = self.instructions();
        Ok(ModelRequest {
            prompt: format!("Current panel definition: {current}\nRequest: {request}"),
            system,
            format,
        })
    }

    pub fn parse_reply(&self, source: &str) -> Result<ModelReply> {
        if source.trim() == "REFUSE" {
            return Ok(ModelReply::Refused);
        }
        self.parse(source).map(ModelReply::Edit)
    }

    pub fn parse(&self, source: &str) -> Result<Option<Panel>> {
        match self {
            Self::Profile(profile) => super::parse(*profile, source),
            Self::Inspected(grants) => super::parse_granted(source, grants),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Inspection;

    #[test]
    fn request_limits_count_bytes_and_keep_the_accepted_definition() -> Result<()> {
        let scope = PanelScope::Profile(Capabilities::Calendar);
        for bad in ["", " \t\n", &"a".repeat(1025), &"é".repeat(513)] {
            assert!(scope.request(bad, None).is_err());
        }
        let longest = "é".repeat(512);
        assert_eq!(
            scope.request(&longest, None)?.prompt,
            format!("Current panel definition: none\nRequest: {longest}")
        );
        assert!(
            scope
                .request("Edit", Some(&"a".repeat(MAX_HTML + 1)))
                .is_err()
        );
        let source = include_str!("../../../examples/agenda.html");
        let edit = scope.request("Edit", Some(source))?;
        assert_eq!(
            edit.prompt,
            format!("Current panel definition: {source}\nRequest: Edit")
        );
        assert!(scope.parse(source)?.is_some());
        assert!(
            scope
                .parse(include_str!("../../../examples/images.html"))
                .is_err()
        );
        assert!(edit.system.contains("events"));
        assert!(!edit.system.contains("images"));
        assert!(edit.format.is_none());
        Ok(())
    }

    #[test]
    fn refusal_is_neither_dismissal_nor_html() -> Result<()> {
        let scope = PanelScope::Profile(Capabilities::Files);
        assert_eq!(scope.parse_reply("  REFUSE\n")?, ModelReply::Refused);
        assert_eq!(
            scope.parse_reply("<aside hidden></aside>")?,
            ModelReply::Edit(None)
        );
        assert!(scope.parse("REFUSE").is_err());
        assert!(scope.parse_reply("REFUSE <aside hidden></aside>").is_err());
        Ok(())
    }

    #[test]
    fn inspected_scope_keeps_non_public_data_out_of_requests() -> Result<()> {
        let snapshot =
            serde_json::from_str(include_str!("../../../examples/calc-interaction.json"))?;
        let Inspection {
            scope,
            source,
            panel,
        } = Inspection::new(&snapshot)?;
        let request = scope.request("Edit", Some(&source))?;
        for private in [
            "Attendance",
            "Ticket price",
            "calc-demo-r1",
            "Launch.B2",
            "380",
            "Projected revenue",
        ] {
            assert!(!request.system.contains(private));
            assert!(!request.prompt.contains(private));
        }
        assert_eq!(panel.title, "Ticket forecast");
        assert!(scope.collections().is_empty());
        assert!(
            scope
                .parse(include_str!("../../../examples/agenda.html"))
                .is_err()
        );
        assert!(
            request
                .system
                .contains("Local numbers cannot supply action inputs")
        );
        let compact = include_str!("../../../examples/attendance.html");
        let proposal = scope.parse(compact)?.unwrap();
        assert!(proposal.uses_grants());
        assert!(proposal.has_binding("b2"));
        assert!(!proposal.has_binding("b3"));
        assert!(!proposal.has_binding("shows"));
        let follow_up = scope.request("Restore the second cell", Some(compact))?;
        assert!(follow_up.system.contains("b3"));
        assert!(!follow_up.prompt.contains("b3"));
        assert_eq!(follow_up.system, request.system);
        Ok(())
    }
}
