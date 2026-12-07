//! Session-owned, read-only external geometry links. No local graph, block or
//! project state is mutated by a source reload.
use crate::import::{self, MAX_IMPORT_BYTES};
use crate::kernel_bridge::{self, BrepValue};
use crate::model::{MAX_TOTAL_WEIGHT, Mesh};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

pub const MAX_REFERENCES: usize = 512;
pub const MAX_REFERENCE_DEPTH: usize = 32;
pub const MAX_REFERENCE_MANIFEST_BYTES: usize = 4 * 1024 * 1024;
const MAX_REFERENCE_PATH_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ReferenceId(u64);

/// Exact import is explicit: never fall back to a mesh if a B-rep cannot be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceMode {
    Mesh,
    ExactBrep,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferenceError {
    InvalidPath,
    InvalidManifest(String),
    UnknownReference,
    TooManyReferences,
    TooDeep,
    HasChildren,
    Cycle(PathBuf),
    Missing(PathBuf),
    Unavailable(PathBuf, String),
    UnsupportedFormat,
    Load(String),
    Cancelled,
    ChangedDuringRead,
    GeometryLimit,
}

impl fmt::Display for ReferenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath => write!(f, "外部参照のパスが正しくありません。"),
            Self::InvalidManifest(message) => write!(f, "外部参照の設定が無効です: {message}"),
            Self::UnknownReference => write!(f, "外部参照が見つかりません。"),
            Self::TooManyReferences => write!(f, "外部参照の数が上限を超えています。"),
            Self::TooDeep => write!(f, "外部参照の階層が深すぎます。"),
            Self::HasChildren => write!(f, "先に子参照を解除してください。"),
            Self::Cycle(path) => write!(f, "外部参照が循環しています: {}", path.display()),
            Self::Missing(path) => write!(f, "参照ファイルがありません: {}", path.display()),
            Self::Unavailable(path, message) => {
                write!(
                    f,
                    "参照ファイルを確認できません: {} ({message})",
                    path.display()
                )
            }
            Self::UnsupportedFormat => write!(f, "選択した参照形式には対応していません。"),
            Self::Load(message) => write!(f, "外部参照を読み込めません: {message}"),
            Self::Cancelled => write!(f, "外部参照の読み込みを停止しました。"),
            Self::ChangedDuringRead => write!(f, "読み込み中に参照元が変更されました。"),
            Self::GeometryLimit => write!(f, "外部参照の形状量が上限を超えています。"),
        }
    }
}

