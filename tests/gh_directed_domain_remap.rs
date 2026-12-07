//! GH1 directed interval and remapping fixtures through existing public NODES APIs.
//! Expected numbers are hand-derived from the directed affine contract, not from
//! a second copy of the implementation. See the PR for specification references.
//! GH native Domain items and simultaneous S/E or R/C ports are not exercised.

use nodes::{
    engine::Evaluator,
    gh_nodes,
    model::{Graph, NodeId, NodeKind, Tree, Value},
};

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn remap(
    values: &[f64],
    source: [f64; 2],
    target: [f64; 2],
    clamp: bool,
) -> Result<Vec<Value>, String> {
    let values = numbers(values);
    let t0 = [Value::Number(target[0])];
    let t1 = [Value::Number(target[1])];
    let explicit = [Value::Number(1.0)];
    let s0 = [Value::Number(source[0])];
    let s1 = [Value::Number(source[1])];
    let clip = [Value::Number(if clamp { 1.0 } else { 0.0 })];
    gh_nodes::run_list(
        NodeKind::Remap,
        &[&values, &t0, &t1, &explicit, &s0, &s1, &clip],
        &|| false,
    )
}

#[test]
fn explicit_remap_all_directions_extrapolate_or_clip_without_reordering() {
    // Nonmonotonic values, repeated midpoint, both endpoints and both overshoots.
    let values = [8.0, 6.0, 2.0, 4.0, 0.0, 4.0];
    let rising = [40.0, 30.0, 10.0, 20.0, 0.0, 20.0];
    let falling = [0.0, 10.0, 30.0, 20.0, 40.0, 20.0];
    let rising_clip = [30.0, 30.0, 10.0, 20.0, 10.0, 20.0];
    let falling_clip = [10.0, 10.0, 30.0, 20.0, 30.0, 20.0];

    for (source, target, mapped, clipped) in [
        ([2.0, 6.0], [10.0, 30.0], rising, rising_clip),
        ([6.0, 2.0], [10.0, 30.0], falling, falling_clip),
        ([2.0, 6.0], [30.0, 10.0], falling, falling_clip),
        ([6.0, 2.0], [30.0, 10.0], rising, rising_clip),
    ] {
        assert_eq!(remap(&values, source, target, false), Ok(numbers(&mapped)));
        assert_eq!(remap(&values, source, target, true), Ok(numbers(&clipped)));
    }
}

#[test]
fn zero_width_target_is_constant_even_outside_the_source() {
    for source in [[2.0, 6.0], [6.0, 2.0]] {
        for clamp in [false, true] {
            assert_eq!(
                remap(&[0.0, 2.0, 4.0, 6.0, 8.0], source, [-3.0, -3.0], clamp),
                Ok(numbers(&[-3.0; 5]))
            );
        }
    }
}

#[test]
fn zero_width_source_current_native_midpoint_policy_not_gh_certification() {
    // A zero source span has no unique affine coordinate. Native NODES
    // documents a midpoint fallback; GH1 runtime warning/value is unverified.
    // Do not change this characterization into a GH compatibility claim.
    for target in [[10.0, 30.0], [30.0, 10.0]] {
        for clamp in [false, true] {
            assert_eq!(
                remap(&[1.0, 2.0, 3.0], [2.0, 2.0], target, clamp),
                Ok(numbers(&[20.0; 3]))
            );
        }
    }
}

fn node(graph: &mut Graph, kind: NodeKind, settings: &[(&str, f64)]) -> NodeId {
    let id = graph.add(kind, [0.0, 0.0]).unwrap();
    for &(key, value) in settings {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn domain_endpoints(graph: &mut Graph, endpoints: [f64; 2]) -> (NodeId, [NodeId; 2]) {
    let domain = node(
        graph,
        NodeKind::ConstructDomain,
        &[("start", endpoints[0]), ("end", endpoints[1])],
    );
    let start = node(graph, NodeKind::DomainEndpoint, &[("end", 0.0)]);
    let end = node(graph, NodeKind::DomainEndpoint, &[("end", 1.0)]);
    graph.connect(domain, start, "domain").unwrap();
    graph.connect(domain, end, "domain").unwrap();
    (domain, [start, end])
}

#[test]
fn graph_construct_deconstruct_and_remap_composition_preserves_authored_order() {
    let mut graph = Graph::default();
    let (source_domain, source) = domain_endpoints(&mut graph, [6.0, 2.0]);
    let (target_domain, target) = domain_endpoints(&mut graph, [30.0, 10.0]);
    let (singleton_domain, singleton) = domain_endpoints(&mut graph, [7.0, 7.0]);
    let input = node(&mut graph, NodeKind::Number, &[]);
    graph
        .bake_node(
            input,
            &Tree {
                branches: [(vec![0], numbers(&[8.0, 6.0, 2.0, 4.0, 0.0, 4.0]))].into(),
            },
        )
        .unwrap();

    let mapped = node(&mut graph, NodeKind::Remap, &[("use_source", 1.0)]);
    let clipped = node(
        &mut graph,
        NodeKind::Remap,
        &[("use_source", 1.0), ("clamp", 1.0)],
    );
    let constant = node(&mut graph, NodeKind::Remap, &[("use_source", 1.0)]);
    for (id, target) in [(mapped, target), (clipped, target), (constant, singleton)] {
        graph.connect(input, id, "values").unwrap();
        graph.connect(source[0], id, "source_min").unwrap();
        graph.connect(source[1], id, "source_max").unwrap();
        graph.connect(target[0], id, "target_min").unwrap();
        graph.connect(target[1], id, "target_max").unwrap();
    }

    graph.validate().unwrap();
    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    for (id, expected) in [
        (source_domain, &[6.0, 2.0][..]),
        (target_domain, &[30.0, 10.0][..]),
        (singleton_domain, &[7.0, 7.0][..]),
        (source[0], &[6.0][..]),
        (source[1], &[2.0][..]),
        (target[0], &[30.0][..]),
        (target[1], &[10.0][..]),
        (singleton[0], &[7.0][..]),
        (singleton[1], &[7.0][..]),
        (mapped, &[40.0, 30.0, 10.0, 20.0, 0.0, 20.0][..]),
        (clipped, &[30.0, 30.0, 10.0, 20.0, 10.0, 20.0][..]),
        (constant, &[7.0; 6][..]),
    ] {
        assert_eq!(
            evaluation.outputs[&id],
            Ok(Tree {
                branches: [(vec![0], numbers(expected))].into(),
            })
        );
    }
}

#[test]
#[ignore = "Known affine endpoint cancellation on main; Remap implementation overlaps PR #974"]
fn remap_small_nonzero_target_endpoint_must_not_round_to_zero() {
    // t=1 must return the authored end exactly. The current expression
    // 524288 + (1e-12 - 524288) rounds the difference to -524288.
    // The same issue affects clipped values beyond that endpoint.
    let source = [0.0, 1.0];
    let target = [524_288.0, 1e-12];
    assert_eq!(
        remap(&[0.0, 1.0], source, target, false),
        Ok(numbers(&[524_288.0, 1e-12]))
    );
    assert_eq!(
        remap(&[0.0, 1.0, 2.0], source, target, true),
        Ok(numbers(&[524_288.0, 1e-12, 1e-12]))
    );
}
