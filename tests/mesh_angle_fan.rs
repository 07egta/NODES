use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind as K};
use nodes::persistence::{Project, decode_project};
use std::f64::consts::PI;

fn node(g: &mut Graph, kind: K) -> NodeId {
    g.add(kind, [0.; 2]).unwrap()
}

fn tri(g: &mut Graph, points: [[f64; 3]; 3]) -> NodeId {
    let face = node(g, K::MeshTriangleFrom3);
    for (xyz, key) in points.into_iter().zip(["a", "b", "c"]) {
        let pt = node(g, K::Point);
        for (axis, v) in ["x", "y", "z"].into_iter().zip(xyz) {
            g.node_mut(pt).unwrap().params.insert(axis.into(), v);
        }
        g.connect(pt, face, key).unwrap();
    }
    face
}

#[test]
fn saved_bow_tie_vertex_is_not_assigned_a_curvature() {
    let mut g = Graph::default();
    let a = tri(&mut g, [[0., 0., 0.], [10., 0., 0.], [10., 10., 0.]]);
    let b = tri(&mut g, [[0., 0., 0.], [-10., 0., 0.], [-10., -10., 0.]]);
    let list = node(&mut g, K::MergeTree);
    g.connect(a, list, "a").unwrap();
    g.connect(b, list, "b").unwrap();
    let merged = node(&mut g, K::Merge);
    g.connect(list, merged, "geometry").unwrap();
    let weld = node(&mut g, K::MeshWeldExact);
    g.connect(merged, weld, "mesh").unwrap();
    let audit = node(&mut g, K::MeshAudit);
    g.connect(weld, audit, "mesh").unwrap();
    let pinched_defect = node(&mut g, K::MeshAngleDefect);
    g.connect(weld, pinched_defect, "mesh").unwrap();
    let separate_defect = node(&mut g, K::MeshAngleDefect);
    g.connect(merged, separate_defect, "mesh").unwrap();

    let data = serde_json::to_vec(&Project::new("Pinched angle-fan QA", g)).unwrap();
    let graph = decode_project(&data).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let audit = &result.outputs[&audit].as_ref().unwrap().branches[&vec![0]];
    assert_eq!(audit[1].number().unwrap(), 0.); // All edges are manifold.
    assert_eq!(audit[3].number().unwrap(), 1.); // The welded vertex is not.
    assert!(
        result.outputs[&pinched_defect]
            .as_ref()
            .unwrap_err()
            .contains("多様体")
    );
    let regular = &result.outputs[&separate_defect].as_ref().unwrap().branches[&vec![0]];
    assert_eq!(regular.len(), 6);
    assert!(
        (regular
            .iter()
            .map(|value| value.number().unwrap())
            .sum::<f64>()
            - 4. * PI)
            .abs()
            < 1e-12
    );
}

#[test]
fn ordinary_closed_box_keeps_eight_angle_defects_and_4pi_total() {
    let mut g = Graph::default();
    let cube = node(&mut g, K::Box);
    let defect = node(&mut g, K::MeshAngleDefect);
    g.connect(cube, defect, "mesh").unwrap();
    let r = Evaluator::default().evaluate(&g, &|| false);
    let out = &r.outputs[&defect].as_ref().unwrap().branches[&vec![0]];
    assert_eq!(out.len(), 8);
    assert!(
        out.iter()
            .all(|v| (v.number().unwrap() - PI * 0.5).abs() < 1e-12)
    );
}
