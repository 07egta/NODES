//! Regression fixtures for the existing independent CAD lock boundary.
//! A retained ObjectId models a caller's stale selection; this is not a
//! viewport or object-list selection implementation.

use nodes::cad_scene::{CadLayerStyle, CadMetadata, IDENTITY_TRANSFORM, ObjectId, SourceSlot};
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{self, History, Project};

fn project() -> Project {
    Project::new("CAD lock boundary", Graph::default())
}

fn metadata(layer: &str) -> CadMetadata {
    CadMetadata {
        name: layer.into(),
        layer: layer.into(),
        ..Default::default()
    }
}

fn insert(p: &mut Project, layer: &str, x: f64) -> ObjectId {
    p.cad_insert(&Value::Point([x, 0., 0.]), metadata(layer), &|| false)
        .unwrap()
}

fn selectable(p: &Project, id: ObjectId) -> bool {
    p.cad_scene
        .cad_effective_presentation(id)
        .is_some_and(|style| style.selectable())
}

fn set_object_lock(p: &mut Project, id: ObjectId, locked: bool) {
    let object = p.cad_scene.get(id).unwrap();
    let metadata = object.metadata().clone();
    let mut presentation = object.presentation().clone();
    presentation.locked = locked;
    p.cad_set_object_properties(id, metadata, presentation)
        .unwrap();
}

fn set_layer_lock(p: &mut Project, layer: &str, locked: bool) {
    let mut style = p
        .cad_scene
        .cad_layer_style(layer)
        .cloned()
        .unwrap_or_default();
    style.locked = locked;
    p.cad_set_layer_style(layer, style).unwrap();
}

fn translation() -> [[f64; 4]; 4] {
    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = 12.;
    transform
}

fn assert_locked_edits_rejected(p: &mut Project, id: ObjectId) {
    let before = p.clone();
    let bytes = persistence::encode_normal_copy(p).unwrap();
    assert!(!selectable(p, id));
    assert!(
        p.cad_set_transform(id, translation(), &|| false)
            .unwrap_err()
            .contains("ロック")
    );
    assert_eq!(*p, before);
    assert!(
        p.cad_replace_geometry(id, &Value::Point([9., 0., 0.]), &|| false)
            .unwrap_err()
            .contains("ロック")
    );
    assert_eq!(*p, before);
    assert!(p.cad_remove(id).unwrap_err().contains("ロック"));
    assert_eq!(*p, before);
    assert_eq!(persistence::encode_normal_copy(p).unwrap(), bytes);
}

#[test]
fn retained_id_is_rechecked_after_local_lock_and_unlock() {
    let mut p = project();
    let retained = insert(&mut p, "Parts", 1.);
    let sibling = insert(&mut p, "Parts", 2.);
    assert!(selectable(&p, retained));
    assert!(selectable(&p, sibling));
    let sibling_before = p.cad_scene.get(sibling).unwrap().clone();

    // A caller may already hold this ID when the object becomes locked.
    // No cached admission can authorize a subsequent geometry mutation.
    set_object_lock(&mut p, retained, true);
    assert_locked_edits_rejected(&mut p, retained);
    assert!(selectable(&p, sibling));
    assert_eq!(p.cad_scene.get(sibling), Some(&sibling_before));

    set_object_lock(&mut p, retained, false);
    assert!(selectable(&p, retained));
    p.cad_set_transform(retained, translation(), &|| false)
        .unwrap();
    assert_eq!(
        p.cad_scene
            .get(retained)
            .unwrap()
            .world_value(&|| false)
            .unwrap(),
        Value::Point([13., 0., 0.])
    );
    p.cad_replace_geometry(retained, &Value::Point([9., 0., 0.]), &|| false)
        .unwrap();
    p.cad_remove(retained).unwrap();
    assert!(!selectable(&p, retained));
    assert!(p.cad_scene.get(retained).is_none());
    assert_eq!(p.cad_scene.get(sibling), Some(&sibling_before));
}

#[test]
fn parent_lock_is_live_and_does_not_leak_to_prefix_sibling() {
    let mut p = project();
    let inherited = insert(&mut p, "Assembly/Child/Grandchild", 1.);
    let local = insert(&mut p, "Assembly/Child", 2.);
    let outside = insert(&mut p, "AssemblyOther/Child", 3.);
    p.cad_set_layer_style("Assembly/Child", CadLayerStyle::default())
        .unwrap();
    assert!(selectable(&p, inherited));
    assert!(selectable(&p, local));
    set_object_lock(&mut p, local, true);

    set_layer_lock(&mut p, "Assembly", true);
    // Explicitly unlocked child cannot override the locked ancestor.
    set_layer_lock(&mut p, "Assembly/Child", false);
    assert_locked_edits_rejected(&mut p, inherited);
    assert_locked_edits_rejected(&mut p, local);
    assert!(selectable(&p, outside));
    let inherited_before = p.cad_scene.get(inherited).unwrap().clone();
    let local_before = p.cad_scene.get(local).unwrap().clone();
    p.cad_set_transform(outside, translation(), &|| false)
        .unwrap();
    assert_eq!(p.cad_scene.get(inherited), Some(&inherited_before));
    assert_eq!(p.cad_scene.get(local), Some(&local_before));

    // Unlocking the parent preserves the object's own lock.
    set_layer_lock(&mut p, "Assembly", false);
    assert!(selectable(&p, inherited));
    assert_locked_edits_rejected(&mut p, local);
    p.cad_remove(inherited).unwrap();
    set_object_lock(&mut p, local, false);
    assert!(selectable(&p, local));
    p.cad_remove(local).unwrap();
    assert!(p.cad_scene.get(outside).is_some());
}

#[test]
fn undo_redo_and_reload_recheck_the_same_retained_id() {
    let mut p = project();
    let id = insert(&mut p, "Parent/Child", 1.);
    let mut history = History::default();
    history.checkpoint(&p);
    set_layer_lock(&mut p, "Parent", true);
    assert_locked_edits_rejected(&mut p, id);
    assert!(history.undo(&mut p));
    assert!(selectable(&p, id));
    assert!(history.redo(&mut p));
    assert_locked_edits_rejected(&mut p, id);
    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let mut restored = persistence::decode_project(&bytes).unwrap();
    assert_locked_edits_rejected(&mut restored, id);
    set_layer_lock(&mut restored, "Parent", false);
    assert!(selectable(&restored, id));
    restored
        .cad_set_transform(id, translation(), &|| false)
        .unwrap();
}

#[test]
fn locked_source_refresh_refuses_even_a_valid_changed_source() {
    let mut p = project();
    let source = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    p.graph
        .bake_node(source, &Tree::single(Value::Point([1., 0., 0.])))
        .unwrap();
    let id = p
        .cad_bake(
            SourceSlot {
                node: source,
                path: vec![0],
                index: 0,
            },
            metadata("Parent/Child"),
            &|| false,
        )
        .unwrap();
    assert!(selectable(&p, id));
    set_layer_lock(&mut p, "Parent", true);
    p.graph
        .bake_node(source, &Tree::single(Value::Point([8., 0., 0.])))
        .unwrap();
    let before = p.clone();
    assert!(
        p.cad_refresh_source(id, &|| false)
            .unwrap_err()
            .contains("ロック")
    );
    assert_eq!(p, before);
    set_layer_lock(&mut p, "Parent", false);
    p.cad_refresh_source(id, &|| false).unwrap();
    let object = p.cad_scene.get(id).unwrap();
    assert_eq!(
        object.local_value(&|| false).unwrap(),
        Value::Point([8., 0., 0.])
    );
    assert_eq!(object.revision(), 1);
}
