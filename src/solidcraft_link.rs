//! SolidCraft 連携: sends evaluated NODES geometry to SolidCraft, brings designs back, and
//! runs SolidCraft modelling commands on B-reps.
//!
//! SolidCraft is a separate program. NODES talks to its public command-line MCP server over
//! stdio and exchanges solids as STEP and meshes as 3MF, so nothing here depends on its internal
//! file format or on the version of the vendored kernel. Every command used is listed in
//! [`REQUIRED`], and [`check`] compares that list with the installed version.

mod command_node;
mod presets;
mod record;
mod session;

pub use command_node::{DEFAULT_COMMANDS, execute_script, run_commands};
pub use presets::{Preset, presets};

use crate::curve_geometry::CurveGeometry;
use crate::kernel_bridge::{self as kb, BrepValue};
use crate::model::{Curve, Mesh, Tree, Value};
use record::{Record, Solids};
use serde_json::{Value as Json, json};
use session::{REFUSED, Scratch, Session, hidden};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

/// Whether an error of the command node must not be kept with the graph.
pub(crate) fn is_passing(error: &str) -> bool {
    PASSING.iter().any(|text| error.contains(text))
}

type Stop<'a> = &'a dyn Fn() -> bool;

/// Overrides the search for `solidcraft-cli`.
pub const CLI_ENV: &str = "NODES_SOLIDCRAFT_CLI";
/// Marks failures that depend on this computer, which must not be cached with a graph.
pub const NOT_FOUND: &str = "SolidCraft が見つかりません。";
/// Failures that say nothing about the inputs: the next evaluation may succeed.
const PASSING: &[&str] = &[
    NOT_FOUND,
    session::NOT_STARTED,
    session::NO_REPLY,
    session::ENDED,
    command_node::OUT_OF_TIME,
];
const STOPPED: &str = "計算を中断しました。";
const MAX_CURVES: usize = 2_000;
const MAX_CURVE_POINTS: usize = 500;

/// The SolidCraft commands the link uses, with the parameters it sends.
pub const REQUIRED: &[(&str, &[&str])] = &[
    ("component.links", &[]),
    ("component.update_links", &["component"]),
    ("component.list", &["compact"]),
    ("component.delete", &["component"]),
    ("file.insert_step", &["path", "name", "link", "flatten"]),
    ("file.insert_mesh", &["path", "name"]),
    ("file.export_step", &["path"]),
    ("sketch.create3d", &["name"]),
    ("sketch.line3d", &["points"]),
    ("sketch.spline3d", &["points"]),
    ("sketch.finish", &[]),
    ("timeline.delete", &["feature"]),
    ("timeline.dependents", &["feature"]),
    ("model.edges", &["body"]),
    ("model.faces", &["body"]),
];

// ---------------------------------------------------------------------------------------------
// Finding SolidCraft
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installation {
    pub cli: PathBuf,
    pub version: String,
}

const fn cli_name() -> &'static str {
    if cfg!(windows) {
        "solidcraft-cli.exe"
    } else {
        "solidcraft-cli"
    }
}

/// Orders `0.9.0` before `0.10.0`, and a pre-release before its release.
fn version_key(version: &str) -> (Vec<u64>, bool) {
    let (number, suffix) = version.split_once('-').unwrap_or((version, ""));
    (
        number.split('.').map(|p| p.parse().unwrap_or(0)).collect(),
        suffix.is_empty(),
    )
}

fn candidates() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = Vec::new();
    for (variable, tail) in [
        ("LOCALAPPDATA", "Programs/SolidCraft"),
        ("LOCALAPPDATA", "SolidCraft"),
        ("ProgramFiles", "SolidCraft"),
    ] {
        if let Some(base) = std::env::var_os(variable) {
            let root = PathBuf::from(base).join(tail);
            // Portable builds sit in one folder per version.
            if let Ok(entries) = std::fs::read_dir(&root) {
                folders.extend(entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
            }
            folders.push(root);
        }
    }
    if cfg!(target_os = "macos") {
        folders.push("/Applications/SolidCraft.app/Contents/MacOS".into());
    }
    if let Some(path) = std::env::var_os("PATH") {
        folders.extend(std::env::split_paths(&path));
    }
    let mut found: Vec<PathBuf> = folders
        .into_iter()
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(cli_name()))
        .filter(|file| file.is_file())
        .collect();
    found.sort();
    found.dedup();
    found
}

