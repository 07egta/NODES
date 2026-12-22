//! Opt-in bounded file I/O. These APIs never return a partially decoded Project
//! or turn a raw STL scan into an indexed Mesh.
//!
//! The budget limits file bytes and explicit input buffers, NOT the allocator,
//! decoded graph, serializer scratch, filesystem cache, or the existing 128 KiB
//! atomic writer. Cancel/progress callbacks must be nonblocking and not panic.
//! Cancellation is cooperative; an OS read, flush, sync or rename can block.

use super::{
    MAX_PROJECT_BYTES, Project, ProjectWriter, atomic_write_after_staging, check_schema_version,
    parse_error,
};
use serde::Deserialize;
use std::cell::Cell;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::time::SystemTime;

const MIN_CHUNK_BYTES: usize = 50;
const MAX_CHUNK_BYTES: usize = 1024 * 1024;
const STL_HEADER: usize = 84;
const STL_RECORD: usize = 50;
const MAX_STL_COORDINATE: f64 = 1.0e9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoBudget {
    chunk_bytes: usize,
    max_file_bytes: u64,
}

impl IoBudget {
    /// The chunk budget is restricted to 50 B..=1 MiB; the file cap is explicit.
    /// Ordinary v1 projects are also subject to the original 8 MiB codec cap.
    pub fn new(chunk_bytes: usize, max_file_bytes: u64) -> Result<Self, String> {
        if !(MIN_CHUNK_BYTES..=MAX_CHUNK_BYTES).contains(&chunk_bytes) || max_file_bytes == 0 {
            return Err("I/O メモリ予算またはファイル上限が正しくありません。".into());
        }
        Ok(Self {
            chunk_bytes,
            max_file_bytes,
        })
    }

    fn project_cap(self) -> usize {
        self.max_file_bytes.min(MAX_PROJECT_BYTES as u64) as usize
    }
}

impl Default for IoBudget {
    fn default() -> Self {
        Self {
            chunk_bytes: 64 * 1024,
            max_file_bytes: 8 * 1024 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    ReadingProject,
    RetryingHeader,
    ValidatingProject,
    WritingProject,
    ScanningBinaryStl,
    ScanningXyz,
    /// Temporary file has been flushed and synced, but NOT published yet.
    Staged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub phase: Phase,
    /// Byte count within this phase, not a count of decoded geometry.
    pub bytes: u64,
    pub total: Option<u64>,
}

fn notify(progress: &dyn Fn(Progress), phase: Phase, bytes: u64, total: Option<u64>) {
    progress(Progress {
        phase,
        bytes,
        total,
    });
}

fn check_cancel(cancel: &dyn Fn() -> bool) -> io::Result<()> {
    if cancel() {
        // Interrupted would be retried by Read::read_exact / Write::write_all.
        Err(io::Error::other("計算を停止しました。"))
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct SourceStamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl SourceStamp {
    fn open(path: &Path, cap: u64) -> io::Result<(File, Self)> {
        // Check both the path and the opened handle, as the original codec does.
        if !fs::metadata(path)?.is_file() {
            return Err(io::Error::other("通常のファイルを指定してください。"));
        }
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(io::Error::other("通常のファイルを指定してください。"));
        }
        if metadata.len() > cap {
            return Err(io::Error::other("ファイルが I/O 上限を超えています。"));
        }
        Ok((
            file,
            Self {
                len: metadata.len(),
                modified: metadata.modified().ok(),
            },
        ))
    }

    // Detect length / timestamp changes on the same opened handle. This is not
    // a filesystem snapshot and cannot detect all concurrent in-place writes.
    fn verify(self, file: &File) -> io::Result<()> {
        let metadata = file.metadata()?;
        if metadata.len() != self.len || metadata.modified().ok() != self.modified {
            return Err(io::Error::other("読み込み中にファイルが変更されました。"));
        }
        Ok(())
    }
}

struct ExactReader<'a> {
    inner: &'a mut File,
    expected: u64,
    seen: u64,
    phase: Phase,
    cancel: &'a dyn Fn() -> bool,
    progress: &'a dyn Fn(Progress),
}

impl Read for ExactReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        check_cancel(self.cancel)?;
        if buffer.is_empty() {
            return Ok(0);
        }
        // Allow one sentinel byte to distinguish exact EOF from growing input.
        let limit =
            (buffer.len() as u64).min((self.expected - self.seen).saturating_add(1)) as usize;
        let n = loop {
            match self.inner.read(&mut buffer[..limit]) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => check_cancel(self.cancel)?,
                other => break other?,
            }
        };
        if n as u64 > self.expected - self.seen || (n == 0 && self.seen != self.expected) {
            return Err(io::Error::other(
                "読み込み中にファイルの長さが変わりました。",
            ));
        }
        self.seen += n as u64;
        if n != 0 {
            notify(self.progress, self.phase, self.seen, Some(self.expected));
        }
        check_cancel(self.cancel)?;
        Ok(n)
    }
}

