//! Loading standalone 3DM mesh objects through cadmpeg's Rust Rhino codec.
use super::{
    BAD_NUMBER, CHECK_INTERVAL, INTERNAL, MAX_COORDINATE, MAX_IMPORT_BYTES, MIN_CROSS,
    TOO_MANY_TRIANGLES, TOO_MANY_VERTICES, check_import_size,
};
use crate::engine::{cancelled, cross, length, sub};
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use cadmpeg_codec_rhino::RhinoCodec;
use cadmpeg_core::decode::{DecodeDepth, DecodePolicy, ResourceLimits};
use cadmpeg_ir::codec::{Codec, DecodeOptions};
use cadmpeg_ir::document::{CadIr, Model};
use cadmpeg_ir::tessellation::Tessellation;
use std::io::Cursor;

const MAX_EXPANSION_BYTES: u64 = 128 * 1024 * 1024;
const MAX_RETAINED_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ENTITIES: u64 = 1_000_000;

/// Decodes one `.3dm` archive at geometry depth under the shared resource limits.
///
/// Both the mesh reader and the planar B-rep reader use this so they agree on what the file
/// contains and refuse the same malformed input.
pub(super) fn decode_3dm_archive(bytes: &[u8]) -> Result<CadIr, String> {
    check_import_size(bytes.len())?;
    let options = DecodeOptions {
        depth: DecodeDepth::Geometry,
        policy: DecodePolicy {
            limits: ResourceLimits {
                max_input_bytes: MAX_IMPORT_BYTES,
                max_decompressed_bytes_total: MAX_EXPANSION_BYTES,
                max_decompressed_bytes_per_expand: MAX_IMPORT_BYTES,
                max_retained_bytes: MAX_RETAINED_BYTES,
                max_entities: MAX_ENTITIES,
                ..ResourceLimits::service()
            },
            ..DecodePolicy::service()
        },
    };
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(bytes), &options)
        .map_err(|error| {
            let detail: String = error.to_string().chars().take(200).collect();
            format!(
                "3DM を読み込めませんでした。ファイルの形式とサイズを確認してください。 ({detail})"
            )
        })?;
    Ok(decoded.into_parts().0)
}

/// Refuses block definitions, which the mesh and B-rep readers do not expand.
pub(super) fn reject_blocks(model: &Model) -> Result<(), String> {
    if !model.occurrences.is_empty() || model.product_definitions.len() > 1 {
        Err("ブロックを含む 3DM です。Rhino 側でブロックを分解して保存してください。".into())
    } else {
        Ok(())
    }
}

/// The codec supplies millimetre positions, with quads already triangulated.
pub fn parse_3dm(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    check_import_size(bytes.len())?;
    cancelled(cancel)?;
    let ir = decode_3dm_archive(bytes)?;
    cancelled(cancel)?;
    let model = &ir.model;
    reject_blocks(model)?;
    let mut mesh = Mesh::default();
    for tessellation in &model.tessellations {
        cancelled(cancel)?;
        if tessellation.body.is_none() && tessellation.faces.is_empty() {
            append_mesh(&mut mesh, tessellation, cancel)?;
        }
    }
    if mesh.triangles.is_empty() {
        return Err(
            "3DM に読み込めるメッシュがありません。曲面や立体はメッシュに変換して保存してください。"
                .into(),
        );
    }
    cancelled(cancel)?;
    Ok(mesh)
}

fn append_mesh(
    mesh: &mut Mesh,
    tessellation: &Tessellation,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    if tessellation.triangle_count() == 0 {
        return Ok(());
    }
    if tessellation.vertex_count() > MAX_VERTICES - mesh.vertices.len() {
        return Err(TOO_MANY_VERTICES.into());
    }
    if tessellation.triangle_count() > MAX_TRIANGLES - mesh.triangles.len() {
        return Err(TOO_MANY_TRIANGLES.into());
    }
    let base = u32::try_from(mesh.vertices.len()).map_err(|_| INTERNAL)?;
    let start = mesh.vertices.len();
    let vertices = tessellation.vertices();
    for chunk in vertices.chunks(CHECK_INTERVAL) {
        cancelled(cancel)?;
        for point in chunk {
            let xyz = <[f64; 3]>::from(point.get());
            if xyz
                .iter()
                .any(|x| !x.is_finite() || x.abs() > MAX_COORDINATE)
            {
                return Err(BAD_NUMBER.into());
            }
            mesh.vertices.push(xyz);
        }
    }
    let local = &mesh.vertices[start..];
    let triangles = tessellation.triangles();
    for chunk in triangles.chunks(CHECK_INTERVAL) {
        cancelled(cancel)?;
        for &triangle in chunk {
            let [Some(a), Some(b), Some(c)] = triangle.map(|index| local.get(index as usize))
            else {
                return Err("3DM の面に無効な頂点番号があります。".into());
            };
            if length(cross(sub(*b, *a), sub(*c, *a))) < MIN_CROSS {
                return Err("3DM のメッシュに面積がゼロの面があります。".into());
            }
            mesh.triangles.push(triangle.map(|index| index + base));
        }
    }
    Ok(())
}
