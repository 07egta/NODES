//! Clipboard operations through the existing normal and tagged APIs.
use nodes::{
    graph_clipboard::{GraphClipboard, PortClipboard, duplicate_selection},
    model::{Graph, NodeId, NodeKind},
    multi_port::{PortEvaluator, PortProject, PortRef, Wire, X_PORT, Z_PORT},
    persistence::Project,
};
use std::collections::BTreeSet;

fn position(graph: &Graph, id: NodeId) -> [f32; 2] {
    graph.node(id).unwrap().position
}

fn set_param(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert(key.into(), value);
}

#[test]
fn paste_at_preserves_reordered_selection_snapshot_and_relative_positions() {
    let mut graph = Graph::default();
    let outside = graph.add(NodeKind::Number, [-300., 0.]).unwrap();
    let a = graph.add(NodeKind::Number, [-20., 30.]).unwrap();
    let b = graph.add(NodeKind::Add, [80., -10.]).unwrap();
    let sink = graph.add(NodeKind::Add, [200., 0.]).unwrap();
    set_param(&mut graph, a, "value", 7.25);
    set_param(&mut graph, b, "b", -3.5);
    graph.node_mut(a).unwrap().name = "snapshot".into();
    graph.node_mut(a).unwrap().preview = false;
    graph.connect(a, b, "a").unwrap();
    graph.connect(outside, b, "b").unwrap();
    graph.connect(b, sink, "a").unwrap();
    // File order differs from ID order; remapping must use old IDs.
    graph.nodes.swap(1, 2);
    let selection = BTreeSet::from([a, b, 999]);
    let clip = GraphClipboard::capture(&graph, &selection).unwrap();
    assert_eq!(clip.len(), 2);
    set_param(&mut graph, a, "value", 99.);
    let original = graph.nodes.clone();

    for (anchor, expected_a, expected_b) in [
        ([50., 60.], [50., 100.], [150., 60.]),
        (
            [999_990., -999_990.],
            [999_900., -999_950.],
            [1_000_000., -999_990.],
        ),
    ] {
        let next = graph.next_id;
        let fresh = clip.paste_at(&mut graph, anchor).unwrap();
        assert_eq!(fresh, BTreeSet::from([next, next + 1]));
        let (b2, a2) = (next, next + 1);
        assert_eq!(position(&graph, a2), expected_a);
        assert_eq!(position(&graph, b2), expected_b);
        let copied = graph.node(a2).unwrap();
        assert_eq!(copied.name, "snapshot");
        assert!(!copied.preview);
        assert_eq!(copied.params["value"].to_bits(), 7.25_f64.to_bits());
        let copied = graph.node(b2).unwrap();
        assert_eq!(copied.params["b"].to_bits(), (-3.5_f64).to_bits());
        assert_eq!(copied.inputs.len(), 1);
        assert_eq!(copied.inputs["a"], a2);
        assert_eq!(graph.node(sink).unwrap().inputs["a"], b);
        assert_eq!(&graph.nodes[..original.len()], original.as_slice());
        graph.validate().unwrap();
    }
}

#[test]
fn duplicate_uses_one_translation_and_retains_only_incoming_external_wires() {
    let mut graph = Graph::default();
    let outside = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let a = graph
        .add(NodeKind::Number, [999_940., -999_940.])
        .unwrap();
    let b = graph.add(NodeKind::Add, [999_980., -999_980.]).unwrap();
    let sink = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    graph.connect(a, b, "a").unwrap();
    graph.connect(outside, b, "b").unwrap();
    graph.connect(b, sink, "a").unwrap();
    let original = graph.nodes.clone();
    let selected = BTreeSet::from([a, b]);
    let fresh = duplicate_selection(&mut graph, &selected, [100., -100.]).unwrap();
    assert_eq!(fresh, BTreeSet::from([4, 5]));
    assert_eq!(position(&graph, 4), [999_960., -999_960.]);
    assert_eq!(position(&graph, 5), [1_000_000., -1_000_000.]);
    assert_eq!(graph.node(5).unwrap().inputs["a"], 4);
    assert_eq!(graph.node(5).unwrap().inputs["b"], outside);
    assert_eq!(graph.node(sink).unwrap().inputs["a"], b);
    assert_eq!(&graph.nodes[..original.len()], original.as_slice());
    graph.validate().unwrap();
}

fn tagged() -> PortProject {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [100., 80.]).unwrap();
    let sum = graph.add(NodeKind::Add, [200., 40.]).unwrap();
    let result = graph.add(NodeKind::Add, [400., 60.]).unwrap();
    let outside = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let sink = graph.add(NodeKind::Add, [500., 60.]).unwrap();
    set_param(&mut graph, point, "x", 2.);
    set_param(&mut graph, point, "z", 19.);
    set_param(&mut graph, result, "b", 100.);
    set_param(&mut graph, outside, "value", 7.);
    let mut document = PortProject::from_legacy(Project::new("ports", graph)).unwrap();
    let x = PortRef {
        node: point,
        port: X_PORT,
    };
    let z = PortRef {
        node: point,
        port: Z_PORT,
    };
    for (from, to, input) in [
        (z, sum, "b"),
        (PortRef::primary(outside), result, "b"),
        (x, sum, "a"),
        (PortRef::primary(result), sink, "a"),
        (PortRef::primary(sum), result, "a"),
    ] {
        document.connect(from, to, input).unwrap();
    }
    document
}

