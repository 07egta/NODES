use nodes::kernel_bridge as kb;
use solidcraft_kernel::{measure, step_export};
use std::f64::consts::PI;
use std::path::PathBuf;

const SOLID: &str = include_str!("fixtures/step/foreign-quarter-frustum-cm.step");
const SHEET: &str = include_str!("fixtures/step/foreign-quarter-cone-sheet-cm.step");

fn near(label: &str, actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{label}: got {actual}, expected {expected}, tolerance {tolerance}"
    );
}

fn check(text: &str, closed: bool, stage: &str) -> String {
    let doc = kb::step_import_document(text, &|| false)
        .unwrap_or_else(|error| panic!("{stage}: {error}"));
    assert!(doc.warnings.is_empty(), "{stage}: {:?}", doc.warnings);
    assert_eq!(doc.bodies.len(), 1, "{stage}");
    let imported = &doc.bodies[0];
    let body = &imported.body;
    assert!(!body.is_mesh(), "{stage}: mesh fallback");
    assert_eq!(imported.closed, closed, "{stage}");
    let (faces, edges, vertices) = if closed { (5, 9, 6) } else { (1, 4, 4) };
    assert_eq!(imported.file_faces, faces, "{stage}: file faces");
    assert_eq!(
        (
            body.shell_count(),
            body.face_count(),
            body.edge_count(),
            body.vertex_count()
        ),
        (1, faces, edges, vertices),
        "{stage}: native topology"
    );
    assert_eq!(vertices + faces - edges, if closed { 2 } else { 1 });
    let value = kb::BrepValue::new(body.clone(), &|| false).unwrap();
    assert_eq!(value.native_is_closed(), closed, "{stage}");
    if !closed {
        assert!(value.volume().is_none(), "{stage}: open sheet has volume");
    }

    // The native measure uses tessellation for general curved surfaces.
    // Do not apply planar/exact-volume tolerances to this curved shape.
    let m = measure(body).unwrap();
    let side = 3.0 * PI * 10.0_f64.sqrt();
    let area = if closed { side + 5.0 * PI + 36.0 } else { side };
    println!(
        "{stage}: raw F/E/V={faces}/{edges}/{vertices}; area={}, volume={}, bbox={:?}",
        m.area, m.volume, m.bbox
    );
    near("area (mm^2)", m.area, area, area * 0.002);
    if closed {
        let volume = 14.0 * PI;
        near("volume (mm^3)", m.volume, volume, volume * 0.002);
    }
    for (label, actual, expected) in [
        ("xmin", m.bbox.min.x, 11.0),
        ("ymin", m.bbox.min.y, -7.0),
        ("zmin", m.bbox.min.z, 3.0),
        ("xmax", m.bbox.max.x, 15.0),
        ("ymax", m.bbox.max.y, -1.0),
        ("zmax", m.bbox.max.z, 7.0),
    ] {
        near(label, actual, expected, 0.002);
    }
    let exported = step_export(&[body], "NODES").unwrap();
    assert!(
        exported.contains("CONICAL_SURFACE(")
            || exported.contains("SURFACE_OF_REVOLUTION("),
        "{stage}: missing analytic conical support"
    );
    assert!(exported.contains("SI_UNIT(.MILLI.,.METRE.)"), "{stage}");
    if closed {
        assert!(exported.contains("MANIFOLD_SOLID_BREP("), "{stage}");
        assert!(exported.contains("CLOSED_SHELL("), "{stage}");
    } else {
        assert!(exported.contains("OPEN_SHELL("), "{stage}");
        assert!(exported.contains("SHELL_BASED_SURFACE_MODEL("), "{stage}");
        assert!(!exported.contains("MANIFOLD_SOLID_BREP("), "{stage}");
    }
    exported
}

fn roundtrip(source: &str, closed: bool, filename: &str) {
    let exported = check(source, closed, "external AP214 import");
    // Opt-in output for an independent OCCT reader; never writes by default.
    if let Some(directory) = std::env::var_os("NODES_STEP_CONE_EXCHANGE_OUTPUT_DIR") {
        let directory = PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join(filename), &exported).unwrap();
    }
    let _ = check(&exported, closed, "NODES AP242 reimport");
}

#[test]
fn external_cm_conical_sector_stays_a_closed_solid() {
    roundtrip(SOLID, true, "nodes-quarter-frustum.step");
}

#[test]
fn external_cm_conical_sector_stays_an_open_sheet() {
    roundtrip(SHEET, false, "nodes-quarter-cone-sheet.step");
}
