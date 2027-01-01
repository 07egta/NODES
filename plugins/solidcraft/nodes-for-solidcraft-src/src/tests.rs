use super::*;
use std::collections::BTreeMap;
#[derive(Default)]
struct Memory {
    doc: J,
    files: BTreeMap<String, Vec<u8>>,
}
impl Host for Memory {
    fn call(&mut self, cmd: &str, args: J) -> R<J> {
        match cmd {
            "storage.set" => self.doc = args["document"].clone(),
            "storage.get" => (),
            _ => return Err(format!("unexpected {cmd}")),
        }
        Ok(json!({"document":self.doc}))
    }
    fn read(&self, file: &str) -> R<Option<Vec<u8>>> {
        Ok(self.files.get(file).cloned())
    }
    fn write(&mut self, file: &str, b: &[u8]) -> R<()> {
        self.files.insert(file.into(), b.to_vec());
        Ok(())
    }
}
#[test]
fn examples_use_desktop_projects() {
    for k in [
        "gear",
        "spring",
        "plate",
        "spacer",
        "ribs",
        "boss",
        "open_box",
        "pipe_elbow",
        "honeycomb",
    ] {
        let p = examples::example(k).unwrap();
        assert!(!p.controls.is_empty());
        let b = serde_json::to_vec(&p).unwrap();
        assert_eq!(evaluation::read(&b).unwrap(), p);
    }
}
#[test]
fn panel_edit_then_file_conflict() {
    let mut h = Memory::default();
    let mut s = State::load(&mut h).unwrap();
    s.apply(&mut h, "example", &json!({"example":"plate"}))
        .unwrap();
    assert!(!s.auto);
    let path = json!({"file":"sample.morph"});
    s.apply(&mut h, "export", &path).unwrap();
    s.apply(&mut h, "panel", &json!({"row":"0/value"})).unwrap();
    s.apply(
        &mut h,
        "panel",
        &json!({"path":"/edit/value","value":{"number":88.}}),
    )
    .unwrap();
    let mut s = State::load(&mut h).unwrap();
    assert_eq!(s.project.graph.node(0).unwrap().params["value"], 88.);
    assert!(s.apply(&mut h, "import", &path).is_err());
    h.files
        .insert("sample.morph".into(), b"external edit".to_vec());
    assert!(s.apply(&mut h, "export", &path).is_err());
    assert_eq!(h.files["sample.morph"], b"external edit");
    assert!(
        s.apply(&mut h, "export", &json!({"file":"../test.morph"}))
            .is_err()
    );
}
#[test]
fn editing_preserves_port_ids_and_connection_validation() {
    let mut h = Memory::default();
    let mut s = State::default();
    for k in ["number", "exact_box", "output"] {
        s.apply(&mut h, "add", &json!({"kind":k})).unwrap();
    }
    let edge = json!({"from":0,"to":1,"input":"width"});
    s.apply(&mut h, "connect", &edge).unwrap();
    assert!(
        s.apply(&mut h, "set", &json!({"node":1,"input":"width","value":6.}))
            .is_err()
    );
    assert!(
        s.apply(&mut h, "connect", &json!({"from":2,"to":1,"input":"width"}))
            .is_err()
    );
    s.apply(&mut h, "disconnect", &edge).unwrap();
    s.apply(&mut h, "delete", &json!({"node":0})).unwrap();
    assert_eq!(State::load(&mut h).unwrap().project.graph.nodes.len(), 2);
    assert!(
        choices("直方体", "")
            .iter()
            .any(|x| x["const"] == "exact_box")
    );
    // A script names a kind without a query; the capped list must still offer it.
    for &k in nodes::model::NodeKind::all() {
        let id = serde_json::to_value(k).unwrap();
        let list = choices("", id.as_str().unwrap());
        assert!(list.len() <= 161 && list.iter().any(|x| x["const"] == id));
    }
}
#[test]
fn command_parser_rejects_side_effects() {
    for cmd in [
        "file.export_step",
        "plugin.install",
        "component.remove",
        "script.run",
    ] {
        assert!(nodes::solidcraft_link::execute_script(cmd, &[], &[], |_, _| panic!()).is_err())
    }
}
