use nodes::export_3dm::{encode_scene, write_scene};
use nodes::import::parse_3dm_brep_scene;
use nodes::kernel_bridge::BrepValue;
use nodes::kernel_ops::{exact_area, trim_by_curve};
use nodes::model::Curve;
use solidcraft_geom::{Loop2, Plane, Region2, Vec2};
use std::path::PathBuf;
use std::sync::Arc;

fn sheet() -> BrepValue {
    let region = Region2 {
        outer: Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec2::new(100.0, 100.0),
            Vec2::new(0.0, 100.0),
        ]),
        holes: Vec::new(),
    };
    let body = solidcraft_kernel::patch_region(&Plane::XY, &region).expect("planar sheet");
    BrepValue::new(body, &|| false).expect("B-rep")
}

#[test]
fn straight_curve_trim_retains_open_sheet_through_3dm_export_and_import() {
    let cut = Curve {
        points: vec![[40.0, -10.0, 0.0], [40.0, 110.0, 0.0]],
        closed: false,
        geometry: None,
    };
    let trimmed = trim_by_curve(&sheet(), &cut, [0.0; 3], &[[60.0, 50.0, 0.0]], &|| false)
        .expect("trim right side of the 100 mm square");
    let (bytes, summary) = encode_scene(&[], &[Arc::new(trimmed)]).expect("write planar 3DM");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.meshes_written, 0);
    assert!(summary.warnings.is_empty());

    let reimported = parse_3dm_brep_scene(&bytes, &|| false).expect("read back the exact sheet");
    assert!(reimported.warnings.is_empty());
    let [body] = reimported.breps.as_slice() else {
        panic!("expected one reimported B-rep");
    };
    let area = exact_area(body, &|| false).expect("reimported area");
    assert!((area - 6_000.0).abs() < 1.0e-6, "area: {area}");
    assert_eq!(body.face_count(), 1);
    assert!(!body.is_closed());
    assert!(!body.native_is_closed());
    assert!(body.volume().is_none());
}

#[test]
fn fitted_closed_loop_trim_is_not_meshed_or_written_over_an_existing_3dm() {
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nonce = format!(
        "{nonce}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let name = format!("nodes-trim-3dm-{}-{nonce}", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::create_dir(&path).expect("test directory");
    let root = Scratch(path);
    let file = root.0.join("sheet.3dm");
    write_scene(&file, &[], &[Arc::new(sheet())]).expect("existing valid planar 3DM");
    let original = std::fs::read(&file).unwrap();

    let cut = Curve {
        points: vec![
            [30.0, 30.0, 10.0],
            [70.0, 30.0, 10.0],
            [70.0, 70.0, 10.0],
            [30.0, 70.0, 10.0],
        ],
        closed: true,
        geometry: None,
    };
    let fitted = trim_by_curve(&sheet(), &cut, [0.0; 3], &[[50.0, 50.0, 0.0]], &|| false)
        .expect("trim inside the fitted closed loop");
    assert!(!fitted.is_closed());
    let error = write_scene(&file, &[], &[Arc::new(fitted)])
        .expect_err("refuse the fitted edge, not a planar straight-edge body");
    assert!(error.contains("メッシュには変換しません"), "{error}");
    assert_eq!(std::fs::read(&file).unwrap(), original);
    assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), 1);
}
