//! Graph-level Mirror regression fixtures for the existing axis node.
//! Oblique reflection is a composition of existing nodes, not a new input port.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Curve, Graph, Mesh, NodeId, NodeKind as K, Tree, Value};
use std::sync::Arc;

type P = [f64; 3];
const ORIGIN: P = [2., -1., 3.];
const NORMAL: P = [1., 2., 2.];
const TOL: f64 = 1e-9;

fn node(g: &mut Graph, kind: K, params: &[(&str, f64)]) -> NodeId {
    let id = g.add(kind, [0., 0.]).unwrap();
    for (key, value) in params {
        let node = g.node_mut(id).unwrap();
        node.params.insert((*key).into(), *value);
    }
    id
}

fn source(g: &mut Graph, value: Value) -> NodeId {
    let id = node(g, K::Reroute, &[]);
    g.bake_node(id, &Tree::single(value)).unwrap();
    id
}

fn transform(g: &mut Graph, from: NodeId, kind: K, params: &[(&str, f64)]) -> NodeId {
    let to = node(g, kind, params);
    g.connect(from, to, "geometry").unwrap();
    to
}

fn mirror(g: &mut Graph, from: NodeId, axis: u32, keep: bool) -> NodeId {
    transform(
        g,
        from,
        K::Mirror,
        &[
            ("axis", f64::from(axis)),
            ("keep", if keep { 1. } else { 0. }),
        ],
    )
}

// Align [1,2,2] to +X using Rz followed by Ry; undo in reverse order.
// The independent oracle below uses a projection, not these rotations.
fn oblique(g: &mut Graph, from: NodeId) -> NodeId {
    let az = 2.0_f64.atan2(1.).to_degrees();
    let el = 2.0_f64.atan2(5.0_f64.sqrt()).to_degrees();
    let a = transform(
        g,
        from,
        K::Move,
        &[("x", -ORIGIN[0]), ("y", -ORIGIN[1]), ("z", -ORIGIN[2])],
    );
    let b = transform(g, a, K::Rotate, &[("axis", 2.), ("angle", -az)]);
    let c = transform(g, b, K::Rotate, &[("axis", 1.), ("angle", el)]);
    let d = mirror(g, c, 0, false);
    let e = transform(g, d, K::Rotate, &[("axis", 1.), ("angle", -el)]);
    let f = transform(g, e, K::Rotate, &[("axis", 2.), ("angle", az)]);
    transform(
        g,
        f,
        K::Move,
        &[("x", ORIGIN[0]), ("y", ORIGIN[1]), ("z", ORIGIN[2])],
    )
}

fn items(e: &Evaluation, id: NodeId) -> Vec<&Value> {
    assert!(!e.cancelled);
    e.outputs[&id]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .collect()
}

fn one(e: &Evaluation, id: NodeId) -> &Value {
    let values = items(e, id);
    assert_eq!(values.len(), 1);
    values[0]
}

fn point(v: &Value) -> P {
    let Value::Point(p) = v else {
        panic!("expected point");
    };
    *p
}

fn curve(v: &Value) -> &Curve {
    let Value::Curve(c) = v else {
        panic!("expected exact curve");
    };
    c
}

fn mesh(v: &Value) -> &Mesh {
    let Value::Mesh(m) = v else {
        panic!("expected mesh");
    };
    m
}

fn sub(a: P, b: P) -> P {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: P, b: P) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= TOL, "expected {b}, got {a}");
}

fn near_point(a: P, b: P) {
    for (x, y) in a.into_iter().zip(b) {
        near(x, y);
    }
}

// Householder reflection about a plane through o with non-unit normal n.
fn oracle(p: P, o: P, n: P) -> P {
    let factor = 2. * dot(sub(p, o), n) / dot(n, n);
    std::array::from_fn(|i| p[i] - factor * n[i])
}

fn axis_normal(axis: u32) -> P {
    let mut n = [0.; 3];
    n[axis as usize] = 1.;
    n
}

