//! Foreign AP214 curved geometry: independent analytic oracles and strict NODES exchange.
use nodes::kernel_bridge as kb;
use solidcraft_kernel::measure;
use std::f64::consts::PI;
use std::path::PathBuf;

const HEMISPHERE: &str = include_str!("fixtures/step/foreign_analytic_audit/hemisphere.step");
const SHEET: &str = include_str!("fixtures/step/foreign_analytic_audit/cylindrical_sheet.step");

fn near(label: &str, actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{label}: got {actual}, expected {expected}, tolerance {tolerance}"
    );
}

fn check(text: &str, closed: bool, stage: &str) -> kb::BrepValue {
    let bodies = kb::step_import(text, &|| false).unwrap_or_else(|e| panic!("{stage}: {e}"));
    let [body] = bodies.as_slice() else {
        panic!("{stage}: expected exactly one body");
    };
    assert!(!body.body().is_mesh(), "{stage}: mesh fallback");
    assert_eq!(body.native_is_closed(), closed, "{stage}: native closure");
    assert_eq!(body.body().shell_count(), 1, "{stage}: shell count");
    assert_eq!(body.body().unmeshed_faces(), 0, "{stage}: missing faces");
    let m = measure(body.body()).unwrap();
    let (area, bounds) = if closed {
        (108.0 * PI, [-19.0, 1.0, 4.0, -7.0, 13.0, 10.0])
    } else {
        (14.0 * PI, [-8.0, 5.0, 2.0, -4.0, 9.0, 9.0])
    };
    // Curved measurement uses tessellation: dimension tolerance 0.02 mm,
    // relative area/volume tolerance 0.2%. Each cycle uses the original oracle.
    near("surface area", m.area, area, area * 0.002);
    for (actual, expected) in [
        m.bbox.min.x,
        m.bbox.min.y,
        m.bbox.min.z,
        m.bbox.max.x,
        m.bbox.max.y,
        m.bbox.max.z,
    ]
    .into_iter()
    .zip(bounds)
    {
        near("bounding box", actual, expected, 0.02);
    }
    if closed {
        near("volume", m.volume, 144.0 * PI, 144.0 * PI * 0.002);
        near("centroid x", m.centroid.x, -13.0, 0.02);
        near("centroid y", m.centroid.y, 7.0, 0.02);
        near("centroid z", m.centroid.z, 6.25, 0.02);
        assert!(body.volume().is_some(), "{stage}: missing solid volume");
    } else {
        assert!(body.volume().is_none(), "{stage}: sheet acquired volume");
    }

    // Samples from the actual preview, not just the boundary box. Exclude
    // the hemisphere's planar cap from the sphere equation.
    let mut probes = 0;
    for &[x, y, z] in &body.preview().vertices {
        if closed {
            if z > 4.02 {
                let radius = ((x + 13.0).powi(2) + (y - 7.0).powi(2) + (z - 4.0).powi(2)).sqrt();
                near("sphere radius", radius, 6.0, 0.02);
                probes += 1;
            }
        } else {
            let radius = ((x + 8.0).powi(2) + (y - 5.0).powi(2)).sqrt();
            near("cylinder radius", radius, 4.0, 0.02);
            probes += 1;
        }
    }
    assert!(probes > 0, "{stage}: no curved-surface probes");
    println!(
        "{stage}: area={}, volume={}, bounds={:?}, probes={probes}",
        m.area, m.volume, m.bbox
    );
    body.clone()
}

fn round_trip(source: &str, closed: bool, name: &str) {
    let mut body = check(source, closed, "foreign AP214 import");
    let mut exported = String::new();
    for cycle in 1..=2 {
        exported = kb::step_export(&[&body], &|| false).unwrap();
        assert!(exported.contains("ADVANCED_FACE("));
        assert!(!exported.contains("FACETED_BREP("));
        assert!(!exported.contains("TRIANGULATED_FACE"));
        if closed {
            assert!(exported.contains("MANIFOLD_SOLID_BREP("));
            assert!(exported.contains("CLOSED_SHELL("));
        } else {
            assert!(exported.contains("SHELL_BASED_SURFACE_MODEL("));
            assert!(exported.contains("OPEN_SHELL("));
            assert!(!exported.contains("MANIFOLD_SOLID_BREP("));
        }
        body = check(&exported, closed, &format!("NODES cycle {cycle}"));
    }
    // Opt-in evidence output only; the ordinary fixture never writes to disk.
    if let Some(dir) = std::env::var_os("NODES_STEP_ANALYTIC_OUTPUT_DIR") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), exported).unwrap();
    }
    // When requested, a missing external return file is an error, not a skip.
    if let Some(dir) = std::env::var_os("NODES_STEP_ANALYTIC_RETURN_DIR") {
        let returned = std::fs::read_to_string(PathBuf::from(dir).join(name)).unwrap();
        check(&returned, closed, "external CAD return to NODES");
    }
}

#[test]
fn foreign_hemisphere_retains_solid_and_spherical_geometry() {
    round_trip(HEMISPHERE, true, "hemisphere.step");
}

#[test]
fn foreign_quarter_cylinder_retains_open_sheet_and_radius() {
    round_trip(SHEET, false, "cylindrical_sheet.step");
}
