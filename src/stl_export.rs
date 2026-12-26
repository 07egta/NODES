//! Print-oriented export preparation: mesh repair, unit scale, bed placement,
//! body splitting, pre-export checks, and file writing (binary/ASCII STL, 3MF, OBJ).
//! Pure logic with no egui; the dialog lives in the app binary (`stl_export_ui.rs`).

use crate::mesh_geometry_checks::{mesh_contact_site, nonadjacent_contact_site};
use crate::model::{Mesh, Tree, Value};
use crate::persistence;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Cursor, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_MAX_SIZE_MM: f64 = 256.0;
const MAX_TRIANGLES: usize = 2_000_000;
/// Vertices closer than this are merged by the repair step.
const WELD_REPAIR_MM: f64 = 1.0e-4;
/// Same tolerance as `persistence::mesh_stats`, used when splitting bodies.
const WELD_SPLIT_MM: f64 = 1.0e-6;
const DEGENERATE_NORMAL_SQ: f64 = 1.0e-16;
const MAX_HOLE_EDGES: usize = 64;
const MAX_HOLE_LOOPS: usize = 256;
const MIN_SIZE_MM: f64 = 1.0;
const JST_OFFSET_SECS: i64 = 9 * 3600;
static EXPORT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    StlBinary,
    StlAscii,
    ThreeMf,
    Obj,
    Ply,
    Gltf,
    Glb,
}

impl OutputFormat {
    pub const ALL: [OutputFormat; 7] = [
        OutputFormat::StlBinary,
        OutputFormat::StlAscii,
        OutputFormat::ThreeMf,
        OutputFormat::Obj,
        OutputFormat::Ply,
        OutputFormat::Gltf,
        OutputFormat::Glb,
    ];

    pub fn extension(self) -> &'static str {
        match self {
            Self::StlBinary | Self::StlAscii => "stl",
            Self::ThreeMf => "3mf",
            Self::Obj => "obj",
            Self::Ply => "ply",
            Self::Gltf => "gltf",
            Self::Glb => "glb",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::StlBinary => "STL バイナリ（おすすめ・小さい）",
            Self::StlAscii => "STL テキスト（ASCII）",
            Self::ThreeMf => "3MF（試験的）",
            Self::Obj => "OBJ（3D ソフト用）",
            Self::Ply => "PLY（バイナリ・色つき可）",
            Self::Gltf => "glTF 2.0（形状・埋込バッファ）",
            Self::Glb => "GLB 2.0（形状・バイナリ）",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportOptions {
    pub format: OutputFormat,
    pub scale: f64,
    /// Extra per-axis factor (X, Y, Z), applied on top of `scale`. Default 1 on every axis.
    pub axis_scale: [f64; 3],
    pub place_on_bed: bool,
    pub center_xy: bool,
    pub split_bodies: bool,
    pub max_size_mm: f64,
    /// 3MF / PLY only: give each body its own colour (fixed palette).
    pub color_bodies: bool,
    /// Refuse to prepare the bodies when a body touches itself or two bodies touch or
    /// overlap. Off by default: the checks then only warn.
    pub refuse_contacts: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            format: OutputFormat::StlBinary,
            scale: 1.0,
            axis_scale: [1.0; 3],
            place_on_bed: true,
            center_xy: true,
            split_bodies: false,
            max_size_mm: DEFAULT_MAX_SIZE_MM,
            color_bodies: false,
            refuse_contacts: false,
        }
    }
}

impl ExportOptions {
    pub fn validate(&self) -> Result<(), String> {
        if !self.scale.is_finite() || !(1.0e-6..=1.0e6).contains(&self.scale) {
            return Err("倍率は 0.000001 から 1000000 の間で指定してください。".into());
        }
        if !self
            .axis_scale
            .iter()
            .all(|f| f.is_finite() && (1.0e-6..=1.0e6).contains(f))
        {
            return Err("軸ごとの倍率は 0.000001 から 1000000 の間で指定してください。".into());
        }
        if !self.max_size_mm.is_finite() || self.max_size_mm <= 0.0 {
            return Err("印刷できる大きさは 0 より大きい値で指定してください。".into());
        }
        Ok(())
    }
}

/// Settings remembered between sessions (slicer path, last folder and file).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredSettings {
    pub slicer_exe: Option<PathBuf>,
    pub last_dir: Option<PathBuf>,
    /// The base file name chosen by the user. Split bodies get `_01`, `_02` suffixes.
    pub last_base_file: Option<PathBuf>,
}

/// Collects every mesh value. Returns the meshes and the number of non-mesh values skipped.
pub fn gather_meshes(trees: &[Tree]) -> Result<(Vec<Mesh>, usize), String> {
    let mut meshes = Vec::new();
    let mut skipped = 0usize;
    let mut triangles = 0usize;
    for value in trees.iter().flat_map(|t| t.branches.values()).flatten() {
        match value {
            Value::Mesh(mesh) => {
                triangles = triangles.saturating_add(mesh.triangles.len());
                if triangles > MAX_TRIANGLES {
                    return Err("形状が大きすぎます。分割数または複製数を減らしてください。".into());
                }
                meshes.push(mesh.as_ref().clone());
            }
            Value::Brep(b) => {
                let mesh = b.preview();
                triangles = triangles.saturating_add(mesh.triangles.len());
                if triangles > MAX_TRIANGLES {
                    return Err("形状が大きすぎます。分割数または複製数を減らしてください。".into());
                }
                meshes.push(mesh.as_ref().clone());
            }
            _ => skipped += 1,
        }
    }
    Ok((meshes, skipped))
}

/// Wraps each mesh in its own tree so the persistence writers and checks can be reused.
pub fn to_trees(bodies: &[Mesh]) -> Vec<Tree> {
    bodies
        .iter()
        .map(|m| Tree::single(Value::Mesh(Arc::new(m.clone()))))
        .collect()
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
fn unit(v: [f64; 3]) -> [f64; 3] {
    let length = dot(v, v).sqrt();
    if length > 0.0 {
        v.map(|x| x / length)
    } else {
        [0.0; 3]
    }
}
fn edges_of(t: [usize; 3]) -> [(usize, usize); 3] {
    [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]
}
fn undirected(a: usize, b: usize) -> (usize, usize) {
    if a < b { (a, b) } else { (b, a) }
}
fn tri_points(mesh: &Mesh, tri: [u32; 3]) -> Option<([f64; 3], [f64; 3], [f64; 3])> {
    Some((
        *mesh.vertices.get(tri[0] as usize)?,
        *mesh.vertices.get(tri[1] as usize)?,
        *mesh.vertices.get(tri[2] as usize)?,
    ))
}
fn compensated_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut sum = 0.0;
    let mut correction = 0.0;
    for value in values {
        let corrected = value - correction;
        let next = sum + corrected;
        correction = (next - sum) - corrected;
        sum = next;
    }
    sum
}

