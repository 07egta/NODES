//! Mesh file import (STL, OBJ, limited 3MF, 3DM, glTF, GLB and PLY) for the ファイル読み込み node.
//!
//! The files come from outside the app, so every input is treated as hostile: sizes are
//! checked before anything is allocated, coordinates must be finite, slices are read with
//! `get`, and every failure is a Japanese message. Nothing here panics.
//!
//! STL vertices (and OBJ vertices within a single object) are welded by position,
//! quantized to 0.000001 mm. Explicit OBJ indices remain shared across objects.
//! STL degenerate triangles are dropped;
//! invalid or degenerate OBJ polygons are rejected instead of partly imported.
//! 3MF preserves indexed geometry and converts its declared units to millimetres.
pub mod ply;
mod rhino;
mod rhino_brep;
pub use rhino::parse_3dm;
pub use rhino_brep::{BrepScene, parse_3dm_brep_scene, parse_3dm_breps, read_brep_file};

use crate::engine::{cancelled, cross, length, sub};
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
pub use crate::threemf_import::parse_3mf;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// Largest file that is read at all (64 MiB).
pub const MAX_IMPORT_BYTES: u64 = 64 * 1024 * 1024;
const MAX_COORDINATE: f64 = 1.0e9;
const WELD_SCALE: f64 = 1.0e6;
/// Same threshold as `engine::validate_mesh` uses for zero-area faces.
const MIN_CROSS: f64 = 1.0e-12;
const STL_HEADER_BYTES: usize = 84;
const STL_RECORD_BYTES: usize = 50;
/// Binary STL exporters may append a short signature or alignment padding.
/// Accept 4–16 extra bytes after the declared records; smaller extra tails,
/// truncated files and oversized tails are rejected.
const STL_MIN_TRAILING_BYTES: usize = 4;
const STL_MAX_TRAILING_BYTES: usize = 16;
const CHECK_INTERVAL: usize = 4_096;
// A per-face limit alone permits expensive work to accumulate over many OBJ faces.
const MAX_OBJ_PREDICATES: usize = 64_000_000;
const BAD_FACET: &str = "STL の面ごとの頂点が3個ではありません。";
const TOO_MANY_BYTES: &str = "ファイルが大きすぎます（上限 64 MiB）。";

/// Why a bounded file read stopped before a parser saw the bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileReadError {
    Metadata,
    NotFile,
    TooLarge,
    Open,
    OpenedMetadata,
    Read,
    Cancelled,
}

const NO_FILE: &str = "ファイルが選ばれていません。「ファイルを選ぶ」で STL・OBJ・3MF・3DM・glTF・GLB・PLY を選んでください。";
const BAD_FORMAT: &str = "STL または OBJ として読めませんでした。ファイルが途中で切れていないか、形式を確認してください。";
const BAD_NUMBER: &str =
    "座標の数値が正しくありません（NaN・無限大・極端に大きな値は使えません）。";
const TOO_MANY_VERTICES: &str = "頂点数が上限（250,000）を超えています。";
const TOO_MANY_TRIANGLES: &str = "三角形の数が上限（500,000）を超えています。";
const INTERNAL: &str = "読み込み中に内部の整合性エラーが起きました。";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Stl,
    Obj,
    ThreeMf,
    Rhino3dm,
    Gltf,
    Glb,
    Ply,
}

/// File format from the extension (case-insensitive). None for other files.
pub fn format_of(path: &Path) -> Option<Format> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "stl" => Some(Format::Stl),
        "obj" => Some(Format::Obj),
        "3mf" => Some(Format::ThreeMf),
        "3dm" => Some(Format::Rhino3dm),
        "gltf" => Some(Format::Gltf),
        "glb" => Some(Format::Glb),
        "ply" => Some(Format::Ply),
        _ => None,
    }
}

/// Cache-key text for a source file: path, modified time and size. Any change to them makes
/// the node compute again. A missing file is keyed as missing.
pub fn source_key(path: &str) -> String {
    match std::fs::metadata(path) {
        Ok(meta) => format!("{path}\n{:?}\n{}", meta.modified().ok(), meta.len()),
        Err(_) => format!("{path}\nmissing"),
    }
}

