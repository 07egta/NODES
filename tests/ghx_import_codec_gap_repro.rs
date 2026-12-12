//! Known codec gap reproduction, NOT a positive compatibility certificate.
//! If a future importer preserves slider bounds/precision, update this characterization.
use nodes::ghx;

const A: &[u8] = include_bytes!("fixtures/ghx-import-audit/slider-metadata-a.ghx");
const B: &[u8] = include_bytes!("fixtures/ghx-import-audit/slider-metadata-b.ghx");

#[test]
fn baseline_repro_distinct_slider_metadata_collapses_to_same_native_graph() {
    let a = ghx::inspect(A).unwrap();
    let b = ghx::inspect(B).unwrap();
    assert_eq!(a.source_xml.as_bytes(), A);
    assert_eq!(b.source_xml.as_bytes(), B);
    assert_ne!(a.source_xml, b.source_xml);
    assert_eq!(a.objects[0].slider_value, Some(2.5));
    assert_eq!(b.objects[0].slider_value, Some(2.5));
    // The source archives differ in Min, Max and Digits. Current native
    // conversion has only the Number node's scalar value and loses this
    // distinction; a passing reproduction means the GAP still exists.
    let native_a = ghx::convert(A).unwrap();
    let native_b = ghx::convert(B).unwrap();
    assert_eq!(native_a.graph, native_b.graph);
    assert_eq!(native_a.graph.nodes[0].params["value"], 2.5);
}
