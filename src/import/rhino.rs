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
const RHINO9_ARCHIVE_GUIDANCE: &str = "Rhino 9 のネイティブ 3DM（archive 90）を検出しました。現在の NODES は、この形式に含まれる新しいテーブル（セクション スタイルなど）をまだ読み取れません。形式の回避策として、Rhino の「名前を付けて保存」で「Rhino 8 互換ファイル（archive 80）」を選んで別名で保存し、そのコピーを読み込んでください。これは形式を変える回避策であり、archive 80 に保存し直しても、NODES が読み込めるジオメトリの範囲を保証するものではありません。";
const RHINO9_NONEMPTY_V9_DATA_GUIDANCE: &str = "この Rhino 9 ファイルには、セクション スタイルやマークアップなど、NODES がまだ読み取れない V9 データが含まれています。元ファイルには手を加えず、Rhino 8 互換形式で別名のコピーを保存して読み込んでください。";
const RHINO9_UNSUPPORTED_TABLE_TYPES: [u32; 3] = [0x1000_0027, 0x1000_0028, 0x1000_0029];

/// Returns the absolute start of a genuine Rhino archive-90 header.
///
/// This mirrors the codec's start-section grammar: the magic may be preceded by
/// an application block, and the version word is right-justified decimal text.
fn rhino9_header_start(bytes: &[u8]) -> Option<usize> {
    let search_end = bytes
        .len()
        .min(RHINO_HEADER_SEARCH_BYTES.saturating_add(RHINO_3DM_MAGIC.len()));
    let start = bytes[..search_end]
        .windows(RHINO_3DM_MAGIC.len())
        .position(|window| window == RHINO_3DM_MAGIC)?;
    let header = bytes.get(start..).and_then(|rest| rest.get(..32))?;
    if header[..RHINO_3DM_MAGIC.len()] != *RHINO_3DM_MAGIC {
        return None;
    }
    let version = &header[RHINO_3DM_MAGIC.len()..];
    let first_digit = version.iter().position(|byte| byte.is_ascii_digit())?;
    if version[..first_digit].iter().any(|byte| *byte != b' ') {
        return None;
    }
    let digits = &version[first_digit..];
    if digits.is_empty() || digits.iter().any(|byte| !byte.is_ascii_digit()) {
        return None;
    }
    (std::str::from_utf8(digits)
        .ok()
        .and_then(|word| word.parse::<u64>().ok())
        == Some(RHINO9_ARCHIVE_VERSION))
    .then_some(start)
}

/// Returns Rhino 9 guidance only for the proven V9-only-table rejection.
///
/// The vendored codec either reports `expected table or EOF at offset N` and
/// exits its scan at the first unregistered table, or names the failure
/// directly as `V9-only table 0x... must be empty` / `must end with an
/// end-of-table marker`. `N` is absolute in the bytes handed to the codec: the
/// scanner starts at `header.start_offset + 32`, so an application block is
/// already included. Check the error kind and message before doing the header
/// search, then verify the chunk at `N` is one of the three V9 tables.
fn rhino9_unsupported_table_guidance(bytes: &[u8], error: &DecodeFailure) -> Option<String> {
    let DecodeFailure::Codec(CodecError::Malformed(message)) = error else {
        return None;
    };
    if has_named_v9_table_error(message) {
        rhino9_header_start(bytes)?;
        return Some(format!(
            "{RHINO9_NONEMPTY_V9_DATA_GUIDANCE} 詳細: {}",
            decode_failure_detail(error)
        ));
    }
    let offset = message
        .strip_prefix("expected table or EOF at offset ")?
        .parse::<usize>()
        .ok()?;
    let typecode = u32::from_le_bytes(bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?);
    if !RHINO9_UNSUPPORTED_TABLE_TYPES.contains(&typecode) {
        return None;
    }
    let header_start = rhino9_header_start(bytes)?;
    if offset < header_start.checked_add(32)? {
        return None;
    }
    Some(format!(
        "{RHINO9_ARCHIVE_GUIDANCE} 詳細: {}",
        decode_failure_detail(error)
    ))
}

