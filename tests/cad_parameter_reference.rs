use nodes::cad_parameter_reference::{is_cad_input, set_cad_input};
use nodes::cad_scene::{CadMetadata, SourceSlot};
use nodes::curve_geometry::CurveGeometry;
use nodes::engine::Evaluator;
use nodes::kernel_bridge;
use nodes::model::{DataType, Graph, Mesh, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use nodes::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use std::sync::Arc;

fn project() -> Project {
    Project::new("CAD input", Graph::default())
}

fn mesh() -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 3., 0.]],
        triangles: vec![[0, 1, 2]],
    }))
}

fn insert(p: &mut Project, value: &Value) -> nodes::cad_scene::ObjectId {
    p.cad_insert(value, CadMetadata::default(), &|| false)
        .unwrap()
}

#[test]
fn assigns_existing_point_curve_mesh_parameters_and_surface_input() {
    let mut p = project();
    let curve = kernel_bridge::curve_value(
        CurveGeometry::circle([0., 0., 0.], [0., 0., 1.], 3.).unwrap(),
        &|| false,
    )
    .unwrap();
    let surface = Surface::from_exact_form(ExactSurface::Nurbs {
        nu: 2,
        nv: 2,
        pu: 1,
        pv: 1,
        ku: vec![0., 0., 1., 1.],
        kv: vec![0., 0., 1., 1.],
        points: vec![[0., 0., 0.], [0., 2., 0.], [3., 0., 0.], [3., 2., 1.]],
        weights: vec![1.; 4],
    })
    .unwrap();
    let cases = [
        (NodeKind::ParamPoint, "point", Value::Point([2., 3., 4.])),
        (NodeKind::ParamCurve, "curve", Value::Curve(Arc::new(curve))),
        (NodeKind::ParamMesh, "mesh", mesh()),
        (
            NodeKind::EvaluateSurface,
            "surface",
            Value::Surface(Arc::new(SurfaceValue::new(surface, &|| false).unwrap())),
        ),
    ];
    for (kind, key, value) in cases {
        let node = p.graph.add(kind, [100., 0.]).unwrap();
        let object = insert(&mut p, &value);
        let reference = set_cad_input(&mut p, node, key, Some(object), &|| false)
            .unwrap()
            .unwrap();
        assert_eq!(p.graph.node(node).unwrap().kind, kind);
        assert_eq!(p.graph.node(node).unwrap().inputs[key], reference);
        assert!(p.cad_scene.references().iter().any(|r| {
            r.node == reference && r.object == object
        }));
        let e = Evaluator::default().evaluate(&p.graph, &|| false);
        let snapshot = e.outputs[&reference].as_ref().unwrap();
        assert_eq!(snapshot.branches.values().next().unwrap()[0].kind(), value.kind());
        assert!(e.outputs[&node].is_ok());
    }
    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let restored = persistence::decode_project(&bytes).unwrap();
    assert_eq!(restored, p);
}

#[test]
fn wrong_type_missing_object_and_cancellation_preserve_existing_wire() {
    let mut p = project();
    let target = p.graph.add(NodeKind::ParamPoint, [100., 0.]).unwrap();
    let original = insert(&mut p, &Value::Point([1., 2., 3.]));
    let original_ref = set_cad_input(&mut p, target, "point", Some(original), &|| false)
        .unwrap()
        .unwrap();
    let wrong = insert(&mut p, &mesh());
    let disappeared = insert(&mut p, &Value::Point([9., 8., 7.]));
    p.cad_remove(disappeared).unwrap();
    let before = p.clone();
    assert!(set_cad_input(&mut p, target, "point", Some(wrong), &|| false).is_err());
    assert_eq!(p, before);
    assert!(set_cad_input(&mut p, target, "point", Some(disappeared), &|| false).is_err());
    assert_eq!(p, before);
    assert_eq!(
        set_cad_input(&mut p, target, "point", None, &|| false).unwrap(),
        None
    );
    assert_eq!(p, before);
    assert!(set_cad_input(&mut p, target, "point", Some(original), &|| true).is_err());
    assert_eq!(p, before);
    assert!(set_cad_input(&mut p, target, "unknown", Some(original), &|| false).is_err());
    assert!(set_cad_input(&mut p, u64::MAX, "point", Some(original), &|| false).is_err());
    assert_eq!(p, before);
    assert_eq!(p.graph.node(target).unwrap().inputs["point"], original_ref);
}

#[test]
fn replacement_keeps_other_consumers_and_source_reference() {
    let mut p = project();
    let a = p.graph.add(NodeKind::ParamPoint, [100., 0.]).unwrap();
    let b = p.graph.add(NodeKind::ParamPoint, [100., 100.]).unwrap();
    let old = insert(&mut p, &Value::Point([1., 2., 3.]));
    let new = insert(&mut p, &Value::Point([4., 5., 6.]));
    let old_ref = set_cad_input(&mut p, a, "point", Some(old), &|| false)
        .unwrap()
        .unwrap();
    p.cad_connect(old_ref, b, "point").unwrap();
    let new_ref = set_cad_input(&mut p, a, "point", Some(new), &|| false)
        .unwrap()
        .unwrap();
    assert_ne!(old_ref, new_ref);
    assert_eq!(p.graph.node(a).unwrap().inputs["point"], new_ref);
    assert_eq!(p.graph.node(b).unwrap().inputs["point"], old_ref);
    let e = Evaluator::default().evaluate(&p.graph, &|| false);
    assert_eq!(e.outputs[&a], Ok(Tree::single(Value::Point([4., 5., 6.]))));
    assert_eq!(e.outputs[&b], Ok(Tree::single(Value::Point([1., 2., 3.]))));
}

#[test]
fn rejects_self_refresh_cycle_without_leaking_reference_or_id() {
    let mut p = project();
    let target = p.graph.add(NodeKind::ParamPoint, [100., 0.]).unwrap();
    let source = insert(&mut p, &Value::Point([1., 2., 3.]));
    set_cad_input(&mut p, target, "point", Some(source), &|| false).unwrap();
    let baked = p
        .cad_bake(
            SourceSlot {
                node: target,
                path: vec![0],
                index: 0,
            },
            CadMetadata::default(),
            &|| false,
        )
        .unwrap();
    let before = p.clone();
    assert!(set_cad_input(&mut p, target, "point", Some(baked), &|| false).is_err());
    assert_eq!(p, before);
}

#[test]
fn numeric_any_and_unsupported_solid_ports_are_not_offered() {
    for kind in [DataType::Number, DataType::Any, DataType::Solid, DataType::Gcode] {
        assert!(!is_cad_input(kind));
    }
    let mut p = project();
    let target = p.graph.add(NodeKind::ParamPoint, [100., 0.]).unwrap();
    let object = insert(&mut p, &Value::Point([1., 2., 3.]));
    p.graph.node_mut(target).unwrap().off = true;
    let before = p.clone();
    assert!(set_cad_input(&mut p, target, "point", Some(object), &|| false).is_err());
    assert_eq!(p, before);
}
