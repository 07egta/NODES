use nodes::cad_isolation::CadIsolation;
use nodes::cad_scene::{CadLayerStyle, CadMetadata, CadObjectPresentation, ObjectId};
use nodes::model::{Graph, Mesh, Value};
use nodes::persistence::{self, Project};
use std::collections::BTreeSet;
use std::sync::Arc;

fn project() -> Project {
    Project::new("隔離テスト", Graph::default())
}

fn insert(project: &mut Project, layer: &str, x: f64) -> ObjectId {
    let mesh = Value::Mesh(Arc::new(Mesh {
        vertices: vec![[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]],
        triangles: vec![[0, 1, 2]],
    }));
    let metadata = CadMetadata {
        layer: layer.into(),
        ..CadMetadata::default()
    };
    project.cad_insert(&mesh, metadata, &|| false).unwrap()
}

fn layer(project: &mut Project, path: &str, visible: bool, locked: bool) {
    project
        .cad_set_layer_style(
            path,
            CadLayerStyle {
                visible,
                locked,
                ..CadLayerStyle::default()
            },
        )
        .unwrap();
}

fn visible(project: &Project, mask: &CadIsolation) -> BTreeSet<ObjectId> {
    project
        .cad_scene
        .objects()
        .iter()
        .map(|object| object.id())
        .filter(|id| mask.presentation(&project.cad_scene, *id).unwrap().visible)
        .collect()
}

#[test]
fn multiple_targets_restore_layer_and_local_visibility_without_dirtying_project() {
    let mut p = project();
    let a = insert(&mut p, "製品/外装", 0.);
    let b = insert(&mut p, "製品/内装", 2.);
    let other = insert(&mut p, "治具", 4.);
    let inherited_hidden = insert(&mut p, "非表示/子", 6.);
    let local_hidden = insert(&mut p, "製品/外装", 8.);
    let locked = insert(&mut p, "固定", 10.);
    layer(&mut p, "非表示", false, false);
    layer(&mut p, "非表示/子", true, false);
    layer(&mut p, "固定", true, true);
    let metadata = p.cad_scene.get(local_hidden).unwrap().metadata().clone();
    p.cad_set_object_properties(
        local_hidden,
        metadata,
        CadObjectPresentation {
            visible: false,
            ..CadObjectPresentation::default()
        },
    )
    .unwrap();

    let before = p.clone();
    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let mut mask = CadIsolation::default();
    let original = BTreeSet::from([a, b, other, locked]);
    assert_eq!(visible(&p, &mask), original);
    assert!(mask.begin(
        &p.cad_scene,
        &BTreeSet::from([
            a,
            b,
            inherited_hidden,
            local_hidden,
            locked,
            ObjectId(u64::MAX)
        ])
    ));
    assert!(mask.is_active());
    assert_eq!(visible(&p, &mask), BTreeSet::from([a, b]));
    assert!(!mask.presentation(&p.cad_scene, other).unwrap().selectable());
    assert!(mask.presentation(&p.cad_scene, a).unwrap().selectable());
    assert_eq!(p, before);
    assert_eq!(persistence::encode_normal_copy(&p).unwrap(), bytes);

    mask.clear();
    mask.clear();
    assert!(!mask.is_active());
    assert_eq!(visible(&p, &mask), original);
    for object in p.cad_scene.objects() {
        assert_eq!(
            mask.presentation(&p.cad_scene, object.id()),
            p.cad_scene.cad_effective_presentation(object.id())
        );
    }
    assert_eq!(p, before);
    assert_eq!(persistence::encode_normal_copy(&p).unwrap(), bytes);
    let reopened = persistence::decode_project(&bytes).unwrap();
    assert_eq!(visible(&reopened, &CadIsolation::default()), original);
}

#[test]
fn invalid_selection_does_not_enter_or_replace_isolation() {
    let mut p = project();
    let a = insert(&mut p, "A", 0.);
    let b = insert(&mut p, "B", 2.);
    let hidden = insert(&mut p, "Hidden", 4.);
    layer(&mut p, "Hidden", false, false);
    let mut mask = CadIsolation::default();
    assert!(!mask.begin(&p.cad_scene, &BTreeSet::new()));
    assert!(!mask.begin(&p.cad_scene, &BTreeSet::from([hidden])));
    assert!(!mask.is_active());
    assert!(mask.begin(&p.cad_scene, &BTreeSet::from([a])));
    assert!(!mask.begin(&p.cad_scene, &BTreeSet::from([ObjectId(u64::MAX)])));
    assert_eq!(visible(&p, &mask), BTreeSet::from([a]));
    assert!(mask.begin(&p.cad_scene, &BTreeSet::from([b])));
    assert_eq!(visible(&p, &mask), BTreeSet::from([b]));
    assert!(mask.begin(&p.cad_scene, &BTreeSet::from([b])));
    assert_eq!(visible(&p, &mask), BTreeSet::from([b]));
}

#[test]
fn live_layer_edits_and_lock_are_not_overwritten_on_release() {
    let mut p = project();
    let a = insert(&mut p, "A/Child", 0.);
    let b = insert(&mut p, "B", 2.);
    let mut mask = CadIsolation::default();
    assert!(mask.begin(&p.cad_scene, &BTreeSet::from([a])));
    layer(&mut p, "A", true, true);
    let locked = mask.presentation(&p.cad_scene, a).unwrap();
    assert!(locked.visible && locked.locked && !locked.selectable());
    layer(&mut p, "A", false, true);
    assert!(visible(&p, &mask).is_empty());
    layer(&mut p, "A", true, false);
    layer(&mut p, "B", false, false);
    assert_eq!(visible(&p, &mask), BTreeSet::from([a]));
    let edited = p.clone();
    mask.clear();
    assert_eq!(visible(&p, &mask), BTreeSet::from([a]));
    assert_eq!(p, edited);
    assert!(!p.cad_scene.cad_layer_style("B").unwrap().visible);
    assert!(p.cad_scene.cad_effective_layer_style("A/Child").visible);
    assert_ne!(a, b);
}

#[test]
fn deletion_and_new_objects_do_not_leak_through_active_mask() {
    let mut p = project();
    let a = insert(&mut p, "A", 0.);
    let b = insert(&mut p, "B", 2.);
    let mut mask = CadIsolation::default();
    assert!(mask.begin(&p.cad_scene, &BTreeSet::from([a])));
    p.cad_remove(a).unwrap();
    let new = insert(&mut p, "A", 4.);
    assert_ne!(a, new);
    assert!(mask.presentation(&p.cad_scene, a).is_none());
    assert!(mask.is_active());
    assert!(visible(&p, &mask).is_empty());
    mask.clear();
    assert_eq!(visible(&p, &mask), BTreeSet::from([b, new]));
}

#[test]
fn explicit_document_boundary_reset_prevents_id_aliasing() {
    let mut old = project();
    let a = insert(&mut old, "A", 0.);
    let mut mask = CadIsolation::default();
    assert!(mask.begin(&old.cad_scene, &BTreeSet::from([a])));

    let mut new = project();
    let same_id = insert(&mut new, "X", 10.);
    let other = insert(&mut new, "Y", 12.);
    assert_eq!(a, same_id);
    // This is the required host contract, not an integrated GUI test.
    mask.clear();
    assert_eq!(visible(&new, &mask), BTreeSet::from([same_id, other]));
}