fn signed_volume(body: &Mesh) -> f64 {
    // A local origin avoids catastrophic cancellation for small parts far from
    // the world origin. Unused vertices must not select the integration origin.
    let origin = body
        .triangles
        .iter()
        .find_map(|&t| tri_points(body, t))
        .map_or([0.0; 3], |(a, _, _)| a);
    compensated_sum(
        body.triangles
            .iter()
            .filter_map(|&t| tri_points(body, t))
            .map(|(a, b, c)| dot(sub(a, origin), cross(sub(b, origin), sub(c, origin))) / 6.0),
    )
}
/// Bounds of the printable triangles, not storage vertices left by modelling operations.
fn printable_bounds(bodies: &[Mesh]) -> Option<([f64; 3], [f64; 3])> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for body in bodies {
        for (a, b, c) in body
            .triangles
            .iter()
            .filter_map(|&tri| tri_points(body, tri))
        {
            for p in [a, b, c] {
                for (axis, value) in p.into_iter().enumerate() {
                    lo[axis] = lo[axis].min(value);
                    hi[axis] = hi[axis].max(value);
                }
            }
        }
    }
    if lo.iter().all(|v| v.is_finite()) {
        Some((lo, hi))
    } else {
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepairReport {
    pub merged_vertices: usize,
    pub removed_degenerate: usize,
    pub removed_duplicate: usize,
    pub flipped_faces: usize,
    pub flipped_bodies: usize,
    pub filled_holes: usize,
    pub added_triangles: usize,
    pub kept_open_holes: usize,
    /// Shells whose global direction was retained because nesting or closure
    /// could not be established. Local winding repair may still have occurred.
    pub unresolved_shells: usize,
}

impl RepairReport {
    pub fn changed(&self) -> bool {
        self.merged_vertices
            + self.removed_degenerate
            + self.removed_duplicate
            + self.flipped_faces
            + self.filled_holes
            > 0
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.merged_vertices > 0 {
            lines.push(format!(
                "ほぼ同じ位置の頂点を {} 個まとめました",
                self.merged_vertices
            ));
        }
        if self.removed_degenerate > 0 {
            lines.push(format!(
                "つぶれた面を {} 枚取り除きました",
                self.removed_degenerate
            ));
        }
        if self.removed_duplicate > 0 {
            lines.push(format!(
                "重なった面を {} 枚取り除きました",
                self.removed_duplicate
            ));
        }
        if self.flipped_faces > 0 {
            lines.push(format!(
                "向きがそろっていない面を {} 枚直しました（裏返しの部品 {} 個）",
                self.flipped_faces, self.flipped_bodies
            ));
        }
        if self.filled_holes > 0 {
            lines.push(format!(
                "小さな穴を {} か所ふさぎました（面 {} 枚を追加）",
                self.filled_holes, self.added_triangles
            ));
        }
        if self.kept_open_holes > 0 {
            lines.push(format!(
                "大きい・非平面・重なる境界など、安全に埋められない穴 {} か所は残しました",
                self.kept_open_holes
            ));
        }
        if self.unresolved_shells > 0 {
            lines.push(format!(
                "殻 {} 個の内外は未判定です。空洞を埋めないよう全体の向きを保持しました",
                self.unresolved_shells
            ));
        }
        if lines.is_empty() {
            lines.push("直す箇所は見つかりませんでした".into());
        }
        lines
    }
}

/// Repairs local topology without mutating the input. Global winding is only
/// changed for a single closed shell in a single input mesh. Multiple shells may
/// bound a cavity; their existing global directions are retained because shell
/// nesting is not classified here.
pub fn repair_meshes(meshes: &[Mesh]) -> Result<(Vec<Mesh>, RepairReport), String> {
    let mut report = RepairReport::default();
    let mut out = Vec::with_capacity(meshes.len());
    for mesh in meshes {
        out.push(repair_one(mesh, &mut report, meshes.len() == 1)?);
    }
    Ok((out, report))
}

fn repair_one(
    mesh: &Mesh,
    report: &mut RepairReport,
    allow_global_flip: bool,
) -> Result<Mesh, String> {
    if mesh
        .vertices
        .iter()
        .any(|p| p.iter().any(|v| !v.is_finite()))
    {
        return Err("無限大または非数の座標があるため、自動修復できません。".into());
    }
    // 1. Weld near-identical vertices onto one representative each.
    let mut by_key: HashMap<[i64; 3], usize> = HashMap::new();
    let mut points: Vec<[f64; 3]> = Vec::new();
    let mut canonical: Vec<usize> = Vec::with_capacity(mesh.vertices.len());
    for &p in &mesh.vertices {
        let key = p.map(|v| (v / WELD_REPAIR_MM).round() as i64);
        let id = match by_key.get(&key) {
            Some(&id) => {
                report.merged_vertices += 1;
                id
            }
            None => {
                let id = points.len();
                points.push(p);
                by_key.insert(key, id);
                id
            }
        };
        canonical.push(id);
    }
    // 2. Drop invalid, degenerate and duplicate triangles.
    let mut seen: HashSet<[usize; 3]> = HashSet::new();
    let mut tris: Vec<[usize; 3]> = Vec::with_capacity(mesh.triangles.len());
    for &tri in &mesh.triangles {
        let [Some(a), Some(b), Some(c)] = tri.map(|i| canonical.get(i as usize).copied()) else {
            report.removed_degenerate += 1;
            continue;
        };
        if a == b || b == c || c == a {
            report.removed_degenerate += 1;
            continue;
        }
        let (Some(&pa), Some(&pb), Some(&pc)) = (points.get(a), points.get(b), points.get(c))
        else {
            report.removed_degenerate += 1;
            continue;
        };
        let n = cross(sub(pb, pa), sub(pc, pa));
        if dot(n, n) <= DEGENERATE_NORMAL_SQ {
            report.removed_degenerate += 1;
            continue;
        }
        let mut key = [a, b, c];
        key.sort_unstable();
        if !seen.insert(key) {
            report.removed_duplicate += 1;
            continue;
        }
        tris.push([a, b, c]);
    }
    // 3. Make neighbouring faces agree. A disconnected negative shell can be
    // the inside boundary of a hollow solid, so do not flip it independently.
    orient_faces(&mut tris, &points, report, allow_global_flip);
    // 4. Triangulate only simple planar holes, preserving existing vertices.
    fill_small_holes(&points, &mut tris, report);
    let triangles: Vec<[u32; 3]> = tris.iter().map(|&t| t.map(|i| i as u32)).collect();
    Ok(Mesh {
        vertices: points,
        triangles,
    })
}

fn orient_faces(
    tris: &mut [[usize; 3]],
    points: &[[f64; 3]],
    report: &mut RepairReport,
    allow_global_flip: bool,
) {
    let mut faces_of_edge: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (index, &tri) in tris.iter().enumerate() {
        for (a, b) in edges_of(tri) {
            faces_of_edge
                .entry(undirected(a, b))
                .or_default()
                .push(index);
        }
    }
    let mut visited = vec![false; tris.len()];
    let mut components = Vec::new();
    for start in 0..visited.len() {
        if visited.get(start) != Some(&false) {
            continue;
        }
        if let Some(flag) = visited.get_mut(start) {
            *flag = true;
        }
        let mut component = vec![start];
        let mut stack = vec![start];
        while let Some(face) = stack.pop() {
            let Some(&current) = tris.get(face) else {
                continue;
            };
            for (a, b) in edges_of(current) {
                let Some(neighbours) = faces_of_edge.get(&undirected(a, b)) else {
                    continue;
                };
                for &other in neighbours {
                    if other == face || visited.get(other) != Some(&false) {
                        continue;
                    }
                    if let Some(flag) = visited.get_mut(other) {
                        *flag = true;
                    }
                    if let Some(tri) = tris.get_mut(other)
                        && edges_of(*tri).contains(&(a, b))
                    {
                        // Same direction as the neighbour's shared edge: flip it.
                        tri.swap(1, 2);
                        report.flipped_faces += 1;
                    }
                    component.push(other);
                    stack.push(other);
                }
            }
        }
        components.push(component);
    }
    // Only a single closed shell has an unambiguous global sign under the
    // non-self-intersection assumption. An open patch has no enclosed volume.
    let closed = faces_of_edge.values().all(|faces| faces.len() == 2);
    if !allow_global_flip || components.len() != 1 || !closed {
        report.unresolved_shells += components.len();
        return;
    }
    let component = &components[0];
    let origin = points[tris[component[0]][0]];
    let volume = compensated_sum(component.iter().map(|&i| {
        let [a, b, c] = tris[i].map(|v| sub(points[v], origin));
        dot(a, cross(b, c)) / 6.0
    }));
    if volume < 0.0 {
        for &i in component {
            tris[i].swap(1, 2);
        }
        report.flipped_bodies += 1;
        report.flipped_faces += component.len();
    } else if volume == 0.0 || !volume.is_finite() {
        report.unresolved_shells += 1;
    }
}

fn fill_small_holes(points: &[[f64; 3]], tris: &mut Vec<[usize; 3]>, report: &mut RepairReport) {
    let mut count_of_edge: HashMap<(usize, usize), usize> = HashMap::new();
    for &tri in tris.iter() {
        for (a, b) in edges_of(tri) {
            *count_of_edge.entry(undirected(a, b)).or_insert(0) += 1;
        }
    }
    // A boundary edge a->b is left by the hole in the direction b->a.
    let mut hole_out: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut hole_in: HashMap<usize, usize> = HashMap::new();
    for &tri in tris.iter() {
        for (a, b) in edges_of(tri) {
            if count_of_edge.get(&undirected(a, b)) == Some(&1) {
                hole_out.entry(b).or_default().push(a);
                *hole_in.entry(a).or_insert(0) += 1;
            }
        }
    }
    let mut starts: Vec<usize> = hole_out.keys().copied().collect();
    starts.sort_unstable();
    let mut done: HashSet<usize> = HashSet::new();
    let mut rings = Vec::new();
    let mut overflow = 0;
    let mut incomplete_boundary = false;
    for start in starts {
        if done.contains(&start) {
            continue;
        }
        let mut ring = vec![start];
        let mut current = start;
        let mut closed = false;
        loop {
            if hole_in.get(&current) != Some(&1) {
                break;
            }
            let to = match hole_out.get(&current).map(Vec::as_slice) {
                Some([only]) => *only,
                _ => break,
            };
            if to == start {
                closed = ring.len() >= 3;
                break;
            }
            if done.contains(&to) || ring.contains(&to) || ring.len() >= MAX_HOLE_EDGES {
                break;
            }
            ring.push(to);
            current = to;
        }
        done.extend(ring.iter().copied());
        if !closed {
            report.kept_open_holes += 1;
            incomplete_boundary = true;
        } else if rings.len() < MAX_HOLE_LOOPS {
            rings.push(ring);
        } else {
            overflow += 1;
        }
    }
    if overflow > 0 || incomplete_boundary {
        // An unclassified loop might lie inside another opening. Do not fill
        // the enclosing ring while silently ignoring a large/branched hole.
        // Also bound pair work for hundreds of independent openings.
        report.kept_open_holes += rings.len() + overflow;
        return;
    }
    let boxes: Vec<([f64; 3], [f64; 3])> = rings
        .iter()
        .map(|ring| {
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for &v in ring {
                for axis in 0..3 {
                    lo[axis] = lo[axis].min(points[v][axis]);
                    hi[axis] = hi[axis].max(points[v][axis]);
                }
            }
            (lo, hi)
        })
        .collect();
    let mut ambiguous = vec![false; rings.len()];
    for i in 0..boxes.len() {
        for j in i + 1..boxes.len() {
            let (a, b) = boxes[i];
            let (c, d) = boxes[j];
            let scale = (0..3)
                .map(|axis| (b[axis] - a[axis]).max(d[axis] - c[axis]))
                .fold(0., f64::max);
            let tolerance = 1.0e-9 * scale + 1.0e-12;
            if (0..3).all(|axis| a[axis] <= d[axis] + tolerance && c[axis] <= b[axis] + tolerance) {
                // Conservative: nested coplanar loops can describe a face with
                // a hole. Filling each independently would erase that hole.
                // Disjoint polygons with overlapping boxes are also left open.
                ambiguous[i] = true;
                ambiguous[j] = true;
            }
        }
    }
    for (index, ring) in rings.iter().enumerate() {
        if ambiguous[index] {
            report.kept_open_holes += 1;
            continue;
        }
        match crate::polygon_triangulation::triangulate_indexed(points, ring, &|| false) {
            Ok(caps) if tris.len().saturating_add(caps.len()) <= MAX_TRIANGLES => {
                report.filled_holes += 1;
                report.added_triangles += caps.len();
                tris.extend(caps);
            }
            _ => report.kept_open_holes += 1,
        }
    }
}

/// Splits a mesh into its disconnected parts (triangles connected through shared vertices).
pub fn split_bodies(mesh: &Mesh) -> Vec<Mesh> {
    let n = mesh.vertices.len();
    let mut by_key: HashMap<[i64; 3], usize> = HashMap::new();
    let mut canonical: Vec<usize> = Vec::with_capacity(n);
    for (index, &p) in mesh.vertices.iter().enumerate() {
        let key = p.map(|v| (v / WELD_SPLIT_MM).round() as i64);
        canonical.push(*by_key.entry(key).or_insert(index));
    }
    let valid: Vec<[usize; 3]> = mesh
        .triangles
        .iter()
        .filter_map(|&t| {
            let ids = t.map(|i| canonical.get(i as usize).copied());
            match ids {
                [Some(a), Some(b), Some(c)] => Some([a, b, c]),
                _ => None,
            }
        })
        .collect();
    let mut parent: Vec<usize> = (0..n).collect();
    for tri in &valid {
        let root = find(&mut parent, tri[0]);
        for &v in &tri[1..] {
            let other = find(&mut parent, v);
            if other != root
                && let Some(slot) = parent.get_mut(other)
            {
                *slot = root;
            }
        }
    }
    let mut group_of_root: HashMap<usize, usize> = HashMap::new();
    let mut groups: Vec<Vec<[usize; 3]>> = Vec::new();
    for tri in valid {
        let root = find(&mut parent, tri[0]);
        let index = *group_of_root.entry(root).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        if let Some(group) = groups.get_mut(index) {
            group.push(tri);
        }
    }
    groups
        .iter()
        .map(|tris| compact(&mesh.vertices, tris))
        .collect()
}

fn find(parent: &mut [usize], mut x: usize) -> usize {
    loop {
        let Some(&p) = parent.get(x) else {
            return x;
        };
        if p == x {
            return x;
        }
        let grand = parent.get(p).copied().unwrap_or(p);
        if let Some(slot) = parent.get_mut(x) {
            *slot = grand;
        }
        x = grand;
    }
}

/// Builds a mesh from the vertices referenced by `tris` (indices into `vertices`).
fn compact(vertices: &[[f64; 3]], tris: &[[usize; 3]]) -> Mesh {
    let mut remap: HashMap<usize, u32> = HashMap::new();
    let mut out_vertices: Vec<[f64; 3]> = Vec::new();
    let mut out_tris: Vec<[u32; 3]> = Vec::with_capacity(tris.len());
    for tri in tris {
        let mut out = [0u32; 3];
        for (slot, &v) in out.iter_mut().zip(tri.iter()) {
            let id = match remap.get(&v) {
                Some(&id) => id,
                None => {
                    let id = out_vertices.len() as u32;
                    out_vertices.push(vertices.get(v).copied().unwrap_or([0.0; 3]));
                    remap.insert(v, id);
                    id
                }
            };
            *slot = id;
        }
        out_tris.push(out);
    }
    Mesh {
        vertices: out_vertices,
        triangles: out_tris,
    }
}

/// Splits (optional), scales to mm, and places on the bed. Relative placement is kept across bodies.
pub fn prepare_bodies(meshes: &[Mesh], options: &ExportOptions) -> Result<Vec<Mesh>, String> {
    options.validate()?;
    let mut bodies: Vec<Mesh> = if options.split_bodies {
        meshes.iter().flat_map(split_bodies).collect()
    } else {
        meshes.to_vec()
    };
    for body in &mut bodies {
        for p in &mut body.vertices {
            for (v, axis) in p.iter_mut().zip(options.axis_scale) {
                *v *= options.scale * axis;
            }
        }
    }
    if options.refuse_contacts && !bodies.is_empty() {
        let found = contact_findings(&bodies, &|| false)?;
        if found.self_contacts > 0 || found.overlaps > 0 || found.pairs_skipped {
            return Err("部品の中の接触または部品同士の接触・重なりがあるため、書き出しを止めました。「接触・重なりがあれば書き出さない」を外すか、形状を直してください。".into());
        }
    }
    if options.place_on_bed
        && let Some((lo, hi)) = printable_bounds(&bodies)
    {
        let shift = [
            if options.center_xy {
                -(lo[0] + hi[0]) / 2.0
            } else {
                0.0
            },
            if options.center_xy {
                -(lo[1] + hi[1]) / 2.0
            } else {
                0.0
            },
            -lo[2],
        ];
        for body in &mut bodies {
            for p in &mut body.vertices {
                for (axis, v) in p.iter_mut().enumerate() {
                    *v += shift[axis];
                }
            }
        }
    }
    Ok(bodies)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub level: Level,
    pub title: &'static str,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyStats {
    pub bodies: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub size_mm: [f64; 3],
}

fn check(level: Level, title: &'static str, detail: impl Into<String>) -> Check {
    Check {
        level,
        title,
        detail: detail.into(),
    }
}

fn level_label(level: Level) -> &'static str {
    match level {
        Level::Ok => "OK",
        Level::Warn => "注意",
        Level::Error => "エラー",
    }
}

