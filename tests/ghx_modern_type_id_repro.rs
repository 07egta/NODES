//! Strict desired contract for a known GHX codec gap; not a passing parity test.
use nodes::ghx;

const INPUT: &[u8] =
    include_bytes!("fixtures/gh-binary-modern-interop/codec-repros/unknown-input-type.ghx");

#[test]
#[ignore = "main checks type-ID count, not identity, for single-source modern Addition"]
fn unknown_modern_parameter_type_must_not_be_silently_coerced() {
    let report = ghx::inspect(INPUT).unwrap();
    assert_eq!(report.source_xml.as_bytes(), INPUT);
    assert_eq!(report.summary.resolved_connections, 2);
    assert!(
        ghx::convert(INPUT).is_err(),
        "unreviewed input parameter type was silently treated as the known numeric type"
    );
}