fn read_project_source(
    file: &mut File,
    stamp: SourceStamp,
    budget: IoBudget,
    phase: Phase,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> io::Result<Vec<u8>> {
    notify(progress, phase, 0, Some(stamp.len));
    let expected = usize::try_from(stamp.len)
        .map_err(|_| io::Error::other("ファイルが I/O 上限を超えています。"))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(expected)
        .map_err(io::Error::other)?;
    bytes.resize(expected, 0);
    let mut reader = ExactReader {
        inner: file,
        expected: stamp.len,
        seen: 0,
        phase,
        cancel,
        progress,
    };
    let mut filled = 0usize;
    while filled < expected {
        let end = filled + budget.chunk_bytes.min(expected - filled);
        let n = reader.read(&mut bytes[filled..end])?;
        if n == 0 {
            return Err(io::Error::other(
                "読み込み中にファイルの長さが変わりました。",
            ));
        }
        filled += n;
    }
    // ExactReader permits one sentinel byte so growth after the last chunk is
    // rejected instead of being silently truncated at the observed length.
    let mut sentinel = [0u8; 1];
    if reader.read(&mut sentinel)? != 0 {
        return Err(io::Error::other(
            "読み込み中にファイルの長さが変わりました。",
        ));
    }
    Ok(bytes)
}

/// Read ordinary v1 .morph bytes once with bounded per-chunk progress, then
/// apply the same duplicate-member guard, primary decode, future-version
/// fallback, normalization and validation as decode_project from that source
/// buffer. A full Project is allocated; no partial graph is exposed. The caller
/// must only replace its active project on Ok.
pub fn load_project(
    path: &Path,
    budget: IoBudget,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> Result<Project, String> {
    let io_error = |e: io::Error| e.to_string();
    check_cancel(cancel).map_err(io_error)?;
    let (mut file, stamp) =
        SourceStamp::open(path, budget.project_cap() as u64).map_err(io_error)?;
    let bytes = read_project_source(
        &mut file,
        stamp,
        budget,
        Phase::ReadingProject,
        cancel,
        progress,
    )
    .map_err(io_error)?;
    check_cancel(cancel).map_err(io_error)?;
    stamp.verify(&file).map_err(io_error)?;
    #[derive(Deserialize)]
    struct Header {
        schema_version: u32,
    }
    // Same duplicate-member guard and typed explanation as the ordinary v1
    // decoder. Any other syntax error falls through to the decode/version path.
    let mut project = match serde_json::from_slice::<Project>(&bytes) {
        Ok(project) => {
            check_schema_version(project.schema_version)?;
            super::unique_json::reject_duplicates(&bytes, || {
                serde_json::from_slice::<Project>(&bytes).map_err(parse_error)
            })?;
            project
        }
        Err(error) => {
            notify(progress, Phase::RetryingHeader, 0, Some(stamp.len));
            check_cancel(cancel).map_err(io_error)?;
            let header = serde_json::from_slice::<Header>(&bytes);
            notify(progress, Phase::RetryingHeader, stamp.len, Some(stamp.len));
            check_cancel(cancel).map_err(io_error)?;
            stamp.verify(&file).map_err(io_error)?;
            if let Ok(header) = header {
                // A future schema keeps its version error even when the
                // document also carries duplicate members.
                check_schema_version(header.schema_version)?;
            }
            super::unique_json::reject_duplicates(&bytes, || {
                serde_json::from_slice::<Project>(&bytes).map_err(parse_error)
            })?;
            return Err(parse_error(error));
        }
    };
    check_cancel(cancel).map_err(io_error)?;
    stamp.verify(&file).map_err(io_error)?;
    notify(
        progress,
        Phase::ValidatingProject,
        stamp.len,
        Some(stamp.len),
    );
    check_cancel(cancel).map_err(io_error)?;
    crate::compatibility::normalize_legacy_inputs(&mut project.graph)?;
    project.validate_with_cancel(cancel)?;
    check_cancel(cancel).map_err(io_error)?;
    stamp.verify(&file).map_err(io_error)?;
    Ok(project)
}

struct ProgressWriter<'a, W> {
    inner: W,
    completed: &'a Cell<u64>,
    reported: u64,
    interval: u64,
    cap: u64,
    cancel: &'a dyn Fn() -> bool,
    progress: &'a dyn Fn(Progress),
}

impl<W: Write> Write for ProgressWriter<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        check_cancel(self.cancel)?;
        if bytes.len() as u64 > self.cap - self.completed.get() {
            return Err(io::Error::other("設定した作品 I/O 上限を超えています。"));
        }
        let n = self.inner.write(bytes)?;
        let count = self.completed.get() + n as u64;
        self.completed.set(count);
        if count - self.reported >= self.interval {
            notify(self.progress, Phase::WritingProject, count, None);
            self.reported = count;
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        check_cancel(self.cancel)?;
        self.inner.flush()
    }
}

