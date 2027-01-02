//! Baked and CAD B-reps with a recovered Boolean preview must survive save/reload.
use nodes::cad_scene::{CadMetadata, SourceSlot};
use nodes::engine::Evaluator;
use nodes::kernel_bridge as kb;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use std::sync::Arc;

fn fallback_body() -> Arc<kb::BrepValue> {
    let stop = || false;
    let sphere = kb::sphere([0., 0., 0.], 5., &stop).unwrap();
    let cylinder = kb::cylinder([0., 0., 0.], [0., 0., 1.], 4.875, 20., &stop).unwrap();
    let cylinder = kb::translate(&cylinder, [0., 0., -10.], &stop).unwrap();
    let body = kb::boolean(&sphere, &cylinder, kb::Bool::Difference, &stop).unwrap();
    assert!(body.is_closed() && body.native_is_closed());
    assert!(body.uses_recovered_preview());
    Arc::new(body)
}

fn single_brep(tree: &Tree) -> Arc<kb::BrepValue> {
    let mut items = tree.branches.values().flatten();
    let Some(Value::Brep(body)) = items.next() else {
        panic!("expected one B-rep");
    };
    assert!(items.next().is_none());
    body.clone()
}

fn assert_preserved(restored: &kb::BrepValue, original: &kb::BrepValue, volume: f64) {
    assert!(restored.is_closed());
    assert!(restored.native_is_closed());
    assert!(restored.uses_recovered_preview());
    assert!(restored.recovered_preview().is_some());
    assert_eq!(restored.preview().as_ref(), original.preview().as_ref());
    // STEP re-import may split periodic faces differently, so solid equality
    // follows the exchange contract's relative volume tolerance.
    assert!(restored.face_count() > 0);
    let actual = restored.volume().unwrap();
    assert!(
        (actual - volume).abs() <= volume.abs() * 1e-3,
        "restored volume {actual} vs original {volume}"
    );
    assert_eq!(restored, original);
}

/// Exchange round trips compare volumes relatively (see
/// `tests/step_exchange_integrity.rs`): STEP import may rebuild periodic faces.
fn assert_volume_preserved(body: &kb::BrepValue, expected: f64) {
    let actual = body.volume().unwrap();
    assert!(
        (actual - expected).abs() <= expected.abs() * 1e-3,
        "restored volume {actual} vs original {expected}"
    );
}

fn subtract_box(body: &kb::BrepValue) -> kb::BrepValue {
    let stop = || false;
    let cutter = kb::box_solid(4., 4., 4., &stop).unwrap();
    let cutter = kb::translate(&cutter, [4., 0., -2.], &stop).unwrap();
    let result = kb::boolean(body, &cutter, kb::Bool::Difference, &stop).unwrap();
    assert!(result.is_closed());
    assert!(result.volume().is_some_and(|volume| volume > 0.));
    result
}

#[test]
fn baked_recovered_preview_survives_project_round_trip() {
    let original = fallback_body();
    let volume = original.volume().unwrap();
    let mut project = Project::new("Recovered bake", Graph::default());
    let node = project.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    project
        .graph
        .bake_node(node, &Tree::single(Value::Brep(original.clone())))
        .unwrap();
    let bytes = persistence::encode_normal_copy(&project).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let item = &json["graph"]["nodes"][0]["baked"]["data"]["branches"][0]["items"][0];
    assert_eq!(item["type"], "brep");
    assert!(item["recovered_preview"]["vertices"].is_array());
    assert!(item["recovered_preview"]["triangles"].is_array());

    // A damaged fallback mesh is display-only: it is dropped with a non-fatal
    // notice and the exact B-rep still loads. It must never block opening.
    let mut tampered = json.clone();
    tampered["graph"]["nodes"][0]["baked"]["data"]["branches"][0]["items"][0]["recovered_preview"]
        ["triangles"]
        .as_array_mut()
        .unwrap()
        .pop();
    let (tampered_project, notices) =
        persistence::decode_project_with_notices(&serde_json::to_vec(&tampered).unwrap()).unwrap();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("表示用プレビュー"), "{notices:?}");
    assert!(notices[0].contains("形状データは保持"), "{notices:?}");
    let evaluation = Evaluator::default().evaluate(&tampered_project.graph, &|| false);
    let damaged = single_brep(evaluation.outputs[&node].as_ref().unwrap());
    assert!(damaged.is_closed() && damaged.native_is_closed());
    assert!(!damaged.uses_recovered_preview());
    assert!(damaged.recovered_preview().is_none());
    assert_volume_preserved(&damaged, volume);
    subtract_box(&damaged);

    // The repaired document is itself storable: the dropped preview field does
    // not come back, and the exact body still round-trips.
    let repaired_bytes = persistence::encode_normal_copy(&tampered_project).unwrap();
    let repaired = persistence::decode_project(&repaired_bytes).unwrap();
    let evaluation = Evaluator::default().evaluate(&repaired.graph, &|| false);
    let repaired = single_brep(evaluation.outputs[&node].as_ref().unwrap());
    assert!(!repaired.uses_recovered_preview());
    assert_volume_preserved(&repaired, volume);

    let restored_project = persistence::decode_project(&bytes).unwrap();
    let evaluation = Evaluator::default().evaluate(&restored_project.graph, &|| false);
    let restored_tree = evaluation.outputs[&node].as_ref().unwrap();
    let restored = single_brep(restored_tree);
    assert_preserved(&restored, &original, volume);
    subtract_box(&restored);
}