fn level_key(level: Level) -> &'static str {
    match level {
        Level::Ok => "ok",
        Level::Warn => "warn",
        Level::Error => "error",
    }
}

/// Plain-text pre-print report: size and counts, then one line per check.
pub fn check_report_text(checks: &[Check], stats: &BodyStats) -> String {
    let [sx, sy, sz] = stats.size_mm;
    let mut out = format!(
        "造形前チェックレポート\n部品数: {}\n頂点数: {}\n三角形数: {}\n大きさ: {sx:.1} x {sy:.1} x {sz:.1} mm\n\n",
        stats.bodies, stats.vertices, stats.triangles
    );
    for item in checks {
        out.push_str(&format!(
            "[{}] {}: {}\n",
            level_label(item.level),
            item.title,
            item.detail
        ));
    }
    out
}

/// Machine-readable pre-print report with the same content as `check_report_text`.
pub fn check_report_json(checks: &[Check], stats: &BodyStats) -> serde_json::Value {
    serde_json::json!({
        "stats": {
            "bodies": stats.bodies,
            "vertices": stats.vertices,
            "triangles": stats.triangles,
            "size_mm": stats.size_mm,
        },
        "checks": checks
            .iter()
            .map(|item| serde_json::json!({
                "level": level_key(item.level),
                "title": item.title,
                "detail": item.detail,
            }))
            .collect::<Vec<_>>(),
    })
}

/// Plain-language checks for the traffic-light list. Topology comes from `persistence::mesh_stats`.
/// These are not a proof of printability: self-intersection and wall thickness are not measured.
pub fn check_bodies(bodies: &[Mesh], max_size_mm: f64) -> Result<(Vec<Check>, BodyStats), String> {
    let triangles: usize = bodies.iter().map(|b| b.triangles.len()).sum();
    let vertices: usize = bodies.iter().map(|b| b.vertices.len()).sum();
    let mut stats = BodyStats {
        bodies: bodies.len(),
        vertices,
        triangles,
        size_mm: [0.0; 3],
    };
    if triangles == 0 {
        let none = check(
            Level::Error,
            "書き出せる面",
            "面がありません。「出力」ノードに立体をつないでください。",
        );
        return Ok((vec![none], stats));
    }
    let report = persistence::mesh_stats(&to_trees(bodies))?;
    let mut checks = Vec::with_capacity(9);
    checks.push(if report.is_closed() {
        check(Level::Ok, "閉じている（水密）", "座標の結合後、辺・頂点が閉じた多様体を構成し、面方向は一貫しています。自己交差・殻の内外・肉厚は未検査です。")
    } else {
        check(
            Level::Error,
            "閉じている（水密）",
            format!("境界辺 {} 本、非多様体の辺 {} 本・頂点 {} 個、向きの不整合辺 {} 本、重複面 {} 枚、退化面 {} 枚。閉じた多様体の条件を満たしません。", report.open_edges, report.non_manifold_edges, report.non_manifold_vertices, report.inconsistent_edges, report.duplicate_faces, report.degenerate_triangles),
        )
    });
    let inside_out = bodies.iter().filter(|b| signed_volume(b) < 0.0).count();
    checks.push(if report.inconsistent_edges > 0 {
        check(
            Level::Error,
            "面の向きがそろっている",
            format!("向きが食い違う辺が {} 本あります。「自動修復」で直せます。", report.inconsistent_edges),
        )
    } else if !report.is_closed() {
        check(Level::Warn, "面の向きがそろっている", "閉じた有効な面構成ではないため、体積の符号による内外の判定は行いません。")
    } else if inside_out > 0 {
        check(
            Level::Error,
            "面の向きがそろっている",
            format!("負の符号付き体積を持つ入力メッシュが {inside_out} 個あります。内側の空洞の殻でないか確認してください。複数の殻の内外は自動判定しません。"),
        )
    } else {
        check(Level::Ok, "面の向きがそろっている", "隣接面の向きは一貫しています。殻の内外・入れ子・自己交差は未検査です。")
    });
    checks.push(if report.non_manifold_edges == 0 {
        check(
            Level::Ok,
            "3つ以上の面が共有する辺がない",
            "辺ごとの面の数は正常です。",
        )
    } else {
        check(
            Level::Error,
            "3つ以上の面が共有する辺がない",
            format!(
                "3枚以上の面が共有する辺が {} 本あります。",
                report.non_manifold_edges
            ),
        )
    });
    checks.push(if report.non_manifold_vertices == 0 {
        check(
            Level::Ok,
            "頂点で面が枝分かれしていない",
            "頂点まわりの面は一続きです。自己交差の検査とは異なります。",
        )
    } else {
        check(
            Level::Error,
            "頂点で面が枝分かれしていない",
            format!("非多様体の頂点が {} 個あります。点だけで接触する形状や、頂点まわりの面の分岐を確認してください。", report.non_manifold_vertices),
        )
    });
    checks.push(if report.duplicate_faces == 0 {
        check(
            Level::Ok,
            "重複する面がない",
            "同じ頂点を使う重複面はありません。",
        )
    } else {
        check(
            Level::Error,
            "重複する面がない",
            format!(
                "頂点の結合後に重複する面が {} 枚あります。表裏を逆にした重複も含みます。",
                report.duplicate_faces
            ),
        )
    });
    checks.push(if report.degenerate_triangles == 0 {
        check(
            Level::Ok,
            "つぶれた三角形がない",
            "面積 0 の面はありません。",
        )
    } else {
        check(
            Level::Error,
            "つぶれた三角形がない",
            format!(
                "面積 0 の三角形が {} 枚あります。「自動修復」で取り除けます。",
                report.degenerate_triangles
            ),
        )
    });
    if let Some((lo, hi)) = printable_bounds(bodies) {
        stats.size_mm = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    }
    let [sx, sy, sz] = stats.size_mm;
    let longest = sx.max(sy).max(sz);
    checks.push(if longest < MIN_SIZE_MM {
        check(
            Level::Warn,
            "小さすぎない",
            format!("全体の大きさが {longest:.3} mm しかありません。cm や inch の取り違えがないか、倍率を確認してください。"),
        )
    } else {
        check(Level::Ok, "小さすぎない", "1 mm 以上の大きさがあります。")
    });
    checks.extend(contact_checks(bodies, &|| false));
    let oversize = stats.size_mm.iter().any(|s| *s > max_size_mm);
    checks.push(if oversize {
        check(
            Level::Error,
            "印刷機の大きさに収まる",
            format!(
                "{sx:.1} × {sy:.1} × {sz:.1} mm。{max_size_mm:.0} mm を超えています。倍率を下げるか、大きさを確認してください。"
            ),
        )
    } else {
        check(
            Level::Ok,
            "印刷機の大きさに収まる",
            format!("{sx:.1} × {sy:.1} × {sz:.1} mm（上限 {max_size_mm:.0} mm）"),
        )
    });
    Ok((checks, stats))
}

/// Bodies above this count skip the pairwise contact test, which grows with the square of the count.
pub const MAX_PAIR_BODIES: usize = 48;

