//! Build a data-only v1 Cluster package for use with nodes-marketplace.
use nodes::cluster;
use nodes::model::{Graph, NodeKind};
use nodes::node_package::{Manifest, Package};
use std::io::{self, Write};

fn main() -> Result<(), String> {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.])?;
    let instance = cluster::group_nodes(&mut graph, &[number], "数値部品")?;
    let root = graph
        .node(instance)
        .and_then(|node| node.cluster)
        .ok_or_else(|| "Cluster definition missing".to_string())?;
    let part = cluster::export_part(&graph, root)?;
    let package = Package::from_part(
        Manifest {
            id: "example.number".into(),
            version: "1.0.0".into(),
            title: "数値部品".into(),
            author: "Example".into(),
            description: "A reusable scalar source".into(),
            license: "MIT".into(),
            tags: vec!["math".into()],
        },
        part.as_bytes(),
    )?;
    io::stdout()
        .lock()
        .write_all(&package.encode()?)
        .map_err(|error| error.to_string())
}
