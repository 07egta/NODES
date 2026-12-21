//! Local midpoint-menu operations. The ordinary canvas has one primary
//! output per node; the tagged multi-output editor is a separate boundary.
use crate::ui_polish::wire_output_type;
use nodes::model::{DataType, Graph, NodeId, NodeKind};

// Only operations whose unconnected inputs have defaults (or no other
// inputs). This deliberately is not another palette or search index.
const KINDS: [NodeKind; 6] = [
    NodeKind::Add,
    NodeKind::Subtract,
    NodeKind::Multiply,
    NodeKind::Divide,
    NodeKind::Abs,
    NodeKind::CurveReverse,
];

#[derive(Clone)]
pub(super) struct Edge {
    pub from: NodeId,
    pub to: NodeId,
    pub input: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Candidate {
    pub kind: NodeKind,
    pub input: &'static str,
    pub label: &'static str,
}

/// A hint based on existing declared types, not a promise that evaluation
/// succeeds. An unknown effective source type is not a concrete candidate.
pub(super) fn candidates(graph: &Graph, edge: &Edge) -> Vec<Candidate> {
    let Some(target) = graph.node(edge.to) else {
        return Vec::new();
    };
    if target.baked.is_some() || target.inputs.get(&edge.input) != Some(&edge.from) {
        return Vec::new();
    }
    let Some(destination) = target
        .kind
        .spec()
        .inputs
        .iter()
        .find(|spec| spec.key == edge.input)
    else {
        return Vec::new();
    };
    let Some(source) = wire_output_type(graph, edge.from).filter(|t| *t != DataType::Any) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    for kind in KINDS {
        let spec = kind.spec();
        if !destination.kind.accepts(spec.output) {
            continue;
        }
        for input in spec.inputs {
            if input.kind.accepts(source)
                && spec
                    .inputs
                    .iter()
                    .all(|other| other.key == input.key || other.default.is_some())
            {
                result.push(Candidate {
                    kind,
                    input: input.key,
                    label: input.label,
                });
            }
        }
    }
    result
}

/// Recheck the precise edge and chosen socket at commit. Existing Graph::add
/// and Graph::connect own position, allocator, type and cycle validation.
/// Neither the old edge nor its siblings are disconnected in advance.
pub(super) fn commit(
    graph: &mut Graph,
    edge: &Edge,
    candidate: Candidate,
    position: [f32; 2],
) -> Result<NodeId, String> {
    if !candidates(graph, edge).contains(&candidate) {
        return Err("配線または型候補が変更されたため、挿入できません。".into());
    }
    let next_id = graph.next_id;
    let id = graph.add(candidate.kind, position)?;
    if let Err(error) = graph
        .connect(edge.from, id, candidate.input)
        .and_then(|()| graph.connect(id, edge.to, &edge.input))
    {
        // connect already restores its own failed replacement. The only
        // successfully added edge can belong to the new node, so remove it.
        graph.remove(id);
        graph.next_id = next_id;
        return Err(error);
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::engine::Evaluator;
    use nodes::model::Value;

    fn fixture() -> (Graph, Edge, NodeId, NodeId) {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let other = graph.add(NodeKind::Number, [0., 200.]).unwrap();
        let target = graph.add(NodeKind::Multiply, [600., 0.]).unwrap();
        let sibling = graph.add(NodeKind::Add, [600., 200.]).unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 7.);
        graph
            .node_mut(other)
            .unwrap()
            .params
            .insert("value".into(), 3.);
        graph.connect(source, target, "b").unwrap();
        graph.connect(other, target, "a").unwrap();
        graph.connect(source, sibling, "a").unwrap();
        (
            graph,
            Edge {
                from: source,
                to: target,
                input: "b".into(),
            },
            other,
            sibling,
        )
    }

    fn add_b(graph: &Graph, edge: &Edge) -> Candidate {
        candidates(graph, edge)
            .into_iter()
            .find(|c| c.kind == NodeKind::Add && c.input == "b")
            .unwrap()
    }

    #[test]
    fn both_input_sockets_are_offered_and_only_the_chosen_edge_is_split() {
        let (mut graph, edge, other, sibling) = fixture();
        let choices = candidates(&graph, &edge);
        assert!(
            choices
                .iter()
                .any(|c| c.kind == NodeKind::Add && c.input == "a")
        );
        assert!(
            choices
                .iter()
                .any(|c| c.kind == NodeKind::Add && c.input == "b")
        );
        assert!(!choices.iter().any(|c| c.kind == NodeKind::CurveReverse));
        let before = graph.clone();
        // Merely viewing candidates is not an edit.
        assert_eq!(graph, before);
        let candidate = add_b(&graph, &edge);
        let inserted = commit(&mut graph, &edge, candidate, [300., 0.]).unwrap();
        assert_eq!(inserted, before.next_id);
        assert_eq!(graph.node(inserted).unwrap().inputs["b"], edge.from);
        assert!(!graph.node(inserted).unwrap().inputs.contains_key("a"));
        assert_eq!(graph.node(edge.to).unwrap().inputs["a"], other);
        assert_eq!(graph.node(edge.to).unwrap().inputs["b"], inserted);
        assert_eq!(graph.node(sibling).unwrap().inputs["a"], edge.from);
        graph.validate().unwrap();
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(
            evaluation.outputs[&edge.to].as_ref().unwrap().branches[&vec![0]],
            vec![Value::Number(21.)]
        );
        assert_eq!(
            evaluation.outputs[&sibling].as_ref().unwrap().branches[&vec![0]],
            vec![Value::Number(17.)]
        );
    }

    #[test]
    fn stale_bad_type_wrong_socket_and_bad_position_leave_graph_unchanged() {
        let (mut graph, edge, other, _) = fixture();
        let candidate = add_b(&graph, &edge);
        let before = graph.clone();
        for invalid in [
            Candidate {
                kind: NodeKind::CurveReverse,
                ..candidate
            },
            Candidate {
                input: "not-a-port",
                ..candidate
            },
        ] {
            assert!(commit(&mut graph, &edge, invalid, [300., 0.]).is_err());
            assert_eq!(graph, before);
        }
        assert!(commit(&mut graph, &edge, candidate, [f32::NAN, 0.]).is_err());
        assert_eq!(graph, before);
        graph.connect(other, edge.to, &edge.input).unwrap();
        let after_rewire = graph.clone();
        assert!(commit(&mut graph, &edge, candidate, [300., 0.]).is_err());
        assert_eq!(graph, after_rewire);
    }

    #[test]
    fn unknown_relay_types_do_not_become_concrete_suggestions() {
        let mut graph = Graph::default();
        let relay = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
        let target = graph.add(NodeKind::Add, [300., 0.]).unwrap();
        graph.connect(relay, target, "a").unwrap();
        let edge = Edge {
            from: relay,
            to: target,
            input: "a".into(),
        };
        assert!(candidates(&graph, &edge).is_empty());
        let source = graph.add(NodeKind::Number, [0., 200.]).unwrap();
        graph.connect(source, relay, "value").unwrap();
        assert!(!candidates(&graph, &edge).is_empty());
    }
}