/// Reads and parses one supported mesh file. The size is checked before and after reading.
pub fn read_file(path: &str, cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    if path.is_empty() {
        return Err(NO_FILE.into());
    }
    let format = format_of(Path::new(path)).ok_or(
        "STL・OBJ・3MF・3DM・glTF・GLB・PLY 以外のファイルは読み込めません。拡張子を確認してください。",
    )?;
    if format == Format::Stl {
        return read_stl_file(Path::new(path), cancel);
    }
    let bytes = read_bounded_file(Path::new(path), cancel)
        .map_err(|error| file_read_message(error, "ファイル"))?;
    check_import_size(bytes.len())?;
    cancelled(cancel)?;
    match format {
        Format::Stl => parse_stl(&bytes, cancel),
        Format::Obj => parse_obj(&bytes, cancel),
        Format::ThreeMf => parse_3mf(&bytes, cancel),
        Format::Rhino3dm => parse_3dm(&bytes, cancel),
        Format::Gltf | Format::Glb => {
            if (format == Format::Glb) != bytes.starts_with(b"glTF") {
                return Err("glTF / GLB の内容と拡張子が一致しません。".into());
            }
            crate::gltf_io::Document::decode(&bytes, cancel)?.to_mesh(cancel)
        }
        Format::Ply => ply::parse_mesh(&bytes, cancel),
    }
}

/// Reads a whole import file in cancellable chunks, checking the path and then the opened
/// handle against [`MAX_IMPORT_BYTES`]. `take(MAX_IMPORT_BYTES + 1)` lets an oversized file
/// fail the size check instead of growing the buffer without bound.
fn read_bounded_file(path: &Path, cancel: &dyn Fn() -> bool) -> Result<Vec<u8>, FileReadError> {
    let (file, _) = open_bounded_file(path, cancel)?;
    read_bounded_bytes(file, cancel)
}

/// Validate the same handle from which we will read, not only the path.
fn open_bounded_file(path: &Path, cancel: &dyn Fn() -> bool) -> Result<(File, u64), FileReadError> {
    if cancel() {
        return Err(FileReadError::Cancelled);
    }
    let meta = std::fs::metadata(path).map_err(|_| FileReadError::Metadata)?;
    if !meta.is_file() {
        return Err(FileReadError::NotFile);
    }
    if meta.len() > MAX_IMPORT_BYTES {
        return Err(FileReadError::TooLarge);
    }
    let file = File::open(path).map_err(|_| FileReadError::Open)?;
    // Check the opened handle too; a path can change after the first metadata lookup.
    let opened = file.metadata().map_err(|_| FileReadError::OpenedMetadata)?;
    if !opened.is_file() {
        return Err(FileReadError::NotFile);
    }
    if opened.len() > MAX_IMPORT_BYTES {
        return Err(FileReadError::TooLarge);
    }
    Ok((file, opened.len()))
}

/// The chunked read itself, separated so a test can observe how much was consumed before a
/// cancellation. Cancellation is checked before every chunk, not only once parsing starts.
fn read_bounded_bytes(
    reader: impl Read,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, FileReadError> {
    let mut bytes = Vec::new();
    let mut reader = reader.take(MAX_IMPORT_BYTES + 1);
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        if cancel() {
            return Err(FileReadError::Cancelled);
        }
        let count = match reader.read(&mut chunk) {
            Ok(count) => count,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(FileReadError::Read),
        };
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(FileReadError::TooLarge);
    }
    Ok(bytes)
}

fn file_read_message(error: FileReadError, noun: &str) -> String {
    match error {
        FileReadError::Metadata => {
            format!("{noun}を開けませんでした。移動・削除されていないか確認してください。")
        }
        FileReadError::NotFile => "フォルダーではなくファイルを選んでください。".into(),
        FileReadError::TooLarge => TOO_MANY_BYTES.into(),
        FileReadError::Open => format!("{noun}を開けませんでした。"),
        FileReadError::OpenedMetadata => format!("{noun}の情報を読み込めませんでした。"),
        FileReadError::Read => format!("{noun}を読み込めませんでした。"),
        FileReadError::Cancelled => "計算を停止しました。".into(),
    }
}

fn check_import_size(len: usize) -> Result<(), String> {
    if len as u64 > MAX_IMPORT_BYTES {
        return Err(TOO_MANY_BYTES.into());
    }
    Ok(())
}

