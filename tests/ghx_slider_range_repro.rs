//! Isolated desired contract; intentionally not counted as a green baseline test.
use nodes::ghx;
use nodes::model::NodeKind;

const LEGACY: &[u8] = include_bytes!("fixtures/ghx-compat-dec08/legacy-chain.ghx");

#[test]
#[ignore = "known loss: conversion accepts slider range but native Number uses a fixed range"]
fn slider_range_must_be_preserved_or_conversion_must_refuse() {
    let report = ghx::inspect(LEGACY).unwrap();
    assert_eq!(report.objects[0].slider_value, Some(-2.5));
    // Authored bounds [-8, 8] and Digits=2 are retained in the inert source.
    assert!(report.source_xml.contains("<item name=\"Min\">-8</item>"));
    assert!(report.source_xml.contains("<item name=\"Max\">8</item>"));
    assert!(report.source_xml.contains("<item name=\"Digits\">2</item>"));
    if let Ok(project) = ghx::convert(LEGACY) {
        let slider = &project.graph.nodes[0];
        assert_eq!(slider.kind, NodeKind::Number);
        let spec = slider
            .kind
            .spec()
            .inputs
            .iter()
            .find(|input| input.key == "value")
            .unwrap();
        assert_eq!(
            (spec.min, spec.max),
            (-8.0, 8.0),
            "GHX accepted but the authored slider bounds were lost"
        );
    }
}
