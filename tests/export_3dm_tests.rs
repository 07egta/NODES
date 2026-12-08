//! Public round-trip checks for the Rhino `.3dm` mesh and planar B-rep export path.
use cadmpeg_codec_rhino::RhinoCodec;
use cadmpeg_ir::codec::write::target::TargetRequest;
use cadmpeg_ir::codec::write::{EncodeInput, Encoder};
use cadmpeg_ir::codec::{Codec, DecodeOptions};
use cadmpeg_ir::document::Model;
use cadmpeg_ir::geometry::analytic::PlaneSurface;
use cadmpeg_ir::geometry::{SolvedSurfaceGeometry, SurfaceGeometry};
use cadmpeg_ir::math::Point3;
use cadmpeg_ir::topology::{BodyKind, Sense};
use nodes::engine::Evaluator;
use nodes::export_3dm::{
    breps_from_trees, encode_meshes, encode_scene, meshes_from_trees, write_meshes, write_scene,
};
use nodes::import::{parse_3dm, parse_3dm_breps, read_brep_file};
use nodes::kernel_bridge::BrepValue;
use nodes::model::{Graph, Mesh, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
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

fn decoded_area(model: &Model) -> f64 {
    let mut area = 0.0;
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
            area += 0.5 * (pair[0] - origin).cross(pair[1] - origin).len();
        }
    }
    area
}

/// Re-encodes an exported archive with the legacy `PlaneSurface` carrier and no pcurves.
///
/// The current NODES planar B-rep reader still accepts only `PlaneSurface` faces, while the
/// exporter now writes native degree-1 NURBS planes so Rhino can keep the trim curves inside the
/// carrier domain. This helper keeps the old-reader regression covered without weakening the new
/// archive, and is removed once the separately assigned native planar NURBS import lands.
fn legacy_plane_archive(brep: &Arc<BrepValue>) -> Vec<u8> {
    let (bytes, _) = encode_scene(&[], std::slice::from_ref(brep)).expect("box B-rep encodes");
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("archive decodes");
    let (mut ir, _, _) = decoded.into_parts();
    for surface in &mut ir.model.surfaces {
        let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) = &surface.geometry else {
            panic!("the exporter writes a NURBS plane");
        };
        let p00 = nurbs.pole(0, 0).expect("lower-left pole").get();
        let p10 = nurbs
            .pole(nurbs.u_count() - 1, 0)
            .expect("lower-right pole")
            .get();
        let p01 = nurbs
            .pole(0, nurbs.v_count() - 1)
            .expect("upper-left pole")
            .get();
        let u_axis = Vec3::new(p10.x - p00.x, p10.y - p00.y, p10.z - p00.z);
        let v_axis = Vec3::new(p01.x - p00.x, p01.y - p00.y, p01.z - p00.z);
        let u_axis = u_axis / u_axis.len();
        let v_axis = v_axis / v_axis.len();
        let normal = u_axis.cross(v_axis);
        let plane = PlaneSurface::try_new(
            Point3::new(p00.x, p00.y, p00.z),
            cadmpeg_ir::math::Vector3::new(normal.x, normal.y, normal.z),
            cadmpeg_ir::math::Vector3::new(u_axis.x, u_axis.y, u_axis.z),
        )
        .expect("legacy plane");
        surface.geometry = SurfaceGeometry::Solved(SolvedSurfaceGeometry::Plane(plane));
        surface.source_object = None;
    }
    for curve in &mut ir.model.curves {
        curve.source_object = None;
    }
    ir.model.pcurves.clear();
    for coedge in &mut ir.model.coedges {
        coedge.pcurves.clear();
    }
    let plan = RhinoCodec
        .plan(
            EncodeInput::new(&ir, None),
            TargetRequest::Explicit("rhino:archive-70"),
        )
        .expect("legacy write plan");
    let mut encoded = Vec::new();
    plan.write_to(&mut encoded).expect("legacy archive encodes");
    encoded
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
        &surface.geometry,
        cadmpeg_ir::geometry::SurfaceGeometry::Solved(
            cadmpeg_ir::geometry::SolvedSurfaceGeometry::Nurbs(nurbs)
        ) if nurbs.u_degree() == 1 && nurbs.v_degree() == 1
    )));
    assert!(model.coedges.iter().all(|coedge| coedge.pcurves.len() == 1));
    assert_eq!(model.pcurves.len(), 24);
    assert!(
        model
            .coedges
            .iter()
            .all(|coedge| coedge.radial_next != coedge.id)
    );
    let area = decoded_area(model);
    assert!((area - 2200.0).abs() < 1e-6, "area {area}");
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
        &surface.geometry,
        cadmpeg_ir::geometry::SurfaceGeometry::Solved(
            cadmpeg_ir::geometry::SolvedSurfaceGeometry::Nurbs(nurbs)
        ) if nurbs.u_degree() == 1 && nurbs.v_degree() == 1
    )));
    assert!(model.coedges.iter().all(|coedge| coedge.pcurves.len() == 1));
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
fn native_nurbs_box_round_trips_through_the_planar_reader() {
    let (bytes, _) = encode_scene(&[], &[box_brep()]).expect("box B-rep encodes");
    let imported = parse_3dm_breps(&bytes, &|| false).expect("native NURBS box imports");
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].face_count(), 6);
    assert!(imported[0].is_closed());
    let volume = imported[0].volume().expect("closed volume");
    assert!((volume - 6000.0).abs() < 1e-6, "volume {volume}");
}