/// Binary STL can be read directly from the opened handle. Retain the same
/// length-based format detection as the in-memory parser, including binary
/// headers beginning with "solid". Text falls back to the bounded text reader.
fn read_stl_file(path: &Path, cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    let (mut file, len) =
        open_bounded_file(path, cancel).map_err(|error| file_read_message(error, "ファイル"))?;
    if len >= STL_HEADER_BYTES as u64 {
        let mut header = [0u8; STL_HEADER_BYTES];
        file.read_exact(&mut header).map_err(|_| BAD_FORMAT)?;
        if let Some(count) = binary_stl_count_for_len(&header, len) {
            let base = STL_HEADER_BYTES as u64 + STL_RECORD_BYTES as u64 * u64::from(count);
            let trailing = (len - base) as usize;
            let mut reader = BufReader::with_capacity(64 * 1024, file);
            let mesh = parse_binary_stl_records(
                count,
                |_| {
                    let mut record = [0u8; STL_RECORD_BYTES];
                    reader.read_exact(&mut record).map_err(|_| BAD_FORMAT)?;
                    Ok(record)
                },
                cancel,
            )?;
            cancelled(cancel)?;
            // Consume the bounded trailing padding/metadata described by the
            // opened length, then require EOF so a file which grew is rejected.
            if trailing > 0 {
                let mut padding = [0u8; STL_MAX_TRAILING_BYTES];
                reader
                    .read_exact(&mut padding[..trailing])
                    .map_err(|_| BAD_FORMAT)?;
            }
            let mut extra = [0u8; 1];
            loop {
                match reader.read(&mut extra) {
                    Ok(0) => return Ok(mesh),
                    Ok(_) => return Err(BAD_FORMAT.into()),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {
                        cancelled(cancel)?;
                    }
                    Err(_) => return Err(BAD_FORMAT.into()),
                }
            }
        }
        file.seek(SeekFrom::Start(0)).map_err(|_| BAD_FORMAT)?;
    }
    let bytes =
        read_bounded_bytes(file, cancel).map_err(|error| file_read_message(error, "ファイル"))?;
    parse_stl(&bytes, cancel)
}

