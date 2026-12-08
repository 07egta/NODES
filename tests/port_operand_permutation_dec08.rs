//! Fixed-topology routing oracle for noncommutative input slots.
//! Deliberately uses the tagged public API, not the native evaluator drafts.
//! Every expected number is independent of the connection order and evaluator.

use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluation, PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::Project;

fn point(graph: &mut Graph, xyz: [f64; 3]) -> NodeId {
    let id = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let node = graph.node_mut(id).unwrap();
    for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
        node.params.insert(key.into(), value);
    }
    id
}

fn axis(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn assert_number(out: &PortEvaluation, endpoint: PortRef, expected: f64) {
    let actual = out.outputs.get(&endpoint).unwrap().as_ref().unwrap();
    assert_eq!(actual, &Tree::single(Value::Number(expected)), "{endpoint:?}");
}

#[test]
fn consumer_operand_slots_do_not_depend_on_wire_registration_order() {
    let mut graph = Graph::default();
    let p = point(&mut graph, [13., -5., 71.]);
    let q = point(&mut graph, [-29., 37., -83.]);
    let xy = graph.add(NodeKind::Subtract, [200., 0.]).unwrap();
    let yx = graph.add(NodeKind::Subtract, [200., 150.]).unwrap();
    let qx = graph.add(NodeKind::Subtract, [200., 300.]).unwrap();

    let x = axis(p, X_PORT);
    let y = axis(p, Y_PORT);
    let z = axis(p, Z_PORT);
    let other_x = axis(q, X_PORT);
    let other_y = axis(q, Y_PORT);
    let other_z = axis(q, Z_PORT);
    assert_eq!(x.port, other_x.port);
    assert_ne!(x, other_x);

    // X fans out three ways, including to both A and B input slots.
    // X and Y from the same producer simultaneously feed two distinct sinks;
    // the third sink distinguishes equal port IDs on different producers.
    let routes = [
        (x, xy, "a"),
        (y, xy, "b"),
        (y, yx, "a"),
        (x, yx, "b"),
        (other_x, qx, "a"),
        (x, qx, "b"),
    ];

    for reverse in [false, true] {
        for offset in 0..routes.len() {
            let mut ordered = routes;
            if reverse {
                ordered.reverse();
            }
            ordered.rotate_left(offset);
            let mut project =
                PortProject::from_legacy(Project::new("operand permutation", graph.clone()))
                    .unwrap();
            for (source, sink, input) in ordered {
                project.connect(source, sink, input).unwrap();
            }
            assert_eq!(project.wires.len(), routes.len());
            let mut evaluator = PortEvaluator::default();

            let check = |out: &PortEvaluation| {
                assert!(!out.cancelled);
                for (endpoint, expected) in [
                    (x, 13.),
                    (y, -5.),
                    (other_x, -29.),
                    (PortRef::primary(xy), 18.),
                    (PortRef::primary(yx), -18.),
                    (PortRef::primary(qx), -42.),
                ] {
                    assert_number(out, endpoint, expected);
                }
                assert!(!out.outputs.contains_key(&other_y));
                assert!(!out.outputs.contains_key(&other_z));
            };

            let cold = evaluator.evaluate_safe(&project, &[], &|| false).unwrap();
            check(&cold);
            assert!(!cold.outputs.contains_key(&z));

            // An unwired endpoint is absent unless explicitly requested.
            // Requesting it cannot retarget any of the six authored wires.
            let demanded = evaluator
                .evaluate_safe(&project, &[z, z], &|| false)
                .unwrap();
            check(&demanded);
            assert_number(&demanded, z, 71.);

            let warm = evaluator.evaluate_safe(&project, &[], &|| false).unwrap();
            check(&warm);
            assert!(!warm.outputs.contains_key(&z));
            assert_eq!(project.wires.len(), routes.len());
            assert_eq!(project.project.graph.nodes.len(), 5);
        }
    }
}
