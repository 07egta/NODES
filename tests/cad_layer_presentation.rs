use nodes::cad_scene::{
    CadLayerStyle, CadLineType, CadMetadata, CadObjectPresentation, IDENTITY_TRANSFORM,
};
use nodes::model::{Graph, Value};
use nodes::persistence::{self, History, Project};
use std::collections::BTreeMap;

fn project() -> Project {
    Project::new("レイヤー", Graph::default())
}

fn metadata(layer: &str, color: [u8; 4]) -> CadMetadata {
    CadMetadata {
        name: "部品".into(),
        layer: layer.into(),
        color,
        attributes: BTreeMap::from([("part.no".into(), "A-01".into())]),
    }
}

#[test]
fn inherited_flags_colors_and_lines_survive_normal_copy_and_history() {
    let mut p = project();
    let a = p
        .cad_insert(
            &Value::Point([1., 2., 3.]),
            metadata("製品/外装/ねじ", [1, 2, 3, 4]),
            &|| false,
        )
        .unwrap();
    let b = p
        .cad_insert(
            &Value::Point([4., 5., 6.]),
            metadata("製品別/外装", [7, 8, 9, 10]),
            &|| false,
        )
        .unwrap();
    let graph = p.graph.clone();
    let a_metadata = p.cad_scene.get(a).unwrap().metadata().clone();
    p.cad_set_object_properties(
        a,
        a_metadata.clone(),
        CadObjectPresentation {
            use_layer_color: true,
            ..Default::default()
        },
    )
    .unwrap();
    p.cad_set_layer_style(
        "製品",
        CadLayerStyle {
            visible: false,
            locked: true,
            color: Some([20, 30, 40, 0]),
            line_type: Some(CadLineType::Dashed),
        },
    )
    .unwrap();
    p.cad_set_layer_style(
        "製品/外装",
        CadLayerStyle {
            color: Some([50, 60, 70, 128]),
            ..Default::default()
        },
    )
    .unwrap();
    p.cad_set_layer_style("空/子", CadLayerStyle::default())
        .unwrap();
    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let mut p = persistence::decode_project(&bytes).unwrap();
    assert_eq!(persistence::encode_normal_copy(&p).unwrap(), bytes);
    assert!(p.cad_scene.cad_layer_paths().contains("空"));
    let style = p.cad_scene.cad_effective_presentation(a).unwrap();
    assert!(!style.visible && style.locked && !style.selectable());
    assert_eq!(style.color, [50, 60, 70, 128]);
    assert_eq!(style.line_type, CadLineType::Dashed);
    assert!(
        p.cad_scene
            .cad_effective_presentation(b)
            .unwrap()
            .selectable()
    );
    let before = p.clone();
    assert!(
        p.cad_replace_geometry(a, &Value::Point([9.; 3]), &|| false)
            .is_err()
    );
    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = 12.;
    assert!(p.cad_set_transform(a, transform, &|| false).is_err());
    assert!(p.cad_remove(a).is_err());
    assert_eq!(p, before);
    let mut history = History::default();
    history.checkpoint(&p);
    p.cad_clear_layer_style("製品").unwrap();
    assert!(
        p.cad_scene
            .cad_effective_presentation(a)
            .unwrap()
            .selectable()
    );
    assert_eq!(p.cad_scene.get(a).unwrap().metadata(), &a_metadata);
    assert_eq!(p.cad_scene.get(a).unwrap().revision(), 0);
    assert_eq!(
        p.cad_scene.get(a).unwrap().world_value(&|| false).unwrap(),
        Value::Point([1., 2., 3.])
    );
    assert_eq!(p.graph, graph);
    assert!(history.undo(&mut p));
    assert_eq!(p, before);
    assert!(history.redo(&mut p));
    assert!(
        p.cad_scene
            .cad_effective_presentation(a)
            .unwrap()
            .selectable()
    );
}

