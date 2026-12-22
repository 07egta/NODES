//! Loading a part and placing it must be one transaction at the desktop boundary.
use super::*;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-part-load-transaction-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn placement_failure_rolls_back_the_imported_definition() {
    let temp = TempDir::new();
    let path = temp.0.join("answer.morphpart");
    let mut source = Graph::default();
    let number = source.add(NodeKind::Number, [0., 0.]).unwrap();
    source
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), 42.);
    let instance = cluster::group_nodes(&mut source, &[number], "Answer").unwrap();
    let definition = source.node(instance).unwrap().cluster.unwrap();
    cluster::save_part(&path, &source, definition).unwrap();

    let mut target = Graph::default();
    let existing = target.add(NodeKind::Number, [12., 34.]).unwrap();
    // Import succeeds, then placement fails while allocating the new node id.
    target.next_id = NodeId::MAX;
    let before = target.clone();
    let error = load_and_place_part(&mut target, &path, [100., 100.]).unwrap_err();
    assert!(error.contains("ID"), "{error}");
    assert!(target.clusters.is_empty());
    assert_eq!(target, before);

    target.next_id = existing + 1;
    let placed = load_and_place_part(&mut target, &path, [100., 100.]).unwrap();
    assert_eq!(target.clusters.len(), 1);
    let placed_node = target.node(placed).unwrap();
    assert_eq!(placed_node.kind, NodeKind::Cluster);
    assert_eq!(placed_node.cluster, Some(target.clusters[0].id));
}