/// Recognizes only the two named V9-only table failures from the vendored codec.
///
/// The typecode text is matched exactly so unrelated table errors (wrong order,
/// unknown tables, or an archive version mismatch) keep the ordinary message.
fn has_named_v9_table_error(message: &str) -> bool {
    RHINO9_UNSUPPORTED_TABLE_TYPES.iter().any(|typecode| {
        let prefix = format!("V9-only table 0x{typecode:08x} ");
        let Some(detail) = message.strip_prefix(&prefix) else {
            return false;
        };
        detail
            .strip_prefix("must be empty; found record ")
            .is_some_and(|record| !record.is_empty())
            || detail == "must end with an end-of-table marker"
    })
}

/// Preserves the existing 200-character diagnostic detail limit.
fn decode_failure_detail(error: &DecodeFailure) -> String {
    error.to_string().chars().take(200).collect()
}

/// Formats the ordinary 3DM decode error, preserving the existing truncation.
fn ordinary_3dm_decode_error(error: &DecodeFailure) -> String {
    format!(
        "3DM を読み込めませんでした。ファイルの形式とサイズを確認してください。 ({})",
        decode_failure_detail(error)
    )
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
            rhino9_unsupported_table_guidance(bytes, &error)
                .unwrap_or_else(|| ordinary_3dm_decode_error(&error))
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

    fn header(version: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(RHINO_3DM_MAGIC);
        bytes.extend_from_slice(format!("{version:>8}").as_bytes());
        bytes
    }

    fn push_chunk(bytes: &mut Vec<u8>, version: u64, typecode: u32, body: &[u8]) {
        bytes.extend_from_slice(&typecode.to_le_bytes());
        if version >= 50 {
            bytes.extend_from_slice(&(body.len() as i64).to_le_bytes());
        } else {
            bytes.extend_from_slice(&(body.len() as i32).to_le_bytes());
        }
        bytes.extend_from_slice(body);
    }

    fn end_of_table(version: u64) -> Vec<u8> {
        let mut body = 0xffff_ffffu32.to_le_bytes().to_vec();
        if version >= 50 {
            body.extend_from_slice(&0i64.to_le_bytes());
        } else {
            body.extend_from_slice(&0i32.to_le_bytes());
        }
        body
    }

    /// A genuine Rhino start section followed by one table that contains a
    /// record. V9-only tables are accepted only when empty in archive 90, so
    /// the codec rejects this table before any geometry is read.
    fn archive_with_table(version: u64, typecode: u32) -> Vec<u8> {
        let mut bytes = header(version);
        let mut body = Vec::new();
        push_chunk(&mut body, version, 0x2000_807c, &[0u8; 4]);
        body.extend_from_slice(&end_of_table(version));
        push_chunk(&mut bytes, version, typecode, &body);
        bytes
    }

    /// A genuine archive with one table whose body is empty, i.e. not even the
    /// required V9 end-of-table marker.
    fn archive_with_empty_table_body(version: u64, typecode: u32) -> Vec<u8> {
        let mut bytes = header(version);
        push_chunk(&mut bytes, version, typecode, &[]);
        bytes
    }

    /// A complete archive-90 document whose V9-only table is properly empty.
    fn archive90_with_empty_v9_table() -> Vec<u8> {
        let mut bytes = header(90);
        push_chunk(&mut bytes, 90, 0x0000_0001, b"comment");
        push_chunk(&mut bytes, 90, 0x1000_0015, &end_of_table(90));
        push_chunk(&mut bytes, 90, 0x1000_0027, &end_of_table(90));
        push_chunk(&mut bytes, 90, 0x1000_0013, &end_of_table(90));
        let eof_size = (bytes.len() + 20) as u64;
        push_chunk(&mut bytes, 90, 0x0000_7fff, &eof_size.to_le_bytes());
        bytes
    }

    fn rejected_archive(version: u64) -> Vec<u8> {
        archive_with_table(version, 0x1000_0027)
    }

    fn prefixed_archive_with_table(version: u64, typecode: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 16];
        bytes.extend_from_slice(&archive_with_table(version, typecode));
        bytes
    }

    #[test]
    fn archive90_rejection_gets_rhino9_guidance_and_raw_detail() {
        let error = decode_3dm_archive(&rejected_archive(90))
            .expect_err("the codec rejects a nonempty V9-only table");
        assert!(error.contains("Rhino 9"));
        assert!(error.contains("読み取れない V9 データ"));
        assert!(error.contains("Rhino 8 互換形式"));
        assert!(error.contains("元ファイルには手を加えず"));
        assert!(error.contains("別名のコピー"));
        assert!(
            error.contains("V9-only table 0x10000027 must be empty; found record 0x2000807c"),
            "raw codec detail must survive: {error}"
        );
    }

    #[test]
    fn archive90_empty_v9_table_is_accepted() {
        let decoded = decode_3dm_archive(&archive90_with_empty_v9_table())
            .expect("an empty V9-only table is valid in archive 90");
        assert!(decoded.model.tessellations.is_empty());
    }

    #[test]
    fn archive90_v9_table_without_end_marker_gets_rhino9_guidance() {
        let error = decode_3dm_archive(&archive_with_empty_table_body(90, 0x1000_0027))
            .expect_err("a V9-only table must carry an end-of-table marker");
        assert!(error.contains("Rhino 9"));
        assert!(error.contains("読み取れない V9 データ"));
        assert!(error.contains("Rhino 8 互換形式"));
        assert!(error.contains("元ファイルには手を加えず"));
        assert!(error.contains("別名のコピー"));
        assert!(
            error.contains("V9-only table 0x10000027 must end with an end-of-table marker"),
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
            let detail = format!("V9-only table 0x10000027 is not valid in archive {version}");
            assert!(
                error.contains(&detail),
                "raw codec detail must survive: {error}"
            );
        }
    }

    #[test]
    fn archive90_with_other_unknown_table_keeps_the_existing_error() {
        let error = decode_3dm_archive(&archive_with_table(90, 0x1000_002b))
            .expect_err("the synthetic archive is still malformed");
        assert!(error.starts_with("3DM を読み込めませんでした。"));
        assert!(!error.contains("Rhino 9"));
        assert!(error.contains("expected table or EOF at offset 32"));
    }

    #[test]
    fn non_3dm_input_keeps_the_existing_error() {
        let error = decode_3dm_archive(b"not a mesh").expect_err("not a 3DM file");
        assert!(error.starts_with("3DM を読み込めませんでした。"));
        assert!(!error.contains("Rhino 9"));
    }

    #[test]
    fn prefixed_application_block_offset_is_absolute() {
        let error = decode_3dm_archive(&prefixed_archive_with_table(90, 0x1000_0027))
            .expect_err("the codec rejects a nonempty V9-only table");
        assert!(error.contains("Rhino 9"));
        assert!(
            error.contains("found record 0x2000807c at offset 60"),
            "the record follows the 16-byte prefix, 32-byte header and 12-byte table header: {error}"
        );

        let unknown = decode_3dm_archive(&prefixed_archive_with_table(90, 0x1000_002b))
            .expect_err("the codec rejects an unknown table");
        assert!(unknown.starts_with("3DM を読み込めませんでした。"));
        assert!(!unknown.contains("Rhino 9"));
        assert!(
            unknown.contains("expected table or EOF at offset 48"),
            "the unknown table starts after the 16-byte prefix and 32-byte header: {unknown}"
        );
    }

    #[test]
    fn resource_limit_is_not_reported_as_rhino9_guidance() {
        let error = DecodeFailure::Codec(CodecError::ResourceLimit(
            ResourceLimit::allocation_failed(ResourceDimension::InputBytes, 1, 2, "test"),
        ));
        assert!(rhino9_unsupported_table_guidance(&rejected_archive(90), &error).is_none());
        assert!(ordinary_3dm_decode_error(&error).starts_with("3DM を読み込めませんでした。"));
    }

    #[test]
    fn v9_nonempty_table_codec_errors_get_rhino9_guidance() {
        let failures = [
            "V9-only table 0x10000027 must be empty; found record 0x00000001",
            "V9-only table 0x10000028 must end with an end-of-table marker",
            "V9-only table 0x10000029 must be empty; found record 0x00000002",
        ];
        for message in failures {
            let failure = DecodeFailure::Codec(CodecError::Malformed(message.to_owned()));
            let guidance = rhino9_unsupported_table_guidance(&rejected_archive(90), &failure)
                .unwrap_or_else(|| panic!("expected guidance for codec error: {message}"));
            assert!(guidance.contains("Rhino 9"));
            assert!(guidance.contains("V9 データ"));
            assert!(guidance.contains("Rhino 8 互換"));
            assert!(guidance.contains("元ファイルには手を加えず"));
            assert!(guidance.contains("別名のコピー"));
            assert!(!guidance.contains("削除"));
            assert!(guidance.contains(message));
        }
    }

    #[test]
    fn unrelated_v9_table_errors_keep_the_existing_error() {
        let cases = [
            (
                rejected_archive(90),
                "V9-only table 0x10000027 is out of order",
            ),
            (
                rejected_archive(100),
                "V9-only table 0x10000027 must be empty; found record 0x00000001",
            ),
            (
                rejected_archive(90),
                "V9-only table 0x1000002a must be empty; found record 0x00000001",
            ),
            (
                rejected_archive(90),
                "V9-only table 0x10000027 is not valid in archive 100",
            ),
        ];
        for (bytes, message) in cases {
            let failure = DecodeFailure::Codec(CodecError::Malformed(message.to_owned()));
            assert!(
                rhino9_unsupported_table_guidance(&bytes, &failure).is_none(),
                "unexpected guidance for codec error: {message}"
            );
            assert!(
                ordinary_3dm_decode_error(&failure).contains(message),
                "ordinary codec detail must remain unchanged: {message}"
            );
        }
    }

    #[test]
    fn header_detection_requires_a_genuine_archive90_word() {
        assert_eq!(rhino9_header_start(&rejected_archive(90)), Some(0));
        assert_eq!(rhino9_header_start(&rejected_archive(80)), None);
        assert_eq!(rhino9_header_start(&rejected_archive(91)), None);
        assert_eq!(
            rhino9_header_start(&prefixed_archive_with_table(90, 0x1000_0027)),
            Some(16)
        );
    }

    #[test]
    fn diagnostic_detail_keeps_200_character_limit() {
        let error = DecodeFailure::Codec(CodecError::Malformed("x".repeat(500)));
        let detail = decode_failure_detail(&error);
        assert_eq!(detail.chars().count(), 200);
        assert!(ordinary_3dm_decode_error(&error).contains(&detail));
        assert!(!ordinary_3dm_decode_error(&error).contains(&"x".repeat(500)));
    }

    /// Fixture provenance: generated by Rhino 9.0.26300.09401 with
    /// `Rhino.FileIO.File3dm.Write(path, 9)`. The fixture is not committed; set
    /// `NODES_RHINO9_FIXTURE` to the local archive-90 path to run this check.
    /// See issue #261 for the archive-90 container diagnosis.
    #[test]
    #[ignore = "requires a local Rhino 9 archive-90 fixture; set NODES_RHINO9_FIXTURE"]
    fn native_archive90_fixture_decodes_or_gets_rhino9_guidance() {
        let path = std::env::var("NODES_RHINO9_FIXTURE")
            .expect("set NODES_RHINO9_FIXTURE to a genuine Rhino 9 archive-90 file");
        let bytes = std::fs::read(path).expect("read the local archive-90 fixture");
        assert!(rhino9_header_start(&bytes).is_some(), "expected archive 90");
        if let Err(error) = decode_3dm_archive(&bytes) {
            assert!(error.contains("Rhino 9"));
            assert!(error.contains("Rhino 8 互換"));
            assert!(
                error.contains("V9-only table")
                    || error.contains("expected table or EOF at offset"),
                "raw codec detail must survive: {error}"
            );
        }
    }
}
