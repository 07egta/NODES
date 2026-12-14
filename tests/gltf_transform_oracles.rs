//! Independent glTF transform oracles. No production or renderer changes.
use nodes::gltf_io::Document;
use nodes::model::Mesh;

const GLTF: &[u8] = include_bytes!("fixtures/gltf_transform_audit/hierarchy.gltf");
const GLB: &[u8] = include_bytes!("fixtures/gltf_transform_audit/hierarchy.glb");

// Analytic world-space positions after the documented (x,-z,y)*1000 conversion.
// Traversal order matches the codec's root/child order, not a glTF requirement.
const NATIVE: [[[f64; 3]; 3]; 4] = [
    [
        [-3000., -17000., 2000.],
        [-3000., -9000., 0.],
        [-9000., -17000., 0.],
    ],
    [
        [9000., -17000., 2000.],
        [9000., -25000., 0.],
        [3000., -17000., 0.],
    ],
    [
        [10000., -2000., -1000.],
        [14000., -2000., -2000.],
        [10000., -5000., -2000.],
    ],
    [[0., 0., 0.], [2000., -1000., 0.], [0., -1000., 1000.]],
];
const WORLD: [[[f64; 3]; 3]; 4] = [
    [[-3., 2., 17.], [-3., 0., 9.], [-9., 0., 17.]],
    [[9., 2., 17.], [9., 0., 25.], [3., 0., 17.]],
    [[10., -1., 2.], [14., -2., 2.], [10., -2., 5.]],
    [[0., 0., 0.], [2., 0., 1.], [0., 1., 1.]],
];
const NORMALS: [[f64; 3]; 4] = [
    [4., -3., -12.],
    [4., 3., -12.],
    [-3., 4., -12.],
    [-1., -2., -2.],
];
const FACES: [[u32; 3]; 4] = [[0, 2, 1], [3, 4, 5], [6, 7, 8], [9, 10, 11]];

fn unit(v: [f64; 3]) -> [f64; 3] {
    let length = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    assert!(length > 0.);
    v.map(|x| x / length)
}

fn close(actual: [f64; 3], expected: [f64; 3], tol: f64) {
    for (a, e) in actual.into_iter().zip(expected) {
        assert!((a - e).abs() <= tol, "{actual:?} != {expected:?}");
    }
}

fn verify_native(mesh: &Mesh) {
    assert_eq!(mesh.vertices.len(), 12);
    assert_eq!(mesh.triangles.as_slice(), &FACES);
    for (actual, expected) in mesh.vertices.iter().zip(NATIVE.into_iter().flatten()) {
        close(*actual, expected, 1e-6);
    }
    for (face, expected) in mesh.triangles.iter().zip(NORMALS) {
        let [a, b, c] = face.map(|i| mesh.vertices[i as usize]);
        let [x, y, z] = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let [u, v, w] = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        close(
            unit([y * w - z * v, z * u - x * w, x * v - y * u]),
            unit(expected),
            1e-8,
        );
    }
}

#[test]
fn independent_gltf_and_glb_import_geometry_winding_and_face_normals() {
    for input in [GLTF, GLB] {
        let doc = Document::decode(input, &|| false).unwrap();
        verify_native(&doc.to_mesh(&|| false).unwrap());
    }
}

#[test]
fn document_cross_container_preserves_local_normals_and_hierarchy() {
    for input in [GLTF, GLB] {
        let original = Document::decode(input, &|| false).unwrap();
        for encoded in [
            original.encode_gltf().unwrap(),
            original.encode_glb().unwrap(),
        ] {
            let decoded = Document::decode(&encoded, &|| false).unwrap();
            for key in [
                "nodes",
                "scenes",
                "scene",
                "meshes",
                "accessors",
                "bufferViews",
            ] {
                assert_eq!(decoded.json()[key], original.json()[key], "{key}");
            }
            assert_eq!(decoded.buffers(), original.buffers());
            // The original NORMAL accessor is 3 x float32 VEC3, starting at byte 36.
            for chunk in decoded.buffers()[0][36..72].as_chunks::<12>().0 {
                let n = std::array::from_fn(|i| {
                    f32::from_le_bytes(chunk[4 * i..4 * i + 4].try_into().unwrap()) as f64
                });
                close(n, [-1. / 3., -2. / 3., 2. / 3.], 1e-7);
            }
            verify_native(&decoded.to_mesh(&|| false).unwrap());
        }
    }
}

#[test]
fn native_export_uses_expected_world_coordinates_and_correct_winding() {
    // Construct native geometry from the independent expected values, not the importer.
    let mesh = Mesh {
        vertices: NATIVE.into_iter().flatten().collect(),
        triangles: FACES.to_vec(),
    };
    let document = Document::from_meshes(&[mesh], &|| false).unwrap();
    let json = document.json();
    let primitive = &json["meshes"][0]["primitives"][0];
    assert!(primitive["attributes"].get("NORMAL").is_none());
    let positions =
        &json["accessors"][primitive["attributes"]["POSITION"].as_u64().unwrap() as usize];
    let indices = &json["accessors"][primitive["indices"].as_u64().unwrap() as usize];
    assert_eq!(positions["componentType"], 5126);
    assert_eq!(positions["count"], 12);
    assert_eq!(indices["componentType"], 5123);
    assert_eq!(indices["count"], 12);
    let read_view = |accessor: &serde_json::Value| {
        let view = &json["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
        let offset = view["byteOffset"].as_u64().unwrap_or(0) as usize;
        let len = view["byteLength"].as_u64().unwrap() as usize;
        &document.buffers()[view["buffer"].as_u64().unwrap() as usize][offset..offset + len]
    };
    for (chunk, expected) in read_view(positions)
        .as_chunks::<12>()
        .0
        .iter()
        .zip(WORLD.into_iter().flatten())
    {
        let actual = std::array::from_fn(|i| {
            f32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap()) as f64
        });
        close(actual, expected, 1e-6);
    }
    let actual_indices: Vec<u32> = read_view(indices)
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b) as u32)
        .collect();
    assert_eq!(
        actual_indices,
        FACES.into_iter().flatten().collect::<Vec<_>>()
    );
    for encoded in [
        document.encode_gltf().unwrap(),
        document.encode_glb().unwrap(),
    ] {
        let decoded = Document::decode(&encoded, &|| false).unwrap();
        verify_native(&decoded.to_mesh(&|| false).unwrap());
    }
    // Optional export for independent external-viewer inspection.
    if let Some(dir) = std::env::var_os("NODES_GLTF_AUDIT_EXPORT_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("native.gltf"), document.encode_gltf().unwrap()).unwrap();
        std::fs::write(dir.join("native.glb"), document.encode_glb().unwrap()).unwrap();
    }
}
