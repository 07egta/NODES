//! Scalar Number binding contract, separate from pointer and text-event fixtures.
//! The binding is the actual setter used by both numeric widgets. These tests
//! deliberately do not assume Grasshopper's midpoint rule or a fixed slider rail.
use super::{Graph, InputSpec, NodeId, NodeKind, parameter_binding};

fn effective_spec(graph: &Graph, number: NodeId) -> InputSpec {
    graph
        .number_control_spec(number)
        .unwrap_or(NodeKind::Number.spec().inputs[0])
}

fn assert_contract(spec: InputSpec, expected: (f64, f64, f64, bool)) {
    assert_eq!(spec.key, "value");
    assert_eq!((spec.min, spec.max, spec.step, spec.integer), expected);
}

#[test]
fn number_binding_fractional_boundaries_do_not_quantize_direct_edits() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let sphere = graph.add(NodeKind::Sphere, [240., 0.]).unwrap();
    graph.connect(number, sphere, "radius").unwrap();
    let spec = effective_spec(&graph, number);
    assert_contract(spec, (0.1, 1000., 0.5, false));

    let mut value = 12.125;
    let mut binding = parameter_binding(&mut value, spec);
    assert_eq!(binding(None), 12.125);
    let just_below_min = f64::from_bits(0.1_f64.to_bits() - 1);
    let just_above_min = f64::from_bits(0.1_f64.to_bits() + 1);
    let just_below_max = f64::from_bits(1000_f64.to_bits() - 1);
    let just_above_max = f64::from_bits(1000_f64.to_bits() + 1);
    for (edited, expected) in [
        (just_below_min, 0.1),
        (0.1, 0.1),
        (just_above_min, just_above_min),
        (12.125, 12.125),
        (just_below_max, just_below_max),
        (1000., 1000.),
        (just_above_max, 1000.),
    ] {
        assert_eq!(binding(Some(edited)).to_bits(), expected.to_bits());
    }
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(binding(Some(invalid)), 1000.);
    }
}

#[test]
fn number_binding_integer_half_ticks_and_limits() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let sphere = graph.add(NodeKind::Sphere, [240., 0.]).unwrap();
    graph.connect(number, sphere, "segments").unwrap();
    let spec = effective_spec(&graph, number);
    assert_contract(spec, (8., 192., 1., true));

    let mut value = 48.;
    let mut binding = parameter_binding(&mut value, spec);
    for (edited, expected) in [
        (7.49, 8.),
        (7.5, 8.),
        (8.49, 8.),
        (8.5, 9.),
        (191.49, 191.),
        (191.5, 192.),
        (192.5, 192.),
        (f64::MAX, 192.),
        (-f64::MAX, 8.),
    ] {
        assert_eq!(binding(Some(edited)), expected, "edit {edited}");
    }

    // A synthetic signed domain isolates NODES' Rust round() tie rule.
    // This is not a claim that Number exposes a user-defined signed domain.
    let mut signed = 0.;
    let mut signed_binding = parameter_binding(
        &mut signed,
        InputSpec {
            min: -3.,
            max: 3.,
            ..spec
        },
    );
    for (edited, expected) in [(-3.5, -3.), (-2.5, -3.), (-0.5, -1.), (0.5, 1.)] {
        assert_eq!(signed_binding(Some(edited)), expected);
    }
}

#[test]
fn number_contract_rewiring_preserves_idle_value_until_an_explicit_edit() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let sphere = graph.add(NodeKind::Sphere, [240., 0.]).unwrap();
    let own = (-1e6, 1e6, 0.1, false);
    let decimal = (0.1, 1000., 0.5, false);
    let integer = (8., 192., 1., true);
    let original = 1.234_567_89_f64;
    graph
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), original);

    assert_contract(effective_spec(&graph, number), own);
    graph.connect(number, sphere, "radius").unwrap();
    assert_contract(effective_spec(&graph, number), decimal);
    graph.connect(number, sphere, "segments").unwrap();
    assert!(graph.number_control_spec(number).is_none());
    assert_contract(effective_spec(&graph, number), own);
    graph.disconnect(sphere, "radius");
    let spec = effective_spec(&graph, number);
    assert_contract(spec, integer);

    let sphere_before = graph.node(sphere).unwrap().clone();
    let node = graph.node_mut(number).unwrap();
    let value = node.params.get_mut("value").unwrap();
    {
        let mut binding = parameter_binding(value, spec);
        assert_eq!(binding(None).to_bits(), original.to_bits());
        assert_eq!(binding(Some(f64::NAN)).to_bits(), original.to_bits());
        assert_eq!(binding(Some(8.5)), 9.);
    }
    assert_eq!(node.params.len(), 1);
    assert_eq!(node.params["value"], 9.);
    assert_eq!(graph.node(sphere), Some(&sphere_before));

    graph.disconnect(sphere, "segments");
    assert_contract(effective_spec(&graph, number), own);
    assert_eq!(graph.node(number).unwrap().params["value"], 9.);
    graph.validate().unwrap();
}
