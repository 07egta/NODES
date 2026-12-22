use nodes::gltf_io::Document;
use nodes::import::{Format, format_of, read_file};
use nodes::model::Mesh;
use nodes::stl_export::{OutputFormat, write_bodies};
use serde_json::{Value, json};
use std::path::Path;

fn no_cancel() -> bool {
    false
}

fn native_triangle() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [1000., 0., 0.], [0., 0., 1000.]],
        triangles: vec![[0, 1, 2]],
    }
}

// Independent glTF fixture: meters, Y-up, explicit attributes, negative scale.
fn rich_parts() -> (Value, Vec<Vec<u8>>) {
    let mut bytes = Vec::new();
    for point in [[0f32, 0., 0.], [1., 0., 0.], [0., 1., 0.]] {
        for v in point {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    for _ in 0..3 {
        for v in [0f32, 0., 1.] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    for uv in [[0f32, 0.], [1., 0.], [0., 1.]] {
        for v in uv {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&[255, 0, 0, 128, 0, 255, 0, 255, 0, 0, 255, 64]);
    bytes.extend_from_slice(&[0, 1, 2]);
    let doc = json!({
        "asset":{"version":"2.0"}, "scene":0,
        "scenes":[{"nodes":[0]}],
        "nodes":[{"translation":[1,2,3],"children":[1]}, {"scale":[-1,1,1],"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2,"COLOR_0":3},"indices":4,"material":0}]}],
        "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[0.2,0.4,0.6,0.5],"metallicFactor":0.3,"roughnessFactor":0.7},"alphaMode":"BLEND","doubleSided":true}],
        "buffers":[{"byteLength":111}],
        "bufferViews":[
            {"buffer":0,"byteOffset":0,"byteLength":36,"target":34962},
            {"buffer":0,"byteOffset":36,"byteLength":36,"target":34962},
            {"buffer":0,"byteOffset":72,"byteLength":24,"target":34962},
            {"buffer":0,"byteOffset":96,"byteLength":12,"target":34962},
            {"buffer":0,"byteOffset":108,"byteLength":3,"target":34963}
        ],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"},
            {"bufferView":2,"componentType":5126,"count":3,"type":"VEC2"},
            {"bufferView":3,"componentType":5121,"normalized":true,"count":3,"type":"VEC4"},
            {"bufferView":4,"componentType":5121,"count":3,"type":"SCALAR"}
        ]
    });
    (doc, vec![bytes])
}

#[test]
fn native_mesh_round_trip_in_both_containers() {
    let one = native_triangle();
    let mut two = one.clone();
    for point in &mut two.vertices {
        point[1] += 2000.;
    }
    let source = Document::from_meshes(&[one.clone(), two.clone()], &no_cancel).unwrap();
    assert_eq!(source.json()["meshes"].as_array().unwrap().len(), 2);
    assert_eq!(source.json()["accessors"][1]["componentType"], 5123);
    let glb = source.encode_glb().unwrap();
    assert_eq!(&glb[..4], b"glTF");
    assert_eq!(
        u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize,
        glb.len()
    );
    for bytes in [source.encode_gltf().unwrap(), glb] {
        let result = Document::decode(&bytes, &no_cancel)
            .unwrap()
            .to_mesh(&no_cancel)
            .unwrap();
        assert_eq!(&result.vertices[..3], one.vertices.as_slice());
        assert_eq!(&result.vertices[3..], two.vertices.as_slice());
        assert_eq!(result.triangles, vec![[0, 1, 2], [3, 4, 5]]);
    }
}

#[test]
fn rich_scene_metadata_and_bytes_survive_both_formats() {
    let (json, buffers) = rich_parts();
    let doc = Document::from_parts(json.clone(), buffers.clone()).unwrap();
    let gltf = Document::decode(&doc.encode_gltf().unwrap(), &no_cancel).unwrap();
    let glb = Document::decode(&gltf.encode_glb().unwrap(), &no_cancel).unwrap();
    for round_trip in [&gltf, &glb] {
        assert_eq!(round_trip.buffers(), buffers.as_slice());
        for key in [
            "materials",
            "meshes",
            "accessors",
            "nodes",
            "scenes",
            "bufferViews",
        ] {
            assert_eq!(round_trip.json()[key], json[key]);
        }
        let mesh = round_trip.to_mesh(&no_cancel).unwrap();
        assert_eq!(
            mesh.vertices,
            vec![
                [1000., -3000., 2000.],
                [0., -3000., 2000.],
                [1000., -3000., 3000.]
            ]
        );
        assert_eq!(mesh.triangles, vec![[0, 2, 1]]);
    }
}

#[test]
fn external_resolver_is_explicit_and_multiple_buffers_repack() {
    let (mut json, mut buffers) = rich_parts();
    let indices = buffers[0].split_off(108);
    buffers.push(indices);
    json["buffers"] =
        json!([{"byteLength":108,"uri":"geometry.bin"},{"byteLength":3,"uri":"indices.bin"}]);
    json["bufferViews"][4]["buffer"] = json!(1);
    json["bufferViews"][4]["byteOffset"] = json!(0);
    let bytes = serde_json::to_vec(&json).unwrap();
    assert!(Document::decode(&bytes, &no_cancel).is_err());
    let doc = Document::decode_with(&bytes, &no_cancel, |uri, max| match (uri, max) {
        ("geometry.bin", 108) => Ok(buffers[0].clone()),
        ("indices.bin", 3) => Ok(buffers[1].clone()),
        _ => Err("unexpected external request".into()),
    })
    .unwrap();
    let repacked = Document::decode(&doc.encode_glb().unwrap(), &no_cancel).unwrap();
    assert_eq!(repacked.buffers().len(), 1);
    assert_eq!(repacked.json()["bufferViews"][4]["byteOffset"], 108);
    assert_eq!(
        doc.to_mesh(&no_cancel).unwrap(),
        repacked.to_mesh(&no_cancel).unwrap()
    );
}

#[test]
fn malformed_buffer_views_accessors_indices_and_cycles_fail() {
    let (original, buffers) = rich_parts();
    let mut bad = original.clone();
    bad["bufferViews"][0]["byteLength"] = json!(10000);
    assert!(Document::from_parts(bad, buffers.clone()).is_err());
    let mut bad = original.clone();
    bad["accessors"][0]["count"] = json!(u64::MAX);
    assert!(Document::from_parts(bad, buffers.clone()).is_err());
    let mut bad = original.clone();
    bad["accessors"][0]["byteOffset"] = json!(1);
    assert!(Document::from_parts(bad, buffers.clone()).is_err());
    let mut bad = original.clone();
    bad["nodes"][1]["children"] = json!([0]);
    assert!(
        Document::from_parts(bad, buffers.clone())
            .unwrap()
            .to_mesh(&no_cancel)
            .is_err()
    );
    let mut bad = original.clone();
    bad["accessors"][3]["count"] = json!(2);
    assert!(
        Document::from_parts(bad, buffers.clone())
            .unwrap()
            .to_mesh(&no_cancel)
            .is_err()
    );
    let mut bad = buffers.clone();
    bad[0][110] = 255;
    assert!(
        Document::from_parts(original, bad)
            .unwrap()
            .to_mesh(&no_cancel)
            .is_err()
    );
}

#[test]
fn glb_truncation_and_cancellation_are_rejected() {
    let doc = Document::from_meshes(&[native_triangle()], &no_cancel).unwrap();
    let bytes = doc.encode_glb().unwrap();
    for length in [0, 4, 8, 12, 19, bytes.len() - 1] {
        assert!(Document::decode(&bytes[..length], &no_cancel).is_err());
    }
    let mut bad = bytes.clone();
    bad[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Document::decode(&bad, &no_cancel).is_err());
    assert!(Document::decode(&bytes, &|| true).is_err());
    assert!(doc.to_mesh(&|| true).is_err());
    assert!(Document::from_meshes(&[native_triangle()], &|| true).is_err());
}

#[test]
fn cancellation_is_checked_after_json_parse_and_around_resolution() {
    let doc = Document::from_meshes(&[native_triangle()], &no_cancel).unwrap();
    let gltf = doc.encode_gltf().unwrap();
    assert!(Document::decode(&gltf, &no_cancel).is_ok());
    let checks = std::cell::Cell::new(0usize);
    let stop = || {
        let next = checks.get() + 1;
        checks.set(next);
        next >= 3
    };
    let error = Document::decode(&gltf, &stop).unwrap_err();
    assert!(error.contains("停止しました"), "{error}");
    assert!(
        checks.get() <= 4,
        "cancellation after JSON parse must stop before full validation: {}",
        checks.get()
    );

    let (mut json, mut buffers) = rich_parts();
    let indices = buffers[0].split_off(108);
    buffers.push(indices);
    json["buffers"] =
        json!([{"byteLength":108,"uri":"geometry.bin"},{"byteLength":3,"uri":"indices.bin"}]);
    json["bufferViews"][4]["buffer"] = json!(1);
    json["bufferViews"][4]["byteOffset"] = json!(0);
    let bytes = serde_json::to_vec(&json).unwrap();
    let resolved = std::cell::Cell::new(0usize);
    let cancelled = std::cell::Cell::new(false);
    let stop = || cancelled.get();
    let result = Document::decode_with(&bytes, &stop, |uri, max| {
        resolved.set(resolved.get() + 1);
        match (uri, max) {
            ("geometry.bin", 108) => Ok(buffers[0].clone()),
            ("indices.bin", 3) => {
                cancelled.set(true);
                Ok(buffers[1].clone())
            }
            _ => Err("unexpected external request".into()),
        }
    });
    let error = result.unwrap_err();
    assert!(error.contains("停止しました"), "{error}");
    assert_eq!(
        resolved.get(),
        2,
        "must stop immediately after resolving the final external buffer"
    );
}

#[test]
fn base64_decode_observes_cancellation_while_decoding() {
    let payload = vec![0u8; 100_000];
    let length = payload.len();
    let source = Document::from_parts(
        json!({
            "asset":{"version":"2.0"},
            "buffers":[{"byteLength":length}]
        }),
        vec![payload],
    )
    .unwrap();
    let bytes = source.encode_gltf().unwrap();
    assert!(Document::decode(&bytes, &no_cancel).is_ok());
    let checks = std::cell::Cell::new(0usize);
    let stop = || {
        let next = checks.get() + 1;
        checks.set(next);
        next >= 10
    };
    let error = Document::decode(&bytes, &stop).unwrap_err();
    assert!(error.contains("停止しました"), "{error}");
    assert_eq!(checks.get(), 10);
}

#[test]
fn validation_loops_observe_cancellation() {
    let count = 1_000usize;
    let views: Vec<Value> = (0..count)
        .map(|_| json!({"buffer":0,"byteOffset":0,"byteLength":4}))
        .collect();
    let accessors: Vec<Value> = (0..count)
        .map(|_| json!({"bufferView":0,"componentType":5126,"count":1,"type":"SCALAR"}))
        .collect();
    let source = Document::from_parts(
        json!({
            "asset":{"version":"2.0"},
            "buffers":[{"byteLength":4}],
            "bufferViews":views,
            "accessors":accessors
        }),
        vec![vec![0u8; 4]],
    )
    .unwrap();
    let bytes = source.encode_gltf().unwrap();
    assert!(Document::decode(&bytes, &no_cancel).is_ok());
    let checks = std::cell::Cell::new(0usize);
    let stop = || {
        let next = checks.get() + 1;
        checks.set(next);
        next >= 50
    };
    let error = Document::decode(&bytes, &stop).unwrap_err();
    assert!(error.contains("停止しました"), "{error}");
    assert_eq!(checks.get(), 50);
}

#[test]
fn missing_attributes_nonindexed_and_triangle_fan() {
    let (mut json, buffers) = rich_parts();
    json["meshes"][0]["primitives"][0] = json!({"attributes":{"POSITION":0},"mode":6});
    let mesh = Document::from_parts(json, buffers)
        .unwrap()
        .to_mesh(&no_cancel)
        .unwrap();
    assert_eq!(mesh.triangles, vec![[0, 2, 1]]);
}

#[test]
fn wide_indices_use_unsigned_int() {
    let mut mesh = native_triangle();
    mesh.vertices.resize(65_536, [0., 0., 0.]);
    mesh.vertices[65_535] = [0., 0., 1000.];
    mesh.triangles = vec![[0, 1, 65_535]];
    let doc = Document::from_meshes(&[mesh.clone()], &no_cancel).unwrap();
    assert_eq!(doc.json()["accessors"][1]["componentType"], 5125);
    let imported = Document::decode(&doc.encode_glb().unwrap(), &no_cancel)
        .unwrap()
        .to_mesh(&no_cancel)
        .unwrap();
    assert_eq!(imported, mesh);
}

fn temporary_dir(label: &str) -> std::path::PathBuf {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let time = format!(
        "{time}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let dir =
        std::env::temp_dir().join(format!("nodes-gltf-{label}-{}-{time}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn existing_file_import_and_export_routes() {
    let dir = temporary_dir("routes");
    let mesh = native_triangle();
    for (format, extension, import_format) in [
        (OutputFormat::Gltf, "gltf", Format::Gltf),
        (OutputFormat::Glb, "glb", Format::Glb),
    ] {
        let path = dir.join(format!("shape.{extension}"));
        assert_eq!(format_of(&path), Some(import_format));
        assert_eq!(
            write_bodies(format, &path, std::slice::from_ref(&mesh), false)
                .unwrap()
                .triangles,
            1
        );
        assert_eq!(read_file(path.to_str().unwrap(), &no_cancel).unwrap(), mesh);
    }
    assert_eq!(format_of(Path::new("shape.GLB")), Some(Format::Glb));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires the Khronos glTF Validator CLI"]
fn khronos_validator_accepts_exported_native_and_rich_fixtures() {
    let validator = std::env::var_os("GLTF_VALIDATOR").unwrap_or_else(|| "gltf_validator".into());
    let dir = temporary_dir("validator");
    let native = Document::from_meshes(&[native_triangle()], &no_cancel).unwrap();
    let (json, buffers) = rich_parts();
    let rich = Document::from_parts(json, buffers).unwrap();
    for (name, doc) in [("native", native), ("rich", rich)] {
        for ext in ["glb", "gltf"] {
            let path = dir.join(format!("{name}.{ext}"));
            doc.write(&path).unwrap();
            let result = std::process::Command::new(&validator)
                .arg("-o")
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}: {}\n{}",
                path.display(),
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            let report: Value = serde_json::from_slice(&result.stdout).unwrap();
            assert_eq!(report["issues"]["numErrors"], 0);
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
