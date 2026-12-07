//! Standalone mesh 3DM round-trip admission and atomic-loss regressions (#261).
use nodes::export_3dm::{encode_meshes, write_meshes, write_scene};
use nodes::import::parse_3dm;
use nodes::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn triangle() -> Mesh {
    Mesh {
        vertices: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 3.0, 0.0]],
        triangles: vec![[0, 1, 2]],
    }
}

#[test]
fn translated_fractional_mesh_preserves_double_precision_and_winding() {
    // These coordinates are deliberately not representable in f32.
    let x = 999_999_000.125;
    let mesh = Mesh {
        vertices: vec![
            [x, -x, 0.125],
            [x + 0.25, -x, 0.125],
            [x, -x + 0.5, 0.125],
            [x + 0.25, -x + 0.5, 0.125],
        ],
        triangles: vec![[0, 1, 2], [1, 3, 2]],
    };
    let (bytes, warnings) = encode_meshes(std::slice::from_ref(&mesh)).expect("valid mesh");
    assert!(warnings.is_empty(), "{warnings:?}");
    let imported = parse_3dm(&bytes, &|| false).expect("round trip");
    assert_eq!(imported.vertices, mesh.vertices);
    assert_eq!(imported.triangles, mesh.triangles);
}

#[test]
fn tiny_but_valid_triangle_round_trips_without_welding() {
    let mesh = Mesh {
        vertices: vec![[0.0, 0.0, 0.0], [1e-5, 0.0, 0.0], [0.0, 1e-5, 0.0]],
        triangles: vec![[0, 1, 2]],
    };
    let (bytes, warnings) = encode_meshes(std::slice::from_ref(&mesh)).expect("valid tiny mesh");
    assert!(warnings.is_empty(), "{warnings:?}");
    let imported = parse_3dm(&bytes, &|| false).expect("round trip");
    assert_eq!(imported, mesh);
}

#[test]
fn rejects_degenerate_and_below_import_threshold_faces() {
    let mut repeated = triangle();
    repeated.triangles[0] = [0, 1, 1];
    let mut collinear = triangle();
    collinear.vertices[2] = [3.0, 0.0, 0.0];
    let mut tiny = triangle();
    tiny.vertices[1] = [1e-7, 0.0, 0.0];
    tiny.vertices[2] = [0.0, 1e-7, 0.0];
    for mesh in [repeated, collinear, tiny] {
        let error = encode_meshes(&[mesh]).expect_err("unreadable face must not be written");
        assert!(error.contains("三角形 1"), "{error}");
        assert!(error.contains("面積"), "{error}");
    }
}

#[test]
fn rejects_out_of_import_range_in_both_directions() {
    for coordinate in [-1_000_000_001.0, 1_000_000_001.0] {
        let mut mesh = triangle();
        mesh.vertices[0][2] = coordinate;
        let error = encode_meshes(&[mesh]).expect_err("out-of-range coordinates");
        assert!(error.contains("座標が読み込み上限"), "{error}");
    }
}

#[test]
fn rejects_combined_vertex_and_triangle_counts_before_encoding() {
    let mut mesh = triangle();
    mesh.vertices.resize(MAX_VERTICES / 2 + 1, [0.0; 3]);
    let error = encode_meshes(&[mesh.clone(), mesh]).expect_err("combined vertex cap");
    assert!(error.contains("メッシュの合計"), "{error}");

    let mut mesh = triangle();
    mesh.triangles.resize(MAX_TRIANGLES / 2 + 1, [0, 1, 2]);
    let error = encode_meshes(&[mesh.clone(), mesh]).expect_err("combined triangle cap");
    assert!(error.contains("メッシュの合計"), "{error}");
}

#[test]
fn size_only_writer_refuses_omissions_without_replacing_existing_file() {
    let number = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nodes-3dm-mesh-admission-{}-{number}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp directory");
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let path = dir.join("model.3dm");
    write_meshes(&path, &[triangle()]).expect("initial valid archive");
    let original = fs::read(&path).expect("original bytes");

    let mut invalid = triangle();
    invalid.triangles[0] = [0, 0, 2];
    let error = write_meshes(&path, &[triangle(), invalid]).expect_err("invalid face");
    assert!(error.contains("面積"), "{error}");
    assert_eq!(fs::read(&path).expect("unchanged archive"), original);

    let inputs = [Mesh::default(), triangle()];
    let error = write_meshes(&path, &inputs).expect_err("no warning channel");
    assert!(error.contains("省略しました"), "{error}");
    assert_eq!(fs::read(&path).expect("unchanged archive"), original);

    // The summary-returning API still supports explicit partial export.
    let partial_path = dir.join("partial.3dm");
    let (_, summary) = write_scene(&partial_path, &inputs, &[]).expect("explicit warning");
    assert_eq!(summary.meshes_written, 1);
    assert_eq!(summary.meshes_skipped, 1);
    assert_eq!(summary.warnings.len(), 1);
    let bytes = fs::read(&partial_path).expect("partial archive");
    assert_eq!(
        parse_3dm(&bytes, &|| false).expect("mesh reads"),
        triangle()
    );
}
