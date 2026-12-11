//! Independent graph-level vector/point fixtures, including scalar bit parity.
//! Run the opt-in timing fixture on both base and candidate with the same test:
//! cargo test --release --locked --test vector_batch_performance -- --ignored --nocapture
use nodes::data_tree::{ItemMatches, MATCH_PARAM, MatchMode};
use nodes::engine::Evaluator;
use nodes::math_nodes;
use nodes::model::{Graph, MAX_ITEMS, NodeId, NodeKind, Value};
use nodes::node_access::supports_item_matching;
use std::hint::black_box;
use std::time::Instant;

const KINDS: [NodeKind; 11] = [
    NodeKind::VectorAddition,
    NodeKind::VectorSubtraction,
    NodeKind::DotProduct,
    NodeKind::CrossProduct,
    NodeKind::VectorLength,
    NodeKind::Unitize,
    NodeKind::VectorBetweenPoints,
    NodeKind::PlaneProject,
    NodeKind::PlaneCoordinates,
    NodeKind::PlanePoint,
    NodeKind::ChangeBasis,
];

fn vector(graph: &mut Graph, p: [f64; 3]) -> NodeId {
    let id = graph.add(NodeKind::ConstructVector, [0.; 2]).unwrap();
    graph.node_mut(id).unwrap().params.extend([
        ("x".into(), p[0]),
        ("y".into(), p[1]),
        ("z".into(), p[2]),
    ]);
    id
}

fn fixture(kind: NodeKind, count: usize, mode: MatchMode) -> (Graph, NodeId, Vec<NodeId>) {
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0.; 2]).unwrap();
    graph.node_mut(series).unwrap().params.extend([
        ("start".into(), 0.25),
        ("step".into(), 0.125),
        ("count".into(), count as f64),
    ]);
    let points = vector(&mut graph, [0., 3., -4.]);
    graph.connect(series, points, "x").unwrap();
    let target = graph.add(kind, [0.; 2]).unwrap();
    let inputs = match kind {
        NodeKind::VectorLength | NodeKind::Unitize => vec![("vector", points)],
        NodeKind::PlaneProject | NodeKind::PlaneCoordinates | NodeKind::PlanePoint => vec![
            ("origin", vector(&mut graph, [2., -3., 4.])),
            ("axis_x", vector(&mut graph, [1., 2., 3.])),
            ("axis_y", vector(&mut graph, [-2., 5., 1.])),
            ("point", points),
        ],
        NodeKind::ChangeBasis => vec![
            ("origin_a", vector(&mut graph, [2., -3., 4.])),
            ("x_a", vector(&mut graph, [1., 2., 3.])),
            ("y_a", vector(&mut graph, [-2., 5., 1.])),
            ("origin_b", vector(&mut graph, [-4., 1., 2.])),
            ("x_b", vector(&mut graph, [0., 1., 2.])),
            ("y_b", vector(&mut graph, [3., -1., 1.])),
            ("point", points),
        ],
        _ => vec![("a", points), ("b", vector(&mut graph, [-1., 2., 0.5]))],
    };
    for &(port, source) in &inputs {
        graph.connect(source, target, port).unwrap();
    }
    if supports_item_matching(kind) {
        let mode_value = match mode {
            MatchMode::Longest => 0.,
            MatchMode::Shortest => 1.,
            MatchMode::Cross => 2.,
        };
        graph
            .node_mut(target)
            .unwrap()
            .params
            .insert(MATCH_PARAM.into(), mode_value);
    }
    graph.validate().unwrap();
    (
        graph,
        target,
        inputs.into_iter().map(|(_, id)| id).collect(),
    )
}

fn assert_bits(actual: &Value, expected: &Value) {
    match (actual, expected) {
        (Value::Number(a), Value::Number(b)) => assert_eq!(a.to_bits(), b.to_bits()),
        (Value::Point(a), Value::Point(b)) => {
            assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
        }
        _ => panic!("unexpected result type"),
    }
}

