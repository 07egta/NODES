use nodes::cad_scene::{CadLayerStyle, CadMetadata, ObjectId};
use nodes::model::{Graph, Value};
use nodes::persistence::{self, Project};
use std::collections::BTreeMap;

fn project() -> Project {
    Project::new("所属変更", Graph::default())
}

fn add(p: &mut Project, name: &str, layer: &str, x: f64) -> ObjectId {
    p.cad_insert(
        &Value::Point([x, 0.0, 0.0]),
        CadMetadata {
            name: name.into(),
            layer: layer.into(),
            color: [10, 20, 30, 140],
            attributes: BTreeMap::from([("part".into(), name.into())]),
        },
        &|| false,
    )
    .unwrap()
}

fn style(locked: bool) -> CadLayerStyle {
    CadLayerStyle {
        locked,
        ..Default::default()
    }
}

#[test]
fn multiple_selected_objects_move_to_existing_nested_layer_without_touching_other_data() {
    let mut p = project();
    let a = add(&mut p, "A", "元/子", 1.0);
    let b = add(&mut p, "B", "元/子", 2.0);
    let other = add(&mut p, "C", "元/子", 3.0);
    p.cad_set_layer_style("移動先/子/孫", style(false)).unwrap();
    let before = p.clone();
    assert_eq!(
        p.cad_reassign_objects_to_layer(&[b, a], "移動先/子/孫")
            .unwrap(),
        2
    );
    for id in [a, b] {
        let now = p.cad_scene.get(id).unwrap();
        let old = before.cad_scene.get(id).unwrap();
        assert_eq!(now.metadata().layer, "移動先/子/孫");
        assert_eq!(now.metadata().name, old.metadata().name);
        assert_eq!(now.metadata().attributes, old.metadata().attributes);
        assert_eq!(now.metadata().color, old.metadata().color);
        assert_eq!(now.presentation(), old.presentation());
        assert_eq!(now.revision(), old.revision());
        assert_eq!(now.transform(), old.transform());
        assert_eq!(now.source(), old.source());
        assert_eq!(
            now.local_value(&|| false).unwrap(),
            old.local_value(&|| false).unwrap()
        );
    }
    assert_eq!(p.cad_scene.get(other), before.cad_scene.get(other));
    assert_eq!(p.graph, before.graph);
    let bytes = persistence::encode_normal_copy(&p).unwrap();
    assert_eq!(persistence::decode_project(&bytes).unwrap(), p);
    assert_eq!(
        p.cad_reassign_objects_to_layer(&[a, b], "移動先/子/孫")
            .unwrap(),
        0
    );
}

#[test]
fn empty_selection_and_stale_or_duplicate_ids_never_partially_commit() {
    let mut p = project();
    let a = add(&mut p, "A", "Old", 1.0);
    let deleted = add(&mut p, "Deleted", "Old", 2.0);
    p.cad_set_layer_style("Target", style(false)).unwrap();
    assert_eq!(p.cad_reassign_objects_to_layer(&[], "Target").unwrap(), 0);
    p.cad_remove(deleted).unwrap();
    let before = p.clone();
    for ids in [vec![a, deleted], vec![deleted, a], vec![a, a]] {
        assert!(p.cad_reassign_objects_to_layer(&ids, "Target").is_err());
        assert_eq!(p, before);
    }
    assert!(p.cad_reassign_objects_to_layer(&[a], "Missing").is_err());
    assert_eq!(p, before);
}

#[test]
fn destination_parent_lock_is_rechecked_and_preserves_scene_on_failure() {
    let mut p = project();
    let a = add(&mut p, "A", "Original", 1.0);
    let b = add(&mut p, "B", "Original", 2.0);
    p.cad_set_layer_style("Assembly/Child", style(false))
        .unwrap();
    p.cad_set_layer_style("Assembly", style(true)).unwrap();
    let locked = p.clone();
    assert!(
        p.cad_reassign_objects_to_layer(&[a, b], "Assembly/Child")
            .is_err()
    );
    assert_eq!(p, locked);
    p.cad_set_layer_style("Assembly", style(false)).unwrap();
    assert_eq!(
        p.cad_reassign_objects_to_layer(&[a, b], "Assembly/Child")
            .unwrap(),
        2
    );
    assert!(
        p.cad_scene
            .cad_effective_presentation(a)
            .unwrap()
            .selectable()
    );
}

#[test]
fn locked_source_is_metadata_manageable_but_locked_destination_is_not() {
    let mut p = project();
    let id = add(&mut p, "Part", "LockedSource/Child", 1.0);
    p.cad_set_layer_style("LockedSource", style(true)).unwrap();
    p.cad_set_layer_style("Open", style(false)).unwrap();
    assert_eq!(p.cad_reassign_objects_to_layer(&[id], "Open").unwrap(), 1);
    assert_eq!(p.cad_scene.get(id).unwrap().metadata().layer, "Open");
    assert!(
        p.cad_scene
            .cad_effective_presentation(id)
            .unwrap()
            .selectable()
    );
}
