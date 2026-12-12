//! Native persistence boundary: wired defaults must remain available after reopening.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, Wire, declared_outputs};
use nodes::persistence::{self, Project};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const POINT: NodeId = 41;
const DIFFERENCE: NodeId = 42;
const FANOUT: NodeId = 43;
const X: PortRef = PortRef {
    node: POINT,
    port: 1,
};
const Y: PortRef = PortRef {
    node: POINT,
    port: 2,
};
const Z: PortRef = PortRef {
    node: POINT,
    port: 3,
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-native-dormant-input-{}-{n}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("scratch directory: {e}"),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn expected_wires() -> [Wire; 3] {
    [
        Wire {
            from: Y,
            to: DIFFERENCE,
            input: "b".into(),
        },
        Wire {
            from: X,
            to: FANOUT,
            input: "a".into(),
        },
        Wire {
            from: X,
            to: DIFFERENCE,
            input: "a".into(),
        },
    ]
}

fn fixture() -> PortProject {
    let mut graph = Graph {
        next_id: POINT,
        ..Graph::default()
    };
    assert_eq!(graph.add(NodeKind::Point, [0., 0.]).unwrap(), POINT);
    assert_eq!(
        graph.add(NodeKind::Subtract, [800., 0.]).unwrap(),
        DIFFERENCE
    );
    assert_eq!(graph.add(NodeKind::Add, [800., 240.]).unwrap(), FANOUT);
    for (id, key, value) in [
        (POINT, "x", 11.),
        (POINT, "y", -7.),
        (POINT, "z", 29.),
        (DIFFERENCE, "a", 123.25),
        (DIFFERENCE, "b", -37.5),
        (FANOUT, "a", 7.5),
        (FANOUT, "b", -0.0),
    ] {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    let mut doc = PortProject::from_legacy(Project::new("休眠入力", graph)).unwrap();
    // Deliberately connect out of input declaration order. X fans out; Z and
    // the primary point output have no wires. The defaults are not the results.
    doc.connect(Y, DIFFERENCE, "b").unwrap();
    doc.connect(X, FANOUT, "a").unwrap();
    doc.connect(X, DIFFERENCE, "a").unwrap();
    doc
}

fn check_defaults(graph: &Graph) {
    for (id, key, expected) in [
        (POINT, "x", 11.0_f64),
        (POINT, "y", -7.),
        (POINT, "z", 29.),
        (DIFFERENCE, "a", 123.25),
        (DIFFERENCE, "b", -37.5),
        (FANOUT, "a", 7.5),
        (FANOUT, "b", -0.0),
    ] {
        assert_eq!(
            graph.node(id).unwrap().params[key].to_bits(),
            expected.to_bits(),
            "stored default {id}:{key}"
        );
    }
}

fn check_number(tree: &Tree, expected: f64) {
    let values: Vec<_> = tree
        .branches
        .values()
        .flatten()
        .map(|value| value.number().unwrap())
        .collect();
    assert_eq!(values, [expected]);
}

fn check_tagged(doc: &PortProject, difference: f64, fanout: f64) {
    let before = doc.encode().unwrap();
    let result = PortEvaluator::default()
        .evaluate(doc, &[X, Y, Z], &|| false)
        .unwrap();
    assert!(!result.cancelled);
    for (port, value) in [
        (X, 11.),
        (Y, -7.),
        (Z, 29.),
        (PortRef::primary(DIFFERENCE), difference),
        (PortRef::primary(FANOUT), fanout),
    ] {
        check_number(result.outputs[&port].as_ref().unwrap(), value);
    }
    // Observing an unused output cannot turn it into a persisted connection.
    assert_eq!(doc.encode().unwrap(), before);
    check_defaults(&doc.project.graph);
}

fn check_ordinary(doc: &Project, difference: f64, fanout: f64) {
    let result = Evaluator::default().evaluate(&doc.graph, &|| false);
    for (id, value) in [(DIFFERENCE, difference), (FANOUT, fanout)] {
        check_number(result.outputs[&id].as_ref().unwrap(), value);
    }
    check_defaults(&doc.graph);
}

#[test]
fn tagged_reopen_preserves_endpoints_and_dormant_defaults_after_disconnect() {
    let scratch = Scratch::new();
    let first = scratch.0.join("first.morph");
    let second = scratch.0.join("second.morph");
    let original = fixture();
    let bytes = original.encode().unwrap();
    fs::write(&first, &bytes).unwrap();

    let mut reopened = PortProject::load_tagged(&first).unwrap();
    assert_eq!(reopened, original);
    assert_eq!(reopened.wires, expected_wires());
    assert_eq!(reopened.encode().unwrap(), bytes);
    let output_ids: Vec<_> = declared_outputs(reopened.project.graph.node(POINT).unwrap().kind)
        .into_iter()
        .map(|port| port.id)
        .collect();
    assert_eq!(output_ids, [0, 1, 2, 3]);
    assert_eq!(reopened.project.graph.nodes.len(), 3);
    assert_eq!(reopened.project.graph.next_id, 44);
    assert!(
        reopened
            .project
            .graph
            .nodes
            .iter()
            .all(|n| n.inputs.is_empty())
    );
    check_tagged(&original, 18., 11.);
    check_tagged(&reopened, 18., 11.);

    // The ordinary reader must refuse the tagged envelope, not drop its wires.
    assert!(persistence::load(&first).is_err());
    assert!(reopened.to_legacy().is_err());

    assert!(
        reopened
            .replace_input_wire(Some(Y), None, DIFFERENCE, "b")
            .unwrap()
    );
    check_tagged(&reopened, 48.5, 11.);
    let edited_bytes = reopened.encode().unwrap();
    fs::write(&second, &edited_bytes).unwrap();
    let mut edited = PortProject::load_tagged(&second).unwrap();
    assert_eq!(edited.encode().unwrap(), edited_bytes);
    assert_eq!(edited.wires, expected_wires()[1..]);
    check_tagged(&edited, 48.5, 11.);

    assert!(
        edited
            .replace_input_wire(Some(X), None, DIFFERENCE, "a")
            .unwrap()
    );
    check_tagged(&edited, 160.75, 11.);
    assert!(
        edited
            .replace_input_wire(Some(X), None, FANOUT, "a")
            .unwrap()
    );
    check_tagged(&edited, 160.75, 7.5);
    assert!(edited.wires.is_empty());
    let legacy = edited.to_legacy().unwrap();
    assert_eq!(legacy.graph.nodes.len(), 3);
    check_ordinary(&legacy, 160.75, 7.5);
    assert_eq!(fs::read(&first).unwrap(), bytes);
    assert_eq!(fs::read(&second).unwrap(), edited_bytes);
}

#[test]
fn ordinary_copy_saves_only_connected_adapters_and_keeps_wired_defaults() {
    let scratch = Scratch::new();
    let path = scratch.0.join("ordinary.morph");
    let tagged = fixture();
    let original = tagged.encode().unwrap();
    let copy = tagged.materialize_point_ports_for_legacy_copy().unwrap();
    persistence::save(&path, &copy).unwrap();
    let mut reopened = persistence::load(&path).unwrap();
    assert_eq!(copy, reopened);

    // A real v1 save/load keeps two editable adapters, not four named ports.
    assert_eq!(reopened.graph.nodes.len(), 5);
    let difference = reopened.graph.node(DIFFERENCE).unwrap();
    let x = difference.inputs["a"];
    let y = difference.inputs["b"];
    assert_ne!(x, y);
    assert_eq!(reopened.graph.node(FANOUT).unwrap().inputs["a"], x);
    for (id, axis) in [(x, 0.), (y, 1.)] {
        let adapter = reopened.graph.node(id).unwrap();
        assert_eq!(adapter.kind, NodeKind::PointComponent);
        assert_eq!(adapter.params["axis"], axis);
        assert_eq!(adapter.inputs["point"], POINT);
    }
    assert!(
        !reopened
            .graph
            .node(FANOUT)
            .unwrap()
            .inputs
            .contains_key("b")
    );
    check_ordinary(&reopened, 18., 11.);

    reopened.graph.disconnect(DIFFERENCE, "b");
    check_ordinary(&reopened, 48.5, 11.);
    reopened.graph.disconnect(DIFFERENCE, "a");
    check_ordinary(&reopened, 160.75, 11.);
    reopened.graph.disconnect(FANOUT, "a");
    check_ordinary(&reopened, 160.75, 7.5);
    persistence::save(&path, &reopened).unwrap();
    let final_copy = persistence::load(&path).unwrap();
    assert_eq!(final_copy, reopened);
    check_ordinary(&final_copy, 160.75, 7.5);
    assert_eq!(tagged.encode().unwrap(), original);
}
