//! Straight extrusion only. The expected dimensions come from elementary geometry,
//! not from another NODES extrusion or the production plane fitting routine.
use nodes::engine::Evaluator;
use nodes::model::{Curve, Graph, Mesh, NodeKind, Tree, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

const RECT: [[f64; 3]; 4] = [
    [0., 0., 0.],
    [12., 0., 0.],
    [12., 8., 0.],
    [0., 8., 0.],
];
const TILTED: [[f64; 3]; 4] = [
    [0., 0., 0.],
    [3., 0., 4.],
    [3., 6., 4.],
    [0., 6., 0.],
];
const LINE: [[f64; 3]; 2] = [[0., 0., 0.], [12., 0., 0.]];

fn curve(points: &[[f64; 3]], closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }))
}

fn evaluate(kind: NodeKind, profile: Value, height: f64) -> Result<Value, String> {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Rectangle, [0., 0.]).unwrap();
    // Freeze a literal profile so the expected geometry is independent of
    // Rectangle, Rotate, or any other modelling algorithm.
    graph.bake_node(source, &Tree::single(profile)).unwrap();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), height);
    let target = graph.add(kind, [0., 0.]).unwrap();
    let port = kind.spec().inputs[0].key;
    graph.connect(source, target, port).unwrap();
    graph.connect(number, target, "height").unwrap();
    if kind == NodeKind::Extrude {
        graph
            .node_mut(target)
            .unwrap()
            .params
            .insert("layers".into(), 2.);
    }
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert!(!result.cancelled);
    assert!(result.outputs[&source].is_ok(), "fixture profile failed");
    assert!(result.outputs[&number].is_ok(), "fixture number failed");
    let tree = result.outputs[&target].as_ref().map_err(Clone::clone)?;
    assert_eq!(tree.item_count(), 1, "one extrusion result expected");
    Ok(tree.branches.values().flatten().next().unwrap().clone())
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tolerance,
        "expected {expected}, got {actual} (tolerance {tolerance})"
    );
}

fn point_near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, e) in actual.into_iter().zip(expected) {
        near(a, e, 1e-5);
    }
}

fn bounds(mesh: &Mesh, low: [f64; 3], high: [f64; 3]) {
    assert!(!mesh.vertices.is_empty());
    assert!(!mesh.triangles.is_empty());
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &mesh.vertices {
        for i in 0..3 {
            assert!(p[i].is_finite());
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    point_near(lo, low);
    point_near(hi, high);
}

fn edge_incidence(mesh: &Mesh) -> BTreeMap<(u32, u32), (usize, i32)> {
    let mut edges = BTreeMap::<_, (usize, i32)>::new();
    for &[a, b, c] in &mesh.triangles {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            assert_ne!(u, v);
            assert!((u as usize) < mesh.vertices.len());
            assert!((v as usize) < mesh.vertices.len());
            let entry = edges.entry((u.min(v), u.max(v))).or_default();
            entry.0 += 1;
            entry.1 += if u < v { 1 } else { -1 };
        }
    }
    edges
}

fn signed_volume(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
            (a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.
        })
        .sum()
}

#[test]
fn mesh_closed_rectangle_has_caps_dimensions_and_positive_volume() {
    let Value::Mesh(mesh) = evaluate(NodeKind::Extrude, curve(&RECT, true), 5.).unwrap()
    else {
        panic!("Extrude must return Mesh");
    };
    bounds(&mesh, [0., 0., 0.], [12., 8., 5.]);
    assert!(
        edge_incidence(&mesh)
            .values()
            .all(|edge| *edge == (2, 0))
    );
    near(signed_volume(&mesh), 480., 1e-7);
}

#[test]
fn mesh_rejects_open_tilted_negative_and_zero_inputs() {
    for (profile, height) in [
        (curve(&LINE, false), 5.),
        (curve(&TILTED, true), 5.),
        (curve(&RECT, true), -5.),
        (curve(&RECT, true), 0.),
    ] {
        assert!(evaluate(NodeKind::Extrude, profile, height).is_err());
    }
}

#[test]
fn surface_open_line_is_uncapped_and_translates_along_z() {
    let Value::Surface(surface) =
        evaluate(NodeKind::SurfaceExtrude, curve(&LINE, false), 5.).unwrap()
    else {
        panic!("SurfaceExtrude must return Surface");
    };
    bounds(surface.preview(), [0., 0., 0.], [12., 0., 5.]);
    point_near(
        surface.geometry().evaluate(0.25, 0.75).unwrap().point,
        [3., 0., 3.75],
    );
    assert!(
        edge_incidence(surface.preview())
            .values()
            .any(|edge| edge.0 == 1)
    );
}

