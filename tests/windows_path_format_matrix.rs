//! File-path regression only: real public I/O with the same geometry under
//! ordinary and long Unicode paths. No codec, persistence or IME changes.
use nodes::engine::Evaluator;
use nodes::export_3dm::{write_meshes, write_scene};
use nodes::gcode::{self, GcodeSettings};
use nodes::kernel_bridge::BrepValue;
use nodes::model::{Graph, Mesh, NodeKind, Tree, Value};
use nodes::nurbs_nodes::write_step;
use nodes::stl_export::{OutputFormat, write_bodies};
use nodes::{ghx, import, persistence};
use solidcraft_geom::Vec3;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "nodes-path-matrix-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn directories(&self) -> [PathBuf; 2] {
        let short = self.0.join("設計 🧩　（Ａ） #1");
        let mut long = short.clone();
        for _ in 0..5 {
            long.push(format!("素材 ＃＋ {}", "x".repeat(65)));
        }
        fs::create_dir_all(&long).unwrap();
        #[cfg(windows)]
        assert!(long.to_str().unwrap().encode_utf16().count() > 260);
        [short, long]
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cube() -> Mesh {
    Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [1., 0., 1.],
            [1., 1., 1.],
            [0., 1., 1.],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
            [1, 2, 6],
            [1, 6, 5],
        ],
    }
}

fn assert_cube(mesh: &Mesh) {
    let expected = cube();
    assert_eq!(mesh.vertices.len(), 8);
    assert_eq!(mesh.triangles.len(), 12);
    for point in expected.vertices {
        assert!(mesh.vertices.contains(&point), "missing vertex {point:?}");
    }
}

#[test]
fn mesh_format_paths_preserve_geometry_and_literal_names() {
    let fixture = Fixture::new();
    let mesh = cube();
    let bodies = std::slice::from_ref(&mesh);
    let control = fixture.0.join("control.ply");
    write_bodies(OutputFormat::Ply, &control, bodies, false).unwrap();
    let expected_ply = fs::read(&control).unwrap();
    assert!(expected_ply.starts_with(b"ply\nformat binary_little_endian 1.0\n"));
    for directory in fixture.directories() {
        for (format, suffix) in [
            (OutputFormat::StlAscii, "STL"),
            (OutputFormat::Obj, "OBJ"),
            (OutputFormat::ThreeMf, "3MF"),
        ] {
            let path = directory.join(format!("形状　（Ａ）＃＋ data.{suffix}"));
            let summary = write_bodies(format, &path, bodies, false).unwrap();
            assert_eq!(summary.files, vec![path.clone()]);
            assert_eq!(summary.triangles, 12);
            let imported = import::read_file(path.to_str().unwrap(), &|| false).unwrap();
            assert_cube(&imported);
        }
        // PLY is export-only on the audited main. Compare to an ASCII-path control.
        let ply = directory.join("形状　（Ａ）＃＋ data.PLY");
        let summary = write_bodies(OutputFormat::Ply, &ply, bodies, false).unwrap();
        assert_eq!(summary.files, vec![ply.clone()]);
        assert_eq!(fs::read(&ply).unwrap(), expected_ply);

        let rhino = directory.join("メッシュ　（Ａ）＃＋ data.3DM");
        let bytes = write_meshes(&rhino, bodies).unwrap();
        assert_eq!(fs::metadata(&rhino).unwrap().len(), bytes);
        assert_cube(&import::read_file(rhino.to_str().unwrap(), &|| false).unwrap());

        // Full-width characters are not aliases of ASCII characters.
        let distinct = directory.join("形状 (A)#＋ data.OBJ");
        fs::write(&distinct, b"distinct filename").unwrap();
        assert_eq!(fs::read(&distinct).unwrap(), b"distinct filename");
        let original = directory.join("形状　（Ａ）＃＋ data.OBJ");
        assert_cube(&import::read_file(original.to_str().unwrap(), &|| false).unwrap());
    }
}

