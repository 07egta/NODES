//! Read-only, bounded manufacturing screening. Coordinates are in millimeters.
//! No result from this module certifies that a part is printable.
use crate::engine::{cancelled, cross, dot, length, sub, validate_mesh};
use crate::mesh_fabrication::{audit, signed_volume, split_islands};
use crate::mesh_geometry_checks::{
    ContactSummary, inward_face_sample, part_contact_summary, ray_triangle, self_contact_summary,
};
use crate::model::Mesh;
use crate::print_info::{fits_in_volume, is_overhang_face, mm3_to_cm3, pla_weight_g};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type Point = [f64; 3];
const MAX_PARTS: usize = 16;
const MAX_FACES: usize = 100_000;
const MAX_VERTICES: usize = 300_000;
const MAX_RAYS: usize = 4_000_000;
const MAX_LOCATIONS: usize = 128;
const MAX_SUPPORTS: usize = 128;
const CONTACT_TOL_MM: f64 = 1e-8;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub bed_mm: Point,
    pub min_wall_mm: f64,
    pub bed_tolerance_mm: f64,
    pub overhang_deg: f64,
    pub clearance_mm: f64,
    pub drain_diameter_mm: f64,
    pub support_gap_mm: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            bed_mm: [180.; 3],
            min_wall_mm: 0.8,
            bed_tolerance_mm: 0.01,
            overhang_deg: 45.,
            clearance_mm: 2.,
            drain_diameter_mm: 3.,
            support_gap_mm: 0.2,
        }
    }
}