/// Same ordinary v1 pretty JSON plus newline as persistence::save, using its
/// existing atomic staging, byte limiter and validation. This does NOT rotate
/// manual-save backups, just like persistence::save. Do not substitute it for
/// save_with_backup in the desktop until the backup owner integrates it.
pub fn save_project(
    path: &Path,
    project: &Project,
    budget: IoBudget,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> Result<(), String> {
    check_cancel(cancel).map_err(|e| e.to_string())?;
    project.validate_with_cancel(cancel)?;
    let completed = Cell::new(0);
    notify(progress, Phase::WritingProject, 0, None);
    atomic_write_after_staging(
        path,
        |file| {
            let mut writer = ProjectWriter {
                inner: ProgressWriter {
                    inner: file,
                    completed: &completed,
                    reported: 0,
                    interval: budget.chunk_bytes as u64,
                    cap: budget.project_cap() as u64,
                    cancel,
                    progress,
                },
                remaining: MAX_PROJECT_BYTES,
            };
            serde_json::to_writer_pretty(&mut writer, project).map_err(io::Error::other)?;
            writer.write_all(b"\n")?;
            notify(progress, Phase::WritingProject, completed.get(), None);
            check_cancel(cancel)
        },
        || {
            let bytes = completed.get();
            notify(progress, Phase::Staged, bytes, Some(bytes));
            check_cancel(cancel).map_err(|e| e.to_string())
        },
    )
}

/// Complete scan of raw binary STL records. Not a welded Mesh, not a topology
/// audit and not a statement that the source is valid for manufacturing.
/// Normals/attributes and degenerate records are left as authored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawStlSummary {
    pub raw_facets: u32,
    pub source_bytes: u64,
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// Explicit allocated record payload, excluding metadata / OS / writer.
    pub record_buffer_bytes: usize,
}

