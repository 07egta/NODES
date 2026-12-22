//! Versioned project files, bounded undo history, and validated mesh export.
//!
//! Writes are prepared next to the destination, flushed to disk, and renamed in one
//! operation. A failed write or rename leaves the old destination untouched.

pub mod streaming;

use crate::model::{Graph, Mesh, NodeId, Tree, Value};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub mod ports;
mod publication;
pub use publication::publish_staged_file_no_replace;
pub(crate) mod unique_json;

pub const SCHEMA_VERSION: u32 = 1;
/// The ordinary editor refused a file accepted by the existing V2 port decoder.
pub const TAGGED_PORT_OPEN_REASON: &str =
    "この作品は複数出力の試験形式 v2 です。通常のエディタでは開けません。";
pub const MAX_PROJECT_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const PROJECT_TOO_LARGE_MESSAGE: &str = "作品ファイルが大きすぎます。上限は 8 MB です。";
/// Reports whether the recovery encoder rejected a project for exceeding its size limit.
pub fn is_project_too_large(error: &str) -> bool {
    error == PROJECT_TOO_LARGE_MESSAGE
}
/// Maximum UTF-8 byte length of a project name, as enforced by `validate`.
pub const MAX_PROJECT_NAME_BYTES: usize = 1024;
/// Lowest positive overview zoom needed for the supported node coordinate range.
pub const MIN_CANVAS_ZOOM: f32 = 0.000_001;
pub const MAX_CONTROLS: usize = 1024;
pub const HISTORY_LIMIT: usize = 64;
const MAX_EXPORT_VERTICES: usize = 2_000_000;
const MAX_EXPORT_TRIANGLES: usize = 2_000_000;
const MAX_COORDINATE: f64 = 1.0e9;
const WELD_QUANTIZATION: f64 = 1.0e6;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub schema_version: u32,
    pub name: String,
    pub graph: Graph,
    #[serde(default)]
    pub pan: [f32; 2],
    #[serde(default = "default_zoom")]
    pub zoom: f32,
    /// Number nodes shown on the operation panel, in display order.
    ///
    /// Stale and non-Number IDs are kept as written: the panel filters them at
    /// display time so deleting a node never makes an already-saved file
    /// unsavable. Files without this field load with an empty list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<NodeId>,
    /// Independent document-local CAD objects, separate from graph preview.
    #[serde(
        default,
        skip_serializing_if = "crate::cad_scene::CadScene::is_pristine"
    )]
    pub cad_scene: crate::cad_scene::CadScene,
}

fn default_zoom() -> f32 {
    1.0
}

impl Project {
    pub fn new(name: impl Into<String>, graph: Graph) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            name: name.into(),
            graph,
            pan: [32.0, 100.0],
            zoom: 1.0,
            controls: Vec::new(),
            cad_scene: crate::cad_scene::CadScene::default(),
        }
    }

    /// Whether this node is already marked for the operation panel.
    pub fn is_control(&self, id: NodeId) -> bool {
        self.controls.contains(&id)
    }

    /// Mark or unmark a node. Duplicate entries are collapsed first.
    pub fn toggle_control(&mut self, id: NodeId) {
        self.dedupe_controls();
        if let Some(index) = self.controls.iter().position(|&control| control == id) {
            self.controls.remove(index);
        } else {
            self.controls.push(id);
        }
    }

    /// Move a marked node by `offset` positions, clamped to the visible list.
    /// Returns whether the order changed. Duplicate entries are collapsed
    /// before moving so the stored order stays stable and deduplicated.
    pub fn move_control(&mut self, id: NodeId, offset: isize) -> bool {
        self.dedupe_controls();
        let Some(index) = self.controls.iter().position(|&control| control == id) else {
            return false;
        };
        let target = (index as isize + offset).clamp(0, self.controls.len() as isize - 1) as usize;
        if target == index {
            return false;
        }
        let control = self.controls.remove(index);
        self.controls.insert(target, control);
        true
    }

    /// Remove every mark for this node. Returns whether anything was removed.
    pub fn remove_control(&mut self, id: NodeId) -> bool {
        self.dedupe_controls();
        let before = self.controls.len();
        self.controls.retain(|&control| control != id);
        self.controls.len() != before
    }

    fn dedupe_controls(&mut self) {
        let mut seen = BTreeSet::new();
        self.controls.retain(|control| seen.insert(*control));
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_with_cancel(&|| false)
    }

    pub(crate) fn validate_with_cancel(&self, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        check_schema_version(self.schema_version)?;
        if !valid_project_name(&self.name) {
            return Err("作品名が長すぎるか、使えない文字が含まれています。".into());
        }
        if self.pan.iter().any(|v| !v.is_finite() || v.abs() > 1.0e7)
            || !self.zoom.is_finite()
            || !(MIN_CANVAS_ZOOM..=8.0).contains(&self.zoom)
        {
            return Err("キャンバスの位置または拡大率が正しくありません。".into());
        }
        if self.controls.len() > MAX_CONTROLS {
            return Err(format!("操作盤の登録は {MAX_CONTROLS} 件までです。"));
        }
        self.graph.validate_with_cancel(cancel)?;
        // Cluster validation checks its topology and exposed ports but does not
        // validate embedded fixed values or annotations. Do not call full
        // Graph::validate on a definition: its nested cluster references are
        // resolved in the outer project, not in the definition's empty table.
        for definition in &self.graph.clusters {
            crate::annotations::validate(&definition.graph)
                .and_then(|()| crate::baked::validate_payloads(&definition.graph, cancel))
                .map_err(|error| format!("部品「{}」: {error}", definition.name))?;
        }
        self.cad_scene.validate(&self.graph, cancel)
    }
}

/// The same limits `Project::validate` applies. Editors use this predicate so
/// they cannot accept a name that a later save would reject.
pub fn valid_project_name(name: &str) -> bool {
    name.len() <= MAX_PROJECT_NAME_BYTES && !name.chars().any(|c| c == '\0')
}

fn check_schema_version(version: u32) -> Result<(), String> {
    if version != SCHEMA_VERSION {
        return Err(format!(
            "この作品は形式 v{} です。このアプリで読める形式は v{} です。",
            version, SCHEMA_VERSION
        ));
    }
    Ok(())
}

fn parse_error(e: serde_json::Error) -> String {
    let detail: String = e.to_string().chars().take(300).collect();
    format!(
        "作品の内容を読み取れませんでした（{} 行目）: {}",
        e.line(),
        detail
    )
}

pub(crate) fn read_project_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = fs::metadata(path).map_err(|e| format!("作品を開けませんでした: {e}"))?;
    if !metadata.is_file() {
        return Err("作品には通常のファイルを指定してください。".into());
    }
    let file = File::open(path).map_err(|e| format!("作品を開けませんでした: {e}"))?;
    if !file
        .metadata()
        .map_err(|e| format!("作品を開けませんでした: {e}"))?
        .is_file()
    {
        return Err("作品には通常のファイルを指定してください。".into());
    }
    let mut bytes = Vec::new();
    file.take((MAX_PROJECT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("作品を読み込めませんでした: {e}"))?;
    if bytes.len() > MAX_PROJECT_BYTES {
        return Err(PROJECT_TOO_LARGE_MESSAGE.into());
    }
    Ok(bytes)
}

/// Read into a separate value. The caller only replaces its open project on success.
pub fn load(path: &Path) -> Result<Project, String> {
    decode_project(&read_project_bytes(path)?)
}

/// Open and retain the exact bounded bytes that produced this document.
pub fn load_with_bytes(path: &Path) -> Result<(Project, Vec<u8>), String> {
    let bytes = read_project_bytes(path)?;
    let project = decode_project(&bytes)?;
    Ok((project, bytes))
}

/// Decode a bounded v1 project without silently discarding unknown fields.
/// Future versions are reported before interpreting their graph; callers must
/// leave the original file untouched on error.
pub fn decode_project(bytes: &[u8]) -> Result<Project, String> {
    if bytes.len() > MAX_PROJECT_BYTES {
        return Err(PROJECT_TOO_LARGE_MESSAGE.into());
    }
    // Reject ambiguous duplicate object members (for example inside raw baked
    // values or CAD metadata maps) instead of silently keeping the last one.
    // Non-duplicate syntax errors keep the existing parse/future-version path.
    unique_json::reject_duplicates(bytes, || {
        serde_json::from_slice::<Project>(bytes).map_err(parse_error)
    })?;
    #[derive(Deserialize)]
    struct Header {
        schema_version: u32,
    }
    // Parse the project once on the common path. A future schema that no longer
    // fits `Project` is still recognized from its lightweight envelope below, so
    // it keeps the explicit version error instead of a confusing structural one.
    let mut project: Project = match serde_json::from_slice::<Project>(bytes) {
        Ok(project) => project,
        Err(error) => {
            let header: Header = match serde_json::from_slice::<Header>(bytes) {
                Ok(header) => header,
                Err(_) => return Err(parse_error(error)),
            };
            // Only offer the typed editor for files its own decoder accepts.
            // Use the same bounded bytes; an unknown or invalid v2 file keeps
            // the generic version error. No fallback can replace this project.
            if header.schema_version == crate::multi_port::PORT_SCHEMA_VERSION
                && crate::multi_port::PortProject::decode(bytes).is_ok()
            {
                return Err(TAGGED_PORT_OPEN_REASON.into());
            }
            check_schema_version(header.schema_version)?;
            return Err(parse_error(error));
        }
    };
    check_schema_version(project.schema_version)?;
    crate::compatibility::normalize_legacy_inputs(&mut project.graph)?;
    project.validate()?;
    Ok(project)
}

#[cfg(test)]
#[test]
fn typed_open_hint_does_not_classify_unknown_or_damaged_files_as_editable() {
    for (bytes, generic_prefix) in [
        (
            br#"{"schema_version":2,"format":"some-other-v2","project":{},"wires":[]}"#.as_slice(),
            "この作品は形式 v2 です。",
        ),
        (
            br#"{"schema_version":2,"format":"nodes-port-graph","project":{},"wires":[]}"#
                .as_slice(),
            "この作品は形式 v2 です。",
        ),
        (
            br#"{"schema_version":999,"format":"nodes-port-graph","project":{},"wires":[]}"#
                .as_slice(),
            "この作品は形式 v999 です。",
        ),
        (
            br#"{"schema_version":2,"format":"nodes-port-graph","project":"#.as_slice(),
            "作品の内容を読み取れませんでした",
        ),
    ] {
        let error = decode_project(bytes).unwrap_err();
        assert_ne!(error, TAGGED_PORT_OPEN_REASON);
        assert!(error.starts_with(generic_prefix), "{error}");
    }
}

/// Streaming limit: reject a large project while serializing into its temporary
/// file, rather than building an unbounded pretty-printed byte vector in RAM.
struct ProjectWriter<W> {
    inner: W,
    remaining: usize,
    size_exhausted: bool,
}

impl<W: Write> ProjectWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            remaining: MAX_PROJECT_BYTES,
            size_exhausted: false,
        }
    }
}

impl<W: Write> Write for ProjectWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.remaining {
            self.size_exhausted = true;
            return Err(std::io::Error::other(PROJECT_TOO_LARGE_MESSAGE));
        }
        let written = self.inner.write(bytes)?;
        self.remaining -= written;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Check the existing pretty-printed project size without allocating a copy.
/// The caller has already validated the candidate document.
pub(crate) fn check_encoded_size(project: &Project) -> Result<(), String> {
    let mut writer = ProjectWriter::new(std::io::sink());
    serde_json::to_writer_pretty(&mut writer, project).map_err(|e| e.to_string())?;
    writer.write_all(b"\n").map_err(|e| e.to_string())
}

struct EncodeFailure {
    message: String,
    size_exhausted: bool,
}

fn encode_pretty_project(project: &Project) -> Result<Vec<u8>, EncodeFailure> {
    let mut writer = ProjectWriter::new(Vec::new());
    if let Err(error) = serde_json::to_writer_pretty(&mut writer, project) {
        return Err(EncodeFailure {
            message: error.to_string(),
            size_exhausted: writer.size_exhausted,
        });
    }
    if let Err(error) = writer.write_all(b"\n") {
        return Err(EncodeFailure {
            message: error.to_string(),
            size_exhausted: writer.size_exhausted,
        });
    }
    Ok(writer.inner)
}

/// Encode the same bounded ordinary v1 bytes as manual save, for a caller
/// that will publish an independent, non-overwriting copy.
pub fn encode_normal_copy(project: &Project) -> Result<Vec<u8>, String> {
    project.validate()?;
    encode_pretty_project(project).map_err(|failure| failure.message)
}

