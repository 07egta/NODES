//! Explicit, portable dependency locks for ordinary .morph files.
//! This is a read-only preflight, not a resolver that executes or imports data.
use crate::{node_package, persistence};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const FORMAT: &str = "nodes-dependency-lock";
pub const VERSION: u32 = 1;
pub const MAX_LOCK_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_DEPENDENCIES: usize = 1024;
pub const MAX_EDGES: usize = 8192;
pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    Millimeter,
    Centimeter,
    Meter,
    Inch,
    Foot,
    Unspecified,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputeMode {
    Cpu,
    Gpu,
    Auto,
    Unspecified,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeVersion {
    pub node: String,
    pub version: String,
}

/// Caller-supplied execution context. This does not change evaluator settings.
/// Graph-local numeric parameters (including node seeds) are bound by the
/// exact project digest. Unknown global context should be declared unspecified.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub engine_revision: String,
    /// Sorted, unique node identifiers; do not put paths or credentials here.
    pub node_versions: Vec<NodeVersion>,
    pub unit: LengthUnit,
    pub seed: Option<u64>,
    pub compute: ComputeMode,
    pub worker_count: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DependencyKind {
    ExternalData,
    Part,
    Project,
    Package { package_id: String, version: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DependencySpec {
    pub id: String,
    /// Forward-slash relative path from the project's directory.
    pub path: String,
    pub kind: DependencyKind,
    /// IDs, not filenames. Multiple instances can refer to one locked ID.
    pub depends_on: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedDependency {
    pub spec: DependencySpec,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DependencyLock {
    format: String,
    schema_version: u32,
    pub project_schema: u32,
    pub project_sha256: String,
    pub context: Context,
    pub dependencies: Vec<LockedDependency>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Missing,
    Unreadable,
    EscapesRoot,
    NotRegular,
    SizeLimit,
    ChangedWhileReading,
    DuplicateFile,
    ContentChanged,
    InvalidProject,
    ProjectSchemaChanged,
    InvalidPackage,
    PackageIdentityChanged,
    EngineChanged,
    NodeVersionsChanged,
    UnitChanged,
    SeedChanged,
    ComputeChanged,
    WorkerCountChanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    Project,
    Context,
    Dependency(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub subject: Subject,
    pub problem: Problem,
}

fn diagnostic(subject: Subject, problem: Problem) -> Diagnostic {
    Diagnostic { subject, problem }
}

fn hex_string(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

fn portable_path(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 1024
        && value.split('/').all(|s| {
            if s.is_empty()
                || s == "."
                || s == ".."
                || s.ends_with(['.', ' '])
                || s.chars()
                    .any(|c| c.is_control() || "\\:<>\"|?*".contains(c))
            {
                return false;
            }
            let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
            !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                && !stem
                    .strip_prefix("COM")
                    .or_else(|| stem.strip_prefix("LPT"))
                    .is_some_and(|n| n.chars().count() == 1 && "123456789¹²³".contains(n))
        })
}

fn sha256(bytes: &[u8]) -> String {
    let hex = b"0123456789abcdef";
    let mut result = String::with_capacity(64);
    for &byte in Sha256::digest(bytes).iter() {
        result.push(char::from(hex[usize::from(byte >> 4)]));
        result.push(char::from(hex[usize::from(byte & 15)]));
    }
    result
}

impl Context {
    fn validate(&self) -> Result<(), String> {
        if !hex_string(&self.engine_revision, 40)
            || self.node_versions.len() > 4096
            || self
                .node_versions
                .iter()
                .any(|n| !token(&n.node) || !token(&n.version))
            || self
                .node_versions
                .windows(2)
                .any(|w| w[0].node >= w[1].node)
            || self.worker_count == Some(0)
        {
            return Err("計算条件またはノード版一覧が正しくありません。".into());
        }
        Ok(())
    }
}

impl DependencyLock {
    pub fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT || self.schema_version != VERSION {
            return Err("未対応の依存ロック形式です。".into());
        }
        self.context.validate()?;
        if self.project_schema == 0
            || !hex_string(&self.project_sha256, 64)
            || self.dependencies.len() > MAX_DEPENDENCIES
        {
            return Err("作品のdigestまたは依存数が正しくありません。".into());
        }
        let mut ids = BTreeMap::new();
        let mut paths = BTreeSet::new();
        let mut releases = BTreeMap::new();
        let mut edges = 0usize;
        for (i, entry) in self.dependencies.iter().enumerate() {
            let spec = &entry.spec;
            if !token(&spec.id)
                || !portable_path(&spec.path)
                || !hex_string(&entry.sha256, 64)
                || ids.insert(spec.id.as_str(), i).is_some()
                || !paths.insert(spec.path.to_ascii_lowercase())
            {
                return Err("依存ID、相対パス、digestの重複または不正があります。".into());
            }
            if let DependencyKind::Package {
                package_id,
                version,
            } = &spec.kind
            {
                if !token(package_id) || !token(version) {
                    return Err("パッケージIDまたは版が正しくありません。".into());
                }
                let previous =
                    releases.insert((package_id.as_str(), version.as_str()), &entry.sha256);
                if previous.is_some_and(|old| old != &entry.sha256) {
                    return Err("同一パッケージ版に異なるdigestがあります。".into());
                }
            }
            edges = edges.saturating_add(spec.depends_on.len());
            if edges > MAX_EDGES {
                return Err("依存辺数が上限を超えています。".into());
            }
        }

        // Iterative Kahn traversal: bounded, no recursive stack growth.
        let mut incoming = vec![0usize; self.dependencies.len()];
        let mut reverse = vec![Vec::new(); self.dependencies.len()];
        for (i, entry) in self.dependencies.iter().enumerate() {
            let mut seen = BTreeSet::new();
            for id in &entry.spec.depends_on {
                if !token(id) {
                    return Err("依存先IDが正しくありません。".into());
                }
                let Some(&j) = ids.get(id.as_str()) else {
                    return Err(format!("未登録の依存ID: {id}"));
                };
                if !seen.insert(j) {
                    return Err("依存辺が重複しています。".into());
                }
                incoming[i] += 1;
                reverse[j].push(i);
            }
        }
        let mut ready: VecDeque<_> = incoming
            .iter()
            .enumerate()
            .filter_map(|(i, &degree)| (degree == 0).then_some(i))
            .collect();
        let mut visited = 0;
        while let Some(i) = ready.pop_front() {
            visited += 1;
            for &j in &reverse[i] {
                incoming[j] -= 1;
                if incoming[j] == 0 {
                    ready.push_back(j);
                }
            }
        }
        if visited != incoming.len() {
            return Err("依存グラフに循環があります。".into());
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_LOCK_BYTES {
            return Err("依存ロックが大きすぎます。".into());
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_LOCK_BYTES {
            return Err("依存ロックが大きすぎます。".into());
        }
        let lock: Self = serde_json::from_slice(bytes)
            .map_err(|e| format!("依存ロックのJSONエラー（{}行目）。", e.line()))?;
        lock.validate()?;
        Ok(lock)
    }

    /// Capture explicitly declared inputs, never discover or import arbitrary
    /// file paths from graph text. Missing or invalid inputs prevent capture.
    pub fn capture(
        project: &Path,
        context: Context,
        specs: Vec<DependencySpec>,
    ) -> Result<Self, String> {
        let mut lock = Self {
            format: FORMAT.into(),
            schema_version: VERSION,
            project_schema: persistence::SCHEMA_VERSION,
            project_sha256: "0".repeat(64),
            context,
            dependencies: specs
                .into_iter()
                .map(|spec| LockedDependency {
                    spec,
                    sha256: "0".repeat(64),
                })
                .collect(),
        };
        lock.validate()?;
        let location = Location::new(project)?;
        let mut budget = MAX_TOTAL_BYTES;
        let snapshot = location
            .project(&mut budget)
            .map_err(|p| format!("作品: {p:?}"))?;
        let document = persistence::decode_project(&snapshot.bytes)?;
        lock.project_schema = document.schema_version;
        lock.project_sha256 = sha256(&snapshot.bytes);
        let mut seen = BTreeSet::from([snapshot.path]);
        for entry in &mut lock.dependencies {
            let subject = &entry.spec.id;
            let snapshot = location
                .dependency(&entry.spec, &mut budget)
                .map_err(|p| format!("依存 {subject}: {p:?}"))?;
            if !seen.insert(snapshot.path) {
                return Err(format!("依存 {subject}: DuplicateFile"));
            }
            check_kind(&entry.spec.kind, &snapshot.bytes)
                .map_err(|p| format!("依存 {subject}: {p:?}"))?;
            entry.sha256 = sha256(&snapshot.bytes);
        }
        lock.validate()?;
        Ok(lock)
    }

    /// No changes to the project, files, lock, package selections or instances.
    /// An empty report means only that the inspected snapshot matched.
    pub fn verify(&self, project: &Path, actual: &Context) -> Result<Vec<Diagnostic>, String> {
        self.validate()?;
        actual.validate()?;
        let location = Location::new(project)?;
        let mut report = Vec::new();
        for (changed, problem) in [
            (
                self.context.engine_revision != actual.engine_revision,
                Problem::EngineChanged,
            ),
            (
                self.context.node_versions != actual.node_versions,
                Problem::NodeVersionsChanged,
            ),
            (self.context.unit != actual.unit, Problem::UnitChanged),
            (self.context.seed != actual.seed, Problem::SeedChanged),
            (
                self.context.compute != actual.compute,
                Problem::ComputeChanged,
            ),
            (
                self.context.worker_count != actual.worker_count,
                Problem::WorkerCountChanged,
            ),
        ] {
            if changed {
                report.push(diagnostic(Subject::Context, problem));
            }
        }
        let mut budget = MAX_TOTAL_BYTES;
        let mut seen = BTreeSet::new();
        match location.project(&mut budget) {
            Err(p) => report.push(diagnostic(Subject::Project, p)),
            Ok(snapshot) => {
                seen.insert(snapshot.path);
                if sha256(&snapshot.bytes) != self.project_sha256 {
                    report.push(diagnostic(Subject::Project, Problem::ContentChanged));
                }
                match persistence::decode_project(&snapshot.bytes) {
                    Err(_) => report.push(diagnostic(Subject::Project, Problem::InvalidProject)),
                    Ok(p) if p.schema_version != self.project_schema => {
                        report.push(diagnostic(Subject::Project, Problem::ProjectSchemaChanged));
                    }
                    Ok(_) => {}
                }
            }
        }
        for entry in &self.dependencies {
            let subject = Subject::Dependency(entry.spec.id.clone());
            match location.dependency(&entry.spec, &mut budget) {
                Err(p) => report.push(diagnostic(subject, p)),
                Ok(snapshot) => {
                    if !seen.insert(snapshot.path) {
                        report.push(diagnostic(subject.clone(), Problem::DuplicateFile));
                    }
                    if sha256(&snapshot.bytes) != entry.sha256 {
                        report.push(diagnostic(subject.clone(), Problem::ContentChanged));
                    }
                    if let Err(p) = check_kind(&entry.spec.kind, &snapshot.bytes) {
                        report.push(diagnostic(subject, p));
                    }
                }
            }
        }
        Ok(report)
    }

    /// Explicitly relocate one or more files. Never adopt changed bytes.
    /// If any dependency or context fails preflight, leave this lock unchanged.
    pub fn relink(
        &mut self,
        project: &Path,
        actual: &Context,
        paths: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let mut candidate = self.clone();
        for (id, path) in paths {
            let entry = candidate
                .dependencies
                .iter_mut()
                .find(|entry| &entry.spec.id == id)
                .ok_or_else(|| "未登録の依存IDです。".to_string())?;
            entry.spec.path.clone_from(path);
        }
        let report = candidate.verify(project, actual)?;
        if !report.is_empty() {
            return Err(format!("再リンクを拒否しました: {report:?}"));
        }
        *self = candidate;
        Ok(())
    }

    /// An old project without a sidecar is explicitly unlocked, not verified.
    pub fn load_optional(project: &Path) -> Result<Option<Self>, String> {
        let location = Location::new(project)?;
        let sidecar = location.root.join(&location.sidecar);
        match fs::symlink_metadata(&sidecar) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("依存ロックを確認できません。".into()),
            Ok(m) if !m.is_file() => {
                return Err("依存ロックは通常のファイルではありません。".into());
            }
            Ok(_) => {}
        }
        let mut budget = MAX_LOCK_BYTES;
        let snapshot = read_snapshot(
            &location.root,
            &location.sidecar,
            MAX_LOCK_BYTES,
            &mut budget,
        )
        .map_err(|p| format!("依存ロック: {p:?}"))?;
        Self::decode(&snapshot.bytes).map(Some)
    }

    /// Explicitly publish or replace the sidecar, only after a clean preflight.
    /// The ordinary .morph is never rewritten. Two-file atomicity is not claimed.
    pub fn save_for_project(&self, project: &Path, actual: &Context) -> Result<(), String> {
        let bytes = self.encode()?;
        let report = self.verify(project, actual)?;
        if !report.is_empty() {
            return Err(format!("依存ロックの保存を拒否しました: {report:?}"));
        }
        // Do not overwrite a corrupt, unknown-format or unrelated sidecar.
        Self::load_optional(project)?;
        let location = Location::new(project)?;
        persistence::save_bytes_atomic(&location.root.join(location.sidecar), &bytes)
    }
}

fn check_kind(kind: &DependencyKind, bytes: &[u8]) -> Result<(), Problem> {
    match kind {
        DependencyKind::Package {
            package_id,
            version,
        } => {
            let package =
                node_package::Package::decode(bytes).map_err(|_| Problem::InvalidPackage)?;
            let info = package.info();
            if &info.manifest.id != package_id || &info.manifest.version != version {
                return Err(Problem::PackageIdentityChanged);
            }
        }
        DependencyKind::Project => {
            persistence::decode_project(bytes).map_err(|_| Problem::InvalidProject)?;
        }
        DependencyKind::Part | DependencyKind::ExternalData => {}
    }
    Ok(())
}

struct Location {
    root: PathBuf,
    project: PathBuf,
    sidecar: PathBuf,
}

impl Location {
    fn new(project: &Path) -> Result<Self, String> {
        if !project
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("morph"))
        {
            return Err("通常の.morph作品を指定してください。".into());
        }
        let name = project.file_name().ok_or("作品名がありません。")?;
        let parent = project
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let root = fs::canonicalize(parent).map_err(|_| "作品フォルダーがありません。")?;
        let mut sidecar = name.to_os_string();
        sidecar.push(".nodeslock");
        Ok(Self {
            root,
            project: PathBuf::from(name),
            sidecar: PathBuf::from(sidecar),
        })
    }

    fn project(&self, budget: &mut usize) -> Result<Snapshot, Problem> {
        let requested = self.root.join(&self.project);
        // A project symlink could alias the sidecar destination; refuse it.
        if !fs::symlink_metadata(requested)
            .map_err(io_problem)?
            .is_file()
        {
            return Err(Problem::NotRegular);
        }
        read_snapshot(
            &self.root,
            &self.project,
            persistence::MAX_PROJECT_BYTES,
            budget,
        )
    }

    fn dependency(&self, spec: &DependencySpec, budget: &mut usize) -> Result<Snapshot, Problem> {
        let path = Path::new(&spec.path);
        // The lock itself must never become a data dependency.
        if path == self.sidecar.as_path() {
            return Err(Problem::DuplicateFile);
        }
        let limit = match &spec.kind {
            DependencyKind::Package { .. } => node_package::MAX_PACKAGE_BYTES,
            DependencyKind::Project => persistence::MAX_PROJECT_BYTES,
            _ => MAX_FILE_BYTES,
        };
        let snapshot = read_snapshot(&self.root, path, limit, budget)?;
        if fs::canonicalize(self.root.join(&self.sidecar))
            .is_ok_and(|sidecar| sidecar == snapshot.path)
        {
            return Err(Problem::DuplicateFile);
        }
        Ok(snapshot)
    }
}

struct Snapshot {
    path: PathBuf,
    bytes: Vec<u8>,
}

fn io_problem(error: io::Error) -> Problem {
    if error.kind() == io::ErrorKind::NotFound {
        Problem::Missing
    } else {
        Problem::Unreadable
    }
}

fn read_snapshot(
    root: &Path,
    relative: &Path,
    cap: usize,
    budget: &mut usize,
) -> Result<Snapshot, Problem> {
    let requested = root.join(relative);
    let path = fs::canonicalize(&requested).map_err(io_problem)?;
    if !path.starts_with(root) {
        return Err(Problem::EscapesRoot);
    }
    if !fs::metadata(&path).map_err(io_problem)?.is_file() {
        return Err(Problem::NotRegular);
    }
    let file = File::open(&path).map_err(io_problem)?;
    let before = file.metadata().map_err(io_problem)?;
    if !before.is_file() {
        return Err(Problem::NotRegular);
    }
    let limit = cap.min(*budget);
    if before.len() > limit as u64 {
        return Err(Problem::SizeLimit);
    }
    let mut bytes = Vec::new();
    let mut reader = file.take((limit + 1) as u64);
    let result = reader.read_to_end(&mut bytes);
    *budget = (*budget).saturating_sub(bytes.len());
    result.map_err(io_problem)?;
    if bytes.len() > limit {
        return Err(Problem::SizeLimit);
    }
    let after = reader.get_ref().metadata().map_err(io_problem)?;
    if before.len() != bytes.len() as u64
        || before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
        || fs::canonicalize(requested).map_err(io_problem)? != path
    {
        return Err(Problem::ChangedWhileReading);
    }
    Ok(Snapshot { path, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_sha256_known_answer() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
