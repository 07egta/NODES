use nodes::model::Mesh;
use nodes::stl_export::{OutputFormat, write_bodies};
use std::path::PathBuf;

fn box_mesh(a: [f64; 3], b: [f64; 3]) -> Mesh {
    let [x, y, z] = a;
    let [xx, yy, zz] = b;
    Mesh {
        vertices: vec![
            [x, y, z],
            [xx, y, z],
            [xx, yy, z],
            [x, yy, z],
            [x, y, zz],
            [xx, y, zz],
            [xx, yy, zz],
            [x, yy, zz],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
    }
}

#[test]
#[ignore = "writes two synthetic files for independent Blender validation"]
fn write_native_keyed_pair_for_independent_blender_measurement() {
    let dir = std::env::var_os("NODES_GLTF_KEYED_OUTPUT_DIR")
        .expect("set an empty synthetic fixture directory");
    let dir = PathBuf::from(dir);
    assert!(dir.is_dir());
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none());
    // Deliberately 2 unfused mesh bodies for node identity; not a watertight assembly test.
    let body = box_mesh([5., 13., 0.], [45., 33., 70.]);
    let key = box_mesh([30., 13., 70.], [45., 20., 80.]);
    let parts = [body, key];
    for (format, extension) in [(OutputFormat::Gltf, "gltf"), (OutputFormat::Glb, "glb")] {
        let output = dir.join(format!("模型・寸法.{extension}"));
        write_bodies(format, &output, &parts, false).unwrap();
        assert!(std::fs::metadata(output).unwrap().len() > 20);
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
}
