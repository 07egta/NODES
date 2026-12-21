//! Host-scoped file operations for external AI. This is not a shell sandbox.
//! The trusted launcher owns the workspace and per-invocation overwrite grant.
use super::{CliError, checked_evaluate, problem, project_summary};
use nodes::graph_api;
use nodes::import;
use nodes::kernel_bridge as kb;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use nodes::stl_export;
use serde_json::{Value as Json, json};
use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_REQUEST: u64 = 1024 * 1024;
const MAX_OUTPUT: u64 = 64 * 1024 * 1024;
const MAX_MESH_ITEMS: usize = 200_000;
const EVALUATION_TIMEOUT: Duration = Duration::from_secs(60);
static STAGE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

type Result<T> = std::result::Result<T, CliError>;

fn io_error(error: io::Error) -> CliError {
    problem("file_io", error.to_string())
}

fn invalid_path(message: &str) -> CliError {
    problem("invalid_path", message)
}

fn codec_error(message: String) -> CliError {
    problem("codec_failed", message)
}

// Portable flat names are intentional: no drive, UNC, ADS, dot segments,
// slash, Windows device alias, hidden staging path or trailing-dot alias.
fn name_ok(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 200
        || name.starts_with(['.', ' '])
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        })
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    if let Some(suffix) = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        && matches!(
            suffix,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        )
    {
        return false;
    }
    true
}

fn linked(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    let reparse_point = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let reparse_point = false;
    metadata.file_type().is_symlink() || reparse_point
}

fn regular(metadata: &Metadata) -> bool {
    if linked(metadata) || !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return false;
        }
    }
    true
}

fn directory(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path).map_err(io_error)?;
    if linked(&metadata) || !metadata.is_dir() {
        return Err(invalid_path("Workspace must be an ordinary directory."));
    }
    Ok(())
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).map_err(io_error)?;
    if !regular(&metadata) {
        return Err(invalid_path("Input must be an ordinary, non-link file."));
    }
    if metadata.len() > limit {
        return Err(problem("file_too_large", "Input exceeds the byte limit."));
    }
    let file = File::open(path).map_err(io_error)?;
    let opened = file.metadata().map_err(io_error)?;
    if !regular(&opened) {
        return Err(invalid_path("Opened input is not an ordinary file."));
    }
    if opened.len() > limit {
        return Err(problem("file_too_large", "Input exceeds the byte limit."));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() as u64 > limit {
        return Err(problem("file_too_large", "Input exceeds the byte limit."));
    }
    Ok(bytes)
}

struct Workspace {
    root: PathBuf,
    overwrite: Option<OsString>,
}

impl Workspace {
    fn from_host() -> Result<Self> {
        let root = std::env::var_os("NODES_AI_WORKSPACE")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| problem("workspace_required", "Host must select a workspace."))?;
        let path = PathBuf::from(root);
        if !path.is_absolute() {
            return Err(invalid_path("Host workspace must be an absolute path."));
        }
        directory(&path)?;
        let root = fs::canonicalize(path).map_err(io_error)?;
        directory(&root)?;
        Ok(Self {
            root,
            overwrite: std::env::var_os("NODES_AI_OVERWRITE"),
        })
    }

    fn check_root(&self) -> Result<()> {
        directory(&self.root)?;
        if fs::canonicalize(&self.root).map_err(io_error)? != self.root {
            return Err(invalid_path("Workspace identity changed."));
        }
        Ok(())
    }

    fn path(&self, name: &str) -> Result<PathBuf> {
        self.check_root()?;
        if !name_ok(name) {
            return Err(invalid_path(
                "Use one portable filename inside the workspace.",
            ));
        }
        Ok(self.root.join(name))
    }

    fn read(&self, name: &str, limit: u64) -> Result<Vec<u8>> {
        read_bounded(&self.path(name)?, limit)
    }

    fn destination(&self, name: &str) -> Result<Destination> {
        let path = self.path(name)?;
        let existing = match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                if !regular(&metadata) || metadata.permissions().readonly() {
                    return Err(invalid_path(
                        "Destination is a link, non-file or read-only.",
                    ));
                }
                if self.overwrite.as_deref() != Some(std::ffi::OsStr::new(name)) {
                    return Err(problem(
                        "overwrite_required",
                        "Existing destination requires a host grant for this exact filename.",
                    ));
                }
                Some(read_bounded(&path, MAX_OUTPUT)?)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(io_error(error)),
        };
        Ok(Destination { path, existing })
    }
}

struct Destination {
    path: PathBuf,
    existing: Option<Vec<u8>>,
}

