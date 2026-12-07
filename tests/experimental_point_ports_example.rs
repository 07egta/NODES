use nodes::{
    engine::Evaluator,
    multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Z_PORT},
    persistence,
};

#[test]
fn sample_has_two_independent_point_outputs_and_can_open_as_a_normal_copy() {
    let sample = include_bytes!("../examples/experimental/point-ports-v2.json");
    let doc = PortProject::decode(sample).unwrap();
    assert!(persistence::decode_project(sample).is_err());
    let x = PortRef {
        node: 0,
        port: X_PORT,
    };
    let z = PortRef {
        node: 0,
        port: Z_PORT,
    };
    let a = PortRef::primary(1);
    let b = PortRef::primary(2);
    assert_eq!(doc.wires.len(), 2);
    assert_eq!(
        (
            doc.wires[0].from,
            doc.wires[0].to,
            doc.wires[0].input.as_str()
        ),
        (x, 1, "a")
    );
    assert_eq!(
        (
            doc.wires[1].from,
            doc.wires[1].to,
            doc.wires[1].input.as_str()
        ),
        (z, 2, "a")
    );
    let wanted = [x, z, a, b];
    let out = PortEvaluator::default()
        .evaluate_safe(&doc, &wanted, &|| false)
        .unwrap();
    assert!(!out.cancelled);
    let numbers = wanted.map(|p| {
        out.outputs[&p]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap()
            .number()
            .unwrap()
    });
    assert_eq!(numbers, [2., 19., 102., 219.]);

    let ordinary = doc.materialize_point_ports_for_legacy_copy().unwrap();
    let bytes = persistence::encode_normal_copy(&ordinary).unwrap();
    let ordinary = persistence::decode_project(&bytes).unwrap();
    let result = Evaluator::default().evaluate(&ordinary.graph, &|| false);
    let sums = [1, 2].map(|id| {
        result.outputs[&id]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap()
            .number()
            .unwrap()
    });
    assert_eq!(sums, [102., 219.]);
}
