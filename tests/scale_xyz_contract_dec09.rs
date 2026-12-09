//! Regression fixtures for the existing graph-level ScaleXyz node.
//! The current main supports world-origin scales in [0.01, 100].
//! If #896's signed-scale contract is integrated, exercise that contract too.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Tree, Value};
use std::sync::Arc;

fn add(graph: &mut Graph, kind: NodeKind, params: &[(&str, f64)]) -> NodeId {
    let id = graph.add(kind, [0., 0.]).unwrap();
    for &(key, value) in params {
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    id
}

fn scale(graph: &mut Graph, source: NodeId, f: [f64; 3]) -> NodeId {
    let id = add(
        graph,
        NodeKind::ScaleXyz,
        &[("sx", f[0]), ("sy", f[1]), ("sz", f[2])],
    );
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
        (actual - expected).abs() <= 1e-10 * expected.abs().max(1.),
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
        panic!("point expected");
    };
    *p
}

fn mesh(e: &Evaluation, id: NodeId) -> &Mesh {
    let Value::Mesh(m) = output(e, id) else {
        panic!("mesh expected");
    };
    m
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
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

fn normal(m: &Mesh, tri: [u32; 3]) -> [f64; 3] {
    let [a, b, c] = tri.map(|i| m.vertices[i as usize]);
    cross(sub(b, a), sub(c, a))
}

fn signed_volume(m: &Mesh) -> f64 {
    m.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| m.vertices[i as usize]);
            dot(a, cross(b, c)) / 6.
        })
        .sum()
}

fn bounds(m: &Mesh) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &m.vertices {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    (lo, hi)
}

#[test]
fn origin_world_axes_and_reciprocal_scale() {
    let mut g = Graph::default();
    let origin = add(&mut g, NodeKind::Point, &[]);
    let p = add(
        &mut g,
        NodeKind::Point,
        &[("x", -4.), ("y", 6.), ("z", 8.)],
    );
    let fixed = scale(&mut g, origin, [2., 0.5, 3.]);
    let transformed = scale(&mut g, p, [2., 0.5, 3.]);
    let recovered = scale(&mut g, transformed, [0.5, 2., 1. / 3.]);
    let min_max = scale(&mut g, p, [0.01, 100., 1.]);
    let e = Evaluator::default().evaluate(&g, &|| false);
    near_point(point(&e, fixed), [0.; 3]);
    near_point(point(&e, transformed), [-8., 3., 24.]);
    near_point(point(&e, recovered), [-4., 6., 8.]);
    near_point(point(&e, min_max), [-0.04, 600., 8.]);
    near_point(point(&e, p), [-4., 6., 8.]);
}

#[test]
fn translated_rational_circle_becomes_analytic_ellipse() {
    let mut g = Graph::default();
    let c = add(
        &mut g,
        NodeKind::Circle,
        &[("radius", 2.), ("segments", 16.)],
    );
    let moved = add(
        &mut g,
        NodeKind::Move,
        &[("x", 3.), ("y", -4.), ("z", 5.)],
    );
    g.connect(c, moved, "geometry").unwrap();
    let scaled = scale(&mut g, moved, [2., 3., 0.5]);
    let e = Evaluator::default().evaluate(&g, &|| false);
    let (Value::Curve(before), Value::Curve(after)) =
        (output(&e, moved), output(&e, scaled))
    else {
        panic!("curves expected");
    };
    assert!(before.closed && after.closed);
    assert_eq!(before.points.len(), after.points.len());
    let a = before.geometry.as_ref().expect("source precision missing");
    let b = after.geometry.as_ref().expect("scale lost exact geometry");
    assert_eq!(a.domain(), b.domain());
    for i in 0..=64 {
        let t = f64::from(i) / 64.;
        let q = a.point(t).unwrap();
        let p = b.point(t).unwrap();
        near_point(p, [2. * q[0], 3. * q[1], 0.5 * q[2]]);
        near(((p[0] - 6.) / 4.).powi(2) + ((p[1] + 12.) / 6.).powi(2), 1.);
        near(p[2], 2.5);
    }
    for (q, p) in before.points.iter().zip(&after.points) {
        near_point(*p, [2. * q[0], 3. * q[1], 0.5 * q[2]]);
    }
}

#[test]
fn closed_box_dimensions_volume_and_positive_winding() {
    let mut g = Graph::default();
    let source = add(
        &mut g,
        NodeKind::Box,
        &[("width", 4.), ("depth", 6.), ("height", 8.)],
    );
    let moved = add(
        &mut g,
        NodeKind::Move,
        &[("x", -3.), ("y", 5.), ("z", -2.)],
    );
    g.connect(source, moved, "geometry").unwrap();
    let scaled = scale(&mut g, moved, [2., 0.5, 3.]);
    let thin = scale(&mut g, moved, [0.01, 1., 1.]);
    let e = Evaluator::default().evaluate(&g, &|| false);
    let original = mesh(&e, moved);
    let transformed = mesh(&e, scaled);
    assert_eq!(original.triangles, transformed.triangles);
    let (lo, hi) = bounds(transformed);
    near_point(lo, [-10., 1., -6.]);
    near_point(hi, [-2., 4., 18.]);
    near_point(sub(hi, lo), [8., 3., 24.]);
    near(signed_volume(original), 192.);
    near(signed_volume(transformed), 576.);
    let (lo, hi) = bounds(mesh(&e, thin));
    near_point(sub(hi, lo), [0.04, 6., 8.]);
    near(signed_volume(mesh(&e, thin)), 1.92);
}

