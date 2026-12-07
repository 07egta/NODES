//! Independent attribute fixtures for PR #1134.
//! Group/material keys are opaque strings, not typed CAD assignments.
use nodes::cad_scene::{CadMetadata, ObjectId, SourceSlot};
use nodes::curve_geometry::CurveGeometry;
use nodes::kernel_bridge;
use nodes::model::{Graph, Mesh, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use nodes::subd::Cage;
use nodes::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use std::collections::BTreeMap;
use std::sync::Arc;

fn metadata(label: &str, alpha: u8) -> CadMetadata {
    CadMetadata {
        name: format!("部品/{label}"),
        layer: format!("製品/試作/{label}"),
        color: [17, 93, 201, alpha],
        attributes: BTreeMap::from([
            ("group".into(), format!("組立/{label}")),
            ("material".into(), format!("素材/{label}")),
            ("part_no".into(), format!("fixture-{label}")),
            ("empty".into(), String::new()),
        ]),
    }
}

fn assert_metadata(project: &Project, id: ObjectId, label: &str, alpha: u8) {
    let actual = project.cad_scene.get(id).unwrap().metadata();
    assert_eq!(actual.name, format!("部品/{label}"), "{label}: name");
    assert_eq!(actual.layer, format!("製品/試作/{label}"), "{label}: layer");
    assert_eq!(actual.color, [17, 93, 201, alpha], "{label}: RGBA");
    assert_eq!(
        actual.attributes,
        BTreeMap::from([
            ("group".into(), format!("組立/{label}")),
            ("material".into(), format!("素材/{label}")),
            ("part_no".into(), format!("fixture-{label}")),
            ("empty".into(), String::new()),
        ]),
        "{label}: opaque attributes"
    );
}

fn mesh() -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 3., 0.]],
        triangles: vec![[0, 1, 2]],
    }))
}

fn shape_cases() -> [(&'static str, u8, Value); 6] {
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
    [
        ("point", 0, Value::Point([1., 2., 3.])),
        ("curve", 1, Value::Curve(Arc::new(curve))),
        (
            "surface",
            64,
            Value::Surface(Arc::new(SurfaceValue::new(surface, &|| false).unwrap())),
        ),
        (
            "brep",
            128,
            Value::Brep(Arc::new(
                kernel_bridge::box_solid(2., 3., 4., &|| false).unwrap(),
            )),
        ),
        ("mesh", 254, mesh()),
        (
            "subd",
            255,
            Value::Cage(Arc::new(Cage::box_cage(3., 4., 5., &|| false).unwrap())),
        ),
    ]
}

#[test]
fn bake_attributes_are_preserved_for_six_geometry_kinds() {
    let mut project = Project::new("Bake attribute fixture", Graph::default());
    let mut expected = Vec::new();
    for (label, alpha, value) in shape_cases() {
        let node = project.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
        project
            .graph
            .bake_node(node, &Tree::single(value.clone()))
            .unwrap();
        let source = SourceSlot {
            node,
            path: vec![0],
            index: 0,
        };
        let graph_before = project.graph.clone();
        let id = project
            .cad_bake(source.clone(), metadata(label, alpha), &|| false)
            .unwrap();
        assert_eq!(project.graph, graph_before);
        expected.push((id, label, alpha, value.kind(), source));
        assert_metadata(&project, id, label, alpha);
    }
    assert_eq!(project.cad_scene.objects().len(), expected.len());
    let bytes = persistence::encode_normal_copy(&project).unwrap();
    let restored = persistence::decode_project(&bytes).unwrap();
    assert_eq!(restored.cad_scene.objects().len(), expected.len());
    for (id, label, alpha, kind, source) in expected {
        for current in [&project, &restored] {
            assert_metadata(current, id, label, alpha);
            let object = current.cad_scene.get(id).unwrap();
            assert_eq!(object.source(), Some(&source));
            assert_eq!(object.local_value(&|| false).unwrap().kind(), kind);
        }
    }
}

#[test]
fn bake_distinct_slots_and_refresh_do_not_mix_metadata() {
    let mut project = Project::new("Slots", Graph::default());
    let node = project.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let tree = |x| Tree {
        branches: BTreeMap::from([
            (
                vec![2, 1],
                vec![Value::Point([x, 0., 0.]), Value::Point([2., 0., 0.])],
            ),
            (vec![3], vec![Value::Point([3., 0., 0.])]),
        ]),
    };
    project.graph.bake_node(node, &tree(1.)).unwrap();
    let mut objects = Vec::new();
    for (path, index, label, alpha, x) in [
        (vec![2, 1], 0, "first", 1, 1.),
        (vec![2, 1], 1, "second", 128, 2.),
        (vec![3], 0, "third", 255, 3.),
        (vec![2, 1], 0, "duplicate", 64, 1.),
    ] {
        let id = project
            .cad_bake(
                SourceSlot { node, path, index },
                metadata(label, alpha),
                &|| false,
            )
            .unwrap();
        assert_eq!(
            project
                .cad_scene
                .get(id)
                .unwrap()
                .local_value(&|| false)
                .unwrap(),
            Value::Point([x, 0., 0.])
        );
        objects.push((id, label, alpha, x));
    }
    assert_eq!(project.cad_scene.objects().len(), 4);
    project.graph.unbake_node(node).unwrap();
    project.graph.bake_node(node, &tree(9.)).unwrap();
    let (first, _, _, _) = objects[0];
    project.cad_refresh_source(first, &|| false).unwrap();
    let bytes = persistence::encode_normal_copy(&project).unwrap();
    let restored = persistence::decode_project(&bytes).unwrap();
    for (id, label, alpha, x) in objects {
        assert_metadata(&restored, id, label, alpha);
        let expected_x = if id == first { 9. } else { x };
        assert_eq!(
            restored
                .cad_scene
                .get(id)
                .unwrap()
                .local_value(&|| false)
                .unwrap(),
            Value::Point([expected_x, 0., 0.])
        );
    }
}

#[test]
fn bake_uses_explicit_metadata_and_rejects_invalid_metadata_atomically() {
    let mut project = Project::new("Defaults", Graph::default());
    let node = project.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    project.graph.node_mut(node).unwrap().name = "source name".into();
    project
        .graph
        .bake_node(node, &Tree::single(Value::Point([0., 0., 0.])))
        .unwrap();
    let slot = SourceSlot {
        node,
        path: vec![0],
        index: 0,
    };
    let id = project
        .cad_bake(slot.clone(), CadMetadata::default(), &|| false)
        .unwrap();
    let actual = project.cad_scene.get(id).unwrap().metadata();
    assert_eq!(actual.name, "");
    assert_eq!(actual.layer, "Default");
    assert_eq!(actual.color, [180, 180, 180, 255]);
    assert!(actual.attributes.is_empty());
    let before = project.clone();
    let mut invalid = metadata("invalid", 255);
    invalid.layer.clear();
    assert!(project.cad_bake(slot, invalid, &|| false).is_err());
    assert_eq!(project, before);
}