fn scan_stl(
    source: &Path,
    budget: IoBudget,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
    sink: &mut dyn Write,
) -> io::Result<RawStlSummary> {
    check_cancel(cancel)?;
    let (mut file, stamp) = SourceStamp::open(source, budget.max_file_bytes)?;
    let mut header = [0u8; STL_HEADER];
    file.read_exact(&mut header)?;
    let count = u32::from_le_bytes([header[80], header[81], header[82], header[83]]);
    let expected = STL_HEADER as u64 + STL_RECORD as u64 * u64::from(count);
    if count == 0 || expected != stamp.len {
        return Err(io::Error::other(
            "Binary STL の面数またはファイル長が不正です。",
        ));
    }
    // The buffer never grows with the input; each iteration processes whole
    // records. No per-facet allocation or retained point/mesh array.
    let records = budget.chunk_bytes / STL_RECORD;
    let buffer_len = records * STL_RECORD;
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(buffer_len)
        .map_err(io::Error::other)?;
    buffer.resize(buffer_len, 0u8);
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut remaining = u64::from(count);
    let mut completed = STL_HEADER as u64;
    notify(progress, Phase::ScanningBinaryStl, 0, Some(expected));
    check_cancel(cancel)?;
    sink.write_all(&header)?;
    while remaining != 0 {
        check_cancel(cancel)?;
        let n = remaining.min(records as u64) as usize;
        let chunk = &mut buffer[..n * STL_RECORD];
        file.read_exact(chunk)?;
        for record in chunk.as_chunks::<STL_RECORD>().0 {
            for vertex in record[12..48].as_chunks::<12>().0 {
                for (axis, bytes) in vertex.as_slice().as_chunks::<4>().0.iter().enumerate() {
                    let value = f64::from(f32::from_le_bytes(*bytes));
                    if !value.is_finite() || value.abs() > MAX_STL_COORDINATE {
                        return Err(io::Error::other("Binary STL の座標が不正です。"));
                    }
                    min[axis] = min[axis].min(value);
                    max[axis] = max[axis].max(value);
                }
            }
        }
        check_cancel(cancel)?;
        sink.write_all(chunk)?;
        remaining -= n as u64;
        completed += chunk.len() as u64;
        notify(
            progress,
            Phase::ScanningBinaryStl,
            completed,
            Some(expected),
        );
    }
    check_cancel(cancel)?;
    // Explicit EOF probe catches growth, even after the exact record count.
    let mut extra = [0u8; 1];
    loop {
        match file.read(&mut extra) {
            Ok(0) => break,
            Ok(_) => return Err(io::Error::other("Binary STL に余分なデータがあります。")),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => check_cancel(cancel)?,
            Err(e) => return Err(e),
        }
    }
    stamp.verify(&file)?;
    check_cancel(cancel)?;
    Ok(RawStlSummary {
        raw_facets: count,
        source_bytes: expected,
        min,
        max,
        record_buffer_bytes: buffer_len,
    })
}