// A tilted face exposes errors invisible to axis-aligned box normals. Mesh
// normals are derived from vertices and winding, not stored vertex attributes.
#[test]
fn oblique_face_normal_matches_inverse_transpose_and_orientation() {
    let mut g = Graph::default();
    let source = add(&mut g, NodeKind::Box, &[]);
    let initial = Mesh {
        vertices: vec![[1., -2., 3.], [3., -1., 3.], [1., 0., 4.]],
        triangles: vec![[0, 1, 2]],
    };
    g.bake_node(source, &Tree::single(Value::Mesh(Arc::new(initial.clone()))))
        .unwrap();
    let signed = NodeKind::ScaleXyz.spec().inputs[1].min < 0.;
    let mut cases = Vec::new();
    for sx in [-2., 2.] {
        for sy in [-3., 3.] {
            for sz in [-0.5, 0.5] {
                let f: [f64; 3] = [sx, sy, sz];
                cases.push((scale(&mut g, source, f), f));
            }
        }
    }
    let e = Evaluator::default().evaluate(&g, &|| false);
    assert_eq!(mesh(&e, source), &initial);
    for (id, f) in cases {
        if !signed && f.iter().any(|x| *x < 0.) {
            assert!(e.outputs[&id].is_err(), "signed factor unexpectedly accepted");
            continue;
        }
        let m = mesh(&e, id);
        assert_eq!(m.vertices.len(), 3);
        for (p, q) in m.vertices.iter().zip(&initial.vertices) {
            near_point(*p, [f[0] * q[0], f[1] * q[1], f[2] * q[2]]);
        }
        let det = f[0] * f[1] * f[2];
        let winding = if det < 0. { [0, 2, 1] } else { [0, 1, 2] };
        assert_eq!(m.triangles, vec![winding]);
        let n = normal(m, winding);
        // Original oriented area vector is [1,-2,4]. For positive determinant,
        // cofactor = det * inverse transpose; reversed winding uses |det|.
        near_point(
            n,
            [
                det.abs() / f[0],
                -2. * det.abs() / f[1],
                4. * det.abs() / f[2],
            ],
        );
        near(dot(n, sub(m.vertices[1], m.vertices[0])), 0.);
        near(dot(n, sub(m.vertices[2], m.vertices[0])), 0.);
    }
}

#[test]
fn factor_limits_on_every_axis_for_parameters_and_wires() {
    let mut g = Graph::default();
    let point = add(&mut g, NodeKind::Point, &[("x", 2.), ("y", 3.), ("z", 4.)]);
    let curve = add(&mut g, NodeKind::Circle, &[("radius", 2.)]);
    let solid_mesh = add(&mut g, NodeKind::Box, &[]);
    let sources = [point, curve, solid_mesh];
    let signed = NodeKind::ScaleXyz.spec().inputs[1].min < 0.;
    let mut cases = Vec::new();
    for source in sources {
        for (axis, key) in ["sx", "sy", "sz"].into_iter().enumerate() {
            for (factor, valid) in [
                (0.01, true),
                (100., true),
                (0.009999, false),
                (1e-12, false),
                (0., false),
                (-1e-12, false),
                (100.0001, false),
                (-0.01, signed),
                (-100., signed),
                (-100.0001, false),
            ] {
                let mut f = [1.; 3];
                f[axis] = factor;
                let direct = scale(&mut g, source, f);
                let wired = scale(&mut g, source, [1.; 3]);
                let number = add(&mut g, NodeKind::Number, &[("value", factor)]);
                g.connect(number, wired, key).unwrap();
                cases.push((direct, wired, factor, key, valid));
            }
        }
    }
    let e = Evaluator::default().evaluate(&g, &|| false);
    for (direct, wired, factor, key, valid) in cases {
        assert_eq!(e.outputs[&direct].is_ok(), valid, "{key}: {factor}");
        assert_eq!(e.outputs[&wired].is_ok(), valid, "{key}: {factor}");
        if valid {
            assert_eq!(output(&e, direct), output(&e, wired), "{key}: {factor}");
        }
    }
}

#[test]
fn exact_brep_is_not_implicitly_scaled_or_mesh_converted() {
    let mut g = Graph::default();
    let exact = add(&mut g, NodeKind::ExactBox, &[]);
    let scale = add(&mut g, NodeKind::ScaleXyz, &[]);
    assert!(g.connect(exact, scale, "geometry").is_err());
    assert!(g.node(scale).unwrap().inputs.is_empty());
}