impl Destination {
    fn publish(&self, workspace: &Workspace, stage: &Stage) -> Result<bool> {
        workspace.check_root()?;
        // The stage is on the same volume. No-clobber creation is atomic even
        // if a competing writer creates the filename after initial preflight.
        if let Some(previous) = &self.existing {
            let current = fs::symlink_metadata(&self.path).map_err(io_error)?;
            if !regular(&current)
                || current.permissions().readonly()
                || read_bounded(&self.path, MAX_OUTPUT)?.as_slice() != previous.as_slice()
            {
                return Err(problem(
                    "destination_changed",
                    "Destination changed during staging.",
                ));
            }
            // Host must serialize operations and own the directory. The check
            // and rename are not an atomic compare-and-swap against other OS
            // processes. Never unlink the old destination before this rename.
            fs::rename(&stage.file, &self.path).map_err(io_error)?;
        } else {
            fs::hard_link(&stage.file, &self.path).map_err(|error| {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    problem(
                        "destination_changed",
                        "Destination appeared during staging.",
                    )
                } else {
                    io_error(error)
                }
            })?;
        }
        #[cfg(unix)]
        if let Ok(directory) = File::open(&workspace.root) {
            let _ = directory.sync_all();
        }
        Ok(self.existing.is_some())
    }
}

struct Stage {
    directory: PathBuf,
    file: PathBuf,
}