pub fn save(path: &Path, project: &Project) -> Result<(), String> {
    save_after_staging(path, project, || Ok(()))
}

fn save_after_staging(
    path: &Path,
    project: &Project,
    after_staging: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    project.validate()?;
    atomic_write_after_staging(
        path,
        |file| {
            let mut bounded = ProjectWriter::new(file);
            serde_json::to_writer_pretty(&mut bounded, project).map_err(std::io::Error::other)?;
            bounded.write_all(b"\n")
        },
        after_staging,
    )
}

/// Publish a restored document at a NEW path. The ordinary v1 codec is reused;
/// publication is an atomic no-replace operation where the filesystem supports
/// one (hard link, or a Windows no-replace rename), even if a competing process
/// creates the destination after staging. Other filesystems copy into an
/// exclusive `create_new` destination and never expose a partial replacement.
pub fn save_recovered_copy(path: &Path, project: &Project) -> Result<(), String> {
    let bytes = encode_normal_copy(project)?;
    publish_after_staging(path, |file| file.write_all(&bytes), || Ok(()), false)
}

/// Atomically replace a small auxiliary file (such as desktop settings).
/// The parent directory must exist. Failed writes keep the previous file intact.
pub fn save_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    atomic_write(path, |file| file.write_all(bytes))
}

/// Manual saves retain the previous validated document, byte for byte, in a
/// per-filename backup directory. The v1 file itself is unchanged. A broken,
/// unsupported, or read-only destination is never replaced by this operation.
/// An unsuccessful staging write never rotates the backup. If the backup
/// cannot be written, the manual save still fails before replacement.
/// A target observed absent at entry is published without replacing any
/// competing file; filesystems without hard-link support use a no-replace
/// rename or an exclusive copy instead of failing.
pub fn save_with_backup(path: &Path, project: &Project) -> Result<(), String> {
    save_with_backup_before_publish(path, project, || Ok(()))
}

// Keep the real publication in the fault-injection path. The callback runs
// after staging, and after backup publication when replacing an existing file.
fn save_with_backup_before_publish(
    path: &Path,
    project: &Project,
    before_publish: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if !writable_target(path)? {
        // Reuse the durable no-replace publication already used for project
        // copies. A competing destination must not be backed up or replaced.
        let bytes = encode_normal_copy(project)?;
        return ports::publish_new_after_staging(path, &bytes, before_publish);
    }
    save_after_staging(path, project, || {
        if writable_target(path)? {
            let previous = read_project_bytes(path)?;
            backup_previous(path, &previous)?;
        }
        before_publish()
    })
}

fn backup_directory(path: &Path) -> Result<PathBuf, String> {
    let name = path
        .file_name()
        .ok_or_else(|| "保存先のファイル名を指定してください。".to_string())?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let root = parent.join(".nodes-backups");
    ensure_backup_directory(&root)?;
    let directory = root.join(name);
    ensure_backup_directory(&directory)?;
    Ok(directory)
}

fn backup_previous(path: &Path, previous: &[u8]) -> Result<(), String> {
    decode_project(previous).map_err(|e| {
        format!("既存作品を安全にバックアップできません。別名で保存してください: {e}")
    })?;
    backup_project_bytes(path, previous)
}

/// Retain already-validated source bytes, without re-encoding or normalizing.
fn backup_project_bytes(path: &Path, previous: &[u8]) -> Result<(), String> {
    let backup = backup_directory(path)?.join("previous.morph");
    atomic_write(&backup, |file| file.write_all(previous))
        .map_err(|e| format!("バックアップに失敗しました: {e}"))
}

const SAVE_LOCK_HEADER: &str = "nodes-save-lock-v1";
const SAVE_LOCK_RECOVERY_NAME: &str = "save.lock.recover";
const INVALID_LOCK_READ_ATTEMPTS: u32 = 5;
const INVALID_LOCK_RETRY_DELAY: Duration = Duration::from_millis(10);

#[derive(Clone, Debug, PartialEq, Eq)]
struct SaveLockOwner {
    pid: u32,
    timestamp_ns: u128,
    nonce: u64,
}

impl SaveLockOwner {
    fn current() -> Self {
        let timestamp_ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Self {
            pid: std::process::id(),
            timestamp_ns,
            nonce: TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed),
        }
    }

    fn encode(&self) -> String {
        format!(
            "{SAVE_LOCK_HEADER}\npid={}\ntimestamp_ns={}\nnonce={}\n",
            self.pid, self.timestamp_ns, self.nonce
        )
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 512 {
            return None;
        }
        let text = std::str::from_utf8(bytes).ok()?;
        let mut lines = text.lines();
        if lines.next()? != SAVE_LOCK_HEADER {
            return None;
        }
        let mut pid = None;
        let mut timestamp_ns = None;
        let mut nonce = None;
        for line in lines {
            let (key, value) = line.split_once('=')?;
            match key {
                "pid" => {
                    if pid.is_some() {
                        return None;
                    }
                    let value: u32 = value.parse().ok()?;
                    if value == 0 {
                        return None;
                    }
                    pid = Some(value);
                }
                "timestamp_ns" => {
                    if timestamp_ns.is_some() {
                        return None;
                    }
                    timestamp_ns = Some(value.parse().ok()?);
                }
                "nonce" => {
                    if nonce.is_some() {
                        return None;
                    }
                    nonce = Some(value.parse().ok()?);
                }
                _ => return None,
            }
        }
        Some(Self {
            pid: pid?,
            timestamp_ns: timestamp_ns?,
            nonce: nonce?,
        })
    }
}

#[cfg(windows)]
fn process_is_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return false;
    }
    // SAFETY: OpenProcess is called with a query-only access mask, no handle
    // inheritance, and a PID value; the returned handle is checked for null
    // and closed on every non-null path below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        let error = io::Error::last_os_error();
        // ERROR_INVALID_PARAMETER means no such process. Any other failure,
        // including ERROR_ACCESS_DENIED for a protected process, may still be
        // a live owner; fail closed and do not steal its lock.
        return error.raw_os_error() != Some(ERROR_INVALID_PARAMETER as i32);
    }
    let mut exit_code = 0u32;
    // SAFETY: handle is a live process handle returned by OpenProcess with
    // PROCESS_QUERY_LIMITED_INFORMATION and exit_code is a valid out-pointer.
    let queried = unsafe { GetExitCodeProcess(handle, &mut exit_code) };
    // SAFETY: handle is owned by this function and is not used afterwards.
    let _ = unsafe { CloseHandle(handle) };
    if queried == 0 {
        return true;
    }
    exit_code == STILL_ACTIVE as u32
}

#[cfg(unix)]
// SAFETY: declares the standard POSIX kill(2) signature; signal 0 only checks
// process existence and permissions and sends no signal.
unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

#[cfg(unix)]
fn process_is_alive(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: kill(2) is called with signal 0, which performs only existence
    // and permission checks; it has no memory-safety preconditions.
    let result = unsafe { kill(pid, 0) };
    if result == 0 {
        return true;
    }
    // ESRCH is 3 on Unix platforms supported here: the process is gone.
    // EPERM (and any unknown errno) means the process may still exist.
    io::Error::last_os_error().raw_os_error() != Some(3)
}

#[cfg(not(any(unix, windows)))]
fn process_is_alive(pid: u32) -> bool {
    pid != 0
}

enum SaveLockState {
    Missing,
    Owner(SaveLockOwner),
    Invalid,
}

fn read_save_lock_state(lock: &Path) -> io::Result<SaveLockState> {
    for attempt in 0..INVALID_LOCK_READ_ATTEMPTS {
        match fs::read(lock) {
            Ok(bytes) => {
                if let Some(owner) = SaveLockOwner::parse(&bytes) {
                    return Ok(SaveLockState::Owner(owner));
                }
                if attempt + 1 == INVALID_LOCK_READ_ATTEMPTS {
                    return Ok(SaveLockState::Invalid);
                }
                // A concurrent creator may still be filling an exclusive-copy
                // lock file on a filesystem without atomic rename/link.
                std::thread::sleep(INVALID_LOCK_RETRY_DELAY);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(SaveLockState::Missing);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(SaveLockState::Invalid)
}

fn publish_save_lock(directory: &Path, lock: &Path, owner: &SaveLockOwner) -> io::Result<()> {
    let content = owner.encode();
    let mut staged = None;
    for _ in 0..32 {
        let candidate = directory.join(format!(
            ".save-lock-{}-{}.tmp",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                staged = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    let Some((staged_path, mut file)) = staged else {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "保存ロック用の一時ファイル名を確保できませんでした",
        ));
    };
    let written = file
        .write_all(content.as_bytes())
        .and_then(|()| file.flush())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = written {
        let _ = fs::remove_file(&staged_path);
        return Err(error);
    }
    // The lock path never exposes an empty or partial owner record while
    // another cooperating writer could mistake it for a corrupt stale lock.
    let published = publish_staged_file_no_replace(&staged_path, lock);
    let _ = fs::remove_file(&staged_path);
    published
}

fn remove_owned_save_lock(path: &Path, owner: &SaveLockOwner) -> io::Result<()> {
    match fs::read(path) {
        Ok(bytes) if SaveLockOwner::parse(&bytes).as_ref() == Some(owner) => {}
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

struct RecoveryGuard {
    path: PathBuf,
    owner: SaveLockOwner,
}

impl Drop for RecoveryGuard {
    fn drop(&mut self) {
        let _ = remove_owned_save_lock(&self.path, &self.owner);
    }
}

/// Serialize stale-lock recovery so two processes cannot both remove a dead
/// lock and then race to delete each other's newly acquired live lock.
fn acquire_recovery_guard(directory: &Path) -> io::Result<RecoveryGuard> {
    let path = directory.join(SAVE_LOCK_RECOVERY_NAME);
    let owner = SaveLockOwner::current();
    let content = owner.encode();
    for attempt in 0..100u32 {
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let written = file
                    .write_all(content.as_bytes())
                    .and_then(|()| file.flush());
                drop(file);
                if let Err(error) = written {
                    let _ = remove_owned_save_lock(&path, &owner);
                    return Err(error);
                }
                return Ok(RecoveryGuard { path, owner });
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if attempt >= 10 && attempt % 10 == 0 {
                    match read_save_lock_state(&path) {
                        Ok(SaveLockState::Missing) => continue,
                        Ok(SaveLockState::Owner(existing)) if !process_is_alive(existing.pid) => {
                            let _ = remove_owned_save_lock(&path, &existing);
                            continue;
                        }
                        Ok(SaveLockState::Invalid) if attempt >= 50 => {
                            let _ = fs::remove_file(&path);
                        }
                        Ok(_) | Err(_) => {}
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "別のプロセスが保存ロックを回復中です",
    ))
}

fn recover_stale_save_lock(directory: &Path, lock: &Path) -> io::Result<bool> {
    let _guard = acquire_recovery_guard(directory)?;
    match read_save_lock_state(lock)? {
        SaveLockState::Missing => Ok(true),
        SaveLockState::Owner(owner) if process_is_alive(owner.pid) => Ok(false),
        SaveLockState::Owner(_) | SaveLockState::Invalid => match fs::remove_file(lock) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(error) => Err(error),
        },
    }
}

fn lease_error(error: io::Error) -> String {
    format!("保存ロックを取得できません。別名で保存してください: {error}")
}

/// One cooperating GUI writer per destination. The lease carries an owner PID,
/// timestamp and nonce; a dead or corrupt lease is recovered under a short
/// recovery guard, while a live cooperating writer's lease is never removed.
struct SaveLease(PathBuf, SaveLockOwner);

impl SaveLease {
    fn acquire(path: &Path) -> Result<Self, String> {
        let directory = backup_directory(path)?;
        let lock = directory.join("save.lock");
        let owner = SaveLockOwner::current();
        let mut last_conflict: Option<io::Error> = None;
        for _ in 0..16 {
            match publish_save_lock(&directory, &lock, &owner) {
                Ok(()) => match read_save_lock_state(&lock) {
                    Ok(SaveLockState::Owner(found)) if found == owner => {
                        return Ok(Self(lock, owner));
                    }
                    Ok(SaveLockState::Owner(_)) => {
                        return Err(lease_error(io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            "別のプロセスが保存ロックを取得しました",
                        )));
                    }
                    Ok(SaveLockState::Missing) | Ok(SaveLockState::Invalid) => {
                        let _ = remove_owned_save_lock(&lock, &owner);
                        continue;
                    }
                    Err(error) => {
                        let _ = remove_owned_save_lock(&lock, &owner);
                        return Err(lease_error(error));
                    }
                },
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    last_conflict = Some(error);
                    match read_save_lock_state(&lock) {
                        Ok(SaveLockState::Owner(existing)) if process_is_alive(existing.pid) => {
                            return Err(lease_error(last_conflict.take().unwrap_or_else(|| {
                                io::Error::new(
                                    io::ErrorKind::AlreadyExists,
                                    "別のプロセスが保存中です",
                                )
                            })));
                        }
                        Ok(SaveLockState::Owner(_)) | Ok(SaveLockState::Invalid) => {
                            match recover_stale_save_lock(&directory, &lock) {
                                Ok(true) => continue,
                                Ok(false) => {
                                    return Err(lease_error(last_conflict.take().unwrap_or_else(
                                        || {
                                            io::Error::new(
                                                io::ErrorKind::AlreadyExists,
                                                "別のプロセスが保存中です",
                                            )
                                        },
                                    )));
                                }
                                Err(error) => return Err(lease_error(error)),
                            }
                        }
                        Ok(SaveLockState::Missing) => continue,
                        Err(error) => return Err(lease_error(error)),
                    }
                }
                Err(error) => return Err(lease_error(error)),
            }
        }
        Err(lease_error(last_conflict.unwrap_or_else(|| {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "保存ロックの取得が競合しました",
            )
        })))
    }
}

impl Drop for SaveLease {
    fn drop(&mut self) {
        let _ = remove_owned_save_lock(&self.0, &self.1);
    }
}

fn require_source(path: &Path, expected: Option<&[u8]>) -> Result<(), String> {
    let matches = match (writable_target(path)?, expected) {
        (false, None) => true,
        (true, Some(bytes)) => read_project_bytes(path)?.as_slice() == bytes,
        _ => false,
    };
    if matches {
        Ok(())
    } else {
        Err(
            "保存競合: 作品が別のプロセスで変更されました。再読込または別名保存してください。"
                .into(),
        )
    }
}

/// Manual GUI save with exact source comparison and a cooperating writer lease.
/// None means the destination must not exist. Returns the actual written bytes.
/// Uncooperative writers can still race the final OS rename; this is not a
/// filesystem-wide compare-and-swap and makes no such guarantee.
pub fn save_with_backup_checked(
    path: &Path,
    project: &Project,
    expected: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    require_source(path, expected)?;
    let _lease = SaveLease::acquire(path)?;
    require_source(path, expected)?;
    let bytes = encode_normal_copy(project)?;
    if expected.is_none() {
        // An absent destination uses main's durable no-replace publication,
        // so a file created meanwhile is never backed up or replaced.
        ports::publish_new_after_staging(path, &bytes, || require_source(path, None))?;
        return Ok(bytes);
    }
    atomic_write_after_staging(
        path,
        |file| file.write_all(&bytes),
        || {
            require_source(path, expected)?;
            if let Some(previous) = expected {
                backup_previous(path, previous)?;
            }
            require_source(path, expected)
        },
    )?;
    Ok(bytes)
}
/// Do not follow a symlink into an unrelated backup directory.
fn ensure_backup_directory(path: &Path) -> Result<(), String> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            match fs::symlink_metadata(path) {
                Ok(metadata) if metadata.file_type().is_dir() => Ok(()),
                _ => Err("バックアップ先が通常のフォルダーではありません。".into()),
            }
        }
        Err(e) => Err(format!("バックアップ先を作成できませんでした: {e}")),
    }
}