/// Contacts found before writing. Approximate: see `mesh_geometry_checks`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContactFindings {
    /// Triangle pairs of one body without a shared vertex index (points and edges count).
    pub self_contacts: usize,
    /// Body index and approximate place (mm) of the first self contact.
    pub self_at: Option<(usize, [f64; 3])>,
    /// Triangle pairs of two different bodies (points and edges count).
    pub overlaps: usize,
    /// Body indices and approximate place (mm) of the first overlap.
    pub overlap_at: Option<(usize, usize, [f64; 3])>,
    /// True when there are too many bodies for the pairwise test, so overlaps are not known.
    pub pairs_skipped: bool,
}

/// Self contact inside each body, then contact between each pair of bodies.
/// Budget exhaustion returns an error; no partial count is reported.
pub fn contact_findings(
    bodies: &[Mesh],
    stop: &dyn Fn() -> bool,
) -> Result<ContactFindings, String> {
    let mut found = ContactFindings::default();
    for (k, body) in bodies.iter().enumerate() {
        let (count, at) = nonadjacent_contact_site(body, stop)?;
        found.self_contacts += count;
        if found.self_at.is_none()
            && let Some(p) = at
        {
            found.self_at = Some((k, p));
        }
    }
    if bodies.len() > MAX_PAIR_BODIES {
        found.pairs_skipped = true;
        return Ok(found);
    }
    for (i, a) in bodies.iter().enumerate() {
        for (offset, b) in bodies[i + 1..].iter().enumerate() {
            let (count, at) = mesh_contact_site(a, b, stop)?;
            found.overlaps += count;
            if found.overlap_at.is_none()
                && let Some(p) = at
            {
                found.overlap_at = Some((i, i + 1 + offset, p));
            }
        }
    }
    Ok(found)
}

fn place_mm(p: [f64; 3]) -> String {
    format!("({:.1}, {:.1}, {:.1}) mm 付近", p[0], p[1], p[2])
}

/// Traffic-light rows for self contact and contact between bodies. A failed or
/// skipped search is shown as not decided, never as clear.
pub fn contact_checks(bodies: &[Mesh], stop: &dyn Fn() -> bool) -> Vec<Check> {
    let found = match contact_findings(bodies, stop) {
        Ok(found) => found,
        Err(reason) => {
            return vec![check(
                Level::Warn,
                "部品の接触・重なり",
                format!(
                    "未判定です（{reason}）。形状を簡略化するか、部品を分けて確認してください。"
                ),
            )];
        }
    };
    let self_row = if found.self_contacts == 0 {
        check(
            Level::Ok,
            "部品の中で面が接触しない",
            "共有頂点のない面同士の接触は見つかりませんでした。点や辺での接触も数えます。近似判定です。",
        )
    } else {
        let at = found
            .self_at
            .map(|(k, p)| format!("部品 {}、{}", k + 1, place_mm(p)))
            .unwrap_or_default();
        check(
            Level::Warn,
            "部品の中で面が接触しない",
            format!(
                "共有頂点のない面同士の接触が {} 組あります（最初は {at}）。点や辺での接触も含みます。近似判定です。",
                found.self_contacts
            ),
        )
    };
    let pair_row = if found.pairs_skipped {
        check(
            Level::Warn,
            "部品同士が接触・重ならない",
            format!("部品が {MAX_PAIR_BODIES} 個を超えるため、部品同士の接触は未判定です。"),
        )
    } else if found.overlaps == 0 {
        check(
            Level::Ok,
            "部品同士が接触・重ならない",
            "部品同士の接触は見つかりませんでした。点や辺での接触も数えます。近似判定です。",
        )
    } else {
        let at = found
            .overlap_at
            .map(|(a, b, p)| format!("部品 {} と {}、{}", a + 1, b + 1, place_mm(p)))
            .unwrap_or_default();
        check(
            Level::Warn,
            "部品同士が接触・重ならない",
            format!(
                "部品同士の接触が {} 組あります（最初は {at}）。点や辺での接触も含みます。近似判定です。",
                found.overlaps
            ),
        )
    };
    vec![self_row, pair_row]
}

/// Refuses meshes with degenerate faces for the formats written here. Returns the triangle count.
fn ensure_writable(bodies: &[Mesh]) -> Result<usize, String> {
    let report = persistence::mesh_stats_bodies(bodies)?;
    if report.degenerate_triangles > 0 {
        return Err(format!(
            "面積が 0 の面が {} 枚あるため書き出せません。「自動修復」を試してください。",
            report.degenerate_triangles
        ));
    }
    Ok(report.triangles)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WriteSummary {
    pub files: Vec<PathBuf>,
    pub triangles: usize,
}

/// A batch can fail during replacement after some complete files were saved.
/// Preparation errors have an empty `completed`; every destination is unchanged.
#[derive(Clone, Debug, PartialEq)]
pub struct WriteFailure {
    pub completed: WriteSummary,
    pub failed_path: Option<PathBuf>,
    pub message: String,
}

impl From<String> for WriteFailure {
    fn from(message: String) -> Self {
        Self {
            completed: WriteSummary::default(),
            failed_path: None,
            message,
        }
    }
}

impl WriteFailure {
    fn at(path: &Path, message: impl Into<String>) -> Self {
        Self {
            failed_path: Some(path.to_path_buf()),
            ..Self::from(message.into())
        }
    }
}

impl std::fmt::Display for WriteFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.completed.files.is_empty() {
            writeln!(
                f,
                "書き出しを完了できませんでした。保存先は変更されていません。"
            )?;
        } else {
            writeln!(
                f,
                "書き出しが途中で停止しました。{} 個のファイル（{} 面）は保存済みです。",
                self.completed.files.len(),
                self.completed.triangles
            )?;
            for path in &self.completed.files {
                writeln!(f, "保存済み: {}", path.display())?;
            }
        }
        if let Some(path) = &self.failed_path {
            writeln!(f, "失敗した保存先: {}", path.display())?;
        }
        f.write_str(&self.message)
    }
}

impl std::error::Error for WriteFailure {}

/// Compatibility wrapper. Detailed callers can inspect which files were saved.
pub fn write_bodies(
    format: OutputFormat,
    path: &Path,
    bodies: &[Mesh],
    separate: bool,
) -> Result<WriteSummary, String> {
    write_bodies_detailed(format, path, bodies, separate).map_err(|error| error.to_string())
}

/// Prepare all split bodies before replacing any destination. Each replacement
/// is atomic; multiple replacements are not one atomic filesystem transaction.
pub fn write_bodies_detailed(
    format: OutputFormat,
    path: &Path,
    bodies: &[Mesh],
    separate: bool,
) -> Result<WriteSummary, WriteFailure> {
    write_bodies_colored(format, path, bodies, separate, false)
}

/// Same as `write_bodies_detailed`; with `color_bodies` the 3MF and PLY writers give
/// every body its own colour from `BODY_PALETTE`. STL and OBJ cannot hold colour and
/// ignore the flag.
pub fn write_bodies_colored(
    format: OutputFormat,
    path: &Path,
    bodies: &[Mesh],
    separate: bool,
    color_bodies: bool,
) -> Result<WriteSummary, WriteFailure> {
    write_bodies_inner(format, path, bodies, separate, color_bodies, None)
}

/// Writes like `write_bodies_colored`, but only when every destination still
/// matches the caller's approved `expected` state. `expected` must list every
/// planned destination in target order, including `DestinationState::Missing`
/// for targets that did not exist when approved. Single-file exports also use
/// the staged commit path so the baseline is checked before publication.
///
/// This narrows the gap between approval and writing; it is not an OS-level
/// compare-and-swap, so a non-cooperating writer can still change a destination
/// between the final check and publication.
pub fn write_bodies_colored_checked(
    format: OutputFormat,
    path: &Path,
    bodies: &[Mesh],
    separate: bool,
    color_bodies: bool,
    expected: &[(PathBuf, DestinationState)],
) -> Result<WriteSummary, WriteFailure> {
    write_bodies_inner(format, path, bodies, separate, color_bodies, Some(expected))
}

fn write_bodies_inner(
    format: OutputFormat,
    path: &Path,
    bodies: &[Mesh],
    separate: bool,
    color_bodies: bool,
    expected: Option<&[(PathBuf, DestinationState)]>,
) -> Result<WriteSummary, WriteFailure> {
    if bodies.is_empty() {
        return Err(WriteFailure::from(
            "書き出せる立体がありません。".to_owned(),
        ));
    }
    if separate && bodies.len() > 1 {
        let prepared = match expected {
            Some(expected) => {
                prepare_split_checked(format, path, bodies, color_bodies, Some(expected))?
            }
            None => prepare_split(format, path, bodies, color_bodies)?,
        };
        commit_prepared(prepared)
    } else if let Some(expected) = expected {
        // Checked single-file writes use the same staged commit path as split
        // writes, so the approved baseline is checked before publication.
        commit_prepared(vec![prepare_single(
            format,
            path,
            bodies,
            color_bodies,
            expected,
        )?])
    } else {
        // The existing single-file writers already validate, flush and replace
        // atomically; an additional staging pass would provide no extra safety.
        let triangles = write_file(format, path, bodies, color_bodies, 0)
            .map_err(|message| WriteFailure::at(path, message))?;
        Ok(WriteSummary {
            files: vec![path.to_path_buf()],
            triangles,
        })
    }
}

fn export_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

// Publishes a completed stage without replacing an existing destination.
// Windows uses MoveFileExW with flags 0 (no replace and no copy-to-another-volume
// fallback); actual exFAT/USB support is not verified until tested on a real
// volume. Other platforms retain hard-link publication: filesystems without
// hard links are refused, and no Unix FFI or replacing fallback is used here.
#[cfg(windows)]
fn publication_wide_path(path: &Path) -> std::io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;

    let name = path.file_name().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "書き出し先のファイル名を指定してください。",
        )
    })?;
    // canonicalize() returns a verbatim absolute path on Windows, handling
    // relative parents, Unicode and paths beyond MAX_PATH for MoveFileExW.
    let parent = fs::canonicalize(export_parent(path))?;
    let mut wide: Vec<u16> = parent.join(name).as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "path contains a NUL character",
        ));
    }
    wide.push(0);
    Ok(wide)
}

