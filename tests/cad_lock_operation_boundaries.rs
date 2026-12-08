//! Regression coverage of the existing independent CAD scene contract.
//! A captured ObjectId stands in for a command's already-selected target;
//! this is not a test of the still-unintegrated native viewport picker.

use nodes::cad_scene::{CadLayerStyle, CadMetadata, IDENTITY_TRANSFORM, ObjectId, SourceSlot};
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{self, History, Project};

fn project() -> Project {
    Project::new("CAD lock boundary", Graph::default())
}

fn insert(p: &mut Project, layer: &str) -> ObjectId {
    p.cad_insert(
        &Value::Point([1., 2., 3.]),
        CadMetadata {
            layer: layer.into(),
            ..Default::default()
        },
        &|| false,
    )
    .unwrap()
}

fn set_object_lock(p: &mut Project, id: ObjectId, locked: bool) {
    let object = p.cad_scene.get(id).unwrap();
    let metadata = object.metadata().clone();
    let mut local = object.presentation().clone();
    local.locked = locked;
    p.cad_set_object_properties(id, metadata, local).unwrap();
}

fn set_layer_lock(p: &mut Project, layer: &str, locked: bool) {
    p.cad_set_layer_style(
        layer,
        CadLayerStyle {
            locked,
            ..Default::default()
        },
    )
    .unwrap();
}

fn selectable(p: &Project, id: ObjectId) -> bool {
    p.cad_scene
        .cad_effective_presentation(id)
        .is_some_and(|style| style.selectable())
}

fn assert_locked_rejects_edits(p: &mut Project, selected: ObjectId) {
    assert!(!selectable(p, selected));
    assert!(p.cad_scene.cad_effective_presentation(selected).unwrap().locked);
    let before = p.clone();
    let bytes = persistence::encode_normal_copy(p).unwrap();

    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = 17.;
    let error = p.cad_set_transform(selected, transform, &|| false).unwrap_err();
    assert!(error.contains("ロック"), "{error}");
    assert_eq!(*p, before);

    let error = p
        .cad_replace_geometry(selected, &Value::Point([9., 8., 7.]), &|| false)
        .unwrap_err();
    assert!(error.contains("ロック"), "{error}");
    assert_eq!(*p, before);

    let error = p.cad_remove(selected).unwrap_err();
    assert!(error.contains("ロック"), "{error}");
    assert_eq!(*p, before);
    assert_eq!(persistence::encode_normal_copy(p).unwrap(), bytes);
}

#[test]
fn captured_id_cannot_move_replace_or_delete_after_object_lock() {
    let mut p = project();
    let selected = insert(&mut p, "parts");
    let other = insert(&mut p, "parts");
    assert!(selectable(&p, selected));
    assert!(selectable(&p, other));
    let original = p.cad_scene.get(selected).unwrap().clone();

    let mut history = History::default();
    history.checkpoint(&p);
    set_object_lock(&mut p, selected, true);
    assert_locked_rejects_edits(&mut p, selected);
    assert!(selectable(&p, other));

    // Undo and redo restore effective eligibility; the captured ID is unchanged.
    assert!(history.undo(&mut p));
    assert!(selectable(&p, selected));
    assert_eq!(p.cad_scene.get(selected), Some(&original));
    assert!(history.redo(&mut p));
    assert_locked_rejects_edits(&mut p, selected);

    // Explicit management remains available, including unlocking.
    set_object_lock(&mut p, selected, false);
    assert!(selectable(&p, selected));
    assert_eq!(p.cad_scene.get(selected), Some(&original));
    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = 17.;
    p.cad_set_transform(selected, transform, &|| false).unwrap();
    assert_eq!(
        p.cad_scene.get(selected).unwrap().world_value(&|| false).unwrap(),
        Value::Point([18., 2., 3.])
    );
    p.cad_remove(selected).unwrap();
    assert!(!selectable(&p, selected));
    assert!(selectable(&p, other));
}