fn check(graph: &Graph, target: NodeId, inputs: &[NodeId], kind: NodeKind, mode: MatchMode) {
    let evaluated = Evaluator::default().evaluate(graph, &|| false);
    let lists: Vec<&[Value]> = inputs
        .iter()
        .map(|id| evaluated.outputs[id].as_ref().unwrap().branches[&vec![0]].as_slice())
        .collect();
    let mut matches = ItemMatches::new(&lists, mode, MAX_ITEMS).unwrap();
    let tree = evaluated.outputs[&target].as_ref().unwrap();
    assert_eq!(tree.branches.len(), 1);
    let values = &tree.branches[&vec![0]];
    assert_eq!(values.len(), matches.cardinality());
    let mut args = Vec::with_capacity(inputs.len());
    for actual in values {
        assert!(matches.next_into(&mut args));
        let expected = math_nodes::run_item(kind, &args, &|| false).unwrap();
        assert_eq!(expected.len(), 1);
        assert_bits(actual, &expected[0]);
    }
    assert!(!matches.next_into(&mut args));
}

fn modes_for(kind: NodeKind) -> &'static [MatchMode] {
    if supports_item_matching(kind) {
        &[MatchMode::Longest, MatchMode::Shortest, MatchMode::Cross]
    } else {
        // Single-input adapters cannot change their data matching.
        &[MatchMode::Longest]
    }
}

#[test]
fn vector_graph_matches_scalar_at_batch_boundaries_and_matching_modes() {
    for kind in KINDS {
        for count in [1, 63, 64, 65, 257, 512] {
            for &mode in modes_for(kind) {
                let (graph, target, inputs) = fixture(kind, count, mode);
                check(&graph, target, &inputs, kind, mode);
            }
        }
    }
}

#[test]
fn vector_scalar_edge_contract() {
    let zero = Value::Point([0.; 3]);
    let tiny = Value::Point([f64::from_bits(1), 0., 0.]);
    let invalid = Value::Point([f64::NAN, 0., 0.]);
    let unit = Value::Point([1., 0., 0.]);
    assert!(math_nodes::run_item(NodeKind::Unitize, &[&zero], &|| false).is_err());
    assert_bits(
        &math_nodes::run_item(NodeKind::Unitize, &[&tiny], &|| false).unwrap()[0],
        &unit,
    );
    assert_bits(
        &math_nodes::run_item(NodeKind::VectorLength, &[&zero], &|| false).unwrap()[0],
        &Value::Number(0.),
    );
    assert!(math_nodes::run_item(NodeKind::VectorAddition, &[&invalid, &unit], &|| false).is_err());
    assert!(math_nodes::run_item(NodeKind::VectorLength, &[&unit], &|| true).is_err());
}

#[test]
#[ignore = "release graph timings, run explicitly; no unstable CI time threshold"]
fn vector_graph_release_timings() {
    for kind in KINDS {
        for count in [64, 257, 512] {
            let (graph, target, inputs) = fixture(kind, count, MatchMode::Longest);
            check(&graph, target, &inputs, kind, MatchMode::Longest);
            // Fresh evaluators avoid measuring cache hits. Fixture construction
            // and correctness checks are excluded. Timings include graph and
            // upstream point generation, not just the mathematical kernel.
            let repetitions = 100_000_usize.div_ceil(count);
            let mut samples = [0.; 5];
            for sample in &mut samples {
                let start = Instant::now();
                for _ in 0..repetitions {
                    let mut evaluator = Evaluator::default();
                    black_box(evaluator.evaluate(black_box(&graph), &|| false));
                }
                *sample = start.elapsed().as_secs_f64() * 1e9 / (count * repetitions) as f64;
            }
            samples.sort_by(f64::total_cmp);
            println!(
                "{kind:?} branch={count} streamed={} median_ns_per_item={:.3}",
                count * repetitions,
                samples[2]
            );
        }
    }
}
