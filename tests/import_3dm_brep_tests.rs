//! Rhino-authored `.3dm` exact B-reps: planar bodies stored as degree-1 NURBS carriers and
//! curved bodies stored as `RevSurface` (an exact rational NURBS surface after decoding).
//!
//! The fixtures were written by Rhino 9 in millimetres. The planar box and sheet use
//! `Brep.CreateFromBox` and `Brep.CreateFromCornerPoints`, saved as Rhino 8-compatible archive 80
//! (and one Rhino-authored archive-70 control box). The curved fixtures are
//! `Cylinder(Circle(Plane.WorldXY, 5), 20).ToBrep(True, True)`, `Cone(Plane.WorldXY, 20, 5)`,
//! `Sphere((0,0,5), 5)` and `Torus(Plane.WorldXY, 10, 2)`, each written with `File3dm.Write(path,
//! 8)` by Rhino 9.0.26300.09401. The binaries are committed unchanged; running these tests needs
//! no Rhino runtime.
//!
//! Source hashes (SHA-256):
//! - `box_rhino8_a80.3dm` `3F44542F79A087E342B3BE4D191E087A8EC663CB26A62808C4B399FF21BF5B91`
//! - `sheet_rhino8_a80.3dm` `87490249A7A6C03D9EFC12DCFDDAF3C66520550BA9C47B5214613C84ABC7C7C1`
//! - `control_rhino_box_a70.3dm` `4BE91BA9B54877E958F6CAB4EAD4FDC630DB11170656C7605C64DE80C6E771A5`
//! - `cylinder_r5_h20_a80.3dm` `6A1C2F2C2627FA1709D9576855F9DBDD3827BFF6166ECDC0E40C9F9CA45332B8`
//! - `cone_r5_h20_a80.3dm` `A0F5535EB616D100BE6284ED603D75FA5A3376963FD726AC948904935F20422F`
//! - `sphere_r5_a80.3dm` `F1D835631386D95A024A6BD1A25358C595579BC42BF33C3626938E506328D066`
//! - `torus_major10_minor2_a80.3dm` `F3E69C8DE2EE181710807CC41273540B746F3214C86E762EE4DF020701B85CCB`

use nodes::import::parse_3dm_breps;
use nodes::kernel_bridge::BrepValue;
use solidcraft_kernel::measure;

const BOX_A80: &[u8] = include_bytes!("fixtures/rhino/box_rhino8_a80.3dm");
const SHEET_A80: &[u8] = include_bytes!("fixtures/rhino/sheet_rhino8_a80.3dm");
const CONTROL_BOX_A70: &[u8] = include_bytes!("fixtures/rhino/control_rhino_box_a70.3dm");
const CYLINDER_A80: &[u8] = include_bytes!("fixtures/rhino/cylinder_r5_h20_a80.3dm");
const CONE_A80: &[u8] = include_bytes!("fixtures/rhino/cone_r5_h20_a80.3dm");
const SPHERE_A80: &[u8] = include_bytes!("fixtures/rhino/sphere_r5_a80.3dm");
const TORUS_A80: &[u8] = include_bytes!("fixtures/rhino/torus_major10_minor2_a80.3dm");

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

/// The kernel's `measure` is a fine-tessellation estimate, not exact quadrature. The analytic
/// value is the reference; the observed worst relative error over these fixtures is the torus
/// volume at about 2.9e-3, so 5e-3 is the documented measurement tolerance. Exact topology,
/// closure and bounds are checked separately with much tighter tolerances.
fn assert_measured_close(actual: f64, expected: f64, what: &str) {
    let relative = (actual - expected).abs() / expected.abs().max(1.0);
    assert!(
        relative <= 5e-3,
        "{what}: expected {expected}, got {actual} (relative {relative:e})"
    );
}

fn assert_bbox(brep: &BrepValue, min: [f64; 3], max: [f64; 3]) {
    let measured = measure(brep.body()).expect("the imported body measures");
    let got_min = [
        measured.bbox.min.x,
        measured.bbox.min.y,
        measured.bbox.min.z,
    ];
    let got_max = [
        measured.bbox.max.x,
        measured.bbox.max.y,
        measured.bbox.max.z,
    ];
    for axis in 0..3 {
        assert!(
            (got_min[axis] - min[axis]).abs() < 1e-9,
            "bbox min axis {axis}: {got_min:?}"
        );
        assert!(
            (got_max[axis] - max[axis]).abs() < 1e-9,
            "bbox max axis {axis}: {got_max:?}"
        );
    }
}

/// A curved native B-rep keeps its exact surface; it is never replaced by its display mesh.
fn assert_native_brep(brep: &BrepValue, min_triangles: usize) {
    assert!(!brep.body().is_mesh(), "a curved body must stay a B-rep");
    assert!(brep.native_is_closed(), "the imported shell is closed");
    assert!(brep.is_closed(), "the display mesh is watertight");
    assert!(
        brep.preview().triangles.len() >= min_triangles,
        "the face is tessellated, not substituted: {} triangles",
        brep.preview().triangles.len()
    );
}

