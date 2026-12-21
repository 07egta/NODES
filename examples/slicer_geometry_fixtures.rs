//! Generate geometry-only slicer interoperability specimens via the existing writer.
use nodes::model::Mesh;
use nodes::stl_export::{ExportOptions, OutputFormat, prepare_bodies, write_bodies};
use std::path::PathBuf;

fn prism() -> Mesh {
    Mesh {
        vertices: vec![
            [2., 3., 0.],
            [14., 3., 0.],
            [2., 11., 0.],
            [2., 3., 5.],
            [14., 3., 5.],
            [2., 11., 5.],
        ],
        triangles: vec![
            [0, 2, 1],
            [3, 4, 5],
            [0, 1, 4],
            [0, 4, 3],
            [1, 2, 5],
            [1, 5, 4],
            [2, 0, 3],
            [2, 3, 5],
        ],
    }
}

fn tetrahedron() -> Mesh {
    Mesh {
        vertices: vec![[24., 2., 0.], [30., 2., 0.], [24., 6., 0.], [24., 2., 3.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}

fn main() {
    let dir = PathBuf::from(std::env::args_os().nth(1).expect("new output directory"));
    std::fs::create_dir(&dir).expect("output directory must not exist");
    for (name, meshes) in [
        ("prism", vec![prism()]),
        ("pair", vec![prism(), tetrahedron()]),
    ] {
        let original = meshes.clone();
        for (suffix, format) in [
            ("binary.stl", OutputFormat::StlBinary),
            ("ascii.stl", OutputFormat::StlAscii),
            ("3mf", OutputFormat::ThreeMf),
            ("obj", OutputFormat::Obj),
            ("ply", OutputFormat::Ply),
        ] {
            let options = ExportOptions {
                format,
                scale: 1.0,
                place_on_bed: false,
                center_xy: false,
                split_bodies: false,
                color_bodies: false,
                ..ExportOptions::default()
            };
            let prepared = prepare_bodies(&meshes, &options).expect("prepare");
            let path = dir.join(format!("{name}-{suffix}"));
            let summary = write_bodies(format, &path, &prepared, false).expect("write");
            assert_eq!(summary.files, vec![path]);
            assert_eq!(
                summary.triangles,
                meshes.iter().map(|m| m.triangles.len()).sum::<usize>()
            );
        }
        assert_eq!(meshes, original);
    }
}
