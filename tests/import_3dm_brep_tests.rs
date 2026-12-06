//! Rhino-authored `.3dm` planar B-reps stored as degree-1 NURBS carriers.
//!
//! The fixtures were written by Rhino 9 in millimetres with `Brep.CreateFromBox` and
//! `Brep.CreateFromCornerPoints`, then saved as Rhino 8-compatible archive 80 (and one
//! Rhino-authored archive 70 control box). Rhino stores every planar face as a degree-1
//! `NurbsSurface`, so these are the native carriers the reader must recognize. The binaries are
//! committed unchanged; running these tests needs no Rhino runtime.
//!
//! Source hashes (SHA-256):
//! - `box_rhino8_a80.3dm` `3F44542F79A087E342B3BE4D191E087A8EC663CB26A62808C4B399FF21BF5B91`
//! - `sheet_rhino8_a80.3dm` `87490249A7A6C03D9EFC12DCFDDAF3C66520550BA9C47B5214613C84ABC7C7C1`
//! - `control_rhino_box_a70.3dm` `4BE91BA9B54877E958F6CAB4EAD4FDC630DB11170656C7605C64DE80C6E771A5`

use nodes::import::parse_3dm_breps;
use nodes::kernel_bridge::BrepValue;

const BOX_A80: &[u8] = include_bytes!("fixtures/rhino/box_rhino8_a80.3dm");
const SHEET_A80: &[u8] = include_bytes!("fixtures/rhino/sheet_rhino8_a80.3dm");
const CONTROL_BOX_A70: &[u8] = include_bytes!("fixtures/rhino/control_rhino_box_a70.3dm");

fn no_cancel() -> bool {
    false
}

fn preview_area(brep: &BrepValue) -> f64 {
    let mesh = brep.preview();
    let mut total = 0.0;
    for triangle in &mesh.triangles {
        let [a, b, c] = triangle.map(|index| mesh.vertices[index as usize]);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cross = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        total += 0.5 * (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
    }
    total
}

fn preview_bbox(brep: &BrepValue) -> ([f64; 3], [f64; 3]) {
    let mesh = brep.preview();
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for point in &mesh.vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    (min, max)
}

fn assert_close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() < 1e-6,
        "{what}: expected {expected}, got {actual}"
    );
}

/// A native Rhino box: 6 planar faces, 12 straight edges, 2200 mm² area, 6000 mm³ volume.
#[test]
fn rhino_archive_80_box_imports_as_a_closed_planar_solid() {
    let breps = parse_3dm_breps(BOX_A80, &no_cancel).expect("Rhino box imports");
    assert_eq!(breps.len(), 1);
    let box_ = &breps[0];
    assert_eq!(box_.face_count(), 6);
    assert_eq!(box_.edge_count(), 12);
    assert!(box_.is_closed());

    assert_close(box_.volume().expect("closed volume"), 6000.0, "volume");
    assert_close(preview_area(box_), 2200.0, "area");
    let (min, max) = preview_bbox(box_);
    for (axis, expected) in [(0, 10.0), (1, 20.0), (2, 30.0)] {
        assert_close(min[axis], 0.0, "bbox min");
        assert_close(max[axis], expected, "bbox max");
    }
}

/// A native Rhino planar sheet stays an open sheet: 1 face, 4 edges, 300 mm², no volume.
#[test]
fn rhino_archive_80_sheet_imports_as_an_open_planar_sheet() {
    let breps = parse_3dm_breps(SHEET_A80, &no_cancel).expect("Rhino sheet imports");
    assert_eq!(breps.len(), 1);
    let sheet = &breps[0];
    assert_eq!(sheet.face_count(), 1);
    assert_eq!(sheet.edge_count(), 4);
    assert!(!sheet.is_closed());
    assert!(sheet.volume().is_none());

    assert_close(preview_area(sheet), 300.0, "sheet area");
    let (min, max) = preview_bbox(sheet);
    assert_close(min[2], 0.0, "sheet z minimum");
    assert_close(max[2], 0.0, "sheet z maximum");
    assert_close(max[0], 20.0, "sheet width");
    assert_close(max[1], 15.0, "sheet height");
}

/// The Rhino-authored archive-70 control box has the same planar NURBS carriers and metrics.
#[test]
fn rhino_archive_70_control_box_imports_as_a_closed_planar_solid() {
    let breps = parse_3dm_breps(CONTROL_BOX_A70, &no_cancel).expect("control box imports");
    assert_eq!(breps.len(), 1);
    let box_ = &breps[0];
    assert_eq!(box_.face_count(), 6);
    assert_eq!(box_.edge_count(), 12);
    assert!(box_.is_closed());

    assert_close(box_.volume().expect("closed volume"), 6000.0, "volume");
    assert_close(preview_area(box_), 2200.0, "area");
}

/// Cancellation is still honoured before any body is built.
#[test]
fn a_cancelled_rhino_brep_read_stops() {
    let error = parse_3dm_breps(BOX_A80, &|| true).expect_err("cancellation stops the read");
    assert_eq!(error, "計算を停止しました。");
}
