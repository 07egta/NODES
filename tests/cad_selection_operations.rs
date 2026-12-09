use nodes::cad_scene::{
    CadLayerStyle, CadMetadata, CadSelectionFilter, CadSelectionOperation, ObjectId,
};
use nodes::model::{Graph, Value};
use nodes::persistence::Project;
use std::collections::{BTreeMap, BTreeSet};

fn insert(project: &mut Project, x: f64, layer: &str) -> ObjectId {
    project
        .cad_insert(
            &Value::Point([x, 0., 0.]),
            CadMetadata {
                name: format!("点 {x}"),
                layer: layer.into(),
                color: [180, 180, 180, 255],
                attributes: BTreeMap::new(),
            },
            &|| false,
        )
        .unwrap()
}

fn project() -> Project {
    Project::new("CAD 選択操作", Graph::default())
}

#[test]
fn click_replaces_and_confirmed_empty_click_clears() {
    let mut p = project();
    let a = insert(&mut p, 1., "Default");
    let b = insert(&mut p, 2., "Default");
    let before = p.clone();
    let f = CadSelectionFilter::default();
    let mut s = BTreeSet::new();
    assert!(f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Click(Some(a))));
    assert_eq!(s, BTreeSet::from([a]));
    assert!(!f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Click(Some(a))));
    assert!(f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Click(Some(b))));
    assert_eq!(s, BTreeSet::from([b]));
    assert!(f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Click(None)));
    assert!(s.is_empty());
    assert!(!f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Click(None)));
    assert_eq!(p, before);
}

#[test]
fn toggle_add_remove_and_modified_empty_preserve_other_objects() {
    let mut p = project();
    let a = insert(&mut p, 1., "Default");
    let b = insert(&mut p, 2., "Default");
    let c = insert(&mut p, 3., "Default");
    let before = p.clone();
    let f = CadSelectionFilter::default();
    let mut s = BTreeSet::from([a]);
    assert!(f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Toggle(Some(b))));
    assert_eq!(s, BTreeSet::from([a, b]));
    assert!(f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Toggle(Some(a))));
    assert_eq!(s, BTreeSet::from([b]));
    assert!(f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Add(Some(c))));
    assert!(!f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Add(Some(c))));
    assert_eq!(s, BTreeSet::from([b, c]));
    assert!(!f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Remove(Some(a))));
    for op in [
        CadSelectionOperation::Toggle(None),
        CadSelectionOperation::Add(None),
        CadSelectionOperation::Remove(None),
    ] {
        assert!(!f.apply_operation(&p.cad_scene, &mut s, op));
        assert_eq!(s, BTreeSet::from([b, c]));
    }
    assert!(f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Remove(Some(b))));
    assert_eq!(s, BTreeSet::from([c]));
    assert!(f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Clear));
    assert!(!f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Clear));
    assert_eq!(p, before);
}

#[test]
fn select_all_includes_only_live_eligible_objects() {
    let mut p = project();
    let a = insert(&mut p, 1., "Default");
    let b = insert(&mut p, 2., "Default");
    let hidden = insert(&mut p, 3., "隠す/子");
    let locked = insert(&mut p, 4., "固定/子");
    p.cad_set_layer_style(
        "隠す",
        CadLayerStyle {
            visible: false,
            ..Default::default()
        },
    )
    .unwrap();
    p.cad_set_layer_style(
        "固定",
        CadLayerStyle {
            locked: true,
            ..Default::default()
        },
    )
    .unwrap();
    let before = p.clone();
    let mut f = CadSelectionFilter::default();
    let mut s = BTreeSet::from([hidden, locked, ObjectId(u64::MAX)]);
    assert!(f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::SelectAll));
    assert_eq!(s, BTreeSet::from([a, b]));
    assert!(!f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::SelectAll));
    f.deny_all();
    assert!(f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::SelectAll));
    assert!(s.is_empty());
    assert!(!f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::SelectAll));
    assert_eq!(p, before);
}

#[test]
fn stale_or_filtered_hit_is_not_a_confirmed_miss() {
    let mut p = project();
    let a = insert(&mut p, 1., "Default");
    let b = insert(&mut p, 2., "Default");
    let hidden = insert(&mut p, 3., "隠す");
    p.cad_set_layer_style(
        "隠す",
        CadLayerStyle {
            visible: false,
            ..Default::default()
        },
    )
    .unwrap();
    p.cad_remove(b).unwrap();
    let f = CadSelectionFilter::default();
    let mut s = BTreeSet::from([a, b]);
    assert!(f.apply_operation(&p.cad_scene, &mut s, CadSelectionOperation::Click(Some(b))));
    assert_eq!(s, BTreeSet::from([a]));
    for id in [b, hidden, ObjectId(u64::MAX)] {
        for op in [
            CadSelectionOperation::Click(Some(id)),
            CadSelectionOperation::Toggle(Some(id)),
            CadSelectionOperation::Add(Some(id)),
            CadSelectionOperation::Remove(Some(id)),
        ] {
            assert!(!f.apply_operation(&p.cad_scene, &mut s, op));
            assert_eq!(s, BTreeSet::from([a]));
        }
    }
}

#[test]
fn empty_scene_and_document_reset_are_explicit() {
    let mut p = project();
    let a = insert(&mut p, 1., "Default");
    let f = CadSelectionFilter::default();
    let mut s = BTreeSet::from([a]);
    // The host clears transient selection on replacement even if a new
    // document happens to reuse an ObjectId.
    let mut next = project();
    let reused = insert(&mut next, 2., "Default");
    assert_eq!(a, reused);
    assert!(f.apply_operation(&next.cad_scene, &mut s, CadSelectionOperation::Clear));
    assert!(s.is_empty());
    assert!(f.apply_operation(&next.cad_scene, &mut s, CadSelectionOperation::SelectAll));
    assert_eq!(s, BTreeSet::from([reused]));
    let empty = project();
    assert!(f.apply_operation(&empty.cad_scene, &mut s, CadSelectionOperation::SelectAll));
    assert!(!f.apply_operation(&empty.cad_scene, &mut s, CadSelectionOperation::SelectAll));
    assert!(s.is_empty());
}