#[cfg(windows)]
fn publish_new_no_replace(stage: &Path, destination: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS},
        Storage::FileSystem::MoveFileExW,
    };

    let source = publication_wide_path(stage)?;
    let target = publication_wide_path(destination)?;
    // SAFETY: both buffers are live, NUL-terminated UTF-16 strings and Win32
    // does not retain their pointers after this synchronous call. Flags 0 omit
    // MOVEFILE_REPLACE_EXISTING and MOVEFILE_COPY_ALLOWED.
    let moved = unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), 0) };
    if moved != 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if matches!(
        error.raw_os_error(),
        Some(code) if code == ERROR_FILE_EXISTS as i32 || code == ERROR_ALREADY_EXISTS as i32
    ) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            error,
        ));
    }
    Err(error)
}

#[cfg(not(windows))]
fn publish_new_no_replace(stage: &Path, destination: &Path) -> std::io::Result<()> {
    // Explicit limitation: outside Windows, no-replace publication still
    // requires hard links and fails closed on filesystems without them.
    fs::hard_link(stage, destination)
}

// Match the single-file persistence writer's refusal of read-only, non-regular
// and symbolic-link targets. Remember the observed state across staging so
// that a newly created or visibly changed destination is not silently replaced.
/// Observed state of one geometry export destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DestinationState {
    Missing,
    Existing {
        len: u64,
        modified: SystemTime,
        created: Option<SystemTime>,
        #[cfg(unix)]
        device: u64,
        #[cfg(unix)]
        inode: u64,
    },
}

/// Reads the current destination state using the same checks as export writes.
pub fn inspect_destination(path: &Path) -> Result<DestinationState, String> {
    if path.file_name().is_none() {
        return Err("保存先のファイル名を指定してください。".into());
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.file_type().is_file() {
                return Err("保存先には通常のファイル名を指定してください。".into());
            }
            if metadata.permissions().readonly() {
                return Err("保存先は読み取り専用です。別名で保存してください。".into());
            }
            let modified = metadata
                .modified()
                .map_err(|error| format!("保存先の更新日時を確認できませんでした: {error}"))?;
            #[cfg(unix)]
            use std::os::unix::fs::MetadataExt;
            Ok(DestinationState::Existing {
                len: metadata.len(),
                modified,
                created: metadata.created().ok(),
                #[cfg(unix)]
                device: metadata.dev(),
                #[cfg(unix)]
                inode: metadata.ino(),
            })
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(DestinationState::Missing),
        Err(error) => Err(format!("保存先を確認できませんでした: {error}")),
    }
}

struct PreparedOutput {
    destination: PathBuf,
    original: DestinationState,
    stage: PathBuf,
    triangles: usize,
    committed: bool,
}

impl PreparedOutput {
    fn reserve(destination: PathBuf, original: DestinationState) -> Result<Self, String> {
        let parent = export_parent(&destination);
        for _ in 0..32 {
            let sequence = EXPORT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let stage = parent.join(format!(
                ".morphlet-export-{}-{sequence}.stage",
                std::process::id()
            ));
            // A user may choose any name, including our temporary-name pattern.
            if stage.file_name() == destination.file_name() {
                continue;
            }
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&stage)
            {
                Ok(file) => {
                    drop(file);
                    return Ok(Self {
                        destination,
                        original,
                        stage,
                        triangles: 0,
                        committed: false,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "書き出し準備用ファイルを作成できませんでした: {error}"
                    ));
                }
            }
        }
        Err("書き出し準備用ファイルの名前を確保できませんでした。".into())
    }
}

impl Drop for PreparedOutput {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.stage);
        }
    }
}

const DESTINATION_CHANGED: &str = "書き出し先が変わりました。もう一度確認してください。";
const DESTINATION_BASELINE_MISMATCH: &str = "書き出し先の確認内容が一致しません。";

fn prepare_split(
    format: OutputFormat,
    path: &Path,
    bodies: &[Mesh],
    color_bodies: bool,
) -> Result<Vec<PreparedOutput>, WriteFailure> {
    prepare_split_checked(format, path, bodies, color_bodies, None)
}

fn prepare_split_checked(
    format: OutputFormat,
    path: &Path,
    bodies: &[Mesh],
    color_bodies: bool,
    expected: Option<&[(PathBuf, DestinationState)]>,
) -> Result<Vec<PreparedOutput>, WriteFailure> {
    let targets: Vec<_> = (0..bodies.len())
        .map(|index| numbered_path(path, index + 1, bodies.len()))
        .collect();
    if let Some(expected) = expected
        && (expected.len() != targets.len()
            || expected
                .iter()
                .zip(&targets)
                .any(|((expected_path, _), target)| expected_path != target))
    {
        return Err(WriteFailure::at(path, DESTINATION_BASELINE_MISMATCH));
    }
    // Reject predictable destination failures before preparing or replacing any file.
    let mut originals = Vec::with_capacity(targets.len());
    for (index, target) in targets.iter().enumerate() {
        if !export_parent(target).is_dir() {
            return Err(WriteFailure::at(
                target,
                "保存先のフォルダーが見つかりません。",
            ));
        }
        let original =
            inspect_destination(target).map_err(|message| WriteFailure::at(target, message))?;
        if let Some(expected) = expected
            && original != expected[index].1
        {
            return Err(WriteFailure::at(target, DESTINATION_CHANGED));
        }
        originals.push(original);
    }
    let mut prepared = Vec::with_capacity(bodies.len());
    let mut triangles = 0usize;
    for (index, ((target, original), body)) in
        targets.into_iter().zip(originals).zip(bodies).enumerate()
    {
        let mut output = PreparedOutput::reserve(target.clone(), original)
            .map_err(|message| WriteFailure::at(&target, message))?;
        // Reuse the exact writer/validator for each format. It finishes its
        // atomic write to our owned stage, leaving all destinations untouched.
        output.triangles = write_file(
            format,
            &output.stage,
            std::slice::from_ref(body),
            color_bodies,
            index,
        )
        .map_err(|message| WriteFailure::at(&target, message))?;
        triangles = triangles
            .checked_add(output.triangles)
            .ok_or_else(|| WriteFailure::at(&target, "合計の面数が大きすぎます。"))?;
        prepared.push(output);
    }
    Ok(prepared)
}

fn prepare_single(
    format: OutputFormat,
    path: &Path,
    bodies: &[Mesh],
    color_bodies: bool,
    expected: &[(PathBuf, DestinationState)],
) -> Result<PreparedOutput, WriteFailure> {
    let expected_state = match expected {
        [(target, state)] if target.as_path() == path => state,
        _ => return Err(WriteFailure::at(path, DESTINATION_BASELINE_MISMATCH)),
    };
    if !export_parent(path).is_dir() {
        return Err(WriteFailure::at(
            path,
            "保存先のフォルダーが見つかりません。",
        ));
    }
    let original = inspect_destination(path).map_err(|message| WriteFailure::at(path, message))?;
    if original != *expected_state {
        return Err(WriteFailure::at(path, DESTINATION_CHANGED));
    }
    let mut output = PreparedOutput::reserve(path.to_path_buf(), original)
        .map_err(|message| WriteFailure::at(path, message))?;
    output.triangles = write_file(format, &output.stage, bodies, color_bodies, 0)
        .map_err(|message| WriteFailure::at(path, message))?;
    Ok(output)
}

fn commit_prepared(prepared: Vec<PreparedOutput>) -> Result<WriteSummary, WriteFailure> {
    let mut completed = WriteSummary::default();
    for mut output in prepared {
        // Recheck immediately before publication. This is not a filesystem
        // compare-and-swap for existing files: a non-cooperating writer can
        // still change an existing target between the check and rename.
        let current = inspect_destination(&output.destination);
        let publication = match current {
            Ok(state) if state == output.original => match state {
                DestinationState::Missing => {
                    // Publish completed bytes without clobbering a file that
                    // appeared after the check. Windows uses MoveFileExW
                    // without replace; other platforms retain hard-link
                    // publication and refuse unsupported filesystems.
                    let published = publish_new_no_replace(&output.stage, &output.destination);
                    #[cfg(windows)]
                    let published = published.map(|()| {
                        // MoveFileExW moved the stage; Drop must not remove it.
                        output.committed = true;
                    });
                    published.map_err(|error| {
                        format!(
                            "新しい保存先を安全に確定できませんでした。既存ファイルとの競合、権限、またはファイルシステムを確認してください: {error}"
                        )
                    })
                    // On other platforms Drop removes only our staging link;
                    // the destination retains the already flushed bytes.
                }
                DestinationState::Existing { .. } => {
                    // Never unlink the destination before attempting rename.
                    fs::rename(&output.stage, &output.destination)
                        .map(|()| output.committed = true)
                        .map_err(|error| {
                            format!(
                                "保存先を更新できませんでした。別のアプリで開いていないか確認してください: {error}"
                            )
                        })
                }
            },
            Ok(_) => Err("書き出し準備中に保存先が変更されました。再度確認してください。".into()),
            Err(message) => Err(message),
        };
        if let Err(message) = publication {
            return Err(WriteFailure {
                completed,
                failed_path: Some(output.destination.clone()),
                message,
            });
        }
        #[cfg(unix)]
        if let Ok(directory) = fs::File::open(export_parent(&output.destination)) {
            let _ = directory.sync_all();
        }
        completed.triangles += output.triangles;
        completed.files.push(output.destination.clone());
    }
    Ok(completed)
}

fn write_file(
    format: OutputFormat,
    path: &Path,
    bodies: &[Mesh],
    color_bodies: bool,
    ply_palette_start: usize,
) -> Result<usize, String> {
    match format {
        OutputFormat::StlBinary => {
            persistence::export_stl_bodies(path, bodies).map(|r| r.triangles)
        }
        OutputFormat::Obj => persistence::export_obj_bodies(path, bodies).map(|r| r.triangles),
        OutputFormat::StlAscii => {
            let triangles = ensure_writable(bodies)?;
            write_ascii(path, bodies)?;
            Ok(triangles)
        }
        OutputFormat::ThreeMf => {
            // Validate everything first, then stream the package straight into
            // the staged file: no whole-model string or archive copy in memory.
            let triangles = validate_3mf(bodies)?;
            persistence::atomic_write(path, |file| {
                write_3mf_package(file, bodies, color_bodies, ply_palette_start)
            })?;
            Ok(triangles)
        }
        OutputFormat::Ply => {
            let (bytes, triangles) = encode_ply_at(bodies, color_bodies, ply_palette_start)?;
            persistence::atomic_write(path, |file| file.write_all(&bytes))?;
            Ok(triangles)
        }
        OutputFormat::Gltf | OutputFormat::Glb => {
            let triangles = ensure_writable(bodies)?;
            let document = crate::gltf_io::Document::from_meshes(bodies, &|| false)?;
            let bytes = if format == OutputFormat::Glb {
                document.encode_glb()?
            } else {
                document.encode_gltf()?
            };
            persistence::atomic_write(path, |file| file.write_all(&bytes))?;
            Ok(triangles)
        }
    }
}

