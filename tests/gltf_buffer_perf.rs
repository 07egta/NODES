//! Reproducible payload benchmark; copy this unchanged to the codec baseline.
use nodes::gltf_io::Document;
use nodes::model::Mesh;
use serde_json::json;
use std::hint::black_box;
use std::time::{Duration, Instant};

fn no_cancel() -> bool {
    false
}

fn mesh(vertices: usize, triangles: usize) -> Mesh {
    Mesh {
        vertices: (0..vertices)
            .map(|i| {
                [
                    i as f64 * 1000.0,
                    (i % 13) as f64 * 1000.0,
                    ((i / 13) % 11) as f64 * 1000.0,
                ]
            })
            .collect(),
        triangles: (0..triangles)
            .map(|i| {
                let start = (i % (vertices - 2)) as u32;
                [start, start + 1, start + 2]
            })
            .collect(),
    }
}

// Repack each attribute/index view from the native fixture into its own
// independently owned buffer. No native coordinate or attribute conversion.
fn segmented(doc: &Document) -> Document {
    let mut json = doc.json().clone();
    let mut buffers = Vec::new();
    for view in json["bufferViews"].as_array_mut().unwrap() {
        let start = view["byteOffset"].as_u64().unwrap() as usize;
        let len = view["byteLength"].as_u64().unwrap() as usize;
        view["buffer"] = json!(buffers.len());
        view["byteOffset"] = json!(0);
        buffers.push(doc.buffers()[0][start..start + len].to_vec());
    }
    json["buffers"] = json!(
        buffers
            .iter()
            .map(|b| json!({"byteLength": b.len()}))
            .collect::<Vec<_>>()
    );
    Document::from_parts(json, buffers).unwrap()
}

#[test]
fn payload_preserved_across_large_single_and_segmented_buffers() {
    let meshes = [mesh(70_000, 90_001), mesh(12_000, 15_001)];
    let native = Document::from_meshes(&meshes, &no_cancel).unwrap();
    let split = segmented(&native);
    for original in [&native, &split] {
        let text = Document::decode(&original.encode_gltf().unwrap(), &no_cancel).unwrap();
        assert_eq!(text.buffers(), original.buffers());
        let binary = Document::decode(&original.encode_glb().unwrap(), &no_cancel).unwrap();
        for (index, view) in original.json()["bufferViews"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let from = view["byteOffset"].as_u64().unwrap() as usize;
            let buffer = view["buffer"].as_u64().unwrap() as usize;
            let len = view["byteLength"].as_u64().unwrap() as usize;
            let to = binary.json()["bufferViews"][index]["byteOffset"]
                .as_u64()
                .unwrap() as usize;
            assert_eq!(to % 4, 0);
            assert_eq!(
                &original.buffers()[buffer][from..from + len],
                &binary.buffers()[0][to..to + len]
            );
        }
        assert_eq!(binary.json()["accessors"], original.json()["accessors"]);
    }
    // A fresh native export must still reject invalid indices and cancellation.
    let mut bad = mesh(3, 1);
    bad.triangles[0][2] = 3;
    assert!(Document::from_meshes(&[bad], &no_cancel).is_err());
    assert!(Document::from_meshes(&meshes, &|| true).is_err());
}

// Measure only the API call, not fixture construction, destruction or disk I/O.
// Warmup and median of eleven samples; the same source runs on both revisions.
fn measure<T>(name: &str, mut f: impl FnMut() -> T) -> T {
    drop(black_box(f()));
    let mut samples: Vec<Duration> = Vec::with_capacity(11);
    for _ in 0..11 {
        let start = Instant::now();
        let value = black_box(f());
        samples.push(start.elapsed());
        drop(value);
    }
    samples.sort_unstable();
    println!(
        "{name}: median_ns={}",
        samples[samples.len() / 2].as_nanos()
    );
    f()
}

#[test]
#[ignore = "explicit release-mode performance fixture"]
fn benchmark_payload_export() {
    let directory = std::env::var_os("NODES_GLTF_PERF_OUT")
        .expect("set NODES_GLTF_PERF_OUT to an output directory");
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    let meshes = [
        mesh(125_000, 150_000),
        mesh(60_001, 125_001),
        mesh(60_001, 125_001),
    ];
    let native = measure("from_meshes", || {
        Document::from_meshes(&meshes, &no_cancel).unwrap()
    });
    println!(
        "native_bin_len={} native_bin_capacity={}",
        native.buffers()[0].len(),
        native.buffers()[0].capacity()
    );
    let split = segmented(&native);
    for (name, document) in [("native", &native), ("segmented", &split)] {
        let glb = measure(&format!("{name}_glb"), || document.encode_glb().unwrap());
        let gltf = measure(&format!("{name}_gltf"), || document.encode_gltf().unwrap());
        println!("{name}: glb_bytes={} gltf_bytes={}", glb.len(), gltf.len());
        std::fs::write(directory.join(format!("{name}.glb")), glb).unwrap();
        std::fs::write(directory.join(format!("{name}.gltf")), gltf).unwrap();
    }
}
