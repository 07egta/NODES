//! Read-only selected-node metadata for a native port inspector.
//! The native wire list remains authoritative; this path does not evaluate or migrate a graph.
use super::graph::PortGraph;
use super::{OutputPort, PortRef, Wire, list_item};
use crate::model::{Node, NodeId, NodeKind};

#[derive(Debug)]
pub struct NodeInspection<'a, W = &'a Wire> {
    pub node: &'a Node,
    pub outputs: Vec<OutputPort>,
    pub incoming: Vec<W>,
    pub outgoing: Vec<W>,
}

/// List Item uses visual offset order, which differs from stored endpoint ID order.
/// Edges preserve their original order and complete IDs, including incoming fan-in.
pub fn inspect_node(graph: &PortGraph, id: NodeId) -> Result<NodeInspection<'_>, String> {
    inspect_with(graph, id, |_, wire| wire)
}

/// Indices refer to this snapshot's wire slice only. Discard them before a
/// graph replacement or edit. This lets virtualized UIs read visible rows
/// without owning copies of every wire or input key.
pub fn inspect_node_wire_indices(
    graph: &PortGraph,
    id: NodeId,
) -> Result<NodeInspection<'_, usize>, String> {
    inspect_with(graph, id, |index, _| index)
}

fn inspect_with<'a, W>(
    graph: &'a PortGraph,
    id: NodeId,
    wire_value: impl Fn(usize, &'a Wire) -> W,
) -> Result<NodeInspection<'a, W>, String> {
    let node = graph.metadata().node(id).ok_or("ノードがありません。")?;
    let outputs = if node.kind == NodeKind::ListItem && node.baked.is_none() {
        list_item::layout(graph, id)?
    } else {
        graph.outputs(id).map_err(|error| error.to_string())?
    };
    let mut incoming = Vec::new();
    let mut outgoing = Vec::new();
    for (index, wire) in graph.wires().iter().enumerate() {
        if wire.to == id {
            incoming.push(wire_value(index, wire));
        }
        if wire.from.node == id {
            outgoing.push(wire_value(index, wire));
        }
    }
    Ok(NodeInspection {
        node,
        outputs,
        incoming,
        outgoing,
    })
}

impl<'a> NodeInspection<'a> {
    pub fn input_sources<'b>(&'b self, key: &'b str) -> impl Iterator<Item = PortRef> + 'b {
        self.incoming
            .iter()
            .filter(move |wire| wire.input == key)
            .map(|wire| wire.from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Graph;
    use crate::multi_port::native_file::NativePortProject;
    use crate::persistence::Project;

    #[test]
    fn indexed_inspection_keeps_sparse_ordinals_and_dense_fanout_in_snapshot_order() {
        let mut metadata = Graph::default();
        let list = metadata.add(NodeKind::ListItem, [0.; 2]).unwrap();
        let sinks: Vec<_> = (0..96)
            .map(|_| metadata.add(NodeKind::Add, [0.; 2]).unwrap())
            .collect();
        let mut document =
            NativePortProject::from_legacy(Project::new("枝・配線の順番", metadata)).unwrap();
        list_item::resize(&mut document.graph, list, (0, 0), (1, 1)).unwrap();
        let previous = PortRef {
            node: list,
            port: list_item::port_id(-1).unwrap(),
        };
        let next = PortRef {
            node: list,
            port: list_item::port_id(1).unwrap(),
        };
        // Interleave target rows across unrelated ports. The two appearances
        // of the first target are at opposite ends, not an adjacent range.
        for &sink in &sinks {
            document.graph.connect(next, sink, "b").unwrap();
        }
        for &sink in sinks.iter().rev() {
            document.graph.connect(previous, sink, "a").unwrap();
        }
        let graph = &document.graph;
        let wires = graph.wires();
        let source = inspect_node_wire_indices(graph, list).unwrap();
        assert_eq!(
            source.outputs.iter().map(|p| p.id).collect::<Vec<_>>(),
            [previous.port, PortRef::primary(list).port, next.port]
        );
        assert!(source.incoming.is_empty());
        assert_eq!(source.outgoing, (0..wires.len()).collect::<Vec<_>>());
        assert_eq!((wires[0].from, wires[191].from), (next, previous));

        for (i, &sink) in sinks.iter().enumerate() {
            let indexed = inspect_node_wire_indices(graph, sink).unwrap();
            let borrowed = inspect_node(graph, sink).unwrap();
            assert_eq!(indexed.incoming, [i, wires.len() - i - 1]);
            assert!(indexed.outgoing.is_empty());
            let from_indices: Vec<_> = indexed
                .incoming
                .iter()
                .map(|&index| &wires[index])
                .collect();
            assert_eq!(from_indices, borrowed.incoming);
            assert_eq!(from_indices[0].input, "b");
            assert_eq!(from_indices[1].input, "a");
        }
    }
}
