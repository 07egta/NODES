//! Independent physical constants and legacy-v1 regression for issue #1329.
use nodes::model::{Graph, NodeKind};
use nodes::parameters::{
    Binding, Parameter, ParameterTable, Source, Unit, WireUnitStatus, check_wire_units,
    connect_numeric_with_units, parse_numeric_input,
};
use nodes::persistence::{Project, decode_project, encode_normal_copy};
use std::collections::BTreeMap;

fn close(actual: f64, expected: f64) {
    let tolerance = 16.0 * f64::EPSILON * expected.abs().max(1.0);
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} (tol={tolerance})"
    );
}

fn literal(name: &str, unit: Unit, value: f64) -> Parameter {
    Parameter {
        name: name.into(),
        unit,
        source: Source::Literal { value },
        min: None,
        max: None,
        public: false,
    }
}

fn formula(name: &str, unit: Unit, expression: &str) -> Parameter {
    Parameter {
        source: Source::Formula {
            expression: expression.into(),
        },
        ..literal(name, unit, 0.0)
    }
}

fn table(parameters: Vec<Parameter>) -> ParameterTable {
    ParameterTable {
        version: 1,
        parameters,
        bindings: Vec::new(),
    }
}

#[test]
fn literal_conversions_and_independent_dimensional_constants() {
    for (input, target, expected) in [
        ("1inch", Unit::Mm, 25.4),
        ("25.4mm", Unit::Inch, 1.0),
        ("1m", Unit::Cm, 100.0),
        ("25cm", Unit::M, 0.25),
        ("180degree", Unit::Rad, std::f64::consts::PI),
        ("pi*1radian", Unit::Deg, 180.0),
        ("1in2", Unit::Mm2, 645.16),
        ("1in3", Unit::Mm3, 16_387.064),
        ("1m2", Unit::Cm2, 10_000.0),
        ("1m3", Unit::Cm3, 1_000_000.0),
        ("2cm*3cm", Unit::Mm2, 600.0),
        ("2cm*3cm*4cm", Unit::Mm3, 24_000.0),
        ("sqrt(16mm2)", Unit::Mm, 4.0),
        ("90min", Unit::H, 1.5),
        ("500ms", Unit::S, 0.5),
        ("500g", Unit::Kg, 0.5),
        ("2kg*3m/(2s)^2", Unit::Newton, 1.5),
        ("1kn", Unit::Newton, 1000.0),
        ("1n", Unit::Newton, 1.0),
        ("2m/(1s)^2", Unit::MmPerS2, 2000.0),
        ("sin(90degree)", Unit::Scalar, 1.0),
        ("10mm/2mm", Unit::Scalar, 5.0),
        ("2cm^2", Unit::Mm2, 400.0),
        ("2*3", Unit::Mm2, 6.0),
    ] {
        close(parse_numeric_input(input, target).unwrap(), expected);
    }
    assert_eq!(Unit::Newton.dimension_exponents(), [1, 0, -2, 1]);
    assert_eq!(Unit::M3.dimension_exponents(), [3, 0, 0, 0]);
    assert_eq!(Unit::Scalar.dimension_exponents(), [0; 4]);
}

#[test]
fn named_conversion_roundtrips_use_independent_physical_values() {
    let cases = [
        (Unit::Cm, Unit::Mm, 2.54, 25.4),
        (Unit::Inch, Unit::M, 12.0, 0.3048),
        (Unit::M, Unit::Inch, -0.0254, -1.0),
        (Unit::Deg, Unit::Rad, 90.0, std::f64::consts::FRAC_PI_2),
        (Unit::Rad, Unit::Deg, std::f64::consts::PI, 180.0),
        (Unit::Cm2, Unit::Mm2, 1.0, 100.0),
        (Unit::Inch2, Unit::Cm2, 1.0, 6.4516),
        (Unit::Inch3, Unit::Cm3, 1.0, 16.387_064),
        (Unit::M3, Unit::Mm3, 0.001, 1_000_000.0),
        (Unit::H, Unit::S, 0.5, 1800.0),
        (Unit::Ms, Unit::Min, 60_000.0, 1.0),
        (Unit::G, Unit::Kg, 100.0, 0.1),
        (Unit::Kilonewton, Unit::Newton, 2.0, 2000.0),
        (Unit::MPerS, Unit::MmPerS, 1.0, 1000.0),
        (Unit::MPerS2, Unit::MmPerS2, 9.81, 9810.0),
    ];
    for (from, to, value, oracle) in cases {
        let first = table(vec![literal("q", from, value)])
            .evaluate(&|| false)
            .unwrap();
        let converted = first["q"].in_unit(to).unwrap();
        close(converted, oracle);
        let second = table(vec![literal("q", to, converted)])
            .evaluate(&|| false)
            .unwrap();
        close(second["q"].in_unit(from).unwrap(), value);
    }

    let zero = table(vec![literal("z", Unit::Inch, -0.0)])
        .evaluate(&|| false)
        .unwrap();
    assert_eq!(
        zero["z"].in_unit(Unit::Mm).unwrap().to_bits(),
        (-0.0_f64).to_bits()
    );
}

