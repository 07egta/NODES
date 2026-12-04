//! Public round-trip checks for the Rhino `.3dm` mesh and planar B-rep export path.
use cadmpeg_codec_rhino::RhinoCodec;
use cadmpeg_ir::codec::{Codec, DecodeOptions};
use cadmpeg_ir::document::Model;
use cadmpeg_ir::topology::{BodyKind, Sense};
use nodes::export_3dm::{
    breps_from_trees, encode_meshes, encode_scene, meshes_from_trees, write_meshes, write_scene,
};
use nodes::import::parse_3dm;
use nodes::kernel_bridge::BrepValue;
use nodes::model::{Mesh, Tree, Value};
use solidcraft_geom::{Plane, Seg2, Vec2, Vec3};
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let number = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("nodes-export-3dm-{}-{number}", std::process::id()));
        fs::create_dir_all(&path).expect("create temporary directory");
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cube() -> Mesh {
    Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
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
fn tree_mesh_round_trips_through_3dm_and_parse_3dm() {
    let expected = cube();
    let tree = Tree::single(Value::Mesh(Arc::new(expected.clone())));
    let meshes = meshes_from_trees(&[tree]);
    assert_eq!(meshes.len(), 1);

    let (bytes, warnings) = encode_meshes(&meshes).expect("cube encodes");
    assert!(warnings.is_empty());
    let imported = parse_3dm(&bytes, &|| false).expect("NODES import reads the archive");
    assert_eq!(imported.vertices.len(), 8);
    assert_eq!(imported.triangles.len(), 12);
    for (actual, expected) in imported.vertices.iter().zip(&expected.vertices) {
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() <= 1.0e-9, "vertex {a} != {e}");
        }
    }
    for triangle in &imported.triangles {
        assert!(triangle.iter().all(|index| *index < 8));
    }
}

#[test]
fn write_meshes_writes_the_encoded_archive_and_reports_its_size() {
    let directory = TempDir::new();
    let path = directory.file("cube.3dm");
    let (expected, _) = encode_meshes(&[cube()]).expect("cube encodes");

    let written = write_meshes(&path, &[cube()]).expect("cube writes");
    assert_eq!(written, expected.len() as u64);
    assert_eq!(fs::read(&path).expect("read written archive"), expected);
}

#[test]
fn a_rejected_mesh_leaves_no_partial_file() {
    let directory = TempDir::new();
    let path = directory.file("rejected.3dm");
    let mut bad = cube();
    bad.vertices[0][0] = f64::NAN;

    let error = write_meshes(&path, &[bad]).expect_err("non-finite mesh is refused");
    assert!(error.contains("有限でない値"));
    assert!(!path.exists(), "a rejected mesh must not create a file");
    let leftovers = fs::read_dir(&directory.0)
        .expect("read temporary directory")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".morphlet-")
        })
        .count();
    assert_eq!(leftovers, 0, "no staging file is left behind");
}

fn box_brep() -> Arc<BrepValue> {
    let body = solidcraft_kernel::box_solid(Vec3::ZERO, Vec3::new(10.0, 20.0, 30.0)).expect("box");
    Arc::new(BrepValue::new(body, &|| false).expect("B-rep"))
}

fn curved_brep() -> Arc<BrepValue> {
    let body = solidcraft_kernel::cylinder(Vec3::ZERO, Vec3::Z, 5.0, 20.0).expect("cylinder");
    Arc::new(BrepValue::new(body, &|| false).expect("B-rep"))
}

fn sheet_brep() -> Arc<BrepValue> {
    let corner = [
        Vec2::new(0.0, 0.0),
        Vec2::new(20.0, 0.0),
        Vec2::new(20.0, 15.0),
        Vec2::new(0.0, 15.0),
    ];
    let chain = (0..4)
        .map(|index| Seg2::Line {
            a: corner[index],
            b: corner[(index + 1) % 4],
        })
        .collect::<Vec<_>>();
    let body =
        solidcraft_kernel::extrude_sheet(&Plane::XY, &[chain], 0.0, 10.0).expect("extruded sheet");
    Arc::new(BrepValue::new(body, &|| false).expect("B-rep"))
}

fn decoded_volume(model: &Model) -> f64 {
    let mut volume6 = 0.0;
    for loop_ in &model.loops {
        let ring = loop_
            .coedges()
            .iter()
            .filter_map(|id| model.coedges.iter().find(|coedge| coedge.id == *id))
            .filter_map(|coedge| {
                let edge = model.edges.iter().find(|edge| edge.id == coedge.edge)?;
                let vertex = if coedge.sense == Sense::Forward {
                    &edge.start
                } else {
                    &edge.end
                };
                model.vertices.iter().find(|item| item.id == *vertex)
            })
            .filter_map(|vertex| model.points.iter().find(|point| point.id == vertex.point))
            .map(|point| {
                let point = point.position().get();
                Vec3::new(point.x, point.y, point.z)
            })
            .collect::<Vec<_>>();
        let Some(origin) = ring.first().copied() else {
            continue;
        };
        for pair in ring[1..].windows(2) {
            volume6 += origin.dot(pair[0].cross(pair[1]));
        }
    }
    volume6 / 6.0
}

