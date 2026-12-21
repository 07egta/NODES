//! Product-level regression for exact ranking of previously generated mesh points.
use nodes::engine::Evaluator;
use nodes::model::{NodeKind, Value};
use nodes::persistence::decode_project;

#[test]
fn thin_disjoint_faces_keep_distance_order_and_first_face_on_true_tie() {
    let graph =
        decode_project(include_bytes!("fixtures/mesh_closest_thin_disjoint.morph")).unwrap();
    let saved = serde_json::to_vec(&graph).unwrap();
    let reopened = decode_project(&saved).unwrap();
    let result = Evaluator::default().evaluate(&reopened.graph, &|| false);
    let h = 2.0_f64.powi(-42);
    for (id, expected) in [
        (13, [6., 0., 0.]),
        (14, [6., 0., 0.]),
        (16, [6., -h, 0.]),
        (17, [6., -h, 0.]),
        (19, [6., 0., 0.]),
        (20, [6., -h, 0.]),
        (22, [6., 0., 0.]),
        (23, [6., 0., 0.]),
        (25, [6., -h, 0.]),
        (26, [6., -h, 0.]),
    ] {
        assert_eq!(reopened.graph.node(id).unwrap().kind, NodeKind::MeshClosest);
        let values = &result.outputs[&id].as_ref().unwrap().branches[&vec![0]];
        assert!(
            matches!(values.as_slice(), [Value::Point(p)] if *p == expected),
            "{id}: {values:?}"
        );
    }
}
