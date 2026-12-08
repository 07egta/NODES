//! Mesh Ray node-specific analytic contracts, not a Rhino/GH runtime capture.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use nodes::engine::Evaluator;
use nodes::gh_params_mesh;
use nodes::model::{Graph, Mesh, NodeId, NodeKind as K, Tree, Value};
use std::sync::Arc;

const TOL: f64 = 1e-8;

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() <= TOL, "{actual} != {expected}");
}

fn layers(heights: &[f64]) -> Value {
    let mut mesh = Mesh {
        vertices: Vec::new(),
        triangles: Vec::new(),
    };
    for &z in heights {
        let i = mesh.vertices.len() as u32;
        mesh.vertices
            .extend([[-20., -20., z], [20., -20., z], [0., 20., z]]);
        mesh.triangles.push([i, i + 1, i + 2]);
    }
    Value::Mesh(Arc::new(mesh))
}

fn run(mesh: &Value, origin: [f64; 3], direction: [f64; 3]) -> Result<Vec<Value>, String> {
    gh_params_mesh::run_item(
        K::MeshRayHits,
        &[mesh, &Value::Point(origin), &Value::Point(direction)],
        &|| false,
    )
}

fn expect(values: &[Value], points: &[[f64; 3]]) {
    assert_eq!(values.len(), points.len(), "{values:?}");
    for (value, expected) in values.iter().zip(points) {
        let Value::Point(actual) = value else {
            panic!("expected point, got {value:?}");
        };
        for (&a, &b) in actual.iter().zip(expected) {
            near(a, b);
        }
    }
}

#[test]
fn oblique_hits_distinguish_world_distance_from_raw_ray_parameter() {
    // Original triangle IDs: z=8 -> 0, z=-4 -> 1, z=4 -> 2.
    // R(s) = s * (3,0,4); first forward hit is (3,0,4).
    // This mathematical parameter is not a captured GH2 Rt value.
    let mesh = layers(&[8., -4., 4.]);
    let points = [[3., 0., 4.], [6., 0., 8.]];
    for scale in [0.25, 1., 2.] {
        let direction = [3. * scale, 0., 4. * scale];
        let out = run(&mesh, [0.; 3], direction).unwrap();
        expect(&out, &points);
        for (i, value) in out.iter().enumerate() {
            let Value::Point(p) = value else {
                panic!("expected a point");
            };
            let ordinal = (i + 1) as f64;
            near(p[0].hypot(p[2]), 5. * ordinal);
            near(p[2] / direction[2], ordinal / scale);
        }
    }
    let reversed = run(&mesh, [0.; 3], [-3., 0., -4.]).unwrap();
    expect(&reversed, &[[-3., 0., -4.]]);
}

#[test]
fn shared_edge_vertex_and_naked_edge_are_one_geometric_hit() {
    let mut mesh = Mesh {
        vertices: vec![[0., 0., 2.], [2., 0., 2.], [2., 2., 2.], [0., 2., 2.]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    };
    for _ in 0..2 {
        let value = Value::Mesh(Arc::new(mesh.clone()));
        for [x, y] in [[1., 1.], [0., 0.], [0., 1.], [1.5, 0.5]] {
            let out = run(&value, [x, y, 0.], [0., 0., 2.]).unwrap();
            expect(&out, &[[x, y, 2.]]);
        }
        assert!(
            run(&value, [2.001, 1., 0.], [0., 0., 2.])
                .unwrap()
                .is_empty()
        );
        // Origin hit is not a miss or a negative parameter.
        expect(
            &run(&value, [1., 1., 2.], [0., 0., -2.]).unwrap(),
            &[[1., 1., 2.]],
        );
        mesh.triangles.reverse();
        for tri in &mut mesh.triangles {
            tri.swap(1, 2);
        }
    }
}

#[test]
fn valid_miss_is_distinct_from_invalid_direction_and_input() {
    let mesh = layers(&[4.]);
    let origin = Value::Point([0.; 3]);
    let up = Value::Point([0., 0., 1.]);
    expect(
        &run(&mesh, [0.; 3], [0., 0., 1.]).unwrap(),
        &[[0., 0., 4.]],
    );
    for direction in [[0., 0., -1.], [1., 0., 0.]] {
        assert!(run(&mesh, [0.; 3], direction).unwrap().is_empty());
    }
    // The tiny nonzero vector is below this node's current EPS threshold.
    // Do not generalize that threshold to Grasshopper.
    for direction in [
        [0.; 3],
        [-0., 0., -0.],
        [0., 0., 1e-13],
        [0., f64::NAN, 1.],
        [0., 0., f64::INFINITY],
    ] {
        assert!(run(&mesh, [0.; 3], direction).is_err());
    }
    let wrong_type = Value::Number(1.);
    for args in [
        [&mesh, &origin, &wrong_type],
        [&wrong_type, &origin, &up],
    ] {
        assert!(gh_params_mesh::run_item(K::MeshRayHits, &args, &|| false).is_err());
    }
    assert!(gh_params_mesh::run_item(K::MeshRayHits, &[&mesh, &origin], &|| false).is_err());
    assert!(gh_params_mesh::run_item(K::MeshRayHits, &[&mesh, &origin, &up], &|| true).is_err());
}

fn add_point(graph: &mut Graph, point: [f64; 3]) -> NodeId {
    let id = graph.add(K::Point, [0., 0.]).unwrap();
    set_point(graph, id, point);
    id
}

fn set_point(graph: &mut Graph, id: NodeId, point: [f64; 3]) {
    for (key, value) in ["x", "y", "z"].into_iter().zip(point) {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
}

#[test]
fn graph_recomputes_hit_miss_error_and_recovery_without_stale_points() {
    let mut graph = Graph::default();
    let mesh = graph.add(K::ParamMesh, [0., 0.]).unwrap();
    graph.bake_node(mesh, &Tree::single(layers(&[8., 4.]))).unwrap();
    let origin = add_point(&mut graph, [0.; 3]);
    let direction = add_point(&mut graph, [3., 0., 4.]);
    let ray = graph.add(K::MeshRayHits, [200., 0.]).unwrap();
    for (source, key) in [(mesh, "mesh"), (origin, "origin"), (direction, "direction")] {
        graph.connect(source, ray, key).unwrap();
    }
    let mut evaluator = Evaluator::default();
    for (dir, expected) in [
        ([3., 0., 4.], Some(vec![[3., 0., 4.], [6., 0., 8.]])),
        ([0., 0., -1.], Some(vec![])),
        ([0.; 3], None),
        ([0., 0., 2.], Some(vec![[0., 0., 4.], [0., 0., 8.]])),
    ] {
        set_point(&mut graph, direction, dir);
        let evaluation = evaluator.evaluate(&graph, &|| false);
        assert!(!evaluation.cancelled);
        let result = &evaluation.outputs[&ray];
        if let Some(expected) = expected {
            let tree = result.as_ref().unwrap();
            let points: Vec<Value> = tree.branches.values().flatten().cloned().collect();
            expect(&points, &expected);
        } else {
            assert!(result.is_err());
        }
    }
}

#[test]
#[ignore = "known distance-relative deduplication limitation; shared ray kernel out of scope"]
fn distant_distinct_sheets_should_not_be_merged() {
    // Separation 0.25 is many ULPs here, but the current dedup threshold
    // grows to about 0.5 at a distance of 5e8. Do not bless a merged result.
    let mesh = layers(&[0., 0.25]);
    let out = run(&mesh, [0., 0., -5e8], [0., 0., 1.]).unwrap();
    expect(&out, &[[0., 0., 0.], [0., 0., 0.25]]);
}
