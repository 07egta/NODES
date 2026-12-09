//! Audit the existing v1 catalog against actual add-only transactions.
//! No evaluation, transport, file I/O or external model is involved.
//! Representative literal defaults and CLI behavior are covered by #1732/#1745.
use nodes::graph_api;
use nodes::model::{Graph, NodeKind};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn seed() -> Graph {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [11., -9.]).unwrap();
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), 7.25);
    graph
}

fn add_edit(kind: NodeKind, alias: &str) -> Value {
    json!({"op": "add", "alias": alias, "kind": kind, "position": [-3.5, 12.25]})
}

fn request(edits: Vec<Value>) -> graph_api::Request {
    let bytes = serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap();
    graph_api::parse_request(&bytes).unwrap()
}

#[test]
fn every_advertised_v1_kind_is_addable_with_its_declared_defaults() {
    let catalog = graph_api::catalog();
    assert_eq!(catalog.api_version, 1);
    assert!(!catalog.nodes.is_empty());
    let mut seen = BTreeSet::new();
    let original = seed();
    let mut rejected = Vec::new();

    for info in &catalog.nodes {
        let kind = info.kind;
        assert!(seen.insert(kind), "duplicate catalog entry: {kind:?}");
        assert!(NodeKind::all().contains(&kind), "{kind:?}");

        // A fresh isolated graph for each advertised kind. In particular,
        // an unconnected geometry node need not be evaluable.
        let mut graph = original.clone();
        let req = request(vec![add_edit(kind, "candidate")]);
        let aliases = match graph_api::apply(&mut graph, &req) {
            Ok(aliases) => aliases,
            Err(error) => {
                assert_eq!(graph, original, "rejected add mutated graph: {kind:?}");
                rejected.push(format!("{kind:?}: {error}"));
                continue;
            }
        };

        assert_eq!(
            aliases,
            BTreeMap::from([("0".to_owned(), 0), ("candidate".to_owned(), 1)]),
            "{kind:?}"
        );
        assert_eq!(graph.nodes.len(), 2, "{kind:?}");
        assert_eq!(graph.next_id, 2, "{kind:?}");
        assert_eq!(graph.nodes[0], original.nodes[0], "{kind:?}");

        let node = graph.node(1).unwrap();
        let expected: BTreeMap<String, f64> = info
            .inputs
            .iter()
            .filter_map(|port| port.default.map(|value| (port.key.to_owned(), value)))
            .collect();
        assert_eq!(node.kind, kind);
        assert_eq!(node.id, 1, "{kind:?}");
        assert_eq!(node.name, info.label, "{kind:?}");
        assert_eq!(node.position, [-3.5, 12.25], "{kind:?}");
        assert_eq!(node.params, expected, "{kind:?}");
        assert!(node.inputs.is_empty(), "{kind:?}");
        assert_eq!(node.preview, kind != NodeKind::Reroute, "{kind:?}");
    }

    // Do not turn catalog/add disagreements into passing tests. The pinned
    // source advertises SplitTree but initializes a nonempty mask in script,
    // which validate_safe currently rejects. Report all such disagreements.
    assert!(
        rejected.is_empty(),
        "advertised kinds rejected by add ({}):\n{}",
        rejected.len(),
        rejected.join("\n")
    );
}

#[test]
fn every_unadvertised_registered_kind_rejects_add_without_partial_commit() {
    let advertised: BTreeSet<_> = graph_api::catalog()
        .nodes
        .into_iter()
        .map(|info| info.kind)
        .collect();
    let original = seed();
    let mut tested = 0;

    for &kind in NodeKind::all() {
        if advertised.contains(&kind) {
            continue;
        }
        tested += 1;
        // The known valid prefix would allocate an ID in the candidate only.
        // Never evaluate the unadvertised node or load a third-party project.
        let req = request(vec![
            add_edit(NodeKind::Number, "valid_prefix"),
            add_edit(kind, "unadvertised"),
        ]);
        let mut graph = original.clone();
        assert!(
            graph_api::apply(&mut graph, &req).is_err(),
            "unadvertised kind was accepted: {kind:?}"
        );
        assert_eq!(graph, original, "partial mutation for {kind:?}");
    }
    assert!(tested > 0, "no unadvertised registered kinds were tested");
}
