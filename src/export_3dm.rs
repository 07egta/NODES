//! Rhino `.3dm` export through cadmpeg.
//!
//! Standalone triangle meshes and one planar B-rep body are written. A B-rep with a curved
//! face or edge, or with more than one shell, is refused with a Japanese warning; its display
//! mesh is never written in its place. One archive holds at most one B-rep body because that is
//! the scope this first B-rep path supports, and further B-rep values are skipped with a
//! warning.
//!
//! Archives are written as `rhino:archive-70` (Rhino 7 compatible) in millimetres. Tessellation
//! and B-rep identities are deterministic and contain no timestamps, so exporting the same
//! values twice produces identical bytes.

mod brep;

use crate::engine::{cross, length, sub};
use crate::kernel_bridge::BrepValue;
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh, Tree, Value};
use crate::persistence;
use cadmpeg_codec_rhino::RhinoCodec;
use cadmpeg_ir::codec::write::target::TargetRequest;
use cadmpeg_ir::codec::write::{EncodeInput, Encoder};
use cadmpeg_ir::document::CadIr;
use cadmpeg_ir::math::Point3;
use cadmpeg_ir::report::Severity;
use cadmpeg_ir::tessellation::{Tessellation, TessellationId, TessellationMesh};
use cadmpeg_ir::units::Tolerances;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

/// Match the standalone 3DM reader's coordinate and face-area admission limits.
/// Keep these local to 3DM rather than changing the shared import policy.
const MAX_COORDINATE: f64 = 1.0e9;
const MIN_CROSS: f64 = 1.0e-12;
const TARGET: &str = "rhino:archive-70";
const NO_MESHES: &str =
    "3DM: 書き出せるメッシュがありません。B-rep の 3DM 書き出しは平面 B-rep のみ対応です。";
const NO_GEOMETRY: &str = "3DM: 書き出せるメッシュまたは平面 B-rep がありません。曲面・NURBS の B-rep と複数の B-rep は未対応です。";

/// What one 3DM write put into the archive and what it skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Export3dmSummary {
    pub meshes_written: usize,
    pub meshes_skipped: usize,
    pub breps_written: usize,
    pub breps_skipped: usize,
    pub warnings: Vec<String>,
}

impl Export3dmSummary {
    /// Items actually written (meshes plus B-rep bodies).
    pub fn total_written(&self) -> usize {
        self.meshes_written + self.breps_written
    }
}

/// Collects only `Value::Mesh` items from every branch of `trees`.
///
/// B-rep values are deliberately ignored here; [`breps_from_trees`] collects those separately.
pub fn meshes_from_trees(trees: &[Tree]) -> Vec<Mesh> {
    trees
        .iter()
        .flat_map(|tree| tree.branches.values())
        .flatten()
        .filter_map(|value| match value {
            Value::Mesh(mesh) => Some(mesh.as_ref().clone()),
            _ => None,
        })
        .collect()
}

/// Collects exact `Value::Brep` items from every branch of `trees`, in tree order.
///
/// The values keep their exact topology; their preview meshes are never used by the export.
pub fn breps_from_trees(trees: &[Tree]) -> Vec<Arc<BrepValue>> {
    trees
        .iter()
        .flat_map(|tree| tree.branches.values())
        .flatten()
        .filter_map(|value| match value {
            Value::Brep(brep) => Some(brep.clone()),
            _ => None,
        })
        .collect()
}

/// Encodes `meshes` as a Rhino 7 (archive 70) `.3dm` byte stream.
///
/// Empty meshes are skipped and reported as Japanese warnings. If no mesh remains, or any mesh
/// contains non-finite coordinates or out-of-range triangle indices, this returns a Japanese
/// error.
pub fn encode_meshes(meshes: &[Mesh]) -> Result<(Vec<u8>, Vec<String>), String> {
    if meshes.is_empty() {
        return Err(NO_MESHES.into());
    }
    let (bytes, summary) = encode_scene(meshes, &[])?;
    Ok((bytes, summary.warnings))
}

