//! Independent IGES boundary, unit and partial-read contracts.
use nodes::kernel_bridge as kb;
use solidcraft_geom::{Loop2, Plane, Region2, Seg2, Vec2, Vec3};
use solidcraft_kernel::{
    ExportBody, StepHeader, StepImport, extrude, iges_export_bodies, iges_import, iges_to_step,
    measure,
};
use std::f64::consts::{FRAC_PI_2, PI};

const MM: &str = include_str!("fixtures/iges_mixed_boundary_units/stadium-mm.igs");
const INCH: &str = include_str!("fixtures/iges_mixed_boundary_units/stadium-inch.igs");
const BOX: &str = include_str!("fixtures/iges_mixed_boundary_units/box-inch.igs");
const MIXED: &str = include_str!("fixtures/iges_mixed_boundary_units/box-with-ruled-inch.igs");
const IN: f64 = 25.4;

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tolerance,
        "actual={actual}, expected={expected}, tolerance={tolerance}"
    );
}

fn directory_types(text: &str) -> Vec<u32> {
    assert!(text.lines().all(|l| l.is_ascii() && l.len() == 80));
    text.lines()
        .filter(|l| l.as_bytes()[72] == b'D')
        .step_by(2)
        .map(|l| l[..8].trim().parse().unwrap())
        .collect()
}

fn assert_mm_export(text: &str) {
    let globals: String = text
        .lines()
        .filter(|l| l.as_bytes()[72] == b'G')
        .map(|l| &l[..72])
        .collect();
    assert!(globals.contains(",2,2HMM,"), "{globals}");
}

fn count(text: &str, needle: &str) -> usize {
    text.lines().filter(|line| line.contains(needle)).count()
}

#[test]
fn equivalent_mm_and_inch_boundaries_keep_analytic_curves() {
    for fixture in [MM, INCH] {
        let types = directory_types(fixture);
        for (typ, n) in [(100, 1), (110, 2), (126, 2), (128, 1), (144, 1)] {
            assert_eq!(types.iter().filter(|&&t| t == typ).count(), n);
        }
        let (step, warnings) = iges_to_step(fixture).unwrap();
        assert!(
            warnings.iter().all(|w| w.contains("imported as an open body")),
            "{warnings:?}"
        );
        assert_eq!(count(&step, "ADVANCED_FACE("), 1);
        assert_eq!(count(&step, "EDGE_CURVE("), 5);
        assert_eq!(count(&step, "=LINE("), 2);
        assert_eq!(count(&step, "=CIRCLE("), 1);
        assert_eq!(count(&step, "RATIONAL_B_SPLINE_CURVE("), 2);
        assert_eq!(count(&step, "B_SPLINE_SURFACE_WITH_KNOTS("), 1);
        let circle = step.lines().find(|l| l.contains("=CIRCLE(")).unwrap();
        let radius: f64 = circle
            .rsplit_once(',')
            .unwrap()
            .1
            .trim_end_matches(");")
            .parse()
            .unwrap();
        close(radius, IN, 1e-9);
        for line in step.lines().filter(|l| l.contains("=VECTOR(")) {
            let length: f64 = line
                .rsplit_once(',')
                .unwrap()
                .1
                .trim_end_matches(");")
                .parse()
                .unwrap();
            close(length, 2.0 * IN, 1e-9);
        }
        for line in step.lines().filter(|l| l.contains("RATIONAL_B_SPLINE_CURVE(")) {
            assert!(
                line.contains("B_SPLINE_CURVE_WITH_KNOTS((3,3),(2.0,5.0),"),
                "{line}"
            );
            let (_, tail) = line.split_once("RATIONAL_B_SPLINE_CURVE((").unwrap();
            let (weights, _) = tail.split_once("))").unwrap();
            let weights: Vec<f64> = weights.split(',').map(|v| v.parse().unwrap()).collect();
            assert_eq!(weights.len(), 3);
            for (actual, expected) in
                weights
                    .into_iter()
                    .zip([1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0])
            {
                close(actual, expected, 1e-12);
            }
        }
        // The native kernel may retain open sheets, unlike the strict NODES body API.
        let imported = iges_import(fixture).unwrap();
        assert_eq!(imported.bodies.len(), 1, "{:?}", imported.warnings);
        assert!(!imported.bodies[0].closed);
        let m = measure(&imported.bodies[0].body).unwrap();
        assert_eq!(m.faces, 1);
        close(m.area, (4.0 + PI) * IN * IN, 5.0);
        let edges = imported.bodies[0].body.edges(0.001).unwrap();
        let perimeter: f64 = edges.iter().map(|edge| edge.length).sum();
        close(perimeter, (4.0 + 2.0 * PI) * IN, 0.1);
    }
}

