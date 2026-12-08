//! Exercise the real independent CAD operation boundary after lock changes.
//! The viewport selection owner is not integrated on this prerequisite.
use nodes::cad_scene::{CadLayerStyle, CadMetadata, ObjectId, SourceSlot, IDENTITY_TRANSFORM};
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{self, History, Project};

fn metadata(layer: &str) -> CadMetadata {
    CadMetadata {
        layer: layer.into(),
        ..Default::default()
    }
}

fn add(p: &mut Project, layer: &str) -> ObjectId {
    p.cad_insert(&Value::Point([1., 2., 3.]), metadata(layer), &|| false)
        .unwrap()
}

fn set_object_lock(p: &mut Project, id: ObjectId, locked: bool) {
    let object = p.cad_scene.get(id).unwrap();
    let metadata = object.metadata().clone();
    let mut local = object.presentation().clone();
    local.locked = locked;
    p.cad_set_object_properties(id, metadata, local).unwrap();
}

fn set_layer_lock(p: &mut Project, path: &str, locked: bool) {
    let mut style = p
        .cad_scene
        .cad_layer_style(path)
        .cloned()
        .unwrap_or_default();
    style.locked = locked;
    p.cad_set_layer_style(path, style).unwrap();
}

fn selectable(p: &Project, id: ObjectId) -> bool {
    p.cad_scene
        .cad_effective_presentation(id)
        .is_some_and(|style| style.selectable())
}

fn translation(x: f64) -> [[f64; 4]; 4] {
    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = x;
    transform
}

fn assert_locked_operations_are_atomic(p: &mut Project, captured_id: ObjectId) {
    let before = p.clone();
    let bytes = persistence::encode_normal_copy(p).unwrap();
    assert!(!selectable(p, captured_id));

    let error = p
        .cad_set_transform(captured_id, translation(12.), &|| false)
        .unwrap_err();
    assert!(error.contains("ロック"), "{error}");
    assert_eq!(*p, before);

    let error = p
        .cad_replace_geometry(captured_id, &Value::Point([9.; 3]), &|| false)
        .unwrap_err();
    assert!(error.contains("ロック"), "{error}");
    assert_eq!(*p, before);

    let error = p.cad_remove(captured_id).unwrap_err();
    assert!(error.contains("ロック"), "{error}");
    assert_eq!(*p, before);
    assert_eq!(persistence::encode_normal_copy(p).unwrap(), bytes);
}

#[test]
fn captured_object_id_cannot_bypass_a_subsequent_local_lock() {
    let mut p = Project::new("CAD", Graph::default());
    let captured_id = add(&mut p, "assembly/part");
    let other = add(&mut p, "assembly/part");
    assert!(selectable(&p, captured_id));
    assert!(selectable(&p, other));
    p.cad_set_transform(captured_id, translation(2.), &|| false)
        .unwrap();

    // The command caller already holds this ID before the lock changes.
    // Exercise actual mutators, not a mock selection implementation.
    set_object_lock(&mut p, captured_id, true);
    assert_locked_operations_are_atomic(&mut p, captured_id);
    assert!(selectable(&p, other));
    p.cad_set_transform(other, translation(3.), &|| false)
        .unwrap();
    p.cad_remove(other).unwrap();

    // Explicit management unlock must remain possible.
    set_object_lock(&mut p, captured_id, false);
    assert!(selectable(&p, captured_id));
    p.cad_set_transform(captured_id, translation(12.), &|| false)
        .unwrap();
    let object = p.cad_scene.get(captured_id).unwrap();
    assert_eq!(object.revision(), 2);
    assert_eq!(
        object.world_value(&|| false).unwrap(),
        Value::Point([13., 2., 3.])
    );
    p.cad_remove(captured_id).unwrap();
    assert!(!selectable(&p, captured_id));
    let before = p.clone();
    assert!(
        p.cad_set_transform(captured_id, translation(1.), &|| false)
            .is_err()
    );
    assert!(p.cad_remove(captured_id).is_err());
    assert_eq!(p, before);
}

