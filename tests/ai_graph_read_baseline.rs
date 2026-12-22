//! Current-main read boundary: this is not a live AI inspection endpoint.
use nodes::graph_api;
use nodes::model::NodeKind;
use nodes::multi_port::{PortProject, PortRef, declared_outputs};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn saved_graph_identity_and_primary_routes_survive_repeated_reads() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stamp = format!(
        "{stamp}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let dir = Scratch(std::env::temp_dir().join(format!(
        "nodes-ai-read-baseline-{}-{stamp}",
        std::process::id()
    )));
    fs::create_dir(&dir.0).unwrap();
    let path = dir.0.join("読取契約.morph");
    // A literal non-canonical v1 document, not a self-generated round trip.
    let fixture = r#"{
      "schema_version":1,"name":"読取契約","pan":[-20,40],"zoom":1.5,
      "controls":[8,2],
      "graph":{"next_id":20,"nodes":[
        {"id":8,"kind":"number","name":"同名","position":[0,80],
         "params":{"value":-3.5},"inputs":{},"preview":false},
        {"id":12,"kind":"add","name":"和","position":[200,0],
         "params":{"a":91,"b":92},"inputs":{"b":8,"a":2},"preview":true},
        {"id":2,"kind":"number","name":"同名","position":[0,0],
         "params":{"value":7.25},"inputs":{},"preview":true}
      ]}
    }"#;
    let bytes = fixture.as_bytes();
    fs::write(&path, bytes).unwrap();
    let first = graph_api::load_safe(&path).unwrap();
    for _ in 0..2 {
        let project = graph_api::load_safe(&path).unwrap();
        assert_eq!(project, first);
        assert_eq!(project.name, "読取契約");
        assert_eq!(project.controls, vec![8, 2]);
        assert_eq!(project.pan, [-20.0, 40.0]);
        assert_eq!(project.zoom, 1.5);
        assert_eq!(project.graph.next_id, 20);
        let mut ids: Vec<_> = project.graph.nodes.iter().map(|node| node.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![2, 8, 12]);
        assert!(project.graph.node(3).is_none());
        let left = project.graph.node(2).unwrap();
        let right = project.graph.node(8).unwrap();
        assert_eq!(left.name, right.name);
        assert_eq!(left.params["value"], 7.25);
        assert_eq!(right.params["value"], -3.5);
        let target = project.graph.node(12).unwrap();
        assert_eq!(target.inputs.len(), 2);
        assert_eq!(target.inputs["a"], 2);
        assert_eq!(target.inputs["b"], 8);
        assert_eq!(target.params.len(), 2);
        assert_eq!(target.params["a"], 91.0);
        assert_eq!(target.params["b"], 92.0);

        let ports = PortProject::load(&path).unwrap();
        let routes: Vec<_> = ports
            .wires
            .iter()
            .map(|wire| (wire.from.node, wire.from.port, wire.to, wire.input.as_str()))
            .collect();
        assert_eq!(routes, vec![(2, 0, 12, "a"), (8, 0, 12, "b")]);
        assert_eq!(PortRef::primary(2).port, 0);
        assert_eq!(declared_outputs(NodeKind::Number)[0].id, 0);
        let stored = ports.project.graph.node(12).unwrap();
        assert!(stored.inputs.is_empty()); // v2 routes are authoritative.
        assert_eq!(stored.params, target.params);
        assert_eq!(fs::read(&path).unwrap().as_slice(), bytes);
    }
}