/// Parses binary or ASCII STL. A file is binary when its length is
/// `84 + 50 × count`, or 4–16 bytes longer for trailing padding/metadata,
/// whatever its header says. Otherwise it must follow the ASCII STL grammar
/// (including a UTF-8 BOM); truncated or oversized binary tails do not parse
/// as binary and are rejected.
pub fn parse_stl(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    check_import_size(bytes.len())?;
    cancelled(cancel)?;
    if let Some(count) = binary_stl_count(bytes) {
        return parse_binary_stl(bytes, count, cancel);
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    parse_ascii_stl(bytes, cancel)
}

/// Triangle count from the binary header, if the file size agrees with it.
fn binary_stl_count(bytes: &[u8]) -> Option<u32> {
    binary_stl_count_for_len(bytes, bytes.len() as u64)
}

fn binary_stl_count_for_len(header: &[u8], len: u64) -> Option<u32> {
    let raw: [u8; 4] = <[u8; 4]>::try_from(header.get(80..84)?).ok()?;
    let count = u32::from_le_bytes(raw);
    let expected = STL_HEADER_BYTES as u64 + STL_RECORD_BYTES as u64 * u64::from(count);
    let trailing = len.checked_sub(expected)?;
    (trailing == 0
        || (STL_MIN_TRAILING_BYTES as u64..=STL_MAX_TRAILING_BYTES as u64).contains(&trailing))
    .then_some(count)
}

fn parse_binary_stl(bytes: &[u8], count: u32, cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    parse_binary_stl_records(
        count,
        |index| {
            let start = STL_HEADER_BYTES + index * STL_RECORD_BYTES;
            bytes
                .get(start..start + STL_RECORD_BYTES)
                .ok_or_else(|| BAD_FORMAT.to_owned())
        },
        cancel,
    )
}

/// Both file and slice readers use identical welding, limits and validation.
/// A record may be borrowed from memory or an owned fixed-size stack array.
fn parse_binary_stl_records<R: AsRef<[u8]>>(
    count: u32,
    mut read_record: impl FnMut(usize) -> Result<R, String>,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    if count == 0 {
        return Err("STL に三角形がありません。".into());
    }
    // Checked before the loop: nothing is allocated for an oversized header.
    if count > MAX_TRIANGLES {
        return Err(TOO_MANY_TRIANGLES.into());
    }
    let mut builder = Builder::default();
    // The length and face count have already been checked. Reserve only the
    // triangle array: the number of distinct welded vertices is not known.
    builder
        .triangles
        .try_reserve_exact(count)
        .map_err(|_| "STL の面データ用メモリを確保できませんでした。")?;
    for index in 0..count {
        if index % CHECK_INTERVAL == 0 {
            cancelled(cancel)?;
        }
        // Each record is 12 bytes of normal (not used; normals are recomputed), then 3 corners.
        let record = read_record(index)?;
        let bytes = record.as_ref();
        if bytes.len() != STL_RECORD_BYTES {
            return Err(BAD_FORMAT.into());
        }
        let corners = [
            read_point(bytes, 12)?,
            read_point(bytes, 24)?,
            read_point(bytes, 36)?,
        ];
        // Ignore a degenerate stored facet before it can choose welding
        // representatives or turn into a visible face through earlier welds.
        let [a, b, c] = corners;
        if length(cross(sub(b, a), sub(c, a))) < MIN_CROSS {
            continue;
        }
        builder.triangle(corners)?;
    }
    builder.finish()
}

fn read_point(bytes: &[u8], offset: usize) -> Result<[f64; 3], String> {
    let mut point = [0.0f64; 3];
    for (axis, slot) in point.iter_mut().enumerate() {
        let start = offset + axis * 4;
        let raw: [u8; 4] = bytes
            .get(start..start + 4)
            .and_then(|s| <[u8; 4]>::try_from(s).ok())
            .ok_or(BAD_FORMAT)?;
        *slot = checked_coordinate(f64::from(f32::from_le_bytes(raw)))?;
    }
    Ok(point)
}

fn parse_ascii_stl(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum State {
        Outside,
        Solid,
        Facet,
        Loop,
        AfterLoop,
    }

    let text = String::from_utf8_lossy(bytes);
    let mut builder = Builder::default();
    let mut corners = [[0.0f64; 3]; 3];
    let mut filled = 0usize;
    let mut state = State::Outside;
    // Accept legacy CR records as well as LF and CRLF without copying the text.
    // Strip only the CR that can form a CRLF pair, so logical line numbers
    // still count blank records (including CR followed by CRLF).
    let lines = text
        .split_terminator('\n')
        .flat_map(|chunk| chunk.strip_suffix('\r').unwrap_or(chunk).split('\r'));
    for (line_no, line) in lines.enumerate() {
        if line_no % CHECK_INTERVAL == 0 {
            cancelled(cancel)?;
        }
        let mut words = line.split_whitespace();
        let malformed = || {
            format!(
                "STL の {} 行目: 面または solid の構造が正しくありません。",
                line_no + 1
            )
        };
        match (state, words.next()) {
            (_, None) => {}
            (State::Outside, Some("solid")) => state = State::Solid,
            (State::Solid, Some("endsolid")) => {
                // Each ASCII solid is a distinct input part. Keep its
                // vertices and faces, but never weld the next solid to it.
                // Dropping the table avoids retaining a large first solid's
                // allocation over many later small solids.
                builder.index = HashMap::new();
                state = State::Outside;
            }
            (State::Solid, Some("facet")) => {
                if words.next() != Some("normal") {
                    return Err(malformed());
                }
                // Normals are not used; verify the record is syntactically valid.
                parse_xyz(&mut words)?;
                if words.next().is_some() {
                    return Err(malformed());
                }
                filled = 0;
                state = State::Facet;
            }
            (State::Facet, Some("outer")) => {
                if words.next() != Some("loop") || words.next().is_some() {
                    return Err(malformed());
                }
                state = State::Loop;
            }
            (State::Loop, Some("vertex")) => {
                let slot = corners.get_mut(filled).ok_or(BAD_FACET)?;
                *slot = parse_xyz(&mut words)?;
                if words.next().is_some() {
                    return Err(malformed());
                }
                filled += 1;
            }
            (State::Loop, Some("endloop")) => {
                if filled != 3 || words.next().is_some() {
                    return Err(malformed());
                }
                state = State::AfterLoop;
            }
            (State::AfterLoop, Some("endfacet")) => {
                if words.next().is_some() {
                    return Err(malformed());
                }
                // Commit only after the complete facet has been validated.
                builder.triangle(corners)?;
                state = State::Solid;
            }
            _ => return Err(malformed()),
        }
    }
    if state != State::Outside {
        return Err("STL が途中で切れています。面または solid が閉じていません。".into());
    }
    builder.finish()
}

/// Parses OBJ `v` and `f` lines, with `o` scoping coordinate welding. Simple planar polygons are ear-clipped with
/// their original winding; self-crossing, nonplanar and degenerate faces fail.
/// Negative indices count back from the last vertex defined so far. A trailing
/// backslash continues a statement on the next physical line. Other statements
/// (vt, vn, g, usemtl...) are ignored. Holes in a single face are unsupported.
pub fn parse_obj(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    parse_obj_with_budget(bytes, cancel, MAX_OBJ_PREDICATES)
}

fn parse_obj_with_budget(
    bytes: &[u8],
    cancel: &dyn Fn() -> bool,
    mut remaining: usize,
) -> Result<Mesh, String> {
    check_import_size(bytes.len())?;
    cancelled(cancel)?;
    // Lossy decoding keeps non-ASCII comments and object names harmless. A leading
    // UTF-8 byte-order mark (some Windows exporters write one) must not hide the first `v`.
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    let mut raw: Vec<[f64; 3]> = Vec::new();
    // Explicit global indices remain shared, even when the object changes.
    let mut source_to_vertex = Vec::new();
    let mut builder = Builder::default();
    let mut lines = text.lines().enumerate();
    while let Some((line_no, line)) = lines.next() {
        if line_no % CHECK_INTERVAL == 0 {
            cancelled(cancel)?;
        }
        let (words, continued) = obj_fragment(line);
        let mut statement = ObjStatement {
            lines: &mut lines,
            words,
            continued,
            line_no,
            cancel,
        };
        // Older Wavefront files used fo; the reference reader treats it the same as f.
        let command = statement
            .next_word()?
            .map(|word| if word == "fo" { "f" } else { word });
        match command {
            Some("v") => {
                if raw.len() >= MAX_VERTICES {
                    return Err(TOO_MANY_VERTICES.into());
                }
                let coords = [
                    statement.next_word()?.ok_or(BAD_NUMBER)?,
                    statement.next_word()?.ok_or(BAD_NUMBER)?,
                    statement.next_word()?.ok_or(BAD_NUMBER)?,
                ];
                raw.push(parse_xyz(coords.into_iter())?);
                source_to_vertex.push(u32::MAX);
            }
            Some("o") if statement.next_word()?.is_some() => {
                // Coordinates only weld within the active object. Dropping
                // the current map also avoids rescanning large spare capacity.
                builder.index = HashMap::new();
            }
            Some("f") => {
                let mut corners: Vec<[f64; 3]> = Vec::new();
                let mut source_indices = Vec::new();
                while let Some(word) = statement.next_word()? {
                    if corners.len() >= crate::polygon_triangulation::MAX_POLYGON_VERTICES {
                        return Err("OBJ の1面の頂点数が上限（2048）を超えています。".into());
                    }
                    let head = word.split_once('/').map_or(word, |(head, _)| head);
                    let index: i64 = head
                        .parse()
                        .map_err(|_| "面の頂点番号が正しくありません。".to_string())?;
                    let len = i64::try_from(raw.len()).unwrap_or(i64::MAX);
                    let position = match index {
                        0 => {
                            return Err(
                                "OBJ の頂点番号は 1 から始まります（0 は使えません）。".into()
                            );
                        }
                        n if n > 0 => n - 1,
                        n => len + n,
                    };
                    let source = usize::try_from(position)
                        .ok()
                        .filter(|&p| p < raw.len())
                        .ok_or("面が存在しない頂点を参照しています。")?;
                    corners.push(raw[source]);
                    source_indices.push(source);
                }
                // A successful simple polygon yields exactly n - 2 triangles.
                // Reject a face that cannot fit before doing expensive triangulation.
                if corners.len().saturating_sub(2) > MAX_TRIANGLES - builder.triangles.len() {
                    return Err(TOO_MANY_TRIANGLES.into());
                }
                let triangles = crate::polygon_triangulation::triangulate_with_budget(
                    &corners,
                    cancel,
                    &mut remaining,
                )
                .map_err(|error| format!("OBJ の {} 行目: {error}", line_no + 1))?;
                for triangle in triangles {
                    let [i, j, k] = triangle.map(|index| source_indices[index]);
                    let a = builder.obj_corner(i, raw[i], &mut source_to_vertex)?;
                    let b = builder.obj_corner(j, raw[j], &mut source_to_vertex)?;
                    let c = builder.obj_corner(k, raw[k], &mut source_to_vertex)?;
                    if !builder.push_triangle([a, b, c]) {
                        return Err(format!(
                            "OBJ の {} 行目: 頂点の結合後に退化する面があります。",
                            line_no + 1
                        ));
                    }
                }
            }
            _ => {}
        }
        // Ignore the rest of unsupported statements and optional vertex data,
        // but consume their continuations rather than treating them as geometry.
        statement.finish()?;
    }
    builder.finish()
}

fn obj_fragment(line: &str) -> (ObjWords<'_>, bool) {
    // A backslash in a comment is literal, not a continuation.
    let text = line.split_once('#').map_or(line, |(prefix, _)| prefix);
    let text = text.trim_end();
    match text.strip_suffix('\\') {
        Some(prefix) => (ObjWords::new(prefix), true),
        None => (ObjWords::new(text), false),
    }
}

// Most numeric records contain only ASCII. Keep the Unicode tokenizer for
// non-ASCII records and vertical tab (Unicode whitespace, but not Rust's
// ASCII whitespace). In both cases tokens borrow the original text.
enum ObjWords<'text> {
    Ascii(std::str::SplitAsciiWhitespace<'text>),
    Unicode(std::str::SplitWhitespace<'text>),
}

impl<'text> ObjWords<'text> {
    fn new(text: &'text str) -> Self {
        if text.is_ascii() && !text.as_bytes().contains(&b'\x0b') {
            Self::Ascii(text.split_ascii_whitespace())
        } else {
            Self::Unicode(text.split_whitespace())
        }
    }
}

impl<'text> Iterator for ObjWords<'text> {
    type Item = &'text str;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Ascii(words) => words.next(),
            Self::Unicode(words) => words.next(),
        }
    }
}

