//! Extrude-only fixtures. Expectations are calculated from elementary geometry,
//! not from the kernel's own bounding-box or volume implementation.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::engine::Evaluator;
use nodes::model::{Curve, Graph, Mesh, NodeKind, Tree, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

const EPS: f64 = 1e-6;

fn profile(points: &[[f64; 3]], closed: bool, exact: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed,
        geometry: exact.then(|| {
            CurveGeometry::nurbs(NurbsCurve::polyline(points.to_vec(), closed).unwrap())
        }),
    }))
}

fn rectangle(exact: bool) -> Value {
    profile(
        &[[1., 2., 3.], [5., 2., 3.], [5., 5., 3.], [1., 5., 3.]],
        true,
        exact,
    )
}

// Bake only the input fixture. Exercise normal graph evaluation, including
// the public node input ranges, rather than calling a private mesh helper.
fn evaluate(kind: NodeKind, curve: Value, height: f64) -> Result<Value, String> {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Rectangle, [0., 0.]).unwrap();
    graph.bake_node(source, &Tree::single(curve)).unwrap();
    let target = graph.add(kind, [100., 0.]).unwrap();
    graph.connect(source, target, "curve").unwrap();
    let params = &mut graph.node_mut(target).unwrap().params;
    params.insert("height".into(), height);
    if kind == NodeKind::Extrude {
        params.insert("layers".into(), 2.);
    }
    let mut result = Evaluator::default().evaluate(&graph, &|| false);
    assert!(result.outputs[&source].is_ok(), "fixture source failed");
    let tree = result.outputs.remove(&target).expect("target evaluated")?;
    let mut items = tree.branches.into_values().flatten();
    let value = items.next().expect("one extrusion output");
    assert!(items.next().is_none());
    Ok(value)
}

fn near(actual: f64, expected: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= EPS,
        "actual {actual}, expected {expected}"
    );
}

fn near_point(actual: [f64; 3], expected: [f64; 3]) {
    for axis in 0..3 {
        near(actual[axis], expected[axis]);
    }
}