/// Unlike opening a file for writing, rename on Unix can replace a read-only
/// file if its parent is writable. Reject such a destination explicitly.
/// Also refuse to replace symlinks, directories and special files.
fn writable_target(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.file_type().is_file() {
                return Err("保存先には通常のファイル名を指定してください。".into());
            }
            if metadata.permissions().readonly() {
                return Err("保存先は読み取り専用です。別名で保存してください。".into());
            }
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("保存先を確認できませんでした: {e}")),
    }
}

pub(crate) fn atomic_write(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> std::io::Result<()>,
) -> Result<(), String> {
    atomic_write_after_staging(path, write, || Ok(()))
}

fn atomic_write_after_staging(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> std::io::Result<()>,
    after_staging: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    publish_after_staging(path, write, after_staging, true)
}

fn publish_after_staging(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> std::io::Result<()>,
    after_staging: impl FnOnce() -> Result<(), String>,
    replace: bool,
) -> Result<(), String> {
    publish_after_staging_with(
        path,
        write,
        after_staging,
        replace,
        publish_staged_file_no_replace,
    )
}

fn publish_after_staging_with(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> std::io::Result<()>,
    after_staging: impl FnOnce() -> Result<(), String>,
    replace: bool,
    publish_new: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<(), String> {
    path.file_name()
        .ok_or_else(|| "保存先のファイル名を指定してください。".to_string())?;
    let check_target = || -> Result<(), String> {
        if writable_target(path)? && !replace {
            return Err(
                "復元した作品は既存ファイルに上書きできません。新しい名前を指定してください。"
                    .into(),
            );
        }
        Ok(())
    };
    check_target()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !parent.is_dir() {
        return Err("保存先のフォルダーが見つかりません。".into());
    }
    let mut temporary: Option<(PathBuf, File)> = None;
    for _ in 0..32 {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        // Do not append to the destination basename: it may already be at the
        // filesystem component-length limit. Keep the staging name short.
        let candidate = parent.join(format!(".morphlet-{}-{sequence}.tmp", std::process::id()));
        if candidate == path {
            continue;
        }
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temporary = Some((candidate, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("保存用ファイルを作成できませんでした: {e}")),
        }
    }
    let Some((temporary_path, file)) = temporary else {
        return Err("保存用ファイルの名前を確保できませんでした。".into());
    };
    let mut file = BufWriter::with_capacity(128 * 1024, file);
    let written = write(&mut file)
        .and_then(|_| file.flush())
        .and_then(|_| file.get_ref().sync_all());
    drop(file);
    if let Err(e) = written {
        let _ = fs::remove_file(&temporary_path);
        return Err(format!(
            "書き込みに失敗しました。元のファイルは保持されています: {e}"
        ));
    }
    // Rotate backups only once the replacement bytes are durable and a
    // current target check succeeds. Neither the check nor the second one
    // after the callback makes the two file renames an atomic transaction.
    let before_rename = check_target()
        .and_then(|()| after_staging())
        .and_then(|()| check_target());
    if let Err(e) = before_rename {
        let _ = fs::remove_file(&temporary_path);
        return Err(e);
    }
    // A normal save uses rename without removing the old destination first.
    // A recovery copy uses a no-replace publication at the boundary (hard link,
    // Windows no-replace rename, or exclusive copy); the earlier existence
    // checks alone would leave a race between processes.
    let published = if replace {
        fs::rename(&temporary_path, path)
    } else {
        publish_new(&temporary_path, path)
    };
    if let Err(e) = published {
        let _ = fs::remove_file(&temporary_path);
        return Err(if replace {
            format!(
                "保存先を更新できませんでした。別のアプリで開いていないか確認してください。元のファイルは保持されています: {e}"
            )
        } else {
            format!(
                "復元先を作成できませんでした。新しい名前を指定するか、保存先の状態を確認してください。元のファイルは保持されています: {e}"
            )
        });
    }
    if !replace {
        // Publication already succeeded. If cleanup fails, the hidden staging
        // alias remains but the destination is a complete, synced file.
        let _ = fs::remove_file(&temporary_path);
    }
    // Persist the directory entry on platforms that permit opening directories.
    // Windows does not; the already-flushed file remains a successful save.
    #[cfg(unix)]
    if let Ok(directory) = File::open(parent) {
        let _ = directory.sync_all();
    }
    Ok(())
}

/// A recovery slot belongs to one editing session/document. Dropping it never
/// deletes the last snapshot: only a successful manual save may clear its own
/// slot. Another NODES process can write to a different slot independently.
pub struct RecoverySlot {
    path: PathBuf,
    /// Directory that contains the per-session `recovery-*` folders.
    root: PathBuf,
    /// This session's earlier snapshots that could not be replaced and were
    /// left on disk instead of being overwritten.
    abandoned: Vec<PathBuf>,
}

/// Why a recovery save moved to a new slot, leaving the old files in place.
pub enum RecoveryRotationReason {
    /// An existing checkpoint could not be read or safely replaced.
    UnusableCheckpoint,
    /// The previous checkpoint was verified, but is read-only.
    ReadOnlyPrevious,
}

/// Why one autosave attempt did not publish a new snapshot.
enum SlotSaveError {
    /// The slot cannot be reused. Its files stay on disk.
    Unusable {
        reason: RecoveryRotationReason,
        message: String,
    },
    /// New bytes could not be prepared (size limit, full disk, ...).
    Write(String),
}

impl SlotSaveError {
    fn unusable(message: String) -> Self {
        Self::Unusable {
            reason: RecoveryRotationReason::UnusableCheckpoint,
            message,
        }
    }

    fn into_message(self) -> String {
        match self {
            Self::Unusable { message, .. } | Self::Write(message) => message,
        }
    }
}

/// Compact recovery payload with the same streaming cap as the pretty encoder.
/// No trailing newline is appended: exactly `MAX_PROJECT_BYTES` compact bytes fit.
fn encode_compact_recovery_snapshot(project: &Project) -> Result<Vec<u8>, EncodeFailure> {
    let mut writer = ProjectWriter::new(Vec::new());
    if let Err(error) = serde_json::to_writer(&mut writer, project) {
        return Err(EncodeFailure {
            message: error.to_string(),
            size_exhausted: writer.size_exhausted,
        });
    }
    Ok(writer.inner)
}

/// Recovery-only encoder. Normal snapshots keep the exact pretty bytes produced
/// by `encode_normal_copy`; compact JSON is attempted only when the bounded
/// writer reports size exhaustion. Non-size failures are returned unchanged,
/// and compact overflow returns the original size-limit error.
fn encode_recovery_snapshot(project: &Project) -> Result<Vec<u8>, String> {
    project.validate()?;
    match encode_pretty_project(project) {
        Ok(bytes) => Ok(bytes),
        Err(failure) if failure.size_exhausted => match encode_compact_recovery_snapshot(project) {
            Ok(bytes) => Ok(bytes),
            Err(compact) if compact.size_exhausted => Err(failure.message),
            Err(compact) => Err(compact.message),
        },
        Err(failure) => Err(failure.message),
    }
}

impl RecoverySlot {
    pub fn new(legacy_path: &Path) -> Result<Self, String> {
        Self::create_in(recovery_root(legacy_path))
    }

    fn create_in(root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| format!("自動保存先を作成できませんでした: {e}"))?;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        for _ in 0..32 {
            let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let directory = root.join(format!(
                "recovery-checksum-v1-{timestamp}-{}-{sequence}",
                std::process::id()
            ));
            // Reserve a unique directory atomically; never claim another slot.
            match fs::create_dir(&directory) {
                Ok(()) => {
                    return Ok(Self {
                        path: directory.join("recovery.morph"),
                        root: root.to_path_buf(),
                        abandoned: Vec::new(),
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("自動保存先を作成できませんでした: {e}")),
            }
        }
        Err("自動保存先の名前を確保できませんでした。".into())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Move to a fresh slot, leaving the unusable snapshot and its fallback
    /// untouched. The caller only reaches this after a read or replacement
    /// failure on the current snapshot.
    fn rotate_to_new_slot(&mut self) -> Result<(), String> {
        let next = Self::create_in(&self.root)?;
        self.abandoned
            .push(std::mem::replace(&mut self.path, next.path));
        Ok(())
    }

    /// Retain one previous validated autosave in the same session. A corrupt
    /// latest snapshot is not copied over the known-good fallback. Unchanged
    /// snapshots need no rewrite, which also avoids rotating the fallback.
    /// Keep this slot's identity stable for callers that hold a shared reference.
    pub fn save(&self, project: &Project) -> Result<(), String> {
        self.save_with_fault_boundaries(project, |file, bytes| file.write_all(bytes), || Ok(()))
    }

    fn save_with_fault_boundaries(
        &self,
        project: &Project,
        write_payload: impl FnOnce(&mut BufWriter<File>, &[u8]) -> std::io::Result<()>,
        before_publish: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        project.validate()?;
        self.save_current(project, write_payload, before_publish)
            .map_err(SlotSaveError::into_message)
    }

    /// If the current snapshot cannot be read or replaced (corrupt, failing its
    /// checksum, unreadable, read-only, replaced by a directory, or with a
    /// damaged or read-only fallback), reserve a new slot, keep the old
    /// snapshot and fallback in place, and write the new snapshot there.
    /// Ordinary storage errors do not rotate slots. Returns whether the
    /// session moved to a new slot.
    pub fn save_rotating(&mut self, project: &Project) -> Result<bool, String> {
        self.save_rotating_with_reason(project)
            .map(|reason| reason.is_some())
    }

    /// Like `save_rotating`, but returns the reason after a successful rotation.
    pub fn save_rotating_with_reason(
        &mut self,
        project: &Project,
    ) -> Result<Option<RecoveryRotationReason>, String> {
        project.validate()?;
        let write = |file: &mut BufWriter<File>, bytes: &[u8]| file.write_all(bytes);
        match self.save_current(project, write, || Ok(())) {
            Ok(()) => Ok(None),
            Err(SlotSaveError::Write(error)) => Err(error),
            Err(SlotSaveError::Unusable { reason, message }) => {
                self.rotate_to_new_slot().map_err(|error| {
                    format!("{message} 新しい自動保存先を作成できませんでした: {error}")
                })?;
                self.save_current(project, write, || Ok(()))
                    .map_err(SlotSaveError::into_message)?;
                Ok(Some(reason))
            }
        }
    }

    fn save_current(
        &self,
        project: &Project,
        write_payload: impl FnOnce(&mut BufWriter<File>, &[u8]) -> std::io::Result<()>,
        before_publish: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), SlotSaveError> {
        let fallback = self.path.with_file_name("previous.morph");
        let previous = match writable_target(&self.path) {
            Err(error) => return Err(SlotSaveError::unusable(error)),
            Ok(true) => {
                let bytes =
                    read_verified_recovery_bytes(&self.path).map_err(SlotSaveError::unusable)?;
                let previous = decode_project(&bytes).map_err(|e| {
                    SlotSaveError::unusable(format!("既存の復旧ファイルを保持しました: {e}"))
                })?;
                if previous == *project
                    && same_parameter_bits(&previous.graph, &project.graph)
                    && previous.pan.map(f32::to_bits) == project.pan.map(f32::to_bits)
                    && previous.zoom.to_bits() == project.zoom.to_bits()
                {
                    // An unchanged latest snapshot must not conceal a damaged
                    // fallback. Rotate without modifying either generation.
                    if damaged_recovery_checkpoint(&fallback) {
                        return Err(SlotSaveError::unusable(
                            "前の復旧ファイルが破損しています。候補を保持しました。".into(),
                        ));
                    }
                    return Ok(());
                }
                Some(bytes)
            }
            Ok(false) => None,
        };
        let next = encode_recovery_snapshot(project).map_err(SlotSaveError::Write)?;
        // Stage and sync the new payload before changing either generation.
        // The sidecar accepts the old and pending digests so an interrupted
        // metadata/payload publication still recognizes the old checkpoint.
        let readonly_fallback = std::cell::Cell::new(false);
        atomic_write_after_staging(
            &self.path,
            |file| write_payload(file, &next),
            || {
                let older = if previous.is_some() {
                    match writable_target(&fallback) {
                        Ok(true) => {
                            let bytes = read_verified_recovery_bytes(&fallback)?;
                            decode_project(&bytes)?;
                            Some(bytes)
                        }
                        Ok(false) => None,
                        Err(error) => {
                            readonly_fallback.set(readonly_verified_recovery_file(&fallback));
                            return Err(error);
                        }
                    }
                } else {
                    None
                };
                write_recovery_checksum(&self.path, previous.as_deref(), &next)?;
                if let Some(bytes) = previous.as_deref() {
                    atomic_write_after_staging(
                        &fallback,
                        |file| file.write_all(bytes),
                        || write_recovery_checksum(&fallback, older.as_deref(), bytes),
                    )?;
                }
                before_publish()
            },
        )
        .map_err(|error| {
            // A damaged or verified read-only regular fallback is never
            // overwritten; keep it untouched and continue in a new slot.
            // Other fallback errors (directories, links, transient I/O) keep
            // the current slot.
            if readonly_fallback.get() {
                SlotSaveError::Unusable {
                    reason: RecoveryRotationReason::ReadOnlyPrevious,
                    message: error,
                }
            } else if damaged_recovery_checkpoint(&fallback) {
                SlotSaveError::unusable(error)
            } else {
                SlotSaveError::Write(error)
            }
        })
    }

    /// Called only after the corresponding manual save succeeded.
    /// Never remove another session's or the old v1 recovery file. Snapshots
    /// abandoned because they could not be replaced are this session's own
    /// and are removed only here, after the saved document is safely on disk.
    pub fn clear(self) -> Result<(), String> {
        let mut files = Vec::new();
        for snapshot in std::iter::once(&self.path).chain(&self.abandoned) {
            let fallback = snapshot.with_file_name("previous.morph");
            files.push(recovery_checksum_path(snapshot));
            files.push(recovery_checksum_path(&fallback));
            files.push(snapshot.clone());
            files.push(fallback);
        }
        let mut directories = BTreeSet::new();
        for path in &files {
            if let Some(directory) = path.parent() {
                directories.insert(directory.to_path_buf());
            }
        }
        let mut first_error = None;
        for path in files {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    first_error
                        .get_or_insert_with(|| format!("復旧ファイルを削除できませんでした: {e}"));
                }
            }
        }
        for directory in directories {
            // No recursive deletion: other files (e.g. interrupted staging
            // writes) must not be removed by this cleanup.
            let _ = fs::remove_dir(directory);
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

fn recovery_root(legacy_path: &Path) -> &Path {
    legacy_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Find completed snapshots, newest first. Keep the legacy single-file
/// recovery format readable. Incomplete staging files are never candidates.
/// Corrupt completed snapshots remain visible and are validated on opening.
pub fn list_recovery_paths(legacy_path: &Path) -> Result<Vec<PathBuf>, String> {
    let mut candidates = Vec::new();
    let mut add = |path: PathBuf| -> Result<(), String> {
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_file() => {
                candidates.push((metadata.modified().unwrap_or(UNIX_EPOCH), path));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("復旧ファイルを確認できませんでした: {e}")),
        }
        Ok(())
    };
    add(legacy_path.to_path_buf())?;
    match fs::read_dir(recovery_root(legacy_path)) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry.map_err(|e| format!("復旧先を確認できませんでした: {e}"))?;
                if entry.file_name().to_string_lossy().starts_with("recovery-")
                    && entry
                        .file_type()
                        .map_err(|e| format!("復旧先を確認できませんでした: {e}"))?
                        .is_dir()
                {
                    add(entry.path().join("recovery.morph"))?;
                    add(entry.path().join("previous.morph"))?;
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("復旧先を確認できませんでした: {e}")),
    }
    candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    Ok(candidates.into_iter().map(|(_, path)| path).collect())
}

// Only recovery checkpoints use these sidecars; the ordinary .morph bytes and
// decoder are unchanged. FNV-1a is a stable accidental-corruption checksum,
// not a cryptographic authentication mechanism.
const RECOVERY_CHECKSUM_HEADER: &str = "NODES-recovery-fnv1a64-v1";
const MAX_RECOVERY_CHECKSUM_BYTES: u64 = 128;

fn recovery_checksum_path(path: &Path) -> PathBuf {
    path.with_extension("morph.checksum")
}

fn requires_recovery_checksum(path: &Path) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name.to_string_lossy().starts_with("recovery-checksum-v1-"))
}

fn recovery_checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn recovery_checksum_matches(path: &Path, bytes: &[u8]) -> Result<bool, String> {
    let checksum_path = recovery_checksum_path(path);
    match fs::symlink_metadata(&checksum_path) {
        Ok(metadata) if metadata.file_type().is_file() => {}
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(!requires_recovery_checksum(path));
        }
        Err(error) => return Err(format!("復旧チェックサムを確認できませんでした: {error}")),
    }
    let mut record = Vec::new();
    File::open(&checksum_path)
        .and_then(|file| {
            file.take(MAX_RECOVERY_CHECKSUM_BYTES + 1)
                .read_to_end(&mut record)
        })
        .map_err(|error| format!("復旧チェックサムを読み込めませんでした: {error}"))?;
    if record.len() as u64 > MAX_RECOVERY_CHECKSUM_BYTES {
        return Ok(false);
    }
    let Ok(record) = std::str::from_utf8(&record) else {
        return Ok(false);
    };
    let mut lines = record.lines();
    if lines.next() != Some(RECOVERY_CHECKSUM_HEADER) {
        return Ok(false);
    }
    let mut count = 0;
    let mut matched = false;
    let expected = recovery_checksum(bytes);
    for line in lines {
        count += 1;
        if count > 2 || line.len() != 16 {
            return Ok(false);
        }
        let Ok(value) = u64::from_str_radix(line, 16) else {
            return Ok(false);
        };
        matched |= value == expected;
    }
    Ok(count > 0 && matched)
}

