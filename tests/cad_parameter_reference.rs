use nodes::cad_parameter_reference::{assign, supports};
use nodes::cad_scene::CadMetadata;
use nodes::curve_geometry::CurveGeometry;
use nodes::engine::Evaluator;
use nodes::kernel_bridge;
use nodes::model::{DataType, Graph, Mesh, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use nodes::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use std::sync::Arc;

fn project() -> Project {
    Project::new("参照設定", Graph::default())
}

fn mesh() -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2]],
    }))
}

#[test]
fn point_curve_mesh_and_surface_input_keep_original_node_and_typed_output() {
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
        points: vec![[0., 0., 0.], [0., 2., 0.], [3., 0., 0.], [3., 2., 0.]],
        weights: vec![1.; 4],
    })
    .unwrap();
    let cases = [
        (NodeKind::ParamPoint, Value::Point([1., 2., 3.])),
        (NodeKind::ParamCurve, Value::Curve(Arc::new(curve))),
        (NodeKind::ParamMesh, mesh()),
        (
            NodeKind::SurfaceArea,
            Value::Surface(Arc::new(SurfaceValue::new(surface, &|| false).unwrap())),
        ),
    ];
    for (kind, value) in cases {
        let object = p
            .cad_insert(&value, CadMetadata::default(), &|| false)
            .unwrap();
        let target = p.graph.add(kind, [300., 100.]).unwrap();
        let key = kind.spec().inputs[0].key;
        let expected = p.graph.node(target).unwrap().clone();
        let reference = assign(&mut p, target, key, Some(object), &|| false)
            .unwrap()
            .unwrap();
        let node = p.graph.node(target).unwrap();
        assert_eq!(node.kind, expected.kind);
        assert_eq!(node.name, expected.name);
        assert_eq!(node.params, expected.params);
        assert_eq!(node.inputs[key], reference);
        assert!(
            p.cad_scene
                .references()
                .iter()
                .any(|r| { r.node == reference && r.object == object })
        );
        let eval = Evaluator::default().evaluate(&p.graph, &|| false);
        assert!(eval.outputs[&target].is_ok());
        assert!(eval.outputs[&reference].is_ok());
        if matches!(kind, NodeKind::ParamPoint | NodeKind::ParamMesh) {
            assert_eq!(eval.outputs[&target], Ok(Tree::single(value)));
        }
    }
    let restored =
        persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    assert_eq!(restored, p);
}

#[test]
fn cancellation_mismatch_missing_object_and_missing_target_leave_everything_unchanged() {
    let mut p = project();
    let target = p.graph.add(NodeKind::ParamPoint, [0., 0.]).unwrap();
    let wrong = p
        .cad_insert(&mesh(), CadMetadata::default(), &|| false)
        .unwrap();
    let point = p
        .cad_insert(&Value::Point([1., 2., 3.]), CadMetadata::default(), &|| {
            false
        })
        .unwrap();
    let before = p.clone();
    assert_eq!(assign(&mut p, target, "point", None, &|| false), Ok(None));
    assert_eq!(p, before);
    assert!(assign(&mut p, target, "point", Some(wrong), &|| false).is_err());
    assert_eq!(p, before);
    assert!(assign(&mut p, target, "point", Some(point), &|| true).is_err());
    assert_eq!(p, before);
    p.cad_remove(point).unwrap();
    let after_remove = p.clone();
    assert!(assign(&mut p, target, "point", Some(point), &|| false).is_err());
    assert_eq!(p, after_remove);
    p.graph.remove(target);
    let after_remove = p.clone();
    assert!(assign(&mut p, target, "point", Some(wrong), &|| false).is_err());
    assert_eq!(p, after_remove);
}

#[test]
fn occupied_numeric_and_frozen_inputs_are_not_overwritten() {
    let mut p = project();
    let object = p
        .cad_insert(&Value::Point([1., 2., 3.]), CadMetadata::default(), &|| {
            false
        })
        .unwrap();
    let source = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let target = p.graph.add(NodeKind::ParamPoint, [200., 0.]).unwrap();
    p.graph.connect(source, target, "point").unwrap();
    let before = p.clone();
    assert!(assign(&mut p, target, "point", Some(object), &|| false).is_err());
    assert_eq!(p, before);
    p.graph.disconnect(target, "point");
    p.graph
        .bake_node(target, &Tree::single(Value::Point([9., 9., 9.])))
        .unwrap();
    let before = p.clone();
    assert!(assign(&mut p, target, "point", Some(object), &|| false).is_err());
    assert_eq!(p, before);
    assert!(!supports(DataType::Number));
    assert!(!supports(DataType::Any));
    assert!(assign(&mut p, source, "value", Some(object), &|| false).is_err());
    assert_eq!(p, before);
}

#[test]
fn failed_reference_cycle_rolls_back_new_snapshot_and_wire() {
    let mut p = project();
    let upstream = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    p.graph
        .bake_node(upstream, &Tree::single(Value::Point([4., 5., 6.])))
        .unwrap();
    let target = p.graph.add(NodeKind::ParamPoint, [200., 0.]).unwrap();
    p.graph.connect(upstream, target, "point").unwrap();
    let object = p
        .cad_bake(
            nodes::cad_scene::SourceSlot {
                node: target,
                path: vec![0],
                index: 0,
            },
            CadMetadata::default(),
            &|| false,
        )
        .unwrap();
    p.graph.disconnect(target, "point");
    let before = p.clone();
    assert!(assign(&mut p, target, "point", Some(object), &|| false).is_err());
    assert_eq!(p, before);
}
