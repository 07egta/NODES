//! Export-only boundaries not covered by the hierarchy oracle (#1434).
//! Set NODES_GLTF_EXPORT_FIXTURES to retain actual output for Khronos validation.
use nodes::gltf_io::Document;
use nodes::model::Mesh;
use nodes::stl_export::{OutputFormat, write_bodies};
use serde_json::{Value, json};
use std::path::Path;

fn fixture_dir() -> (std::path::PathBuf, bool) {
    if let Some(path) = std::env::var_os("NODES_GLTF_EXPORT_FIXTURES") {
        let path = std::path::PathBuf::from(path);
        std::fs::create_dir_all(&path).unwrap();
        return (path, false);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = format!(
        "{now}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let path = std::env::temp_dir().join(format!("nodes-gltf-export-{}-{now}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    (path, true)
}

fn indexed_body(count: usize, x: f64) -> Mesh {
    let mut vertices = vec![[x, 0., 0.]; count];
    vertices[1] = [x + 1000., 0., 0.];
    vertices[count - 1] = [x, 0., 2000.];
    Mesh {
        vertices,
        triangles: vec![[0, 1, (count - 1) as u32]],
    }
}

fn rich_document() -> (Document, Value) {
    // First buffer is deliberately odd-sized; the second starts at byte 4 in GLB.
    // Geometry is a 2 m by 3 m XY triangle with a unit +Z vertex normal.
    let indices = vec![0, 1, 2];
    let mut attributes = Vec::new();
    for xyz in [[0f32, 0., 0.], [2., 0., 0.], [0., 3., 0.]] {
        for v in xyz {
            attributes.extend(v.to_le_bytes());
        }
    }
    for _ in 0..3 {
        for v in [0f32, 0., 1.] {
            attributes.extend(v.to_le_bytes());
        }
    }
    let metadata = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "translation": [4, 5, 6]}],
        "meshes": [{"primitives": [
            {"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2, "material": 1},
            {"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2, "material": 0},
            {"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2}
        ]}],
        "materials": [
            {"name": "mask", "alphaMode": "MASK", "alphaCutoff": 0.25,
             "pbrMetallicRoughness": {"baseColorFactor": [0.1, 0.2, 0.3, 0.4],
                                      "metallicFactor": 0.25, "roughnessFactor": 0.75}},
            {"name": "blend", "alphaMode": "BLEND", "doubleSided": true,
             "pbrMetallicRoughness": {"baseColorFactor": [0.8, 0.6, 0.4, 0.5],
                                      "metallicFactor": 0.5, "roughnessFactor": 0.25}}
        ],
        "buffers": [{"byteLength": 3}, {"byteLength": 72}],
        "bufferViews": [
            {"buffer": 1, "byteOffset": 0, "byteLength": 36, "target": 34962},
            {"buffer": 1, "byteOffset": 36, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 0, "byteLength": 3, "target": 34963}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
             "min": [0, 0, 0], "max": [2, 3, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5121, "count": 3, "type": "SCALAR"}
        ]
    });
    (
        Document::from_parts(metadata.clone(), vec![indices, attributes]).unwrap(),
        metadata,
    )
}

fn check_native(path: &Path) {
    let doc = Document::decode(&std::fs::read(path).unwrap(), &|| false).unwrap();
    let j = doc.json();
    assert_eq!(j["scene"], 0);
    assert_eq!(j["scenes"][0]["nodes"], json!([0, 1]));
    assert_eq!(j["nodes"][0]["mesh"], 0);
    assert_eq!(j["nodes"][1]["mesh"], 1);
    assert!(j.get("materials").is_none());
    for (i, count, expected_type) in [(0, 65_535, 5123), (1, 65_536, 5125)] {
        let node = &j["nodes"][i];
        for key in ["matrix", "translation", "rotation", "scale"] {
            assert!(node.get(key).is_none());
        }
        let primitive = &j["meshes"][i]["primitives"][0];
        assert!(primitive.get("material").is_none());
        assert!(primitive["attributes"].get("NORMAL").is_none());
        let pos = &j["accessors"][i * 2];
        let idx = &j["accessors"][i * 2 + 1];
        assert_eq!(pos["count"], count);
        assert_eq!(idx["componentType"], expected_type);
        let x = i as i32 * 10;
        assert_eq!(pos["min"], json!([x as f64, 0., -0.]));
        assert_eq!(pos["max"], json!([(x + 1) as f64, 2., -0.]));
        let view = &j["bufferViews"][i * 2 + 1];
        let start = view["byteOffset"].as_u64().unwrap() as usize;
        let len = view["byteLength"].as_u64().unwrap() as usize;
        let expected: &[u8] = if i == 0 {
            &[0, 0, 1, 0, 254, 255]
        } else {
            &[0, 0, 0, 0, 1, 0, 0, 0, 255, 255, 0, 0]
        };
        assert_eq!(&doc.buffers()[0][start..start + len], expected);
        assert_eq!(
            j["bufferViews"][i * 2]["byteOffset"].as_u64().unwrap() % 4,
            0
        );
    }
}

#[test]
fn file_export_index_boundary_and_material_references() {
    let (dir, cleanup) = fixture_dir();
    let bodies = [indexed_body(65_535, 0.), indexed_body(65_536, 10_000.)];
    let (rich, metadata) = rich_document();
    for (format, ext) in [(OutputFormat::Gltf, "gltf"), (OutputFormat::Glb, "glb")] {
        let native = dir.join(format!("boundary.{ext}"));
        write_bodies(format, &native, &bodies, false).unwrap();
        check_native(&native);
        let path = dir.join(format!("materials.{ext}"));
        rich.write(&path).unwrap();
        let decoded = Document::decode(&std::fs::read(path).unwrap(), &|| false).unwrap();
        for key in ["materials", "meshes", "nodes", "accessors", "scenes"] {
            assert_eq!(decoded.json()[key], metadata[key]);
        }
        if ext == "glb" {
            assert_eq!(decoded.buffers().len(), 1);
            assert_eq!(decoded.json()["buffers"][0]["byteLength"], 76);
            assert_eq!(decoded.json()["bufferViews"][0]["byteOffset"], 4);
            assert_eq!(decoded.json()["bufferViews"][1]["byteOffset"], 40);
            assert_eq!(&decoded.buffers()[0][..4], &[0, 1, 2, 0]);
            assert_eq!(&decoded.buffers()[0][4..], &rich.buffers()[1]);
        } else {
            assert_eq!(decoded.buffers(), rich.buffers());
        }
    }
    if cleanup {
        std::fs::remove_dir_all(dir).unwrap();
    }
}