/// Stream one logical record without copying or allocating a joined line.
struct ObjStatement<'text, 'reader> {
    lines: &'reader mut std::iter::Enumerate<std::str::Lines<'text>>,
    words: ObjWords<'text>,
    continued: bool,
    line_no: usize,
    cancel: &'reader dyn Fn() -> bool,
}

impl<'text> ObjStatement<'text, '_> {
    fn next_fragment(&mut self) -> Result<(), String> {
        let (line_no, line) = self.lines.next().ok_or_else(|| {
            format!(
                "OBJ の {} 行目: 継続行の途中でファイルが終わっています。",
                self.line_no + 1
            )
        })?;
        if line_no % CHECK_INTERVAL == 0 {
            cancelled(self.cancel)?;
        }
        (self.words, self.continued) = obj_fragment(line);
        Ok(())
    }

    fn next_word(&mut self) -> Result<Option<&'text str>, String> {
        loop {
            if let Some(word) = self.words.next() {
                return Ok(Some(word));
            }
            if !self.continued {
                return Ok(None);
            }
            self.next_fragment()?;
        }
    }

    fn finish(&mut self) -> Result<(), String> {
        while self.continued {
            self.next_fragment()?;
        }
        Ok(())
    }
}

/// Three finite numbers from the words after a `vertex` or `v` keyword.
fn parse_xyz<'a>(mut words: impl Iterator<Item = &'a str>) -> Result<[f64; 3], String> {
    let mut point = [0.0f64; 3];
    for slot in &mut point {
        let value = words
            .next()
            .and_then(|w| w.parse::<f64>().ok())
            .ok_or(BAD_NUMBER)?;
        *slot = checked_coordinate(value)?;
    }
    Ok(point)
}