/// Out-of-core bounding-box / facet-count scan, including files beyond the
/// ordinary import cap. No Mesh can be constructed from this summary.
pub fn scan_binary_stl(
    path: &Path,
    budget: IoBudget,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> Result<RawStlSummary, String> {
    scan_stl(path, budget, cancel, progress, &mut io::sink()).map_err(|e| e.to_string())
}

/// Byte-preserving binary STL copy, not mesh repair or format conversion.
/// Existing destination stays intact on invalid input, write failure or
/// cancellation before the atomic publication boundary. Retry restarts from
/// the beginning; no resumable checkpoint or partially visible result.
pub fn copy_binary_stl(
    source: &Path,
    destination: &Path,
    budget: IoBudget,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> Result<RawStlSummary, String> {
    check_cancel(cancel).map_err(|e| e.to_string())?;
    let result = Cell::new(None);
    atomic_write_after_staging(
        destination,
        |file| {
            let summary = scan_stl(source, budget, cancel, progress, file)?;
            result.set(Some(summary));
            Ok(())
        },
        || {
            let bytes = result.get().map_or(0, |s| s.source_bytes);
            notify(progress, Phase::Staged, bytes, Some(bytes));
            check_cancel(cancel).map_err(|e| e.to_string())
        },
    )?;
    result
        .get()
        .ok_or_else(|| "Binary STL の内部結果がありません。".into())
}

/// Complete, bounded-memory XYZ scan; empty/comment-only files have no bounds.
/// No point cloud is materialized and units are not inferred.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawXyzSummary {
    pub points: u64,
    pub source_bytes: u64,
    pub bounds: Option<([f64; 3], [f64; 3])>,
    /// Configured input + line payload buffers, not process RSS.
    pub buffer_bytes: usize,
}

fn scan_xyz_to(
    path: &Path,
    budget: IoBudget,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
    sink: &mut dyn Write,
) -> io::Result<RawXyzSummary> {
    check_cancel(cancel)?;
    let (mut file, stamp) = SourceStamp::open(path, budget.max_file_bytes)?;
    notify(progress, Phase::ScanningXyz, 0, Some(stamp.len));
    let mut reader = BufReader::with_capacity(
        budget.chunk_bytes,
        ExactReader {
            inner: &mut file,
            expected: stamp.len,
            seen: 0,
            phase: Phase::ScanningXyz,
            cancel,
            progress,
        },
    );
    // Limit even a single malformed/no-newline record. One sentinel byte
    // distinguishes exactly-at-budget from oversized lines.
    let mut line = Vec::new();
    line.try_reserve_exact(budget.chunk_bytes + 1)
        .map_err(io::Error::other)?;
    let mut points = 0u64;
    let mut line_number = 0u64;
    let mut bounds: Option<([f64; 3], [f64; 3])> = None;
    loop {
        check_cancel(cancel)?;
        line.clear();
        let n = (&mut reader)
            .take((budget.chunk_bytes + 1) as u64)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        if n > budget.chunk_bytes {
            return Err(io::Error::other(
                "XYZ の行が I/O チャンク予算を超えています。",
            ));
        }
        line_number += 1;
        let text = std::str::from_utf8(&line)
            .map_err(|_| io::Error::other("XYZはUTF-8で保存してください。"))?;
        if let Some(point) =
            crate::point_cloud::parse_xyz_line(text, line_number).map_err(io::Error::other)?
        {
            points += 1;
            if let Some((min, max)) = &mut bounds {
                for ((low, high), value) in min.iter_mut().zip(max.iter_mut()).zip(point) {
                    *low = low.min(value);
                    *high = high.max(value);
                }
            } else {
                bounds = Some((point, point));
            }
        }
        sink.write_all(&line)?;
    }
    drop(reader);
    stamp.verify(&file)?;
    check_cancel(cancel)?;
    Ok(RawXyzSummary {
        points,
        source_bytes: stamp.len,
        bounds,
        buffer_bytes: 2 * budget.chunk_bytes + 1,
    })
}

/// Out-of-core XYZ count/bounds only. The original in-memory decoder's
/// 128 MiB/1M point cap is unchanged. This inspection has its own file cap
/// and rejects a line longer than the configured chunk (including newline).
pub fn scan_xyz(
    path: &Path,
    budget: IoBudget,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> Result<RawXyzSummary, String> {
    scan_xyz_to(path, budget, cancel, progress, &mut io::sink()).map_err(|e| e.to_string())
}

/// Validate and atomically copy original XYZ bytes, including comments and
/// line endings. No coordinate reformatting, topology, or partial output.
pub fn copy_xyz(
    source: &Path,
    destination: &Path,
    budget: IoBudget,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> Result<RawXyzSummary, String> {
    check_cancel(cancel).map_err(|e| e.to_string())?;
    let result = Cell::new(None);
    atomic_write_after_staging(
        destination,
        |file| {
            result.set(Some(scan_xyz_to(source, budget, cancel, progress, file)?));
            Ok(())
        },
        || {
            let bytes = result.get().map_or(0, |s| s.source_bytes);
            notify(progress, Phase::Staged, bytes, Some(bytes));
            check_cancel(cancel).map_err(|e| e.to_string())
        },
    )?;
    result
        .get()
        .ok_or_else(|| "XYZ の内部結果がありません。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailAfter<W> {
        inner: W,
        remaining: usize,
    }

    impl<W: Write> Write for FailAfter<W> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.is_empty() {
                return Ok(0);
            }
            if self.remaining == 0 {
                return Err(io::Error::other("injected storage failure"));
            }
            let n = self
                .inner
                .write(&bytes[..bytes.len().min(self.remaining)])?;
            self.remaining -= n;
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.inner.flush()
        }
    }

    #[test]
    fn interrupted_xyz_copy_preserves_destination_and_retry() {
        let sequence =
            super::super::TEMP_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "nodes-stream-copy-failure-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let source = directory.join("source.xyz");
        let destination = directory.join("destination.xyz");
        let bytes = b"1 2 3\n".repeat(60_000);
        fs::write(&source, &bytes).unwrap();
        fs::write(&destination, b"previous").unwrap();
        let budget = IoBudget::default();
        let outcome = atomic_write_after_staging(
            &destination,
            |file| {
                let mut sink = FailAfter {
                    inner: file,
                    remaining: 256 * 1024,
                };
                scan_xyz_to(&source, budget, &|| false, &|_| {}, &mut sink)?;
                Ok(())
            },
            || panic!("failed staging must never reach the publication callback"),
        );
        assert!(outcome.is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"previous");
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 2);
        assert_eq!(
            copy_xyz(&source, &destination, budget, &|| false, &|_| {})
                .unwrap()
                .points,
            60_000
        );
        assert_eq!(fs::read(&destination).unwrap(), bytes);
        fs::remove_dir_all(directory).unwrap();
    }
}
