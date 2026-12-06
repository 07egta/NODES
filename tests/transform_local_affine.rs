//! Analytic NODES regressions, not a Rhino runtime comparison.
use nodes::engine::Evaluator;
use nodes::gh_gaps::run_item;
use nodes::model::{Graph, Mesh, NodeKind, Value};
use nodes::persistence::Project;
use std::sync::Arc;

use NodeKind::*;

fn p(x: f64, y: f64, z: f64) -> Value {
    Value::Point([x, y, z])
}

fn run(kind: NodeKind, args: &[Value]) -> Result<Value, String> {
    let refs: Vec<_> = args.iter().collect();
    let mut out = run_item(kind, &refs, &|| false)?;
    assert_eq!(out.len(), 1);
    Ok(out.remove(0))
}

fn near(actual: Value, expected: [f64; 3]) {
    let Value::Point(actual) = actual else {
        panic!("expected point");
    };
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 1e-9, "{actual:?} != {expected:?}");
    }
}

#[test]
fn translation_rotation_order_and_plane_origin() {
    let start = p(2., 2., 3.);
    let origin = p(1., 2., 3.);
    let normal = p(0., 0., 2.);
    let angle = Value::Number(std::f64::consts::FRAC_PI_2);
    let shift = p(5., 0., 0.);
    let rotated = run(
        RotateInPlane,
        &[start.clone(), origin.clone(), normal.clone(), angle.clone()],
    )
    .unwrap();
    near(rotated.clone(), [1., 3., 3.]);
    near(
        run(MoveByVector, &[rotated, shift.clone()]).unwrap(),
        [6., 3., 3.],
    );
    let moved = run(MoveByVector, &[start, shift]).unwrap();
    near(
        run(RotateInPlane, &[moved, origin, normal, angle]).unwrap(),
        [1., 8., 3.],
    );
}

#[test]
fn local_scale_and_shear_with_translated_rotated_frame() {
    let mut a = vec![
        p(12., 23., 34.),
        p(10., 20., 30.),
        p(0., 2., 0.),
        p(-2., 1., 0.),
        Value::Number(2.),
        Value::Number(-3.),
        Value::Number(0.5),
    ];
    near(run(ScaleInFrame, &a).unwrap(), [4., 26., 32.]);
    a[4] = Value::Number(0.);
    assert!(run(ScaleInFrame, &a).is_err());
    a[4] = Value::Number(2.);
    a[5] = Value::Number(0.5);
    near(run(ShearInFrame, &a[..6]).unwrap(), [10., 31., 34.]);
    a[3] = p(0., 1., 0.);
    assert!(run(ScaleInFrame, &a).is_err());
    near(
        run(
            ScaleAtPoint,
            &[p(2., 3., 4.), p(1., 2., 3.), Value::Number(-2.)],
        )
        .unwrap(),
        [-1., 0., 1.],
    );
}

#[test]
fn arbitrary_mirror_is_involution_and_preserves_mesh_winding() {
    let origin = p(2., 0., 0.);
    let normal = p(1., 1., 0.);
    let reflected = run(
        MirrorInPlane,
        &[p(5., 1., 3.), origin.clone(), normal.clone()],
    )
    .unwrap();
    near(reflected.clone(), [1., -3., 3.]);
    near(
        run(MirrorInPlane, &[reflected, origin, normal]).unwrap(),
        [5., 1., 3.],
    );
    let source = Value::Mesh(Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2]],
    }));
    for (kind, args) in [
        (
            MirrorInPlane,
            vec![source.clone(), p(0., 0., 0.), p(1., 0., 0.)],
        ),
        (
            ScaleAtPoint,
            vec![source.clone(), p(0., 0., 0.), Value::Number(-1.)],
        ),
    ] {
        let Value::Mesh(mesh) = run(kind, &args).unwrap() else {
            panic!("expected mesh");
        };
        assert_eq!(mesh.triangles, vec![[0, 2, 1]]);
    }
    let Value::Mesh(mesh) = source else {
        panic!("expected source mesh");
    };
    assert_eq!(mesh.triangles, vec![[0, 1, 2]]);
}

#[test]
fn oriented_box_maps_extrapolated_coordinates_and_rejects_invalid_edges() {
    let mut a = vec![
        p(1., 4., 9.),
        p(3., 2., 1.),
        p(0., 4., 0.),
        p(-2., 0., 0.),
        p(0., 0., 4.),
        p(10., 20., 30.),
        p(8., 0., 0.),
        p(0., -3., 0.),
        p(0., 0., 2.),
    ];
    let mapped = run(BoxMapOriented, &a).unwrap();
    near(mapped.clone(), [14., 17., 34.]);
    let mut inverse = vec![mapped];
    inverse.extend_from_slice(&a[5..9]);
    inverse.extend_from_slice(&a[1..5]);
    near(run(BoxMapOriented, &inverse).unwrap(), [1., 4., 9.]);
    a[4] = p(0., 0., 0.);
    assert!(run(BoxMapOriented, &a).is_err());
    a[4] = p(1., 0., 4.);
    assert!(run(BoxMapOriented, &a).is_err());
    a[4] = p(0., 0., 4.);
    let refs: Vec<_> = a.iter().collect();
    assert!(run_item(BoxMapOriented, &refs, &|| true).is_err());
}