fn check_box(import: &StepImport) {
    assert_eq!(import.bodies.len(), 1, "{:?}", import.warnings);
    let item = &import.bodies[0];
    assert!(item.closed);
    let m = measure(&item.body).unwrap();
    assert_eq!(m.faces, 6);
    assert_eq!(m.shells, 1);
    close(m.volume, 24.0 * IN.powi(3), 0.01);
    close(m.area, 52.0 * IN.powi(2), 0.01);
    assert!(m.bbox.min.dist(Vec3::new(5.0, -7.0, 11.0) * IN) < 1e-6);
    assert!(m.bbox.max.dist(Vec3::new(7.0, -4.0, 15.0) * IN) < 1e-6);
}

#[test]
fn authored_trimmed_planes_sew_and_export_in_mm() {
    let mut imported = kb::iges_import_document(BOX, &|| false).unwrap();
    for cycle in 0..=2 {
        assert!(
            imported.warnings.is_empty(),
            "cycle {cycle}: {:?}",
            imported.warnings
        );
        check_box(&imported);
        if cycle == 2 {
            break;
        }
        let text = iges_export_bodies(
            &[ExportBody {
                name: "Independent inch box".into(),
                body: &imported.bodies[0].body,
                color: None,
            }],
            &StepHeader::default(),
        )
        .unwrap();
        assert_mm_export(&text);
        let types = directory_types(&text);
        for typ in [110, 186, 190, 502, 504, 508, 510, 514] {
            assert!(types.contains(&typ), "missing output entity {typ}");
        }
        imported = kb::iges_import_document(&text, &|| false).unwrap();
    }
}

#[test]
fn unsupported_ruled_trim_is_not_a_complete_import() {
    let control = iges_import(BOX).unwrap();
    assert!(control.warnings.is_empty(), "{:?}", control.warnings);
    check_box(&control);
    let (_, warnings) = iges_to_step(MIXED).unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("ruled surfaces are not read")),
        "{warnings:?}"
    );
    let partial = iges_import(MIXED).unwrap();
    check_box(&partial);
    assert!(
        partial
            .warnings
            .iter()
            .any(|w| w.contains("ruled surfaces are not read")),
        "{:?}",
        partial.warnings
    );
    let error = kb::iges_import_document(MIXED, &|| false).err().unwrap();
    assert!(error.contains("ruled surfaces are not read"), "{error}");
    assert!(kb::iges_import(MIXED, &|| false).is_err());
}

#[test]
fn mixed_profile_solid_exports_lines_arcs_and_spline() {
    let p = Vec2::new;
    let region = Region2 {
        outer: Loop2 {
            segs: vec![
                Seg2::Line {
                    a: p(0.0, -10.0),
                    b: p(20.0, -10.0),
                },
                Seg2::Arc {
                    center: p(20.0, 0.0),
                    radius: 10.0,
                    start: -FRAC_PI_2,
                    sweep: PI,
                },
                Seg2::Line {
                    a: p(20.0, 10.0),
                    b: p(0.0, 10.0),
                },
                Seg2::Cubic {
                    p0: p(0.0, 10.0),
                    p1: p(-20.0, 10.0),
                    p2: p(-20.0, -10.0),
                    p3: p(0.0, -10.0),
                },
            ],
        },
        holes: vec![],
    };
    // Rectangle 400, right semicircle 50*pi, left cubic integral 240 mm^2.
    let expected = (640.0 + 50.0 * PI) * 30.0;
    let bodies = extrude(&Plane::XY, &[region], 0.0, 30.0).unwrap();
    assert_eq!(bodies.len(), 1);
    close(
        measure(&bodies[0]).unwrap().volume,
        expected,
        expected * 1e-3,
    );
    let text = iges_export_bodies(
        &[ExportBody {
            name: "Mixed boundary".into(),
            body: &bodies[0],
            color: None,
        }],
        &StepHeader::default(),
    )
    .unwrap();
    assert_mm_export(&text);
    let types = directory_types(&text);
    for typ in [100, 110, 126, 186] {
        assert!(types.contains(&typ), "missing output entity {typ}");
    }
    let imported = iges_import(&text).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert_eq!(imported.bodies.len(), 1);
    assert!(imported.bodies[0].closed);
    close(
        measure(&imported.bodies[0].body).unwrap().volume,
        expected,
        expected * 1e-3,
    );
}