#[test]
fn exact_cad_paths_preserve_closed_bodies() {
    let fixture = Fixture::new();
    let mut graph = Graph::default();
    let shape = graph.add(NodeKind::ExactBox, [0., 0.]).unwrap();
    let export = graph.add(NodeKind::ExactStepExport, [0., 0.]).unwrap();
    let read = graph.add(NodeKind::ExactStepImport, [0., 0.]).unwrap();
    graph.connect(shape, export, "breps").unwrap();
    let body = solidcraft_kernel::box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.)).unwrap();
    let rhino_body = Arc::new(BrepValue::new(body, &|| false).unwrap());

    for directory in fixture.directories() {
        for suffix in ["STEP", "STP", "IGES", "IGS"] {
            let path = directory.join(format!("立体　（Ａ）＃＋ data.{suffix}"));
            graph.node_mut(export).unwrap().script = path.to_str().unwrap().to_owned();
            graph.node_mut(read).unwrap().script = path.to_str().unwrap().to_owned();
            let evaluation = Evaluator::default().evaluate(&graph, &|| false);
            let source = evaluation.outputs[&shape].as_ref().unwrap();
            let [Value::Brep(expected)] = source.branches[&vec![0]].as_slice() else {
                panic!("expected one box");
            };
            assert!(evaluation.outputs[&read].is_err());
            assert!(!path.exists());
            let written = write_step(&path, graph.node(export).unwrap(), &evaluation).unwrap();
            assert_eq!(fs::metadata(&path).unwrap().len(), written as u64);
            let loaded = Evaluator::default().evaluate(&graph, &|| false);
            let imported = loaded.outputs[&read].as_ref().unwrap();
            let [Value::Brep(actual)] = imported.branches[&vec![0]].as_slice() else {
                panic!("expected one imported box: {path:?}");
            };
            assert!(actual.is_closed());
            let volume = expected.volume().unwrap();
            assert!((actual.volume().unwrap() - volume).abs() < volume * 1e-6);
        }

        let path = directory.join("平面Ｂ-rep　（Ａ）＃＋ data.3dm");
        let (bytes, _) = write_scene(&path, &[], std::slice::from_ref(&rhino_body)).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), bytes);
        let imported = import::read_brep_file(path.to_str().unwrap(), &|| false).unwrap();
        assert_eq!(imported.len(), 1);
        assert!(imported[0].is_closed());
        assert!((imported[0].volume().unwrap() - 6000.0).abs() < 1e-6);
    }
}

#[test]
fn ghx_paths_preserve_source_and_converted_project() {
    let fixture = Fixture::new();
    let bytes = include_bytes!("../examples/interop/scalar-point.ghx");
    let expected = ghx::convert(bytes).unwrap();
    for directory in fixture.directories() {
        let source = directory.join("移行　（Ａ）＃＋ data.ghx");
        let report = directory.join("報告　（Ａ）＃＋ data.json");
        let output = directory.join("作品　（Ａ）＃＋ data.morph");
        fs::write(&source, bytes).unwrap();
        ghx::inspect_file(&source, &report).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
        assert_eq!(json["objects"].as_array().unwrap().len(), 2);
        ghx::convert_file(&source, &output).unwrap();
        assert_eq!(persistence::load(&output).unwrap(), expected);
        assert_eq!(fs::read(&source).unwrap(), bytes);
    }
}

// Same closed cylindrical fixture as the existing spiral-vase tests; this
// checks only filesystem output, not the slicer algorithm or printer behavior.
fn cylinder() -> Mesh {
    let n = 48u32;
    let mut vertices = Vec::new();
    for z in [0.0, 20.0] {
        for i in 0..n {
            let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
            vertices.push([10.0 * a.cos(), 10.0 * a.sin(), z]);
        }
    }
    vertices.push([0., 0., 0.]);
    vertices.push([0., 0., 20.]);
    let mut triangles = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        triangles.extend([
            [i, j, n + j],
            [i, n + j, n + i],
            [2 * n, j, i],
            [2 * n + 1, n + i, n + j],
        ]);
    }
    Mesh {
        vertices,
        triangles,
    }
}

#[test]
fn gcode_paths_preserve_generated_bytes() {
    let fixture = Fixture::new();
    let trees = [Tree::single(Value::Mesh(Arc::new(cylinder())))];
    let settings = GcodeSettings::default();
    let (expected, report) = gcode::generate(&trees, &settings).unwrap();
    assert_eq!(report.layers, 100);
    for directory in fixture.directories() {
        let path = directory.join("造形　（Ａ）＃＋ data.gcode");
        let report = gcode::export(&path, &trees, &settings).unwrap();
        assert_eq!(report.layers, 100);
        assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
    }
}