fn inspect(cli: &Path, stop: Stop) -> Result<Installation, String> {
    let mut session = Session::start(cli, &["--headless"], stop)?;
    let version = session.version.clone();
    session.close();
    Ok(Installation {
        cli: cli.to_owned(),
        version,
    })
}

/// The newest installed SolidCraft, or the one named by [`CLI_ENV`].
pub fn find(stop: Stop) -> Result<Installation, String> {
    if let Some(path) = std::env::var_os(CLI_ENV) {
        return inspect(Path::new(&path), stop).map_err(|e| format!("{NOT_FOUND}{CLI_ENV}: {e}"));
    }
    candidates()
        .iter()
        .filter_map(|cli| inspect(cli, stop).ok())
        .max_by_key(|found| version_key(&found.version))
        .ok_or_else(|| {
            format!(
                "{NOT_FOUND}インストールするか、環境変数 {CLI_ENV} に solidcraft-cli の場所を指定してください。"
            )
        })
}

/// Commands or parameters the link needs that this version does not have (empty: all present).
pub fn check(installation: &Installation) -> Result<Vec<String>, String> {
    let mut missing = Vec::new();
    for (id, parameters) in REQUIRED {
        let output = hidden(&installation.cli)
            .args(["commands", "--id", id])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("SolidCraft を起動できません: {e}"))?;
        let reply: Json = match serde_json::from_slice(&output.stdout) {
            Ok(reply) if output.status.success() => reply,
            _ => {
                missing.push((*id).to_owned());
                continue;
            }
        };
        let schema = reply["input"].to_string();
        missing.extend(
            parameters
                .iter()
                .filter(|name| !schema.contains(&format!("\"{name}\"")))
                .map(|name| format!("{id}: {name}")),
        );
    }
    Ok(missing)
}

// ---------------------------------------------------------------------------------------------
// Sending
// ---------------------------------------------------------------------------------------------

/// Geometry taken from evaluated trees, in tree order.
#[derive(Clone, Default)]
pub struct Shapes {
    pub breps: Vec<Arc<BrepValue>>,
    pub meshes: Vec<Mesh>,
    pub curves: Vec<Arc<Curve>>,
    /// Values that are not sent (numbers, points, text...).
    pub skipped: usize,
}

impl Shapes {
    pub fn from_trees(trees: &[Tree]) -> Self {
        let mut shapes = Self::default();
        for value in trees.iter().flat_map(|t| t.branches.values()).flatten() {
            match value {
                Value::Brep(brep) => shapes.breps.push(brep.clone()),
                Value::Mesh(mesh) if !mesh.triangles.is_empty() => {
                    shapes.meshes.push(mesh.as_ref().clone());
                }
                Value::Curve(curve) => shapes.curves.push(curve.clone()),
                _ => shapes.skipped += 1,
            }
        }
        shapes
    }