/// Encodes meshes and planar B-rep bodies as one Rhino 7 (archive 70) byte stream.
///
/// All non-empty valid meshes are written. At most one planar B-rep body is written (the first
/// one that is a single planar shell); other B-rep values, including curved/NURBS bodies and
/// bodies with several shells, are skipped and reported in [`Export3dmSummary::warnings`].
/// A B-rep is never replaced with its preview mesh.
pub fn encode_scene(
    meshes: &[Mesh],
    breps: &[Arc<BrepValue>],
) -> Result<(Vec<u8>, Export3dmSummary), String> {
    let mut ir = new_ir()?;
    let mut summary = Export3dmSummary::default();
    append_meshes(&mut ir, meshes, &mut summary)?;
    for (index, brep) in breps.iter().enumerate() {
        match brep::planar_brep(brep, index) {
            Ok(_local) if summary.breps_written >= 1 => {
                summary.breps_skipped += 1;
                summary.warnings.push(format!(
                    "3DM: B-rep {} は複数の B-rep 同時書き出しに未対応のため省略しました。",
                    index + 1
                ));
            }
            Ok(local) => {
                merge(&mut ir, local);
                summary.breps_written += 1;
            }
            Err(reason) => {
                summary.breps_skipped += 1;
                summary.warnings.push(format!(
                    "3DM: B-rep {} は{reason}。メッシュには変換しません。",
                    index + 1
                ));
            }
        }
    }
    if summary.total_written() == 0 {
        let mut error = if breps.is_empty() {
            NO_MESHES.to_string()
        } else {
            NO_GEOMETRY.to_string()
        };
        if !summary.warnings.is_empty() {
            error.push(' ');
            error.push_str(&summary.warnings.join(" "));
        }
        return Err(error);
    }
    let bytes = finish(ir, &mut summary.warnings)?;
    Ok((bytes, summary))
}

/// Writes `meshes` to `path` atomically and returns the file size in bytes.
///
/// Encoding happens before staging, so a rejected mesh leaves no partial file.
/// This size-only API refuses an export with warnings rather than discarding them.
/// Use `write_scene` to explicitly inspect partial-export warnings.
/// `persistence::atomic_write` stages, flushes, syncs, and renames the result.
pub fn write_meshes(path: &Path, meshes: &[Mesh]) -> Result<u64, String> {
    let (bytes, warnings) = encode_meshes(meshes)?;
    if !warnings.is_empty() {
        return Err(format!(
            "3DM: 書き出しを中止しました。{}",
            warnings.join(" ")
        ));
    }
    persistence::atomic_write(path, |file| file.write_all(&bytes))?;
    u64::try_from(bytes.len()).map_err(|_| "3DM: ファイルの大きさを表せませんでした。".to_string())
}

/// Writes meshes and planar B-rep bodies to `path` atomically.
///
/// Returns the file size in bytes and what was written or skipped. Encoding happens before
/// staging, so a rejected scene leaves no partial file.
pub fn write_scene(
    path: &Path,
    meshes: &[Mesh],
    breps: &[Arc<BrepValue>],
) -> Result<(u64, Export3dmSummary), String> {
    let (bytes, summary) = encode_scene(meshes, breps)?;
    persistence::atomic_write(path, |file| file.write_all(&bytes))?;
    let size = u64::try_from(bytes.len())
        .map_err(|_| "3DM: ファイルの大きさを表せませんでした。".to_string())?;
    Ok((size, summary))
}

fn new_ir() -> Result<CadIr, String> {
    let mut ir = CadIr::empty();
    ir.tolerances = Tolerances::new(0.001, 1.0_f64.to_radians())
        .map_err(|error| format!("3DM: 許容差を設定できませんでした（{error}）。"))?;
    Ok(ir)
}

fn append_meshes(
    ir: &mut CadIr,
    meshes: &[Mesh],
    summary: &mut Export3dmSummary,
) -> Result<(), String> {
    check_mesh_import_counts(meshes)?;
    let mut export_index = 0usize;
    for (source_index, mesh) in meshes.iter().enumerate() {
        if mesh.triangles.is_empty() {
            summary.meshes_skipped += 1;
            summary.warnings.push(format!(
                "3DM: メッシュ {} は三角形がないため省略しました。",
                source_index + 1
            ));
            continue;
        }
        if mesh.vertices.is_empty() {
            return Err(invalid_indices(source_index));
        }
        if mesh
            .vertices
            .iter()
            .any(|point| point.iter().any(|value| !value.is_finite()))
        {
            return Err(format!(
                "3DM: メッシュ {} の座標に有限でない値があります。",
                source_index + 1
            ));
        }
        if mesh
            .vertices
            .iter()
            .any(|point| point.iter().any(|value| value.abs() > MAX_COORDINATE))
        {
            return Err(format!(
                "3DM: メッシュ {} の座標が読み込み上限（±{MAX_COORDINATE} mm）を超えています。",
                source_index + 1
            ));
        }
        for (face_index, triangle) in mesh.triangles.iter().enumerate() {
            let [Some(a), Some(b), Some(c)] =
                triangle.map(|index| mesh.vertices.get(index as usize))
            else {
                return Err(invalid_indices(source_index));
            };
            if length(cross(sub(*b, *a), sub(*c, *a))) < MIN_CROSS {
                return Err(format!(
                    "3DM: メッシュ {} の三角形 {} は面積がゼロまたは許容値未満です。",
                    source_index + 1,
                    face_index + 1
                ));
            }
        }
        let vertices = mesh
            .vertices
            .iter()
            .map(|point| Point3::new(point[0], point[1], point[2]))
            .collect();
        let lanes = TessellationMesh::from_list_lanes(vertices, mesh.triangles.clone(), None)
            .map_err(|error| format!("3DM: メッシュを変換できませんでした（{error}）。"))?;
        let id = TessellationId::mint(format!("nodes:export:tessellation#{export_index}"))
            .map_err(|error| format!("3DM: メッシュの識別子を作れませんでした（{error}）。"))?;
        let tessellation = Tessellation::new(id, lanes, Vec::new())
            .map_err(|error| format!("3DM: メッシュを検証できませんでした（{error}）。"))?;
        ir.model.tessellations.push(tessellation);
        export_index += 1;
        summary.meshes_written += 1;
    }
    Ok(())
}