#[test]
fn surface_closed_and_tilted_profiles_remain_uncapped_z_sweeps() {
    for (profile, hi) in [(&RECT, [12., 8., 5.]), (&TILTED, [3., 6., 9.])] {
        let Value::Surface(surface) =
            evaluate(NodeKind::SurfaceExtrude, curve(profile, true), 5.).unwrap()
        else {
            panic!("SurfaceExtrude must return Surface");
        };
        bounds(surface.preview(), [0., 0., 0.], hi);
        for u in [0.1, 0.35, 0.6, 0.9] {
            let a = surface.geometry().evaluate(u, 0.).unwrap().point;
            let b = surface.geometry().evaluate(u, 1.).unwrap().point;
            point_near([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [0., 0., 5.]);
        }
        assert!(
            edge_incidence(surface.preview())
                .values()
                .any(|edge| edge.0 == 1)
        );
    }
}

#[test]
fn surface_graph_rejects_nonpositive_height_but_adapter_accepts_negative() {
    for height in [-5., 0.] {
        assert!(evaluate(NodeKind::SurfaceExtrude, curve(&LINE, false), height).is_err());
    }
    // The direct adapter bypasses the graph's numeric-port range check.
    let profile = curve(&LINE, false);
    let negative = Value::Number(-5.);
    let output =
        nodes::surface_nodes::run(NodeKind::SurfaceExtrude, &[&profile, &negative], &|| false)
            .unwrap();
    assert_eq!(output.len(), 1);
    let Value::Surface(surface) = &output[0] else {
        panic!("negative direct extrusion must return Surface");
    };
    bounds(surface.preview(), [0., 0., -5.], [12., 0., 0.]);
    let zero = Value::Number(0.);
    assert!(
        nodes::surface_nodes::run(NodeKind::SurfaceExtrude, &[&profile, &zero], &|| false)
            .is_err()
    );
}

fn exact(profile: &[[f64; 3]], height: f64, low: [f64; 3], high: [f64; 3], volume: f64) {
    let Value::Brep(body) =
        evaluate(NodeKind::ExactExtrude, curve(profile, true), height).unwrap()
    else {
        panic!("ExactExtrude must return Brep");
    };
    assert!(!body.body().is_mesh(), "native body expected");
    assert!(body.native_is_closed());
    assert!(body.mesh_is_watertight());
    assert!(body.is_closed());
    bounds(body.preview(), low, high);
    near(body.volume().unwrap(), volume, volume * 1e-4);
}

#[test]
fn exact_closed_rectangle_supports_positive_and_negative_height() {
    exact(&RECT, 5., [0., 0., 0.], [12., 8., 5.], 480.);
    exact(&RECT, -5., [0., 0., -5.], [12., 8., 0.], 480.);
}

#[test]
fn exact_tilted_rectangle_extrudes_along_its_normal_not_world_z() {
    // First edge is (3,0,4), length 5; the other is (0,6,0).
    // Unit normal (-4/5,0,3/5), signed displacement (+/-10)*normal.
    // Cross-sectional area 30, enclosed volume 300.
    exact(&TILTED, 10., [-8., 0., 0.], [3., 6., 10.], 300.);
    exact(&TILTED, -10., [0., 0., -6.], [11., 6., 4.], 300.);
}

#[test]
fn exact_rejects_open_and_zero_length_extrusion() {
    assert!(evaluate(NodeKind::ExactExtrude, curve(&LINE, false), 5.).is_err());
    assert!(evaluate(NodeKind::ExactExtrude, curve(&RECT, true), 0.).is_err());
}

#[test]
fn no_existing_straight_extrude_node_has_an_arbitrary_direction_input() {
    for kind in [NodeKind::Extrude, NodeKind::SurfaceExtrude, NodeKind::ExactExtrude] {
        let keys: Vec<_> = kind.spec().inputs.iter().map(|input| input.key).collect();
        if kind == NodeKind::Extrude {
            assert_eq!(keys, ["curve", "height", "layers"]);
        } else {
            assert_eq!(keys.len(), 2);
            assert_eq!(keys[1], "height");
        }
    }
}
