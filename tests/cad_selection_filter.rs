use nodes::cad_scene::{
    CadLayerStyle, CadMetadata, CadObjectPresentation, CadSelectionFilter, CadSelectionKind,
    ObjectId,
};
use nodes::model::{Graph, Value};
use nodes::persistence::{self, Project};
use std::collections::{BTreeMap, BTreeSet};

fn project() -> Project {
    Project::new("CAD 選択フィルター", Graph::default())
}

fn metadata(name: &str, layer: &str) -> CadMetadata {
    CadMetadata {
        name: name.into(),
        layer: layer.into(),
        color: [180, 180, 180, 255],
        attributes: BTreeMap::new(),
    }
}

#[test]
fn point_filters_hidden_locked_mismatched_and_missing_candidates() {
    let mut p = project();
    let point = p
        .cad_insert(
            &Value::Point([1., 2., 3.]),
            metadata("点", "設計/表示"),
            &|| false,
        )
        .unwrap();
    let hidden = p
        .cad_insert(
            &Value::Point([2., 3., 4.]),
            metadata("非表示", "設計/隠す"),
            &|| false,
        )
        .unwrap();
    let locked = p
        .cad_insert(
            &Value::Point([3., 4., 5.]),
            metadata("ロック", "設計/固定"),
            &|| false,
        )
        .unwrap();

    let mut filter = CadSelectionFilter::default();
    assert_eq!(
        p.cad_scene.get(point).unwrap().selection_kind(),
        Some(CadSelectionKind::Point)
    );
    assert!(filter.accepts(&p.cad_scene, point));
    filter.deny_all();
    assert!(!filter.accepts(&p.cad_scene, point));
    filter.set_allowed(CadSelectionKind::Curve, true);
    assert!(!filter.accepts(&p.cad_scene, point));
    filter.set_allowed(CadSelectionKind::Point, true);

    p.cad_set_layer_style(
        "設計/隠す",
        CadLayerStyle {
            visible: false,
            ..Default::default()
        },
    )
    .unwrap();
    p.cad_set_layer_style(
        "設計",
        CadLayerStyle {
            locked: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!filter.accepts(&p.cad_scene, point));
    assert!(!filter.accepts(&p.cad_scene, hidden));
    assert!(!filter.accepts(&p.cad_scene, locked));
    p.cad_clear_layer_style("設計").unwrap();
    p.cad_set_layer_style(
        "設計/固定",
        CadLayerStyle {
            locked: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(filter.accepts(&p.cad_scene, point));
    assert!(!filter.accepts(&p.cad_scene, hidden));
    assert!(!filter.accepts(&p.cad_scene, locked));

    let missing = ObjectId(u64::MAX);
    let hits = filter.eligible_hits(&p.cad_scene, [missing, hidden, point, locked, point]);
    assert_eq!(hits, vec![point, point]); // No hit-order changes or accidental dedup.
    let mut selection = BTreeSet::from([point, hidden, locked, missing]);
    filter.retain_eligible(&p.cad_scene, &mut selection);
    assert_eq!(selection, BTreeSet::from([point]));
    let original = p.clone();
    p.cad_clear_layer_style("設計/固定").unwrap();
    assert!(filter.accepts(&p.cad_scene, locked));
    assert!(!filter.accepts(&original.cad_scene, locked));
}

#[test]
fn object_local_flags_and_document_round_trip_preserve_session_only_filter() {
    let mut p = project();
    let id = p
        .cad_insert(
            &Value::Point([0., 0., 0.]),
            metadata("編集対象", "Default"),
            &|| false,
        )
        .unwrap();
    let mut filter = CadSelectionFilter::default();
    filter.set_allowed(CadSelectionKind::Point, false);
    assert!(!filter.accepts(&p.cad_scene, id));

    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let restored = persistence::decode_project(&bytes).unwrap();
    assert_eq!(p, restored); // Filter does not modify persistence.
    assert!(!filter.accepts(&restored.cad_scene, id));
    assert!(CadSelectionFilter::default().accepts(&restored.cad_scene, id));

    let metadata = p.cad_scene.get(id).unwrap().metadata().clone();
    filter.allow_all();
    p.cad_set_object_properties(
        id,
        metadata.clone(),
        CadObjectPresentation {
            visible: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!filter.accepts(&p.cad_scene, id));
    p.cad_set_object_properties(
        id,
        metadata.clone(),
        CadObjectPresentation {
            locked: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!filter.accepts(&p.cad_scene, id));
    p.cad_set_object_properties(id, metadata, CadObjectPresentation::default())
        .unwrap();
    assert!(filter.accepts(&p.cad_scene, id));
    p.cad_remove(id).unwrap();
    assert!(!filter.accepts(&p.cad_scene, id));
    let mut selected = BTreeSet::from([id]);
    filter.retain_eligible(&p.cad_scene, &mut selected);
    assert!(selected.is_empty());
}

#[test]
fn all_supported_kind_labels_and_empty_filter_are_explicit() {
    let expected = ["点", "曲線", "曲面", "メッシュ", "ソリッド (B-rep)", "SubD"];
    for (kind, label) in CadSelectionKind::ALL.into_iter().zip(expected) {
        assert_eq!(kind.label(), label);
    }
    let mut filter = CadSelectionFilter::default();
    for kind in CadSelectionKind::ALL {
        assert!(filter.allows(kind));
    }
    filter.deny_all();
    for kind in CadSelectionKind::ALL {
        assert!(!filter.allows(kind));
    }
    filter.allow_all();
    for kind in CadSelectionKind::ALL {
        assert!(filter.allows(kind));
    }
    assert!(filter.eligible_hits(&project().cad_scene, []).is_empty());
}