/// The reader concatenates standalone meshes into one Mesh. Check its aggregate limits
/// before allocating codec geometry; a per-object native Rhino limit is insufficient.
fn check_mesh_import_counts(meshes: &[Mesh]) -> Result<(), String> {
    let mut vertices = 0usize;
    let mut triangles = 0usize;
    for mesh in meshes.iter().filter(|mesh| !mesh.triangles.is_empty()) {
        vertices = vertices.saturating_add(mesh.vertices.len());
        triangles = triangles.saturating_add(mesh.triangles.len());
        if vertices > MAX_VERTICES || triangles > MAX_TRIANGLES {
            return Err(format!(
                "3DM: メッシュの合計が読み込み上限（頂点 {MAX_VERTICES}、三角形 {MAX_TRIANGLES}）を超えています。形状を分けて保存してください。"
            ));
        }
    }
    Ok(())
}

fn merge(ir: &mut CadIr, mut local: CadIr) {
    ir.model.bodies.append(&mut local.model.bodies);
    ir.model.regions.append(&mut local.model.regions);
    ir.model.shells.append(&mut local.model.shells);
    ir.model.faces.append(&mut local.model.faces);
    ir.model.loops.append(&mut local.model.loops);
    ir.model.coedges.append(&mut local.model.coedges);
    ir.model.edges.append(&mut local.model.edges);
    ir.model.vertices.append(&mut local.model.vertices);
    ir.model.points.append(&mut local.model.points);
    ir.model.surfaces.append(&mut local.model.surfaces);
    ir.model.curves.append(&mut local.model.curves);
    ir.model.pcurves.append(&mut local.model.pcurves);
}

fn finish(ir: CadIr, warnings: &mut Vec<String>) -> Result<Vec<u8>, String> {
    let plan = RhinoCodec
        .plan(EncodeInput::new(&ir, None), TargetRequest::Explicit(TARGET))
        .map_err(|error| format!("3DM: 書き出しを準備できませんでした（{error}）。"))?;
    let mut bytes = Vec::new();
    let report = plan
        .write_to(&mut bytes)
        .map_err(|error| format!("3DM: 書き出しに失敗しました（{error}）。"))?;
    if let Some(loss) = report
        .losses
        .iter()
        .find(|loss| loss.severity >= Severity::Error)
    {
        return Err(format!("3DM: 書き出しを中止しました（{}）。", loss.message));
    }
    warnings.extend(
        report
            .losses
            .iter()
            .filter(|loss| loss.severity >= Severity::Warning)
            .map(|loss| format!("3DM: {}", loss.message)),
    );
    Ok(bytes)
}