#[test]
fn axis_and_oblique_points_preserve_distance_and_restore() {
    let p = [5., 1., 3.];
    let q = [4., -2., 3.]; // lies on the oblique plane
    let mut g = Graph::default();
    let a = source(&mut g, Value::Point(p));
    let b = source(&mut g, Value::Point(q));
    let mut axis_cases = Vec::new();
    for axis in 0..3 {
        let reflected = mirror(&mut g, a, axis, false);
        let restored = mirror(&mut g, reflected, axis, false);
        let kept = mirror(&mut g, a, axis, true);
        let other = mirror(&mut g, b, axis, false);
        axis_cases.push((axis, reflected, restored, kept, other));
    }
    let reflected = oblique(&mut g, a);
    let restored = oblique(&mut g, reflected);
    let fixed = oblique(&mut g, b);
    let e = Evaluator::default().evaluate(&g, &|| false);
    for (axis, r, rr, kept, other) in axis_cases {
        let got = point(one(&e, r));
        near_point(got, oracle(p, [0.; 3], axis_normal(axis)));
        near_point(point(one(&e, rr)), p);
        let delta = sub(got, point(one(&e, other)));
        near(dot(delta, delta), dot(sub(p, q), sub(p, q)));
        let values = items(&e, kept);
        assert_eq!(values.len(), 2);
        near_point(point(values[0]), p);
        near_point(point(values[1]), got);
    }
    let got = point(one(&e, reflected));
    near_point(got, [31. / 9., -19. / 9., -1. / 9.]);
    near_point(got, oracle(p, ORIGIN, NORMAL));
    near_point(point(one(&e, restored)), p);
    let fixed_point = point(one(&e, fixed));
    near_point(fixed_point, q);
    near(dot(sub(got, fixed_point), sub(got, fixed_point)), 10.);
    near(dot(sub(got, ORIGIN), NORMAL), -7.);
}

