//! Boundary regressions for the existing independent CAD document API.
//! Captured IDs model stale operation targets, not real viewport selection.
use nodes::cad_scene::{
    CadLayerStyle, CadMetadata, CadObjectPresentation, IDENTITY_TRANSFORM, ObjectId, SourceSlot,
    Transform,
};
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};

fn project() -> Project {
    Project::new("ロック境界", Graph::default())
}

fn metadata(layer: &str) -> CadMetadata {
    CadMetadata {
        name: "部品".into(),
        layer: layer.into(),
        ..Default::default()
    }
}

fn add_point(p: &mut Project, layer: &str) -> ObjectId {
    p.cad_insert(&Value::Point([1., 2., 3.]), metadata(layer), &|| false)
        .unwrap()
}

fn layer_lock(p: &mut Project, layer: &str, locked: bool) {
    let mut style = p
        .cad_scene
        .cad_layer_style(layer)
        .cloned()
        .unwrap_or_default();
    style.locked = locked;
    p.cad_set_layer_style(layer, style).unwrap();
}

fn object_lock(p: &mut Project, id: ObjectId, locked: bool) {
    let object = p.cad_scene.get(id).unwrap();
    let metadata = object.metadata().clone();
    let mut presentation = object.presentation().clone();
    presentation.locked = locked;
    p.cad_set_object_properties(id, metadata, presentation)
        .unwrap();
}

fn selectable(p: &Project, id: ObjectId) -> bool {
    p.cad_scene
        .cad_effective_presentation(id)
        .is_some_and(|style| style.selectable())
}

fn translation() -> Transform {
    let mut m = IDENTITY_TRANSFORM;
    m[0][3] = 10.;
    m
}

fn assert_lock_error(result: Result<(), String>) {
    let error = result.expect_err("locked target was modified");
    assert!(error.contains("ロック"), "{error}");
}

fn assert_blocked(p: &mut Project, id: ObjectId) {
    let before = p.clone();
    let bytes = persistence::encode_normal_copy(p).unwrap();

    assert_lock_error(p.cad_set_transform(id, translation(), &|| false));
    assert_eq!(*p, before);
    assert_lock_error(p.cad_replace_geometry(id, &Value::Point([9.; 3]), &|| false));
    assert_eq!(*p, before);
    assert_lock_error(p.cad_remove(id));
    assert_eq!(*p, before);
    assert_eq!(persistence::encode_normal_copy(p).unwrap(), bytes);
}

#[test]
fn every_ancestor_and_local_lock_combination_reaches_the_operation_boundary() {
    // Three ancestor/assigned layer bits and one object bit. The oracle
    // depends only on the independent OR truth table, not the implementation.
    for mask in 0..16 {
        let mut p = project();
        let id = add_point(&mut p, "製品/外装/ねじ");
        let sibling = add_point(&mut p, "製品別/外装");
        let sibling_before = p.cad_scene.get(sibling).unwrap().clone();

        layer_lock(&mut p, "製品", mask & 1 != 0);
        layer_lock(&mut p, "製品/外装", mask & 2 != 0);
        layer_lock(&mut p, "製品/外装/ねじ", mask & 4 != 0);
        object_lock(&mut p, id, mask & 8 != 0);

        let style = p.cad_scene.cad_effective_presentation(id).unwrap();
        assert!(style.visible, "mask={mask}");
        assert_eq!(style.locked, mask != 0, "mask={mask}");
        assert_eq!(selectable(&p, id), mask == 0, "mask={mask}");
        assert!(selectable(&p, sibling));
        if mask == 0 {
            p.cad_set_transform(id, translation(), &|| false).unwrap();
            assert_eq!(
                p.cad_scene.get(id).unwrap().world_value(&|| false).unwrap(),
                Value::Point([11., 2., 3.])
            );
            p.cad_replace_geometry(id, &Value::Point([4., 5., 6.]), &|| false)
                .unwrap();
            assert_eq!(
                p.cad_scene.get(id).unwrap().world_value(&|| false).unwrap(),
                Value::Point([14., 5., 6.])
            );
            p.cad_remove(id).unwrap();
            assert!(p.cad_scene.get(id).is_none());
        } else {
            assert_blocked(&mut p, id);
        }
        assert_eq!(p.cad_scene.get(sibling), Some(&sibling_before));
    }
}