#[test]
fn planar_sheet_brep_imports_as_an_open_sheet() {
    let (bytes, _) = encode_scene(&[], &[sheet_brep()]).expect("sheet B-rep encodes");
    let imported = parse_3dm_breps(&bytes, &|| false).expect("planar sheet imports");
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].face_count(), 4);
    assert!(!imported[0].is_closed());
    assert!(imported[0].volume().is_none());
}

#[test]
fn planar_box_brep_reads_from_a_file_with_volume_6000() {
    let directory = TempDir::new();
    let archive = directory.file("box.3dm");
    write_scene(&archive, &[], &[box_brep()]).expect("box B-rep writes");
    let imported = read_brep_file(archive.to_str().expect("path"), &|| false)
        .expect("planar B-rep reads from the file");
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].face_count(), 6);
    assert!(imported[0].is_closed());
    let volume = imported[0].volume().expect("closed volume");
    assert!((volume - 6000.0).abs() < 1e-6, "volume {volume}");
}

#[test]
fn native_nurbs_plane_export_round_trips_as_one_closed_body() {
    let (bytes, _) = encode_scene(&[], &[box_brep()]).expect("box B-rep encodes");
    let imported = parse_3dm_breps(&bytes, &|| false).expect("native planar B-rep imports");
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].face_count(), 6);
    assert_eq!(imported[0].edge_count(), 12);
    assert!(imported[0].is_closed());
    let volume = imported[0].volume().expect("closed volume");
    assert!((volume - 6000.0).abs() < 1e-6, "volume {volume}");
    let area = nodes::kernel_ops::exact_area(&imported[0], &|| false).expect("area");
    assert!((area - 2200.0).abs() < 1e-6, "area {area}");
}

#[test]
fn a_legacy_plane_surface_archive_still_imports() {
    let bytes = legacy_plane_archive(&box_brep());
    let imported = parse_3dm_breps(&bytes, &|| false).expect("legacy planar B-rep imports");
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].face_count(), 6);
    assert!(imported[0].is_closed());
    let volume = imported[0].volume().expect("closed volume");
    assert!((volume - 6000.0).abs() < 1e-6, "volume {volume}");
}