#[test]
fn rational_curve_keeps_exact_locus_domain_and_direction() {
    let controls = vec![[3., 2., 3.], [3., 4., 3.], [1., 4., 3.]];
    let weight = 0.5_f64.sqrt();
    let mid = [1. + 2.0_f64.sqrt(), 2. + 2.0_f64.sqrt(), 3.];
    let basis = NurbsCurve::new(
        2,
        controls.clone(),
        vec![1., weight, 1.],
        vec![2., 2., 2., 6., 6., 6.],
    )
    .unwrap();
    let original = Curve {
        points: vec![controls[0], mid, controls[2]],
        closed: false,
        geometry: Some(CurveGeometry::nurbs(basis)),
    };
    let mut g = Graph::default();
    let a = source(&mut g, Value::Curve(Arc::new(original.clone())));
    let axis = mirror(&mut g, a, 1, false);
    let axis_twice = mirror(&mut g, axis, 1, false);
    let kept = mirror(&mut g, a, 1, true);
    let ob = oblique(&mut g, a);
    let ob_twice = oblique(&mut g, ob);
    let e = Evaluator::default().evaluate(&g, &|| false);
    let values = items(&e, kept);
    assert_eq!(values.len(), 2);
    let cases = [
        (curve(one(&e, a)), [0.; 3], [0.; 3]),
        (curve(one(&e, axis)), [0.; 3], axis_normal(1)),
        (curve(one(&e, axis_twice)), [0.; 3], [0.; 3]),
        (curve(values[0]), [0.; 3], [0.; 3]),
        (curve(values[1]), [0.; 3], axis_normal(1)),
        (curve(one(&e, ob)), ORIGIN, NORMAL),
        (curve(one(&e, ob_twice)), [0.; 3], [0.; 3]),
    ];
    for (result, origin, normal) in cases {
        let expected = |p| {
            if normal == [0.; 3] {
                p
            } else {
                oracle(p, origin, normal)
            }
        };
        assert!(!result.closed);
        assert_eq!(result.points.len(), original.points.len());
        for (&got, &p) in result.points.iter().zip(&original.points) {
            near_point(got, expected(p));
        }
        let exact = result.geometry.as_ref().expect("lost exact curve geometry");
        assert_eq!(exact.domain(), [2., 6.]);
        for i in 0..=16 {
            let u = f64::from(i) / 16.;
            let b = [(1. - u) * (1. - u), 2. * weight * u * (1. - u), u * u];
            let p = std::array::from_fn(|k| {
                (b[0] * controls[0][k] + b[1] * controls[1][k] + b[2] * controls[2][k])
                    / (b[0] + b[1] + b[2])
            });
            // CurveGeometry uses normalized parameters, unlike its NURBS basis.
            near_point(exact.point(u).unwrap(), expected(p));
        }
        let length = exact.length_table(&|| false).unwrap().total();
        assert!((length - std::f64::consts::PI).abs() <= 1e-8);
        for (t, tangent) in [(0., [0., 1., 0.]), (1., [-1., 0., 0.])] {
            let expected_tangent = if normal == [0.; 3] {
                tangent
            } else {
                oracle(tangent, [0.; 3], normal)
            };
            near_point(exact.tangent(t).unwrap(), expected_tangent);
        }
    }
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

fn normal(m: &Mesh, t: [u32; 3]) -> P {
    let [a, b, c] = t.map(|i| m.vertices[i as usize]);
    cross(sub(b, a), sub(c, a))
}

fn check_mesh(original: &Mesh, reflected: &Mesh, o: P, n: P) {
    assert_eq!(reflected.vertices.len(), original.vertices.len());
    assert_eq!(reflected.triangles.len(), original.triangles.len());
    for (i, &p) in original.vertices.iter().enumerate() {
        near_point(reflected.vertices[i], oracle(p, o, n));
        for (j, &q) in original.vertices.iter().enumerate() {
            let before = sub(p, q);
            let after = sub(reflected.vertices[i], reflected.vertices[j]);
            near(dot(before, before), dot(after, after));
        }
    }
    for (&t, &r) in original.triangles.iter().zip(&reflected.triangles) {
        assert_eq!(r, [t[0], t[2], t[1]]);
        near_point(
            normal(reflected, r),
            oracle(normal(original, t), [0.; 3], n),
        );
    }
    near(signed_volume(reflected), signed_volume(original));
}

fn check_restored(original: &Mesh, restored: &Mesh) {
    assert_eq!(restored.triangles, original.triangles);
    assert_eq!(restored.vertices.len(), original.vertices.len());
    for (&p, &q) in restored.vertices.iter().zip(&original.vertices) {
        near_point(p, q);
    }
}

#[test]
fn asymmetric_closed_mesh_preserves_outward_winding_and_keep_offsets() {
    let tetra = Mesh {
        vertices: vec![[1., 2., 3.], [5., 2., 3.], [1., 5., 3.], [1., 2., 8.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    };
    near(signed_volume(&tetra), 10.);
    let mut g = Graph::default();
    let a = source(&mut g, Value::Mesh(Arc::new(tetra.clone())));
    let mut cases = Vec::new();
    for axis in 0..3 {
        let r = mirror(&mut g, a, axis, false);
        let rr = mirror(&mut g, r, axis, false);
        let keep = mirror(&mut g, a, axis, true);
        cases.push((axis, r, rr, keep));
    }
    let ob = oblique(&mut g, a);
    let ob_twice = oblique(&mut g, ob);
    let e = Evaluator::default().evaluate(&g, &|| false);
    for (axis, r, rr, keep) in cases {
        let reflected = mesh(one(&e, r));
        check_mesh(&tetra, reflected, [0.; 3], axis_normal(axis));
        check_restored(&tetra, mesh(one(&e, rr)));
        let merged = mesh(one(&e, keep));
        assert_eq!(merged.vertices.len(), 8);
        assert_eq!(merged.triangles.len(), 8);
        assert_eq!(&merged.vertices[..4], tetra.vertices.as_slice());
        assert_eq!(&merged.vertices[4..], reflected.vertices.as_slice());
        assert_eq!(&merged.triangles[..4], tetra.triangles.as_slice());
        for (&t, &r) in reflected.triangles.iter().zip(&merged.triangles[4..]) {
            assert_eq!(r, t.map(|i| i + 4));
        }
        near(signed_volume(merged), 20.);
    }
    check_mesh(&tetra, mesh(one(&e, ob)), ORIGIN, NORMAL);
    check_restored(&tetra, mesh(one(&e, ob_twice)));
}

#[test]
fn solid_requires_explicit_mesh_conversion_and_keeps_box_volume() {
    let mut g = Graph::default();
    let solid = node(
        &mut g,
        K::BrepBox,
        &[("width", 3.), ("depth", 5.), ("height", 7.)],
    );
    let direct = node(&mut g, K::Mirror, &[("keep", 0.)]);
    assert!(g.connect(solid, direct, "geometry").is_err());
    g.remove(direct);

    // Reroute accepts Any; bypassing the static port type must still fail.
    let relay = node(&mut g, K::Reroute, &[]);
    g.connect(solid, relay, "value").unwrap();
    let rejected = mirror(&mut g, relay, 0, false);

    let converted = node(&mut g, K::BrepMesh, &[]);
    g.connect(solid, converted, "solid").unwrap();
    let axis = mirror(&mut g, converted, 2, false);
    let restored = mirror(&mut g, axis, 2, false);
    let ob = oblique(&mut g, converted);
    let ob_twice = oblique(&mut g, ob);
    let e = Evaluator::default().evaluate(&g, &|| false);
    assert!(matches!(one(&e, solid), Value::Solid(_)));
    assert!(e.outputs[&rejected].is_err());
    let original = mesh(one(&e, converted));
    near(signed_volume(original), 105.);
    check_mesh(original, mesh(one(&e, axis)), [0.; 3], axis_normal(2));
    check_restored(original, mesh(one(&e, restored)));
    check_mesh(original, mesh(one(&e, ob)), ORIGIN, NORMAL);
    check_restored(original, mesh(one(&e, ob_twice)));
}
