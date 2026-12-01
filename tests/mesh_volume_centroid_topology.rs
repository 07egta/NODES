use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};

fn node(g: &mut Graph, kind: K) -> NodeId {
    g.add(kind, [0.; 2]).unwrap()
}

fn analysis(g: &mut Graph, source: NodeId, kind: K) -> NodeId {
    let out = node(g, kind);
    g.connect(source, out, "mesh").unwrap();
    out
}

fn make_box(g: &mut Graph) -> NodeId {
    let cube = node(g, K::Box);
    for key in ["width", "depth", "height"] {
        g.node_mut(cube).unwrap().params.insert(key.into(), 10.);
    }
    cube
}

fn reopened(g: Graph) -> Graph {
    let data = serde_json::to_vec(&Project::new("Mesh volume centroid QA", g)).unwrap();
    decode_project(&data).unwrap().graph
}

#[test]
fn saved_box_with_open_face_has_no_volume_centroid() {
    let mut g = Graph::default();
    let cube = make_box(&mut g);
    let open = analysis(&mut g, cube, K::MeshDeleteFace);
    g.node_mut(open).unwrap().params.insert("index".into(), 6.);
    let audit = analysis(&mut g, open, K::MeshAudit);
    let volume = analysis(&mut g, open, K::MeshVolume);
    let centroid = analysis(&mut g, open, K::MeshVolumeCentroid);

    let graph = reopened(g);
    let r = Evaluator::default().evaluate(&graph, &|| false);
    let payload = &r.outputs[&audit].as_ref().unwrap().branches[&vec![0]];
    assert_eq!(payload[0].number().unwrap(), 3.);
    assert_eq!(payload[1].number().unwrap(), 0.);
    assert!(r.outputs[&volume].as_ref().unwrap_err().contains("閉じた"));
    assert!(
        r.outputs[&centroid]
            .as_ref()
            .unwrap_err()
            .contains("閉じた")
    );
}

#[test]
fn closed_box_centroid_is_unchanged_by_global_winding_reversal() {
    let mut g = Graph::default();
    let cube = make_box(&mut g);
    let flip = analysis(&mut g, cube, K::MeshFlip);
    let centroid = analysis(&mut g, cube, K::MeshVolumeCentroid);
    let reversed = analysis(&mut g, flip, K::MeshVolumeCentroid);

    let graph = reopened(g);
    let r = Evaluator::default().evaluate(&graph, &|| false);
    for id in [centroid, reversed] {
        let values = &r.outputs[&id].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(values.len(), 1);
        assert!(matches!(values[0], Value::Point(p) if p == [0., 0., 5.]));
    }
}
