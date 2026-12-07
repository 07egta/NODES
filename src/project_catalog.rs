//! Offline CAD part catalog and metadata-only project search.
//! Geometry, placement, and external model reload belong to their respective
//! stores. This module never evaluates a graph or modifies a source document.
use crate::model::{Graph, NodeId};
use crate::persistence::{self, Project};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const MAX_PARTS: usize = 4096;
pub const MAX_DEPENDENCIES: usize = 32_768;
pub const MAX_MANIFEST_BYTES: usize = 8 * 1024 * 1024;
const MAX_METADATA_BYTES: usize = 2 * 1024 * 1024;
const MAX_TEXT: usize = 1024;
const MAX_ATTRIBUTES: usize = 16;
const MAX_SEARCH_ENTRIES: usize = 200_000;
const MAX_SEARCH_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PAGE_SIZE: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    Millimeter,
    Centimeter,
    Meter,
    Inch,
    Foot,
    Unitless,
    Unknown,
}

impl LengthUnit {
    /// No guessed conversion for unknown or dimensionless geometry.
    pub fn meters_per_unit(self) -> Option<f64> {
        match self {
            Self::Millimeter => Some(0.001),
            Self::Centimeter => Some(0.01),
            Self::Meter => Some(1.0),
            Self::Inch => Some(0.0254),
            Self::Foot => Some(0.3048),
            Self::Unitless | Self::Unknown => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attribute {
    pub key: String,
    pub value: String,
}

/// Stable catalog identity independent of source filename or displayed name.
/// These are declared metadata, not a replacement for actual geometry attributes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartRecord {
    pub id: String,
    pub name: String,
    /// Portable slash-separated path relative to the selected library root.
    pub source: String,
    pub unit: LengthUnit,
    pub attributes: Vec<Attribute>,
    /// Explicit dependency declarations, not inferred CAD-file contents.
    pub requires: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    parts: Vec<PartRecord>,
}

fn valid_text(value: &str, allow_empty: bool) -> bool {
    (allow_empty || !value.trim().is_empty())
        && value.len() <= MAX_TEXT
        && !value.chars().any(char::is_control)
}

fn valid_relative_path(value: &str) -> bool {
    valid_text(value, false)
        && !value.contains(['\\', ':'])
        && value
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn validate_parts(parts: Vec<PartRecord>) -> Result<BTreeMap<String, PartRecord>, String> {
    if parts.len() > MAX_PARTS {
        return Err("部品数の上限を超えています。".into());
    }
    let mut by_id = BTreeMap::new();
    let mut edges = 0usize;
    let mut bytes = 0usize;
    for part in parts {
        if !valid_text(&part.id, false)
            || !valid_text(&part.name, false)
            || !valid_relative_path(&part.source)
            || part.attributes.len() > MAX_ATTRIBUTES
        {
            return Err("部品ID、名称、相対パス、属性が無効です。".into());
        }
        bytes += part.id.len() + part.name.len() + part.source.len();
        let mut keys = BTreeSet::new();
        for attr in &part.attributes {
            if !valid_text(&attr.key, false)
                || !valid_text(&attr.value, true)
                || !keys.insert(attr.key.as_str())
            {
                return Err("部品属性のキーが重複しているか無効です。".into());
            }
            bytes += attr.key.len() + attr.value.len();
        }
        edges = edges.saturating_add(part.requires.len());
        if edges > MAX_DEPENDENCIES {
            return Err("依存関係数の上限を超えています。".into());
        }
        let mut deps = BTreeSet::new();
        for dep in &part.requires {
            if !valid_text(dep, false) || !deps.insert(dep.as_str()) {
                return Err("依存部品IDが重複しているか無効です。".into());
            }
            bytes += dep.len();
        }
        if bytes > MAX_METADATA_BYTES {
            return Err("カタログのメタデータ上限を超えています。".into());
        }
        if by_id.insert(part.id.clone(), part).is_some() {
            return Err("部品IDが重複しています。".into());
        }
    }
    reject_cycles(&by_id)?;
    Ok(by_id)
}

/// Kahn traversal of existing records only. Missing dependencies remain
/// representable for diagnosis; adding them later must also pass this check.
fn reject_cycles(parts: &BTreeMap<String, PartRecord>) -> Result<(), String> {
    let mut pending: BTreeMap<&str, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for part in parts.values() {
        let mut count = 0;
        for dep in &part.requires {
            if parts.contains_key(dep) {
                count += 1;
                dependents.entry(dep).or_default().push(&part.id);
            }
        }
        pending.insert(&part.id, count);
    }
    let mut ready: VecDeque<&str> = pending
        .iter()
        .filter_map(|(&id, &count)| (count == 0).then_some(id))
        .collect();
    let mut visited = 0;
    while let Some(id) = ready.pop_front() {
        visited += 1;
        if let Some(children) = dependents.get(id) {
            for &child in children {
                let count = pending.get_mut(child).expect("validated catalog vertex");
                *count -= 1;
                if *count == 0 {
                    ready.push_back(child);
                }
            }
        }
    }
    if visited != parts.len() {
        return Err("部品カタログに循環依存があります。".into());
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileState {
    Present {
        canonical_path: PathBuf,
        bytes: u64,
        modified: SystemTime,
    },
    Missing,
    OutsideRoot,
    NotFile,
    Unreadable(ErrorKind),
}

fn io_state(error: &std::io::Error) -> FileState {
    if error.kind() == ErrorKind::NotFound {
        FileState::Missing
    } else {
        FileState::Unreadable(error.kind())
    }
}

fn observe_file(root: &Path, source: &str) -> FileState {
    let canonical_path = match fs::canonicalize(root.join(source)) {
        Ok(path) => path,
        Err(error) => return io_state(&error),
    };
    if !canonical_path.starts_with(root) {
        return FileState::OutsideRoot;
    }
    let metadata = match fs::metadata(&canonical_path) {
        Ok(metadata) => metadata,
        Err(error) => return io_state(&error),
    };
    if !metadata.is_file() {
        return FileState::NotFile;
    }
    match metadata.modified() {
        Ok(modified) => FileState::Present {
            canonical_path,
            bytes: metadata.len(),
            modified,
        },
        Err(error) => io_state(&error),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartObservation {
    pub record: PartRecord,
    pub file: FileState,
    pub missing_dependencies: Vec<String>,
}

pub type CatalogSnapshot = BTreeMap<String, PartObservation>;

/// Includes added, removed, edited, moved, missing and metadata-changed parts.
/// File observations are not content hashes; explicit reload is still needed.
pub fn changed_parts(before: &CatalogSnapshot, after: &CatalogSnapshot) -> Vec<String> {
    before
        .keys()
        .chain(after.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|&id| before.get(id) != after.get(id))
        .cloned()
        .collect()
}

fn canonical_root(root: &Path) -> Result<PathBuf, String> {
    if !root.is_absolute() {
        return Err("ライブラリのルートには絶対パスを指定してください。".into());
    }
    let root = fs::canonicalize(root).map_err(|e| e.to_string())?;
    if !root.is_dir() {
        return Err("ライブラリのルートはフォルダーである必要があります。".into());
    }
    Ok(root)
}

pub struct PartLibrary {
    root: PathBuf,
    parts: BTreeMap<String, PartRecord>,
}

impl PartLibrary {
    pub fn new(root: &Path, parts: Vec<PartRecord>) -> Result<Self, String> {
        Ok(Self {
            root: canonical_root(root)?,
            parts: validate_parts(parts)?,
        })
    }

    /// Catalog-only manifest, independent of .morph and node-package schemas.
    pub fn from_manifest(root: &Path, bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err("カタログファイルのサイズ上限を超えています。".into());
        }
        let manifest: Manifest = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if manifest.version != 1 {
            return Err("未対応の部品カタログ形式です。".into());
        }
        Self::new(root, manifest.parts)
    }

    pub fn load_manifest(root: &Path, path: &Path) -> Result<Self, String> {
        let metadata = fs::metadata(path).map_err(|e| e.to_string())?;
        if !metadata.is_file() || metadata.len() > MAX_MANIFEST_BYTES as u64 {
            return Err("通常の小さなカタログファイルを指定してください。".into());
        }
        let file = File::open(path).map_err(|e| e.to_string())?;
        if !file.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("通常のカタログファイルを指定してください。".into());
        }
        let mut bytes = Vec::new();
        file.take(MAX_MANIFEST_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Self::from_manifest(root, &bytes)
    }

    /// Returns bytes for an explicitly chosen catalog file. No implicit writes.
    pub fn manifest_json(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec_pretty(&Manifest {
            version: 1,
            parts: self.parts.values().cloned().collect(),
        })
        .map_err(|e| e.to_string())?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err("カタログファイルのサイズ上限を超えています。".into());
        }
        Ok(bytes)
    }

    pub fn get(&self, id: &str) -> Option<&PartRecord> {
        self.parts.get(id)
    }

    /// All changes are validated before replacing the catalog. Source files
    /// and previous snapshots are not modified.
    pub fn upsert(&mut self, record: PartRecord) -> Result<(), String> {
        let mut proposed: Vec<_> = self
            .parts
            .values()
            .filter(|part| part.id != record.id)
            .cloned()
            .collect();
        proposed.push(record);
        self.parts = validate_parts(proposed)?;
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<PartRecord, String> {
        if self
            .parts
            .values()
            .any(|part| part.requires.iter().any(|dep| dep == id))
        {
            return Err("他の部品から参照されています。".into());
        }
        self.parts
            .remove(id)
            .ok_or_else(|| "部品が見つかりません。".into())
    }

    pub fn relink(&mut self, id: &str, source: String) -> Result<(), String> {
        let mut record = self
            .get(id)
            .cloned()
            .ok_or_else(|| "部品が見つかりません。".to_string())?;
        record.source = source;
        self.upsert(record)
    }

    /// Move the root explicitly, keeping every stable ID and relative path.
    pub fn rebase(&mut self, root: &Path) -> Result<(), String> {
        self.root = canonical_root(root)?;
        Ok(())
    }

    /// Inspect each distinct file path once. Never open geometry or follow
    /// undeclared dependencies. Missing direct dependencies remain visible.
    pub fn observe(&self) -> CatalogSnapshot {
        let mut files = BTreeMap::new();
        self.parts
            .values()
            .map(|part| {
                let file = files
                    .entry(part.source.as_str())
                    .or_insert_with(|| observe_file(&self.root, &part.source))
                    .clone();
                let missing_dependencies = part
                    .requires
                    .iter()
                    .filter(|id| !self.parts.contains_key(*id))
                    .cloned()
                    .collect();
                (
                    part.id.clone(),
                    PartObservation {
                        record: part.clone(),
                        file,
                        missing_dependencies,
                    },
                )
            })
            .collect()
    }

    /// Resolve a user-selected native part without opening its contents.
    fn native_path(&self, id: &str) -> Result<PathBuf, String> {
        let part = self
            .get(id)
            .ok_or_else(|| "部品が見つかりません。".to_string())?;
        if !Path::new(&part.source)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("morph"))
        {
            return Err("この部品はネイティブ作品ではありません。".into());
        }
        match observe_file(&self.root, &part.source) {
            FileState::Present { canonical_path, .. } => Ok(canonical_path),
            state => Err(format!("部品ファイルを開けません: {state:?}")),
        }
    }

    /// Explicitly open a native graph part using the existing validated codec.
    /// No evaluation, script execution, or mutation.
    pub fn open_native(&self, id: &str) -> Result<Project, String> {
        persistence::load(&self.native_path(id)?)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SearchKey {
    Node(NodeId),
    CadObject(u64),
    BlockDefinition(u64),
    Instance(u64),
    ExternalReference(u64),
    LibraryPart(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchKind {
    Node,
    CadObject,
    BlockDefinition,
    Instance,
    ExternalReference,
    LibraryPart,
}

impl SearchKey {
    pub fn kind(&self) -> SearchKind {
        match self {
            Self::Node(_) => SearchKind::Node,
            Self::CadObject(_) => SearchKind::CadObject,
            Self::BlockDefinition(_) => SearchKind::BlockDefinition,
            Self::Instance(_) => SearchKind::Instance,
            Self::ExternalReference(_) => SearchKind::ExternalReference,
            Self::LibraryPart(_) => SearchKind::LibraryPart,
        }
    }
}

/// Metadata only. Adapters supply stable keys and display metadata from the
/// existing scene, block and external-reference stores; no shape is copied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchRecord {
    pub key: SearchKey,
    pub name: String,
    pub context: String,
}

struct IndexedRecord {
    record: SearchRecord,
    normalized: String,
}

#[derive(Default)]
pub struct ProjectSearch {
    entries: BTreeMap<SearchKey, IndexedRecord>,
    bytes: usize,
}

pub struct SearchPage<'a> {
    pub total: usize,
    pub hits: Vec<&'a SearchRecord>,
}

impl ProjectSearch {
    /// Build a new immutable metadata snapshot after a project revision.
    /// A duplicate key is an error, not an implicit replacement.
    pub fn build(
        graph: &Graph,
        library: Option<&PartLibrary>,
        additional: impl IntoIterator<Item = SearchRecord>,
    ) -> Result<Self, String> {
        let mut index = Self::default();
        for node in &graph.nodes {
            let spec = node.kind.spec();
            index.insert(SearchRecord {
                key: SearchKey::Node(node.id),
                name: node.name.clone(),
                context: format!(
                    "{:?} {} {} {}",
                    node.kind, spec.label, spec.category, spec.keywords
                ),
            })?;
        }
        if let Some(library) = library {
            for part in library.parts.values() {
                use std::fmt::Write as _;
                let mut context = format!("{} {:?}", part.source, part.unit);
                for attr in &part.attributes {
                    let _ = write!(context, " {} {}", attr.key, attr.value);
                }
                index.insert(SearchRecord {
                    key: SearchKey::LibraryPart(part.id.clone()),
                    name: part.name.clone(),
                    context,
                })?;
            }
        }
        for record in additional {
            index.insert(record)?;
        }
        Ok(index)
    }

    fn insert(&mut self, record: SearchRecord) -> Result<(), String> {
        if self.entries.len() >= MAX_SEARCH_ENTRIES
            || record.name.len() > 64 * 1024
            || record.context.len() > 64 * 1024
            || matches!(&record.key, SearchKey::LibraryPart(id) if !valid_text(id, false))
            || self.entries.contains_key(&record.key)
        {
            return Err("検索項目が重複しているか上限を超えています。".into());
        }
        let normalized =
            format!("{:?} {} {}", record.key, record.name, record.context).to_lowercase();
        let bytes = self
            .bytes
            .saturating_add(normalized.len())
            .saturating_add(record.name.len())
            .saturating_add(record.context.len());
        if bytes > MAX_SEARCH_BYTES {
            return Err("検索メタデータの容量上限を超えています。".into());
        }
        self.entries
            .insert(record.key.clone(), IndexedRecord { record, normalized });
        self.bytes = bytes;
        Ok(())
    }

    /// Deterministic case-insensitive AND matching, paged in stable key order.
    /// Offsets refer to this immutable snapshot, not a later project revision.
    /// Cancellation returns no partial page.
    pub fn search(
        &self,
        query: &str,
        kind: Option<SearchKind>,
        offset: usize,
        limit: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<SearchPage<'_>, String> {
        if query.len() > MAX_TEXT || !(1..=MAX_PAGE_SIZE).contains(&limit) {
            return Err("検索条件またはページサイズが無効です。".into());
        }
        if cancel() {
            return Err("検索を取り消しました。".into());
        }
        let query = query.to_lowercase();
        let tokens: Vec<_> = query.split_whitespace().collect();
        let mut total = 0;
        let mut hits = Vec::with_capacity(limit);
        for entry in self.entries.values() {
            if cancel() {
                return Err("検索を取り消しました。".into());
            }
            if kind.is_some_and(|kind| entry.record.key.kind() != kind)
                || !tokens.iter().all(|token| entry.normalized.contains(token))
            {
                continue;
            }
            if total >= offset && hits.len() < limit {
                hits.push(&entry.record);
            }
            total += 1;
        }
        Ok(SearchPage { total, hits })
    }
}

pub mod documents;

#[cfg(test)]
mod tests;