#[test]
fn object_override_legacy_paths_and_invalid_updates_are_safe() {
    let mut p = project();
    let id = p
        .cad_insert(
            &Value::Point([0.; 3]),
            metadata("A//B", [5, 6, 7, 0]),
            &|| false,
        )
        .unwrap();
    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let old = persistence::decode_project(&bytes).unwrap();
    assert_eq!(p, old);
    assert_eq!(old.cad_scene.get(id).unwrap().metadata().layer, "A//B");
    let before = p.clone();
    for invalid in ["", "/A", "A/", "A//B", "A/..", "A/ B", "A/\0"] {
        assert!(
            p.cad_set_layer_style(invalid, CadLayerStyle::default())
                .is_err()
        );
        assert_eq!(p, before);
    }
    p.cad_set_layer_style(
        "A",
        CadLayerStyle {
            locked: true,
            visible: false,
            color: Some([99; 4]),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        p.cad_scene
            .cad_effective_presentation(id)
            .unwrap()
            .selectable()
    );
    let mut metadata = p.cad_scene.get(id).unwrap().metadata().clone();
    metadata.layer = "A/B".into();
    p.cad_set_object_properties(
        id,
        metadata.clone(),
        CadObjectPresentation {
            line_type: Some(CadLineType::Dotted),
            ..Default::default()
        },
    )
    .unwrap();
    let style = p.cad_scene.cad_effective_presentation(id).unwrap();
    assert_eq!(style.color, [5, 6, 7, 0]);
    assert_eq!(style.line_type, CadLineType::Dotted);
    assert!(style.locked && !style.visible);
    let before = p.clone();
    metadata.layer.clear();
    assert!(
        p.cad_set_object_properties(id, metadata, Default::default())
            .is_err()
    );
    assert_eq!(p, before);
}

#[test]
fn unused_presentation_does_not_change_legacy_document_and_empty_layer_is_saved() {
    let mut p = project();
    let old = persistence::encode_normal_copy(&p).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&old).unwrap();
    assert!(value.get("cad_scene").is_none());
    p.cad_set_layer_style("空", CadLayerStyle::default())
        .unwrap();
    let data = persistence::encode_normal_copy(&p).unwrap();
    let mut p = persistence::decode_project(&data).unwrap();
    assert!(p.cad_scene.cad_layer_style("空").is_some());
    p.cad_clear_layer_style("空").unwrap();
    assert_eq!(persistence::encode_normal_copy(&p).unwrap(), old);
}

#[test]
fn move_layer_preserves_ids_metadata_geometry_and_rejects_collisions() {
    let mut p = project();
    let a = p
        .cad_insert(
            &Value::Point([1., 2., 3.]),
            metadata("製品/外装/ねじ", [1, 2, 3, 4]),
            &|| false,
        )
        .unwrap();
    let b = p
        .cad_insert(
            &Value::Point([4., 5., 6.]),
            metadata("製品/外装別", [7, 8, 9, 10]),
            &|| false,
        )
        .unwrap();
    let c = p
        .cad_insert(
            &Value::Point([0.; 3]),
            metadata("別/既存/子", [0; 4]),
            &|| false,
        )
        .unwrap();
    let layer = CadLayerStyle {
        locked: true,
        visible: false,
        line_type: Some(CadLineType::DashDot),
        ..Default::default()
    };
    p.cad_set_layer_style("製品/外装", layer.clone())
        .unwrap();
    p.cad_set_layer_style("製品/外装/空", CadLayerStyle::default())
        .unwrap();
    let before = p.clone();
    for destination in ["別/既存", "製品/外装/子", "製品", "別//空"] {
        assert!(p.cad_move_layer("製品/外装", destination).is_err());
        assert_eq!(p, before);
    }
    p.cad_move_layer("製品/外装", "別/外装").unwrap();
    let object = p.cad_scene.get(a).unwrap();
    assert_eq!(object.metadata().layer, "別/外装/ねじ");
    assert_eq!(
        object.metadata().attributes,
        before.cad_scene.get(a).unwrap().metadata().attributes
    );
    assert_eq!(
        object.local_value(&|| false).unwrap(),
        Value::Point([1., 2., 3.])
    );
    assert_eq!(object.revision(), 0);
    assert_eq!(p.cad_scene.get(b), before.cad_scene.get(b));
    assert_eq!(p.cad_scene.get(c), before.cad_scene.get(c));
    assert_eq!(p.cad_scene.cad_layer_style("別/外装"), Some(&layer));
    assert!(p.cad_scene.cad_layer_style("別/外装/空").is_some());
    assert!(p.cad_scene.cad_layer_style("製品/外装").is_none());
    assert_eq!(
        persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap(),
        p
    );
}