    pub fn is_empty(&self) -> bool {
        self.breps.is_empty() && self.meshes.is_empty() && self.curves.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The design open in the running SolidCraft window.
    App,
    /// A `.sc` file, created when missing. It is written only when everything succeeded.
    File(PathBuf),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub version: String,
    pub solids: usize,
    pub meshes: usize,
    pub curves: usize,
    pub skipped: usize,
    /// True when an earlier send was updated in place.
    pub updated: bool,
    pub warnings: Vec<String>,
}

impl Report {
    pub fn message(&self) -> String {
        let mut text = format!(
            "SolidCraft {} に{}（立体 {}・メッシュ {}・曲線 {}）",
            self.version,
            if self.updated {
                "反映しました"
            } else {
                "追加しました"
            },
            self.solids,
            self.meshes,
            self.curves
        );
        if self.skipped > 0 {
            text.push_str(&format!(
                "。送れない種類の値 {} 件は除きました",
                self.skipped
            ));
        }
        text
    }
}

/// The exchange folder of a project file: `part.morph` uses `part.solidcraft/`.
pub fn link_folder(project: &Path) -> PathBuf {
    project.with_extension("solidcraft")
}

fn same_file(a: &Path, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn utf8(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| "ファイルのパスに使えない文字があります。".into())
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("ファイルの場所が正しくありません: {e}"))
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// One 3D sketch step: a polyline stays exact, a smooth curve becomes a spline through points.
fn curve_step(curve: &Curve, stop: Stop) -> Result<Option<Json>, String> {
    let is_polyline = |g: &CurveGeometry| g.as_nurbs().is_some_and(|n| n.degree() == 1);
    let straight = curve.geometry.as_ref().is_none_or(is_polyline);
    let mut points = match &curve.geometry {
        Some(g) if straight => g
            .breaks()
            .into_iter()
            .map(|t| g.point(t))
            .collect::<Result<Vec<_>, _>>()?,
        Some(g) => g.preview(64, stop)?,
        None => curve.points.clone(),
    };
    points.dedup_by(|a, b| distance(*a, *b) < 1e-6);
    if curve.closed && points.len() > 2 && distance(points[0], points[points.len() - 1]) > 1e-6 {
        points.push(points[0]);
    }
    if points.len() < 2 {
        return Ok(None);
    }
    if points.len() > MAX_CURVE_POINTS && !straight {
        let last = points.len() - 1;
        points = (0..MAX_CURVE_POINTS)
            .map(|i| points[i * last / (MAX_CURVE_POINTS - 1)])
            .collect();
    }
    let command = if straight || points.len() == 2 {
        "sketch.line3d"
    } else {
        "sketch.spline3d"
    };
    Ok(Some(
        json!({"command": command, "params": {"points": points}}),
    ))
}

/// Opens the target. `folder` is the only other place SolidCraft may read or write.
fn open_target(
    installation: &Installation,
    target: &Target,
    folder: &Path,
    create: bool,
    stop: Stop,
) -> Result<Session, String> {
    let folder = utf8(folder)?;
    match target {
        Target::App => {
            let mut session = Session::start(&installation.cli, &["--allow-path", folder], stop)?;
            if !session.connected(stop)? {
                return Err(
                    "起動中の SolidCraft につながりません。SolidCraft を開き、設定 › Assistant › Agents through MCP の「Let AI agents connect」をオンにしてください。"
                        .into(),
                );
            }
            Ok(session)
        }
        Target::File(file) => {
            let file = absolute(file)?;
            let parent = file.parent().ok_or("ファイルの場所がありません。")?;
            let mut session = Session::start(
                &installation.cli,
                &[
                    "--headless",
                    "--allow-path",
                    folder,
                    "--allow-path",
                    utf8(parent)?,
                ],
                stop,
            )?;
            if create && !file.exists() {
                session.tool("new_design", json!({}), stop)?;
            } else {
                session.tool("open", json!({"path": utf8(&file)?}), stop)?;
            }
            Ok(session)
        }
    }
}

/// How to treat a send that could disturb what the user built on the linked solids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Care {
    /// Refuse, and refuse a design that holds nothing from an earlier send: an automatic update
    /// must not land in another design the user has opened since.
    Automatic,
    /// Refuse with [`Doubt`], so the user can look first.
    Ask,
    /// The user has decided.
    Force,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendError {
    /// Nothing was changed. Sending again with [`Care::Force`] goes ahead.
    Doubt(String),
    Failed(String),
}

impl SendError {
    pub fn message(&self) -> &str {
        match self {
            Self::Doubt(message) | Self::Failed(message) => message,
        }
    }
}

impl From<String> for SendError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl From<&str> for SendError {
    fn from(message: &str) -> Self {
        Self::Failed(message.into())
    }
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

/// Puts the exchange files back unless the send finished, so they never run ahead of the design.
struct Exchange {
    previous: Vec<(PathBuf, Option<Vec<u8>>)>,
    keep: bool,
}

impl Exchange {
    fn replace(&mut self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        let previous = match std::fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{} を読めません: {e}", path.display())),
        };
        if !self.previous.iter().any(|(known, _)| known == path) {
            self.previous.push((path.to_owned(), previous));
        }
        crate::persistence::save_bytes_atomic(path, bytes)
    }