fn write_recovery_checksum(
    path: &Path,
    previous: Option<&[u8]>,
    pending: &[u8],
) -> Result<(), String> {
    let next = recovery_checksum(pending);
    let record = match previous {
        Some(bytes) => {
            let old = recovery_checksum(bytes);
            format!("{RECOVERY_CHECKSUM_HEADER}\n{old:016x}\n{next:016x}\n")
        }
        None => format!("{RECOVERY_CHECKSUM_HEADER}\n{next:016x}\n"),
    };
    save_bytes_atomic(&recovery_checksum_path(path), record.as_bytes())
}

/// A regular, checksum-verified recovery checkpoint whose read-only attribute
/// prevents replacing it. Symlinks are rejected without following the target.
fn readonly_verified_recovery_file(path: &Path) -> bool {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return false;
    };
    metadata.file_type().is_file()
        && metadata.permissions().readonly()
        && read_verified_recovery_bytes(path)
            .and_then(|bytes| decode_project(&bytes).map(|_| ()))
            .is_ok()
}

fn damaged_recovery_checkpoint(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| {
        metadata.file_type().is_file()
            && (metadata.len() > MAX_PROJECT_BYTES as u64
                || read_project_bytes(path).is_ok_and(|bytes| {
                    recovery_checksum_matches(path, &bytes).is_ok_and(|matches| !matches)
                        || decode_project(&bytes).is_err()
                }))
    })
}

fn read_verified_recovery_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|e| format!("復旧ファイルを確認できませんでした: {e}"))?;
    if !metadata.file_type().is_file() {
        return Err("復旧ファイルが通常のファイルではありません。".into());
    }
    let bytes = read_project_bytes(path)?;
    if !recovery_checksum_matches(path, &bytes)? {
        return Err("復旧チェックサムが一致しません。候補を保持しました。".into());
    }
    Ok(bytes)
}

/// Open only a published regular recovery file. Verify new checkpoint bytes
/// before decoding; old unchecksummed recovery files remain readable.
pub fn load_recovery(path: &Path) -> Result<Project, String> {
    decode_project(&read_verified_recovery_bytes(path)?)
}

/// Inspect a candidate only on request. Comparison is with another checkpoint
/// of the same session, never a guessed original document.
pub fn recovery_comparison_label(path: &Path) -> Result<String, String> {
    let bytes = read_verified_recovery_bytes(path)?;
    let project = decode_project(&bytes)?;
    let integrity = if requires_recovery_checksum(path) {
        "チェックサム確認済み"
    } else {
        "旧形式（チェックサム保証なし）"
    };
    let summary = format!(
        "{} · {} · ノード {} 件",
        project.name,
        integrity,
        project.graph.nodes.len()
    );
    let Some(parent) = path.parent() else {
        return Ok(format!("{summary} · 比較対象なし"));
    };
    if !parent
        .file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with("recovery-"))
    {
        return Ok(format!("{summary} · 比較対象なし"));
    }
    let sibling = if path
        .file_name()
        .is_some_and(|name| name == "previous.morph")
    {
        parent.join("recovery.morph")
    } else {
        parent.join("previous.morph")
    };
    let other = read_verified_recovery_bytes(&sibling).and_then(|raw| {
        let baseline = decode_project(&raw)?;
        Ok((raw, baseline))
    });
    let (baseline_bytes, baseline) = match other {
        Ok(other) => other,
        Err(error) => return Ok(format!("{summary} · 別世代との比較不可: {error}")),
    };
    let old_nodes = &baseline.graph.nodes;
    let old: HashMap<_, _> = old_nodes.iter().map(|node| (node.id, node)).collect();
    let mut added = 0;
    let mut changed = 0;
    for node in &project.graph.nodes {
        let Some(previous) = old.get(&node.id) else {
            added += 1;
            continue;
        };
        let parameters_changed = previous
            .params
            .iter()
            .zip(&node.params)
            .any(|((ak, av), (bk, bv))| ak != bk || av.to_bits() != bv.to_bits());
        if *previous != node
            || previous.position.map(f32::to_bits) != node.position.map(f32::to_bits)
            || parameters_changed
        {
            changed += 1;
        }
    }
    let removed = old_nodes.len() - (project.graph.nodes.len() - added);
    let status = if baseline_bytes == bytes {
        "一致"
    } else {
        "差あり"
    };
    Ok(format!(
        "{summary}\n同一セッションの別世代比: 追加 {added} / 削除 {removed} / 変更 {changed}（トップレベルノード） · ファイル全体 {status}。元作品との比較ではありません。"
    ))
}

