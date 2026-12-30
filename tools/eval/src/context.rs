//! The model sees the same source definition and guide as a desktop request.
//! Native values stay in the local grants used by the production parser.
use crate::suite::App;
use anyhow::Result;
use folio_html::{Capabilities, Inspection, ModelRequest, Panel, PanelScope};
use folio_interaction::Snapshot;

pub struct Context {
    pub scope: PanelScope,
    pub current: Option<String>,
}

impl Context {
    pub fn new(app: App) -> Result<Self> {
        let profile = match app {
            App::Calendar => Capabilities::Calendar,
            App::Files => Capabilities::Files,
            App::PrintStudio => {
                return Self::inspect(include_str!("../../../examples/interaction.json"));
            }
            App::Calc => {
                return Self::inspect(include_str!("../../../examples/calc-interaction.json"));
            }
        };
        Ok(Self {
            scope: PanelScope::Profile(profile),
            current: None,
        })
    }

    fn inspect(fixture: &str) -> Result<Self> {
        let snapshot: Snapshot = serde_json::from_str(fixture)?;
        let Inspection { scope, source, .. } = Inspection::new(&snapshot)?;
        Ok(Self {
            scope,
            current: Some(source),
        })
    }

    pub fn request(&self, prompt: &str) -> Result<ModelRequest> {
        self.scope.request(prompt, self.current.as_deref())
    }

    pub fn accept(&mut self, source: &str, panel: Option<&Panel>) {
        if matches!(self.scope, PanelScope::Inspected(_)) && !panel.is_some_and(Panel::uses_grants)
        {
            self.scope = PanelScope::Profile(Capabilities::Local);
        }
        self.current = panel.map(|_| source.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn changing_private_provider_data_never_changes_the_model_request() -> Result<()> {
        let baseline = Context::new(App::PrintStudio)?;
        let mut fixture: Value =
            serde_json::from_str(include_str!("../../../examples/interaction.json"))?;
        fixture["revision"] = json!("private-revision");
        fixture["title"] = json!("Private title");
        fixture["context"] = json!("Private context");
        fixture["facts"] = json!(["Private summary"]);
        fixture["properties"][0]["label"] = json!("Private label");
        fixture["properties"][0]["max"] = json!(92837);
        fixture["properties"][0]["value"] = json!(38452);
        fixture["properties"][1]["value"] = json!("Private job");
        fixture["properties"][2]["options"] = json!([{"id":"secret","label":"Private paper"}]);
        fixture["properties"][2]["value"] = json!("secret");
        fixture["collections"][0]["items"] = json!([{"id":"hidden","label":"Private row"}]);
        fixture["collections"][0]["selection"]["selected"] = json!(["hidden"]);
        fixture["actions"][0]["label"] = json!("Private action");
        fixture["metrics"] = json!([{"label":"Private metric", "expression":"copies * 93"}]);

        let other = Context::inspect(&fixture.to_string())?;
        let request = baseline.request("Show the inputs")?;
        assert_eq!(request, other.request("Show the inputs")?);
        assert!(request.prompt.contains("data-invoke=\"proof\""));
        assert!(request.system.contains("multiple selection"));
        assert_eq!(other.scope.collections(), ["sections", "proofs"]);
        Ok(())
    }

    #[test]
    fn reject_malformed_snapshots_and_unrenderable_metrics_before_generation() -> Result<()> {
        let mut fixture: Value =
            serde_json::from_str(include_str!("../../../examples/calc-interaction.json"))?;
        fixture["metrics"][0]["expression"] = json!("b2 * b4");
        assert!(Context::inspect(&fixture.to_string()).is_err());
        fixture["metrics"] = json!([]);
        fixture["controls"][0]["name"] = json!("invalid key");
        assert!(Context::inspect(&fixture.to_string()).is_err());
        Ok(())
    }
}