#[test]
fn cad_baked_recovered_preview_survives_project_round_trip() {
    let original = fallback_body();
    let volume = original.volume().unwrap();
    let mut project = Project::new("Recovered CAD bake", Graph::default());
    let source = project.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    project
        .graph
        .bake_node(source, &Tree::single(Value::Brep(original.clone())))
        .unwrap();
    let slot = SourceSlot {
        node: source,
        path: vec![0],
        index: 0,
    };
    let id = project
        .cad_bake(slot, CadMetadata::default(), &|| false)
        .unwrap();
    let bytes = persistence::encode_normal_copy(&project).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let item = &json["cad_scene"]["objects"][0]["geometry"]["branches"][0]["items"][0];
    assert_eq!(item["type"], "brep");
    assert!(item["recovered_preview"]["vertices"].is_array());
    assert!(item["recovered_preview"]["triangles"].is_array());

    // The same display-only degradation applies to CAD geometry.
    let mut tampered = json.clone();
    tampered["cad_scene"]["objects"][0]["geometry"]["branches"][0]["items"][0]["recovered_preview"]
        ["triangles"]
        .as_array_mut()
        .unwrap()
        .pop();
    let (tampered_project, notices) =
        persistence::decode_project_with_notices(&serde_json::to_vec(&tampered).unwrap()).unwrap();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("CAD オブジェクト"), "{notices:?}");
    let Value::Brep(degraded) = tampered_project
        .cad_scene
        .get(id)
        .unwrap()
        .local_value(&|| false)
        .unwrap()
    else {
        panic!("expected CAD B-rep");
    };
    assert!(degraded.is_closed() && degraded.native_is_closed());
    assert!(!degraded.uses_recovered_preview());
    assert_volume_preserved(&degraded, volume);

    let restored_project = persistence::decode_project(&bytes).unwrap();
    let Value::Brep(restored) = restored_project
        .cad_scene
        .get(id)
        .unwrap()
        .local_value(&|| false)
        .unwrap()
    else {
        panic!("expected CAD B-rep");
    };
    let Value::Brep(world) = restored_project
        .cad_scene
        .get(id)
        .unwrap()
        .world_value(&|| false)
        .unwrap()
    else {
        panic!("expected CAD B-rep");
    };
    assert_preserved(&restored, &original, volume);
    assert_preserved(&world, &original, volume);
    subtract_box(&restored);
}

#[test]
fn exact_brep_bake_omits_recovered_preview() {
    let original = Arc::new(kb::box_solid(2., 3., 4., &|| false).unwrap());
    assert!(!original.uses_recovered_preview());
    assert!(original.recovered_preview().is_none());
    let mut project = Project::new("Exact bake", Graph::default());
    let node = project.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    project
        .graph
        .bake_node(node, &Tree::single(Value::Brep(original.clone())))
        .unwrap();
    let bytes = persistence::encode_normal_copy(&project).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let item = &json["graph"]["nodes"][0]["baked"]["data"]["branches"][0]["items"][0];
    assert_eq!(item["type"], "brep");
    assert!(item.get("recovered_preview").is_none());

    let restored_project = persistence::decode_project(&bytes).unwrap();
    let evaluation = Evaluator::default().evaluate(&restored_project.graph, &|| false);
    let restored_tree = evaluation.outputs[&node].as_ref().unwrap();
    let restored = single_brep(restored_tree);
    assert!(restored.is_closed() && restored.native_is_closed());
    assert!(!restored.uses_recovered_preview());
    assert!(restored.recovered_preview().is_none());
    assert_eq!(restored.face_count(), original.face_count());
    assert!((restored.volume().unwrap() - original.volume().unwrap()).abs() < 1e-6);
}
