//! Rhino `.3dm` export through cadmpeg.
//!
//! Standalone triangle meshes and independently supported planar B-rep bodies are written to
//! one archive. A B-rep with a curved face or edge, or with more than one shell, is refused
//! with a Japanese warning; its display mesh is never written in its place. Every supported
//! single-shell planar body is kept, so several bodies can share the archive while each keeps
//! its own exact topology. Bodies are written in source order; the Rhino codec finalizes decoded
//! arenas in identity order, so reimporting lists them in archive-identity order rather than the
//! source sequence, while every supported body remains distinct and round-trips with its topology.
//!
//! Archives are written as `rhino:archive-70` (Rhino 7 compatible) in millimetres. Tessellation
//! and B-rep identities are deterministic and contain no timestamps, so exporting the same
//! values twice produces identical bytes. When B-reps are requested, aggregate input, entity,
//! repeated-scan and finished-byte budgets apply; mesh-only exports keep their previous contract.

mod brep;
mod selection;

use crate::engine::{cross, length, sub};
pub use selection::SceneSelection;

use crate::import::MAX_IMPORT_BYTES;
use crate::kernel_bridge::BrepValue;
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh, Tree, Value};
use crate::persistence;
use cadmpeg_codec_rhino::RhinoCodec;
use cadmpeg_ir::codec::write::target::TargetRequest;
use cadmpeg_ir::codec::write::{EncodeInput, Encoder};
use cadmpeg_ir::document::CadIr;
use cadmpeg_ir::math::Point3;
use cadmpeg_ir::report::Severity;
use cadmpeg_ir::tessellation::{Tessellation, TessellationId, TessellationMesh};
use cadmpeg_ir::units::Tolerances;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

/// The Rhino importer's entity ceiling (`src/import/rhino.rs`). The import-side
/// refactor is owned by #800, so this export-side copy is deliberate.
const MAX_IMPORT_ENTITIES: u64 = 1_000_000;

/// One export accepts at most this many attempted B-rep values when B-reps are
/// requested. Attempted values count even when they are empty or unsupported,
/// so a huge list cannot flood warnings before the input cap refuses it.
///
/// The Rhino codec walks the whole model arena set once per body when it scopes
/// each Brep. This body ceiling, together with [`MAX_SCENE_SCAN_WORK`], keeps
/// that repeated scan bounded without rejecting ordinary mixed scenes.
const MAX_SCENE_BREPS: usize = 1_024;

/// Upper bound on `breps_written * model.entity_count()` for one export.
///
/// The codec's per-body scans are linear in the whole model, so this is the
/// dominant repeated-scan cost. Eight million entity visits is a small fraction
/// of a second of bounded work and still permits a 1,000,000-entity scene with
/// up to eight bodies.
const MAX_SCENE_SCAN_WORK: u64 = 8_000_000;

/// One B-rep-requesting export accepts at most this many attempted mesh values.
/// Mesh-only exports keep their previous contract.
const MAX_SCENE_MESHES: usize = 4_096;

/// Upper bound on the sum of mesh vertices and triangles, in one B-rep-requesting
/// archive. Mesh-only exports keep their previous contract.
///
/// Each component costs at most 24 archive bytes (an f64 vertex; an index is
/// smaller), so this also keeps a B-rep-requesting archive well below the 64 MiB
/// reimport ceiling before the exact encoded-size check runs.
const MAX_SCENE_MESH_COMPONENTS: u64 = 2_000_000;

/// Match the standalone 3DM reader's coordinate and face-area admission limits.
/// Keep these local to 3DM rather than changing the shared import policy.
const MAX_COORDINATE: f64 = 1.0e9;
const MIN_CROSS: f64 = 1.0e-12;
const TARGET: &str = "rhino:archive-70";
const NO_MESHES: &str =
    "3DM: 書き出せるメッシュがありません。B-rep の 3DM 書き出しは平面 B-rep のみ対応です。";
const NO_GEOMETRY: &str = "3DM: 書き出せるメッシュまたは平面 B-rep がありません。曲面・NURBS の B-rep と複数シェルの B-rep は未対応です。";

/// What one 3DM write put into the archive and what it skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Export3dmSummary {
    pub meshes_written: usize,
    pub meshes_skipped: usize,
    pub breps_written: usize,
    pub breps_skipped: usize,
    pub warnings: Vec<String>,
}

impl Export3dmSummary {
    /// Items actually written (meshes plus B-rep bodies).
    pub fn total_written(&self) -> usize {
        self.meshes_written + self.breps_written
    }
}

/// Aggregate limits for one scene export, kept separate so boundary tests can
/// inject small values without constructing enormous fixtures.
#[derive(Clone, Copy, Debug)]
struct SceneBudget {
    max_breps: usize,
    max_entities: u64,
    max_scan_work: u64,
    max_meshes: usize,
    max_mesh_components: u64,
    max_bytes: u64,
}

impl Default for SceneBudget {
    fn default() -> Self {
        Self {
            max_breps: MAX_SCENE_BREPS,
            max_entities: MAX_IMPORT_ENTITIES,
            max_scan_work: MAX_SCENE_SCAN_WORK,
            max_meshes: MAX_SCENE_MESHES,
            max_mesh_components: MAX_SCENE_MESH_COMPONENTS,
            max_bytes: MAX_IMPORT_BYTES,
        }
    }
}