#[test]
fn inherited_and_local_locks_are_independent_after_capture_and_reload() {
    let mut p = project();
    let selected = insert(&mut p, "assembly/outer/bolt");
    let sibling = insert(&mut p, "assembly-other/outer");
    assert!(selectable(&p, selected));

    set_layer_lock(&mut p, "assembly", true);
    // A child override cannot clear the parent's lock.
    set_layer_lock(&mut p, "assembly/outer", false);
    assert_locked_rejects_edits(&mut p, selected);
    assert!(selectable(&p, sibling));

    // A local lock remains after the parent is explicitly unlocked.
    set_object_lock(&mut p, selected, true);
    set_layer_lock(&mut p, "assembly", false);
    assert_locked_rejects_edits(&mut p, selected);
    set_layer_lock(&mut p, "assembly", true);
    set_object_lock(&mut p, selected, false);
    assert_locked_rejects_edits(&mut p, selected);

    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let mut p = persistence::decode_project(&bytes).unwrap();
    assert_locked_rejects_edits(&mut p, selected);
    assert!(selectable(&p, sibling));
    set_layer_lock(&mut p, "assembly", false);
    assert!(selectable(&p, selected));
    p.cad_replace_geometry(selected, &Value::Point([9., 8., 7.]), &|| false)
        .unwrap();
    assert_eq!(
        p.cad_scene.get(selected).unwrap().local_value(&|| false).unwrap(),
        Value::Point([9., 8., 7.])
    );
    p.cad_remove(selected).unwrap();
    assert!(selectable(&p, sibling));
}

#[test]
fn hidden_unlocked_is_not_selectable_but_explicit_id_edits_still_work() {
    let mut p = project();
    let selected = insert(&mut p, "hidden/child");
    p.cad_set_layer_style(
        "hidden",
        CadLayerStyle {
            visible: false,
            ..Default::default()
        },
    )
    .unwrap();
    let effective = p.cad_scene.cad_effective_presentation(selected).unwrap();
    assert!(!effective.visible && !effective.locked && !effective.selectable());
    // Existing direct-ID contract is distinct from interactive selection.
    let mut transform = IDENTITY_TRANSFORM;
    transform[1][3] = 10.;
    p.cad_set_transform(selected, transform, &|| false).unwrap();
    p.cad_replace_geometry(selected, &Value::Point([4., 5., 6.]), &|| false)
        .unwrap();
    assert_eq!(
        p.cad_scene.get(selected).unwrap().world_value(&|| false).unwrap(),
        Value::Point([4., 15., 6.])
    );
    p.cad_remove(selected).unwrap();
    assert!(p.cad_scene.get(selected).is_none());
}

#[test]
fn source_refresh_rechecks_lock_after_bake_and_source_change() {
    let mut p = project();
    let source = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    p.graph
        .bake_node(source, &Tree::single(Value::Point([1., 2., 3.])))
        .unwrap();
    let selected = p
        .cad_bake(
            SourceSlot {
                node: source,
                path: vec![0],
                index: 0,
            },
            CadMetadata {
                layer: "source/child".into(),
                ..Default::default()
            },
            &|| false,
        )
        .unwrap();
    assert!(selectable(&p, selected));
    set_layer_lock(&mut p, "source", true);
    p.graph.unbake_node(source).unwrap();
    p.graph
        .bake_node(source, &Tree::single(Value::Point([7., 8., 9.])))
        .unwrap();
    let before = p.clone();
    let error = p.cad_refresh_source(selected, &|| false).unwrap_err();
    assert!(error.contains("ロック"), "{error}");
    assert_eq!(p, before);
    set_layer_lock(&mut p, "source", false);
    p.cad_refresh_source(selected, &|| false).unwrap();
    assert_eq!(
        p.cad_scene.get(selected).unwrap().local_value(&|| false).unwrap(),
        Value::Point([7., 8., 9.])
    );
    assert_eq!(p.graph, before.graph);
}
