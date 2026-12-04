//! Rhino `.3dm` mesh export through cadmpeg.
//!
//! Only standalone triangle meshes are written. B-rep / NURBS export is not
//! part of this path yet, so callers must collect `Value::Mesh` items rather
//! than converting B-rep previews.
//!
//! Archives are written as `rhino:archive-70` (Rhino 7 compatible) in
//! millimetres. Tessellation identities are deterministic and contain no
//! timestamps, so exporting the same meshes twice produces identical bytes.

use crate::model::{Mesh, Tree, Value};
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

/// Rhino's native mesh count bound (`1 << 24`).
const MAX_RHINO_MESH_COUNT: usize = 1 << 24;
const TARGET: &str = "rhino:archive-70";
const NO_MESHES: &str = "3DM: 書き出せるメッシュがありません。B-rep の 3DM 書き出しは未対応です。";

/// Collects only `Value::Mesh` items from every branch of `trees`.
///
/// B-rep values are deliberately ignored: their previews are not the exact
/// geometry and this writer does not export B-rep yet.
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

/// Encodes `meshes` as a Rhino 7 (archive 70) `.3dm` byte stream.
///
/// Empty meshes are skipped and reported as Japanese warnings. If no mesh
/// remains, or any mesh contains non-finite coordinates or out-of-range
/// triangle indices, this returns a Japanese error.
pub fn encode_meshes(meshes: &[Mesh]) -> Result<(Vec<u8>, Vec<String>), String> {
    if meshes.is_empty() {
        return Err(NO_MESHES.into());
    }
    let mut ir = CadIr::empty();
    ir.tolerances = Tolerances::new(0.001, 1.0_f64.to_radians())
        .map_err(|error| format!("3DM: 許容差を設定できませんでした（{error}）。"))?;
    let mut warnings = Vec::new();
    let mut export_index = 0usize;
    for (source_index, mesh) in meshes.iter().enumerate() {
        if mesh.triangles.is_empty() {
            warnings.push(format!(
                "3DM: メッシュ {} は三角形がないため省略しました。",
                source_index + 1
            ));
            continue;
        }
        if mesh.vertices.is_empty() {
            return Err(invalid_indices(source_index));
        }
        if mesh.vertices.len() > MAX_RHINO_MESH_COUNT || mesh.triangles.len() > MAX_RHINO_MESH_COUNT
        {
            return Err(format!(
                "3DM: メッシュ {} の頂点数または三角形数が上限（{MAX_RHINO_MESH_COUNT}）を超えています。",
                source_index + 1
            ));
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
        let vertex_count = mesh.vertices.len();
        if mesh
            .triangles
            .iter()
            .any(|triangle| triangle.iter().any(|index| *index as usize >= vertex_count))
        {
            return Err(invalid_indices(source_index));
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
    }
    if ir.model.tessellations.is_empty() {
        return Err(NO_MESHES.into());
    }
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
    Ok((bytes, warnings))
}

/// Writes `meshes` to `path` atomically and returns the file size in bytes.
///
/// Encoding happens before staging, so a rejected mesh leaves no partial file.
/// `persistence::atomic_write` stages, flushes, syncs, and renames the result.
pub fn write_meshes(path: &Path, meshes: &[Mesh]) -> Result<u64, String> {
    let (bytes, _warnings) = encode_meshes(meshes)?;
    persistence::atomic_write(path, |file| file.write_all(&bytes))?;
    u64::try_from(bytes.len()).map_err(|_| "3DM: ファイルの大きさを表せませんでした。".to_string())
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
}
