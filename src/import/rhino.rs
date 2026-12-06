//! Loading standalone 3DM mesh objects through cadmpeg's Rust Rhino codec.
use super::{
    BAD_NUMBER, CHECK_INTERVAL, INTERNAL, MAX_COORDINATE, MAX_IMPORT_BYTES, MIN_CROSS,
    TOO_MANY_TRIANGLES, TOO_MANY_VERTICES, check_import_size,
};
use crate::engine::{cancelled, cross, length, sub};
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use cadmpeg_codec_rhino::RhinoCodec;
use cadmpeg_core::CodecError;
use cadmpeg_core::decode::{DecodeDepth, DecodePolicy, ResourceLimits};
use cadmpeg_ir::codec::{Codec, DecodeFailure, DecodeOptions};
use cadmpeg_ir::document::{CadIr, Model};
use cadmpeg_ir::tessellation::Tessellation;
use std::io::Cursor;

const MAX_EXPANSION_BYTES: u64 = 128 * 1024 * 1024;
const MAX_RETAINED_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ENTITIES: u64 = 1_000_000;

const RHINO_3DM_MAGIC: &[u8] = b"3D Geometry File Format ";
const RHINO9_ARCHIVE_VERSION: u64 = 90;
const RHINO_HEADER_SEARCH_BYTES: usize = 33_554_432;
const RHINO9_ARCHIVE_GUIDANCE: &str = "Rhino 9 のネイティブ 3DM（archive 90）を検出しました。現在の NODES は、この形式に含まれる新しいテーブル（セクション スタイルなど）をまだ読み取れません。Rhino の「名前を付けて保存」で「Rhino 8 互換ファイル（archive 80）」を選んで保存し直してから読み込んでください。archive 80 に保存し直しても、対応しているジオメトリの範囲は別問題で、平面 B-rep 以外の曲面や NURBS などは読み込めません。";

/// Returns whether the bytes carry a genuine Rhino archive-90 header.
///
/// This mirrors the codec's start-section grammar: the magic may be preceded by
/// an application block, and the version word is right-justified decimal text.
/// It is only consulted after the codec has already rejected the file.
fn has_rhino9_archive_header(bytes: &[u8]) -> bool {
    let search_end = bytes
        .len()
        .min(RHINO_HEADER_SEARCH_BYTES.saturating_add(RHINO_3DM_MAGIC.len()));
    let Some(start) = bytes[..search_end]
        .windows(RHINO_3DM_MAGIC.len())
        .position(|window| window == RHINO_3DM_MAGIC)
    else {
        return false;
    };
    let Some(header) = bytes.get(start..).and_then(|rest| rest.get(..32)) else {
        return false;
    };
    if header[..RHINO_3DM_MAGIC.len()] != *RHINO_3DM_MAGIC {
        return false;
    }
    let version = &header[RHINO_3DM_MAGIC.len()..];
    let Some(first_digit) = version.iter().position(|byte| byte.is_ascii_digit()) else {
        return false;
    };
    if version[..first_digit].iter().any(|byte| *byte != b' ') {
        return false;
    }
    let digits = &version[first_digit..];
    if digits.is_empty() || digits.iter().any(|byte| !byte.is_ascii_digit()) {
        return false;
    }
    std::str::from_utf8(digits)
        .ok()
        .and_then(|word| word.parse::<u64>().ok())
        == Some(RHINO9_ARCHIVE_VERSION)
}

/// Returns whether a codec error is an archive-content rejection rather than a
/// resource, I/O, or truncation status. Only these rejections get Rhino 9
/// guidance; size, cancellation-adjacent, and damaged-file statuses keep their
/// existing messages.
fn is_rhino9_archive_rejection(error: &DecodeFailure) -> bool {
    let DecodeFailure::Codec(error) = error else {
        return false;
    };
    matches!(
        error,
        CodecError::Malformed(_)
            | CodecError::NotImplemented(_)
            | CodecError::UnsupportedDialect { .. }
    )
}