fn budget_error(error: String, warnings: &[String]) -> String {
    let mut error = error;
    if !warnings.is_empty() {
        error.push(' ');
        error.push_str(&warnings.join(" "));
    }
    error
}

/// Cheap input caps before any mesh or B-rep conversion. These run only when
/// the scene requests at least one B-rep, so the public mesh-only paths keep
/// their previous contract.
fn input_mesh_components(meshes: &[Mesh]) -> u64 {
    meshes.iter().fold(0_u64, |total, mesh| {
        total
            .saturating_add(u64::try_from(mesh.vertices.len()).unwrap_or(u64::MAX))
            .saturating_add(u64::try_from(mesh.triangles.len()).unwrap_or(u64::MAX))
    })
}

fn check_attempted_scene(
    meshes: &[Mesh],
    breps: &[Arc<BrepValue>],
    budget: SceneBudget,
) -> Result<(), String> {
    if breps.len() > budget.max_breps {
        return Err(format!(
            "3DM: B-rep の入力が多すぎます（{} 体、上限 {} 体）。B-rep を減らしてください。",
            breps.len(),
            budget.max_breps
        ));
    }
    if meshes.len() > budget.max_meshes {
        return Err(format!(
            "3DM: メッシュの入力が多すぎます（{} 件、上限 {} 件）。メッシュを減らしてください。",
            meshes.len(),
            budget.max_meshes
        ));
    }
    let components = input_mesh_components(meshes);
    if components > budget.max_mesh_components {
        return Err(format!(
            "3DM: メッシュの頂点と三角形が多すぎます（{components} 個、上限 {} 個）。メッシュを軽くしてください。",
            budget.max_mesh_components
        ));
    }
    let mesh_bytes = components.saturating_mul(24);
    if mesh_bytes > budget.max_bytes {
        return Err(format!(
            "3DM: メッシュのデータが大きすぎます（推定 {mesh_bytes} バイト、上限 {} バイト）。保存しません。",
            budget.max_bytes
        ));
    }
    Ok(())
}

/// Refuses one converted B-rep before it is merged when adding it would exceed
/// the IR entity or repeated-codec-scan budget. The caller keeps a running
/// entity total, so this never rescans the whole accumulator.
fn check_incremental_body(
    local: &CadIr,
    written_breps: usize,
    current_entities: u64,
    budget: SceneBudget,
    warnings: &[String],
) -> Result<u64, String> {
    let local_entities = u64::try_from(local.model.entity_count()).unwrap_or(u64::MAX);
    let next_entities = current_entities.saturating_add(local_entities);
    if next_entities > budget.max_entities {
        return Err(budget_error(
            format!(
                "3DM: 書き出す形状が多すぎます（次の B-rep を含めると {next_entities} 要素、上限 {} 要素）。B-rep か形状を減らしてください。",
                budget.max_entities
            ),
            warnings,
        ));
    }
    let next_breps = written_breps.saturating_add(1);
    let work = u64::try_from(next_breps)
        .unwrap_or(u64::MAX)
        .saturating_mul(next_entities);
    if work > budget.max_scan_work {
        return Err(budget_error(
            format!(
                "3DM: B-rep の数と形状が多すぎます（次の B-rep を含めると B-rep {next_breps} 体 × {next_entities} 要素 = {work}、上限 {}）。B-rep か形状を減らしてください。",
                budget.max_scan_work
            ),
            warnings,
        ));
    }
    Ok(next_entities)
}

fn check_encoded_size(
    bytes: usize,
    warnings: &[String],
    budget: SceneBudget,
) -> Result<(), String> {
    let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
    if bytes > budget.max_bytes {
        return Err(budget_error(
            format!(
                "3DM: 書き出したファイルが大きすぎます（{bytes} バイト、上限 {} バイト）。保存しません。",
                budget.max_bytes
            ),
            warnings,
        ));
    }
    Ok(())
}

/// Collects only `Value::Mesh` items from every branch of `trees`.
///
/// B-rep values are deliberately ignored here; [`breps_from_trees`] collects those separately.
pub fn meshes_from_trees(trees: &[Tree]) -> Vec<Mesh> {
    trees
        .iter()
        .flat_map(|tree| tree.branches.values())
        .flatten()
        .filter_map(|value| match value {
            Value::Mesh(mesh) => Some(mesh.as_ref().clone()),
            _ => None,
        })
        .collect()
}

/// Collects exact `Value::Brep` items from every branch of `trees`, in tree order.
///
/// The values keep their exact topology; their preview meshes are never used by the export.
pub fn breps_from_trees(trees: &[Tree]) -> Vec<Arc<BrepValue>> {
    trees
        .iter()
        .flat_map(|tree| tree.branches.values())
        .flatten()
        .filter_map(|value| match value {
            Value::Brep(brep) => Some(brep.clone()),
            _ => None,
        })
        .collect()
}

/// Encodes `meshes` as a Rhino 7 (archive 70) `.3dm` byte stream.
///
/// Empty meshes are skipped and reported as Japanese warnings. If no mesh remains, or any mesh
/// contains non-finite coordinates or out-of-range triangle indices, this returns a Japanese
/// error.
pub fn encode_meshes(meshes: &[Mesh]) -> Result<(Vec<u8>, Vec<String>), String> {
    if meshes.is_empty() {
        return Err(NO_MESHES.into());
    }
    let (bytes, summary) = encode_scene(meshes, &[])?;
    Ok((bytes, summary.warnings))
}

