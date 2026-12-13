//! IGES-specific independent mixed-surface and numeric-unit qualification.
use nodes::kernel_bridge as kb;
use solidcraft_kernel::{
    ExportBody, StepHeader, iges_export_bodies, iges_import, iges_to_step, measure,
};

const MM: &str = include_str!("fixtures/iges_mixed_surface/box-mm.igs");
const INCH: &str = include_str!("fixtures/iges_mixed_surface/box-inch.igs");
const CM: &str = include_str!("fixtures/iges_mixed_surface/box-cm.igs");
const MIXED: &str = include_str!("fixtures/iges_mixed_surface/mixed-unsupported.igs");
const UNSUPPORTED: &str = include_str!("fixtures/iges_mixed_surface/unsupported-only.igs");

fn near(actual: f64, expected: f64, relative: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= relative * expected.abs().max(1.0),
        "{actual} != {expected}"
    );
}

fn assert_box(doc: &solidcraft_kernel::StepImport, scale: f64) {
    assert_eq!(doc.bodies.len(), 1, "{:?}", doc.warnings);
    let body = &doc.bodies[0];
    assert!(body.closed, "{:?}", doc.warnings);
    let m = measure(&body.body).unwrap();
    assert_eq!((m.faces, m.shells), (6, 1));
    near(m.area, 62.0 * scale.powi(2), 1e-6);
    near(m.volume, 30.0 * scale.powi(3), 1e-6);
    near(m.centroid.x, 2.0 * scale, 1e-6);
    near(m.centroid.y, 3.5 * scale, 1e-6);
    near(m.centroid.z, 5.5 * scale, 1e-6);
}

#[test]
fn numeric_units_and_independent_natural_faces_round_trip() {
    for (text, scale) in [(MM, 1.0), (INCH, 25.4), (CM, 10.0)] {
        let mut doc = kb::iges_import_document(text, &|| false).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        assert_box(&doc, scale);
        for _ in 0..2 {
            let output = iges_export_bodies(
                &[ExportBody {
                    name: "Unit box".into(),
                    body: &doc.bodies[0].body,
                    color: None,
                }],
                &StepHeader::default(),
            )
            .unwrap();
            assert!(output.lines().all(|line| line.len() == 80));
            let global: String = output
                .lines()
                .filter(|line| line.as_bytes()[72] == b'G')
                .map(|line| &line[..72])
                .collect::<String>()
                .replace(' ', "");
            assert!(global.contains(",2,2HMM,"), "{global}");
            let types: Vec<u32> = output
                .lines()
                .filter(|line| line.as_bytes()[72] == b'D')
                .step_by(2)
                .map(|line| line[..8].trim().parse().unwrap())
                .collect();
            assert!(types.contains(&186));
            assert!(types.contains(&510) && types.contains(&514));
            assert!(types.contains(&128) || types.contains(&190));
            assert!(types.contains(&126) || types.contains(&110));
            doc = kb::iges_import_document(&output, &|| false).unwrap();
            assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
            assert_box(&doc, scale);
        }
    }
}

#[test]
fn partial_import_retains_valid_solid_but_strict_entry_points_reject() {
    let clean = iges_import(MM).unwrap();
    assert!(clean.warnings.is_empty(), "{:?}", clean.warnings);
    let partial = iges_import(MIXED).unwrap();
    assert_box(&partial, 1.0);
    for expected in [
        "surface 29: not read: entity 27: offset surfaces",
        "surface 35: not read: entity 33: offset surfaces",
    ] {
        assert!(
            partial.warnings.iter().any(|w| w.contains(expected)),
            "{:?}",
            partial.warnings
        );
        let error = kb::iges_import_document(MIXED, &|| false).err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
    assert!(kb::iges_import(MIXED, &|| false).is_err());
}

#[test]
fn unsupported_surfaces_without_a_valid_body_cannot_report_success() {
    let error = iges_to_step(UNSUPPORTED).unwrap_err();
    assert!(error.contains("nothing to read"), "{error}");
    assert!(
        error.contains("surface 5: not read: entity 3: offset surfaces"),
        "{error}"
    );
    assert!(iges_import(UNSUPPORTED).is_err());
    assert!(kb::iges_import_document(UNSUPPORTED, &|| false).is_err());
}
