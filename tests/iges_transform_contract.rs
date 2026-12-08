//! Independent authored IGES fixtures. A strict failure is evidence of a
//! placement/data-loss defect, not an expected-pass compatibility result.
use solidcraft_kernel::iges_to_step;

const NESTED: &str = include_str!("fixtures/iges_transform_contract/nested-inch-rational.igs");
const WRONG: &str = include_str!("fixtures/iges_transform_contract/wrong-transform-type.igs");
const CYCLE: &str = include_str!("fixtures/iges_transform_contract/cyclic-transform.igs");
const CURVE: &str = include_str!("fixtures/iges_transform_contract/standalone-curve.igs");
const MIXED: &str = include_str!("fixtures/iges_transform_contract/mixed-sheet-curve.igs");

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
}

// Read only the four control points referenced by the emitted rational surface,
// not the additional points written for topology or trimming.
fn surface_points(step: &str) -> Vec<[f64; 3]> {
    let surface = step.lines().find(|l| l.contains("RATIONAL_B_SPLINE_SURFACE(")).unwrap();
    assert!(surface.contains("RATIONAL_B_SPLINE_SURFACE(((1.0,3.0),(2.0,4.0)))"), "{surface}");
    assert!(
        surface.contains("B_SPLINE_SURFACE_WITH_KNOTS((2,2),(2,2),(2.0,5.0),(-3.0,1.0),"),
        "{surface}"
    );
    let (_, tail) = surface.split_once("B_SPLINE_SURFACE(1,1,").unwrap();
    let (refs, _) = tail.split_once(",.UNSPECIFIED.").unwrap();
    refs.split([',', '(', ')'])
        .filter(|s| s.starts_with('#'))
        .map(|reference| {
            let prefix = format!("{reference}=CARTESIAN_POINT('',(");
            let coords = step.lines().find_map(|l| l.strip_prefix(prefix.as_str())).unwrap().trim_end_matches("));");
            let values: Vec<f64> = coords.split(',').map(|s| s.parse().unwrap()).collect();
            values.try_into().unwrap()
        })
        .collect()
}

#[test]
fn nested_type124_inch_transform_preserves_rational_surface_carrier() {
    let (step, warnings) = iges_to_step(NESTED).unwrap();
    // A single sheet is open by design; only that explicit diagnostic is allowed.
    assert!(warnings.iter().all(|w| w.contains("imported as an open body")), "{warnings:?}");
    let points = surface_points(&step);
    // Parent translation (1,2,3), child Rz(90 deg) + (10,20,0).
    // Physical output is mm; UV parameters and weights are dimensionless.
    let expected = [[11., 22., 3.], [8., 22., 3.], [11., 24., 3.], [8., 24., 3.]];
    assert_eq!(points.len(), expected.len());
    for (actual, expected) in points.iter().zip(expected) {
        for (a, e) in actual.iter().zip(expected) {
            close(*a, e * 25.4);
        }
    }
    // Midpoint of rational bilinear surface, from independent homogeneous
    // interpolation of the four referenced control points.
    let weights = [1., 3., 2., 4.];
    for (axis, expected) in [8.9, 23.2, 3.].into_iter().enumerate() {
        let actual = points.iter().zip(weights).map(|(p, w)| p[axis] * w).sum::<f64>() / 10.;
        close(actual, expected * 25.4);
    }
}

fn require_diagnostic(fixture: &str, terms: &[&str]) {
    let diagnostics = match iges_to_step(fixture) {
        Err(message) => message,
        Ok((_, warnings)) => warnings.join("\n"),
    };
    let lower = diagnostics.to_ascii_lowercase();
    assert!(
        terms.iter().any(|term| lower.contains(*term)),
        "IGES must explicitly diagnose this unsupported/invalid input; diagnostics={diagnostics:?}"
    );
}

#[test]
fn wrong_type_transform_cannot_be_silently_replaced_with_identity() {
    require_diagnostic(WRONG, &["transform", "type 124", "matrix"]);
}

#[test]
fn cyclic_transform_cannot_be_silently_truncated() {
    require_diagnostic(CYCLE, &["transform", "cycle", "cyclic", "depth", "matrix", "circular"]);
}

#[test]
fn standalone_rational_curve_is_explicitly_unsupported() {
    require_diagnostic(CURVE, &["curve", "nothing to read", "no solids"]);
}

#[test]
fn mixed_rational_curve_cannot_be_silently_discarded() {
    // Until stand-alone wire geometry is implemented, reject or identify
    // the discarded independent Type 126 in the result diagnostics.
    require_diagnostic(MIXED, &["curve", "126", "wire"]);
}
