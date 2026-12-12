//! Protection transitions at the existing independent-CAD eligibility gate.
//! These are model-level fixtures, not native viewport/command dispatch tests.

use nodes::cad_scene::{
    CadLayerStyle, CadMetadata, CadObjectPresentation, CadSelectionFilter, IDENTITY_TRANSFORM,
    ObjectId,
};
use nodes::model::{Graph, Value};
use nodes::persistence::{self, Project};
use std::collections::{BTreeMap, BTreeSet};

fn insert(p: &mut Project, layer: &str, x: f64) -> ObjectId {
    p.cad_insert(
        &Value::Point([x, 0., 0.]),
        CadMetadata {
            name: "部品".into(),
            layer: layer.into(),
            color: [120, 120, 120, 255],
            attributes: BTreeMap::new(),
        },
        &|| false,
    )
    .unwrap()
}

fn layer_flags(p: &mut Project, path: &str, visible: bool, locked: bool) {
    p.cad_set_layer_style(
        path,
        CadLayerStyle {
            visible,
            locked,
            ..Default::default()
        },
    )
    .unwrap();
}

fn object_flags(p: &mut Project, id: ObjectId, visible: bool, locked: bool) {
    let metadata = p.cad_scene.get(id).unwrap().metadata().clone();
    p.cad_set_object_properties(
        id,
        metadata,
        CadObjectPresentation {
            visible,
            locked,
            ..Default::default()
        },
    )
    .unwrap();
}

fn prune(
    p: &Project,
    filter: &CadSelectionFilter,
    selected: &mut BTreeSet<ObjectId>,
    expected: &[ObjectId],
) {
    let before = p.clone();
    let bytes = persistence::encode_normal_copy(p).unwrap();
    filter.retain_eligible(&p.cad_scene, selected);
    assert_eq!(*selected, expected.iter().copied().collect::<BTreeSet<_>>());
    assert_eq!(p, &before);
    assert_eq!(persistence::encode_normal_copy(p).unwrap(), bytes);
}

#[test]
fn parent_hide_and_lock_prune_live_selection_without_implicit_reselection() {
    let mut p = Project::new("保護状態", Graph::default());
    let a = insert(&mut p, "設計/外装/ねじ", 1.);
    let b = insert(&mut p, "設計/外装/板", 2.);
    let c = insert(&mut p, "設計別/外装", 3.);
    let filter = CadSelectionFilter::default();
    let hits = [b, c, a];
    let mut selected: BTreeSet<_> = filter
        .eligible_hits(&p.cad_scene, hits)
        .into_iter()
        .collect();
    prune(&p, &filter, &mut selected, &[a, b, c]);

    // Explicitly visible, unlocked descendants cannot override a hidden parent.
    layer_flags(&mut p, "設計/外装", true, false);
    layer_flags(&mut p, "設計", false, false);
    prune(&p, &filter, &mut selected, &[c]);
    assert_eq!(filter.eligible_hits(&p.cad_scene, hits), vec![c]);

    // Showing the parent while locking it must not expose selectable objects.
    layer_flags(&mut p, "設計", true, true);
    prune(&p, &filter, &mut selected, &[c]);
    assert_eq!(filter.eligible_hits(&p.cad_scene, hits), vec![c]);

    // Restore the parent; a local hide and a local lock still apply.
    object_flags(&mut p, a, false, false);
    object_flags(&mut p, b, true, true);
    layer_flags(&mut p, "設計", true, false);
    prune(&p, &filter, &mut selected, &[c]);
    assert_eq!(filter.eligible_hits(&p.cad_scene, hits), vec![c]);

    object_flags(&mut p, a, true, false);
    prune(&p, &filter, &mut selected, &[c]);
    assert_eq!(filter.eligible_hits(&p.cad_scene, hits), vec![c, a]);
    object_flags(&mut p, b, true, false);
    prune(&p, &filter, &mut selected, &[c]);

    // Only a new explicit selection restores the removed IDs.
    let fresh = filter.eligible_hits(&p.cad_scene, hits);
    assert_eq!(fresh, vec![b, c, a]);
    selected.extend(fresh);
    prune(&p, &filter, &mut selected, &[a, b, c]);
}

#[test]
fn mixed_protection_prunes_preexisting_targets_before_fixture_edit() {
    let mut p = Project::new("編集対象", Graph::default());
    let a = insert(&mut p, "保護/子", 1.);
    let b = insert(&mut p, "非表示/子", 2.);
    let c = insert(&mut p, "自由", 3.);
    let filter = CadSelectionFilter::default();
    let mut selected = BTreeSet::from([a, b, c]);
    prune(&p, &filter, &mut selected, &[a, b, c]);

    layer_flags(&mut p, "保護", true, true);
    layer_flags(&mut p, "非表示", false, false);
    let locked_before = p.cad_scene.get(a).unwrap().clone();
    let hidden_before = p.cad_scene.get(b).unwrap().clone();
    prune(&p, &filter, &mut selected, &[c]);

    // Model a caller consuming the pruned targets. This is not the GUI host.
    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = 10.;
    for &id in &selected {
        p.cad_set_transform(id, transform, &|| false).unwrap();
    }
    assert_eq!(p.cad_scene.get(a).unwrap(), &locked_before);
    assert_eq!(p.cad_scene.get(b).unwrap(), &hidden_before);
    assert_eq!(
        p.cad_scene.get(c).unwrap().world_value(&|| false).unwrap(),
        Value::Point([13., 0., 0.])
    );

    layer_flags(&mut p, "保護", true, false);
    layer_flags(&mut p, "非表示", true, false);
    prune(&p, &filter, &mut selected, &[c]);
    let fresh = filter.eligible_hits(&p.cad_scene, [a, b]);
    assert_eq!(fresh, vec![a, b]);
    selected.extend(fresh);
    prune(&p, &filter, &mut selected, &[a, b, c]);
    for id in [a, b] {
        p.cad_set_transform(id, transform, &|| false).unwrap();
    }
    for (id, x) in [(a, 11.), (b, 12.), (c, 13.)] {
        assert_eq!(
            p.cad_scene.get(id).unwrap().world_value(&|| false).unwrap(),
            Value::Point([x, 0., 0.])
        );
    }
}