fn write_ascii(path: &Path, bodies: &[Mesh]) -> Result<(), String> {
    persistence::atomic_write(path, |file| {
        writeln!(file, "solid NODES")?;
        for body in bodies {
            for &t in &body.triangles {
                let Some((a, b, c)) = tri_points(body, t) else {
                    continue;
                };
                let n = unit(cross(sub(b, a), sub(c, a)));
                writeln!(file, "  facet normal {:e} {:e} {:e}", n[0], n[1], n[2])?;
                writeln!(file, "    outer loop")?;
                for p in [a, b, c] {
                    writeln!(file, "      vertex {:e} {:e} {:e}", p[0], p[1], p[2])?;
                }
                writeln!(file, "    endloop")?;
                writeln!(file, "  endfacet")?;
            }
        }
        writeln!(file, "endsolid NODES")
    })
}

const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\n</Types>\n";
const RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n</Relationships>\n";

/// Builds an experimental 3MF package with one model object per input mesh.
/// A mesh containing nested shells remains a single object. This does not detect
/// shell nesting, self-intersection or geometric overlap between model objects.
pub fn encode_3mf(bodies: &[Mesh]) -> Result<Vec<u8>, String> {
    encode_3mf_inner(bodies, false, 0)
}

/// Fixed colours (R, G, B) given to bodies in order, repeating after the last one.
pub const BODY_PALETTE: [[u8; 3]; 8] = [
    [0xE6, 0x4B, 0x35],
    [0x4D, 0xBB, 0xD5],
    [0x00, 0xA0, 0x87],
    [0xF3, 0x9B, 0x7F],
    [0x3C, 0x54, 0x88],
    [0x84, 0x91, 0xB4],
    [0xB0, 0x9C, 0x85],
    [0x7E, 0x61, 0x48],
];

/// Like `encode_3mf`, but every object is named (`NODES_n`) and refers to a
/// `basematerials` colour from `BODY_PALETTE`. This is the plain 3MF core material
/// extension; it is not Bambu Studio's own project format (no filament slots).
/// Whether a slicer maps these colours to filaments has not been checked on a real
/// printer or slicer.
pub fn encode_3mf_colored(bodies: &[Mesh]) -> Result<Vec<u8>, String> {
    encode_3mf_inner(bodies, true, 0)
}

fn encode_3mf_inner(
    bodies: &[Mesh],
    colored: bool,
    palette_start: usize,
) -> Result<Vec<u8>, String> {
    validate_3mf(bodies)?;
    let mut out = Cursor::new(Vec::new());
    write_3mf_package(&mut out, bodies, colored, palette_start).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// Every check runs before the first byte is written, so a refused model never
/// reaches the destination. Returns the triangle count.
fn validate_3mf(bodies: &[Mesh]) -> Result<usize, String> {
    if bodies.is_empty() {
        return Err("3MFに書き出せるモデルがありません。".into());
    }
    let triangles = ensure_writable(bodies)?;
    // 3MF text keeps binary64 digits, but slicers (lib3mf, PrusaSlicer,
    // Bambu Studio) store vertices as float32: refuse faces that collapse
    // there, exactly as the binary STL writer does.
    persistence::ensure_float32_precision(bodies)?;
    for (index, body) in bodies.iter().enumerate() {
        let id = index + 1;
        // The model object requires indexed, consistently oriented manifold
        // triangles. An independent cavity shell must not become a model object.
        // No assertion of exact solid validity is made by this check.
        let volume = crate::mesh_fabrication::signed_volume(body, &|| false)
            .map_err(|e| format!("3MF オブジェクト {id}: {e}"))?;
        if volume <= 0. {
            return Err(format!(
                "3MF オブジェクト {id} の体積が正ではありません。内側の殻を別オブジェクトにせず、面方向を確認してください。"
            ));
        }
    }
    Ok(triangles)
}

/// Writes the stored ZIP package. The model entry is streamed and its CRC and
/// size are patched into the local header afterwards.
fn write_3mf_package<W: Write + Seek>(
    out: &mut W,
    bodies: &[Mesh],
    colored: bool,
    palette_start: usize,
) -> std::io::Result<()> {
    let mut zip = ZipStream::start(out)?;
    zip.entry("[Content_Types].xml", |w| {
        w.write_all(CONTENT_TYPES.as_bytes())
    })?;
    zip.entry("_rels/.rels", |w| w.write_all(RELS.as_bytes()))?;
    zip.entry("3D/3dmodel.model", |w| {
        write_3mf_model(w, bodies, colored, palette_start)
    })?;
    zip.finish()
}

fn write_3mf_model(
    model: &mut dyn Write,
    bodies: &[Mesh],
    colored: bool,
    palette_start: usize,
) -> std::io::Result<()> {
    model.write_all(
        b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xml:lang=\"ja-JP\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n <resources>\n",
    )?;
    // Resource ids: objects use 1..=n, the colour table uses n+1.
    let material_id = bodies.len() + 1;
    if colored {
        writeln!(model, "  <basematerials id=\"{material_id}\">")?;
        let colors = BODY_PALETTE
            .iter()
            .cycle()
            .skip(palette_start % BODY_PALETTE.len());
        for (index, [r, g, b]) in colors.take(bodies.len()).enumerate() {
            writeln!(
                model,
                "   <base name=\"NODES_{}\" displaycolor=\"#{r:02X}{g:02X}{b:02X}\"/>",
                index + 1
            )?;
        }
        model.write_all(b"  </basematerials>\n")?;
    }
    for (index, body) in bodies.iter().enumerate() {
        let id = index + 1;
        if colored {
            writeln!(
                model,
                "  <object id=\"{id}\" name=\"NODES_{id}\" type=\"model\" pid=\"{material_id}\" pindex=\"{index}\">\n   <mesh>\n    <vertices>"
            )?;
        } else {
            writeln!(
                model,
                "  <object id=\"{id}\" type=\"model\">\n   <mesh>\n    <vertices>"
            )?;
        }
        // Rust's shortest round-trip representation avoids 6-decimal rounding
        // that could collapse close vertices. Coordinates are checked beforehand.
        for p in &body.vertices {
            writeln!(
                model,
                "     <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>",
                p[0], p[1], p[2]
            )?;
        }
        model.write_all(b"    </vertices>\n    <triangles>\n")?;
        for t in &body.triangles {
            writeln!(
                model,
                "     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>",
                t[0], t[1], t[2]
            )?;
        }
        model.write_all(b"    </triangles>\n   </mesh>\n  </object>\n")?;
    }
    model.write_all(b" </resources>\n <build>\n")?;
    for id in 1..=bodies.len() {
        writeln!(model, "  <item objectid=\"{id}\"/>")?;
    }
    model.write_all(b" </build>\n</model>\n")
}

/// Binary little-endian PLY, millimetres, `double` coordinates. With `color_bodies`
/// each vertex carries the body's `BODY_PALETTE` colour as `red green blue` (uchar).
/// Bodies are written one after another; vertices are not merged between bodies.
pub fn encode_ply(bodies: &[Mesh], color_bodies: bool) -> Result<Vec<u8>, String> {
    encode_ply_at(bodies, color_bodies, 0).map(|(bytes, _)| bytes)
}

fn encode_ply_at(
    bodies: &[Mesh],
    color_bodies: bool,
    palette_start: usize,
) -> Result<(Vec<u8>, usize), String> {
    let (vertex_total, face_total) = persistence::indexed_mesh_export_counts(bodies)?;
    if u32::try_from(vertex_total).is_err() || u32::try_from(face_total).is_err() {
        return Err("PLY に書ける頂点・面の数を超えました。".into());
    }
    let mut out = Vec::with_capacity(256 + vertex_total * 27 + face_total * 13);
    out.extend_from_slice(
        b"ply\nformat binary_little_endian 1.0\ncomment NODES; units: millimeters\n",
    );
    out.extend_from_slice(format!("element vertex {vertex_total}\n").as_bytes());
    out.extend_from_slice(b"property double x\nproperty double y\nproperty double z\n");
    if color_bodies {
        out.extend_from_slice(b"property uchar red\nproperty uchar green\nproperty uchar blue\n");
    }
    out.extend_from_slice(format!("element face {face_total}\n").as_bytes());
    out.extend_from_slice(b"property list uchar uint vertex_indices\nend_header\n");
    let colors = BODY_PALETTE
        .iter()
        .cycle()
        .skip(palette_start % BODY_PALETTE.len());
    for (body, color) in bodies.iter().zip(colors) {
        for p in &body.vertices {
            for c in p {
                out.extend_from_slice(&c.to_le_bytes());
            }
            if color_bodies {
                out.extend_from_slice(color);
            }
        }
    }
    let mut offset = 0u32;
    for body in bodies {
        for t in &body.triangles {
            out.push(3);
            for &v in t {
                let global = v.checked_add(offset).ok_or("頂点番号が大きすぎます。")?;
                out.extend_from_slice(&global.to_le_bytes());
            }
        }
        let count = u32::try_from(body.vertices.len()).map_err(|_| "頂点が多すぎます。")?;
        offset = offset.checked_add(count).ok_or("頂点が多すぎます。")?;
    }
    Ok((out, face_total))
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        crc = CRC_TABLE[((crc ^ u32::from(byte)) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc
}

pub fn crc32(data: &[u8]) -> u32 {
    !crc32_update(0xFFFF_FFFF, data)
}

fn too_big() -> std::io::Error {
    std::io::Error::other("ファイルが大きすぎます。")
}

/// Passes bytes through while tracking their CRC-32 and length.
struct CrcCounter<'a> {
    inner: &'a mut dyn Write,
    crc: u32,
    len: u64,
}

impl Write for CrcCounter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.crc = crc32_update(self.crc, &buf[..written]);
        self.len += written as u64;
        Ok(written)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// A ZIP archive of stored (uncompressed) entries written in one pass: each
/// local header is written with a zero CRC and size, the data is streamed, then
/// the header is patched. Plain (non-streaming) headers keep every reader happy.
struct ZipStream<'a, W: Write + Seek> {
    out: &'a mut W,
    base: u64,
    central: Vec<u8>,
    count: u16,
}

impl<'a, W: Write + Seek> ZipStream<'a, W> {
    const DOS_TIME: u16 = 0;
    const DOS_DATE: u16 = 0x0021; // 1980-01-01

    fn start(out: &'a mut W) -> std::io::Result<Self> {
        let base = out.stream_position()?;
        Ok(Self {
            out,
            base,
            central: Vec::new(),
            count: 0,
        })
    }

    fn position(&mut self) -> std::io::Result<u32> {
        let at = self.out.stream_position()? - self.base;
        u32::try_from(at).map_err(|_| too_big())
    }

    fn entry(
        &mut self,
        name: &str,
        data: impl FnOnce(&mut dyn Write) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        let offset = self.position()?;
        let name_len = u16::try_from(name.len()).map_err(|_| too_big())?;
        self.count = self.count.checked_add(1).ok_or_else(too_big)?;
        let mut header = Vec::with_capacity(30 + name.len());
        for (value, wide) in [
            (0x0403_4b50, true),
            (20, false),
            (0, false),
            (0, false),
            (u32::from(Self::DOS_TIME), false),
            (u32::from(Self::DOS_DATE), false),
            (0, true), // CRC-32, patched below
            (0, true), // compressed size, patched below
            (0, true), // size, patched below
            (u32::from(name_len), false),
            (0, false),
        ] {
            push_le(&mut header, value, wide);
        }
        header.extend_from_slice(name.as_bytes());
        self.out.write_all(&header)?;
        let mut counter = CrcCounter {
            inner: &mut *self.out,
            crc: 0xFFFF_FFFF,
            len: 0,
        };
        data(&mut counter)?;
        let (crc, len) = (!counter.crc, counter.len);
        let size = u32::try_from(len).map_err(|_| too_big())?;
        let end = self.out.stream_position()?;
        let mut patch = [0u8; 12];
        patch[..4].copy_from_slice(&crc.to_le_bytes());
        patch[4..8].copy_from_slice(&size.to_le_bytes());
        patch[8..].copy_from_slice(&size.to_le_bytes());
        self.out
            .seek(SeekFrom::Start(self.base + u64::from(offset) + 14))?;
        self.out.write_all(&patch)?;
        self.out.seek(SeekFrom::Start(end))?;
        for (value, wide) in [
            (0x0201_4b50, true),
            (20, false),
            (20, false),
            (0, false),
            (0, false),
            (u32::from(Self::DOS_TIME), false),
            (u32::from(Self::DOS_DATE), false),
            (crc, true),
            (size, true),
            (size, true),
            (u32::from(name_len), false),
            (0, false),
            (0, false),
            (0, false),
            (0, false),
            (0, true),
            (offset, true),
        ] {
            push_le(&mut self.central, value, wide);
        }
        self.central.extend_from_slice(name.as_bytes());
        Ok(())
    }

    fn finish(mut self) -> std::io::Result<()> {
        let cd_offset = self.position()?;
        let cd_size = u32::try_from(self.central.len()).map_err(|_| too_big())?;
        self.out.write_all(&self.central)?;
        let mut end = Vec::with_capacity(22);
        for (value, wide) in [
            (0x0605_4b50, true),
            (0, false),
            (0, false),
            (u32::from(self.count), false),
            (u32::from(self.count), false),
            (cd_size, true),
            (cd_offset, true),
            (0, false),
        ] {
            push_le(&mut end, value, wide);
        }
        self.out.write_all(&end)
    }
}

fn push_le(out: &mut Vec<u8>, value: u32, wide: bool) {
    if wide {
        out.extend_from_slice(&value.to_le_bytes());
    } else {
        out.extend_from_slice(&(value as u16).to_le_bytes());
    }
}

/// A ZIP archive with stored (uncompressed) entries, written by hand.
pub fn zip_stored(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    let mut zip = ZipStream::start(&mut out).map_err(|e| e.to_string())?;
    for &(name, data) in entries {
        zip.entry(name, |w| w.write_all(data))
            .map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// Name for one of several split files: `base_01.stl`. Unchanged when there is only one file.
pub fn numbered_path(base: &Path, index: usize, total: usize) -> PathBuf {
    if total <= 1 {
        return base.to_path_buf();
    }
    let stem = base
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "model".into());
    let name = match base.extension() {
        Some(ext) => format!("{stem}_{index:02}.{}", ext.to_string_lossy()),
        None => format!("{stem}_{index:02}"),
    };
    base.with_file_name(name)
}

/// Japan Standard Time, `YYYYMMDD-HHMM`. The time zone is fixed to JST on purpose.
pub fn timestamp_jst(now: SystemTime) -> String {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + JST_OFFSET_SECS;
    let days = seconds.div_euclid(86_400);
    let minutes = seconds.rem_euclid(86_400) / 60;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}",
        minutes / 60,
        minutes % 60
    )
}