fn bounds(mesh: &Mesh, lo: [f64; 3], hi: [f64; 3]) {
    assert!(!mesh.vertices.is_empty());
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in &mesh.vertices {
        for axis in 0..3 {
            assert!(p[axis].is_finite());
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    near_point(min, lo);
    near_point(max, hi);
}

// Count boundary edges and verify every interior edge has opposite uses.
// This deliberately does not depend on the number of tessellated faces.
fn boundary_edges(mesh: &Mesh) -> usize {
    assert!(!mesh.triangles.is_empty());
    let mut edges = BTreeMap::<(u32, u32), (u32, i32)>::new();
    for &[a, b, c] in &mesh.triangles {
        assert!(a != b && b != c && c != a);
        for (x, y) in [(a, b), (b, c), (c, a)] {
            assert!((x as usize) < mesh.vertices.len());
            assert!((y as usize) < mesh.vertices.len());
            let edge = edges.entry((x.min(y), x.max(y))).or_default();
            edge.0 += 1;
            edge.1 += if x < y { 1 } else { -1 };
        }
    }
    assert!(
        edges.values().all(|&(n, sign)| {
            (n == 1 && sign.abs() == 1) || (n == 2 && sign == 0)
        }),
        "non-manifold or inconsistent winding"
    );
    edges.values().filter(|&&(n, _)| n == 1).count()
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

fn rejected(kind: NodeKind, curve: Value, height: f64) {
    let error = evaluate(kind, curve, height).expect_err("unsupported case accepted");
    assert!(!error.is_empty());
    println!("{kind:?}, height {height}: {error}");
}

#[test]
fn legacy_mesh_closed_xy_profile_dimensions_and_winding() {
    for exact in [false, true] {
        let Value::Mesh(mesh) = evaluate(NodeKind::Extrude, rectangle(exact), 5.).unwrap() else {
            panic!("expected Mesh");
        };
        bounds(&mesh, [1., 2., 3.], [5., 5., 8.]);
        assert_eq!(boundary_edges(&mesh), 0);
        near(signed_volume(&mesh), 4. * 3. * 5.);
    }
}

#[test]
fn surface_open_and_closed_profiles_have_no_caps() {
    for exact in [false, true] {
        let line = profile(&[[1., 2., 3.], [5., 2., 3.]], false, exact);
        let Value::Surface(open) = evaluate(NodeKind::SurfaceExtrude, line, 5.).unwrap() else {
            panic!("expected Surface");
        };
        bounds(open.preview(), [1., 2., 3.], [5., 2., 8.]);
        assert!(boundary_edges(open.preview()) > 0);
        for (v, z) in [(0., 3.), (0.5, 5.5), (1., 8.)] {
            near_point(
                open.geometry().evaluate(0.5, v).unwrap().point,
                [3., 2., z],
            );
        }

        let Value::Surface(closed) =
            evaluate(NodeKind::SurfaceExtrude, rectangle(exact), 5.).unwrap()
        else {
            panic!("expected Surface");
        };
        bounds(closed.preview(), [1., 2., 3.], [5., 5., 8.]);
        assert!(boundary_edges(closed.preview()) > 0);
        for v in [0., 0.5, 1.] {
            near_point(
                closed.geometry().evaluate(0., v).unwrap().point,
                closed.geometry().evaluate(1., v).unwrap().point,
            );
        }
    }
}

#[test]
fn exact_brep_signed_height_keeps_closed_native_shell() {
    for exact in [false, true] {
        for (height, lo, hi) in [(5., 3., 8.), (-5., -2., 3.)] {
            let Value::Brep(body) =
                evaluate(NodeKind::ExactExtrude, rectangle(exact), height).unwrap()
            else {
                panic!("expected native Brep");
            };
            assert!(!body.body().is_mesh());
            assert!(body.native_is_closed());
            assert!(body.mesh_is_watertight());
            assert!(body.is_closed());
            bounds(body.preview(), [1., 2., lo], [5., 5., hi]);
            assert_eq!(boundary_edges(body.preview()), 0);
            near(signed_volume(body.preview()).abs(), 60.);
            near(body.volume().unwrap(), 60.);
        }
    }
}

#[test]
fn inclined_profile_distinguishes_z_from_normal_extrusion() {
    // Orthogonal sides (3,0,4) and (0,2,0), lengths 5 and 2.
    // Unit normal (-4/5,0,3/5); height 5 gives offset (-4,0,3).
    let tilted = profile(
        &[[0., 0., 0.], [3., 0., 4.], [3., 2., 4.], [0., 2., 0.]],
        true,
        false,
    );
    rejected(NodeKind::Extrude, tilted.clone(), 5.);
    let Value::Surface(surface) =
        evaluate(NodeKind::SurfaceExtrude, tilted.clone(), 5.).unwrap()
    else {
        panic!("expected Surface");
    };
    bounds(surface.preview(), [0., 0., 0.], [3., 2., 9.]);
    assert!(boundary_edges(surface.preview()) > 0);
    let a = surface.geometry().evaluate(0.125, 0.).unwrap().point;
    let b = surface.geometry().evaluate(0.125, 1.).unwrap().point;
    near_point(std::array::from_fn(|i| b[i] - a[i]), [0., 0., 5.]);

    let Value::Brep(body) = evaluate(NodeKind::ExactExtrude, tilted, 5.).unwrap() else {
        panic!("expected Brep");
    };
    assert!(body.native_is_closed() && body.mesh_is_watertight());
    bounds(body.preview(), [-4., 0., 0.], [3., 2., 7.]);
    assert_eq!(boundary_edges(body.preview()), 0);
    near(signed_volume(body.preview()).abs(), 50.);
    near(body.volume().unwrap(), 50.);
}

#[test]
fn unsupported_open_negative_and_zero_inputs_are_explicit_errors() {
    let open = profile(&[[0., 0., 0.], [4., 0., 0.]], false, false);
    for kind in [NodeKind::Extrude, NodeKind::ExactExtrude] {
        rejected(kind, open.clone(), 5.);
    }
    for kind in [NodeKind::Extrude, NodeKind::SurfaceExtrude] {
        rejected(kind, rectangle(false), -5.);
    }
    for kind in [
        NodeKind::Extrude,
        NodeKind::SurfaceExtrude,
        NodeKind::ExactExtrude,
    ] {
        rejected(kind, rectangle(false), 0.);
    }

    // The lower-level surface implementation accepts a signed scalar, but
    // the public graph node rejects it. Do not advertise it as a UI feature.
    let curve = rectangle(false);
    let height = Value::Number(-5.);
    let values = nodes::surface_nodes::run(
        NodeKind::SurfaceExtrude,
        &[&curve, &height],
        &|| false,
    )
    .unwrap();
    let [Value::Surface(surface)] = values.as_slice() else {
        panic!("expected one Surface");
    };
    bounds(surface.preview(), [1., 2., -2.], [5., 5., 3.]);
    assert!(boundary_edges(surface.preview()) > 0);
}

#[test]
fn arbitrary_direction_vector_is_not_a_public_extrude_port() {
    for (kind, expected) in [
        (NodeKind::Extrude, &["curve", "height", "layers"][..]),
        (NodeKind::SurfaceExtrude, &["curve", "height"][..]),
        (NodeKind::ExactExtrude, &["curve", "height"][..]),
    ] {
        let keys: Vec<_> = kind.spec().inputs.iter().map(|s| s.key).collect();
        assert_eq!(keys.as_slice(), expected);
    }
}