#[test]
fn ancestor_and_local_locks_are_independent_and_do_not_leak_to_siblings() {
    let mut p = Project::new("CAD", Graph::default());
    let child = add(&mut p, "assembly/part/bolt");
    let sibling = add(&mut p, "assembly-extra/part");
    assert!(selectable(&p, child));

    // Exercise all combinations of grandparent, parent and local locks.
    for root in [false, true] {
        for parent in [false, true] {
            for local in [false, true] {
                set_layer_lock(&mut p, "assembly", root);
                set_layer_lock(&mut p, "assembly/part", parent);
                set_object_lock(&mut p, child, local);
                let expected_locked = root || parent || local;
                let effective = p.cad_scene.cad_effective_presentation(child).unwrap();
                assert_eq!(effective.locked, expected_locked);
                assert_eq!(effective.selectable(), !expected_locked);
                assert!(selectable(&p, sibling));
                if expected_locked {
                    assert_locked_operations_are_atomic(&mut p, child);
                } else {
                    let mut candidate = p.clone();
                    candidate
                        .cad_set_transform(child, translation(7.), &|| false)
                        .unwrap();
                    candidate.cad_remove(child).unwrap();
                    assert!(candidate.cad_scene.get(sibling).is_some());
                }
            }
        }
    }

    // A child-local unlock cannot override its locked ancestor.
    set_object_lock(&mut p, child, false);
    set_layer_lock(&mut p, "assembly/part", false);
    assert_locked_operations_are_atomic(&mut p, child);
    set_layer_lock(&mut p, "assembly", false);
    assert!(selectable(&p, child));
}

#[test]
fn history_and_reload_recheck_current_effective_lock() {
    let mut p = Project::new("CAD", Graph::default());
    let captured_id = add(&mut p, "assembly/part");
    let mut history = History::default();
    history.checkpoint(&p);
    set_layer_lock(&mut p, "assembly", true);
    assert_locked_operations_are_atomic(&mut p, captured_id);
    assert!(history.undo(&mut p));
    assert!(selectable(&p, captured_id));
    assert!(history.redo(&mut p));
    assert_locked_operations_are_atomic(&mut p, captured_id);

    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let mut restored = persistence::decode_project(&bytes).unwrap();
    assert_locked_operations_are_atomic(&mut restored, captured_id);
    set_layer_lock(&mut restored, "assembly", false);
    assert!(selectable(&restored, captured_id));
    restored.cad_remove(captured_id).unwrap();
}

#[test]
fn locked_bake_source_refresh_does_not_replace_independent_geometry() {
    let mut p = Project::new("CAD", Graph::default());
    let source = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    p.graph
        .bake_node(source, &Tree::single(Value::Point([1., 2., 3.])))
        .unwrap();
    let id = p
        .cad_bake(
            SourceSlot {
                node: source,
                path: vec![0],
                index: 0,
            },
            metadata("assembly/part"),
            &|| false,
        )
        .unwrap();
    p.graph.node_mut(source).unwrap().baked = None;
    p.graph
        .bake_node(source, &Tree::single(Value::Point([4., 5., 6.])))
        .unwrap();
    set_layer_lock(&mut p, "assembly", true);
    let before = p.clone();
    let error = p.cad_refresh_source(id, &|| false).unwrap_err();
    assert!(error.contains("ロック"), "{error}");
    assert_eq!(p, before);

    set_layer_lock(&mut p, "assembly", false);
    p.cad_refresh_source(id, &|| false).unwrap();
    let object = p.cad_scene.get(id).unwrap();
    assert_eq!(object.revision(), 1);
    assert_eq!(
        object.local_value(&|| false).unwrap(),
        Value::Point([4., 5., 6.])
    );
}

#[test]
fn visibility_is_not_a_new_mutation_lock() {
    let mut p = Project::new("CAD", Graph::default());
    let id = add(&mut p, "assembly/part");
    p.cad_set_layer_style(
        "assembly",
        CadLayerStyle {
            visible: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!selectable(&p, id));
    assert!(!p.cad_scene.cad_effective_presentation(id).unwrap().locked);
    // The existing API guards lock, not visibility. Preserve that distinction.
    p.cad_set_transform(id, translation(5.), &|| false)
        .unwrap();
    p.cad_remove(id).unwrap();
}