#[test]
fn captured_id_is_rechecked_after_lock_unlock_and_reassignment() {
    let mut p = project();
    let id = add_point(&mut p, "製品/外装");
    assert!(selectable(&p, id));
    // Capture the ID before flags change, as a pending move/delete might do.
    let captured = id;

    object_lock(&mut p, id, true);
    assert!(!selectable(&p, captured));
    assert_blocked(&mut p, captured);

    layer_lock(&mut p, "製品", true);
    object_lock(&mut p, id, false);
    assert!(!selectable(&p, captured));
    assert_blocked(&mut p, captured);

    layer_lock(&mut p, "製品/外装", true);
    layer_lock(&mut p, "製品", false);
    assert!(!selectable(&p, captured));
    assert_blocked(&mut p, captured);

    // Management must remain available to reassign or unlock objects.
    let object = p.cad_scene.get(id).unwrap();
    let mut properties = object.metadata().clone();
    properties.layer = "別/部品".into();
    let local = object.presentation().clone();
    p.cad_set_object_properties(id, properties, local).unwrap();
    assert!(selectable(&p, captured));
    assert_eq!(p.cad_scene.get(id).unwrap().revision(), 0);

    // Moving an ancestor under a locked parent must be reflected immediately,
    // without changing the object's ID, geometry or local unlocked flag.
    layer_lock(&mut p, "固定", true);
    p.cad_move_layer("別", "固定/別").unwrap();
    assert_eq!(p.cad_scene.get(id).unwrap().metadata().layer, "固定/別/部品");
    assert!(!p.cad_scene.get(id).unwrap().presentation().locked);
    assert!(!selectable(&p, captured));
    assert_blocked(&mut p, captured);

    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let mut p = persistence::decode_project(&bytes).unwrap();
    assert!(!selectable(&p, captured));
    assert_blocked(&mut p, captured);
    layer_lock(&mut p, "固定", false);
    assert!(selectable(&p, captured));
    p.cad_set_transform(captured, translation(), &|| false)
        .unwrap();
    p.cad_remove(captured).unwrap();
    assert!(p.cad_scene.get(captured).is_none());
}

#[test]
fn source_refresh_rechecks_lock_even_with_a_valid_changed_source() {
    let mut p = project();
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
            metadata("製品/外装"),
            &|| false,
        )
        .unwrap();
    assert!(selectable(&p, id));

    // A valid new source means the rejection cannot be explained by a
    // missing source or incompatible geometry.
    p.graph.unbake_node(source).unwrap();
    p.graph
        .bake_node(source, &Tree::single(Value::Point([4., 5., 6.])))
        .unwrap();
    layer_lock(&mut p, "製品", true);
    let before = p.clone();
    assert_lock_error(p.cad_refresh_source(id, &|| false));
    assert_eq!(p, before);
    object_lock(&mut p, id, true);
    layer_lock(&mut p, "製品", false);
    let before = p.clone();
    assert_lock_error(p.cad_refresh_source(id, &|| false));
    assert_eq!(p, before);

    object_lock(&mut p, id, false);
    let graph = p.graph.clone();
    p.cad_refresh_source(id, &|| false).unwrap();
    assert_eq!(p.graph, graph);
    let object = p.cad_scene.get(id).unwrap();
    assert_eq!(
        object.local_value(&|| false).unwrap(),
        Value::Point([4., 5., 6.])
    );
    assert_eq!(object.revision(), 1);
}

#[test]
fn hidden_unlocked_direct_ids_remain_editable_but_not_selectable() {
    // Visibility is a selection rule, not an additional direct-edit lock.
    // Preserve the documented management/API contract while guarding locks.
    let mut p = project();
    let id = add_point(&mut p, "製品/外装");
    p.cad_set_layer_style(
        "製品",
        CadLayerStyle {
            visible: false,
            ..Default::default()
        },
    )
    .unwrap();
    let object = p.cad_scene.get(id).unwrap();
    let metadata = object.metadata().clone();
    p.cad_set_object_properties(
        id,
        metadata,
        CadObjectPresentation {
            visible: false,
            ..Default::default()
        },
    )
    .unwrap();
    let effective = p.cad_scene.cad_effective_presentation(id).unwrap();
    assert!(!effective.visible && !effective.locked);
    assert!(!selectable(&p, id));
    p.cad_set_transform(id, translation(), &|| false).unwrap();
    p.cad_replace_geometry(id, &Value::Point([4., 5., 6.]), &|| false)
        .unwrap();
    p.cad_remove(id).unwrap();
    assert!(p.cad_scene.get(id).is_none());
}
