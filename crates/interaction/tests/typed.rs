use folio_interaction::{Edit, Kind, Reply, Request, SelectionMode, Snapshot, Value, Values};
use serde_json::json;

fn fixture() -> serde_json::Value {
    json!({"revision":"r1","title":"Studio","context":"Demo","properties":[
        {"type":"text","name":"job","label":"Name","max_length":5,"value":"Draft"},
        {"type":"boolean","name":"duplex","label":"Both sides","value":false},
        {"type":"choice","name":"paper","label":"Paper","value":"a","options":[
            {"id":"a","label":"A4"},{"id":"b","label":"A5"}]},
        {"type":"integer","name":"copies","label":"Copies","min":1,"max":20,"step":1,"value":7},
        {"type":"text","readonly":true,"name":"status","label":"Status","value":"Ready","max_length":10}
    ],"collections":[
        {"name":"files","label":"Files","items":[{"id":"#a","label":"First"},{"id":"b","label":"Second"}],
            "selection":{"mode":"multiple","selected":["b"]}},
        {"name":"recent","label":"Recent","items":[]}
    ],"actions":[{"name":"preview","label":"Preview","inputs":["paper","files"]},{"name":"clear","label":"Clear","inputs":[]}]})
}

fn snapshot() -> Snapshot {
    serde_json::from_value(fixture()).unwrap()
}
fn ids(values: &[&str]) -> Value {
    Value::Selection(values.iter().map(|s| s.to_string()).collect())
}

#[test]
fn local_edits_resolve_ids_and_clear_when_back_at_the_snapshot() {
    let s = snapshot();
    s.validate().unwrap();
    for (key, edit, expected, revert) in [
        ("duplex", Edit::Toggle, Value::Boolean(true), Edit::Toggle),
        (
            "paper",
            Edit::Pick(1),
            Value::Text("b".into()),
            Edit::Pick(0),
        ),
        ("files", Edit::Pick(0), ids(&["#a", "b"]), Edit::Pick(0)),
        (
            "job",
            Edit::Text("New".into()),
            Value::Text("New".into()),
            Edit::Text("Draft".into()),
        ),
    ] {
        let draft = s.edit(key, None, edit).unwrap();
        assert_eq!(draft.as_ref(), Some(&expected));
        assert_eq!(s.edit(key, draft.as_ref(), revert).unwrap(), None);
        let mut values = s.values();
        values.insert(key.into(), expected);
        assert!(s.prepare(&values).is_ok());
    }
}

#[test]
fn drafts_reject_read_only_inputs_invalid_operations_and_stale_ids() {
    let s = snapshot();
    for (key, edit) in [
        ("status", Edit::Text("Ready".into())),
        ("recent", Edit::Pick(0)),
        ("unknown", Edit::Toggle),
        ("preview", Edit::Toggle),
        ("files", Edit::Toggle),
        ("copies", Edit::Pick(0)),
        ("paper", Edit::Text("a".into())),
        ("paper", Edit::Pick(2)),
        ("files", Edit::Pick(2)),
        ("job", Edit::Text("too long".into())),
    ] {
        assert!(s.edit(key, None, edit).is_err(), "{key}");
    }
    assert!(
        s.edit("paper", Some(&Value::Text("removed".into())), Edit::Pick(0))
            .is_err()
    );
    assert!(
        s.edit("files", Some(&ids(&["removed"])), Edit::Pick(0))
            .is_err()
    );
}

#[test]
fn edits_are_exact_and_typed_including_selection_ids() {
    let s = snapshot();
    s.validate().unwrap();
    let original = s.values();
    assert!(!original.contains_key("recent") && !original.contains_key("status"));
    for (key, bad) in [
        ("status", Value::Text("Busy".into())),
        ("recent", ids(&[])),
        ("job", Value::Text("longer".into())),
        ("job", Value::Text("a\nb".into())),
        ("duplex", Value::Integer(1)),
        ("copies", Value::Boolean(true)),
        ("paper", Value::Text("A5".into())),
        ("files", ids(&["unknown"])),
        ("files", ids(&["b", "b"])),
        ("files", ids(&["b", "#a"])),
    ] {
        let mut values = original.clone();
        values.insert(key.into(), bad);
        assert!(s.prepare(&values).is_err(), "{key}");
    }
    let mut values = original;
    values.insert("files".into(), ids(&["#a", "b"]));
    values.insert("duplex".into(), Value::Boolean(true));
    values.insert("job".into(), Value::Text("Über".into()));
    values.insert("paper".into(), Value::Text("b".into()));
    let wire = serde_json::to_value(s.prepare(&values).unwrap()).unwrap();
    assert_eq!(wire["values"]["duplex"], true);
    assert_eq!(wire["values"]["files"], json!(["#a", "b"]));
    assert_eq!(
        serde_json::from_value::<Snapshot>(serde_json::to_value(&s).unwrap()).unwrap(),
        s
    );
}