impl std::error::Error for ReferenceError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferenceState {
    Unloaded,
    Current,
    Changed,
    Failed(ReferenceError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SourceStamp {
    canonical_path: PathBuf,
    bytes: u64,
    modified: SystemTime,
}

/// Immutable source geometry. Callers can explicitly clone a mesh or body for
/// local edits, but cannot obtain a mutable reference into the store.
#[derive(Debug)]
pub enum ReferenceGeometry {
    Mesh(Mesh),
    Breps(Vec<BrepValue>),
}

impl ReferenceGeometry {
    fn weight(&self) -> usize {
        fn mesh_weight(mesh: &Mesh) -> usize {
            mesh.vertices.len().saturating_add(mesh.triangles.len())
        }
        match self {
            Self::Mesh(mesh) => mesh_weight(mesh),
            Self::Breps(bodies) => bodies.iter().fold(0usize, |sum, body| {
                sum.saturating_add(mesh_weight(body.preview()))
            }),
        }
    }
}

#[derive(Debug)]
pub struct ReferenceSnapshot {
    stamp: SourceStamp,
    geometry: ReferenceGeometry,
}

impl ReferenceSnapshot {
    pub fn source(&self) -> &Path {
        &self.stamp.canonical_path
    }

    pub fn geometry(&self) -> &ReferenceGeometry {
        &self.geometry
    }
}

#[derive(Debug)]
pub struct ExternalReference {
    parent: Option<ReferenceId>,
    path: PathBuf,
    mode: ReferenceMode,
    state: ReferenceState,
    last_reload_error: Option<ReferenceError>,
    snapshot: Option<Arc<ReferenceSnapshot>>,
}

impl ExternalReference {
    pub fn parent(&self) -> Option<ReferenceId> {
        self.parent
    }

    /// Original link text, including relative paths.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn mode(&self) -> ReferenceMode {
        self.mode
    }

    pub fn state(&self) -> &ReferenceState {
        &self.state
    }

    pub fn last_reload_error(&self) -> Option<&ReferenceError> {
        self.last_reload_error.as_ref()
    }

    /// Last successful result, even if stale. Inspect state before displaying it.
    pub fn last_good(&self) -> Option<&Arc<ReferenceSnapshot>> {
        self.snapshot.as_ref()
    }

    /// Only a snapshot current at the last explicit poll or reload.
    pub fn current(&self) -> Option<&Arc<ReferenceSnapshot>> {
        if self.state == ReferenceState::Current {
            self.last_good()
        } else {
            None
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferenceDeclaration {
    id: ReferenceId,
    parent: Option<ReferenceId>,
    path: PathBuf,
    mode: ReferenceMode,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferenceManifest {
    version: u32,
    next_id: u64,
    links: Vec<ReferenceDeclaration>,
}

/// One runtime reference tree. The caller owns the host document and supplies
/// nested link declarations explicitly; foreign graphs are never executed.
pub struct ReferenceStore {
    host: PathBuf,
    next_id: u64,
    links: BTreeMap<ReferenceId, ExternalReference>,
}

impl ReferenceStore {
    /// The host must have an absolute document path (not a directory). It may
    /// not exist yet, but its parent directory must exist when links resolve.
    pub fn new(host: PathBuf) -> Result<Self, ReferenceError> {
        validate_host(&host)?;
        Ok(Self {
            host,
            next_id: 1,
            links: BTreeMap::new(),
        })
    }

    /// Serialize link declarations only, not geometry or absolute host location.
    /// The caller may explicitly save these bytes in a separate auxiliary file.
    pub fn manifest_json(&self) -> Result<Vec<u8>, ReferenceError> {
        let manifest = ReferenceManifest {
            version: 1,
            next_id: self.next_id,
            links: self
                .links
                .iter()
                .map(|(&id, link)| ReferenceDeclaration {
                    id,
                    parent: link.parent,
                    path: link.path.clone(),
                    mode: link.mode,
                })
                .collect(),
        };
        let bytes = serde_json::to_vec_pretty(&manifest)
            .map_err(|error| ReferenceError::InvalidManifest(error.to_string()))?;
        if bytes.len() > MAX_REFERENCE_MANIFEST_BYTES {
            return Err(ReferenceError::InvalidManifest("size limit".into()));
        }
        Ok(bytes)
    }

    /// Restore declared links without probing or importing reference files.
    /// All links start unloaded. The user must explicitly poll/reload them.
    /// The selected host may be in a relocated project directory.
    pub fn from_manifest(host: PathBuf, bytes: &[u8]) -> Result<Self, ReferenceError> {
        if bytes.len() > MAX_REFERENCE_MANIFEST_BYTES {
            return Err(ReferenceError::InvalidManifest("size limit".into()));
        }
        if !host.is_absolute() || host.file_name().is_none() {
            return Err(ReferenceError::InvalidPath);
        }
        let manifest: ReferenceManifest = serde_json::from_slice(bytes)
            .map_err(|error| ReferenceError::InvalidManifest(error.to_string()))?;
        if manifest.version != 1 || manifest.next_id == 0 {
            return Err(ReferenceError::InvalidManifest("version or ID".into()));
        }
        if manifest.links.len() > MAX_REFERENCES {
            return Err(ReferenceError::TooManyReferences);
        }
        let mut links = BTreeMap::new();
        for declaration in manifest.links {
            validate_link_path(&declaration.path)?;
            if declaration.id.0 == 0 || declaration.id.0 >= manifest.next_id {
                return Err(ReferenceError::InvalidManifest("invalid link ID".into()));
            }
            let previous = links.insert(
                declaration.id,
                ExternalReference {
                    parent: declaration.parent,
                    path: declaration.path,
                    mode: declaration.mode,
                    state: ReferenceState::Unloaded,
                    last_reload_error: None,
                    snapshot: None,
                },
            );
            if previous.is_some() {
                return Err(ReferenceError::InvalidManifest("duplicate link ID".into()));
            }
        }
        for &id in links.keys() {
            let mut seen = BTreeSet::new();
            let mut cursor = Some(id);
            while let Some(current) = cursor {
                if !seen.insert(current) {
                    return Err(ReferenceError::InvalidManifest("parent cycle".into()));
                }
                if seen.len() > MAX_REFERENCE_DEPTH {
                    return Err(ReferenceError::TooDeep);
                }
                cursor = links
                    .get(&current)
                    .ok_or_else(|| ReferenceError::InvalidManifest("missing parent".into()))?
                    .parent;
            }
        }
        Ok(Self {
            host,
            next_id: manifest.next_id,
            links,
        })
    }

    /// Update the host location after Save As or a directory move. Relative
    /// links keep their original text; no old snapshots are discarded.
    pub fn rebase_host(&mut self, host: PathBuf) -> Result<(), ReferenceError> {
        validate_host(&host)?;
        let previous = std::mem::replace(&mut self.host, host);
        if let Err(error) = self.reject_resolvable_cycles() {
            self.host = previous;
            return Err(error);
        }
        self.poll_all();
        Ok(())
    }

    pub fn get(&self, id: ReferenceId) -> Option<&ExternalReference> {
        self.links.get(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (ReferenceId, &ExternalReference)> {
        self.links.iter().map(|(&id, link)| (id, link))
    }

    /// Attach without reading geometry. Missing links remain registered so they
    /// can recover when the file returns or the user explicitly relinks them.
    pub fn attach(
        &mut self,
        parent: Option<ReferenceId>,
        path: PathBuf,
        mode: ReferenceMode,
    ) -> Result<ReferenceId, ReferenceError> {
        validate_link_path(&path)?;
        if self.links.len() >= MAX_REFERENCES {
            return Err(ReferenceError::TooManyReferences);
        }
        let state = self.initial_state(parent, &path)?;
        let id = ReferenceId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(ReferenceError::TooManyReferences)?;
        self.links.insert(
            id,
            ExternalReference {
                parent,
                path,
                mode,
                state,
                last_reload_error: None,
                snapshot: None,
            },
        );
        Ok(id)
    }

    /// Change only this link's address. Preserve its last good geometry and
    /// refresh descendants' statuses because their relative base may change.
    pub fn relink(&mut self, id: ReferenceId, path: PathBuf) -> Result<(), ReferenceError> {
        validate_link_path(&path)?;
        let parent = self
            .links
            .get(&id)
            .ok_or(ReferenceError::UnknownReference)?
            .parent;
        self.initial_state(parent, &path)?;
        let link = self
            .links
            .get_mut(&id)
            .ok_or(ReferenceError::UnknownReference)?;
        let previous = std::mem::replace(&mut link.path, path);
        if let Err(error) = self.reject_resolvable_cycles() {
            self.links.get_mut(&id).expect("validated link").path = previous;
            return Err(error);
        }
        self.links
            .get_mut(&id)
            .expect("validated link")
            .last_reload_error = None;
        self.poll_all();
        Ok(())
    }

    pub fn detach(&mut self, id: ReferenceId) -> Result<(), ReferenceError> {
        if self.links.values().any(|link| link.parent == Some(id)) {
            return Err(ReferenceError::HasChildren);
        }
        self.links
            .remove(&id)
            .map(|_| ())
            .ok_or(ReferenceError::UnknownReference)
    }

    /// A changed parent or host can make an existing descendant cyclic.
    /// Reject the proposed topology before changing states or snapshots.
    /// Missing paths remain diagnostic entries, checked again before reload.
    fn reject_resolvable_cycles(&self) -> Result<(), ReferenceError> {
        for link in self.links.values() {
            if let Err(error @ ReferenceError::Cycle(_)) = self.resolve(link.parent, &link.path) {
                return Err(error);
            }
        }
        Ok(())
    }

    fn initial_state(
        &self,
        parent: Option<ReferenceId>,
        path: &Path,
    ) -> Result<ReferenceState, ReferenceError> {
        match self.resolve(parent, path) {
            Ok(_) => Ok(ReferenceState::Unloaded),
            Err(error @ (ReferenceError::Missing(_) | ReferenceError::Unavailable(_, _))) => {
                Ok(ReferenceState::Failed(error))
            }
            Err(error) => Err(error),
        }
    }

    /// Cheap metadata-based polling. Does not parse files or replace geometry.
    /// Same-size writes preserving mtime need an explicit reload.
    pub fn poll(&mut self, id: ReferenceId) -> Result<ReferenceState, ReferenceError> {
        let link = self
            .links
            .get(&id)
            .ok_or(ReferenceError::UnknownReference)?;
        let state = match self.resolve(link.parent, &link.path) {
            Err(error) => ReferenceState::Failed(error),
            Ok(stamp) => match (&link.snapshot, &link.last_reload_error) {
                (Some(snapshot), _) if snapshot.stamp != stamp => ReferenceState::Changed,
                (_, Some(error)) => ReferenceState::Failed(error.clone()),
                (Some(_), None) => ReferenceState::Current,
                (None, None) => ReferenceState::Unloaded,
            },
        };
        self.links
            .get_mut(&id)
            .ok_or(ReferenceError::UnknownReference)?
            .state = state.clone();
        Ok(state)
    }

    pub fn poll_all(&mut self) {
        let ids: Vec<_> = self.links.keys().copied().collect();
        for id in ids {
            // IDs come from this store; polling never removes links.
            let _ = self.poll(id);
        }
    }

    /// Explicitly reload one reference, even when metadata has not changed.
    /// Commit only after a complete, uncancelled import and a second source
    /// check. The caller may retain old snapshots through Arc for previews.
    pub fn reload(
        &mut self,
        id: ReferenceId,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), ReferenceError> {
        let result = self.prepare_reload(id, cancel);
        let link = self
            .links
            .get_mut(&id)
            .ok_or(ReferenceError::UnknownReference)?;
        match result {
            Ok(snapshot) => {
                link.snapshot = Some(Arc::new(snapshot));
                link.last_reload_error = None;
                link.state = ReferenceState::Current;
                Ok(())
            }
            Err(error) => {
                link.last_reload_error = Some(error.clone());
                link.state = ReferenceState::Failed(error.clone());
                Err(error)
            }
        }
    }

    fn prepare_reload(
        &self,
        id: ReferenceId,
        cancel: &dyn Fn() -> bool,
    ) -> Result<ReferenceSnapshot, ReferenceError> {
        let link = self
            .links
            .get(&id)
            .ok_or(ReferenceError::UnknownReference)?;
        check_cancel(cancel)?;
        let before = self.resolve(link.parent, &link.path)?;
        if before.bytes > MAX_IMPORT_BYTES {
            return Err(ReferenceError::GeometryLimit);
        }
        let loaded = load_geometry(&before.canonical_path, link.mode, cancel);
        check_cancel(cancel)?;
        let geometry = loaded?;
        let after = self.resolve(link.parent, &link.path)?;
        if before != after {
            return Err(ReferenceError::ChangedDuringRead);
        }
        // This bounds retained preview geometry, not all native-kernel memory
        // or snapshots retained by callers. Per-file import limits also apply.
        let retained = self
            .links
            .iter()
            .filter(|(other, _)| **other != id)
            .filter_map(|(_, link)| link.snapshot.as_ref())
            .fold(geometry.weight(), |sum, snapshot| {
                sum.saturating_add(snapshot.geometry.weight())
            });
        if retained > MAX_TOTAL_WEIGHT {
            return Err(ReferenceError::GeometryLimit);
        }
        check_cancel(cancel)?;
        Ok(ReferenceSnapshot {
            stamp: after,
            geometry,
        })
    }

    fn resolve(
        &self,
        parent: Option<ReferenceId>,
        path: &Path,
    ) -> Result<SourceStamp, ReferenceError> {
        let mut ancestors = Vec::new();
        let mut cursor = parent;
        while let Some(id) = cursor {
            if ancestors.len() >= MAX_REFERENCE_DEPTH - 1 {
                return Err(ReferenceError::TooDeep);
            }
            let link = self
                .links
                .get(&id)
                .ok_or(ReferenceError::UnknownReference)?;
            ancestors.push(link.path.as_path());
            cursor = link.parent;
        }
        let host = host_identity(&self.host)?;
        let mut directory = host
            .parent()
            .ok_or(ReferenceError::InvalidPath)?
            .to_path_buf();
        let mut seen = BTreeSet::from([host]);
        let mut stamp = None;
        for source in ancestors.into_iter().rev().chain(std::iter::once(path)) {
            let candidate = directory.join(source);
            if seen.contains(&candidate) {
                return Err(ReferenceError::Cycle(candidate));
            }
            let canonical = match fs::canonicalize(&candidate) {
                Ok(canonical) => canonical,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    // A not-yet-saved host can still be the target of a cycle.
                    if let (Some(parent), Some(name)) = (candidate.parent(), candidate.file_name())
                        && let Ok(parent) = fs::canonicalize(parent)
                        && seen.contains(&parent.join(name))
                    {
                        return Err(ReferenceError::Cycle(parent.join(name)));
                    }
                    return Err(io_error(&candidate, error));
                }
                Err(error) => return Err(io_error(&candidate, error)),
            };
            if !seen.insert(canonical.clone()) {
                return Err(ReferenceError::Cycle(canonical));
            }
            let meta = fs::metadata(&canonical).map_err(|error| io_error(&canonical, error))?;
            if !meta.is_file() {
                return Err(ReferenceError::Unavailable(
                    canonical,
                    "通常のファイルではありません。".into(),
                ));
            }
            let modified = meta
                .modified()
                .map_err(|error| io_error(&canonical, error))?;
            directory = canonical
                .parent()
                .ok_or(ReferenceError::InvalidPath)?
                .to_path_buf();
            stamp = Some(SourceStamp {
                canonical_path: canonical,
                bytes: meta.len(),
                modified,
            });
        }
        stamp.ok_or(ReferenceError::InvalidPath)
    }
}

fn validate_host(host: &Path) -> Result<(), ReferenceError> {
    if !host.is_absolute() || host.file_name().is_none() || host.is_dir() {
        return Err(ReferenceError::InvalidPath);
    }
    Ok(())
}

fn validate_link_path(path: &Path) -> Result<(), ReferenceError> {
    if path.as_os_str().is_empty()
        || path.as_os_str().len() > MAX_REFERENCE_PATH_BYTES
        || path.file_name().is_none()
        || (!path.is_absolute()
            && path
                .components()
                .any(|part| matches!(part, Component::RootDir | Component::Prefix(_))))
    {
        return Err(ReferenceError::InvalidPath);
    }
    Ok(())
}

fn host_identity(host: &Path) -> Result<PathBuf, ReferenceError> {
    match fs::canonicalize(host) {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let directory = host.parent().ok_or(ReferenceError::InvalidPath)?;
            let name = host.file_name().ok_or(ReferenceError::InvalidPath)?;
            Ok(fs::canonicalize(directory)
                .map_err(|error| io_error(directory, error))?
                .join(name))
        }
        Err(error) => Err(io_error(host, error)),
    }
}

fn io_error(path: &Path, error: io::Error) -> ReferenceError {
    if error.kind() == io::ErrorKind::NotFound {
        ReferenceError::Missing(path.to_path_buf())
    } else {
        ReferenceError::Unavailable(path.to_path_buf(), error.to_string())
    }
}

fn check_cancel(cancel: &dyn Fn() -> bool) -> Result<(), ReferenceError> {
    if cancel() {
        Err(ReferenceError::Cancelled)
    } else {
        Ok(())
    }
}

fn load_geometry(
    path: &Path,
    mode: ReferenceMode,
    cancel: &dyn Fn() -> bool,
) -> Result<ReferenceGeometry, ReferenceError> {
    match mode {
        ReferenceMode::Mesh => {
            if import::format_of(path).is_none() {
                return Err(ReferenceError::UnsupportedFormat);
            }
            let path = path.to_str().ok_or(ReferenceError::InvalidPath)?;
            import::read_file(path, cancel)
                .map(ReferenceGeometry::Mesh)
                .map_err(ReferenceError::Load)
        }
        ReferenceMode::ExactBrep => {
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .ok_or(ReferenceError::UnsupportedFormat)?
                .to_ascii_lowercase();
            if !matches!(extension.as_str(), "3dm" | "step" | "stp" | "iges" | "igs") {
                return Err(ReferenceError::UnsupportedFormat);
            }
            let bytes = read_exact_bytes(path, cancel)?;
            let bodies = if extension == "3dm" {
                // The convenient read_brep_file API discards skipped-body
                // warnings. Use the existing scene parser and reject partials.
                let scene =
                    import::parse_3dm_brep_scene(&bytes, cancel).map_err(ReferenceError::Load)?;
                if !scene.warnings.is_empty() {
                    return Err(ReferenceError::Load(scene.warnings.join(" ")));
                }
                scene.breps
            } else {
                let text = std::str::from_utf8(&bytes)
                    .map_err(|error| ReferenceError::Load(error.to_string()))?;
                if matches!(extension.as_str(), "step" | "stp") {
                    kernel_bridge::step_import(text, cancel)
                } else {
                    kernel_bridge::iges_import(text, cancel)
                }
                .map_err(ReferenceError::Load)?
            };
            Ok(ReferenceGeometry::Breps(bodies))
        }
    }
}

/// Bounded, cancellable byte transport for existing exact-format parsers.
/// No STEP, IGES or 3DM interpretation is implemented here.
fn read_exact_bytes(path: &Path, cancel: &dyn Fn() -> bool) -> Result<Vec<u8>, ReferenceError> {
    check_cancel(cancel)?;
    let file = File::open(path).map_err(|error| io_error(path, error))?;
    let meta = file.metadata().map_err(|error| io_error(path, error))?;
    if !meta.is_file() {
        return Err(ReferenceError::Unavailable(
            path.to_path_buf(),
            "通常のファイルではありません。".into(),
        ));
    }
    if meta.len() > MAX_IMPORT_BYTES {
        return Err(ReferenceError::GeometryLimit);
    }
    let mut reader = file.take(MAX_IMPORT_BYTES + 1);
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        check_cancel(cancel)?;
        let count = match reader.read(&mut chunk) {
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(io_error(path, error)),
        };
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        if bytes.len() as u64 > MAX_IMPORT_BYTES {
            return Err(ReferenceError::GeometryLimit);
        }
    }
    check_cancel(cancel)?;
    Ok(bytes)
}