fn invalid_indices(source_index: usize) -> String {
    format!(
        "3DM: メッシュ {} の三角形が範囲外の頂点番号を含んでいます。",
        source_index + 1
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadmpeg_ir::codec::{Codec, DecodeOptions};
    use std::io::Cursor;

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

    fn box_brep() -> Arc<BrepValue> {
        let body = solidcraft_kernel::box_solid(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::new(10.0, 20.0, 30.0),
        )
        .expect("box");
        Arc::new(BrepValue::new(body, &|| false).expect("B-rep"))
    }

    #[test]
    fn cube_round_trips_through_rhino_archive_70() {
        let (bytes, warnings) = encode_meshes(&[cube()]).expect("cube encodes");
        assert!(warnings.is_empty());
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
            .expect("archive decodes");
        assert_eq!(decoded.ir().model.tessellations.len(), 1);
        let tessellation = &decoded.ir().model.tessellations[0];
        assert_eq!(tessellation.vertex_count(), 8);
        assert_eq!(tessellation.triangle_count(), 12);
        for (actual, expected) in tessellation.vertices().iter().zip(cube().vertices) {
            let actual = <[f64; 3]>::from(actual.get());
            for (a, e) in actual.into_iter().zip(expected) {
                assert!((a - e).abs() <= 1.0e-9, "vertex {a} != {e}");
            }
        }
    }

    #[test]
    fn encoding_is_byte_identical_across_calls() {
        let first = encode_meshes(&[cube()]).expect("first encode");
        let second = encode_meshes(&[cube()]).expect("second encode");
        assert_eq!(first.0, second.0);
    }

    #[test]
    fn empty_list_is_a_japanese_error() {
        let error = encode_meshes(&[]).expect_err("empty list is refused");
        assert!(error.contains("書き出せるメッシュがありません"));
        assert!(error.contains("B-rep"));
    }

    #[test]
    fn empty_meshes_are_skipped_with_a_japanese_warning() {
        let (_, warnings) = encode_meshes(&[Mesh::default(), cube()]).expect("cube encodes");
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("省略しました"));
    }

    #[test]
    fn non_finite_coordinates_are_a_japanese_error() {
        let mut mesh = cube();
        mesh.vertices[0][2] = f64::INFINITY;
        let error = encode_meshes(&[mesh]).expect_err("non-finite is refused");
        assert!(error.contains("有限でない値"));
    }

    #[test]
    fn out_of_range_indices_are_a_japanese_error() {
        let mut mesh = cube();
        mesh.triangles[0] = [0, 1, 8];
        let error = encode_meshes(&[mesh]).expect_err("bad index is refused");
        assert!(error.contains("範囲外の頂点番号"));
    }

    #[test]
    fn planar_box_brep_round_trips_as_a_solid() {
        let (bytes, summary) = encode_scene(&[], &[box_brep()]).expect("box B-rep encodes");
        assert_eq!(summary.breps_written, 1);
        assert!(summary.warnings.is_empty());
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
            .expect("archive decodes");
        let model = &decoded.ir().model;
        assert_eq!(model.bodies.len(), 1);
        assert_eq!(model.bodies[0].kind, cadmpeg_ir::topology::BodyKind::Solid);
        assert_eq!(model.faces.len(), 6);
        assert_eq!(model.edges.len(), 12);
        assert_eq!(model.coedges.len(), 24);
        assert_eq!(model.pcurves.len(), 24);
        assert!(model.surfaces.iter().all(|surface| matches!(
            &surface.geometry,
            cadmpeg_ir::geometry::SurfaceGeometry::Solved(
                cadmpeg_ir::geometry::SolvedSurfaceGeometry::Nurbs(nurbs)
            ) if nurbs.u_degree() == 1 && nurbs.v_degree() == 1
        )));
        assert!(model.coedges.iter().all(|coedge| coedge.pcurves.len() == 1));
        let volume = decoded_volume(model);
        assert!((volume - 6000.0).abs() < 1e-6, "volume {volume}");
    }

    #[test]
    fn planar_brep_encoding_is_byte_identical_across_calls() {
        let first = encode_scene(&[], &[box_brep()]).expect("first encode");
        let second = encode_scene(&[], &[box_brep()]).expect("second encode");
        assert_eq!(first.0, second.0);
    }

    #[test]
    fn mixed_mesh_and_planar_brep_report_both_counts_and_skip_a_curved_brep() {
        let curved = solidcraft_kernel::cylinder(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::Z,
            5.0,
            20.0,
        )
        .expect("cylinder");
        let curved = Arc::new(BrepValue::new(curved, &|| false).expect("B-rep"));
        let (bytes, summary) =
            encode_scene(&[cube()], &[box_brep(), curved]).expect("scene encodes");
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
        assert_eq!(model.tessellations.len(), 1);
        assert_eq!(model.bodies.len(), 1);
        assert_eq!(model.faces.len(), 6);
    }

    #[test]
    fn a_curved_brep_alone_is_refused_with_a_japanese_warning() {
        let curved = solidcraft_kernel::cylinder(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::Z,
            5.0,
            20.0,
        )
        .expect("cylinder");
        let curved = Arc::new(BrepValue::new(curved, &|| false).expect("B-rep"));
        let error = encode_scene(&[], &[curved]).expect_err("curved B-rep is refused");
        assert!(error.contains("曲面"));
        assert!(error.contains("メッシュには変換しません"));
    }

    fn decoded_volume(model: &cadmpeg_ir::document::Model) -> f64 {
        use cadmpeg_ir::topology::Sense;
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
                .map(|point| point.position().get())
                .collect::<Vec<_>>();
            let Some(origin) = ring.first().copied() else {
                continue;
            };
            let origin = cadmpeg_ir::math::Vector3::new(origin.x, origin.y, origin.z);
            for pair in ring[1..].windows(2) {
                volume6 += origin.dot(cadmpeg_ir::math::Vector3::new(
                    pair[0].y * pair[1].z - pair[0].z * pair[1].y,
                    pair[0].z * pair[1].x - pair[0].x * pair[1].z,
                    pair[0].x * pair[1].y - pair[0].y * pair[1].x,
                ));
            }
        }
        volume6 / 6.0
    }
}