/// Formats the ordinary 3DM decode error, preserving the existing truncation.
fn ordinary_3dm_decode_error(error: &DecodeFailure) -> String {
    let detail: String = error.to_string().chars().take(200).collect();
    format!("3DM を読み込めませんでした。ファイルの形式とサイズを確認してください。 ({detail})")
}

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
            if has_rhino9_archive_header(bytes) && is_rhino9_archive_rejection(&error) {
                format!("{RHINO9_ARCHIVE_GUIDANCE} 詳細: {error}")
            } else {
                ordinary_3dm_decode_error(&error)
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use cadmpeg_core::decode::{ResourceDimension, ResourceLimit};

    /// A genuine Rhino start section followed by the first unsupported V9
    /// table (`TCODE_SECTION_STYLE_TABLE`, 0x10000027). The codec rejects this
    /// before any geometry is read, which is the archive-90 failure this
    /// diagnostic message describes.
    fn rejected_archive(version: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(RHINO_3DM_MAGIC);
        bytes.extend_from_slice(format!("{version:>8}").as_bytes());
        bytes.extend_from_slice(&0x1000_0027u32.to_le_bytes());
        bytes.extend_from_slice(&12i64.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 12]);
        bytes
    }

    #[test]
    fn archive90_rejection_gets_rhino9_guidance_and_raw_detail() {
        let error = decode_3dm_archive(&rejected_archive(90))
            .expect_err("the pinned codec rejects the V9-only table");
        assert!(error.contains("Rhino 9"));
        assert!(error.contains("archive 90"));
        assert!(error.contains("Rhino 8 互換"));
        assert!(error.contains("平面 B-rep"));
        assert!(
            error.contains("expected table or EOF at offset 32"),
            "raw codec detail must survive: {error}"
        );
    }

    #[test]
    fn archive70_and_80_rejections_keep_the_existing_error() {
        for version in [70, 80] {
            let error = decode_3dm_archive(&rejected_archive(version))
                .expect_err("the synthetic archive is still malformed");
            assert!(error.starts_with("3DM を読み込めませんでした。"));
            assert!(!error.contains("Rhino 9"));
            assert!(error.contains("expected table or EOF at offset 32"));
        }
    }

    #[test]
    fn non_3dm_input_keeps_the_existing_error() {
        let error = decode_3dm_archive(b"not a mesh").expect_err("not a 3DM file");
        assert!(error.starts_with("3DM を読み込めませんでした。"));
        assert!(!error.contains("Rhino 9"));
    }

    #[test]
    fn resource_limit_is_not_reported_as_rhino9_guidance() {
        let error = DecodeFailure::Codec(CodecError::ResourceLimit(
            ResourceLimit::allocation_failed(ResourceDimension::InputBytes, 1, 2, "test"),
        ));
        assert!(!is_rhino9_archive_rejection(&error));
        assert!(ordinary_3dm_decode_error(&error).starts_with("3DM を読み込めませんでした。"));
    }

    #[test]
    fn header_detection_requires_a_genuine_archive90_word() {
        assert!(has_rhino9_archive_header(&rejected_archive(90)));
        assert!(!has_rhino9_archive_header(&rejected_archive(80)));
        assert!(!has_rhino9_archive_header(&rejected_archive(91)));

        let mut with_application_block = vec![0u8; 16];
        with_application_block.extend_from_slice(&rejected_archive(90));
        assert!(has_rhino9_archive_header(&with_application_block));
    }

    /// Fixture provenance: generated by Rhino 9.0.26300.09401 with
    /// `Rhino.FileIO.File3dm.Write(path, 9)`. The fixture is not committed; set
    /// `NODES_RHINO9_FIXTURE` to the local archive-90 path to run this check.
    /// See issue #261 for the archive-90 container diagnosis.
    #[test]
    #[ignore = "requires a local Rhino 9 archive-90 fixture; set NODES_RHINO9_FIXTURE"]
    fn native_archive90_fixture_gets_rhino9_guidance() {
        let path = std::env::var("NODES_RHINO9_FIXTURE")
            .expect("set NODES_RHINO9_FIXTURE to a genuine Rhino 9 archive-90 file");
        let bytes = std::fs::read(path).expect("read the local archive-90 fixture");
        let error = decode_3dm_archive(&bytes)
            .expect_err("the pinned codec rejects the Rhino 9 native archive");
        assert!(error.contains("Rhino 9"));
        assert!(error.contains("archive 90"));
        assert!(error.contains("Rhino 8 互換"));
        assert!(
            error.contains("expected table or EOF at offset"),
            "raw codec detail must survive: {error}"
        );
    }
}
