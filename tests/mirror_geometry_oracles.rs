//! Independent analytic oracles for the existing coordinate-plane Mirror.
//! The oblique case uses existing graph nodes, not a new arbitrary-plane port.

use nodes::engine::{Evaluation, Evaluator};
use nodes::kernel_bridge::{self, BrepValue};
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Value};
use nodes::nurbs_nodes;
use std::sync::Arc;

type P = [f64; 3];

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-8, "{a} != {b}");
}

fn point_near(a: P, b: P) {
    for (x, y) in a.into_iter().zip(b) {
        near(x, y);
    }
}

fn distance2(a: P, b: P) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
}

fn add(g: &mut Graph, kind: NodeKind, params: &[(&str, f64)]) -> NodeId {
    let id = g.add(kind, [0., 0.]).unwrap();
    for &(key, value) in params {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn linked(g: &mut Graph, source: NodeId, kind: NodeKind, params: &[(&str, f64)]) -> NodeId {
    let id = add(g, kind, params);
    g.connect(source, id, "geometry").unwrap();
    id
}

fn one(e: &Evaluation, id: NodeId) -> &Value {
    let tree = e.outputs[&id].as_ref().unwrap();
    assert_eq!(tree.item_count(), 1);
    tree.branches.values().flatten().next().unwrap()
}

fn axis_mirror(g: &mut Graph, source: NodeId, axis: usize) -> NodeId {
    linked(
        g,
        source,
        NodeKind::Mirror,
        &[("axis", axis as f64), ("keep", 0.)],
    )
}

// Plane 3x + 4y + 12z = 38; normal length is 13.
// Independent rational formula, not the production rotation/mirror code.
fn plane_side(p: P) -> f64 {
    3. * p[0] + 4. * p[1] + 12. * p[2] - 38.
}

fn oracle(p: P) -> P {
    let k = 2. * plane_side(p) / 169.;
    [p[0] - 3. * k, p[1] - 4. * k, p[2] - 12. * k]
}

// Existing Move/Rotate/Mirror/Rotate/Move graph. This is a composition,
// not proof that main exposes a native arbitrary-plane Mirror input.
fn oblique(g: &mut Graph, source: NodeId) -> NodeId {
    let azimuth = 4_f64.atan2(3.).to_degrees();
    let elevation = 12_f64.atan2(5.).to_degrees();
    let local = linked(
        g,
        source,
        NodeKind::Move,
        &[("x", -2.), ("y", 1.), ("z", -3.)],
    );
    let aligned_xy = linked(
        g,
        local,
        NodeKind::Rotate,
        &[("axis", 2.), ("angle", -azimuth)],
    );
    let aligned = linked(
        g,
        aligned_xy,
        NodeKind::Rotate,
        &[("axis", 1.), ("angle", elevation)],
    );
    let reflected = axis_mirror(g, aligned, 0);
    let rotated_y = linked(
        g,
        reflected,
        NodeKind::Rotate,
        &[("axis", 1.), ("angle", -elevation)],
    );
    let rotated = linked(
        g,
        rotated_y,
        NodeKind::Rotate,
        &[("axis", 2.), ("angle", azimuth)],
    );
    linked(
        g,
        rotated,
        NodeKind::Move,
        &[("x", 2.), ("y", -1.), ("z", 3.)],
    )
}

#[test]
fn coordinate_planes_and_oblique_fixed_point() {
    for p in [[5., -2., 7.], [-6., 3., -1.], [6., -4., 3.]] {
        let mut g = Graph::default();
        let source = add(
            &mut g,
            NodeKind::Point,
            &[("x", p[0]), ("y", p[1]), ("z", p[2])],
        );
        let mut cases = Vec::new();
        for axis in 0..3 {
            let first = axis_mirror(&mut g, source, axis);
            let second = axis_mirror(&mut g, first, axis);
            cases.push((axis, first, second));
        }
        let first = oblique(&mut g, source);
        let second = oblique(&mut g, first);
        let e = Evaluator::default().evaluate(&g, &|| false);
        for (axis, a, b) in cases {
            let mut expected = p;
            expected[axis] = -expected[axis];
            assert_eq!(*one(&e, a), Value::Point(expected));
            assert_eq!(*one(&e, b), Value::Point(p));
        }
        let (Value::Point(a), Value::Point(b)) = (one(&e, first), one(&e, second)) else {
            panic!("expected points");
        };
        point_near(*a, oracle(p));
        point_near(*b, p);
        near(plane_side(*a), -plane_side(p));
    }
}

#[test]
fn exact_circle_samples_survive_reflection_and_double_reflection() {
    let mut g = Graph::default();
    let circle = add(
        &mut g,
        NodeKind::Circle,
        &[("radius", 7.), ("segments", 16.)],
    );
    let source = linked(
        &mut g,
        circle,
        NodeKind::Move,
        &[("x", 5.), ("y", -2.), ("z", 3.)],
    );
    let first = oblique(&mut g, source);
    let second = oblique(&mut g, first);
    let e = Evaluator::default().evaluate(&g, &|| false);
    let (Value::Curve(a), Value::Curve(b), Value::Curve(c)) =
        (one(&e, source), one(&e, first), one(&e, second))
    else {
        panic!("expected curves");
    };
    assert!(a.closed && b.closed && c.closed);
    let (a, b, c) = (
        a.geometry.as_ref().expect("source exact curve"),
        b.geometry.as_ref().expect("mirrored exact curve"),
        c.geometry.as_ref().expect("restored exact curve"),
    );
    assert!(a.as_nurbs().is_some() && b.as_nurbs().is_some() && c.as_nurbs().is_some());
    let [lo, hi] = a.domain();
    assert_eq!(b.domain(), [lo, hi]);
    assert_eq!(c.domain(), [lo, hi]);
    let mut previous = None;
    for i in 0..=32 {
        let t = lo + (hi - lo) * f64::from(i) / 32.;
        let p = a.point(t).unwrap();
        let q = b.point(t).unwrap();
        near(distance2(p, [5., -2., 3.]), 49.);
        near(distance2(q, oracle([5., -2., 3.])), 49.);
        point_near(q, oracle(p));
        point_near(c.point(t).unwrap(), p);
        if let Some((old_p, old_q)) = previous {
            near(distance2(old_p, p), distance2(old_q, q));
        }
        previous = Some((p, q));
    }
}

#[test]
fn oblique_closed_mesh_preserves_distances_and_outward_winding() {
    let mut g = Graph::default();
    let source = add(
        &mut g,
        NodeKind::Box,
        &[("width", 3.), ("depth", 5.), ("height", 7.)],
    );
    let first = oblique(&mut g, source);
    let second = oblique(&mut g, first);
    let e = Evaluator::default().evaluate(&g, &|| false);
    let (Value::Mesh(a), Value::Mesh(b), Value::Mesh(c)) =
        (one(&e, source), one(&e, first), one(&e, second))
    else {
        panic!("expected meshes");
    };
    assert_eq!(a.vertices.len(), 8);
    assert_eq!(b.vertices.len(), 8);
    assert_eq!(c.vertices.len(), 8);
    assert_eq!(a.triangles.len(), 12);
    assert_eq!(b.triangles.len(), 12);
    assert_eq!(c.triangles, a.triangles);
    for (s, t) in a.triangles.iter().zip(&b.triangles) {
        assert_eq!(*t, [s[0], s[2], s[1]]);
    }
    for (i, &p) in a.vertices.iter().enumerate() {
        point_near(b.vertices[i], oracle(p));
        point_near(c.vertices[i], p);
        for (j, &other) in a.vertices.iter().enumerate() {
            near(distance2(p, other), distance2(b.vertices[i], b.vertices[j]));
        }
    }
    // Positive signed volume, not an absolute volume that hides flipped faces.
    for m in [a, b, c] {
        near(signed_volume(m), 105.);
    }
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: P, b: P) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn signed_volume(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
            dot(a, cross(b, c)) / 6.
        })
        .sum()
}