#[test]
fn a_nurbs_brep_is_refused_with_a_japanese_warning_without_meshing() {
    let (bytes, _) = encode_scene(&[], &[box_brep()]).expect("box B-rep encodes");
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("archive decodes");
    let (mut ir, _, _) = decoded.into_parts();
    let index = ir
        .model
        .surfaces
        .iter()
        .position(|surface| {
            matches!(
                surface.geometry,
                SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(_))
            )
        })
        .expect("the exporter writes NURBS faces");
    let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) =
        &mut ir.model.surfaces[index].geometry
    else {
        unreachable!("just selected a NURBS surface");
    };
    let p00 = nurbs.pole(0, 0).expect("lower-left pole").get();
    let p10 = nurbs
        .pole(nurbs.u_count() - 1, 0)
        .expect("lower-right pole")
        .get();
    let p01 = nurbs
        .pole(0, nurbs.v_count() - 1)
        .expect("upper-left pole")
        .get();
    let u_axis = Vec3::new(p10.x - p00.x, p10.y - p00.y, p10.z - p00.z);
    let v_axis = Vec3::new(p01.x - p00.x, p01.y - p00.y, p01.z - p00.z);
    let u_axis = u_axis / u_axis.len();
    let v_axis = v_axis / v_axis.len();
    let offset = u_axis.cross(v_axis) * 0.0002;
    nurbs
        .try_map_control_points(|index, point| {
            if index != 3 {
                return Ok(point);
            }
            let raw = point.get();
            Ok::<_, std::convert::Infallible>(
                cadmpeg_ir::features::FinitePoint3::new(Point3::new(
                    raw.x + offset.x,
                    raw.y + offset.y,
                    raw.z + offset.z,
                ))
                .expect("finite bowed pole"),
            )
        })
        .expect("perturb one pole");
    for curve in &mut ir.model.curves {
        curve.source_object = None;
    }
    for surface in &mut ir.model.surfaces {
        surface.source_object = None;
    }
    let plan = RhinoCodec
        .plan(
            EncodeInput::new(&ir, None),
            TargetRequest::Explicit("rhino:archive-70"),
        )
        .expect("write plan");
    let mut encoded = Vec::new();
    plan.write_to(&mut encoded).expect("bowed B-rep encodes");

    let error = parse_3dm_breps(&encoded, &|| false).expect_err("a bowed face is refused");
    assert!(error.contains("平面でない面"), "{error}");
    assert!(error.contains("メッシュには変換しません"), "{error}");
}

#[test]
fn a_pre_cancelled_3dm_path_stops_before_touching_the_file_system() {
    let directory = TempDir::new();
    let missing = directory.file("missing.3dm");
    let error = read_brep_file(missing.to_str().expect("path"), &|| true)
        .expect_err("a pre-cancelled 3DM read stops");
    assert_eq!(error, "計算を停止しました。");
}

#[test]
fn cancelling_between_3dm_read_chunks_stops_before_decoding() {
    let directory = TempDir::new();
    let archive = directory.file("mid-read.3dm");
    // Four chunks of non-archive bytes: only the reader can produce the cancellation.
    fs::write(&archive, vec![0u8; 4 * 64 * 1024]).expect("write test file");
    let calls = std::cell::Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 4
    };
    let error = read_brep_file(archive.to_str().expect("path"), &stop)
        .expect_err("cancellation stops the read before the decoder");
    assert_eq!(error, "計算を停止しました。");
    assert_eq!(calls.get(), 4, "the reader checked cancellation per chunk");
}

#[test]
fn a_mesh_only_3dm_is_refused_by_the_brep_reader_with_a_japanese_error() {
    let (bytes, _) = encode_meshes(&[cube()]).expect("mesh encodes");
    let error = parse_3dm_breps(&bytes, &|| false).expect_err("mesh-only archive is refused");
    assert!(error.contains("メッシュのみ"), "{error}");
    assert!(error.contains("B-rep"), "{error}");
}

