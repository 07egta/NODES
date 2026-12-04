//! End-to-end workflow for `ExactShellMulti`: a box hollowed with its top and bottom faces open,
//! with the face indices picked from the evaluated box, then saved and reloaded.
use nodes::engine::{Evaluation, Evaluator};
use nodes::kernel_bridge::BrepValue;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use nodes::persistence::{self, Project};
use std::sync::Arc;

fn output_brep(evaluation: &Evaluation, id: NodeId) -> Arc<BrepValue> {
    match &evaluation.outputs[&id].as_ref().unwrap().branches[&vec![0]][0] {
        Value::Brep(brep) => Arc::clone(brep),
        other => panic!("expected a B-rep, got {other:?}"),
    }
}

fn cap_faces(brep: &BrepValue) -> (usize, usize) {
    let faces = brep.body().faces(1e-3).unwrap();
    let bottom = faces
        .iter()
        .min_by(|x, y| x.centroid.z.total_cmp(&y.centroid.z))
        .unwrap()
        .index;
    let top = faces
        .iter()
        .max_by(|x, y| x.centroid.z.total_cmp(&y.centroid.z))
        .unwrap()
        .index;
    (bottom, top)
}

#[test]
fn box_open_at_top_and_bottom_survives_save_and_reload() {
    let mut graph = Graph::default();
    let box_node = graph.add(NodeKind::ExactBox, [0., 0.]).unwrap();
    for (key, value) in [("width", 20.), ("depth", 20.), ("height", 20.)] {
        graph
            .node_mut(box_node)
            .unwrap()
            .params
            .insert(key.into(), value);
    }

    // The face list is driven by a series so the saved graph carries plain values.
    let faces_node = graph.add(NodeKind::Series, [0., 160.]).unwrap();
    graph
        .node_mut(faces_node)
        .unwrap()
        .params
        .insert("count".into(), 2.);

    let shell = graph.add(NodeKind::ExactShellMulti, [260., 80.]).unwrap();
    graph.connect(box_node, shell, "brep").unwrap();
    graph.connect(faces_node, shell, "faces").unwrap();
    graph
        .node_mut(shell)
        .unwrap()
        .params
        .insert("thickness".into(), 2.);

    // Pick the opening faces from the evaluated box so the test does not depend on face order.
    let first = Evaluator::default().evaluate(&graph, &|| false);
    let box_brep = output_brep(&first, box_node);
    let (bottom, top) = cap_faces(&box_brep);
    {
        let node = graph.node_mut(faces_node).unwrap();
        node.params.insert("start".into(), bottom as f64);
        node.params
            .insert("step".into(), (top as f64) - (bottom as f64));
    }

    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    let hollow = output_brep(&evaluation, shell);
    assert!(hollow.is_closed());
    assert!(hollow.native_is_closed());
    let volume = hollow.volume().unwrap();
    // 20 x 20 x 20 outside minus a 16 x 16 x 20 through cavity.
    assert!((volume - 2880.).abs() < 1e-5, "volume {volume}");

    let project = Project::new("複数面シェルの保存", graph);
    let path = std::env::temp_dir().join(format!("nodes-shell-multi-{}.morph", std::process::id()));
    let _ = std::fs::remove_file(&path);
    persistence::save(&path, &project).unwrap();
    let loaded = persistence::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    let again = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let reloaded = output_brep(&again, shell);
    assert!(reloaded.is_closed());
    assert_eq!(reloaded.face_count(), hollow.face_count());
    let reloaded_volume = reloaded.volume().unwrap();
    assert!(
        (reloaded_volume - volume).abs() < 1e-5,
        "volume {reloaded_volume} != {volume}"
    );
}