/// Encodes meshes and planar B-rep bodies as one Rhino 7 (archive 70) byte stream.
///
/// All non-empty valid meshes are written. Every supported planar B-rep body (a single planar
/// shell) is written in source order; other B-rep values, including curved/NURBS bodies and
/// bodies with several shells, are skipped and reported in [`Export3dmSummary::warnings`].
/// A B-rep is never replaced with its preview mesh.
///
/// Before encoding, when at least one B-rep is requested, the attempted input
/// lengths and mesh component counts are checked before conversion, and each
/// converted B-rep is admitted only if the running IR entity and codec-scan
/// totals stay within budget. The finished byte stream is then checked against
/// the importer's 64 MiB file ceiling before `write_scene` can publish it. A
/// scene that exceeds any limit is refused with a Japanese error and no partial
/// file is produced; supported bodies are never silently omitted. Mesh-only
/// exports keep their previous contract.
pub fn encode_scene(
    meshes: &[Mesh],
    breps: &[Arc<BrepValue>],
) -> Result<(Vec<u8>, Export3dmSummary), String> {
    encode_scene_with_budget(meshes, breps, SceneBudget::default())
}

fn encode_scene_with_budget(
    meshes: &[Mesh],
    breps: &[Arc<BrepValue>],
    budget: SceneBudget,
) -> Result<(Vec<u8>, Export3dmSummary), String> {
    let requests_breps = !breps.is_empty();
    if requests_breps {
        check_attempted_scene(meshes, breps, budget)?;
    }
    let mut ir = new_ir()?;
    let mut summary = Export3dmSummary::default();
    append_meshes(&mut ir, meshes, &mut summary)?;
    let mut model_entities = u64::try_from(ir.model.entity_count()).unwrap_or(u64::MAX);
    for (index, brep) in breps.iter().enumerate() {
        match brep::planar_brep(brep, index) {
            Ok(local) => {
                if requests_breps {
                    model_entities = check_incremental_body(
                        &local,
                        summary.breps_written,
                        model_entities,
                        budget,
                        &summary.warnings,
                    )?;
                }
                merge(&mut ir, local);
                summary.breps_written += 1;
            }
            Err(reason) => {
                summary.breps_skipped += 1;
                summary.warnings.push(format!(
                    "3DM: B-rep {} は{reason}。メッシュには変換しません。",
                    index + 1
                ));
            }
        }
    }
    if summary.total_written() == 0 {
        let mut error = if breps.is_empty() {
            NO_MESHES.to_string()
        } else {
            NO_GEOMETRY.to_string()
        };
        if !summary.warnings.is_empty() {
            error.push(' ');
            error.push_str(&summary.warnings.join(" "));
        }
        return Err(error);
    }
    let bytes = finish(ir, &mut summary.warnings)?;
    if requests_breps {
        check_encoded_size(bytes.len(), &summary.warnings, budget)?;
    }
    Ok((bytes, summary))
}

/// Writes `meshes` to `path` atomically and returns the file size in bytes.
///
/// Encoding happens before staging, so a rejected mesh leaves no partial file.
/// This size-only API refuses an export with warnings rather than discarding them.
/// Use `write_scene` to explicitly inspect partial-export warnings.
/// `persistence::atomic_write` stages, flushes, syncs, and renames the result.
pub fn write_meshes(path: &Path, meshes: &[Mesh]) -> Result<u64, String> {
    let (bytes, warnings) = encode_meshes(meshes)?;
    if !warnings.is_empty() {
        return Err(format!(
            "3DM: 書き出しを中止しました。{}",
            warnings.join(" ")
        ));
    }
    persistence::atomic_write(path, |file| file.write_all(&bytes))?;
    u64::try_from(bytes.len()).map_err(|_| "3DM: ファイルの大きさを表せませんでした。".to_string())
}

/// Writes meshes and planar B-rep bodies to `path` atomically.
///
/// Returns the file size in bytes and what was written or skipped. Encoding and, when B-reps
/// are requested, all aggregate budget checks happen before staging, so a rejected scene leaves
/// no partial file.
pub fn write_scene(
    path: &Path,
    meshes: &[Mesh],
    breps: &[Arc<BrepValue>],
) -> Result<(u64, Export3dmSummary), String> {
    write_scene_with_budget(path, meshes, breps, SceneBudget::default())
}

fn write_scene_with_budget(
    path: &Path,
    meshes: &[Mesh],
    breps: &[Arc<BrepValue>],
    budget: SceneBudget,
) -> Result<(u64, Export3dmSummary), String> {
    let (bytes, summary) = encode_scene_with_budget(meshes, breps, budget)?;
    persistence::atomic_write(path, |file| file.write_all(&bytes))?;
    let size = u64::try_from(bytes.len())
        .map_err(|_| "3DM: ファイルの大きさを表せませんでした。".to_string())?;
    Ok((size, summary))
}

fn new_ir() -> Result<CadIr, String> {
    let mut ir = CadIr::empty();
    ir.tolerances = Tolerances::new(0.001, 1.0_f64.to_radians())
        .map_err(|error| format!("3DM: 許容差を設定できませんでした（{error}）。"))?;
    Ok(ir)
}

