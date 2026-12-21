//! Independent regression fixtures for the existing uniform Scale node.
//! Starting main: 17c6d2c9d4a3847c32e60f77587e8eaff6215978.
//!
//! Current Scale: world-origin pivot, absolute factor inclusive 0.01..=100.
//! Since #896 (merged as #2157) a negative factor in that range mirrors
//! through the origin; zero, tiny and oversized factors must fail safely.
//! This test intentionally makes no production, Mirror or shared transform
//! changes.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Value};

fn add(graph: &mut Graph, kind: NodeKind, params: &[(&str, f64)]) -> NodeId {
    let id = graph.add(kind, [0., 0.]).unwrap();
    for &(key, value) in params {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn connect_scale(graph: &mut Graph, source: NodeId, factor: f64) -> NodeId {
    let id = add(graph, NodeKind::Scale, &[("factor", factor)]);
    graph.connect(source, id, "geometry").unwrap();
    id
}

fn output(e: &Evaluation, id: NodeId) -> &Value {
    let tree = e.outputs[&id].as_ref().unwrap();
    assert_eq!(tree.item_count(), 1);
    tree.branches.values().flatten().next().unwrap()
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-9 * expected.abs().max(1.),
        "{actual} != {expected}"
    );
}

fn near_point(actual: [f64; 3], expected: [f64; 3]) {
    for (a, b) in actual.into_iter().zip(expected) {
        near(a, b);
    }
}

fn point(e: &Evaluation, id: NodeId) -> [f64; 3] {
    let Value::Point(p) = output(e, id) else {
        panic!("expected point");
    };
    *p
}

fn mesh(e: &Evaluation, id: NodeId) -> &Mesh {
    let Value::Mesh(m) = output(e, id) else {
        panic!("expected mesh");
    };
    m
}

fn mesh_bounds(mesh: &Mesh) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &mesh.vertices {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn signed_volume(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|tri| {
            let [a, b, c] = tri.map(|index| mesh.vertices[index as usize]);
            dot(a, cross(b, c)) / 6.
        })
        .sum()
}

#[test]
fn positive_factors_keep_origin_and_scale_off_origin_points() {
    let mut graph = Graph::default();
    let origin = add(&mut graph, NodeKind::Point, &[]);
    let source = add(
        &mut graph,
        NodeKind::Point,
        &[("x", -4.), ("y", 6.), ("z", 8.)],
    );
    let mut cases = Vec::new();
    for factor in [0.01, 0.5, 1., 2., 100.] {
        let scaled = connect_scale(&mut graph, source, factor);
        let fixed_origin = connect_scale(&mut graph, origin, factor);
        cases.push((scaled, fixed_origin, factor));
    }
    let e = Evaluator::default().evaluate(&graph, &|| false);
    near_point(point(&e, source), [-4., 6., 8.]);
    for (scaled, fixed, factor) in cases {
        near_point(point(&e, scaled), [-4. * factor, 6. * factor, 8. * factor]);
        near_point(point(&e, fixed), [0., 0., 0.]);
    }
}

#[test]
fn direct_and_wired_factors_agree_with_inverse_roundtrip() {
    let mut graph = Graph::default();
    let p = add(
        &mut graph,
        NodeKind::Point,
        &[("x", 3.), ("y", -5.), ("z", 7.)],
    );
    let direct = connect_scale(&mut graph, p, 2.);
    let wired = connect_scale(&mut graph, p, 1.);
    let number = add(&mut graph, NodeKind::Number, &[("value", 2.)]);
    graph.connect(number, wired, "factor").unwrap();
    let recovered = connect_scale(&mut graph, direct, 0.5);
    let e = Evaluator::default().evaluate(&graph, &|| false);
    near_point(point(&e, direct), [6., -10., 14.]);
    near_point(point(&e, wired), point(&e, direct));
    near_point(point(&e, recovered), [3., -5., 7.]);
}

#[test]
fn translated_exact_circle_preserves_basis_and_dimension() {
    let mut graph = Graph::default();
    let circle = add(
        &mut graph,
        NodeKind::Circle,
        &[("radius", 2.), ("segments", 16.)],
    );
    let moved = add(
        &mut graph,
        NodeKind::Move,
        &[("x", 3.), ("y", -4.), ("z", 5.)],
    );
    graph.connect(circle, moved, "geometry").unwrap();
    let scaled = connect_scale(&mut graph, moved, 2.);
    let e = Evaluator::default().evaluate(&graph, &|| false);
    let (Value::Curve(before), Value::Curve(after)) = (output(&e, moved), output(&e, scaled))
    else {
        panic!("expected curves");
    };
    assert!(before.closed && after.closed);
    assert_eq!(before.points.len(), after.points.len());
    let exact_before = before.geometry.as_ref().expect("exact source missing");
    let exact_after = after.geometry.as_ref().expect("exact scaling lost");
    assert_eq!(exact_before.domain(), exact_after.domain());
    for (a, b) in before.points.iter().zip(&after.points) {
        near_point(*b, [2. * a[0], 2. * a[1], 2. * a[2]]);
    }
    for i in 0..=64 {
        let t = f64::from(i) / 64.;
        let a = exact_before.point(t).unwrap();
        let b = exact_after.point(t).unwrap();
        near_point(b, [2. * a[0], 2. * a[1], 2. * a[2]]);
        near((b[0] - 6.).hypot(b[1] + 8.), 4.);
        near(b[2], 10.);
    }
}

#[test]
fn translated_closed_mesh_dimensions_volume_and_winding() {
    let mut graph = Graph::default();
    let source = add(
        &mut graph,
        NodeKind::Box,
        &[("width", 4.), ("depth", 6.), ("height", 8.)],
    );
    let moved = add(
        &mut graph,
        NodeKind::Move,
        &[("x", -3.), ("y", 5.), ("z", -2.)],
    );
    graph.connect(source, moved, "geometry").unwrap();
    let scaled = connect_scale(&mut graph, moved, 2.);
    let e = Evaluator::default().evaluate(&graph, &|| false);
    let a = mesh(&e, moved);
    let b = mesh(&e, scaled);
    assert_eq!(b.triangles, a.triangles);
    assert_eq!(b.vertices.len(), a.vertices.len());
    for (old, new) in a.vertices.iter().zip(&b.vertices) {
        near_point(*new, [old[0] * 2., old[1] * 2., old[2] * 2.]);
    }
    let (lo, hi) = mesh_bounds(b);
    near_point(lo, [-10., 4., -4.]);
    near_point(hi, [-2., 16., 12.]);
    near_point(subtract(hi, lo), [8., 12., 16.]);
    assert!(signed_volume(a).abs() > 1.);
    near(signed_volume(b), signed_volume(a) * 8.);
}

#[test]
fn invalid_factors_fail_safely_without_mutating_sources() {
    let mut graph = Graph::default();
    let sources = [
        add(&mut graph, NodeKind::Point, &[("x", 2.)]),
        add(&mut graph, NodeKind::Circle, &[("radius", 2.)]),
        add(&mut graph, NodeKind::Box, &[]),
    ];
    let invalid = [-100.0001, -0.009999, -0., 0., 0.009999, 100.0001];
    // Signed legacy scales (#2157) are valid mirrors, not failures.
    let signed = [-100., -2., -0.01];
    let mut cases = Vec::new();
    for source in sources {
        for (factor, valid) in invalid
            .into_iter()
            .map(|f| (f, false))
            .chain(signed.into_iter().map(|f| (f, true)))
        {
            let direct = connect_scale(&mut graph, source, factor);
            let wired = connect_scale(&mut graph, source, 1.);
            let number = add(&mut graph, NodeKind::Number, &[("value", factor)]);
            graph.connect(number, wired, "factor").unwrap();
            cases.push((source, direct, wired, factor, valid));
        }
    }
    let e = Evaluator::default().evaluate(&graph, &|| false);
    for (source, direct, wired, factor, valid) in cases {
        assert_eq!(e.outputs[&direct].is_ok(), valid, "direct factor={factor}");
        assert_eq!(e.outputs[&wired].is_ok(), valid, "wired factor={factor}");
        assert!(e.outputs[&source].is_ok(), "source changed: {factor}");
    }
}

#[test]
fn pivot_composition_is_distinct_from_legacy_origin_only_scale() {
    let mut graph = Graph::default();
    let source = add(
        &mut graph,
        NodeKind::Point,
        &[("x", 7.), ("y", -1.), ("z", 9.)],
    );
    assert_eq!(
        NodeKind::Scale
            .spec()
            .inputs
            .iter()
            .map(|spec| spec.key)
            .collect::<Vec<_>>(),
        vec!["geometry", "factor"]
    );
    // To scale about (5, 2, 4) with the existing node, explicitly
    // translate by -pivot, scale at world origin, then translate back.
    let before = add(
        &mut graph,
        NodeKind::Move,
        &[("x", -5.), ("y", -2.), ("z", -4.)],
    );
    graph.connect(source, before, "geometry").unwrap();
    let scaled = connect_scale(&mut graph, before, 2.);
    let after = add(
        &mut graph,
        NodeKind::Move,
        &[("x", 5.), ("y", 2.), ("z", 4.)],
    );
    graph.connect(scaled, after, "geometry").unwrap();
    let origin_only = connect_scale(&mut graph, source, 2.);
    let e = Evaluator::default().evaluate(&graph, &|| false);
    near_point(point(&e, source), [7., -1., 9.]);
    near_point(point(&e, origin_only), [14., -2., 18.]);
    near_point(point(&e, after), [9., -4., 14.]);
}