impl Settings {
    fn validate(self) -> Result<(), String> {
        let dimensions = [
            self.bed_mm[0], self.bed_mm[1], self.bed_mm[2], self.min_wall_mm,
            self.bed_tolerance_mm, self.drain_diameter_mm,
        ];
        if dimensions.iter().any(|x| !x.is_finite() || *x <= 0. || *x > 1e6)
            || !self.overhang_deg.is_finite()
            || !(0.0..=90.0).contains(&self.overhang_deg)
            || [self.clearance_mm, self.support_gap_mm]
                .iter().any(|x| !x.is_finite() || *x < 0. || *x > 1e6)
        {
            return Err("製造検査: 寸法・角度・許容誤差が無効です。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Checked,
    Approximate,
    NotEvaluated,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Location {
    pub part: usize,
    pub face: Option<usize>,
    pub position_mm: Point,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Finding {
    pub code: String,
    pub parts: Vec<usize>,
    pub severity: Severity,
    pub status: Status,
    pub message: String,
    pub suggestion: String,
    pub metrics: Value,
    pub locations: Vec<Location>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub schema_version: u32,
    pub units: String,
    pub settings: Settings,
    pub printability_verified: bool,
    pub findings: Vec<Finding>,
}

impl Report {
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn to_text(&self) -> String {
        let mut out = String::from("製造診断 (mm) — 実機での造形可能性は未確認\n");
        for finding in &self.findings {
            out.push_str(&format!(
                "[{:?}/{:?}] {} parts={:?}: {}\n  {}\n  {}\n",
                finding.severity, finding.status, finding.code, finding.parts,
                finding.message, finding.metrics, finding.suggestion
            ));
            for location in &finding.locations {
                out.push_str(&format!(
                    "  part={} face={:?} position_mm={:?}\n",
                    location.part, location.face, location.position_mm
                ));
            }
        }
        out
    }
}

fn finding(code: &str, parts: Vec<usize>, severity: Severity, status: Status,
    message: &str, suggestion: &str, metrics: Value) -> Finding {
    Finding {
        code: code.into(), parts, severity, status, message: message.into(),
        suggestion: suggestion.into(), metrics, locations: Vec::new(),
    }
}

fn unknown(code: &str, parts: Vec<usize>, message: &str) -> Finding {
    finding(code, parts, Severity::Warning, Status::NotEvaluated, message,
        "入力または検査条件を確認し、必要に応じて外部ツールで検証してください。", Value::Null)
}

fn triangle(m: &Mesh, face: usize) -> [Point; 3] {
    m.triangles[face].map(|v| m.vertices[v as usize])
}

fn centroid(t: [Point; 3]) -> Point {
    std::array::from_fn(|i| t[0][i] / 3. + t[1][i] / 3. + t[2][i] / 3.)
}

fn normal(t: [Point; 3]) -> Point {
    cross(sub(t[1], t[0]), sub(t[2], t[0]))
}

fn bounds(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<[Point; 2], String> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for (i, face) in m.triangles.iter().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        for &v in face {
            let p = m.vertices[v as usize];
            for axis in 0..3 {
                lo[axis] = lo[axis].min(p[axis]);
                hi[axis] = hi[axis].max(p[axis]);
            }
        }
    }
    Ok([lo, hi])
}

fn contacts(ids: Vec<usize>, summary: ContactSummary, self_check: bool) -> Finding {
    let mut row = finding(if self_check { "self_contact" } else { "part_contact" },
        ids.clone(), if summary.count > 0 { Severity::Warning } else { Severity::Info },
        Status::Approximate,
        if self_check {
            "共有頂点を持たない三角形の接触検査。ゼロは自己交差なしの証明ではありません。"
        } else {
            "部品表面の接触検査。点・辺接触も警告。ゼロでも完全包含は未判定です。"
        },
        "表示位置付近の形状と部品間クリアランスを確認してください。",
        json!({"contact_pairs": summary.count, "tolerance_mm": CONTACT_TOL_MM}));
    if let Some(witness) = summary.first {
        for (i, face) in witness.faces.into_iter().enumerate() {
            row.locations.push(Location {
                part: ids[if self_check { 0 } else { i }],
                face: Some(face), position_mm: witness.position,
            });
        }
    }
    row
}

/// One inward ray per face (centroid), not the mathematical minimum thickness.
/// Reuses the existing ray/triangle predicate and keeps the global work bound.
fn wall(m: &Mesh, part: usize, cfg: Settings, stop: &dyn Fn() -> bool) -> Result<Finding, String> {
    let n = m.triangles.len();
    if n.saturating_mul(n) > MAX_RAYS {
        return Ok(unknown("wall_sample", vec![part], "面ごとの肉厚サンプルは計算上限を超えます。"));
    }
    let mut minimum = f64::INFINITY;
    let mut thin = 0;
    let mut locations = Vec::new();
    for i in 0..n {
        cancelled(stop)?;
        let (nearest, p) = match inward_face_sample(m, i, stop) {
            Ok(result) => result,
            Err(error) => {
                cancelled(stop)?;
                return Ok(unknown("wall_sample", vec![part], &error));
            }
        };
        minimum = minimum.min(nearest);
        if nearest < cfg.min_wall_mm {
            thin += 1;
            if locations.len() < MAX_LOCATIONS {
                locations.push(Location { part, face: Some(i), position_mm: p });
            }
        }
    }
    let mut row = finding("wall_sample", vec![part],
        if thin > 0 { Severity::Warning } else { Severity::Info }, Status::Approximate,
        "全三角形の中心から内向きに測定。真の最小肉厚ではありません。",
        "薄い領域を精密CADで確認し、必要な肉厚を確保してください。",
        json!({"minimum_sample_mm": minimum, "threshold_mm": cfg.min_wall_mm,
            "sample_count": n, "thin_faces": thin, "locations_truncated": thin > locations.len()}));
    row.locations = locations;
    Ok(row)
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Orientation {
    up: Point,
    overhang_area_mm2: f64,
    bed_area_mm2: f64,
    height_mm: f64,
}

fn bed_boundary(
    m: &Mesh,
    floor: f64,
    tolerance: f64,
    stop: &dyn Fn() -> bool,
) -> Result<(Option<usize>, Option<f64>), String> {
    use std::collections::BTreeMap;
    let mut edges = BTreeMap::<(u32, u32), usize>::new();
    for (i, face) in m.triangles.iter().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        if face.iter().all(|&v| m.vertices[v as usize][2] - floor <= tolerance) {
            for k in 0..3 {
                let (a, b) = (face[k], face[(k + 1) % 3]);
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
    }
    let mut neighbors = BTreeMap::<u32, Vec<u32>>::new();
    let mut longest: f64 = 0.;
    for (i, ((a, b), count)) in edges.into_iter().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        if count == 1 {
            neighbors.entry(a).or_default().push(b);
            neighbors.entry(b).or_default().push(a);
            let d = sub(m.vertices[a as usize], m.vertices[b as usize]);
            longest = longest.max(d[0].hypot(d[1]));
        } else if count > 2 {
            return Ok((None, None));
        }
    }
    if neighbors.is_empty() || neighbors.values().any(|n| n.len() != 2) {
        return Ok((None, None));
    }
    let mut corners = 0;
    for (i, (&v, n)) in neighbors.iter().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        let a = sub(m.vertices[n[0] as usize], m.vertices[v as usize]);
        let b = sub(m.vertices[n[1] as usize], m.vertices[v as usize]);
        let scale = a[0].hypot(a[1]) * b[0].hypot(b[1]);
        if scale <= 0. {
            return Ok((None, None));
        }
        if (a[0] * b[1] - a[1] * b[0]).abs() > 1e-8 * scale
            || a[0] * b[0] + a[1] * b[1] > 0.
        {
            corners += 1;
        }
    }
    Ok((Some(corners), Some(longest)))
}

fn orientations(m: &Mesh, part: usize, b: [Point; 2], cfg: Settings,
    stop: &dyn Fn() -> bool) -> Result<Vec<Finding>, String> {
    let mut ranks = Vec::new();
    let mut locations = Vec::new();
    let mut overhang_faces = 0;
    for axis in 0..3 {
        for sign in [1., -1.] {
            let mut up = [0.; 3];
            up[axis] = sign;
            let floor = if sign > 0. { b[0][axis] } else { -b[1][axis] };
            let mut bed_area = 0.;
            let mut overhang_area = 0.;
            for i in 0..m.triangles.len() {
                if i.is_multiple_of(512) {
                    cancelled(stop)?;
                }
                let t = triangle(m, i);
                let raw = normal(t);
                let norm = length(raw);
                let z = dot(raw, up) / norm;
                if t.iter().all(|p| dot(*p, up) - floor <= cfg.bed_tolerance_mm) {
                    bed_area += 0.5 * norm * z.abs();
                } else if is_overhang_face([0., 0., z], cfg.overhang_deg) {
                    overhang_area += 0.5 * norm;
                    if axis == 2 && sign > 0. {
                        overhang_faces += 1;
                        if locations.len() < MAX_LOCATIONS {
                            locations.push(Location { part, face: Some(i), position_mm: centroid(t) });
                        }
                    }
                }
            }
            ranks.push(Orientation { up, overhang_area_mm2: overhang_area,
                bed_area_mm2: bed_area, height_mm: b[1][axis] - b[0][axis] });
        }
    }
    let current = ranks[4];
    let (corners, longest_edge) = bed_boundary(m, b[0][2], cfg.bed_tolerance_mm, stop)?;
    ranks.sort_by(|a, b| a.overhang_area_mm2.total_cmp(&b.overhang_area_mm2)
        .then(a.height_mm.total_cmp(&b.height_mm))
        .then(b.bed_area_mm2.total_cmp(&a.bed_area_mm2)));
    let mut overhang = finding("overhang", vec![part],
        if overhang_faces > 0 { Severity::Warning } else { Severity::Info }, Status::Approximate,
        "現在のZ方向、部品最下部を床とした角度検査。実際の支持材量ではありません。",
        "印刷方向や支持材をスライサーで確認してください。",
        json!({"area_mm2": current.overhang_area_mm2, "faces": overhang_faces,
            "locations_truncated": overhang_faces > locations.len()}));
    overhang.locations = locations;
    Ok(vec![
        overhang,
        finding("orientation", vec![part], Severity::Info, Status::Approximate,
            "6軸候補を張り出し面積、高さ、接地面積の順に比較。任意角度の最適解ではありません。",
            "造形範囲、強度方向、材料も確認してください。", json!({"ranked": ranks})),
        finding("warp_hint", vec![part], Severity::Info, Status::Approximate,
            "反りの目安であり予測ではありません。材料ごとに実機で確かめる必要があります。",
            "底面寸法、角、ベッド温度、ブリムを確認してください。",
            json!({"projected_bed_area_mm2": current.bed_area_mm2,
                "xy_bounding_span_mm": (b[1][0]-b[0][0]).max(b[1][1]-b[0][1]),
                "corner_count": corners, "longest_boundary_segment_mm": longest_edge})),
    ])
}

/// Candidate vertical centerlines only. No cylinder radius/collision certificate.
fn supports(m: &Mesh, part: usize, floor: f64, cfg: Settings,
    stop: &dyn Fn() -> bool) -> Result<Finding, String> {
    let n = m.triangles.len();
    let budget = (MAX_RAYS / n).min(MAX_SUPPORTS);
    let mut segments = Vec::new();
    let mut candidates = 0;
    let mut examined = 0;
    for i in 0..n {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        let t = triangle(m, i);
        let p = centroid(t);
        let raw = normal(t);
        if p[2] - floor <= cfg.bed_tolerance_mm
            || !is_overhang_face(raw.map(|x| x / length(raw)), cfg.overhang_deg)
        {
            continue;
        }
        candidates += 1;
        if examined >= budget {
            continue;
        }
        examined += 1;
        let mut bottom = floor;
        for j in 0..n {
            if j.is_multiple_of(512) {
                cancelled(stop)?;
            }
            if j != i
                && let Some(d) = ray_triangle(p, [0., 0., -1.], triangle(m, j))
            {
                bottom = bottom.max(p[2] - d);
            }
        }
        let top = p[2] - cfg.support_gap_mm;
        if top > bottom + cfg.support_gap_mm {
            segments.push(json!({"face": i, "start_mm": [p[0], p[1], bottom + cfg.support_gap_mm],
                "end_mm": [p[0], p[1], top]}));
        }
    }
    Ok(finding("support_candidates", vec![part], Severity::Info, Status::Approximate,
        "張り出し面中心から床または直下の面までの候補線。柱の半径・衝突・実機造形は未検証。",
        "スライサーで支持材を生成し、隙間と衝突を確認してください。",
        json!({"segments": segments, "candidate_faces": candidates, "examined_faces": examined,
            "truncated": examined < candidates, "gap_mm": cfg.support_gap_mm})))
}

fn cavities(m: &Mesh, part: usize, cfg: Settings, stop: &dyn Fn() -> bool) -> Result<Finding, String> {
    let shells = split_islands(m, stop)?;
    if shells.len() > MAX_PARTS {
        return Ok(unknown("cavity_candidates", vec![part], "殻の個数上限です。"));
    }
    let mut negative = Vec::new();
    let mut positive = Vec::new();
    for (i, shell) in shells.iter().enumerate() {
        cancelled(stop)?;
        let volume = signed_volume(shell, stop)?;
        let b = bounds(shell, stop)?;
        if volume < 0. {
            negative.push((i, -volume, b));
        } else if volume > 0. {
            positive.push((i, b));
        }
    }
    let mut candidates = Vec::new();
    let mut locations = Vec::new();
    let sample_limit = (MAX_RAYS / m.triangles.len() / negative.len().max(1)).min(64);
    for (shell, volume, b) in negative {
        let contains = |outer: &[Point; 2]| {
            (0..3).all(|j| b[0][j] > outer[0][j] && b[1][j] < outer[1][j])
        };
        let contained = positive.iter().any(|(_, outer)| contains(outer));
        let inner = &shells[shell];
        let count = sample_limit.min(inner.triangles.len());
        let mut best: Option<(f64, Point, Point)> = None;
        if contained {
            for k in 0..count {
                cancelled(stop)?;
                let t = triangle(inner, k * inner.triangles.len() / count);
                let p = centroid(t);
                let raw = normal(t);
                let d = raw.map(|v| -v / length(raw));
                let mut nearest = f64::INFINITY;
                let mut target = None;
                for (j, other) in shells.iter().enumerate() {
                    for face in 0..other.triangles.len() {
                        if face.is_multiple_of(512) {
                            cancelled(stop)?;
                        }
                        let u = triangle(other, face);
                        if let Some(distance) = ray_triangle(p, d, u)
                            && distance < nearest
                        {
                            nearest = distance;
                            target = Some((j, dot(normal(u), d) > 0.));
                        }
                    }
                }
                if let Some((j, true)) = target
                    && positive.iter().any(|(id, outer)| *id == j && contains(outer))
                    && best.is_none_or(|(distance, _, _)| nearest < distance)
                {
                    let q = std::array::from_fn(|i| p[i] + nearest * d[i]);
                    best = Some((nearest, p, q));
                }
            }
        }
        if let Some((_, _, q)) = best {
            locations.push(Location { part, face: None, position_mm: q });
        }
        candidates.push(json!({"shell": shell, "unsigned_volume_mm3": volume,
            "inside_positive_shell_aabb": contained, "drain_diameter_mm": cfg.drain_diameter_mm,
            "drain_position_mm": best.map(|(_, _, q)| q),
            "drain_centerline_mm": best.map(|(_, p, q)| [p, q]),
            "sampled_ray_count": if contained { count } else { 0 }}));
    }
    let mut row = finding("cavity_candidates", vec![part],
        if candidates.is_empty() { Severity::Info } else { Severity::Warning }, Status::Approximate,
        "負向きの分離殻と短い排液中心線候補。包含・穴径の衝突・排液連結は未検証。",
        "実際の穴を作る前に、空洞の連結・方向・穴径・残り肉厚を検証してください。",
        json!({"negative_shell_candidates": candidates, "drain_connectivity_verified": false}));
    row.locations = locations;
    Ok(row)
}

fn nesting(boxes: &[[Point; 2]], cfg: Settings) -> Finding {
    let mut x = 0.;
    let mut y = 0.;
    let mut row_depth: f64 = 0.;
    let mut placements = Vec::new();
    let mut skipped = Vec::new();
    for (part, b) in boxes.iter().enumerate() {
        let size = sub(b[1], b[0]);
        if (0..3).any(|axis| size[axis] > cfg.bed_mm[axis]) {
            skipped.push(part);
            continue;
        }
        if x + size[0] > cfg.bed_mm[0] {
            x = 0.;
            y += row_depth + cfg.clearance_mm;
            row_depth = 0.;
        }
        if y + size[1] > cfg.bed_mm[1] {
            skipped.push(part);
            continue;
        }
        placements.push(json!({"part": part, "translation_mm":
            [x - b[0][0], y - b[0][1], -b[0][2]], "size_mm": size}));
        x += size[0] + cfg.clearance_mm;
        row_depth = row_depth.max(size[1]);
    }
    finding("nesting", (0..boxes.len()).collect(),
        if skipped.is_empty() { Severity::Info } else { Severity::Warning }, Status::Approximate,
        "XY境界箱の保守的な棚配置候補。形状は回転・変更しません。最適配置ではありません。",
        "未配置部品や実際の余白を確認してください。",
        json!({"placements": placements, "unplaced_parts": skipped, "clearance_mm": cfg.clearance_mm}))
}

/// Returns no partial report on cancellation or invalid input. All expensive
/// per-check failures remain explicit unknowns, never successful passes.
pub fn inspect(parts: &[&Mesh], cfg: Settings, stop: &dyn Fn() -> bool) -> Result<Report, String> {
    cancelled(stop)?;
    cfg.validate()?;
    if parts.is_empty() || parts.len() > MAX_PARTS
        || parts.iter().fold(0usize, |n, m| n.saturating_add(m.triangles.len())) > MAX_FACES
        || parts.iter().fold(0usize, |n, m| n.saturating_add(m.vertices.len())) > MAX_VERTICES
    {
        return Err("製造検査: 部品・頂点・面の個数上限です。".into());
    }
    let mut rows = Vec::new();
    let mut boxes = Vec::new();
    for (part, &m) in parts.iter().enumerate() {
        cancelled(stop)?;
        validate_mesh(m, stop)?;
        if m.triangles.is_empty() {
            return Err("製造検査: 空のメッシュです。".into());
        }
        let b = bounds(m, stop)?;
        boxes.push(b);
        let topology = audit(m, stop)?;
        let closed = topology.closed_oriented();
        rows.push(finding("topology", vec![part],
            if closed { Severity::Info } else { Severity::Error }, Status::Checked,
            "インデックス位相の閉殻・面方向検査。自己交差や内部殻の妥当性は別です。",
            "開いた辺、非多様体、重複面を確認してください。",
            json!({"closed_oriented": closed, "boundary_edges": topology.boundary_edges,
                "non_manifold_edges": topology.non_manifold_edges,
                "non_manifold_vertices": topology.non_manifold_vertices,
                "orientation_conflicts": topology.orientation_conflicts,
                "duplicate_faces": topology.duplicate_faces, "degenerate_faces": topology.degenerate_faces})));
        let size = sub(b[1], b[0]);
        let fits = fits_in_volume(size, cfg.bed_mm);
        rows.push(finding("bed_fit", vec![part], if fits { Severity::Info } else { Severity::Error },
            Status::Checked, "現在の向きでの部品寸法と造形範囲。",
            "単位と造形範囲を確認してください。", json!({"size_mm": size, "fits": fits})));
        rows.push(match self_contact_summary(m, stop) {
            Ok(summary) => contacts(vec![part], summary, true),
            Err(error) => unknown("self_contact", vec![part], &error),
        });
        cancelled(stop)?;
        if closed {
            match signed_volume(m, stop) {
                Ok(volume) if volume > 0. => {
                    rows.push(finding("volume", vec![part], Severity::Info, Status::Approximate,
                        "符号付き殻体積と中実PLA重量の目安。空洞の妥当性は未確認。",
                        "材質・充填率・空洞を確認してください。",
                        json!({"signed_volume_mm3": volume, "solid_pla_g": pla_weight_g(mm3_to_cm3(volume))})));
                    rows.push(wall(m, part, cfg, stop)?);
                    rows.extend(orientations(m, part, b, cfg, stop)?);
                    rows.push(supports(m, part, b[0][2], cfg, stop)?);
                    rows.push(match cavities(m, part, cfg, stop) {
                        Ok(row) => row,
                        Err(error) => unknown("cavity_candidates", vec![part], &error),
                    });
                }
                _ => {
                    for code in ["volume", "wall_sample", "overhang", "orientation", "warp_hint",
                        "support_candidates", "cavity_candidates"] {
                        rows.push(unknown(code, vec![part], "正の符号付き体積を確定できません。"));
                    }
                }
            }
        } else {
            for code in ["volume", "wall_sample", "overhang", "orientation", "warp_hint",
                "support_candidates", "cavity_candidates"] {
                rows.push(unknown(code, vec![part], "閉じた一貫したメッシュが必要です。"));
            }
        }
        rows.push(unknown("bridge", vec![part], "層ごとの支持領域とブリッジ長は未検査です。"));
        rows.push(unknown("curved_layer", vec![part], "曲面積層のノズル衝突・経路・装置適性は未検査です。"));
    }
    for i in 0..parts.len() {
        for j in i+1..parts.len() {
            cancelled(stop)?;
            rows.push(match part_contact_summary(parts[i], parts[j], stop) {
                Ok(summary) => contacts(vec![i, j], summary, false),
                Err(error) => unknown("part_contact", vec![i, j], &error),
            });
        }
    }
    rows.push(nesting(&boxes, cfg));
    cancelled(stop)?;
    rows.sort_by_key(|r| r.severity);
    Ok(Report { schema_version: 1, units: "mm".into(), settings: cfg,
        printability_verified: false, findings: rows })
}