fn append_meshes(
    ir: &mut CadIr,
    meshes: &[Mesh],
    summary: &mut Export3dmSummary,
) -> Result<(), String> {
    check_mesh_import_counts(meshes)?;
    let mut export_index = 0usize;
    for (source_index, mesh) in meshes.iter().enumerate() {
        if mesh.triangles.is_empty() {
            summary.meshes_skipped += 1;
            summary.warnings.push(format!(
                "3DM: メッシュ {} は三角形がないため省略しました。",
                source_index + 1
            ));
            continue;
        }
        if mesh.vertices.is_empty() {
            return Err(invalid_indices(source_index));
        }
        if mesh
            .vertices
            .iter()
            .any(|point| point.iter().any(|value| !value.is_finite()))
        {
            return Err(format!(
                "3DM: メッシュ {} の座標に有限でない値があります。",
                source_index + 1
            ));
        }
        if mesh
            .vertices
            .iter()
            .any(|point| point.iter().any(|value| value.abs() > MAX_COORDINATE))
        {
            return Err(format!(
                "3DM: メッシュ {} の座標が読み込み上限（±{MAX_COORDINATE} mm）を超えています。",
                source_index + 1
            ));
        }
        for (face_index, triangle) in mesh.triangles.iter().enumerate() {
            let [Some(a), Some(b), Some(c)] =
                triangle.map(|index| mesh.vertices.get(index as usize))
            else {
                return Err(invalid_indices(source_index));
            };
            if length(cross(sub(*b, *a), sub(*c, *a))) < MIN_CROSS {
                return Err(format!(
                    "3DM: メッシュ {} の三角形 {} は面積がゼロまたは許容値未満です。",
                    source_index + 1,
                    face_index + 1
                ));
            }
        }
        let vertices = mesh
            .vertices
            .iter()
            .map(|point| Point3::new(point[0], point[1], point[2]))
            .collect();
        let lanes = TessellationMesh::from_list_lanes(vertices, mesh.triangles.clone(), None)
            .map_err(|error| format!("3DM: メッシュを変換できませんでした（{error}）。"))?;
        let id = TessellationId::mint(format!("nodes:export:tessellation#{export_index}"))
            .map_err(|error| format!("3DM: メッシュの識別子を作れませんでした（{error}）。"))?;
        let tessellation = Tessellation::new(id, lanes, Vec::new())
            .map_err(|error| format!("3DM: メッシュを検証できませんでした（{error}）。"))?;
        ir.model.tessellations.push(tessellation);
        export_index += 1;
        summary.meshes_written += 1;
    }
    Ok(())
}

/// The reader concatenates standalone meshes into one Mesh. Check its aggregate limits
/// before allocating codec geometry; a per-object native Rhino limit is insufficient.
fn check_mesh_import_counts(meshes: &[Mesh]) -> Result<(), String> {
    let mut vertices = 0usize;
    let mut triangles = 0usize;
    for mesh in meshes.iter().filter(|mesh| !mesh.triangles.is_empty()) {
        vertices = vertices.saturating_add(mesh.vertices.len());
        triangles = triangles.saturating_add(mesh.triangles.len());
        if vertices > MAX_VERTICES || triangles > MAX_TRIANGLES {
            return Err(format!(
                "3DM: メッシュの合計が読み込み上限（頂点 {MAX_VERTICES}、三角形 {MAX_TRIANGLES}）を超えています。形状を分けて保存してください。"
            ));
        }
    }
    Ok(())
}

fn merge(ir: &mut CadIr, mut local: CadIr) {
    ir.model.bodies.append(&mut local.model.bodies);
    ir.model.regions.append(&mut local.model.regions);
    ir.model.shells.append(&mut local.model.shells);
    ir.model.faces.append(&mut local.model.faces);
    ir.model.loops.append(&mut local.model.loops);
    ir.model.coedges.append(&mut local.model.coedges);
    ir.model.edges.append(&mut local.model.edges);
    ir.model.vertices.append(&mut local.model.vertices);
    ir.model.points.append(&mut local.model.points);
    ir.model.surfaces.append(&mut local.model.surfaces);
    ir.model.curves.append(&mut local.model.curves);
    ir.model.pcurves.append(&mut local.model.pcurves);
}

fn finish(ir: CadIr, warnings: &mut Vec<String>) -> Result<Vec<u8>, String> {
    let plan = RhinoCodec
        .plan(EncodeInput::new(&ir, None), TargetRequest::Explicit(TARGET))
        .map_err(|error| format!("3DM: 書き出しを準備できませんでした（{error}）。"))?;
    let mut bytes = Vec::new();
    let report = plan
        .write_to(&mut bytes)
        .map_err(|error| format!("3DM: 書き出しに失敗しました（{error}）。"))?;
    if let Some(loss) = report
        .losses
        .iter()
        .find(|loss| loss.severity >= Severity::Error)
    {
        return Err(format!("3DM: 書き出しを中止しました（{}）。", loss.message));
    }
    warnings.extend(
        report
            .losses
            .iter()
            .filter(|loss| loss.severity >= Severity::Warning)
            .map(|loss| format!("3DM: {}", loss.message)),
    );
    Ok(bytes)
}