#[test]
fn invalid_calculations_are_not_silently_converted() {
    for (input, target) in [
        ("1mm+1s", Unit::Mm),
        ("1kg+1n", Unit::Kg),
        ("1m2+1m3", Unit::M2),
        ("1mm+1", Unit::Mm),
        ("1kg", Unit::Mm),
        ("sin(1kg)", Unit::Scalar),
        ("sqrt(1s)", Unit::S),
        ("1m^0.5", Unit::M),
        ("(1m^16)^16", Unit::M),
        ("1mm/0s", Unit::MmPerS),
        ("1e308m", Unit::Mm),
        ("5e-324g", Unit::Kg),
        ("NaN", Unit::Scalar),
        ("x*1s", Unit::S),
    ] {
        assert!(parse_numeric_input(input, target).is_err(), "{input}");
    }
    assert_eq!(
        parse_numeric_input("-0", Unit::Mm).unwrap().to_bits(),
        (-0.0_f64).to_bits()
    );
    assert!(nodes::expr::parse("1kg").is_err());
}

#[test]
fn named_parameters_propagate_dimensions_and_roundtrip() {
    let input = table(vec![
        literal("width", Unit::Cm, 2.0),
        literal("depth", Unit::Mm, 30.0),
        literal("height", Unit::Cm, 4.0),
        formula("area", Unit::Cm2, "$width*$depth"),
        formula("volume", Unit::Cm3, "$area*$height"),
        literal("mass", Unit::Kg, 2.0),
        literal("distance", Unit::M, 3.0),
        literal("time", Unit::S, 2.0),
        formula("accel", Unit::MPerS2, "$distance/$time^2"),
        formula("force", Unit::Newton, "$mass*$accel"),
        formula("ratio", Unit::Scalar, "$width/$depth"),
    ]);
    let decoded = ParameterTable::decode(&serde_json::to_vec(&input).unwrap()).unwrap();
    assert_eq!(input, decoded);
    let values = decoded.evaluate(&|| false).unwrap();
    close(values["area"].value, 6.0);
    close(values["volume"].value, 24.0);
    close(values["accel"].value, 0.75);
    close(values["force"].value, 1.5);
    close(values["force"].in_unit(Unit::Kilonewton).unwrap(), 0.0015);
    close(values["volume"].in_unit(Unit::Mm3).unwrap(), 24_000.0);
    close(values["ratio"].value, 2.0 / 3.0);
    assert!(values["force"].in_unit(Unit::Kg).is_err());

    let mut wrong = input;
    wrong
        .parameters
        .push(formula("wrong", Unit::Mm, "$mass+$width"));
    assert!(wrong.evaluate(&|| false).is_err());
}

#[test]
fn direct_wire_guard_distinguishes_mismatch_scale_and_unknown() {
    assert_eq!(
        check_wire_units(Some(Unit::Mm), Some(Unit::Mm)),
        WireUnitStatus::Exact
    );
    assert_eq!(
        check_wire_units(Some(Unit::Mm), Some(Unit::Inch)),
        WireUnitStatus::RequiresConversion
    );
    assert_eq!(
        check_wire_units(Some(Unit::Rad), Some(Unit::Deg)),
        WireUnitStatus::RequiresConversion
    );
    assert_eq!(
        check_wire_units(Some(Unit::M2), Some(Unit::M3)),
        WireUnitStatus::Incompatible
    );
    assert_eq!(
        check_wire_units(None, Some(Unit::Scalar)),
        WireUnitStatus::Unspecified
    );
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
    let replacement = graph.add(NodeKind::Number, [0.0, 40.0]).unwrap();
    let target = graph.add(NodeKind::Add, [120.0, 0.0]).unwrap();
    connect_numeric_with_units(&mut graph, source, target, "a", Unit::Mm, Unit::Mm).unwrap();
    let before = graph.clone();
    for unit in [Unit::Cm, Unit::S, Unit::Scalar] {
        assert!(
            connect_numeric_with_units(&mut graph, replacement, target, "a", unit, Unit::Mm)
                .is_err()
        );
        assert_eq!(graph, before);
    }
}