#[test]
fn a_bowed_nurbs_brep_imports_as_a_closed_body_without_meshing() {
    let (bytes, _) = encode_scene(&[], &[box_brep()]).expect("box B-rep encodes");
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("archive decodes");
    let (mut ir, _, _) = decoded.into_parts();
    let index = ir
        .model
        .surfaces
        .iter()
        .position(|surface| {
            matches!(
                surface.geometry,
                SurfaceGeometry::Solved(SolvedSurfaceGeometry::Plane(_))
            )
        })
        .expect("a plane");
    let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Plane(plane)) =
        &ir.model.surfaces[index].geometry
    else {
        panic!("a plane");
    };
    let origin = plane.origin().get();
    let normal = *plane.frame().axis().as_raw();
    let u_axis = *plane.frame().reference().as_raw();
    let v_axis = cadmpeg_ir::math::Vector3::new(
        normal.y * u_axis.z - normal.z * u_axis.y,
        normal.z * u_axis.x - normal.x * u_axis.z,
        normal.x * u_axis.y - normal.y * u_axis.x,
    );
    let mut limits = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    for point in &ir.model.points {
        let point = point.position().get();
        let delta = [point.x - origin.x, point.y - origin.y, point.z - origin.z];
        for (axis, direction) in [(0, u_axis), (1, v_axis)] {
            let value = delta[0] * direction.x + delta[1] * direction.y + delta[2] * direction.z;
            limits[axis][0] = limits[axis][0].min(value);
            limits[axis][1] = limits[axis][1].max(value);
        }
    }
    let at = |u: f64, v: f64| {
        Point3::new(
            origin.x + u * u_axis.x + v * v_axis.x,
            origin.y + u * u_axis.y + v * v_axis.y,
            origin.z + u * u_axis.z + v * v_axis.z,
        )
    };
    // Lift one pole slightly off the plane so this stays a genuinely non-planar NURBS face.
    // A truly flat degree-1 NURBS face is now read as its exact plane. The bow is small enough
    // that the writer's pcurve agreement check still accepts the fixture.
    let bow = 0.0002;
    let bowed = |u: f64, v: f64| {
        let base = at(u, v);
        Point3::new(
            base.x + bow * normal.x,
            base.y + bow * normal.y,
            base.z + bow * normal.z,
        )
    };
    let (u0, u1) = (limits[0][0], limits[0][1]);
    let (v0, v1) = (limits[1][0], limits[1][1]);
    let grid = NurbsPoleGrid::Polynomial {
        rows: vec![
            vec![
                FinitePoint3::new(at(u0, v0)).expect("finite"),
                FinitePoint3::new(at(u0, v1)).expect("finite"),
            ],
            vec![
                FinitePoint3::new(at(u1, v0)).expect("finite"),
                FinitePoint3::new(bowed(u1, v1)).expect("finite"),
            ],
        ],
    };
    let nurbs = NurbsSurface::new(
        NurbsSurfaceAxis::new(1, vec![u0, u0, u1, u1], false),
        NurbsSurfaceAxis::new(1, vec![v0, v0, v1, v1], false),
        grid,
        false,
    )
    .expect("NURBS plane patch");
    ir.model.surfaces[index].geometry =
        SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs));
    // The decoded archive keeps source-object associations that the writer will not copy.
    for curve in &mut ir.model.curves {
        curve.source_object = None;
    }
    for surface in &mut ir.model.surfaces {
        surface.source_object = None;
    }
    let plan = RhinoCodec
        .plan(
            EncodeInput::new(&ir, None),
            TargetRequest::Explicit("rhino:archive-70"),
        )
        .expect("write plan");
    let mut encoded = Vec::new();
    plan.write_to(&mut encoded).expect("NURBS B-rep encodes");

    let breps = parse_3dm_breps(&encoded, &|| false)
        .expect("a bowed NURBS face is now read as an exact curved B-rep");
    assert_eq!(breps.len(), 1);
    let brep = &breps[0];
    assert_eq!(brep.face_count(), 6);
    assert!(brep.is_closed(), "the bowed box stays a closed solid");
    assert!(brep.native_is_closed(), "the native shell is closed");
    assert!(
        !brep.body().is_mesh(),
        "the curved body is never replaced by a mesh"
    );
    assert!(
        !brep.preview().triangles.is_empty(),
        "the curved face is tessellated for display"
    );
}