/// Modification time in UTC, with an explicit stale marker. Never delete an
/// old snapshot on the basis of its timestamp; the user chooses what to open.
pub fn recovery_time_label(path: &Path, now: SystemTime) -> String {
    let Ok(modified) = fs::symlink_metadata(path).and_then(|metadata| {
        if !metadata.file_type().is_file() {
            return Err(std::io::Error::other("not a regular file"));
        }
        metadata.modified()
    }) else {
        return "更新時刻不明（候補を再確認してください）".into();
    };
    let Ok(since_epoch) = modified.duration_since(UNIX_EPOCH) else {
        return "更新時刻不明（古い時刻）".into();
    };
    let seconds = since_epoch.as_secs();
    // Convert UTC day count to a Gregorian calendar date. Bound the displayed
    // range so an out-of-range filesystem timestamp cannot overflow or loop.
    let mut days = seconds / 86_400;
    if days >= 365 * 10_000 {
        return "更新時刻が表示範囲外です".into();
    }
    let mut year = 1970_u64;
    let leap = |year: u64| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    loop {
        let length = if leap(year) { 366 } else { 365 };
        if days < length {
            break;
        }
        days -= length;
        year += 1;
    }
    let lengths = [
        31,
        if leap(year) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 1;
    for length in lengths {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    let day = days + 1;
    let hour = seconds / 3600 % 24;
    let minute = seconds / 60 % 60;
    let second = seconds % 60;
    let status = match now.duration_since(modified) {
        Ok(age) if age.as_secs() >= 7 * 86_400 => " · 7日以上前",
        Ok(_) => "",
        Err(_) => " · 未来の時刻（時計を確認）",
    };
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC{status}")
}

/// Compare parameter representations as well as their numeric values.
///
/// Graph/Project retain ordinary structural PartialEq. Editor and history checks
/// supplement it with this comparison because +0 and -0 are equal numerically
/// but produce different branch-cut results and evaluator cache identities.
/// This also checks parameters inside saved cluster definitions, without
/// allocating or serializing the graph. Use it alongside the structural checks.
pub fn same_parameter_bits(a: &Graph, b: &Graph) -> bool {
    a.nodes.len() == b.nodes.len()
        && a.clusters.len() == b.clusters.len()
        && a.nodes.iter().zip(&b.nodes).all(|(a, b)| {
            a.params.len() == b.params.len()
                && a.params
                    .iter()
                    .zip(&b.params)
                    .all(|((ak, av), (bk, bv))| ak == bk && av.to_bits() == bv.to_bits())
        })
        && a.clusters
            .iter()
            .zip(&b.clusters)
            .all(|(a, b)| same_parameter_bits(&a.graph, &b.graph))
}

mod history;
pub use history::{History, same_history_document};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportReport {
    pub vertices: usize,
    pub triangles: usize,
    /// Edges incident to one triangle, after coordinate welding at 0.000001 mm.
    /// For binary STL this uses the positions after conversion to the stored f32.
    pub open_edges: usize,
    pub non_manifold_edges: usize,
    /// Welded vertices whose incident faces do not form one manifold fan.
    pub non_manifold_vertices: usize,
    pub inconsistent_edges: usize,
    /// Repeated non-degenerate faces after welding, including opposite winding.
    pub duplicate_faces: usize,
    pub degenerate_triangles: usize,
    pub mesh_count: usize,
    /// Algebraic volume of the source mesh; not a measurement of encoded STL.
    pub signed_volume_mm3: f64,
    /// Binary STL bounds use emitted f32 vertices; other reports use model vertices.
    pub bounds: Option<[[f64; 3]; 2]>,
    pub skipped_values: usize,
}

impl ExportReport {
    /// Closed, consistently oriented manifold topology after coordinate welding.
    /// Does not establish absence of self-intersections, correct shell nesting,
    /// material volume, wall thickness, or printability.
    pub fn is_closed(&self) -> bool {
        self.triangles > 0
            && self.open_edges == 0
            && self.non_manifold_edges == 0
            && self.non_manifold_vertices == 0
            && self.inconsistent_edges == 0
            && self.duplicate_faces == 0
            && self.degenerate_triangles == 0
    }
}

fn meshes(trees: &[Tree]) -> Result<(Vec<&Mesh>, usize), String> {
    meshes_of(trees.iter())
}

/// Same as `meshes` for trees that are only borrowed (no copy of the tree is needed).
fn meshes_of<'a>(trees: impl Iterator<Item = &'a Tree>) -> Result<(Vec<&'a Mesh>, usize), String> {
    let mut result = Vec::new();
    let mut skipped = 0usize;
    let mut vertices = 0usize;
    let mut triangles = 0usize;
    for value in trees.flat_map(|t| t.branches.values()).flatten() {
        // Exact B-reps export their welded display mesh (`kernel_bridge::display_mesh`).
        let mesh = match value {
            Value::Mesh(mesh) => Some(mesh),
            Value::Brep(b) => Some(b.preview()),
            _ => None,
        };
        if let Some(mesh) = mesh {
            vertices = vertices.saturating_add(mesh.vertices.len());
            triangles = triangles.saturating_add(mesh.triangles.len());
            if vertices > MAX_EXPORT_VERTICES || triangles > MAX_EXPORT_TRIANGLES {
                return Err("形状が大きすぎます。分割数または複製数を減らしてください。".into());
            }
            result.push(mesh.as_ref());
        } else {
            skipped += 1;
        }
    }
    if result.is_empty() || triangles == 0 {
        return Err(
            "書き出せる立体がありません。曲線には「押し出し」などをつないでください。".into(),
        );
    }
    Ok((result, skipped))
}

/// Counts are topological checks, not proof of printable wall thickness or absence
/// of self-intersections. Coincident positions are quantized to 0.000001 mm.
pub fn mesh_stats(trees: &[Tree]) -> Result<ExportReport, String> {
    let (meshes, skipped) = meshes(trees)?;
    mesh_stats_of(&meshes, skipped, TopologyCoordinates::Model)
}

/// `mesh_stats` for bodies the export dialog already owns, without copying
/// them into temporary trees first.
pub(crate) fn mesh_stats_bodies(bodies: &[Mesh]) -> Result<ExportReport, String> {
    mesh_stats_of(&body_refs(bodies)?, 0, TopologyCoordinates::Model)
}

/// Refuses faces that are valid in binary64 but collapse at float32, the
/// precision binary STL stores and 3MF slicers (lib3mf, PrusaSlicer, Bambu
/// Studio) parse coordinates into. ASCII STL deliberately keeps binary64 text.
pub(crate) fn ensure_float32_precision(bodies: &[Mesh]) -> Result<(), String> {
    mesh_stats_of(&body_refs(bodies)?, 0, TopologyCoordinates::BinaryStl).map(|_| ())
}

/// `mesh_stats` for trees that are only borrowed, e.g. the viewport's preview items.
pub fn mesh_stats_refs<'a>(trees: impl Iterator<Item = &'a Tree>) -> Result<ExportReport, String> {
    let (meshes, skipped) = meshes_of(trees)?;
    mesh_stats_of(&meshes, skipped, TopologyCoordinates::Model)
}

/// Validate the original indices and f64 coordinates for an indexed exporter.
/// A PLY file preserves the source vertices; do not weld them as for print checks.
pub(crate) fn indexed_mesh_export_counts(bodies: &[Mesh]) -> Result<(usize, usize), String> {
    let mut vertices = 0_usize;
    let mut triangles = 0_usize;
    for body in bodies {
        vertices = vertices.saturating_add(body.vertices.len());
        triangles = triangles.saturating_add(body.triangles.len());
        if vertices > MAX_EXPORT_VERTICES || triangles > MAX_EXPORT_TRIANGLES {
            return Err("形状が大きすぎます。分割数または複製数を減らしてください。".into());
        }
    }
    if triangles == 0 {
        return Err(
            "書き出せる立体がありません。曲線には「押し出し」などをつないでください。".into(),
        );
    }
    let mut degenerate = 0;
    for body in bodies {
        if body
            .vertices
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > MAX_COORDINATE)
        {
            return Err("形状に無限大、非数、または大きすぎる座標が含まれています。".into());
        }
        for triangle in &body.triangles {
            let [Some(&a), Some(&b), Some(&c)] = triangle.map(|i| body.vertices.get(i as usize))
            else {
                return Err(
                    "面が存在しない頂点を参照しています。形状を作り直してください。".into(),
                );
            };
            let normal = cross(sub(b, a), sub(c, a));
            if dot(normal, normal) <= 1.0e-24 {
                degenerate += 1;
            }
        }
    }
    if degenerate > 0 {
        return Err(degenerate_model_message(degenerate));
    }
    Ok((vertices, triangles))
}

#[derive(Clone, Copy)]
enum TopologyCoordinates {
    Model,
    BinaryStl,
}

fn weld_key(point: [f64; 3]) -> [i64; 3] {
    point.map(|v| (v * WELD_QUANTIZATION).round() as i64)
}

fn binary_stl_point(point: [f64; 3]) -> [f64; 3] {
    point.map(|v| f64::from(v as f32))
}

fn mesh_stats_of(
    all_meshes: &[&Mesh],
    skipped: usize,
    coordinates: TopologyCoordinates,
) -> Result<ExportReport, String> {
    mesh_stats_with::<crate::mesh_fabrication::TopologyKeys>(
        all_meshes,
        skipped,
        coordinates,
        crate::mesh_fabrication::audit_topology,
    )
}

/// The welded-vertex audit used by the topology checks.
type TopologyAudit =
    fn(usize, &[[u32; 3]], &dyn Fn() -> bool) -> Result<crate::mesh_fabrication::Audit, String>;

/// `mesh_stats_of` with a chosen weld-map hasher and topology audit. The
/// report never depends on map iteration order; tests compare it with std's
/// randomly seeded SipHash and the previous hash-map audit.
fn mesh_stats_with<S: std::hash::BuildHasher + Default>(
    all_meshes: &[&Mesh],
    skipped: usize,
    coordinates: TopologyCoordinates,
    audit: TopologyAudit,
) -> Result<ExportReport, String> {
    let binary_stl = matches!(coordinates, TopologyCoordinates::BinaryStl);
    let mut invalid_model_faces = 0;
    let mut collapsed_stl_face = false;
    let mut report = ExportReport {
        skipped_values: skipped,
        ..ExportReport::default()
    };
    let mut welded: HashMap<[i64; 3], usize, S> = HashMap::default();
    let mut faces = Vec::with_capacity(all_meshes.iter().map(|mesh| mesh.triangles.len()).sum());
    let mut minimum = [f64::INFINITY; 3];
    let mut maximum = [f64::NEG_INFINITY; 3];
    for mesh in all_meshes {
        report.mesh_count += 1;
        report.vertices += mesh.vertices.len();
        report.triangles += mesh.triangles.len();
        let mut ids = Vec::with_capacity(mesh.vertices.len());
        let volume_origin = mesh.vertices.first().copied().unwrap_or([0.0; 3]);
        for &point in &mesh.vertices {
            if point
                .iter()
                .any(|v| !v.is_finite() || v.abs() > MAX_COORDINATE)
            {
                return Err("形状に無限大、非数、または大きすぎる座標が含まれています。".into());
            }
            if !binary_stl {
                expand_bounds(point, &mut minimum, &mut maximum);
            }
            let key = weld_key(if binary_stl {
                binary_stl_point(point)
            } else {
                point
            });
            let next = welded.len();
            ids.push(*welded.entry(key).or_insert(next));
        }
        for &triangle in &mesh.triangles {
            let [ia, ib, ic] = triangle.map(|i| i as usize);
            let (Some(&a), Some(&b), Some(&c)) = (
                mesh.vertices.get(ia),
                mesh.vertices.get(ib),
                mesh.vertices.get(ic),
            ) else {
                return Err(
                    "面が存在しない頂点を参照しています。形状を作り直してください。".into(),
                );
            };
            let normal = cross(sub(b, a), sub(c, a));
            let area_squared = dot(normal, normal);
            let (Some(&wa), Some(&wb), Some(&wc)) = (ids.get(ia), ids.get(ib), ids.get(ic)) else {
                return Err("頂点の対応を確認できませんでした。".into());
            };
            let collapsed_weld = wa == wb || wb == wc || wc == wa;
            if binary_stl {
                // Keep the original source geometry validation, regardless of
                // how quantization would move the three vertices relative to it.
                let [ka, kb, kc] = [a, b, c].map(weld_key);
                if area_squared <= 1.0e-24 || ka == kb || kb == kc || kc == ka {
                    invalid_model_faces += 1;
                    continue;
                }
                let [a, b, c] = [a, b, c].map(binary_stl_point);
                let normal = cross(sub(b, a), sub(c, a));
                if dot(normal, normal) <= 1.0e-24 {
                    collapsed_stl_face = true;
                    continue;
                }
                // These f32 vertices are what the writer actually emits;
                // unreferenced source vertices do not exist in the STL.
                for point in [a, b, c] {
                    expand_bounds(point, &mut minimum, &mut maximum);
                }
            }
            if (!binary_stl && area_squared <= 1.0e-24) || collapsed_weld {
                report.degenerate_triangles += 1;
                continue;
            }
            report.signed_volume_mm3 += dot(
                sub(a, volume_origin),
                cross(sub(b, volume_origin), sub(c, volume_origin)),
            ) / 6.0;
            // The aggregate export budget is 2m vertices, well within u32.
            // Analyse all meshes together: their welded vertices can touch even
            // when every separately indexed source is individually manifold.
            faces.push([wa as u32, wb as u32, wc as u32]);
        }
    }
    if invalid_model_faces > 0 {
        return Err(degenerate_model_message(invalid_model_faces));
    }
    if collapsed_stl_face {
        return Err(
            "STL の座標精度では小さすぎる面があります。原点へ移動するか OBJ を選んでください。"
                .into(),
        );
    }
    let topology = audit(welded.len(), &faces, &|| false)?;
    report.open_edges = topology.boundary_edges;
    report.non_manifold_edges = topology.non_manifold_edges;
    report.non_manifold_vertices = topology.non_manifold_vertices;
    report.inconsistent_edges = topology.orientation_conflicts;
    report.duplicate_faces = topology.duplicate_faces;
    if minimum.iter().all(|v| v.is_finite()) {
        report.bounds = Some([minimum, maximum]);
    }
    Ok(report)
}