impl Stage {
    fn new(workspace: &Workspace, name: &str) -> Result<Self> {
        workspace.check_root()?;
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = fs::DirBuilder::new();
            builder.mode(0o700);
            builder
        };
        #[cfg(not(unix))]
        let builder = fs::DirBuilder::new();
        for _ in 0..32 {
            let sequence = STAGE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let directory = workspace.root.join(format!(
                ".nodes-ai-{}-{time}-{sequence}",
                std::process::id()
            ));
            match builder.create(&directory) {
                Ok(()) => {
                    return Ok(Self {
                        file: directory.join(name),
                        directory,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(io_error(error)),
            }
        }
        Err(problem("file_io", "Unable to reserve a staging directory."))
    }

    fn size(&self) -> Result<u64> {
        let metadata = fs::symlink_metadata(&self.file).map_err(io_error)?;
        if !regular(&metadata) || metadata.len() == 0 || metadata.len() > MAX_OUTPUT {
            return Err(problem(
                "output_size",
                "Staged output is invalid or exceeds the byte limit.",
            ));
        }
        Ok(metadata.len())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // Best effort only; do not recursively delete a directory.
        let _ = fs::remove_file(&self.file);
        let _ = fs::remove_dir(&self.directory);
    }
}

fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn require_extension(name: &str, expected: &str) -> Result<()> {
    if !name_ok(name) {
        return Err(invalid_path(
            "Use one portable filename inside the workspace.",
        ));
    }
    if extension(name) != expected {
        return Err(problem(
            "unsupported_format",
            format!("Expected .{expected}."),
        ));
    }
    Ok(())
}

fn load(workspace: &Workspace, name: &str) -> Result<Project> {
    require_extension(name, "morph")?;
    let bytes = workspace.read(name, persistence::MAX_PROJECT_BYTES as u64)?;
    let project = persistence::decode_project(&bytes).map_err(codec_error)?;
    graph_api::validate_safe(&project.graph).map_err(codec_error)?;
    Ok(project)
}

fn request(workspace: &Workspace, name: &str) -> Result<graph_api::Request> {
    require_extension(name, "json")?;
    let bytes = workspace.read(name, MAX_REQUEST)?;
    graph_api::parse_request(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
        .map_err(codec_error)
}

fn write_project(path: &Path, project: &Project) -> Result<()> {
    graph_api::validate_safe(&project.graph).map_err(codec_error)?;
    persistence::save(path, project).map_err(codec_error)?;
    let reloaded = persistence::load(path).map_err(codec_error)?;
    graph_api::validate_safe(&reloaded.graph).map_err(codec_error)?;
    if reloaded != *project || !persistence::same_parameter_bits(&reloaded.graph, &project.graph) {
        return Err(problem(
            "round_trip_failed",
            "Staged project failed native round-trip.",
        ));
    }
    Ok(())
}

fn project_target(workspace: &Workspace, name: &str) -> Result<Destination> {
    require_extension(name, "morph")?;
    workspace.destination(name)
}

fn save_project(
    workspace: &Workspace,
    destination: &str,
    target: &Destination,
    project: &Project,
    details: Json,
) -> Result<Json> {
    let stage = Stage::new(workspace, destination)?;
    write_project(&stage.file, project)?;
    let bytes = stage.size()?;
    let replaced = target.publish(workspace, &stage)?;
    Ok(json!({
        "file": destination,
        "format": "morph",
        "bytes": bytes,
        "replaced": replaced,
        "reload_verified": true,
        "project": project_summary(project),
        "details": details
    }))
}

fn import_project(workspace: &Workspace, source: &str) -> Result<(Project, Json)> {
    let format = extension(source);
    let bytes = workspace.read(source, import::MAX_IMPORT_BYTES)?;
    let mut geometry = Vec::new();
    let representation = match format.as_str() {
        "stl" | "obj" | "3mf" => {
            let mesh = match format.as_str() {
                "stl" => import::parse_stl(&bytes, &|| false),
                "obj" => import::parse_obj(&bytes, &|| false),
                "3mf" => import::parse_3mf(&bytes, &|| false),
                _ => unreachable!(),
            }
            .map_err(codec_error)?;
            if mesh.vertices.is_empty() || mesh.triangles.is_empty() {
                return Err(problem("empty_geometry", "Import contains no triangles."));
            }
            geometry.push(Value::Mesh(Arc::new(mesh)));
            "mesh"
        }
        "step" | "stp" | "iges" | "igs" => {
            let text = std::str::from_utf8(&bytes)
                .map_err(|error| problem("codec_failed", error.to_string()))?;
            let bodies = if matches!(format.as_str(), "step" | "stp") {
                kb::step_import(text, &|| false)
            } else {
                kb::iges_import(text, &|| false)
            }
            .map_err(codec_error)?;
            for body in bodies {
                if body.body().is_mesh() {
                    return Err(problem(
                        "unsupported_geometry",
                        "Native B-rep import required.",
                    ));
                }
                geometry.push(Value::Brep(Arc::new(body)));
            }
            "native_brep"
        }
        _ => {
            return Err(problem(
                "unsupported_format",
                "Unsupported CAD import extension.",
            ));
        }
    };
    if geometry.is_empty() {
        return Err(problem(
            "empty_geometry",
            "Import contains no supported geometry.",
        ));
    }
    let count = geometry.len();
    let mut graph = Graph::default();
    // Fixed Output nodes contain data, not paths or executable Import nodes.
    // The original file is not needed for subsequent native load/evaluation.
    for (index, value) in geometry.into_iter().enumerate() {
        let id = graph
            .add(NodeKind::Output, [0.0, index as f32 * 90.0])
            .map_err(codec_error)?;
        graph
            .bake_node(id, &Tree::single(value))
            .map_err(codec_error)?;
    }
    let project = Project::new(source, graph);
    checked_evaluate(&project, Some(EVALUATION_TIMEOUT))?;
    Ok((
        project,
        json!({
            "source": source,
            "source_format": format,
            "representation": representation,
            "geometry_count": count,
            "units": "millimeters",
            "unitless_stl_obj_assumed_mm": matches!(format.as_str(), "stl" | "obj"),
            "metadata_preserved": false,
            "geometry_only": true,
            "independent_of_source_file": true,
            "limitations": "Existing codecs may weld mesh vertices or drop unsupported metadata; no assembly, material, source-entity or exact equivalence guarantee."
        }),
    ))
}

fn output_trees(project: &Project) -> Result<Vec<Tree>> {
    let mut evaluated = checked_evaluate(project, Some(EVALUATION_TIMEOUT))?;
    let mut trees = Vec::new();
    for node in project
        .graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Output)
    {
        if node.off {
            return Err(problem(
                "disabled_output",
                "An explicit Output is disabled.",
            ));
        }
        let tree = evaluated
            .outputs
            .remove(&node.id)
            .ok_or_else(|| problem("missing_output", "An Output was not evaluated."))?
            .map_err(codec_error)?;
        if tree.item_count() == 0 {
            return Err(problem("empty_output", "An explicit Output is empty."));
        }
        trees.push(tree);
    }
    if trees.is_empty() {
        return Err(problem(
            "output_required",
            "An explicit Output node is required.",
        ));
    }
    Ok(trees)
}

fn encode_cad(path: &Path, format: &str, trees: &[Tree]) -> Result<Json> {
    let values = || trees.iter().flat_map(|t| t.branches.values()).flatten();
    if matches!(format, "step" | "stp" | "iges" | "igs") {
        let bodies = values()
            .map(|value| match value {
                Value::Brep(body) if !body.body().is_mesh() => Ok(body.as_ref()),
                _ => Err(problem(
                    "unsupported_geometry",
                    "Native B-rep Output required.",
                )),
            })
            .collect::<Result<Vec<_>>>()?;
        let text = if matches!(format, "step" | "stp") {
            kb::step_export(&bodies, &|| false)
        } else {
            kb::iges_export(&bodies, &|| false)
        }
        .map_err(codec_error)?;
        if text.len() as u64 > MAX_OUTPUT {
            return Err(problem("output_size", "CAD output exceeds the byte limit."));
        }
        persistence::save_bytes_atomic(path, text.as_bytes()).map_err(codec_error)?;
        return Ok(json!({"representation": "native_brep", "body_count": bodies.len()}));
    }
    // No silent B-rep preview conversion or skipped values.
    let mut vertices = 0usize;
    let mut triangles = 0usize;
    for value in values() {
        let Value::Mesh(mesh) = value else {
            return Err(problem(
                "unsupported_geometry",
                "Explicit Mesh Output required.",
            ));
        };
        if mesh.vertices.is_empty() || mesh.triangles.is_empty() {
            return Err(problem(
                "empty_geometry",
                "Mesh Output contains an empty mesh.",
            ));
        }
        vertices = vertices.saturating_add(mesh.vertices.len());
        triangles = triangles.saturating_add(mesh.triangles.len());
        if vertices > MAX_MESH_ITEMS || triangles > MAX_MESH_ITEMS {
            return Err(problem(
                "output_size",
                "Mesh export exceeds the geometry budget.",
            ));
        }
    }
    match format {
        "stl" => {
            persistence::export_stl(path, trees).map_err(codec_error)?;
        }
        "obj" => {
            persistence::export_obj(path, trees).map_err(codec_error)?;
        }
        "3mf" => {
            let (meshes, skipped) = stl_export::gather_meshes(trees).map_err(codec_error)?;
            if skipped != 0 {
                return Err(problem(
                    "unsupported_geometry",
                    "Export would skip geometry.",
                ));
            }
            let bytes = stl_export::encode_3mf(&meshes).map_err(codec_error)?;
            if bytes.len() as u64 > MAX_OUTPUT {
                return Err(problem("output_size", "3MF output exceeds the byte limit."));
            }
            persistence::save_bytes_atomic(path, &bytes).map_err(codec_error)?;
        }
        _ => {
            return Err(problem(
                "unsupported_format",
                "Unsupported CAD export extension.",
            ));
        }
    }
    Ok(json!({
        "representation": if format == "stl" { "mesh_f32" } else { "mesh" },
        "vertices": vertices,
        "triangles": triangles,
        "experimental_3mf": format == "3mf"
    }))
}

fn export(workspace: &Workspace, source: &str, destination: &str) -> Result<Json> {
    if !name_ok(destination) {
        return Err(invalid_path(
            "Use one portable filename inside the workspace.",
        ));
    }
    let format = extension(destination);
    if !matches!(
        format.as_str(),
        "stl" | "obj" | "3mf" | "step" | "stp" | "iges" | "igs"
    ) {
        return Err(problem(
            "unsupported_format",
            "Unsupported CAD export extension.",
        ));
    }
    let target = workspace.destination(destination)?;
    let project = load(workspace, source)?;
    let trees = output_trees(&project)?;
    let stage = Stage::new(workspace, destination)?;
    let details = encode_cad(&stage.file, &format, &trees)?;
    let bytes = stage.size()?;
    let replaced = target.publish(workspace, &stage)?;
    Ok(json!({
        "source": source,
        "file": destination,
        "format": format,
        "bytes": bytes,
        "replaced": replaced,
        "units": "millimeters",
        "unitless_stl_obj_assumed_mm": matches!(format.as_str(), "stl" | "obj"),
        "printability_verified": false,
        "interoperability_verified": false,
        "details": details
    }))
}

pub(super) fn run(arguments: &[OsString]) -> Result<Json> {
    let args = arguments
        .iter()
        .map(|arg| {
            arg.to_str()
                .ok_or_else(|| invalid_path("Arguments must be valid Unicode."))
        })
        .collect::<Result<Vec<_>>>()?;
    let workspace = Workspace::from_host()?;
    match args.as_slice() {
        ["load", source] => {
            let project = load(&workspace, source)?;
            Ok(json!({
                "file": source,
                "project": project_summary(&project),
                "evaluation_performed": false,
                "format": "morph"
            }))
        }
        ["create", edits, destination] => {
            let target = project_target(&workspace, destination)?;
            let project = graph_api::build(&request(&workspace, edits)?).map_err(codec_error)?;
            checked_evaluate(&project, Some(EVALUATION_TIMEOUT))?;
            save_project(
                &workspace,
                destination,
                &target,
                &project,
                json!({"operation": "create"}),
            )
        }
        ["save", source, destination] => {
            let target = project_target(&workspace, destination)?;
            let project = load(&workspace, source)?;
            save_project(
                &workspace,
                destination,
                &target,
                &project,
                json!({"operation": "save_copy"}),
            )
        }
        ["apply", source, edits, destination] => {
            let target = project_target(&workspace, destination)?;
            let mut project = load(&workspace, source)?;
            let aliases = graph_api::apply(&mut project.graph, &request(&workspace, edits)?)
                .map_err(codec_error)?;
            checked_evaluate(&project, Some(EVALUATION_TIMEOUT))?;
            save_project(
                &workspace,
                destination,
                &target,
                &project,
                json!({"operation": "apply", "node_ids": aliases}),
            )
        }
        ["import", source, destination] => {
            let target = project_target(&workspace, destination)?;
            let (project, details) = import_project(&workspace, source)?;
            save_project(&workspace, destination, &target, &project, details)
        }
        ["export", source, destination] => export(&workspace, source, destination),
        _ => Err(problem(
            "usage",
            "Use nodes-cli files load|create|save|apply|import|export.",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{Destination, STAGE_SEQUENCE, Stage, Workspace, name_ok};
    use std::ffi::OsString;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestRoot(PathBuf);

    impl TestRoot {
        fn new() -> Self {
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let sequence = STAGE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-files-unit-{}-{time}-{sequence}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(fs::canonicalize(path).unwrap())
        }

        fn workspace(&self, overwrite: Option<&str>) -> Workspace {
            Workspace {
                root: self.0.clone(),
                overwrite: overwrite.map(OsString::from),
            }
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn staged(root: &TestRoot, grant: Option<&str>) -> (Workspace, Destination, Stage) {
        let workspace = root.workspace(grant);
        let destination = workspace.destination("target.morph").unwrap();
        let stage = Stage::new(&workspace, "target.morph").unwrap();
        fs::write(&stage.file, b"new content").unwrap();
        (workspace, destination, stage)
    }

    #[test]
    fn no_clobber_when_destination_appears_after_preflight() {
        let root = TestRoot::new();
        let (workspace, destination, stage) = staged(&root, None);
        fs::write(&destination.path, b"concurrent creation").unwrap();
        let error = destination.publish(&workspace, &stage).unwrap_err();
        assert_eq!(error.code, "destination_changed");
        assert_eq!(fs::read(&destination.path).unwrap(), b"concurrent creation");
    }

    #[test]
    fn confirmed_replacement_rejects_changed_previous_bytes() {
        let root = TestRoot::new();
        let path = root.0.join("target.morph");
        fs::write(&path, b"old").unwrap();
        let (workspace, destination, stage) = staged(&root, Some("target.morph"));
        fs::write(&path, b"newer user data").unwrap();
        let error = destination.publish(&workspace, &stage).unwrap_err();
        assert_eq!(error.code, "destination_changed");
        assert_eq!(fs::read(&path).unwrap(), b"newer user data");
    }

    #[test]
    fn failed_publish_keeps_previous_file_without_unlinking() {
        let root = TestRoot::new();
        let path = root.0.join("target.morph");
        fs::write(&path, b"old").unwrap();
        let (workspace, destination, stage) = staged(&root, Some("target.morph"));
        fs::remove_file(&stage.file).unwrap();
        let error = destination.publish(&workspace, &stage).unwrap_err();
        assert_eq!(error.code, "file_io");
        assert_eq!(fs::read(&path).unwrap(), b"old");
    }

    #[test]
    fn flat_portable_names() {
        for name in ["作品.morph", "box.step", "a b.obj", "COM10.stl"] {
            assert!(name_ok(name), "{name}");
        }
        for name in [
            "",
            ".",
            "..",
            ".hidden",
            "../outside.morph",
            "x/y.morph",
            r"x\y.morph",
            r"C:\work\file.morph",
            r"\\server\share",
            "a:stream",
            "x. ",
            "x.",
            "CON.txt",
            "nul .stl",
            "LPT².obj",
            "COM1",
            "CONOUT$.txt",
            "a\u{0000}b",
            "a*b",
        ] {
            assert!(!name_ok(name), "{name}");
        }
    }
}
