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

#[test]
fn canvas_edits_are_the_same_as_the_entries() {
    let mut h = Memory::default();
    let mut s = State::default();
    let mut edit = |s: &mut State, edit: J| {
        s.apply(
            &mut h,
            "panel",
            &json!({"path":"canvas","value":{"text":edit.to_string()}}),
        )
    };
    edit(&mut s, json!({"add":{"kind":"number","x":10,"y":20}})).unwrap();
    edit(&mut s, json!({"add":{"kind":"exact_box","x":300,"y":20}})).unwrap();
    edit(
        &mut s,
        json!({"connect":{"from":["0","out"],"to":["1","width"]}}),
    )
    .unwrap();
    edit(&mut s, json!({"move":{"id":"1","x":320,"y":40}})).unwrap();
    edit(&mut s, json!({"set":{"id":"0","key":"value","value":12.5}})).unwrap();
    assert!(edit(&mut s, json!({"set":{"id":"1","key":"width","value":3}})).is_err());
    assert!(edit(&mut s, json!({"explode":{}})).is_err());
    let shown = canvas::graph(&s.project);
    assert_eq!(
        shown["wires"],
        json!([{"from":["0","out"],"to":["1","width"]}])
    );
    assert_eq!(shown["nodes"][1]["x"], 320.);
    assert_eq!(shown["nodes"][0]["inputs"][0]["value"], 12.5);
    assert!(shown["nodes"][1]["inputs"][0]["value"].is_null());
    edit(&mut s, json!({"disconnect":{"to":["1","width"]}})).unwrap();
    edit(&mut s, json!({"delete":"0"})).unwrap();
    assert_eq!(s.project.graph.nodes.len(), 1);
    // The palette and the largest example fit the host's 1 MiB of panel data.
    let words = canvas::palette();
    assert_eq!(words.as_array().unwrap().len(), K::all().len());
    let gear = examples::example("honeycomb").unwrap();
    assert!(words.to_string().len() + canvas::graph(&gear).to_string().len() < 400_000);
}

#[test]
fn panels_show_the_graph_its_values_and_what_is_missing() {
    let mut h = Memory::default();
    let mut s = State::default();
    for k in ["number", "exact_box", "output"] {
        s.apply(&mut h, "add", &json!({"kind":k})).unwrap();
    }
    s.apply(&mut h, "connect", &json!({"from":0,"to":1,"input":"width"}))
        .unwrap();
    s.apply(&mut h, "panel", &json!({"row":"0/value"})).unwrap();
    let shown = view::panels(&s);
    assert_eq!(shown["parameters"]["params"][0]["id"], "0/value");
    assert_eq!(shown["parameters"]["active"][0]["id"], "selected");
    assert!(shown["parameters"]["edit"]["value"].is_f64());
    assert_eq!(shown["wires"]["wires"][0]["from"], "#0");
    let problems = shown["results"]["results"].as_array().unwrap();
    assert_eq!(problems.len(), 2);
    assert!(problems[1]["status"].as_str().unwrap().contains("geometry"));
    // What a design stores for the panels never stops it from being read again.
    h.doc["solidcraft_panels"] = shown;
    assert_eq!(State::load(&mut h).unwrap().project, s.project);
}

/// A design whose timeline records the commands, one feature each.
#[derive(Default)]
struct Design {
    stored: J,
    next: u64,
    named: bool,
    features: BTreeMap<u64, J>,
}
impl Host for Design {
    fn call(&mut self, cmd: &str, args: J) -> R<J> {
        Ok(match cmd {
            "storage.set" => {
                self.stored = args["document"].clone();
                J::Null
            }
            "document.inspect" => {
                let row = |id: &u64| json!({"id":id,"error":null,"warning":null});
                let rows: Vec<_> = self.features.keys().map(row).collect();
                json!({"timeline":rows,"marker":rows.len(),"units":"mm",
                    "active_sketch":null,"bodies":[]})
            }
            "timeline.inspect" => {
                let feature = id(&args, "feature")?;
                let mut made = self.features.get(&feature).ok_or("missing")?.clone();
                // SolidCraft names bodies between runs.
                if self.named {
                    made["body_names"] = json!(["Body1"]);
                }
                json!({"id":feature,"error":null,"definition":made})
            }
            "timeline.redefine" => {
                let feature = id(&args, "feature")?;
                self.features.insert(feature, args["params"].clone());
                J::Null
            }
            "timeline.delete" => {
                for feature in args["features"].as_array().unwrap() {
                    self.features.remove(&feature.as_u64().unwrap()).unwrap();
                }
                J::Null
            }
            _ => {
                self.next += 1;
                self.features.insert(self.next, args);
                json!({"feature":self.next,"created_bodies":[format!("Body{}", self.next)]})
            }
        })
    }
    fn read(&self, _: &str) -> R<Option<Vec<u8>>> {
        Ok(None)
    }
    fn write(&mut self, _: &str, _: &[u8]) -> R<()> {
        Err("no files".into())
    }
}
#[test]
fn a_new_wiring_is_built_anew_and_hand_edits_are_kept() {
    let (mut h, mut s) = (Design::default(), State::default());
    let none = json!({});
    for kind in ["exact_box", "output", "exact_sphere"] {
        s.apply(&mut h, "add", &json!({"kind":kind})).unwrap();
    }
    let wire = |from: u64| json!({"from":from,"to":1,"input":"geometry"});
    s.apply(&mut h, "connect", &wire(0)).unwrap();
    s.apply(&mut h, "run", &none).unwrap();

    h.named = true;

    // A new value goes into the same feature.
    let value = json!({"node":0,"input":"height","value":7.});
    s.apply(&mut h, "set", &value).unwrap();
    s.apply(&mut h, "run", &none).unwrap();
    assert_eq!(h.features.keys().collect::<Vec<_>>(), [&1]);
    assert_eq!(h.features[&1]["height"], 7.);

    // Another command can't: the old shape goes and the new one is made.
    s.apply(&mut h, "connect", &wire(2)).unwrap();
    s.apply(&mut h, "run", &none).unwrap();
    assert_eq!(h.features.keys().collect::<Vec<_>>(), [&2]);
    assert!(h.features[&2]["radius"].is_number());

    // A feature the user added, or changed, stops that.
    for change in [3, 2] {
        let kept = h.features.clone();
        h.features.insert(change, json!({"by":"hand"}));
        let edited = h.features.clone();
        s.apply(&mut h, "connect", &wire(0)).unwrap();
        assert!(
            s.apply(&mut h, "run", &none)
                .unwrap_err()
                .contains("手で加えた")
        );
        assert_eq!(h.features, edited);
        s.apply(&mut h, "connect", &wire(2)).unwrap();
        h.features = kept;
    }
}
