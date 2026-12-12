//! Boundary regressions for the existing independent CAD document API.
//! Captured IDs model stale operation targets, not real viewport selection.
use nodes::cad_scene::{CadMetadata, IDENTITY_TRANSFORM, ObjectId, Transform};
use nodes::model::{Graph, Value};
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
fn reassignment_and_reparenting_recheck_the_same_captured_id() {
    let mut p = project();
    let id = add_point(&mut p, "自由/部品");
    let sibling = add_point(&mut p, "固定別/部品");
    let sibling_before = p.cad_scene.get(sibling).unwrap().clone();
    assert!(selectable(&p, id));
    let captured = id;
    layer_lock(&mut p, "固定", true);

    // A management operation may deliberately assign a previously selected
    // object to a locked layer, or move it back out again.
    let object = p.cad_scene.get(id).unwrap();
    let mut properties = object.metadata().clone();
    properties.layer = "固定/部品".into();
    let local = object.presentation().clone();
    p.cad_set_object_properties(id, properties, local).unwrap();
    assert!(!selectable(&p, captured));
    assert_blocked(&mut p, captured);

    let object = p.cad_scene.get(id).unwrap();
    let mut properties = object.metadata().clone();
    properties.layer = "自由/部品".into();
    let local = object.presentation().clone();
    p.cad_set_object_properties(id, properties, local).unwrap();
    assert!(selectable(&p, captured));

    // Reparent an implicit ancestor beneath the locked layer, without
    // setting any object-local or child-local lock.
    p.cad_move_layer("自由", "固定/自由").unwrap();
    assert_eq!(
        p.cad_scene.get(id).unwrap().metadata().layer,
        "固定/自由/部品"
    );
    assert!(!p.cad_scene.get(id).unwrap().presentation().locked);
    assert!(!selectable(&p, captured));
    assert_blocked(&mut p, captured);
    assert_eq!(p.cad_scene.get(id).unwrap().revision(), 0);
    assert_eq!(p.cad_scene.get(sibling), Some(&sibling_before));

    // The inherited lock still applies after reload; moving the subtree
    // outside the locked parent releases it without altering the parent.
    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let mut p = persistence::decode_project(&bytes).unwrap();
    assert!(!selectable(&p, captured));
    assert_blocked(&mut p, captured);
    p.cad_move_layer("固定/自由", "自由").unwrap();
    assert!(p.cad_scene.cad_layer_style("固定").unwrap().locked);
    assert!(selectable(&p, captured));
    p.cad_set_transform(captured, translation(), &|| false)
        .unwrap();
    assert_eq!(
        p.cad_scene.get(id).unwrap().world_value(&|| false).unwrap(),
        Value::Point([11., 2., 3.])
    );
    p.cad_remove(captured).unwrap();
    assert!(p.cad_scene.get(captured).is_none());
    assert_eq!(p.cad_scene.get(sibling), Some(&sibling_before));
}