/// Rhino's cylinder: a `RevSurface` lateral face plus two planar NURBS caps. Three faces, three
/// edges (two closed circles and one seam), two vertices.
#[test]
fn rhino_archive_80_curved_cylinder_imports_as_a_closed_exact_solid() {
    let breps = parse_3dm_breps(CYLINDER_A80, &no_cancel).expect("Rhino cylinder imports");
    assert_eq!(breps.len(), 1);
    let cylinder = &breps[0];
    assert_eq!(cylinder.face_count(), 3);
    assert_eq!(cylinder.edge_count(), 3);
    assert_native_brep(cylinder, 100);

    let measured = measure(cylinder.body()).expect("the cylinder measures");
    assert_eq!(measured.vertices, 2);
    // Analytic: area 2πrh + 2πr², volume πr²h for r = 5, h = 20.
    assert_measured_close(measured.area, 785.3981633974483, "cylinder area");
    assert_measured_close(measured.volume, 1570.7963267948966, "cylinder volume");
    assert_bbox(cylinder, [-5.0, -5.0, 0.0], [5.0, 5.0, 20.0]);
}

/// Rhino's cone: a revolved lateral face with a pole at the apex, plus one planar base cap. The
/// zero-length apex trim is not an edge, so two faces, two edges and two vertices remain.
#[test]
fn rhino_archive_80_curved_cone_imports_as_a_closed_exact_solid() {
    let breps = parse_3dm_breps(CONE_A80, &no_cancel).expect("Rhino cone imports");
    assert_eq!(breps.len(), 1);
    let cone = &breps[0];
    assert_eq!(cone.face_count(), 2);
    assert_eq!(cone.edge_count(), 2);
    assert_native_brep(cone, 100);

    let measured = measure(cone.body()).expect("the cone measures");
    assert_eq!(measured.vertices, 2);
    // Analytic: base area πr² plus lateral πr√(r²+h²), volume πr²h/3 for r = 5, h = 20.
    assert_measured_close(measured.area, 402.36777589434917, "cone area");
    assert_measured_close(measured.volume, 523.5987755982903, "cone volume");
    assert_bbox(cone, [-5.0, -5.0, 0.0], [5.0, 5.0, 20.0]);
}

/// Rhino's sphere is one closed `RevSurface` face with one seam edge through both poles. The
/// kernel cannot mesh a loop that passes through a pole twice, so the importer splits that face
/// at the opposite meridian: the same exact surface, two faces and two meridian edges. Area and
/// volume are those of the sphere.
#[test]
fn rhino_archive_80_curved_sphere_imports_as_a_closed_exact_solid() {
    let breps = parse_3dm_breps(SPHERE_A80, &no_cancel).expect("Rhino sphere imports");
    assert_eq!(breps.len(), 1);
    let sphere = &breps[0];
    assert_eq!(
        sphere.face_count(),
        2,
        "one source face, split exactly at a meridian"
    );
    assert_eq!(
        sphere.edge_count(),
        2,
        "the source seam plus its rotated meridian"
    );
    assert_native_brep(sphere, 100);

    let measured = measure(sphere.body()).expect("the sphere measures");
    assert_eq!(measured.vertices, 2);
    // Analytic: area 4πr², volume 4πr³/3 for r = 5, centre (0, 0, 5).
    assert_measured_close(measured.area, 314.1592653589793, "sphere area");
    assert_measured_close(measured.volume, 523.5987755982989, "sphere volume");
    assert_bbox(sphere, [-5.0, -5.0, 0.0], [5.0, 5.0, 10.0]);
}

/// Rhino's torus is one closed `RevSurface` face bounded by two seam circles; the loop uses each
/// seam once in each direction. One face, two edges, one vertex, closed.
#[test]
fn rhino_archive_80_curved_torus_imports_as_a_closed_exact_solid() {
    let breps = parse_3dm_breps(TORUS_A80, &no_cancel).expect("Rhino torus imports");
    assert_eq!(breps.len(), 1);
    let torus = &breps[0];
    assert_eq!(torus.face_count(), 1);
    assert_eq!(torus.edge_count(), 2);
    assert_native_brep(torus, 100);

    let measured = measure(torus.body()).expect("the torus measures");
    assert_eq!(measured.vertices, 1);
    // Analytic: area 4π²Rr, volume 2π²Rr² for R = 10, r = 2.
    assert_measured_close(measured.area, 789.5683520871481, "torus area");
    assert_measured_close(measured.volume, 789.5683520871484, "torus volume");
    assert_bbox(torus, [-12.0, -12.0, -2.0], [12.0, 12.0, 2.0]);
}