    /// Leaves `path` as it is now.
    fn leave(&mut self, path: &Path) {
        self.previous.retain(|(known, _)| known != path);
    }
}

impl Drop for Exchange {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        for (path, bytes) in &self.previous {
            let _ = match bytes {
                Some(bytes) => crate::persistence::save_bytes_atomic(path, bytes),
                None => std::fs::remove_file(path).map_err(|e| e.to_string()),
            };
        }
    }
}

/// The design file, or `None` when there is none yet.
fn read_design(file: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("設計ファイルを読めません: {e}")),
    }
}

/// Bodies and features of a component in a `component.list` reply, or `None` when it also holds
/// something no mesh import makes.
fn mesh_contents(component: &Json) -> Option<[u64; 2]> {
    let plain = component["children"].as_array()?.is_empty()
        && component["occurrences"].as_array()?.len() == 1
        && component["sketches"].as_u64()? == 0
        && component["construction"].as_u64()? == 0;
    if !plain {
        return None;
    }
    Some([
        component["bodies"].as_u64()?,
        component["features"].as_u64()?,
    ])
}

/// Sends the shapes. A later call with the same `folder` replaces what the earlier one made;
/// everything else in the design is left alone, and features built on the solids follow them.
pub fn send(
    installation: &Installation,
    shapes: &Shapes,
    name: &str,
    folder: &Path,
    target: &Target,
    care: Care,
    stop: Stop,
) -> Result<Report, SendError> {
    if shapes.is_empty() {
        return Err("SolidCraft に送れる形状（B-rep・メッシュ・曲線）がありません。".into());
    }
    if shapes.curves.len() > MAX_CURVES {
        return Err(format!("曲線が多すぎます（上限 {MAX_CURVES} 本）。").into());
    }

    // Convert everything before touching the design.
    let step_text = if shapes.breps.is_empty() {
        None
    } else {
        let bodies: Vec<&BrepValue> = shapes.breps.iter().map(Arc::as_ref).collect();
        Some(kb::step_export(&bodies, stop)?)
    };
    let mesh_bytes = if shapes.meshes.is_empty() {
        None
    } else {
        Some(crate::stl_export::encode_3mf(&shapes.meshes)?)
    };
    let mut drawing = Vec::new();
    for curve in &shapes.curves {
        drawing.extend(curve_step(curve, stop)?);
    }

    let folder = &absolute(folder)?;
    std::fs::create_dir_all(folder).map_err(|e| format!("連携フォルダーを作れません: {e}"))?;
    let step = folder.join("model.step");
    let package = folder.join("mesh.3mf");
    let mut record = Record::load(folder, name)?;
    // Declared before the session: SolidCraft has ended when this puts the files back.
    let mut exchange = Exchange {
        previous: Vec::new(),
        keep: false,
    };
    let before = match target {
        Target::App => None,
        Target::File(file) => read_design(file)?,
    };
    let mut session = open_target(installation, target, folder, true, stop)?;
    let mut report = Report {
        version: installation.version.clone(),
        solids: shapes.breps.len(),
        meshes: shapes.meshes.len(),
        curves: drawing.len(),
        skipped: shapes.skipped,
        ..Report::default()
    };
    let mut steps = Vec::new();
    let mut doubt = None;

    let links = session.command("component.links", json!({}), stop)?;
    let all = || links["links"].as_array().into_iter().flatten();
    let link = all().find(|l| {
        l["file"]
            .as_str()
            .is_some_and(|path| same_file(&step, path))
    });
    let solid_name = record.solid_name();
    let solids = step_text
        .as_ref()
        .map(|text| Solids::new(text, &shapes.breps));
    match (&solids, link) {
        (Some(solids), Some(link)) => {
            report.updated = true;
            // SolidCraft remembers which version of the file it read. Only a design that holds the
            // last one can be compared with the record; another design may hold an older one.
            doubt = if link["changed"] == json!(false) {
                record.doubt(solids)
            } else {
                Some("この設計の立体は、最後に送ったものではありません")
            };
            steps.push(json!({"command": "component.update_links",
                "params": {"component": link["component"]}}));
        }
        (Some(_), None) => {
            if all().any(|l| l["name"].as_str() == Some(solid_name.as_str())) {
                // A second copy would be easy to miss.
                return Err(format!(
                    "この設計の「{solid_name}」は、前の場所の連携ファイルを指しています。作品を移動した場合は、SolidCraft でその部品を消してから送ってください。"
                )
                .into());
            }
            steps.push(json!({"command": "file.insert_step",
                "params": {"path": utf8(&step)?, "name": solid_name, "link": true}}));
        }
        (None, Some(_)) => report
            .warnings
            .push("今回は立体が無いため、前に送った立体はそのまま残しています".into()),
        (None, None) => {}
    }

    let mesh_name = record.mesh_name();
    let find_meshes = |components: &Json| -> Vec<Json> {
        components["components"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["name"].as_str() == Some(mesh_name.as_str()))
            .cloned()
            .collect()
    };
    let components = session.command("component.list", json!({"compact": true}), stop)?;
    let old_meshes = find_meshes(&components);
    for component in &old_meshes {
        // Deleting the component would take anything the user has put in it along.
        let contents = mesh_contents(component);
        if old_meshes.len() > 1 || contents.is_none() || contents != record.mesh {
            return Err(format!(
                "「{mesh_name}」の中身が SolidCraft で変更されています。残したい物を別の部品へ移すか、部品の名前を変えてから送ってください。"
            )
            .into());
        }
        report.updated = true;
        steps.push(json!({"command": "component.delete",
            "params": {"component": component["id"]}}));
    }
    if mesh_bytes.is_some() {
        steps.push(json!({"command": "file.insert_mesh",
            "params": {"path": utf8(&package)?, "name": mesh_name}}));
    }

    let curve_name = record.curve_name();
    let mut draw = !drawing.is_empty();
    // The name belongs to this project alone, so asking also works in a design sent to earlier.
    let query = json!({"feature": curve_name});
    match session.command("timeline.dependents", query, stop) {
        Ok(dependents) => {
            let used = ["deleted_with_it", "would_fail"].iter().any(|key| {
                string_list(&dependents[*key])
                    .iter()
                    .any(|feature| *feature != curve_name)
            });
            report.updated = true;
            if used {
                draw = false;
                report.warnings.push(
                    "前に送った曲線は SolidCraft のほかの操作で使われているため、更新していません"
                        .into(),
                );
            } else {
                steps
                    .push(json!({"command": "timeline.delete", "params": {"feature": curve_name}}));
            }
        }
        // SolidCraft answered: the sketch is not in this design.
        Err(error) if error.starts_with(REFUSED) => {}
        Err(error) => return Err(error.into()),
    }
    if draw {
        steps.push(json!({"command": "sketch.create3d", "params": {"name": curve_name}}));
        steps.extend(drawing);
        steps.push(json!({"command": "sketch.finish", "params": {}}));
    } else {
        report.curves = 0;
    }

    if care == Care::Automatic && !report.updated {
        return Err("この設計には前に送った形状がありません。自動の送信を止めました。".into());
    }
    if let Some(reason) = doubt {
        let message = format!(
            "{reason}。このまま送ると、SolidCraft で後からかけたフィレットや穴が別の面や立体に移ることがあります。"
        );
        if care != Care::Force {
            return Err(SendError::Doubt(message));
        }
        report
            .warnings
            .push(format!("{message}SolidCraft で確認してください"));
    }
    if steps.is_empty() {
        return Ok(report);
    }
    if stop() {
        return Err(STOPPED.into());
    }

    let backup = folder.join("backup.sc");
    if let Some(bytes) = &before {
        crate::persistence::save_bytes_atomic(&backup, bytes)?;
    }
    let mut finished = record.clone();
    record.unfinished = true;
    if let Some(text) = &step_text {
        exchange.replace(&step, text.as_bytes())?;
    }
    if let Some(bytes) = &mesh_bytes {
        exchange.replace(&package, bytes)?;
    }
    let link_file = Record::path(folder);
    exchange.replace(&link_file, &record.bytes()?)?;
    // Whether the design may hold the new shapes even though the send failed.
    let mut applied = false;
    // One transaction: a refused step puts the design back as it was.
    let result = session
        .tool("batch", json!({"commands": steps, "rollback": true}), stop)
        .and_then(|reply| collect_problems(&reply, &mut report.warnings))
        .and_then(|()| {
            applied = *target == Target::App;
            let query = json!({"compact": true});
            let components = session.command("component.list", query, &|| false)?;
            finished.mesh = find_meshes(&components).first().and_then(mesh_contents);
            if let Target::File(file) = target {
                if stop() {
                    return Err(STOPPED.into());
                }
                if read_design(file)? != before {
                    return Err("送っている間に設計ファイルが変更されたため、保存しませんでした。もう一度送ってください。".into());
                }
                applied = true;
                // Not stopped halfway: the file would hold a send that was reported as stopped.
                session.tool("save", json!({"path": utf8(&absolute(file)?)?}), &|| false)?;
            }
            Ok(())
        });
    if let Err(mut error) = result {
        // Ends SolidCraft, so nothing writes any more.
        drop(session);
        match target {
            // The new shapes are in the open design: keep the files they came from.
            Target::App if applied => exchange.keep = true,
            // Only a refusal proves that the open design is as before.
            Target::App if !error.starts_with(REFUSED) => exchange.leave(&link_file),
            Target::File(file) if applied && read_design(file).as_ref() != Ok(&before) => {
                exchange.keep = true;
                error = format!(
                    "{error} 設計ファイルが途中まで変わった可能性があります。送る前の控え: {}",
                    backup.display()
                );
            }
            _ => {}
        }
        return Err(error.into());
    }
    exchange.keep = true;
    finished.unfinished = false;
    if let Some(solids) = solids {
        finished.set_solids(solids);
    }
    finished.save(folder)?;
    session.close();
    Ok(report)
}

