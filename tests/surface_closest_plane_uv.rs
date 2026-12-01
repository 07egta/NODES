use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};

fn add_node(g: &mut Graph, kind: K, params: &[(&str, f64)]) -> NodeId {
    let id = g.add(kind, [0.; 2]).unwrap();
    for &(key, value) in params {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn assert_case(point: [f64; 3], uv: [f64; 2], xyz: [f64; 3]) {
    let mut g = Graph::default();
    let plane = add_node(&mut g, K::PlaneSurface, &[("width", 20.), ("depth", 10.)]);
    let input = add_node(
        &mut g,
        K::Point,
        &[("x", point[0]), ("y", point[1]), ("z", point[2])],
    );
    let uv_node = add_node(&mut g, K::SurfaceClosestUv, &[]);
    let xyz_node = add_node(&mut g, K::SurfaceClosestPoint, &[]);
    for id in [uv_node, xyz_node] {
        g.connect(plane, id, "surface").unwrap();
        g.connect(input, id, "point").unwrap();
    }
    let data = serde_json::to_vec(&Project::new("Plane closest UV QA", g)).unwrap();
    let graph = decode_project(&data).unwrap().graph;
    let r = Evaluator::default().evaluate(&graph, &|| false);
    let branch = |id| &r.outputs[&id].as_ref().unwrap().branches[&vec![0]];
    let measured = branch(uv_node);
    assert_eq!(measured.len(), 2);
    for (v, expected) in measured.iter().zip(uv) {
        assert!(
            (v.number().unwrap() - expected).abs() < 1e-13,
            "{v:?} vs {expected}"
        );
    }
    let [Value::Point(p)] = branch(xyz_node).as_slice() else {
        panic!("expected one XYZ point");
    };
    for (v, expected) in p.iter().zip(xyz) {
        assert!((v - expected).abs() < 1e-13);
    }
}

#[test]
fn saved_plane_closest_uv_invariant_along_normal() {
    for z in [0., 10., -25., 100_000.] {
        assert_case([1.37, -2.83, z], [0.5685, 0.217], [1.37, -2.83, 0.]);
    }
}

#[test]
fn saved_plane_closest_uv_clamps_to_edges_and_corners() {
    assert_case([13., -2.83, 10.], [1., 0.217], [10., -2.83, 0.]);
    assert_case([-13., 8., 10.], [0., 1.], [-10., 5., 0.]);
}