fn checked_coordinate(value: f64) -> Result<f64, String> {
    if value.is_finite() && value.abs() <= MAX_COORDINATE {
        Ok(value)
    } else {
        Err(BAD_NUMBER.into())
    }
}

/// Collects welded vertices and triangles, with the limits enforced as they grow.
#[derive(Default)]
struct Builder {
    index: HashMap<[i64; 3], u32>,
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
}

fn weld_key(point: [f64; 3]) -> [i64; 3] {
    point.map(|v| (v * WELD_SCALE).round() as i64)
}

impl Builder {
    /// Index of the welded vertex at `point`, and the stored position of that vertex.
    fn corner(&mut self, point: [f64; 3]) -> Result<(u32, [f64; 3]), String> {
        let key = weld_key(point);
        if let Some(&index) = self.index.get(&key) {
            let stored = self.vertices.get(index as usize).copied().ok_or(INTERNAL)?;
            return Ok((index, stored));
        }
        if self.vertices.len() >= MAX_VERTICES {
            return Err(TOO_MANY_VERTICES.into());
        }
        let index = u32::try_from(self.vertices.len()).map_err(|_| TOO_MANY_VERTICES)?;
        self.vertices.push(point);
        self.index.insert(key, index);
        Ok((index, point))
    }

    fn obj_corner(
        &mut self,
        source: usize,
        point: [f64; 3],
        remap: &mut [u32],
    ) -> Result<(u32, [f64; 3]), String> {
        let index = remap.get_mut(source).ok_or(INTERNAL)?;
        if *index != u32::MAX {
            // A face explicitly refers to an existing global vertex. Do not
            // overwrite another already-mapped corner in the current object.
            self.index.entry(weld_key(point)).or_insert(*index);
            let stored = self
                .vertices
                .get(*index as usize)
                .copied()
                .ok_or(INTERNAL)?;
            return Ok((*index, stored));
        }
        let corner = self.corner(point)?;
        *index = corner.0;
        Ok(corner)
    }