/// Days since 1970-01-01 to (year, month, day). Proleptic Gregorian calendar.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `<base>_<YYYYMMDD-HHMM>.<ext>`, e.g. `花器_20261126-2130.stl`.
pub fn default_file_name(base: &str, format: OutputFormat, now: SystemTime) -> String {
    format!("{base}_{}.{}", timestamp_jst(now), format.extension())
}

/// Install locations checked on Windows, in order. Only existing files are used.
pub fn slicer_candidates() -> Vec<PathBuf> {
    let program_files = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    vec![
        program_files.join("Bambu Studio").join("bambu-studio.exe"),
        program_files.join("OrcaSlicer").join("orca-slicer.exe"),
        program_files
            .join("Prusa3D")
            .join("PrusaSlicer")
            .join("prusa-slicer.exe"),
    ]
}

pub fn detect_slicer() -> Option<PathBuf> {
    slicer_candidates().into_iter().find(|p| p.is_file())
}

/// The program is run directly with the file as its only argument. No shell is involved.
pub fn slicer_command(exe: &Path, file: &Path) -> Command {
    let mut command = Command::new(exe);
    command.arg(file);
    command
}

pub fn launch_slicer(exe: &Path, file: &Path) -> Result<(), String> {
    if !exe.is_file() {
        return Err("スライサーの exe が見つかりません。選び直してください。".into());
    }
    if !file.is_file() {
        return Err("書き出したファイルが見つかりません。もう一度書き出してください。".into());
    }
    slicer_command(exe, file)
        .spawn()
        .map(|_child| ())
        .map_err(|e| format!("スライサーを起動できませんでした: {e}"))
}

pub fn config_path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    };
    base.map(|dir| dir.join("NODES").join("stl_export.json"))
}

