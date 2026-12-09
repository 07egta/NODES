//! Embedded texture export contract, independent of native mesh appearance.
use nodes::gltf_io::Document;
use serde_json::json;

const FIXTURE: &[u8] = include_bytes!("fixtures/gltf_texture_export/textured.gltf");

#[test]
fn embedded_images_survive_both_export_containers() {
    let doc = Document::decode(FIXTURE, &|| false).unwrap();
    for bytes in [doc.encode_gltf().unwrap(), doc.encode_glb().unwrap()] {
        let decoded = Document::decode(&bytes, &|| false).unwrap();
        for key in [
            "asset",
            "scenes",
            "scene",
            "nodes",
            "meshes",
            "materials",
            "textures",
            "samplers",
            "images",
            "accessors",
            "bufferViews",
        ] {
            assert_eq!(decoded.json()[key], doc.json()[key], "{key}");
        }
        assert_eq!(decoded.buffers(), doc.buffers());
        assert_eq!(decoded.buffers()[0].len(), 170);
        assert_eq!(&decoded.buffers()[0][100..108], b"\x89PNG\r\n\x1a\n");
    }
    // Deliberately separate opt-in output directory for the external validator.
    if let Some(dir) = std::env::var_os("NODES_GLTF_TEXTURE_EXPORT_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        doc.write(&dir.join("textured.gltf")).unwrap();
        doc.write(&dir.join("textured.glb")).unwrap();
    }
}

#[test]
fn external_or_ambiguous_image_references_are_not_silently_exported() {
    let doc = Document::decode(FIXTURE, &|| false).unwrap();
    for image in [
        json!({"uri": "texture.png"}),
        json!({"uri": doc.json()["images"][1]["uri"], "bufferView": 4, "mimeType": "image/png"}),
        json!({"bufferView": 999, "mimeType": "image/png"}),
    ] {
        let mut metadata = doc.json().clone();
        metadata["images"][0] = image;
        let invalid = Document::from_parts(metadata, doc.buffers().to_vec()).unwrap();
        assert!(invalid.encode_gltf().is_err());
        assert!(invalid.encode_glb().is_err());
    }
}