    fn triangle(&mut self, points: [[f64; 3]; 3]) -> Result<(), String> {
        if self.triangles.len() >= MAX_TRIANGLES {
            return Err(TOO_MANY_TRIANGLES.into());
        }
        let [a, b, c] = points;
        let points = [self.corner(a)?, self.corner(b)?, self.corner(c)?];
        self.push_triangle(points);
        Ok(())
    }

    fn push_triangle(&mut self, [(ia, pa), (ib, pb), (ic, pc)]: [(u32, [f64; 3]); 3]) -> bool {
        if ia == ib || ib == ic || ia == ic || length(cross(sub(pb, pa), sub(pc, pa))) < MIN_CROSS {
            return false;
        }
        self.triangles.push([ia, ib, ic]);
        true
    }

    /// Keeps only the welded vertices that some triangle uses, numbered in order of first use.
    fn finish(self) -> Result<Mesh, String> {
        if self.triangles.is_empty() {
            return Err(
                "読み込める三角形がありませんでした。面積がゼロの面だけの可能性があります。".into(),
            );
        }
        let Self {
            index,
            vertices,
            mut triangles,
        } = self;
        // Welding is complete; do not retain the hash table while compacting.
        drop(index);
        // A validated binary header can reserve space for many degenerate
        // facets. Avoid retaining disproportionate spare space in the result.
        if triangles.capacity() > triangles.len().saturating_mul(2) {
            triangles.shrink_to_fit();
        }

        // On ordinary nondegenerate inputs the insertion order is already the
        // first-use order. Validate every index and return both buffers as-is.
        let mut next = 0usize;
        let mut ordered = true;
        for &old in triangles.iter().flatten() {
            let old = old as usize;
            if old >= vertices.len() {
                return Err(INTERNAL.into());
            }
            if old == next {
                next += 1;
            } else if old > next {
                ordered = false;
                break;
            }
        }
        if ordered && next == vertices.len() {
            return Ok(Mesh {
                vertices,
                triangles,
            });
        }

        // Degenerate STL facets may have inserted unused vertices, or changed
        // first-use order. Preserve the existing canonical ordering, but rewrite
        // indices in place rather than allocating a second triangle buffer.
        let mut remap = vec![u32::MAX; vertices.len()];
        let mut compact = Vec::new();
        for triangle in &mut triangles {
            for slot in triangle {
                let old = *slot as usize;
                let mapped = remap.get_mut(old).ok_or(INTERNAL)?;
                if *mapped == u32::MAX {
                    *mapped = u32::try_from(compact.len()).map_err(|_| INTERNAL)?;
                    compact.push(vertices.get(old).copied().ok_or(INTERNAL)?);
                }
                *slot = *mapped;
            }
        }
        Ok(Mesh {
            vertices: compact,
            triangles,
        })
    }
}