/// Test framing only: keep the original Rhino-authored B-rep records byte for byte,
/// but insert synthetic archive-90 tables. This is not a Rhino-authored archive 90.
fn with_v9_planar_metadata(fixture: &[u8], version: u64, nonempty: bool) -> Vec<u8> {
    const HEADER: usize = 32;
    const CHUNK: usize = 12;
    const SHORT: u32 = 0x8000_0000;
    const CRC: u32 = 0x0000_8000;
    const INSTANCE_DEFINITIONS: u32 = 0x1000_0021;
    const OBJECTS: u32 = 0x1000_0013;
    const EOF: u32 = 0x0000_7fff;

    assert_eq!(&fixture[24..HEADER], b"      80");
    let mut at = HEADER;
    let mut insert_at = None;
    let mut eof_at = None;
    while at < fixture.len() {
        let kind = u32::from_le_bytes(fixture[at..at + 4].try_into().unwrap());
        let value = i64::from_le_bytes(fixture[at + 4..at + CHUNK].try_into().unwrap());
        let body = if kind & SHORT != 0 || value < 0 {
            0
        } else {
            usize::try_from(value).unwrap()
        };
        if matches!(kind & !CRC, INSTANCE_DEFINITIONS | OBJECTS) {
            insert_at.get_or_insert(at);
        }
        if kind == EOF {
            assert_eq!(body, 8);
            assert_eq!(at + CHUNK + body, fixture.len());
            eof_at = Some(at);
        }
        at += CHUNK + body;
    }
    let insert_at = insert_at.expect("fixture contains an object table");
    let eof_at = eof_at.expect("fixture ends in EOF");
    assert_eq!(at, fixture.len());

    let mut archive = fixture[..insert_at].to_vec();
    archive[24..HEADER].copy_from_slice(format!("{version:>8}").as_bytes());
    for kind in [0x1000_0027_u32, 0x1000_0028, 0x1000_0029] {
        let record = nonempty && kind == 0x1000_0027;
        let length = if record { 28_i64 } else { 12 };
        archive.extend_from_slice(&kind.to_le_bytes());
        archive.extend_from_slice(&length.to_le_bytes());
        if record {
            archive.extend_from_slice(&0x2000_807c_u32.to_le_bytes());
            archive.extend_from_slice(&4_i64.to_le_bytes());
            archive.extend_from_slice(&[0; 4]);
        }
        archive.extend_from_slice(&u32::MAX.to_le_bytes());
        archive.extend_from_slice(&0_i64.to_le_bytes());
    }
    archive.extend_from_slice(&fixture[insert_at..eof_at + CHUNK]);
    let size = u64::try_from(archive.len() + 8).unwrap();
    archive.extend_from_slice(&size.to_le_bytes());
    archive
}

#[test]
fn synthetic_archive_90_empty_metadata_preserves_planar_box_and_open_sheet() {
    for (bytes, faces, edges, expected_area, expected_volume) in [
        (BOX_A80, 6, 12, 2200., Some(6000.)),
        (SHEET_A80, 1, 4, 300., None),
    ] {
        let original = parse_3dm_breps(bytes, &no_cancel).expect("archive 80 source imports");
        let synthetic = with_v9_planar_metadata(bytes, 90, false);
        let result =
            parse_3dm_breps(&synthetic, &no_cancel).expect("archive 90 composition imports");
        assert_eq!(result.len(), 1);
        let body = &result[0];
        assert_eq!(body.face_count(), faces);
        assert_eq!(body.edge_count(), edges);
        assert_eq!(body.native_is_closed(), expected_volume.is_some());
        assert_eq!(body.is_closed(), expected_volume.is_some());
        assert_eq!(preview_bbox(body), preview_bbox(&original[0]));
        assert_close(preview_area(body), expected_area, "area");
        match expected_volume {
            Some(volume) => assert_close(body.volume().expect("closed volume"), volume, "volume"),
            None => assert!(body.volume().is_none(), "no volume for an open sheet"),
        }
    }
}

#[test]
fn planar_reader_rejects_archive_90_nonempty_metadata_without_returning_a_body() {
    let synthetic = with_v9_planar_metadata(BOX_A80, 90, true);
    let error = parse_3dm_breps(&synthetic, &no_cancel).expect_err("nonempty V9 table is rejected");
    assert!(error.contains("Rhino 8 互換形式"), "{error}");
    assert!(error.contains("must be empty"), "{error}");

    let wrong_version = with_v9_planar_metadata(BOX_A80, 80, false);
    let error = parse_3dm_breps(&wrong_version, &no_cancel).expect_err("V9 table in wrong archive");
    assert!(error.contains("3DM を読み込めませんでした"), "{error}");
    assert!(error.contains("not valid in archive 80"), "{error}");
}