fn bounds(mesh: &Mesh) -> (P, P) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &mesh.vertices {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    (lo, hi)
}

fn check_solid(b: &BrepValue, lo: P, hi: P) {
    assert!(!b.body().is_mesh(), "native B-rep must not become a mesh");
    assert!(b.native_is_closed());
    assert!(b.mesh_is_watertight());
    assert!(b.is_closed());
    assert_eq!(b.face_count(), 6);
    near(b.volume().expect("closed solid volume"), 105.);
    let mesh = b.preview();
    let (actual_lo, actual_hi) = bounds(mesh);
    point_near(actual_lo, lo);
    point_near(actual_hi, hi);
    near(signed_volume(mesh), 105.);
    let center = std::array::from_fn(|i| (lo[i] + hi[i]) / 2.);
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
        let normal = cross(sub(b, a), sub(c, a));
        assert!(
            dot(normal, sub(a, center)) > 0.,
            "inward or degenerate face"
        );
    }
}

fn exact_mirror(source: &Value, axis: usize) -> Value {
    let axis = Value::Number(axis as f64);
    let keep = Value::Number(0.);
    let mut out =
        nurbs_nodes::run(NodeKind::ExactMirror, &[source, &axis, &keep], &|| false).unwrap();
    assert_eq!(out.len(), 1);
    out.remove(0)
}

#[test]
fn native_brep_box_reflection_preserves_topology_bounds_and_face_orientation() {
    // Off-axis placement prevents an erroneous identity mirror from passing
    // the X or Y bounds checks of a centered symmetric box.
    let box_body = kernel_bridge::box_solid(3., 5., 7., &|| false).unwrap();
    let source = Value::Brep(Arc::new(
        kernel_bridge::translate(&box_body, [8., -6., 4.], &|| false).unwrap(),
    ));
    let lo = [6.5, -8.5, 4.];
    let hi = [9.5, -3.5, 11.];
    let Value::Brep(original) = &source else {
        panic!("expected B-rep");
    };
    check_solid(original, lo, hi);
    for axis in 0..3 {
        let mirrored = exact_mirror(&source, axis);
        let restored = exact_mirror(&mirrored, axis);
        let (Value::Brep(a), Value::Brep(b)) = (&mirrored, &restored) else {
            panic!("expected native B-reps");
        };
        let mut expected_lo = lo;
        let mut expected_hi = hi;
        expected_lo[axis] = -hi[axis];
        expected_hi[axis] = -lo[axis];
        check_solid(a, expected_lo, expected_hi);
        check_solid(b, lo, hi);
    }
    check_solid(original, lo, hi);
}
