use nodes::engine::Evaluator;
use nodes::model::{NodeKind as K, Value};
use nodes::persistence::decode_project;

#[test]
fn saved_mesh_nearest_distinguishes_gap_edges_regardless_of_face_order() {
    let p = decode_project(include_bytes!("fixtures/mesh_closest_normal_offset.morph")).unwrap();
    let r = Evaluator::default().evaluate(&p.graph, &|| false);
    for (id, expected) in [
        (13, [0.001, 0., 0.]), // Far, left triangle enumerated first
        (14, [0.001, 0., 0.]), // Far, right triangle enumerated first
        (16, [0.001, 0., 0.]), // Near control
        (18, [0., 0., 0.]),    // True tie selects the first triangle
        (19, [0.001, 0., 0.]), // True tie in the opposite order
    ] {
        assert_eq!(p.graph.node(id).unwrap().kind, K::MeshClosest);
        let v = &r.outputs[&id].as_ref().unwrap().branches[&vec![0]];
        assert!(
            matches!(v.as_slice(), [Value::Point(point)] if *point == expected),
            "{id}: {v:?}"
        );
    }
}