#[test]
fn planar_box_brep_round_trips_as_solid_with_volume_6000() {
    let (bytes, summary) = encode_scene(&[], &[box_brep()]).expect("box B-rep encodes");
    assert_eq!(summary.meshes_written, 0);
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.breps_skipped, 0);
    assert!(summary.warnings.is_empty());

    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("archive decodes");
    let model = &decoded.ir().model;
    assert_eq!(model.bodies.len(), 1, "one B-rep body");
    assert_eq!(model.bodies[0].kind, BodyKind::Solid);
    assert_eq!(model.faces.len(), 6);
    assert_eq!(model.edges.len(), 12);
    assert_eq!(model.coedges.len(), 24);
    assert!(model.surfaces.iter().all(|surface| matches!(
        surface.geometry,
        cadmpeg_ir::geometry::SurfaceGeometry::Solved(
            cadmpeg_ir::geometry::SolvedSurfaceGeometry::Plane(_)
        )
    )));
    assert!(
        model
            .coedges
            .iter()
            .all(|coedge| coedge.radial_next != coedge.id)
    );
    let volume = decoded_volume(model);
    assert!((volume - 6000.0).abs() < 1e-6, "volume {volume}");
}

#[test]
fn planar_sheet_brep_round_trips_as_an_open_sheet() {
    let (bytes, summary) = encode_scene(&[], &[sheet_brep()]).expect("sheet B-rep encodes");
    assert_eq!(summary.breps_written, 1);
    assert!(summary.warnings.is_empty());
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("archive decodes");
    let model = &decoded.ir().model;
    assert_eq!(model.bodies.len(), 1);
    assert_eq!(model.bodies[0].kind, BodyKind::Sheet);
    assert_eq!(model.faces.len(), 4);
    assert_eq!(model.edges.len(), 12);
    assert_eq!(model.coedges.len(), 16);
    assert!(model.surfaces.iter().all(|surface| matches!(
        surface.geometry,
        cadmpeg_ir::geometry::SurfaceGeometry::Solved(
            cadmpeg_ir::geometry::SolvedSurfaceGeometry::Plane(_)
        )
    )));
}

#[test]
fn a_second_planar_brep_is_skipped_with_a_warning() {
    let (_, summary) =
        encode_scene(&[], &[box_brep(), box_brep()]).expect("one B-rep still encodes");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.breps_skipped, 1);
    assert_eq!(summary.warnings.len(), 1);
    assert!(summary.warnings[0].contains("複数"));
}

#[test]
fn planar_brep_encoding_is_byte_identical_across_calls() {
    let first = encode_scene(&[], &[box_brep()]).expect("first encode");
    let second = encode_scene(&[], &[box_brep()]).expect("second encode");
    assert_eq!(first.0, second.0);
}

#[test]
fn mixed_mesh_and_planar_brep_report_both_counts_and_skip_a_curved_brep() {
    let (bytes, summary) =
        encode_scene(&[cube()], &[box_brep(), curved_brep()]).expect("scene encodes");
    assert_eq!(summary.meshes_written, 1);
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.breps_skipped, 1);
    assert_eq!(summary.warnings.len(), 1);
    assert!(summary.warnings[0].contains("曲面"));
    assert!(summary.warnings[0].contains("メッシュには変換しません"));

    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("archive decodes");
    let model = &decoded.ir().model;
    assert_eq!(model.tessellations.len(), 1, "the mesh is still written");
    assert_eq!(model.bodies.len(), 1, "the planar B-rep is still written");
    assert_eq!(model.faces.len(), 6);
}

#[test]
fn tree_collects_breps_without_their_preview_meshes() {
    let tree = Tree::single(Value::Brep(box_brep()));
    assert!(meshes_from_trees(std::slice::from_ref(&tree)).is_empty());
    assert_eq!(breps_from_trees(std::slice::from_ref(&tree)).len(), 1);
}

#[test]
fn a_refused_brep_leaves_no_partial_file() {
    let directory = TempDir::new();
    let path = directory.file("curved.3dm");
    let error = write_scene(&path, &[], &[curved_brep()]).expect_err("curved B-rep is refused");
    assert!(error.contains("曲面"));
    assert!(!path.exists(), "a rejected B-rep must not create a file");
    let leftovers = fs::read_dir(&directory.0)
        .expect("read temporary directory")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".morphlet-")
        })
        .count();
    assert_eq!(leftovers, 0, "no staging file is left behind");
}