fn expand_bounds(point: [f64; 3], minimum: &mut [f64; 3], maximum: &mut [f64; 3]) {
    for axis in 0..3 {
        minimum[axis] = minimum[axis].min(point[axis]);
        maximum[axis] = maximum[axis].max(point[axis]);
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn degenerate_model_message(faces: usize) -> String {
    format!("面積が 0 の面が {faces} 枚あります。形状の設定を見直してください。")
}

// The print-export dialog already owns its prepared meshes. Borrow them rather
// than cloning their vertex and triangle arrays into temporary graph values.
fn body_refs(bodies: &[Mesh]) -> Result<Vec<&Mesh>, String> {
    let mut vertices = 0usize;
    let mut triangles = 0usize;
    for body in bodies {
        vertices = vertices.saturating_add(body.vertices.len());
        triangles = triangles.saturating_add(body.triangles.len());
        if vertices > MAX_EXPORT_VERTICES || triangles > MAX_EXPORT_TRIANGLES {
            return Err("形状が大きすぎます。分割数または複製数を減らしてください。".into());
        }
    }
    if triangles == 0 {
        return Err(
            "書き出せる立体がありません。曲線には「押し出し」などをつないでください。".into(),
        );
    }
    Ok(bodies.iter().collect())
}

pub fn export_stl(path: &Path, trees: &[Tree]) -> Result<ExportReport, String> {
    let (all_meshes, skipped) = meshes(trees)?;
    export_stl_meshes(path, &all_meshes, skipped)
}

pub(crate) fn export_stl_bodies(path: &Path, bodies: &[Mesh]) -> Result<ExportReport, String> {
    export_stl_meshes(path, &body_refs(bodies)?, 0)
}

fn export_stl_meshes(
    path: &Path,
    all_meshes: &[&Mesh],
    skipped: usize,
) -> Result<ExportReport, String> {
    // Use one topology audit at the same coordinate precision as the bytes.
    // Only actual malformed/collapsed source or f32 faces prevent the write:
    // open or non-manifold shells still export with an accurate report.
    let report = mesh_stats_of(all_meshes, skipped, TopologyCoordinates::BinaryStl)?;
    atomic_write(path, |file| {
        let mut header = [0u8; 80];
        let label = b"NODES binary STL | units: millimeters | mesh geometry";
        header[..label.len()].copy_from_slice(label);
        file.write_all(&header)?;
        file.write_all(&(report.triangles as u32).to_le_bytes())?;
        for mesh in all_meshes {
            for triangle in &mesh.triangles {
                // Compute the stored normal from the exact f32 coordinates that
                // the receiving application will see, not the higher precision source.
                let [a, b, c] = triangle.map(|i| binary_stl_point(mesh.vertices[i as usize]));
                let n = cross(sub(b, a), sub(c, a));
                let length = dot(n, n).sqrt();
                // One complete 50-byte facet per buffered write, including the
                // zero attribute count. No allocation or per-float writes.
                let mut record = [0u8; 50];
                let values = n
                    .map(|v| (v / length) as f32)
                    .into_iter()
                    .chain([a, b, c].into_iter().flatten().map(|v| v as f32));
                for (chunk, value) in record[..48].as_chunks_mut::<4>().0.iter_mut().zip(values) {
                    chunk.copy_from_slice(&value.to_le_bytes());
                }
                file.write_all(&record)?;
            }
        }
        Ok(())
    })?;
    Ok(report)
}

pub fn export_obj(path: &Path, trees: &[Tree]) -> Result<ExportReport, String> {
    let (all_meshes, skipped) = meshes(trees)?;
    export_obj_meshes(path, &all_meshes, skipped)
}

pub(crate) fn export_obj_bodies(path: &Path, bodies: &[Mesh]) -> Result<ExportReport, String> {
    export_obj_meshes(path, &body_refs(bodies)?, 0)
}

fn export_obj_meshes(
    path: &Path,
    all_meshes: &[&Mesh],
    skipped: usize,
) -> Result<ExportReport, String> {
    let report = mesh_stats_of(all_meshes, skipped, TopologyCoordinates::Model)?;
    if report.degenerate_triangles > 0 {
        return Err(degenerate_model_message(report.degenerate_triangles));
    }
    atomic_write(path, |file| {
        writeln!(
            file,
            "# NODES OBJ\n# Units: millimeters\n# Triangulated mesh geometry"
        )?;
        use std::fmt::Write as _;

        // Format into one reusable text chunk instead of forwarding each
        // formatted fragment to the I/O writer. Keep the same f64 Display
        // representation, record order, offsets and atomic staging.
        let mut chunk = String::with_capacity(OBJ_TEXT_CHUNK_BYTES + 1024);
        let mut offset = 1usize;
        for (object, mesh) in all_meshes.iter().enumerate() {
            writeln!(chunk, "o NODES_{}", object + 1).map_err(std::io::Error::other)?;
            flush_obj_text_chunk(file, &mut chunk)?;
            for point in &mesh.vertices {
                // Preserve the validated binary64 coordinates on text round-trip.
                // Fixed decimals can flatten valid thin triangles after checking.
                writeln!(chunk, "v {} {} {}", point[0], point[1], point[2])
                    .map_err(std::io::Error::other)?;
                flush_obj_text_chunk(file, &mut chunk)?;
            }
            for t in &mesh.triangles {
                writeln!(
                    chunk,
                    "f {} {} {}",
                    t[0] as usize + offset,
                    t[1] as usize + offset,
                    t[2] as usize + offset
                )
                .map_err(std::io::Error::other)?;
                flush_obj_text_chunk(file, &mut chunk)?;
            }
            offset += mesh.vertices.len();
        }
        file.write_all(chunk.as_bytes())
    })?;
    Ok(report)
}

const OBJ_TEXT_CHUNK_BYTES: usize = 64 * 1024;

fn flush_obj_text_chunk(file: &mut impl Write, chunk: &mut String) -> std::io::Result<()> {
    if chunk.len() >= OBJ_TEXT_CHUNK_BYTES {
        file.write_all(chunk.as_bytes())?;
        chunk.clear();
    }
    Ok(())
}

#[cfg(test)]
mod mesh_stats_reference {
    use super::*;
    use crate::mesh_fabrication::audit_topology_hashed;
    use std::collections::hash_map::RandomState;

    /// The pre-CSR report path: std SipHash maps for welding and topology.
    fn reference(meshes: &[&Mesh], coordinates: TopologyCoordinates) -> ExportReport {
        mesh_stats_with::<RandomState>(meshes, 0, coordinates, audit_topology_hashed::<RandomState>)
            .unwrap()
    }

    fn assert_same(meshes: &[&Mesh]) {
        for coordinates in [TopologyCoordinates::Model, TopologyCoordinates::BinaryStl] {
            let report = mesh_stats_of(meshes, 0, coordinates).unwrap();
            let expected = reference(meshes, coordinates);
            assert_eq!(report, expected);
            // Same floating-point summation order, so the volume is bit-identical.
            assert_eq!(
                report.signed_volume_mm3.to_bits(),
                expected.signed_volume_mm3.to_bits()
            );
        }
    }

    #[test]
    fn stock_example_reports_match_the_hash_map_reference() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
        for name in ["01.morph", "02.morph", "05.morph"] {
            let project = load(&root.join(name)).unwrap();
            let evaluation =
                crate::engine::Evaluator::default().evaluate(&project.graph, &|| false);
            let trees: Vec<Tree> = evaluation
                .outputs
                .into_values()
                .filter_map(Result::ok)
                .collect();
            let (meshes, _) = meshes(&trees).unwrap();
            let triangles: usize = meshes.iter().map(|mesh| mesh.triangles.len()).sum();
            assert!(triangles >= 96, "{name}");
            assert_same(&meshes);
            for mesh in &meshes {
                assert_same(&[*mesh]);
            }
        }
    }

    #[test]
    fn binary_stl_report_bounds_match_emitted_vertices() {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "nodes-stl-bounds-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let file = directory.join("bounds.stl");
        let x = 65536. + 1. / 256.;
        let body = Mesh {
            vertices: vec![
                [x, 0., 0.],
                [x + 2., 0., 0.],
                [x, 3., 0.],
                [x, 0., 4.],
                [x - 100., 30., 40.],
            ],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        };
        let tree = Tree::single(Value::Mesh(std::sync::Arc::new(body)));
        let model = mesh_stats(std::slice::from_ref(&tree)).unwrap();
        assert_eq!(model.bounds.unwrap()[0][0], x - 100.);
        let report = export_stl(&file, &[tree]).unwrap();
        let raw = fs::read(&file).unwrap();
        assert_eq!(raw.len(), 84 + 4 * 50);
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for facet in raw[84..].as_chunks::<50>().0 {
            for vertex in facet[12..48].as_chunks::<12>().0 {
                for (axis, bytes) in vertex.as_slice().as_chunks::<4>().0.iter().enumerate() {
                    let value = f64::from(f32::from_le_bytes(*bytes));
                    min[axis] = min[axis].min(value);
                    max[axis] = max[axis].max(value);
                }
            }
        }
        assert_eq!(report.bounds, Some([min, max]));
        assert_eq!(min[0], 65536.);
        assert_eq!(max[2], 4.);
        assert_ne!(report.bounds, model.bounds);
        assert_eq!(report.signed_volume_mm3, model.signed_volume_mm3);
        assert!(report.is_closed());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn welded_touching_and_open_meshes_match_the_hash_map_reference() {
        let square = |x: f64| Mesh {
            vertices: vec![[x, 0., 0.], [x + 1., 0., 0.], [x + 1., 1., 0.], [x, 1., 0.]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        };
        // Two separately indexed squares weld along x = 1, and a reversed copy
        // of the first square overlaps it.
        let mut reversed = square(0.);
        reversed.triangles = vec![[0, 2, 1], [0, 3, 2]];
        let (a, b) = (square(0.), square(1.));
        assert_same(&[&a, &b, &reversed]);
        let report = mesh_stats_of(&[&a, &b], 0, TopologyCoordinates::Model).unwrap();
        assert_eq!((report.open_edges, report.non_manifold_edges), (6, 0));
    }
}

#[cfg(test)]
mod manual_save_interruption_regression {
    use super::*;

    const CHILD_PATH: &str = "NODES_TEST_MANUAL_SAVE_AFTER_BACKUP_PATH";
    const CHILD_EXIT: i32 = 74;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            // The clock alone is too coarse on Windows: parallel tests can read the same tick.
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let nonce = format!(
                "{nonce}-{}",
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(format!(
                "nodes-manual-save-{}-{sequence}-{nonce}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn project(name: &str) -> Project {
        let mut project = crate::templates::create(0);
        project.name = name.to_owned();
        project
    }

    fn staging_files(parent: &Path) -> Vec<PathBuf> {
        fs::read_dir(parent)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                let name = path.file_name().unwrap().to_string_lossy();
                name.starts_with(".morphlet-") && name.ends_with(".tmp")
            })
            .collect()
    }

    fn assert_saved(path: &Path, bytes: &[u8], expected: &Project) {
        assert_eq!(fs::read(path).unwrap(), bytes);
        assert_eq!(&load(path).unwrap(), expected);
    }

    #[test]
    fn first_manual_save_does_not_replace_a_competing_destination() {
        let scratch = Scratch::new();
        let path = scratch.0.join("新規作品.morph");
        let alternative = scratch.0.join("別名.morph");
        let edited = project("edited");
        let competing = project("competing");
        let competing_bytes = encode_normal_copy(&competing).unwrap();

        let result = save_with_backup_before_publish(&path, &edited, || {
            assert!(!path.exists());
            fs::write(&path, &competing_bytes).map_err(|e| e.to_string())
        });
        assert!(result.is_err());
        assert_saved(&path, &competing_bytes, &competing);
        assert!(!scratch.0.join(".nodes-backups").exists());
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);

        save_with_backup(&alternative, &edited).unwrap();
        assert_eq!(load(&alternative).unwrap(), edited);
        assert_saved(&path, &competing_bytes, &competing);
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 2);
    }

    #[test]
    fn failure_after_backup_publication_preserves_current_and_allows_retry() {
        let scratch = Scratch::new();
        let path = scratch.0.join("作品.morph");
        let backup = scratch.0.join(".nodes-backups/作品.morph/previous.morph");
        let first = project("first");
        let current = project("current");
        let next = project("next");
        save_with_backup(&path, &first).unwrap();
        let first_bytes = fs::read(&path).unwrap();
        save_with_backup(&path, &current).unwrap();
        let current_bytes = fs::read(&path).unwrap();
        assert_saved(&backup, &first_bytes, &first);

        let result = save_with_backup_before_publish(&path, &next, || {
            assert_saved(&path, &current_bytes, &current);
            assert_saved(&backup, &current_bytes, &current);
            Err("injected failure after backup publication".into())
        });
        assert_eq!(
            result.unwrap_err(),
            "injected failure after backup publication"
        );
        assert_saved(&path, &current_bytes, &current);
        // Backup publication is a separate rename; it is not rolled back.
        assert_saved(&backup, &current_bytes, &current);
        assert!(staging_files(&scratch.0).is_empty());
        assert!(staging_files(backup.parent().unwrap()).is_empty());

        save_with_backup(&path, &next).unwrap();
        assert_eq!(load(&path).unwrap(), next);
        assert_saved(&backup, &current_bytes, &current);
        assert!(staging_files(&scratch.0).is_empty());
        assert!(staging_files(backup.parent().unwrap()).is_empty());
    }

    // Runs normally as a no-op. The parent invokes exactly this test in a
    // child process and checks the dedicated exit code to prove the boundary.
    #[test]
    fn manual_save_exit_child() {
        let Some(path) = std::env::var_os(CHILD_PATH) else {
            return;
        };
        let abandoned = project("abandoned");
        let result = save_with_backup_before_publish(Path::new(&path), &abandoned, || {
            std::process::exit(CHILD_EXIT)
        });
        panic!("child did not reach post-backup boundary: {result:?}");
    }

    #[test]
    fn exit_after_backup_publication_preserves_current_and_orphan_is_not_reused() {
        let scratch = Scratch::new();
        let path = scratch.0.join("作品.morph");
        let backup = scratch.0.join(".nodes-backups/作品.morph/previous.morph");
        let first = project("first");
        let current = project("current");
        let retry = project("retry");
        save_with_backup(&path, &first).unwrap();
        let first_bytes = fs::read(&path).unwrap();
        save_with_backup(&path, &current).unwrap();
        let current_bytes = fs::read(&path).unwrap();
        assert_saved(&backup, &first_bytes, &first);

        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "persistence::manual_save_interruption_regression::manual_save_exit_child",
            ])
            .env(CHILD_PATH, &path)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(CHILD_EXIT));
        assert_saved(&path, &current_bytes, &current);
        assert_saved(&backup, &current_bytes, &current);
        assert!(staging_files(backup.parent().unwrap()).is_empty());

        let staging = staging_files(&scratch.0);
        assert_eq!(staging.len(), 1);
        let abandoned = &staging[0];
        let abandoned_bytes = fs::read(abandoned).unwrap();
        assert_saved(abandoned, &abandoned_bytes, &project("abandoned"));

        save_with_backup(&path, &retry).unwrap();
        assert_eq!(load(&path).unwrap(), retry);
        assert_saved(&backup, &current_bytes, &current);
        assert_saved(abandoned, &abandoned_bytes, &project("abandoned"));
        assert_eq!(staging_files(&scratch.0), staging);
        assert!(staging_files(backup.parent().unwrap()).is_empty());
    }
}