/// `component.update_links` succeeds as a command even when a link could not be updated.
fn collect_problems(reply: &Json, warnings: &mut Vec<String>) -> Result<(), String> {
    match reply {
        Json::Object(map) => {
            for (key, value) in map {
                let list = value.as_array().filter(|list| !list.is_empty());
                match (key.as_str(), list) {
                    ("failed", Some(_)) => {
                        let text: String = value.to_string().chars().take(400).collect();
                        return Err(format!("SolidCraft がリンクを更新できませんでした: {text}"));
                    }
                    ("warnings", Some(_)) => warnings.extend(
                        string_list(value)
                            .into_iter()
                            .map(|text| text.chars().take(300).collect::<String>()),
                    ),
                    _ => collect_problems(value, warnings)?,
                }
            }
            Ok(())
        }
        Json::Array(list) => list
            .iter()
            .try_for_each(|value| collect_problems(value, warnings)),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------------------------
// Receiving
// ---------------------------------------------------------------------------------------------

/// Writes the solids of a design to a STEP file that the STEP 読み込み node can read.
/// Only a `.step` or `.stp` file is ever replaced.
pub fn receive(
    installation: &Installation,
    source: &Target,
    destination: &Path,
    stop: Stop,
) -> Result<(), String> {
    let destination = absolute(destination)?;
    if !destination
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"))
    {
        return Err("取り込み先は .step か .stp のファイルにしてください。".into());
    }
    let parent = destination
        .parent()
        .ok_or("保存先のフォルダーがありません。")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("連携フォルダーを作れません: {e}"))?;
    let scratch = Scratch::new()?;
    let output = scratch.path().join("design.step");
    let mut session = open_target(installation, source, scratch.path(), false, stop)?;
    session.command("file.export_step", json!({"path": utf8(&output)?}), stop)?;
    session.close();
    if stop() {
        return Err(STOPPED.into());
    }
    let bytes = std::fs::read(&output).map_err(|e| format!("STEP を読めません: {e}"))?;
    crate::persistence::save_bytes_atomic(&destination, &bytes)
}

fn string_list(value: &Json) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

#[cfg(test)]
mod tests;
