use nodes::engine::Evaluator;
use nodes::ghx::{convert, inspect};
use nodes::model::{NodeKind, Value};
use nodes::persistence::Project;

const ORDERED: &str = include_str!("fixtures/ghx/ordered.ghx");
const REVERSED: &str = include_str!("fixtures/ghx/reversed.ghx");
const PARAMETER_TYPE: &str = "8ec86459-bf01-4409-baee-174d0d2b13d0";

#[test]
fn adds_two_slider_sources_in_archive_order_after_native_round_trip() {
    for (input, expected) in [(ORDERED, [12., 15.]), (REVERSED, [15., 12.])] {
        let project = convert(input.as_bytes()).unwrap();
        let serialized = serde_json::to_string(&project).unwrap();
        let project: Project = serde_json::from_str(&serialized).unwrap();
        let output = project
            .graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Add)
            .unwrap();
        assert_eq!(
            project
                .graph
                .nodes
                .iter()
                .filter(|n| n.kind == NodeKind::MergeTree)
                .count(),
            1
        );
        let eval = Evaluator::default().evaluate(&project.graph, &|| false);
        assert_eq!(
            eval.outputs[&output.id].as_ref().unwrap().branches[&vec![0]],
            expected.map(Value::Number)
        );
    }
}

#[test]
fn source_indices_determine_order_not_physical_xml_item_order() {
    const ONE: &str =
        r#"<item name="Source" index="0">11111111-1111-1111-1111-111111111110</item>"#;
    const TWO: &str =
        r#"<item name="Source" index="1">11111111-1111-1111-1111-111111111111</item>"#;
    assert!(ORDERED.contains(&format!("{ONE}{TWO}")));
    let input = ORDERED.replace(&format!("{ONE}{TWO}"), &format!("{TWO}{ONE}"));
    let report = inspect(input.as_bytes()).unwrap();
    let indices: Vec<_> = report
        .connections
        .iter()
        .filter(|w| w.target_port == Some(0))
        .map(|w| w.source_object)
        .collect();
    assert_eq!(indices, [Some(0), Some(1)]);
    let project = convert(input.as_bytes()).unwrap();
    let helper = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::MergeTree)
        .unwrap();
    assert_eq!(helper.inputs["a"], project.graph.nodes[0].id);
    assert_eq!(helper.inputs["b"], project.graph.nodes[1].id);
}

#[test]
fn still_refuses_duplicate_sources_modifiers_and_unproven_parameter_types() {
    let duplicate = ORDERED.replace(
        r#"name="Source" index="1">11111111-1111-1111-1111-111111111111"#,
        r#"name="Source" index="1">11111111-1111-1111-1111-111111111110"#,
    );
    let modifier = ORDERED.replace(
        r#"<item name="Name">A</item>"#,
        r#"<item name="Name">A</item><item name="DataMapping">2</item>"#,
    );
    let unknown = ORDERED.replace(PARAMETER_TYPE, "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
    for input in [duplicate, modifier, unknown] {
        assert_ne!(input, ORDERED);
        assert!(inspect(input.as_bytes()).is_ok());
        assert!(convert(input.as_bytes()).is_err());
    }
}
