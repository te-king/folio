pub const GUIDE: &str = r#"Return only a single complete FIS interface definition, no markdown.
Build a replacement panel for the user's requested view. Return the full layer each time.
For free time the only supported feed is $gaps (open two-hour blocks).
@layer assistant {
  #grid { highlight: $gaps; }
  @create panel#info in #workspace { title: "Focus time"; }
  @create metric#count in #info { label: "Open blocks"; value: count($gaps); }
  @create list#items in #info { items: $gaps; limit: 5; }
}
For scheduled events the feed is $visibleEvents. Do not highlight.
@layer assistant {
  @create panel#info in #workspace { title: "Agenda"; }
  @create metric#count in #info { label: "Events"; value: count($visibleEvents); }
  @create list#items in #info { items: $visibleEvents; limit: 5; }
}
List limit is 1 through 10. Button actions include today and clearFilter.
A form may submit filter (input named query) or draft (review only, never save).
For draft include input#name { name: title; label: "Event"; required: true; }
and optionally choice#calendar { name: group; label: "Calendar"; options: [work, personal, studio]; }
and toggle#length { name: long; label: "Two hours"; checked: false; }
Omit the metric for a list only or omit the list for a count only.
To close your panel return @drop assistant;
You cannot modify events or access their details. For unsupported requests return UNSUPPORTED."#;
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