fn invalid_indices(source_index: usize) -> String {
    format!(
        "3DM: メッシュ {} の三角形が範囲外の頂点番号を含んでいます。",
        source_index + 1
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::parse_3dm_breps;
    use cadmpeg_ir::codec::{Codec, DecodeOptions};
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2};
    use std::io::Cursor;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let number = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-export-3dm-inline-{}-{number}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("create temporary directory");
            Self(path)
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn cube() -> Mesh {
        Mesh {
            vertices: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 1.0],
            ],
            triangles: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        }
    }

    fn box_brep() -> Arc<BrepValue> {
        let body = solidcraft_kernel::box_solid(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::new(10.0, 20.0, 30.0),
        )
        .expect("box");
        Arc::new(BrepValue::new(body, &|| false).expect("B-rep"))
    }

    fn sheet_brep() -> Arc<BrepValue> {
        let region = Region2 {
            outer: Loop2::polygon(&[
                Vec2::new(0.0, 0.0),
                Vec2::new(20.0, 0.0),
                Vec2::new(20.0, 15.0),
                Vec2::new(0.0, 15.0),
            ]),
            holes: Vec::new(),
        };
        let body = solidcraft_kernel::patch_region(&Plane::XY, &region).expect("planar sheet");
        Arc::new(BrepValue::new(body, &|| false).expect("B-rep"))
    }

    fn multi_shell_brep() -> Arc<BrepValue> {
        let first = solidcraft_kernel::box_solid(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::new(10.0, 20.0, 30.0),
        )
        .expect("first box");
        let second = solidcraft_kernel::box_solid(
            solidcraft_geom::Vec3::new(100.0, 0.0, 0.0),
            solidcraft_geom::Vec3::new(110.0, 20.0, 30.0),
        )
        .expect("second box");
        let body = solidcraft_kernel::union_apart(&[first, second])
            .expect("join apart bodies")
            .expect("two apart boxes join");
        Arc::new(BrepValue::new(body, &|| false).expect("B-rep"))
    }

    fn sheet_area(brep: &BrepValue) -> f64 {
        brep.body()
            .faces(1.0e-3)
            .expect("list faces")
            .iter()
            .map(|face| face.area)
            .sum()
    }

    #[test]
    fn cube_round_trips_through_rhino_archive_70() {
        let (bytes, warnings) = encode_meshes(&[cube()]).expect("cube encodes");
        assert!(warnings.is_empty());
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
            .expect("archive decodes");
        assert_eq!(decoded.ir().model.tessellations.len(), 1);
        let tessellation = &decoded.ir().model.tessellations[0];
        assert_eq!(tessellation.vertex_count(), 8);
        assert_eq!(tessellation.triangle_count(), 12);
        for (actual, expected) in tessellation.vertices().iter().zip(cube().vertices) {
            let actual = <[f64; 3]>::from(actual.get());
            for (a, e) in actual.into_iter().zip(expected) {
                assert!((a - e).abs() <= 1.0e-9, "vertex {a} != {e}");
            }
        }
    }

    #[test]
    fn encoding_is_byte_identical_across_calls() {
        let first = encode_meshes(&[cube()]).expect("first encode");
        let second = encode_meshes(&[cube()]).expect("second encode");
        assert_eq!(first.0, second.0);
    }

    #[test]
    fn empty_list_is_a_japanese_error() {
        let error = encode_meshes(&[]).expect_err("empty list is refused");
        assert!(error.contains("書き出せるメッシュがありません"));
        assert!(error.contains("B-rep"));
    }

    #[test]
    fn empty_meshes_are_skipped_with_a_japanese_warning() {
        let (_, warnings) = encode_meshes(&[Mesh::default(), cube()]).expect("cube encodes");
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("省略しました"));
    }

    #[test]
    fn non_finite_coordinates_are_a_japanese_error() {
        let mut mesh = cube();
        mesh.vertices[0][2] = f64::INFINITY;
        let error = encode_meshes(&[mesh]).expect_err("non-finite is refused");
        assert!(error.contains("有限でない値"));
    }

    #[test]
    fn out_of_range_indices_are_a_japanese_error() {
        let mut mesh = cube();
        mesh.triangles[0] = [0, 1, 8];
        let error = encode_meshes(&[mesh]).expect_err("bad index is refused");
        assert!(error.contains("範囲外の頂点番号"));
    }

    #[test]
    fn planar_box_brep_round_trips_as_a_solid() {
        let (bytes, summary) = encode_scene(&[], &[box_brep()]).expect("box B-rep encodes");
        assert_eq!(summary.breps_written, 1);
        assert!(summary.warnings.is_empty());
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
            .expect("archive decodes");
        let model = &decoded.ir().model;
        assert_eq!(model.bodies.len(), 1);
        assert_eq!(model.bodies[0].kind, cadmpeg_ir::topology::BodyKind::Solid);
        assert_eq!(model.faces.len(), 6);
        assert_eq!(model.edges.len(), 12);
        assert_eq!(model.coedges.len(), 24);
        assert_eq!(model.pcurves.len(), 24);
        assert!(model.surfaces.iter().all(|surface| matches!(
            &surface.geometry,
            cadmpeg_ir::geometry::SurfaceGeometry::Solved(
                cadmpeg_ir::geometry::SolvedSurfaceGeometry::Nurbs(nurbs)
            ) if nurbs.u_degree() == 1 && nurbs.v_degree() == 1
        )));
        assert!(model.coedges.iter().all(|coedge| coedge.pcurves.len() == 1));
        let volume = decoded_volume(model);
        assert!((volume - 6000.0).abs() < 1e-6, "volume {volume}");
    }

    #[test]
    fn planar_box_and_open_sheet_export_to_one_3dm_and_reimport_together() {
        let directory = TempDir::new();
        let path = directory.file("box-and-sheet.3dm");
        let (size, summary) = write_scene(&path, &[], &[box_brep(), sheet_brep()])
            .expect("two planar B-reps write to one file");
        assert_eq!(summary.meshes_written, 0);
        assert_eq!(summary.breps_written, 2);
        assert_eq!(summary.breps_skipped, 0);
        assert!(summary.warnings.is_empty());
        assert_eq!(size, std::fs::metadata(&path).expect("written file").len());

        let bytes = std::fs::read(&path).expect("read written archive");
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
            .expect("archive decodes");
        let model = &decoded.ir().model;
        assert_eq!(model.bodies.len(), 2, "both bodies are in one archive");
        assert_eq!(
            model
                .bodies
                .iter()
                .filter(|body| body.kind == cadmpeg_ir::topology::BodyKind::Solid)
                .count(),
            1
        );
        assert_eq!(
            model
                .bodies
                .iter()
                .filter(|body| body.kind == cadmpeg_ir::topology::BodyKind::Sheet)
                .count(),
            1
        );

        let imported = parse_3dm_breps(&bytes, &|| false).expect("both planar B-reps import");
        assert_eq!(imported.len(), 2);
        assert_eq!(imported.iter().filter(|brep| brep.is_closed()).count(), 1);
        assert_eq!(imported.iter().filter(|brep| !brep.is_closed()).count(), 1);
        let box_brep = imported
            .iter()
            .find(|brep| brep.is_closed())
            .expect("the box stays a closed solid");
        assert_eq!(box_brep.face_count(), 6);
        assert_eq!(box_brep.edge_count(), 12);
        let volume = box_brep.volume().expect("closed box volume");
        assert!((volume - 6000.0).abs() < 1.0e-6, "volume {volume}");
        let sheet = imported
            .iter()
            .find(|brep| !brep.is_closed())
            .expect("the sheet stays open");
        assert_eq!(sheet.face_count(), 1);
        assert!(sheet.volume().is_none());
        let area = sheet_area(sheet);
        assert!((area - 300.0).abs() < 1.0e-6, "area {area}");
    }

    #[test]
    fn multiple_planar_brep_encoding_is_byte_identical_across_calls() {
        let first = encode_scene(&[], &[box_brep(), sheet_brep()]).expect("first encode");
        let second = encode_scene(&[], &[box_brep(), sheet_brep()]).expect("second encode");
        assert_eq!(first.0, second.0);
    }

    #[test]
    fn aggregate_scene_budget_refuses_small_injected_caps_before_encoding() {
        let body = box_brep();
        let error = encode_scene_with_budget(
            &[],
            std::slice::from_ref(&body),
            SceneBudget {
                max_breps: 0,
                ..SceneBudget::default()
            },
        )
        .expect_err("body cap refuses");
        assert!(error.contains("B-rep の入力が多すぎます"));
        assert!(error.contains("上限 0 体"));

        let error = encode_scene_with_budget(
            &[cube()],
            std::slice::from_ref(&body),
            SceneBudget {
                max_meshes: 0,
                ..SceneBudget::default()
            },
        )
        .expect_err("mesh cap refuses");
        assert!(error.contains("メッシュの入力が多すぎます"));

        let error = encode_scene_with_budget(
            &[cube()],
            std::slice::from_ref(&body),
            SceneBudget {
                max_mesh_components: 19,
                ..SceneBudget::default()
            },
        )
        .expect_err("mesh component cap refuses");
        assert!(error.contains("頂点と三角形が多すぎます"));

        let error = encode_scene_with_budget(
            &[],
            std::slice::from_ref(&body),
            SceneBudget {
                max_entities: 1,
                ..SceneBudget::default()
            },
        )
        .expect_err("entity cap refuses");
        assert!(error.contains("形状が多すぎます"));

        let error = encode_scene_with_budget(
            &[],
            std::slice::from_ref(&body),
            SceneBudget {
                max_scan_work: 1,
                ..SceneBudget::default()
            },
        )
        .expect_err("scan work cap refuses");
        assert!(error.contains("B-rep の数と形状が多すぎます"));

        let error = encode_scene_with_budget(
            &[],
            std::slice::from_ref(&body),
            SceneBudget {
                max_bytes: 1,
                ..SceneBudget::default()
            },
        )
        .expect_err("finished byte cap refuses");
        assert!(error.contains("書き出したファイルが大きすぎます"));
    }

    #[test]
    fn aggregate_budget_error_keeps_unsupported_body_warnings() {
        let curved = solidcraft_kernel::cylinder(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::Z,
            5.0,
            20.0,
        )
        .expect("cylinder");
        let curved = Arc::new(BrepValue::new(curved, &|| false).expect("B-rep"));
        let error = encode_scene_with_budget(
            &[],
            &[curved, box_brep()],
            SceneBudget {
                max_entities: 1,
                max_breps: 2,
                ..SceneBudget::default()
            },
        )
        .expect_err("the supported body exceeds the incremental budget");
        assert!(error.contains("形状が多すぎます"));
        assert!(error.contains("B-rep 1"));
        assert!(error.contains("曲面"));
    }

    #[test]
    fn a_rejected_aggregate_budget_leaves_no_partial_file() {
        let directory = TempDir::new();
        let path = directory.file("budget.3dm");
        let error = write_scene_with_budget(
            &path,
            &[],
            &[box_brep()],
            SceneBudget {
                max_entities: 1,
                ..SceneBudget::default()
            },
        )
        .expect_err("entity cap refuses");
        assert!(error.contains("形状が多すぎます"));
        assert!(!path.exists(), "a budget rejection must not create a file");

        let path = directory.file("too-large.3dm");
        let error = write_scene_with_budget(
            &path,
            &[],
            &[box_brep()],
            SceneBudget {
                max_bytes: 1,
                ..SceneBudget::default()
            },
        )
        .expect_err("finished byte cap refuses");
        assert!(error.contains("書き出したファイルが大きすぎます"));
        assert!(!path.exists(), "an oversized archive must not be published");

        let curved = solidcraft_kernel::cylinder(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::Z,
            5.0,
            20.0,
        )
        .expect("cylinder");
        let curved = Arc::new(BrepValue::new(curved, &|| false).expect("B-rep"));
        let path = directory.file("attempted-cap.3dm");
        let error = write_scene_with_budget(
            &path,
            &[],
            &[curved],
            SceneBudget {
                max_breps: 0,
                ..SceneBudget::default()
            },
        )
        .expect_err("attempted B-rep cap refuses before conversion");
        assert!(error.contains("B-rep の入力が多すぎます"));
        assert!(!error.contains("曲面"), "conversion must not have run");
        assert!(
            !path.exists(),
            "a pre-conversion rejection must not create a file"
        );
    }

    #[test]
    fn attempted_input_caps_reject_before_conversion_or_validation() {
        let curved = solidcraft_kernel::cylinder(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::Z,
            5.0,
            20.0,
        )
        .expect("cylinder");
        let curved = Arc::new(BrepValue::new(curved, &|| false).expect("B-rep"));
        let error = encode_scene_with_budget(
            &[],
            &[curved],
            SceneBudget {
                max_breps: 0,
                ..SceneBudget::default()
            },
        )
        .expect_err("body cap refuses before conversion");
        assert!(error.contains("B-rep の入力が多すぎます"));
        assert!(!error.contains("曲面"));

        let error = encode_scene_with_budget(
            &[Mesh::default(), cube()],
            &[box_brep()],
            SceneBudget {
                max_meshes: 1,
                ..SceneBudget::default()
            },
        )
        .expect_err("mesh input cap refuses before warnings");
        assert!(error.contains("メッシュの入力が多すぎます"));
        assert!(!error.contains("省略しました"));

        let mut invalid = cube();
        invalid.vertices[0][2] = f64::NAN;
        let error = encode_scene_with_budget(
            &[invalid],
            &[box_brep()],
            SceneBudget {
                max_mesh_components: 19,
                ..SceneBudget::default()
            },
        )
        .expect_err("component cap refuses before mesh validation");
        assert!(error.contains("頂点と三角形が多すぎます"));
        assert!(!error.contains("有限でない"));
    }

    #[test]
    fn incremental_body_budget_stops_before_merging_the_next_body() {
        let first = box_brep();
        let mut probe = new_ir().expect("fresh IR");
        merge(
            &mut probe,
            brep::planar_brep(&first, 0).expect("one body converts"),
        );
        let one_body_entities =
            u64::try_from(probe.model.entity_count()).expect("entity count fits u64");

        let error = encode_scene_with_budget(
            &[],
            &[box_brep(), box_brep()],
            SceneBudget {
                max_entities: one_body_entities,
                max_breps: 2,
                ..SceneBudget::default()
            },
        )
        .expect_err("the second body exceeds the entity budget");
        assert!(error.contains("形状が多すぎます"));
        assert!(error.contains(&one_body_entities.to_string()));

        let error = encode_scene_with_budget(
            &[],
            &[box_brep(), box_brep()],
            SceneBudget {
                max_scan_work: one_body_entities,
                max_breps: 2,
                ..SceneBudget::default()
            },
        )
        .expect_err("the second body exceeds the scan-work budget");
        assert!(error.contains("B-rep の数と形状が多すぎます"));
    }

    #[test]
    fn mesh_only_exports_keep_the_previous_contract() {
        let (bytes, summary) = encode_scene_with_budget(
            &[cube()],
            &[],
            SceneBudget {
                max_meshes: 0,
                max_mesh_components: 0,
                max_bytes: 1,
                ..SceneBudget::default()
            },
        )
        .expect("mesh-only output is not subject to the new B-rep-request caps");
        assert_eq!(summary.meshes_written, 1);
        assert!(!bytes.is_empty());
    }

    #[test]
    fn repeated_identical_planar_breps_export_as_separate_bodies() {
        let breps = (0..32).map(|_| box_brep()).collect::<Vec<_>>();
        let (bytes, summary) = encode_scene(&[], &breps).expect("repeated boxes encode");
        assert_eq!(summary.breps_written, 32);
        assert_eq!(summary.breps_skipped, 0);
        assert!(summary.warnings.is_empty());

        let imported = parse_3dm_breps(&bytes, &|| false).expect("repeated boxes import");
        assert_eq!(imported.len(), 32);
        for brep in &imported {
            assert!(brep.is_closed());
            assert_eq!(brep.face_count(), 6);
            assert_eq!(brep.edge_count(), 12);
            let volume = brep.volume().expect("closed box volume");
            assert!((volume - 6000.0).abs() < 1.0e-6, "volume {volume}");
        }
    }

    #[test]
    fn several_planar_breps_keep_written_counts_and_skip_a_curved_body_in_place() {
        let curved = solidcraft_kernel::cylinder(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::Z,
            5.0,
            20.0,
        )
        .expect("cylinder");
        let curved = Arc::new(BrepValue::new(curved, &|| false).expect("B-rep"));
        let (bytes, summary) = encode_scene(&[cube()], &[box_brep(), sheet_brep(), curved])
            .expect("the supported bodies still encode");
        assert_eq!(summary.meshes_written, 1);
        assert_eq!(summary.meshes_skipped, 0);
        assert_eq!(summary.breps_written, 2);
        assert_eq!(summary.breps_skipped, 1);
        assert_eq!(summary.warnings.len(), 1);
        assert!(summary.warnings[0].contains("B-rep 3"));
        assert!(summary.warnings[0].contains("曲面"));
        assert!(summary.warnings[0].contains("メッシュには変換しません"));

        let decoded = RhinoCodec
            .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
            .expect("archive decodes");
        let model = &decoded.ir().model;
        assert_eq!(model.tessellations.len(), 1);
        assert_eq!(model.bodies.len(), 2);
        let imported = parse_3dm_breps(&bytes, &|| false).expect("supported B-reps import");
        assert_eq!(imported.iter().filter(|brep| brep.is_closed()).count(), 1);
        assert_eq!(imported.iter().filter(|brep| !brep.is_closed()).count(), 1);
    }

    #[test]
    fn a_multi_shell_brep_is_skipped_without_dropping_supported_bodies() {
        let (_, summary) = encode_scene(&[], &[box_brep(), multi_shell_brep(), sheet_brep()])
            .expect("supported bodies still encode");
        assert_eq!(summary.breps_written, 2);
        assert_eq!(summary.breps_skipped, 1);
        assert_eq!(summary.warnings.len(), 1);
        assert!(summary.warnings[0].contains("B-rep 2"));
        assert!(summary.warnings[0].contains("シェルが 2 個"));
        assert!(summary.warnings[0].contains("メッシュには変換しません"));

        let error = encode_scene(&[], &[multi_shell_brep()])
            .expect_err("a multi-shell body alone is refused");
        assert!(error.contains("複数シェル"));
    }

    #[test]
    fn planar_brep_encoding_is_byte_identical_across_calls() {
        let first = encode_scene(&[], &[box_brep()]).expect("first encode");
        let second = encode_scene(&[], &[box_brep()]).expect("second encode");
        assert_eq!(first.0, second.0);
    }

    #[test]
    fn mixed_mesh_and_planar_brep_report_both_counts_and_skip_a_curved_brep() {
        let curved = solidcraft_kernel::cylinder(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::Z,
            5.0,
            20.0,
        )
        .expect("cylinder");
        let curved = Arc::new(BrepValue::new(curved, &|| false).expect("B-rep"));
        let (bytes, summary) =
            encode_scene(&[cube()], &[box_brep(), curved]).expect("scene encodes");
        assert_eq!(summary.meshes_written, 1);
        assert_eq!(summary.breps_written, 1);
        assert_eq!(summary.breps_skipped, 1);
        assert_eq!(summary.warnings.len(), 1);
        assert!(summary.warnings[0].contains("曲面"));
        assert!(summary.warnings[0].contains("メッシュには変換しません"));
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
            .expect("archive decodes");
        let model = &decoded.ir().model;
        assert_eq!(model.tessellations.len(), 1);
        assert_eq!(model.bodies.len(), 1);
        assert_eq!(model.faces.len(), 6);
    }

    #[test]
    fn a_curved_brep_alone_is_refused_with_a_japanese_warning() {
        let curved = solidcraft_kernel::cylinder(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::Z,
            5.0,
            20.0,
        )
        .expect("cylinder");
        let curved = Arc::new(BrepValue::new(curved, &|| false).expect("B-rep"));
        let error = encode_scene(&[], &[curved]).expect_err("curved B-rep is refused");
        assert!(error.contains("曲面"));
        assert!(error.contains("メッシュには変換しません"));
    }

    fn decoded_volume(model: &cadmpeg_ir::document::Model) -> f64 {
        use cadmpeg_ir::topology::Sense;
        let mut volume6 = 0.0;
        for loop_ in &model.loops {
            let ring = loop_
                .coedges()
                .iter()
                .filter_map(|id| model.coedges.iter().find(|coedge| coedge.id == *id))
                .filter_map(|coedge| {
                    let edge = model.edges.iter().find(|edge| edge.id == coedge.edge)?;
                    let vertex = if coedge.sense == Sense::Forward {
                        &edge.start
                    } else {
                        &edge.end
                    };
                    model.vertices.iter().find(|item| item.id == *vertex)
                })
                .filter_map(|vertex| model.points.iter().find(|point| point.id == vertex.point))
                .map(|point| point.position().get())
                .collect::<Vec<_>>();
            let Some(origin) = ring.first().copied() else {
                continue;
            };
            let origin = cadmpeg_ir::math::Vector3::new(origin.x, origin.y, origin.z);
            for pair in ring[1..].windows(2) {
                volume6 += origin.dot(cadmpeg_ir::math::Vector3::new(
                    pair[0].y * pair[1].z - pair[0].z * pair[1].y,
                    pair[0].z * pair[1].x - pair[0].x * pair[1].z,
                    pair[0].x * pair[1].y - pair[0].y * pair[1].x,
                ));
            }
        }
        volume6 / 6.0
    }
}
