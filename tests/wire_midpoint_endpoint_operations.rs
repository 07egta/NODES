//! Independent fixtures for the existing tagged-port operation API.
//! These do not assert that ordinary canvas supports native output IDs.
use nodes::model::{Graph, NodeKind, Value};
use nodes::multi_port::session::PortSession;
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::Project;

fn fixture() -> (PortProject, NodeIdFixture) {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let target = graph.add(NodeKind::Add, [600., 0.]).unwrap();
    for (key, value) in [("x", 2.), ("y", 7.), ("z", 19.)] {
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    let mut project = PortProject::from_legacy(Project::new("wire operations", graph)).unwrap();
    let ids = NodeIdFixture { point, target };
    project.connect(ids.axis(X_PORT), target, "a").unwrap();
    project.connect(ids.axis(Y_PORT), target, "b").unwrap();
    (project, ids)
}

struct NodeIdFixture {
    point: u64,
    target: u64,
}

impl NodeIdFixture {
    fn axis(&self, port: u32) -> PortRef {
        PortRef {
            node: self.point,
            port,
        }
    }
}

fn assert_sum(project: &PortProject, target: u64, expected: f64) {
    let endpoint = PortRef::primary(target);
    let eval = PortEvaluator::default()
        .evaluate(project, &[endpoint], &|| false)
        .unwrap();
    assert_eq!(
        eval.outputs[&endpoint].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(expected)]
    );
}

#[test]
fn typed_replacement_cancel_invalid_and_stale_preserve_exact_other_output() {
    let (doc, ids) = fixture();
    let before = doc.encode().unwrap();
    let mut session = PortSession::open_tagged(&before).unwrap();
    {
        let _cancelled = session.begin_wire(ids.axis(Z_PORT)).unwrap();
    }
    assert_eq!(session.encoded(), before);
    assert!(!session.can_undo());
    let bad = session.begin_wire(PortRef::primary(ids.point)).unwrap();
    assert!(session.finish_wire(bad, ids.target, "b").is_err());
    assert_eq!(session.encoded(), before);
    assert!(!session.can_undo());

    let stale = session.begin_wire(ids.axis(X_PORT)).unwrap();
    let gesture = session.begin_wire(ids.axis(Z_PORT)).unwrap();
    assert!(session.finish_wire(gesture, ids.target, "b").unwrap());
    let after = session.encoded().to_vec();
    let wires = &session.document().wires;
    assert_eq!(wires.len(), 2);
    assert_eq!(wires[0].from, ids.axis(X_PORT));
    assert_eq!(wires[0].input, "a");
    assert_eq!(wires[1].from, ids.axis(Z_PORT));
    assert_eq!(wires[1].input, "b");
    assert_sum(session.document(), ids.target, 21.);
    assert!(session.finish_wire(stale, ids.target, "a").is_err());
    assert_eq!(session.encoded(), after);
    assert!(session.undo().unwrap());
    assert_eq!(session.encoded(), before);
    assert_sum(session.document(), ids.target, 9.);
    assert!(session.redo().unwrap());
    assert_eq!(session.encoded(), after);
}

#[test]
fn staged_typed_midpoint_fixture_preserves_exact_axis_and_unrelated_input() {
    let (doc, ids) = fixture();
    let before = doc.encode().unwrap();
    // This is staging on a fixture copy, not an implemented typed canvas
    // insertion gesture or an additional transaction/history API.
    let mut candidate = doc.clone();
    let inserted = candidate
        .project
        .graph
        .add(NodeKind::Add, [300., 0.])
        .unwrap();
    candidate.connect(ids.axis(Y_PORT), inserted, "b").unwrap();
    candidate
        .replace_input_wire(
            Some(ids.axis(Y_PORT)),
            Some(PortRef::primary(inserted)),
            ids.target,
            "b",
        )
        .unwrap();
    assert_eq!(doc.encode().unwrap(), before);
    assert_eq!(candidate.wires[0].from, ids.axis(X_PORT));
    assert_eq!(candidate.wires[1].from, PortRef::primary(inserted));
    assert_eq!(candidate.wires[2].from, ids.axis(Y_PORT));
    assert_eq!(candidate.wires[2].input, "b");
    let decoded = PortProject::decode(&candidate.encode().unwrap()).unwrap();
    assert_sum(&decoded, ids.target, 9.);
}
