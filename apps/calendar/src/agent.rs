pub use folio_calendar_profile::GUIDE;

#[cfg(test)]
mod tests {
    use crate::sheet::BASE;
    use crate::sheet::Interface;
    use folio_components::agent::apply;
    const RESPONSE: &str = r#"@layer assistant {
        @create panel#info in #workspace {title: "Today";}
        @create list#items in #info {items: $visibleEvents; limit: 2;}
    }"#;
    #[test]
    fn assistant_has_its_own_scope() {
        let mut ui = Interface::new(BASE).unwrap();
        apply(&mut ui, RESPONSE).unwrap();
        for bad in [
            "@drop base;",
            "@drop agenda;",
            "@layer assistant { @remove #info; }",
            "@layer assistant { #bar { actions: [search]; } }",
            &RESPONSE.replace("visibleEvents", "unknown"),
        ] {
            assert!(apply(&mut ui, bad).is_err());
            assert_eq!(ui.layers(), "base → assistant");
        }
        apply(&mut ui, &RESPONSE.replace("Today", "New title")).unwrap();
        assert_eq!(ui.layout.panel.as_ref().unwrap().title, "New title");
        apply(&mut ui, "@drop assistant;").unwrap();
        assert!(ui.layout.panel.is_none());
    }
}