#[test]
fn the_3dm_brep_import_node_is_registered_as_a_brep_file_reader() {
    use nodes::model::DataType;
    let spec = NodeKind::Exact3dmImport.spec();
    assert_eq!(spec.label, "3DM B-rep 読み込み");
    assert_eq!(spec.output, DataType::Brep);
    assert!(spec.inputs.is_empty());
    assert!(NodeKind::all().contains(&NodeKind::Exact3dmImport));
    assert!(nodes::nurbs_nodes::KINDS.contains(&NodeKind::Exact3dmImport));
    assert!(!nodes::graph_api::permitted(NodeKind::Exact3dmImport));
}

#[test]
fn the_3dm_brep_import_node_saves_reloads_and_evaluates() {
    let directory = TempDir::new();
    let archive = directory.file("box.3dm");
    write_scene(&archive, &[], &[box_brep()]).expect("box B-rep writes");

    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Exact3dmImport, [0., 0.]).expect("node");
    graph.node_mut(id).expect("node").script = archive.to_str().expect("path").to_owned();

    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    let tree = evaluation.outputs[&id].as_ref().expect("node evaluates");
    let values = &tree.branches[&vec![0]];
    let [Value::Brep(brep)] = values.as_slice() else {
        panic!("expected one B-rep, got {values:?}");
    };
    assert_eq!(brep.face_count(), 6);
    assert!(brep.is_closed());

    let project_path = directory.file("box.morph");
    persistence::save(&project_path, &Project::new("3DM B-rep", graph)).expect("project saves");
    let loaded = persistence::load(&project_path).expect("project loads");
    let node = loaded.graph.node(id).expect("import node reloads");
    assert_eq!(node.kind, NodeKind::Exact3dmImport);
    assert_eq!(node.script, archive.to_str().expect("path"));
    let evaluation = Evaluator::default().evaluate(&loaded.graph, &|| false);
    assert!(evaluation.outputs[&id].is_ok());
}

#[test]
fn a_mesh_only_3dm_is_a_japanese_error_on_the_node() {
    let directory = TempDir::new();
    let archive = directory.file("mesh.3dm");
    write_meshes(&archive, &[cube()]).expect("mesh writes");
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Exact3dmImport, [0., 0.]).expect("node");
    graph.node_mut(id).expect("node").script = archive.to_str().expect("path").to_owned();
    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    let error = evaluation.outputs[&id]
        .as_ref()
        .expect_err("a mesh-only file has no B-rep");
    assert!(error.contains("メッシュのみ"), "{error}");
}

#[test]
fn the_planar_body_builder_rebuilds_the_exported_box() {
    let source =
        solidcraft_kernel::box_solid(Vec3::ZERO, Vec3::new(10.0, 20.0, 30.0)).expect("box");
    let shells = source.export_planar_shells().expect("planar shell");
    let [shell] = shells.as_slice() else {
        panic!("one shell");
    };
    let input = solidcraft_kernel::PlanarBodyInput {
        vertices: shell
            .vertices
            .iter()
            .map(|vertex| vertex.position)
            .collect(),
        edges: shell
            .edges
            .iter()
            .map(|edge| solidcraft_kernel::PlanarBodyEdge {
                start: edge.start,
                end: edge.end,
            })
            .collect(),
        faces: shell
            .faces
            .iter()
            .map(|face| solidcraft_kernel::PlanarBodyFace {
                origin: face.plane.origin,
                normal: face.plane.normal,
                loops: face
                    .loops
                    .iter()
                    .map(|loop_| {
                        loop_
                            .coedges
                            .iter()
                            .map(|coedge| solidcraft_kernel::PlanarBodyCoedge {
                                edge: coedge.edge,
                                forward: coedge.forward,
                            })
                            .collect()
                    })
                    .collect(),
            })
            .collect(),
        closed: shell.closed,
    };
    let body = input.into_body().expect("planar box");
    assert_eq!(body.face_count(), 6);
    assert_eq!(body.edge_count(), 12);
    assert_eq!(body.vertex_count(), 8);
    let volume = solidcraft_kernel::measure_mass(&body)
        .expect("volume")
        .volume;
    assert!((volume - 6000.0).abs() < 1e-6, "volume {volume}");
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