#[test]
fn bound_parameter_audit_rejects_mismatches_without_editing() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
    let target = graph.add(NodeKind::Add, [120.0, 0.0]).unwrap();
    graph.connect(source, target, "a").unwrap();
    graph.connect(source, target, "b").unwrap();
    let mut input = table(vec![literal("size", Unit::Inch, 2.0)]);
    input.bindings.push(Binding {
        parameter: "size".into(),
        node_id: source,
        node_name: graph.node(source).unwrap().name.clone(),
        unit: Unit::Mm,
    });
    let mut expected = BTreeMap::from([((target, "a".into()), Unit::Inch)]);
    let report = input.audit_bound_connections(&graph, &expected).unwrap();
    assert_eq!(report.len(), 2);
    assert_eq!(report[0].status, WireUnitStatus::RequiresConversion);
    assert_eq!(report[1].status, WireUnitStatus::Unspecified);
    let before = graph.clone();
    assert!(
        input
            .apply_to_graph_checked(&mut graph, &expected, &|| false)
            .is_err()
    );
    assert_eq!(graph, before);
    expected.insert((target, "a".into()), Unit::S);
    assert!(
        input
            .apply_to_graph_checked(&mut graph, &expected, &|| false)
            .is_err()
    );
    assert_eq!(graph, before);
    expected.insert((target, "a".into()), Unit::Mm);
    input
        .apply_to_graph_checked(&mut graph, &expected, &|| false)
        .unwrap();
    close(graph.node(source).unwrap().params["value"], 50.8);
}

#[test]
fn audit_does_not_certify_unknown_or_invalid_source_declarations() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
    let target = graph.add(NodeKind::Add, [120.0, 0.0]).unwrap();
    graph.connect(source, target, "a").unwrap();
    let expected = BTreeMap::from([((target, "a".into()), Unit::Mm)]);
    let mut input = table(vec![literal("length", Unit::Mm, 1.0)]);
    let report = input.audit_bound_connections(&graph, &expected).unwrap();
    assert_eq!(report.len(), 1);
    assert_eq!(report[0].status, WireUnitStatus::Unspecified);
    assert_eq!(report[0].source_unit, None);
    assert_eq!(report[0].target_unit, Some(Unit::Mm));

    input.bindings.push(Binding {
        parameter: "missing".into(),
        node_id: source,
        node_name: graph.node(source).unwrap().name.clone(),
        unit: Unit::Mm,
    });
    assert!(input.audit_bound_connections(&graph, &expected).is_err());
    input.bindings[0].parameter = "length".into();
    input.bindings[0].unit = Unit::S;
    assert!(input.audit_bound_connections(&graph, &expected).is_err());
    let before = graph.clone();
    assert!(
        input
            .apply_to_graph_checked(&mut graph, &expected, &|| false)
            .is_err()
    );
    assert_eq!(graph, before);
}

#[test]
fn old_parameter_json_and_native_projects_keep_their_semantics() {
    let json = br#"{
        "version": 1,
        "parameters": [
            {"name":"width","unit":"inch","source":{"kind":"literal","value":1}},
            {"name":"angle","unit":"deg","source":{"kind":"literal","value":90}},
            {"name":"ratio","unit":"scalar","source":{"kind":"literal","value":2}}
        ]
    }"#;
    let old = ParameterTable::decode(json).unwrap();
    let restored = ParameterTable::decode(&serde_json::to_vec(&old).unwrap()).unwrap();
    assert_eq!(restored, old);
    let values = restored.evaluate(&|| false).unwrap();
    close(values["width"].in_unit(Unit::Mm).unwrap(), 25.4);
    close(
        values["angle"].in_unit(Unit::Rad).unwrap(),
        std::f64::consts::FRAC_PI_2,
    );
    close(values["ratio"].value, 2.0);

    let original = decode_project(include_bytes!(
        "../examples/reality/12-precision-block.morph"
    ))
    .unwrap();
    let encoded = encode_normal_copy(&original).unwrap();
    assert_eq!(decode_project(&encoded).unwrap(), original);

    let mut graph = Graph::default();
    let n = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
    graph
        .node_mut(n)
        .unwrap()
        .params
        .insert("value".into(), -0.0);
    let old = Project::new("legacy scalar", graph);
    let reload = decode_project(&encode_normal_copy(&old).unwrap()).unwrap();
    assert_eq!(
        reload.graph.node(n).unwrap().params["value"].to_bits(),
        (-0.0_f64).to_bits()
    );
    assert_eq!(reload.schema_version, 1);
}