#[test]
fn saved_graph_multiple_shapes_uses_existing_matching() {
    let mut graph = Graph::default();
    let series = graph.add(Series, [0., 0.]).unwrap();
    let point = graph.add(Point, [0., 0.]).unwrap();
    let motion = graph.add(Point, [0., 0.]).unwrap();
    let move_node = graph.add(MoveByVector, [0., 0.]).unwrap();
    for (id, key, value) in [
        (series, "start", 1.),
        (series, "step", 1.),
        (series, "count", 3.),
        (motion, "x", 10.),
    ] {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    graph.connect(series, point, "x").unwrap();
    graph.connect(point, move_node, "geometry").unwrap();
    graph.connect(motion, move_node, "motion").unwrap();
    let project = Project::new("vector translation series", graph);
    let decoded: Project = serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
    decoded.validate().unwrap();
    let evaluated = Evaluator::default().evaluate(&decoded.graph, &|| false);
    let output = evaluated.outputs[&move_node].as_ref().unwrap();
    let values: Vec<_> = output.branches.values().flatten().collect();
    assert_eq!(values.len(), 3);
    for (i, value) in values.into_iter().enumerate() {
        let Value::Point(q) = value else {
            panic!("expected point");
        };
        assert_eq!(q[0], 11. + i as f64);
    }
}

#[test]
fn exact_curve_basis_survives_local_nonuniform_scaling() {
    let geometry =
        nodes::curve_geometry::CurveGeometry::circle([0.; 3], [0., 0., 1.], 2.).unwrap();
    let source = Value::Curve(Arc::new(nodes::model::Curve {
        points: vec![[2., 0., 0.], [0., 2., 0.], [-2., 0., 0.], [0., -2., 0.]],
        closed: true,
        geometry: Some(geometry.clone()),
    }));
    let mapped = run(
        ScaleInFrame,
        &[
            source,
            p(1., 2., 0.),
            p(0., 1., 0.),
            p(-1., 0., 0.),
            Value::Number(3.),
            Value::Number(2.),
            Value::Number(1.),
        ],
    )
    .unwrap();
    let Value::Curve(curve) = mapped else {
        panic!("expected curve");
    };
    let exact = curve.geometry.as_ref().expect("lost exact curve geometry");
    assert_eq!(exact.domain(), geometry.domain());
    for i in 0..=32 {
        let t = f64::from(i) / 32.;
        let q = geometry.point(t).unwrap();
        near(
            Value::Point(exact.point(t).unwrap()),
            [2. * q[0] - 1., 3. * q[1] - 4., q[2]],
        );
    }
}

#[test]
fn legacy_scale_negative_factors_reach_evaluator_and_fix_winding() {
    let mut graph = Graph::default();
    let box_id = graph.add(Box, [0., 0.]).unwrap();
    let scale = graph.add(Scale, [0., 0.]).unwrap();
    let scale_xyz = graph.add(ScaleXyz, [0., 0.]).unwrap();
    graph.connect(box_id, scale, "geometry").unwrap();
    graph.connect(box_id, scale_xyz, "geometry").unwrap();
    graph
        .node_mut(scale)
        .unwrap()
        .params
        .insert("factor".into(), -2.);
    graph
        .node_mut(scale_xyz)
        .unwrap()
        .params
        .insert("sx".into(), -2.);
    let mut evaluator = Evaluator::default();
    let eval = evaluator.evaluate(&graph, &|| false);
    let read_mesh = |id| {
        let output = eval.outputs[&id].as_ref().unwrap();
        match output.branches.values().flatten().next().unwrap() {
            Value::Mesh(mesh) => Arc::clone(mesh),
            _ => panic!("expected mesh"),
        }
    };
    let original = read_mesh(box_id);
    let flipped: Vec<_> = original
        .triangles
        .iter()
        .map(|t| [t[0], t[2], t[1]])
        .collect();
    assert_eq!(read_mesh(scale).triangles, flipped);
    assert_eq!(read_mesh(scale_xyz).triangles, flipped);
    graph
        .node_mut(scale_xyz)
        .unwrap()
        .params
        .insert("sy".into(), -1.);
    let eval = evaluator.evaluate(&graph, &|| false);
    let output = eval.outputs[&scale_xyz].as_ref().unwrap();
    let Some(Value::Mesh(mesh)) = output.branches.values().flatten().next() else {
        panic!("expected mesh");
    };
    assert_eq!(mesh.triangles, original.triangles);
    graph
        .node_mut(scale)
        .unwrap()
        .params
        .insert("factor".into(), 0.);
    assert!(evaluator.evaluate(&graph, &|| false).outputs[&scale].is_err());
}

#[test]
fn practical_panel_project_loads_and_evaluates() {
    let project: Project =
        serde_json::from_str(include_str!("../examples/transform-local-affine.morph")).unwrap();
    project.validate().unwrap();
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    for node in &project.graph.nodes {
        assert!(
            result.outputs[&node.id].is_ok(),
            "{:?}",
            result.outputs[&node.id]
        );
    }
}