#[test]
fn single_and_multiple_selections_have_distinct_behaviour() {
    let mut s = snapshot();
    let c = &mut s.collections[0];
    assert_eq!(c.pick(&ids(&["b"]), 0).unwrap(), ids(&["#a", "b"]));
    assert_eq!(c.pick(&ids(&["b"]), 1).unwrap(), ids(&[]));
    c.selection.as_mut().unwrap().mode = SelectionMode::Single;
    assert_eq!(c.pick(&ids(&["b"]), 0).unwrap(), ids(&["#a"]));
    assert_eq!(c.pick(&ids(&["b"]), 1).unwrap(), ids(&["b"]));
    assert!(c.pick(&ids(&["b"]), 42).is_err());
    assert!(c.pick(&ids(&[]), 0).is_err());
    for invalid in [ids(&[]), ids(&["#a", "b"])] {
        let mut v = s.values();
        v.insert("files".into(), invalid);
        assert!(s.prepare(&v).is_err());
    }
    assert!(s.collections[1].pick(&ids(&[]), 0).is_err());
}

#[test]
fn bad_schemas_do_not_become_grants() {
    for (path, value) in [
        ("/properties/1/type", json!("script")),
        ("/properties/1/value", json!(1)),
        ("/properties/2/options/1/id", json!("a")),
        ("/properties/2/options/1/label", json!("A4")),
        ("/properties/0/max_length", json!(99999)),
        ("/collections/0/selection/selected", json!(["b", "b"])),
        ("/collections/0/items/0/id", json!("b")),
        ("/collections/1/name", json!("paper")),
        ("/actions/0/name", json!("files")),
        ("/actions/0/inputs", json!(["files", "files"])),
        ("/actions/0/inputs", json!(["ghost"])),
        ("/actions/0/inputs", json!(["status"])),
        ("/actions/0/inputs", json!(["recent"])),
    ] {
        let mut data = fixture();
        *data.pointer_mut(path).unwrap() = value;
        if let Ok(s) = serde_json::from_value::<Snapshot>(data) {
            assert!(s.validate().is_err(), "{path}");
        }
    }
    let mut data = fixture();
    data["properties"][1]["script"] = json!("x");
    assert!(serde_json::from_value::<Snapshot>(data).is_err());
    let mut data = fixture();
    data["controls"] = json!([]);
    assert!(serde_json::from_value::<Snapshot>(data).is_err());
    let mut s = snapshot();
    s.collections[0].items.clear();
    assert!(s.validate().is_err());
    let mut changed = snapshot();
    changed.properties[0].kind = Kind::Boolean { value: true };
    assert!(!snapshot().same_target(&changed));
}

#[test]
fn actions_accept_only_declared_arguments_and_matching_receipts() {
    let s = snapshot();
    let args = Values::from([
        ("files".into(), ids(&["#a"])),
        ("paper".into(), Value::Text("b".into())),
    ]);
    assert!(s.prepare_action("preview", &args).is_ok());
    assert!(s.prepare_action("preview", &s.values()).is_err());
    assert!(s.prepare_action("preview", &Values::new()).is_err());
    assert!(s.prepare_action("clear", &Values::new()).is_ok());
    assert!(s.prepare_action("delete", &args).is_err());
    let req = Request::ApplyAction {
        revision: "r1".into(),
        token: "ok".into(),
        action: "preview".into(),
    };
    let receipt = |action: &str, token: &str, revision: &str| {
        let mut snapshot = snapshot();
        snapshot.revision = revision.to_owned();
        Reply::Executed {
            action: action.into(),
            token: token.into(),
            snapshot,
        }
    };
    assert!(receipt("preview", "ok", "r2").validate(&req).is_ok());
    assert!(receipt("clear", "ok", "r2").validate(&req).is_err());
    assert!(receipt("preview", "wrong", "r2").validate(&req).is_err());
    assert!(receipt("preview", "ok", "r1").validate(&req).is_err());
    assert!(Reply::Snapshot(s).validate(&req).is_err());
}