#[cfg(test)]
mod atomic_save_regression {
    use super::*;

    #[test]
    fn recovered_copy_write_failure_and_late_collision_preserve_files() {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "nodes-recovery-injection-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let destination = directory.join("recovered.morph");
        let original = directory.join("original.morph");
        let snapshot = directory.join("recovery.morph");
        let project = Project::new("recover", Graph::default());
        save(&original, &Project::new("original", Graph::default())).unwrap();
        save(&snapshot, &project).unwrap();
        let original_bytes = fs::read(&original).unwrap();
        let recovery_bytes = fs::read(&snapshot).unwrap();

        let disk_full = publish_after_staging(
            &destination,
            |file| {
                file.write_all(b"partial")?;
                file.flush()?;
                Err(std::io::Error::new(
                    std::io::ErrorKind::StorageFull,
                    "injected disk full",
                ))
            },
            || Ok(()),
            false,
        );
        assert!(disk_full.is_err());
        assert!(!destination.exists());
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 2);

        let collision = publish_after_staging(
            &destination,
            |file| file.write_all(&recovery_bytes),
            || {
                fs::write(&destination, b"other process").unwrap();
                Ok(())
            },
            false,
        );
        assert!(collision.is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"other process");
        assert_eq!(fs::read(&original).unwrap(), original_bytes);
        assert_eq!(fs::read(&snapshot).unwrap(), recovery_bytes);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 3);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn interrupted_recovery_copy_child() {
        let Some(path) = std::env::var_os("NODES_TEST_INTERRUPTED_RECOVERY_COPY") else {
            return;
        };
        let result = publish_after_staging(
            Path::new(&path),
            |file| file.write_all(b"unpublished recovery"),
            || std::process::exit(73),
            false,
        );
        panic!("child did not reach crash boundary: {result:?}");
    }

    #[test]
    fn process_exit_before_recovery_publication_keeps_sources_and_hides_partial_copy() {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "nodes-recovery-copy-exit-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let original = directory.join("original.morph");
        let snapshot = directory.join("recovery.morph");
        let destination = directory.join("restored.morph");
        save(&original, &Project::new("original", Graph::default())).unwrap();
        save(&snapshot, &Project::new("snapshot", Graph::default())).unwrap();
        let original_bytes = fs::read(&original).unwrap();
        let recovery_bytes = fs::read(&snapshot).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "persistence::atomic_save_regression::interrupted_recovery_copy_child",
            ])
            .env("NODES_TEST_INTERRUPTED_RECOVERY_COPY", &destination)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(73));
        assert!(!destination.exists());
        assert_eq!(fs::read(&original).unwrap(), original_bytes);
        assert_eq!(fs::read(&snapshot).unwrap(), recovery_bytes);
        assert_eq!(list_recovery_paths(&snapshot).unwrap(), vec![snapshot]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn recovery_checksum_matches_independent_reference_vector() {
        assert_eq!(recovery_checksum(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(recovery_checksum(b"hello"), 0xa430_d846_80aa_bd0b);
    }

    #[test]
    fn disk_full_during_autosave_preserves_both_payloads_and_checksums() {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "nodes-autosave-full-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let slot = RecoverySlot::new(&directory.join("recovery.morph")).unwrap();
        let first = Project::new("First", Graph::default());
        let second = Project::new("Second", Graph::default());
        let third = Project::new("Third", Graph::default());
        slot.save(&first).unwrap();
        slot.save(&second).unwrap();
        let fallback = slot.path.with_file_name("previous.morph");
        let paths = [
            slot.path.clone(),
            fallback.clone(),
            recovery_checksum_path(&slot.path),
            recovery_checksum_path(&fallback),
        ];
        let old_bytes = paths.each_ref().map(|path| fs::read(path).unwrap());
        let result = slot.save_with_fault_boundaries(
            &third,
            |file, bytes| {
                file.write_all(&bytes[..bytes.len() / 2])?;
                file.flush()?;
                Err(std::io::Error::new(
                    std::io::ErrorKind::StorageFull,
                    "injected autosave disk full",
                ))
            },
            || panic!("failed staging must not publish metadata"),
        );
        assert!(result.is_err());
        assert_eq!(
            paths.each_ref().map(|path| fs::read(path).unwrap()),
            old_bytes
        );
        assert_eq!(load_recovery(&slot.path).unwrap(), second);
        assert_eq!(load_recovery(&fallback).unwrap(), first);
        assert_eq!(
            fs::read_dir(slot.path.parent().unwrap()).unwrap().count(),
            4
        );
        slot.save(&third).unwrap();
        assert_eq!(load_recovery(&slot.path).unwrap(), third);
        assert_eq!(load_recovery(&fallback).unwrap(), second);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn compact_fallback_storage_error_preserves_generations_and_checksums() {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "nodes-autosave-compact-full-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let slot = RecoverySlot::new(&directory.join("recovery.morph")).unwrap();
        let first = Project::new("First", Graph::default());
        let second = Project::new("Second", Graph::default());
        slot.save(&first).unwrap();
        slot.save(&second).unwrap();

        let target = MAX_PROJECT_BYTES - 512 * 1024;
        let mut graph = Graph::default();
        let script = format!("//{}", "x".repeat(720));
        for index in 0..8_000 {
            let id = graph
                .add(
                    crate::model::NodeKind::Script,
                    [(index % 128) as f32 * 200., (index / 128) as f32 * 100.],
                )
                .unwrap();
            graph.node_mut(id).unwrap().script = script.clone();
        }
        let mut compact = Project::new("compact fallback", graph);
        let base_len = serde_json::to_vec(&compact).unwrap().len();
        assert!(base_len <= target, "{base_len} > {target}");
        let mut remaining = target - base_len;
        for node in &mut compact.graph.nodes {
            if remaining == 0 {
                break;
            }
            let room = crate::script::MAX_SCRIPT_BYTES - node.script.len();
            let add = remaining.min(room);
            node.script.extend(std::iter::repeat_n('x', add));
            remaining -= add;
        }
        assert_eq!(remaining, 0, "fixture capacity exhausted");
        compact.validate().unwrap();
        assert_eq!(serde_json::to_vec(&compact).unwrap().len(), target);
        assert!(encode_normal_copy(&compact).is_err());
        assert!(encode_compact_recovery_snapshot(&compact).is_ok());

        let fallback = slot.path.with_file_name("previous.morph");
        let paths = [
            slot.path.clone(),
            fallback.clone(),
            recovery_checksum_path(&slot.path),
            recovery_checksum_path(&fallback),
        ];
        let old_bytes = paths.each_ref().map(|path| fs::read(path).unwrap());
        let mut write_calls = 0;
        let result = slot.save_with_fault_boundaries(
            &compact,
            |file, bytes| {
                write_calls += 1;
                file.write_all(&bytes[..bytes.len() / 2])?;
                file.flush()?;
                Err(std::io::Error::new(
                    std::io::ErrorKind::StorageFull,
                    "injected compact autosave disk full",
                ))
            },
            || panic!("failed staging must not publish metadata"),
        );
        assert!(result.is_err());
        assert_eq!(write_calls, 1);
        assert_eq!(
            paths.each_ref().map(|path| fs::read(path).unwrap()),
            old_bytes
        );
        assert_eq!(load_recovery(&slot.path).unwrap(), second);
        assert_eq!(load_recovery(&fallback).unwrap(), first);
        assert_eq!(
            fs::read_dir(slot.path.parent().unwrap()).unwrap().count(),
            4
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn interrupted_autosave_after_checksum_child() {
        let Some(path) = std::env::var_os("NODES_TEST_AUTOSAVE_CHECKSUM_EXIT") else {
            return;
        };
        let path = PathBuf::from(path);
        let slot = RecoverySlot {
            root: path
                .parent()
                .and_then(Path::parent)
                .unwrap_or(Path::new("."))
                .to_path_buf(),
            path,
            abandoned: Vec::new(),
        };
        let third = Project::new("Third", Graph::default());
        let result = slot.save_with_fault_boundaries(
            &third,
            |file, bytes| file.write_all(bytes),
            || std::process::exit(73),
        );
        panic!("child did not reach autosave publication boundary: {result:?}");
    }

    #[test]
    fn process_exit_after_checksum_publication_keeps_last_good_autosave() {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "nodes-autosave-checksum-exit-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let original = directory.join("original.morph");
        let legacy = directory.join("recovery.morph");
        let slot = RecoverySlot::new(&legacy).unwrap();
        let first = Project::new("First", Graph::default());
        let second = Project::new("Second", Graph::default());
        let third = Project::new("Third", Graph::default());
        save(&original, &first).unwrap();
        let original_bytes = fs::read(&original).unwrap();
        slot.save(&first).unwrap();
        slot.save(&second).unwrap();
        let latest_bytes = fs::read(&slot.path).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "persistence::atomic_save_regression::interrupted_autosave_after_checksum_child",
            ])
            .env("NODES_TEST_AUTOSAVE_CHECKSUM_EXIT", &slot.path)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(73));
        assert_eq!(fs::read(&original).unwrap(), original_bytes);
        assert_eq!(fs::read(&slot.path).unwrap(), latest_bytes);
        assert_eq!(load_recovery(&slot.path).unwrap(), second);
        let fallback = slot.path.with_file_name("previous.morph");
        // The earlier backup rotation may already have succeeded. The last
        // good autosave is still intact, even if both generations now match.
        assert_eq!(load_recovery(&fallback).unwrap(), second);
        let candidates = list_recovery_paths(&legacy).unwrap();
        assert_eq!(candidates.len(), 2);
        assert!(candidates.contains(&slot.path));
        assert!(candidates.contains(&fallback));
        slot.save(&third).unwrap();
        assert_eq!(load_recovery(&slot.path).unwrap(), third);
        assert_eq!(load_recovery(&fallback).unwrap(), second);
        assert_eq!(fs::read(&original).unwrap(), original_bytes);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn partial_staging_write_failure_preserves_destination() {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "nodes-atomic-failure-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let destination = directory.join("project.morph");
        fs::write(&destination, b"last complete project").unwrap();

        // Flush bytes to the staging file before simulating a write failure.
        let result = atomic_write(&destination, |file| {
            file.write_all(&[0u8; 256 * 1024])?;
            file.flush()?;
            Err(std::io::Error::other("injected storage failure"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"last complete project");
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }

    // Normally a no-op. The parent invokes this one test in a subprocess.
    #[test]
    fn interrupted_save_child() {
        let Some(path) = std::env::var_os("NODES_TEST_INTERRUPTED_SAVE_PATH") else {
            return;
        };
        let result = atomic_write(Path::new(&path), |file| {
            file.write_all(b"unpublished project")?;
            file.flush()?;
            file.get_ref().sync_all()?;
            // Exit without unwinding, dropping buffers, or cleaning up staging.
            std::process::exit(73);
        });
        panic!("child did not reach crash boundary: {result:?}");
    }

    #[test]
    fn process_exit_before_rename_preserves_previous_project() {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "nodes-atomic-exit-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let destination = directory.join("project.morph");
        let project = Project::new("last good project", Graph::default());
        save(&destination, &project).unwrap();
        let before = fs::read(&destination).unwrap();

        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "persistence::atomic_save_regression::interrupted_save_child",
            ])
            .env("NODES_TEST_INTERRUPTED_SAVE_PATH", &destination)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(73));
        assert_eq!(fs::read(&destination).unwrap(), before);
        assert_eq!(load(&destination).unwrap(), project);
        // The abandoned temporary file remains unpublished.
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 2);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn storage_full_after_partial_staging_write_preserves_destination() {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "nodes-storage-full-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let destination = directory.join("project.morph");
        fs::write(&destination, b"last complete project").unwrap();

        let result = atomic_write(&destination, |file| {
            file.write_all(b"partial replacement bytes")?;
            file.flush()?;
            Err(std::io::Error::new(
                std::io::ErrorKind::StorageFull,
                "injected ENOSPC",
            ))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"last complete project");
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn pre_publish_failure_removes_staging_and_preserves_destination() {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "nodes-pre-publish-failure-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let destination = directory.join("project.morph");
        fs::write(&destination, b"last complete project").unwrap();

        let result = atomic_write_after_staging(
            &destination,
            |file| file.write_all(b"fully staged replacement"),
            || Err("injected publication permission failure".into()),
        );
        assert!(result.is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"last complete project");
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }
}

#[cfg(test)]
mod checked_save_tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodes-save-conflict-{}-{}",
                std::process::id(),
                TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn stale_external_save_preserves_file_and_previous_backup() {
        let scratch = Scratch::new();
        let path = scratch.0.join("日本語 作品.morph");
        let project = Project::new("first", Graph::default());
        let first = save_with_backup_checked(&path, &project, None).unwrap();
        let (mut left, source) = load_with_bytes(&path).unwrap();
        let (mut right, same_source) = load_with_bytes(&path).unwrap();
        assert_eq!(source, first);
        assert_eq!(same_source, first);
        left.name = "left".into();
        let saved = save_with_backup_checked(&path, &left, Some(&source)).unwrap();
        let backup = backup_directory(&path).unwrap().join("previous.morph");
        assert_eq!(fs::read(&backup).unwrap(), first);
        right.name = "right".into();
        assert!(
            save_with_backup_checked(&path, &right, Some(&same_source))
                .unwrap_err()
                .contains("保存競合")
        );
        assert_eq!(fs::read(&path).unwrap(), saved);
        assert_eq!(fs::read(&backup).unwrap(), first);
        let (reopened, source) = load_with_bytes(&path).unwrap();
        assert_eq!(reopened.name, "left");
        assert_eq!(source, saved);
        assert!(save_with_backup_checked(&path, &right, None).is_err());
        assert_eq!(fs::read(&path).unwrap(), saved);
    }

    #[test]
    fn cooperating_writer_lease_cannot_be_stolen() {
        let scratch = Scratch::new();
        let path = scratch.0.join("shared.morph");
        let project = Project::new("first", Graph::default());
        let source = save_with_backup_checked(&path, &project, None).unwrap();
        let lease = SaveLease::acquire(&path).unwrap();
        let lock = lease.0.clone();
        assert!(save_with_backup_checked(&path, &project, Some(&source)).is_err());
        assert!(lock.is_file());
        assert_eq!(fs::read(&path).unwrap(), source);
        drop(lease);
        assert!(!lock.exists());
        assert!(save_with_backup_checked(&path, &project, Some(&source)).is_ok());
    }

    fn dead_lock_owner() -> SaveLockOwner {
        SaveLockOwner {
            pid: u32::MAX - 1,
            timestamp_ns: 1,
            nonce: 7,
        }
    }

    #[test]
    fn save_lock_owner_metadata_round_trips_and_rejects_corrupt_records() {
        let owner = SaveLockOwner {
            pid: 42,
            timestamp_ns: 123_456_789,
            nonce: 9,
        };
        assert_eq!(
            SaveLockOwner::parse(owner.encode().as_bytes()),
            Some(owner.clone())
        );
        assert!(SaveLockOwner::parse(b"").is_none());
        assert!(SaveLockOwner::parse(b"legacy empty lock").is_none());
        assert!(
            SaveLockOwner::parse(b"nodes-save-lock-v1\npid=0\ntimestamp_ns=1\nnonce=2\n").is_none()
        );
        assert!(SaveLockOwner::parse(b"nodes-save-lock-v1\npid=42\n").is_none());
        assert!(
            SaveLockOwner::parse(b"nodes-save-lock-v1\npid=42\ntimestamp_ns=1\nnonce=2\nextra=3\n")
                .is_none()
        );
    }

    #[test]
    fn stale_dead_process_lease_is_recovered() {
        let scratch = Scratch::new();
        let path = scratch.0.join("stale.morph");
        let lock = backup_directory(&path).unwrap().join("save.lock");
        let stale = dead_lock_owner();
        fs::write(&lock, stale.encode()).unwrap();
        let lease = SaveLease::acquire(&path).unwrap();
        let written = SaveLockOwner::parse(&fs::read(&lock).unwrap()).unwrap();
        assert_eq!(written, lease.1);
        assert_eq!(written.pid, std::process::id());
        assert_ne!(written.nonce, stale.nonce);
        drop(lease);
        assert!(!lock.exists());
    }

    #[test]
    fn malformed_and_legacy_leases_are_recovered() {
        let scratch = Scratch::new();
        let path = scratch.0.join("corrupt.morph");
        let lock = backup_directory(&path).unwrap().join("save.lock");
        for contents in [
            b"".as_slice(),
            b"legacy".as_slice(),
            b"nodes-save-lock-v1\npid=0\ntimestamp_ns=1\nnonce=2\n".as_slice(),
        ] {
            fs::write(&lock, contents).unwrap();
            let lease = SaveLease::acquire(&path).unwrap();
            assert_eq!(lease.1.pid, std::process::id());
            assert!(SaveLockOwner::parse(&fs::read(&lock).unwrap()).is_some());
            drop(lease);
            assert!(!lock.exists());
        }
    }

    #[test]
    fn stale_recovery_guard_does_not_block_lease_recovery() {
        let scratch = Scratch::new();
        let path = scratch.0.join("guard.morph");
        let directory = backup_directory(&path).unwrap();
        let lock = directory.join("save.lock");
        let guard = directory.join(SAVE_LOCK_RECOVERY_NAME);
        let stale = dead_lock_owner();
        fs::write(&lock, stale.encode()).unwrap();
        fs::write(&guard, stale.encode()).unwrap();
        let lease = SaveLease::acquire(&path).unwrap();
        assert!(!guard.exists());
        assert!(SaveLockOwner::parse(&fs::read(&lock).unwrap()).is_some());
        drop(lease);
        assert!(!lock.exists());
    }

    #[test]
    fn concurrent_stale_lock_recovery_has_single_winner() {
        use std::sync::{Arc, Barrier};
        let scratch = Scratch::new();
        let path = scratch.0.join("concurrent.morph");
        let lock = backup_directory(&path).unwrap().join("save.lock");
        fs::write(&lock, dead_lock_owner().encode()).unwrap();
        let workers = 8;
        let barrier = Arc::new(Barrier::new(workers));
        let mut handles = Vec::new();
        for _ in 0..workers {
            let path = path.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                SaveLease::acquire(&path)
            }));
        }
        let mut leases = Vec::new();
        let mut failures = 0;
        for handle in handles {
            match handle.join().unwrap() {
                Ok(lease) => leases.push(lease),
                Err(_) => failures += 1,
            }
        }
        assert_eq!(leases.len(), 1);
        assert_eq!(failures, workers - 1);
        let current = SaveLockOwner::parse(&fs::read(&lock).unwrap()).unwrap();
        assert_eq!(current.pid, std::process::id());
        assert_eq!(leases[0].1, current);
        drop(leases);
        assert!(!lock.exists());
    }

    #[test]
    fn recovery_publication_fallback_publishes_and_cleans_staging() {
        let scratch = Scratch::new();
        let path = scratch.0.join("recovered.morph");
        let bytes = b"restored document";
        let result = publish_after_staging_with(
            &path,
            |file| file.write_all(bytes),
            || Ok(()),
            false,
            |staged, destination| {
                let mut output = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(destination)?;
                output.write_all(&fs::read(staged)?)?;
                output.sync_all()
            },
        );
        assert!(result.is_ok());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    }

    #[test]
    fn recovery_publication_fallback_failure_preserves_existing_file() {
        let scratch = Scratch::new();
        let path = scratch.0.join("recovered.morph");
        let result = publish_after_staging_with(
            &path,
            |file| file.write_all(b"restored"),
            || fs::write(&path, b"competing").map_err(|e| e.to_string()),
            false,
            |_, _| Err(io::Error::other("injected publish failure")),
        );
        let error = result.unwrap_err();
        assert!(error.contains("復元先を作成できませんでした"));
        assert!(error.contains("injected publish failure"));
        assert_eq!(fs::read(&path).unwrap(), b"competing");
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    }
}