/// Scale, then optionally centre X and Y on the origin and/or put the lowest point on Z=0.
/// The node's inputs are plain numbers, so the result is checked for finite coordinates here.
pub fn place(mesh: &mut Mesh, scale: f64, center: bool, bed: bool) -> Result<(), String> {
    if !(scale.is_finite() && scale > 0.) {
        return Err("倍率は 0 より大きい数にしてください。".into());
    }
    if mesh.vertices.is_empty() {
        return Err("読み込んだ形状に頂点がありません。".into());
    }
    // Compute and validate every transformed coordinate before modifying the mesh.
    // In particular, an overflow must not leave an otherwise usable mesh corrupted.
    let surface_bounds = (center || bed) && !mesh.triangles.is_empty();
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for point in &mesh.vertices {
        for (axis, value) in point.iter().enumerate() {
            let scaled = value * scale;
            if !scaled.is_finite() {
                return Err(BAD_NUMBER.into());
            }
            if !surface_bounds {
                low[axis] = low[axis].min(scaled);
                high[axis] = high[axis].max(scaled);
            }
        }
    }
    if surface_bounds {
        // A vertex unused by any face is not part of the surface placed on
        // the bed. Preserve it, but don't let it change the shared offset.
        for &index in mesh.triangles.iter().flatten() {
            let point = mesh
                .vertices
                .get(index as usize)
                .ok_or("面が存在しない頂点を参照しています。")?;
            for axis in 0..3 {
                let scaled = point[axis] * scale;
                low[axis] = low[axis].min(scaled);
                high[axis] = high[axis].max(scaled);
            }
        }
    }
    let mut offset = [0.0f64; 3];
    if center {
        offset[0] = -low[0].midpoint(high[0]);
        offset[1] = -low[1].midpoint(high[1]);
    }
    if bed {
        offset[2] = -low[2];
    }
    let transform =
        |point: [f64; 3]| std::array::from_fn::<_, 3, _>(|axis| point[axis] * scale + offset[axis]);
    if !mesh.vertices.iter().all(|&point| {
        transform(point)
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_COORDINATE)
    }) {
        return Err("倍率や位置が大きすぎて座標の範囲を超えます。倍率を見直してください。".into());
    }
    for point in &mut mesh.vertices {
        *point = transform(*point);
    }
    Ok(())
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn in_memory_imports_enforce_the_file_byte_limit() {
        let oversized = vec![b' '; MAX_IMPORT_BYTES as usize + 1];
        assert_eq!(
            parse_stl(&oversized, &|| false).unwrap_err(),
            TOO_MANY_BYTES
        );
        assert_eq!(
            parse_obj(&oversized, &|| false).unwrap_err(),
            TOO_MANY_BYTES
        );
        assert!(check_import_size(MAX_IMPORT_BYTES as usize).is_ok());
    }

    struct CountingReader {
        remaining: usize,
        reads: std::rc::Rc<std::cell::Cell<usize>>,
    }

    impl Read for CountingReader {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.reads.set(self.reads.get() + 1);
            if self.remaining == 0 {
                return Ok(0);
            }
            let count = buffer.len().min(self.remaining);
            buffer[..count].fill(0);
            self.remaining -= count;
            Ok(count)
        }
    }

    #[test]
    fn bounded_read_stops_between_chunks_when_cancelled() {
        let reads = std::rc::Rc::new(std::cell::Cell::new(0));
        let reader = CountingReader {
            remaining: 8 * 64 * 1024,
            reads: std::rc::Rc::clone(&reads),
        };
        let calls = std::cell::Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() >= 2
        };
        assert_eq!(
            read_bounded_bytes(reader, &stop).unwrap_err(),
            FileReadError::Cancelled
        );
        assert_eq!(reads.get(), 1, "only the first chunk was read");
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn bounded_read_rejects_more_than_the_import_cap() {
        let oversized = std::io::repeat(0).take(MAX_IMPORT_BYTES + 1);
        assert_eq!(
            read_bounded_bytes(oversized, &|| false).unwrap_err(),
            FileReadError::TooLarge
        );
    }

    #[test]
    fn ascii_stl_rejects_vertices_outside_a_complete_facet() {
        let vertices = "vertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\n";
        let valid = format!(
            "solid x\nfacet normal 0 0 1\nouter loop\n{vertices}endloop\nendfacet\nendsolid x\n"
        );
        assert_eq!(
            parse_stl(valid.as_bytes(), &|| false)
                .unwrap()
                .triangles
                .len(),
            1
        );
        let second = format!("{valid}{valid}");
        assert_eq!(
            parse_stl(second.as_bytes(), &|| false)
                .unwrap()
                .triangles
                .len(),
            2
        );
        for malformed in [
            format!("solid x\n{vertices}endsolid x\n"),
            format!(
                "solid x\nfacet normal 0 0 1\nouter loop\n{vertices}{vertices}endloop\nendfacet\nendsolid x\n"
            ),
            valid.replace("endfacet\n", ""),
            valid.replace("endloop\n", ""),
            format!("{valid}{vertices}"),
            valid.replace("outer loop\n", ""),
            valid.replace("vertex 1 0 0", "vertex 1 0 0 extra"),
        ] {
            assert!(
                parse_stl(malformed.as_bytes(), &|| false).is_err(),
                "{malformed}"
            );
        }
    }

    #[test]
    fn failed_placement_preserves_original_vertices_and_triangles() {
        let original = Mesh {
            vertices: vec![[1., 2., 3.], [2., 2., 3.], [1., 3., 3.]],
            triangles: vec![[0, 1, 2]],
        };
        for scale in [1e10, f64::MAX, 0., f64::NAN] {
            let mut mesh = original.clone();
            assert!(place(&mut mesh, scale, false, false).is_err());
            assert_eq!(mesh, original);
        }
        let mut mesh = original.clone();
        assert!(place(&mut mesh, f64::MAX, true, true).is_err());
        assert_eq!(mesh, original);
    }

    #[test]
    fn obj_predicate_budget_is_shared_across_faces() {
        let single = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        let double = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\nf 1 3 2\n";
        assert_eq!(
            parse_obj_with_budget(single, &|| false, 5)
                .unwrap()
                .triangles
                .len(),
            1
        );
        let error = parse_obj_with_budget(double, &|| false, 9).unwrap_err();
        assert!(error.contains("計算量上限"));
        assert_eq!(
            parse_obj_with_budget(double, &|| false, 10)
                .unwrap()
                .triangles
                .len(),
            2
        );
    }
}