pub fn load_stored(path: &Path) -> StoredSettings {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_stored(path: &Path, settings: &StoredSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("設定フォルダーを作成できませんでした: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(settings)
        .map_err(|e| format!("設定を保存形式に変換できませんでした: {e}"))?;
    persistence::atomic_write(path, |file| file.write_all(&bytes))
}

#[cfg(test)]
mod batch_commit_tests {
    use super::*;

    #[cfg(windows)]
    struct WindowsTempDirectory(PathBuf);

    #[cfg(windows)]
    impl WindowsTempDirectory {
        fn new(case: &str) -> Self {
            loop {
                let sequence = EXPORT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir().join(format!(
                    "nodes-export-windows-{case}-{}-{sequence}",
                    std::process::id()
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("fixture directory: {error}"),
                }
            }
        }
    }

    #[cfg(windows)]
    impl Drop for WindowsTempDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn failed_replacement_reports_completed_files_and_cleans_uncommitted_stages() {
        struct TemporaryDirectory(PathBuf);
        impl Drop for TemporaryDirectory {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let sequence = EXPORT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temp = TemporaryDirectory(std::env::temp_dir().join(format!(
            "nodes-export-commit-{}-{sequence}",
            std::process::id()
        )));
        fs::create_dir_all(&temp.0).unwrap();
        let base = temp.0.join("parts.stl");
        let targets: Vec<_> = (1..=3)
            .map(|index| numbered_path(&base, index, 3))
            .collect();
        for target in &targets {
            fs::write(target, b"EXISTING").unwrap();
        }
        let mesh = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        };
        let prepared = prepare_split(
            OutputFormat::StlBinary,
            &base,
            &[mesh.clone(), mesh.clone(), mesh],
            false,
        )
        .unwrap();
        for target in &targets {
            assert_eq!(fs::read(target).unwrap(), b"EXISTING");
        }
        // A real filesystem change between preparation and replacement must
        // produce a partial result, without a timing race or injected mock.
        fs::remove_file(&targets[1]).unwrap();
        fs::create_dir(&targets[1]).unwrap();
        let failure = commit_prepared(prepared).unwrap_err();
        assert_eq!(failure.completed.files, vec![targets[0].clone()]);
        assert_eq!(failure.completed.triangles, 4);
        assert_eq!(failure.failed_path.as_ref(), Some(&targets[1]));
        assert!(
            failure
                .to_string()
                .contains("1 個のファイル（4 面）は保存済み")
        );
        assert_ne!(fs::read(&targets[0]).unwrap(), b"EXISTING");
        assert!(targets[1].is_dir());
        assert_eq!(fs::read(&targets[2]).unwrap(), b"EXISTING");
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 3);
    }

    // Every fault is deterministic: no timing sleeps or administrator rights.
    struct FaultFixture {
        root: PathBuf,
        base: PathBuf,
        source: PathBuf,
        targets: Vec<PathBuf>,
        bodies: Vec<Mesh>,
    }

    impl FaultFixture {
        fn new() -> Self {
            let root = loop {
                let sequence = EXPORT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir().join(format!(
                    "nodes-export-fault-{}-{sequence}",
                    std::process::id()
                ));
                match fs::create_dir(&path) {
                    Ok(()) => break path,
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("fixture directory: {error}"),
                }
            };
            let base = root.join("parts.stl");
            let source = root.join("original.morph");
            fs::write(&source, b"SOURCE PROJECT SENTINEL").unwrap();
            let targets = (1..=3)
                .map(|index| numbered_path(&base, index, 3))
                .collect();
            let mesh = Mesh {
                vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
            };
            Self {
                root,
                base,
                source,
                targets,
                bodies: vec![mesh; 3],
            }
        }

        fn prepare(&self) -> Result<Vec<PreparedOutput>, WriteFailure> {
            prepare_split(OutputFormat::StlBinary, &self.base, &self.bodies, false)
        }

        fn assert_source_and_no_stages(&self) {
            assert_eq!(fs::read(&self.source).unwrap(), b"SOURCE PROJECT SENTINEL");
            for entry in fs::read_dir(&self.root).unwrap() {
                let path = entry.unwrap().path();
                assert!(
                    path == self.source || self.targets.contains(&path) || path == self.base,
                    "unexpected staging file: {}",
                    path.display()
                );
            }
            for body in &self.bodies {
                assert_eq!(
                    body.vertices,
                    vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]
                );
                assert_eq!(
                    body.triangles,
                    vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]]
                );
            }
        }
    }

    impl Drop for FaultFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn split_read_only_target_refuses_entire_preparation() {
        let fixture = FaultFixture::new();
        for target in &fixture.targets {
            fs::write(target, b"EXISTING").unwrap();
        }
        let target = &fixture.targets[1];
        let original = fs::metadata(target).unwrap().permissions();
        let mut read_only = original.clone();
        read_only.set_readonly(true);
        fs::set_permissions(target, read_only).unwrap();
        let result = fixture.prepare();
        fs::set_permissions(target, original).unwrap();
        let Err(error) = result else {
            panic!("read-only destination accepted");
        };
        assert!(error.completed.files.is_empty());
        assert_eq!(error.failed_path.as_ref(), Some(target));
        for target in &fixture.targets {
            assert_eq!(fs::read(target).unwrap(), b"EXISTING");
        }
        fixture.assert_source_and_no_stages();
    }

    #[test]
    fn split_late_new_destination_is_not_overwritten() {
        let fixture = FaultFixture::new();
        let prepared = fixture.prepare().unwrap();
        fs::write(&fixture.targets[1], b"CONCURRENT OUTPUT").unwrap();
        let error = commit_prepared(prepared).unwrap_err();
        assert_eq!(error.completed.files, vec![fixture.targets[0].clone()]);
        assert_eq!(error.completed.triangles, 4);
        assert_eq!(error.failed_path.as_ref(), Some(&fixture.targets[1]));
        assert_eq!(fs::read(&fixture.targets[0]).unwrap().len(), 84 + 4 * 50);
        assert_eq!(fs::read(&fixture.targets[1]).unwrap(), b"CONCURRENT OUTPUT");
        assert!(!fixture.targets[2].exists());
        fixture.assert_source_and_no_stages();
    }

    #[cfg(windows)]
    #[test]
    fn windows_no_replace_publishes_absent_unicode_destination() {
        let temp = WindowsTempDirectory::new("no-replace-absent");
        let stage = temp.0.join("staging.stage");
        let destination = temp.0.join("未作成の出力.stl");
        fs::write(&stage, b"complete staged payload").unwrap();
        publish_new_no_replace(&stage, &destination).unwrap();
        assert!(!stage.exists());
        assert_eq!(fs::read(&destination).unwrap(), b"complete staged payload");
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn windows_no_replace_preserves_existing_unicode_destination() {
        let temp = WindowsTempDirectory::new("no-replace-existing");
        let stage = temp.0.join("staging.stage");
        let destination = temp.0.join("既存の出力.stl");
        fs::write(&stage, b"new staged payload").unwrap();
        fs::write(&destination, b"approved existing bytes").unwrap();
        let error = publish_new_no_replace(&stage, &destination).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists, "{error}");
        assert_eq!(fs::read(&destination).unwrap(), b"approved existing bytes");
        assert_eq!(fs::read(&stage).unwrap(), b"new staged payload");
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn windows_no_replace_handles_relative_unicode_and_long_paths() {
        let relative = publication_wide_path(Path::new("相対出力.stl")).unwrap();
        assert_eq!(relative.last().copied(), Some(0));
        let relative = String::from_utf16(&relative[..relative.len() - 1]).unwrap();
        assert!(relative.starts_with(r"\\?\"), "{relative}");
        assert!(relative.ends_with(r"\相対出力.stl"), "{relative}");

        let temp = WindowsTempDirectory::new("no-replace-long");
        let mut parent = temp.0.clone();
        for index in 0..6 {
            parent = parent.join(format!(
                "長い保存先フォルダー_{index}_0123456789abcdefghijklmnopqrstuvwxyz"
            ));
        }
        fs::create_dir_all(&parent).unwrap();
        let stage = parent.join("staging.stage");
        let destination = parent.join("長い名前の出力.stl");
        let destination_wide = publication_wide_path(&destination).unwrap();
        assert!(
            destination_wide.len() - 1 > 260,
            "test path must exceed MAX_PATH"
        );
        fs::write(&stage, b"long path payload").unwrap();
        publish_new_no_replace(&stage, &destination).unwrap();
        assert!(!stage.exists());
        assert_eq!(fs::read(&destination).unwrap(), b"long path payload");
    }

    #[cfg(windows)]
    #[test]
    fn windows_split_commit_failure_keeps_rollback_state() {
        let temp = WindowsTempDirectory::new("no-replace-split-rollback");
        let base = temp.0.join("分割出力.stl");
        let targets: Vec<_> = (1..=3)
            .map(|index| numbered_path(&base, index, 3))
            .collect();
        let mesh = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        };
        let prepared = prepare_split(
            OutputFormat::StlBinary,
            &base,
            &[mesh.clone(), mesh.clone(), mesh],
            false,
        )
        .unwrap();
        // All three numbered targets were absent at preparation. A competing
        // file appears at the second target before publication starts.
        let competing = "競合する出力".as_bytes();
        fs::write(&targets[1], competing).unwrap();
        let failure = commit_prepared(prepared).unwrap_err();
        assert_eq!(failure.completed.files, vec![targets[0].clone()]);
        assert_eq!(failure.completed.triangles, 4);
        assert_eq!(failure.failed_path.as_ref(), Some(&targets[1]));
        // The first complete output stays published through MoveFileExW, the
        // collided second target is preserved, the third target was never
        // created, and both uncommitted stages were removed during unwinding.
        let first = fs::read(&targets[0]).unwrap();
        assert!(first.starts_with(b"NODES binary STL"));
        assert_eq!(first.len(), 84 + 50 * 4);
        assert_eq!(fs::read(&targets[1]).unwrap().as_slice(), competing);
        assert!(!targets[2].exists());
        assert!(!base.exists());
        let remaining: Vec<_> = fs::read_dir(&temp.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(remaining.len(), 2);
        assert!(remaining.contains(&targets[0]));
        assert!(remaining.contains(&targets[1]));
    }

    #[test]
    fn split_late_changed_existing_destination_is_not_overwritten() {
        let fixture = FaultFixture::new();
        for target in &fixture.targets {
            fs::write(target, b"OLD").unwrap();
        }
        let prepared = fixture.prepare().unwrap();
        fs::write(&fixture.targets[1], b"CHANGED CONTENT").unwrap();
        let error = commit_prepared(prepared).unwrap_err();
        assert_eq!(error.completed.files, vec![fixture.targets[0].clone()]);
        assert_eq!(error.failed_path.as_ref(), Some(&fixture.targets[1]));
        assert_eq!(fs::read(&fixture.targets[1]).unwrap(), b"CHANGED CONTENT");
        assert_eq!(fs::read(&fixture.targets[2]).unwrap(), b"OLD");
        fixture.assert_source_and_no_stages();
    }

    #[test]
    fn split_late_read_only_target_preserves_remaining_files() {
        let fixture = FaultFixture::new();
        for target in &fixture.targets {
            fs::write(target, b"EXISTING").unwrap();
        }
        let prepared = fixture.prepare().unwrap();
        let target = &fixture.targets[1];
        let original = fs::metadata(target).unwrap().permissions();
        let mut read_only = original.clone();
        read_only.set_readonly(true);
        fs::set_permissions(target, read_only).unwrap();
        let result = commit_prepared(prepared);
        fs::set_permissions(target, original).unwrap();
        let error = result.unwrap_err();
        assert_eq!(error.completed.files, vec![fixture.targets[0].clone()]);
        assert_eq!(error.failed_path.as_ref(), Some(target));
        assert_eq!(fs::read(target).unwrap(), b"EXISTING");
        assert_eq!(fs::read(&fixture.targets[2]).unwrap(), b"EXISTING");
        fixture.assert_source_and_no_stages();
    }

    #[cfg(windows)]
    #[test]
    fn split_locked_windows_destination_preserves_remaining_files() {
        use std::os::windows::fs::OpenOptionsExt;

        let fixture = FaultFixture::new();
        for target in &fixture.targets {
            fs::write(target, b"EXISTING").unwrap();
        }
        let prepared = fixture.prepare().unwrap();
        let target = &fixture.targets[1];
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(target)
            .unwrap();
        let result = commit_prepared(prepared);
        drop(lock);
        let error = result.unwrap_err();
        assert_eq!(error.completed.files, vec![fixture.targets[0].clone()]);
        assert_eq!(error.failed_path.as_ref(), Some(target));
        assert_eq!(fs::read(target).unwrap(), b"EXISTING");
        assert_eq!(fs::read(&fixture.targets[2]).unwrap(), b"EXISTING");
        fixture.assert_source_and_no_stages();
    }

    #[test]
    fn split_missing_parent_does_not_create_files_or_touch_source() {
        let fixture = FaultFixture::new();
        let missing = fixture.root.join("missing").join("parts.stl");
        let error = write_bodies_detailed(OutputFormat::StlBinary, &missing, &fixture.bodies, true)
            .unwrap_err();
        assert!(error.completed.files.is_empty());
        assert!(!missing.parent().unwrap().exists());
        fixture.assert_source_and_no_stages();
    }

    #[test]
    fn split_abandoning_prepared_batch_preserves_all_destinations() {
        let fixture = FaultFixture::new();
        fs::write(&fixture.targets[0], b"KEEP FIRST").unwrap();
        fs::write(&fixture.targets[2], b"KEEP THIRD").unwrap();
        // Models abandoning a prepared operation before its commit boundary,
        // not a new interactive cancellation mechanism.
        drop(fixture.prepare().unwrap());
        assert_eq!(fs::read(&fixture.targets[0]).unwrap(), b"KEEP FIRST");
        assert!(!fixture.targets[1].exists());
        assert_eq!(fs::read(&fixture.targets[2]).unwrap(), b"KEEP THIRD");
        fixture.assert_source_and_no_stages();
    }

    #[cfg(unix)]
    #[test]
    fn split_rejects_symlink_without_touching_its_referent() {
        let fixture = FaultFixture::new();
        std::os::unix::fs::symlink(&fixture.source, &fixture.targets[1]).unwrap();
        let Err(error) = fixture.prepare() else {
            panic!("symbolic-link destination accepted");
        };
        assert!(error.completed.files.is_empty());
        assert_eq!(error.failed_path.as_ref(), Some(&fixture.targets[1]));
        assert!(
            fs::symlink_metadata(&fixture.targets[1])
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(!fixture.targets[0].exists());
        assert!(!fixture.targets[2].exists());
        fixture.assert_source_and_no_stages();
    }
}

#[cfg(test)]
#[path = "stl_export/roundtrip_tests.rs"]
mod roundtrip_tests;
