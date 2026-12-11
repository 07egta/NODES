//! CAD clipboard operation regression fixtures on the independent scene.
//! These intentionally do not exercise node clipboard or Panel text editing.
use nodes::cad_clipboard::{CadClipboard, paste_and_select};
use nodes::cad_scene::{CadMetadata, IDENTITY_TRANSFORM, ObjectId};
use nodes::model::{Graph, Mesh, Value};
use nodes::persistence::{self, History, Project};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

fn sample(x: f64) -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: vec![[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]],
        triangles: vec![[0, 1, 2]],
    }))
}

fn metadata(name: &str, layer: &str, color: [u8; 4]) -> CadMetadata {
    CadMetadata {
        name: name.into(),
        layer: layer.into(),
        color,
        attributes: BTreeMap::from([("材質".into(), "PLA".into())]),
    }
}

fn fixture() -> (Project, ObjectId, ObjectId) {
    let mut p = Project::new("CAD clipboard", Graph::default());
    let a = p
        .cad_insert(
            &sample(2.),
            metadata("複数形状 A", "外装/赤", [255, 10, 20, 128]),
            &|| false,
        )
        .unwrap();
    let b = p
        .cad_insert(
            &sample(12.),
            metadata("複数形状 B", "内部/青", [1, 2, 244, 255]),
            &|| false,
        )
        .unwrap();
    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = 7.;
    p.cad_set_transform(b, transform, &|| false).unwrap();
    (p, a, b)
}

#[test]
fn multi_shape_snapshot_retains_geometry_attributes_and_selection() {
    let (mut p, a, b) = fixture();
    let clipboard = CadClipboard::capture(&p, &[b, a], &|| false).unwrap();
    assert_eq!(clipboard.len(), 2);
    assert!(!clipboard.is_empty());

    let copied_source_b = p.cad_scene.get(b).unwrap().clone();
    let copied_source_a = p.cad_scene.get(a).unwrap().clone();
    let previous = p.clone();
    let mut history = History::default();
    history.checkpoint(&p);
    let mut selected = BTreeSet::from([a, b]);
    assert!(paste_and_select(&clipboard, &mut p, &mut selected, &|| false).unwrap());
    assert_eq!(selected.len(), 2);
    assert_eq!(p.cad_scene.objects().len(), 4);
    let new_ids: Vec<_> = selected.iter().copied().collect();
    assert!(new_ids.iter().all(|id| *id != a && *id != b));
    // Returned allocation is in the Copy order, not sorted source ID order.
    let new_b = new_ids[0];
    let new_a = new_ids[1];
    assert_eq!(
        p.cad_scene.get(new_b).unwrap().metadata(),
        copied_source_b.metadata()
    );
    assert_eq!(
        p.cad_scene.get(new_a).unwrap().metadata(),
        copied_source_a.metadata()
    );
    assert_eq!(
        p.cad_scene.get(new_b).unwrap().transform(),
        copied_source_b.transform()
    );
    assert_eq!(
        p.cad_scene.get(new_a).unwrap().transform(),
        copied_source_a.transform()
    );
    assert_eq!(
        p.cad_scene
            .get(new_b)
            .unwrap()
            .local_value(&|| false)
            .unwrap(),
        copied_source_b.local_value(&|| false).unwrap()
    );
    assert_eq!(
        p.cad_scene
            .get(new_a)
            .unwrap()
            .local_value(&|| false)
            .unwrap(),
        copied_source_a.local_value(&|| false).unwrap()
    );
    assert_eq!(p.cad_scene.get(a), previous.cad_scene.get(a));
    assert_eq!(p.cad_scene.get(b), previous.cad_scene.get(b));
    assert_eq!(p.graph, previous.graph);
    assert!(history.undo(&mut p));
    assert_eq!(p.cad_scene.objects(), previous.cad_scene.objects());
    assert!(history.redo(&mut p));
    let reopened =
        persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    assert_eq!(reopened, p);
}

#[test]
fn copy_is_snapshot_not_live_source_and_paste_is_independent() {
    let (mut p, a, b) = fixture();
    let clipboard = CadClipboard::capture(&p, &[a, b], &|| false).unwrap();
    let old_metadata = p.cad_scene.get(a).unwrap().metadata().clone();
    p.cad_replace_geometry(a, &sample(99.), &|| false).unwrap();
    p.cad_set_metadata(b, CadMetadata::default()).unwrap();
    let mut selected = BTreeSet::from([a]);
    paste_and_select(&clipboard, &mut p, &mut selected, &|| false).unwrap();
    let copied: Vec<_> = selected.iter().copied().collect();
    assert_eq!(
        p.cad_scene.get(copied[0]).unwrap().metadata(),
        &old_metadata
    );
    assert_eq!(
        p.cad_scene
            .get(copied[0])
            .unwrap()
            .local_value(&|| false)
            .unwrap(),
        sample(2.)
    );
    assert_eq!(
        p.cad_scene.get(copied[1]).unwrap().metadata().name,
        "複数形状 B"
    );
    p.cad_replace_geometry(copied[0], &sample(101.), &|| false)
        .unwrap();
    assert_eq!(
        p.cad_scene.get(a).unwrap().local_value(&|| false).unwrap(),
        sample(99.)
    );
}

#[test]
fn empty_clipboard_and_capture_errors_do_not_mutate_project_or_selection() {
    let (mut p, a, b) = fixture();
    let original = p.clone();
    let mut selected = BTreeSet::from([b]);
    let empty = CadClipboard::default();
    assert!(empty.is_empty());
    assert!(!paste_and_select(&empty, &mut p, &mut selected, &|| false).unwrap());
    assert_eq!(p, original);
    assert_eq!(selected, BTreeSet::from([b]));
    assert!(CadClipboard::capture(&p, &[a, a], &|| false).is_err());
    assert!(CadClipboard::capture(&p, &[ObjectId(u64::MAX)], &|| false).is_err());
    assert!(CadClipboard::capture(&p, &[a, b], &|| true).is_err());
    assert_eq!(p, original);
    assert_eq!(selected, BTreeSet::from([b]));
}

#[test]
fn cancelled_paste_is_atomic_and_preserves_old_selection() {
    let (mut p, a, b) = fixture();
    let clipboard = CadClipboard::capture(&p, &[a, b], &|| false).unwrap();
    let original = p.clone();
    let mut selected = BTreeSet::from([a]);
    // Cancellation during the staged operation must not publish any result.
    let calls = std::cell::Cell::new(0_usize);
    let result = paste_and_select(&clipboard, &mut p, &mut selected, &|| {
        calls.set(calls.get() + 1);
        calls.get() >= 2
    });
    assert!(result.is_err());
    assert_eq!(p, original);
    assert_eq!(selected, BTreeSet::from([a]));
    assert!(paste_and_select(&clipboard, &mut p, &mut selected, &|| false).unwrap());
    assert_eq!(selected.len(), 2);
    assert!(selected.iter().all(|id| *id != a && *id != b));
}
