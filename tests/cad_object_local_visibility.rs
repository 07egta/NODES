//! Object-local visibility is presentation, not deletion or evaluation masking.
//! This exercises the existing independent scene API, not a viewport picker.
use nodes::cad_scene::{
    CadLineType, CadMetadata, IDENTITY_TRANSFORM, ObjectId, SourceSlot,
};
use nodes::engine::Evaluator;
use nodes::model::{Graph, Mesh, NodeKind, Tree, Value};
use nodes::persistence::{self, History, Project};
use std::sync::Arc;

fn mesh(x: f64) -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: vec![[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]],
        triangles: vec![[0, 1, 2]],
    }))
}

fn metadata(name: &str) -> CadMetadata {
    CadMetadata {
        name: name.into(),
        layer: "VisibilityFixture".into(),
        color: [12, 34, 56, 255],
        ..Default::default()
    }
}

fn set_visible(p: &mut Project, id: ObjectId, visible: bool) {
    let object = p.cad_scene.get(id).unwrap();
    let metadata = object.metadata().clone();
    let mut local = object.presentation().clone();
    local.visible = visible;
    p.cad_set_object_properties(id, metadata, local).unwrap();
}

fn assert_visibility(p: &Project, id: ObjectId, expected: bool) {
    assert_eq!(p.cad_scene.get(id).unwrap().presentation().visible, expected);
    let effective = p.cad_scene.cad_effective_presentation(id).unwrap();
    assert_eq!(effective.visible, expected);
    assert!(!effective.locked);
    assert_eq!(effective.selectable(), expected);
}

#[test]
fn local_hide_show_preserves_baked_geometry_and_live_graph_outputs() {
    let mut p = Project::new("Visibility", Graph::default());
    let source = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    p.graph.bake_node(source, &Tree::single(mesh(0.))).unwrap();
    let id = p
        .cad_bake(
            SourceSlot {
                node: source,
                path: vec![0],
                index: 0,
            },
            metadata("Baked"),
            &|| false,
        )
        .unwrap();
    let sibling = p
        .cad_insert(
            &Value::Point([7., 8., 9.]),
            metadata("Direct"),
            &|| false,
        )
        .unwrap();
    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = 12.;
    p.cad_set_transform(id, transform, &|| false).unwrap();
    let object = p.cad_scene.get(id).unwrap();
    let mut local = object.presentation().clone();
    local.line_type = Some(CadLineType::Dotted);
    p.cad_set_object_properties(id, metadata("Baked"), local)
        .unwrap();

    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    let sink = p.graph.add(NodeKind::Reroute, [200., 0.]).unwrap();
    p.cad_connect(reference, sink, "value").unwrap();

    let before = p.clone();
    let bytes = persistence::encode_normal_copy(&before).unwrap();
    let original = before.cad_scene.get(id).unwrap();
    let diagnostics = before.cad_scene.diagnostics(&before.graph);
    let assert_payload = |p: &Project, visible: bool| {
        assert_visibility(p, id, visible);
        assert_visibility(p, sibling, true);
        assert_eq!(p.cad_scene.objects().len(), 2);
        assert_eq!(p.cad_scene.get(sibling), before.cad_scene.get(sibling));
        let object = p.cad_scene.get(id).unwrap();
        assert_eq!(object.id(), id);
        assert_eq!(object.metadata(), original.metadata());
        assert_eq!(object.source(), original.source());
        assert_eq!(object.revision(), original.revision());
        assert_eq!(object.transform(), transform);
        assert_eq!(object.presentation().line_type, Some(CadLineType::Dotted));
        assert_eq!(object.local_value(&|| false).unwrap(), mesh(0.));
        assert_eq!(object.world_value(&|| false).unwrap(), mesh(12.));
        assert_eq!(p.graph, before.graph);
        assert_eq!(p.cad_scene.diagnostics(&p.graph), diagnostics);
        let evaluation = Evaluator::default().evaluate(&p.graph, &|| false);
        assert_eq!(evaluation.outputs[&source], Ok(Tree::single(mesh(0.))));
        assert_eq!(evaluation.outputs[&reference], Ok(Tree::single(mesh(12.))));
        assert_eq!(evaluation.outputs[&sink], Ok(Tree::single(mesh(12.))));
    };
    assert_payload(&p, true);

    set_visible(&mut p, id, false);
    assert_payload(&p, false);
    let hidden_bytes = persistence::encode_normal_copy(&p).unwrap();
    assert_ne!(hidden_bytes, bytes);
    p = persistence::decode_project(&hidden_bytes).unwrap();
    assert_payload(&p, false);
    assert_eq!(persistence::encode_normal_copy(&p).unwrap(), hidden_bytes);

    set_visible(&mut p, id, true);
    assert_payload(&p, true);
    assert_eq!(p, before);
    assert_eq!(persistence::encode_normal_copy(&p).unwrap(), bytes);
}

#[test]
fn local_visibility_is_per_object_and_history_restores_only_the_edited_flag() {
    let mut p = Project::new("Visibility history", Graph::default());
    let a = p
        .cad_insert(&mesh(2.), metadata("A"), &|| false)
        .unwrap();
    let b = p
        .cad_insert(&Value::Point([4., 5., 6.]), metadata("B"), &|| false)
        .unwrap();
    let initial = p.clone();

    set_visible(&mut p, a, false);
    set_visible(&mut p, b, false);
    let both_hidden = p.clone();
    assert_visibility(&p, a, false);
    assert_visibility(&p, b, false);
    let mut history = History::default();
    history.checkpoint(&p);
    set_visible(&mut p, a, true);
    let only_a_visible = p.clone();
    assert_visibility(&p, a, true);
    assert_visibility(&p, b, false);
    assert_eq!(p.cad_scene.get(b), both_hidden.cad_scene.get(b));

    assert!(history.undo(&mut p));
    assert_eq!(p, both_hidden);
    assert!(history.redo(&mut p));
    assert_eq!(p, only_a_visible);
    for _ in 0..3 {
        set_visible(&mut p, a, false);
        assert_eq!(p, both_hidden);
        set_visible(&mut p, a, true);
        assert_eq!(p, only_a_visible);
    }
    set_visible(&mut p, b, true);
    assert_eq!(p, initial);
    assert_eq!(
        persistence::encode_normal_copy(&p).unwrap(),
        persistence::encode_normal_copy(&initial).unwrap()
    );
}
