use nodes::engine::Evaluator;
use nodes::gh_params_mesh::run_item;
use nodes::model::{Graph, Mesh, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

fn point(g: &mut Graph, xyz: [f64; 3]) -> u64 {
    let id = g.add(K::Point, [0.; 2]).unwrap();
    for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

#[test]
fn saved_cube_sections_through_mesh_vertices_have_no_zero_edges() {
    let mut g = Graph::default();
    let box_id = g.add(K::Box, [0.; 2]).unwrap();
    for key in ["width", "depth", "height"] {
        g.node_mut(box_id).unwrap().params.insert(key.into(), 10.);
    }
    let origin = point(&mut g, [0.; 3]);
    let mut cases = Vec::new();
    for (normal, perimeter) in [
        ([1., -1., 0.], 20. + 2. * 200.0_f64.sqrt()),
        ([-1., 1., 0.], 20. + 2. * 200.0_f64.sqrt()),
        ([1., 1., 1.], 3. * 200.0_f64.sqrt()),
        ([-1., -1., -1.], 3. * 200.0_f64.sqrt()),
        ([1., 0., 0.], 40.),
    ] {
        let normal_id = point(&mut g, normal);
        let section = g.add(K::MeshPlaneSection, [0.; 2]).unwrap();
        g.connect(box_id, section, "mesh").unwrap();
        g.connect(origin, section, "origin").unwrap();
        g.connect(normal_id, section, "normal").unwrap();
        cases.push((section, perimeter));
    }
    let bytes = serde_json::to_vec(&Project::new("Box sections", g)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let eval = Evaluator::default().evaluate(&graph, &|| false);
    for (section, perimeter) in cases {
        let output = &eval.outputs[&section].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(output.len(), 1);
        let Value::Curve(c) = &output[0] else {
            panic!("expected a closed section")
        };
        assert!(c.closed);
        let edges =
            nodes::gh_curve_surface::run_item(K::CurveSegmentLengths, &[&output[0]], &|| false)
                .unwrap();
        let lengths: Vec<_> = edges.iter().map(|v| v.number().unwrap()).collect();
        assert!(lengths.iter().all(|&l| l > 1e-9), "{lengths:?}");
        assert!((lengths.iter().sum::<f64>() - perimeter).abs() < 1e-10);
    }
}

#[test]
fn shared_on_plane_mesh_edge_is_returned_only_once() {
    let mesh = Value::Mesh(Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [0., 1., 0.], [-1., 0., 0.], [-1., 1., 1.]],
        triangles: vec![[0, 1, 2], [1, 0, 3]],
    }));
    let result = run_item(
        K::MeshPlaneSection,
        &[&mesh, &Value::Point([0.; 3]), &Value::Point([1., 0., 0.])],
        &|| false,
    )
    .unwrap();
    assert_eq!(result.len(), 1);
    let Value::Curve(c) = &result[0] else {
        panic!("expected section line");
    };
    assert!(!c.closed);
    assert_eq!(c.points.len(), 2);
    assert!(c.points.contains(&[0.; 3]));
    assert!(c.points.contains(&[0., 1., 0.]));
}
