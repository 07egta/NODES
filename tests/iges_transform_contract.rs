//! Independent authored IGES fixtures. A strict failure is evidence of a
//! placement/data-loss defect, not an expected-pass compatibility result.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    ExportBody, StepHeader, cylinder, iges_export_bodies, iges_import, iges_to_step, measure,
};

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
    let surface = step
        .lines()
        .find(|l| l.contains("RATIONAL_B_SPLINE_SURFACE("))
        .unwrap();
    assert!(
        surface.contains("RATIONAL_B_SPLINE_SURFACE(((1.0,3.0),(2.0,4.0)))"),
        "{surface}"
    );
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
            let coords = step
                .lines()
                .find_map(|l| l.strip_prefix(prefix.as_str()))
                .unwrap()
                .trim_end_matches("));");
            let values: Vec<f64> = coords.split(',').map(|s| s.parse().unwrap()).collect();
            values.try_into().unwrap()
        })
        .collect()
}

#[test]
fn nested_type124_inch_transform_preserves_rational_surface_carrier() {
    let (step, warnings) = iges_to_step(NESTED).unwrap();
    // A single sheet is open by design; only that explicit diagnostic is allowed.
    assert!(
        warnings
            .iter()
            .all(|w| w.contains("imported as an open body")),
        "{warnings:?}"
    );
    assert!(step.contains("SHELL_BASED_SURFACE_MODEL("));
    assert!(step.contains("RATIONAL_B_SPLINE_CURVE("));
    assert!(step.contains("EDGE_LOOP("));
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
        let actual = points
            .iter()
            .zip(weights)
            .map(|(p, w)| p[axis] * w)
            .sum::<f64>()
            / 10.;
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
    require_diagnostic(
        CYCLE,
        &[
            "transform",
            "cycle",
            "cyclic",
            "depth",
            "matrix",
            "circular",
        ],
    );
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

#[test]
fn tilted_cylinder_export_contains_analytic_topology_and_preserves_mm_geometry() {
    // Unit axis from a 3-4-5 triangle. Independent analytic cylinder oracle.
    let body = cylinder(Vec3::new(7., -11., 13.), Vec3::new(0., 0.6, 0.8), 2.5, 10.).unwrap();
    let exported = iges_export_bodies(
        &[ExportBody {
            name: "Tilted cylinder".into(),
            body: &body,
            color: None,
        }],
        &StepHeader::default(),
    )
    .unwrap();
    assert!(exported.lines().all(|l| l.is_ascii() && l.len() == 80));
    let dir: Vec<_> = exported
        .lines()
        .filter(|l| l.as_bytes()[72] == b'D')
        .collect();
    let entries: Vec<_> = dir[..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let line = pair[0];
            let typ: usize = line[..8].trim().parse().unwrap();
            let de: usize = line[73..80].trim().parse().unwrap();
            let xf: usize = line[48..56].trim().parse().unwrap();
            (typ, de, xf)
        })
        .collect();
    for typ in [100, 124, 186, 192, 502, 504, 508, 510, 514] {
        assert!(entries.iter().any(|e| e.0 == typ), "missing type {typ}");
    }
    for &(_, _, xf) in entries.iter().filter(|e| e.0 == 100) {
        assert!(entries.iter().any(|e| e.0 == 124 && e.1 == xf));
    }
    let imported = iges_import(&exported).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert_eq!(imported.bodies.len(), 1);
    assert!(imported.bodies[0].closed);
    let m = measure(&imported.bodies[0].body).unwrap();
    let expected_volume = std::f64::consts::PI * 2.5_f64.powi(2) * 10.;
    assert!((m.volume - expected_volume).abs() / expected_volume < 1e-3);
    // Radius projected on world x/y/z: 2.5, 2, 1.5 mm.
    assert!(m.bbox.min.dist(Vec3::new(4.5, -13., 11.5)) < 0.1);
    assert!(m.bbox.max.dist(Vec3::new(9.5, -3., 22.5)) < 0.1);
}
