//! Mixed IGES surface carriers and geometrically coincident seam contracts.
use nodes::kernel_bridge as kb;
use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    ExportBody, StepHeader, StepImport, iges_export_bodies, iges_import, iges_to_step, measure,
};

const SYMMETRIC: &str = include_str!("fixtures/iges_mixed_boundary_units/symmetric-inch.igs");
const ASYMMETRIC: &str = include_str!("fixtures/iges_mixed_boundary_units/asymmetric-inch.igs");
const OFFSET: &str = include_str!("fixtures/iges_mixed_boundary_units/offset-trim-inch.igs");
const IN: f64 = 25.4;

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tolerance,
        "actual={actual}, expected={expected}, tolerance={tolerance}"
    );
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

fn count(text: &str, needle: &str) -> usize {
    text.lines().filter(|line| line.contains(needle)).count()
}

#[test]
fn mixed_plane_carriers_and_line_spline_seam_roundtrip() {
    let (step, warnings) = iges_to_step(SYMMETRIC).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(count(&step, "ADVANCED_FACE("), 6);
    assert_eq!(count(&step, "EDGE_CURVE("), 12);
    assert_eq!(count(&step, "=PLANE("), 5);
    assert_eq!(count(&step, "B_SPLINE_SURFACE_WITH_KNOTS("), 1);
    assert_eq!(count(&step, "RATIONAL_B_SPLINE_CURVE("), 1);
    let mut imported = kb::iges_import_document(SYMMETRIC, &|| false).unwrap();
    check_box(&imported);
    for _ in 0..2 {
        let text = iges_export_bodies(
            &[ExportBody {
                name: "Mixed carrier box".into(),
                body: &imported.bodies[0].body,
                color: None,
            }],
            &StepHeader::default(),
        )
        .unwrap();
        assert!(text.lines().all(|line| line.is_ascii() && line.len() == 80));
        let globals: String = text
            .lines()
            .filter(|line| line.as_bytes()[72] == b'G')
            .map(|line| &line[..72])
            .collect();
        assert!(globals.contains(",2,2HMM,"), "{globals}");
        imported = kb::iges_import_document(&text, &|| false).unwrap();
        check_box(&imported);
    }
}

#[test]
fn asymmetric_curve_parameterization_cannot_succeed_with_a_damaged_box() {
    // Same straight locus as SYMMETRIC, different parameter speed. A legitimate
    // future sewing improvement may accept the closed solid; incomplete success
    // is not allowed. The strict qualification below separately demands closure.
    let (step, warnings) = iges_to_step(ASYMMETRIC).unwrap();
    if warnings.is_empty() {
        assert_eq!(count(&step, "EDGE_CURVE("), 12);
        check_box(&kb::iges_import_document(ASYMMETRIC, &|| false).unwrap());
    } else {
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("open body")),
            "{warnings:?}"
        );
        assert!(kb::iges_import_document(ASYMMETRIC, &|| false).is_err());
        assert!(kb::iges_import(ASYMMETRIC, &|| false).is_err());
        println!("Unsupported coincident-seam reparameterization: {warnings:?}");
    }
}

#[test]
#[ignore = "qualification: shared-edge matching is currently parameter-midpoint based"]
fn asymmetric_parameterization_must_preserve_closed_geometry() {
    check_box(&kb::iges_import_document(ASYMMETRIC, &|| false).unwrap());
}

#[test]
fn unsupported_offset_trim_retains_box_only_in_permissive_reader() {
    let (step, warnings) = iges_to_step(OFFSET).unwrap();
    assert_eq!(count(&step, "ADVANCED_FACE("), 6);
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("offset curves are not read")),
        "{warnings:?}"
    );
    let partial = iges_import(OFFSET).unwrap();
    check_box(&partial);
    assert!(
        partial
            .warnings
            .iter()
            .any(|warning| warning.contains("offset curves are not read")),
        "{:?}",
        partial.warnings
    );
    let error = kb::iges_import_document(OFFSET, &|| false).err().unwrap();
    assert!(error.contains("offset curves are not read"), "{error}");
    assert!(kb::iges_import(OFFSET, &|| false).is_err());
}