fn wire(from: PortRef, to: NodeId, input: &str) -> Wire {
    Wire {
        from,
        to,
        input: input.into(),
    }
}

fn internal_routes(point: NodeId, sum: NodeId, result: NodeId) -> [Wire; 3] {
    let x = PortRef {
        node: point,
        port: X_PORT,
    };
    let z = PortRef {
        node: point,
        port: Z_PORT,
    };
    [
        wire(z, sum, "b"),
        wire(x, sum, "a"),
        wire(PortRef::primary(sum), result, "a"),
    ]
}

fn scalar(document: &PortProject, id: NodeId) -> f64 {
    let port = PortRef::primary(id);
    let result = PortEvaluator::default()
        .evaluate(document, &[port], &|| false)
        .unwrap();
    result.outputs[&port]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .next()
        .unwrap()
        .number()
        .unwrap()
}

#[test]
fn tagged_two_outputs_two_inputs_and_interleaved_external_wires() {
    let source = tagged();
    let selected = BTreeSet::from([0, 1, 2]);
    let clip = PortClipboard::capture(&source, &selected).unwrap();
    let mut target = source.clone();
    // The destination contains the same numeric external IDs. They must not
    // be mistaken for endpoints belonging to the pasted selection.
    set_param(&mut target.project.graph, 3, "value", 41.);
    let original = target.clone();
    let original_wires = original.wires.len();
    for offset in [[20., 30.], [999_900., -1_000_000.]] {
        let start = target.wires.len();
        let p = target.project.graph.next_id;
        let fresh = clip.paste(&mut target, offset).unwrap();
        assert_eq!(fresh, BTreeSet::from([p, p + 1, p + 2]));
        assert_eq!(&target.wires[start..], &internal_routes(p, p + 1, p + 2));
        assert_eq!(&target.wires[..original_wires], original.wires.as_slice());
        let graph = &target.project.graph;
        assert_eq!(
            &graph.nodes[..original.project.graph.nodes.len()],
            original.project.graph.nodes.as_slice()
        );
        let point = position(graph, p);
        let sum = position(graph, p + 1);
        let end = position(graph, p + 2);
        assert_eq!([sum[0] - point[0], sum[1] - point[1]], [100., -40.]);
        assert_eq!([end[0] - point[0], end[1] - point[1]], [300., -20.]);
        assert_eq!(scalar(&target, p + 1), 21.);
        assert_eq!(scalar(&target, p + 2), 121.);
        assert_eq!(scalar(&target, 2), 62.);
        target.validate().unwrap();
    }
    assert_eq!(source, tagged());

    let start = target.wires.len();
    let p = target.project.graph.next_id;
    let fresh =
        PortClipboard::duplicate_selection(&mut target, &selected, [20., 30.]).unwrap();
    assert_eq!(fresh, BTreeSet::from([p, p + 1, p + 2]));
    let [z, x, sum] = internal_routes(p, p + 1, p + 2);
    let expected = [z, wire(PortRef::primary(3), p + 2, "b"), x, sum];
    assert_eq!(&target.wires[start..], expected.as_slice());
    assert_eq!(&target.wires[..original_wires], original.wires.as_slice());
    assert_eq!(scalar(&target, p + 1), 21.);
    assert_eq!(scalar(&target, p + 2), 62.);
    target.validate().unwrap();
}

#[test]
fn nonfinite_offsets_are_refused_atomically_and_empty_selection_is_a_noop() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let selected = BTreeSet::from([id]);
    let clip = GraphClipboard::capture(&graph, &selected).unwrap();
    let empty = GraphClipboard::capture(&graph, &BTreeSet::from([999])).unwrap();
    let before = graph.clone();

    let mut document = tagged();
    let selected_ports = BTreeSet::from([0, 1, 2]);
    let port_clip = PortClipboard::capture(&document, &selected_ports).unwrap();
    let before_ports = document.clone();
    for invalid in [[f32::NAN, 0.], [0., f32::INFINITY], [f32::NEG_INFINITY, 0.]] {
        assert!(clip.paste(&mut graph, invalid).is_err());
        assert!(clip.paste_at(&mut graph, invalid).is_err());
        assert!(duplicate_selection(&mut graph, &selected, invalid).is_err());
        assert_eq!(graph, before);
        assert!(port_clip.paste(&mut document, invalid).is_err());
        assert!(
            PortClipboard::duplicate_selection(&mut document, &selected_ports, invalid)
                .is_err()
        );
        assert_eq!(document, before_ports);
    }
    assert!(empty.paste_at(&mut graph, [0.; 2]).unwrap().is_empty());
    assert_eq!(graph, before);
}
