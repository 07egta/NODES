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
const MAX_ORIENTATIONS: usize = 384;
const MAX_ORIENTATION_FACE_TESTS: usize = 8_000_000;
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
    pub layer_height_mm: f64,
    pub bridge_scan_spacing_mm: f64,
    pub curved_slope_limit_deg: f64,
    #[serde(default = "default_orientation_step_deg")]
    pub orientation_step_deg: u32,
}

fn default_orientation_step_deg() -> u32 {
    15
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
            layer_height_mm: 0.2,
            bridge_scan_spacing_mm: 0.5,
            curved_slope_limit_deg: 30.,
            orientation_step_deg: default_orientation_step_deg(),
        }
    }
}

impl Settings {
    fn validate(self) -> Result<(), String> {
        let dimensions = [
            self.bed_mm[0],
            self.bed_mm[1],
            self.bed_mm[2],
            self.min_wall_mm,
            self.bed_tolerance_mm,
            self.drain_diameter_mm,
            self.layer_height_mm,
            self.bridge_scan_spacing_mm,
        ];
        if dimensions
            .iter()
            .any(|x| !x.is_finite() || *x <= 0. || *x > 1e6)
            || !(5..=90).contains(&self.orientation_step_deg)
            || !self.curved_slope_limit_deg.is_finite()
            || !(0.0..=90.0).contains(&self.curved_slope_limit_deg)
            || !self.overhang_deg.is_finite()
            || !(0.0..=90.0).contains(&self.overhang_deg)
            || [self.clearance_mm, self.support_gap_mm]
                .iter()
                .any(|x| !x.is_finite() || *x < 0. || *x > 1e6)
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
                finding.severity,
                finding.status,
                finding.code,
                finding.parts,
                finding.message,
                finding.metrics,
                finding.suggestion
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

fn finding(
    code: &str,
    parts: Vec<usize>,
    severity: Severity,
    status: Status,
    message: &str,
    suggestion: &str,
    metrics: Value,
) -> Finding {
    Finding {
        code: code.into(),
        parts,
        severity,
        status,
        message: message.into(),
        suggestion: suggestion.into(),
        metrics,
        locations: Vec::new(),
    }
}

fn unknown(code: &str, parts: Vec<usize>, message: &str) -> Finding {
    finding(
        code,
        parts,
        Severity::Warning,
        Status::NotEvaluated,
        message,
        "入力または検査条件を確認し、必要に応じて外部ツールで検証してください。",
        Value::Null,
    )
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
    let mut row = finding(
        if self_check {
            "self_contact"
        } else {
            "part_contact"
        },
        ids.clone(),
        if summary.count > 0 {
            Severity::Warning
        } else {
            Severity::Info
        },
        Status::Approximate,
        if self_check {
            "共有頂点を持たない三角形の接触検査。ゼロは自己交差なしの証明ではありません。"
        } else {
            "部品表面の接触検査。点・辺接触も警告。包含候補は別項目を参照してください。"
        },
        "表示位置付近の形状と部品間クリアランスを確認してください。",
        json!({"contact_pairs": summary.count, "tolerance_mm": CONTACT_TOL_MM}),
    );
    if let Some(witness) = summary.first {
        for (i, face) in witness.faces.into_iter().enumerate() {
            row.locations.push(Location {
                part: ids[if self_check { 0 } else { i }],
                face: Some(face),
                position_mm: witness.position,
            });
        }
    }
    row
}

/// Oriented solid-angle winding at a surface witness of another mesh.
/// Requires closed topology, positive net volume and no observed surface
/// contacts. Floating-point screening, not an exact Boolean.
fn winding_at(m: &Mesh, p: Point, stop: &dyn Fn() -> bool) -> Result<f64, String> {
    let mut sum = 0.;
    let mut correction = 0.;
    for i in 0..m.triangles.len() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        let mut unit = triangle(m, i).map(|q| sub(q, p));
        for v in &mut unit {
            let norm = length(*v);
            if !norm.is_finite() || norm <= CONTACT_TOL_MM {
                return Err("包含検査: 境界に近すぎるか数値範囲外です。".into());
            }
            *v = v.map(|x| x / norm);
        }
        let [a, b, c] = unit;
        let numerator = dot(a, cross(b, c));
        let denominator = 1. + dot(a, b) + dot(b, c) + dot(c, a);
        let angle = 2. * numerator.atan2(denominator);
        let adjusted = angle - correction;
        let next = sum + adjusted;
        correction = (next - sum) - adjusted;
        sum = next;
    }
    Ok(sum / (4. * std::f64::consts::PI))
}

fn contained_witness(
    source: &Mesh,
    target: &Mesh,
    stop: &dyn Fn() -> bool,
) -> Result<Option<Point>, String> {
    let islands = split_islands(source, stop)?;
    if islands.len() > MAX_PARTS || islands.len().saturating_mul(target.triangles.len()) > MAX_RAYS
    {
        return Err("包含検査: 殻の数または作業量が上限です。".into());
    }
    let b = bounds(target, stop)?;
    let mut ambiguous = false;
    for island in islands {
        cancelled(stop)?;
        let Some(&p) = island.vertices.first() else {
            return Err("包含検査: 空の殻です。".into());
        };
        if (0..3).any(|i| p[i] < b[0][i] || p[i] > b[1][i]) {
            continue;
        }
        let winding = winding_at(target, p, stop)?;
        if (winding - 1.).abs() <= 1e-6 {
            return Ok(Some(p));
        }
        if winding.abs() > 1e-6 || !winding.is_finite() {
            ambiguous = true;
        }
    }
    if ambiguous {
        Err("包含検査: 巻き数が曖昧です。殻の向きと交差を確認してください。".into())
    } else {
        Ok(None)
    }
}

fn containment(
    parts: [&Mesh; 2],
    ids: [usize; 2],
    stop: &dyn Fn() -> bool,
) -> Result<Finding, String> {
    let mut uncertain = false;
    for i in 0..2 {
        match contained_witness(parts[i], parts[1 - i], stop) {
            Ok(Some(position_mm)) => {
                let mut row = finding(
                    "part_containment",
                    ids.to_vec(),
                    Severity::Warning,
                    Status::Approximate,
                    "表面接触がなくても、別部品の内部に殻の頂点がある候補です。",
                    "部品の包含・空洞・重複体積を精密CADで確認してください。",
                    json!({"overlap_candidate": true, "witness_part": ids[i]}),
                );
                row.locations.push(Location {
                    part: ids[i],
                    face: None,
                    position_mm,
                });
                return Ok(row);
            }
            Ok(None) => {}
            Err(_) => {
                cancelled(stop)?;
                uncertain = true;
            }
        }
    }
    if uncertain {
        return Ok(unknown(
            "part_containment",
            ids.to_vec(),
            "包含検査は数値条件または計算上限により未判定です。",
        ));
    }
    Ok(finding(
        "part_containment",
        ids.to_vec(),
        Severity::Info,
        Status::Approximate,
        "各連結殻の代表頂点の巻き数に基づく包含候補なし。厳密な非重複証明ではありません。",
        "必要に応じて精密な部品干渉検査を実施してください。",
        json!({"overlap_candidate": false}),
    ))
}

/// One inward ray per face (centroid), not the mathematical minimum thickness.
/// Reuses the existing ray/triangle predicate and keeps the global work bound.
fn wall(m: &Mesh, part: usize, cfg: Settings, stop: &dyn Fn() -> bool) -> Result<Finding, String> {
    let n = m.triangles.len();
    if n.saturating_mul(n) > MAX_RAYS {
        return Ok(unknown(
            "wall_sample",
            vec![part],
            "面ごとの肉厚サンプルは計算上限を超えます。",
        ));
    }
    let mut minimum = f64::INFINITY;
    let mut thin = 0;
    let mut samples = Vec::with_capacity(n);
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
        samples.push(nearest);
        if nearest < cfg.min_wall_mm {
            thin += 1;
            if locations.len() < MAX_LOCATIONS {
                locations.push(Location {
                    part,
                    face: Some(i),
                    position_mm: p,
                });
            }
        }
    }
    let mut row = finding(
        "wall_sample",
        vec![part],
        if thin > 0 {
            Severity::Warning
        } else {
            Severity::Info
        },
        Status::Approximate,
        "全三角形の中心から内向きに測定。真の最小肉厚ではありません。",
        "薄い領域を精密CADで確認し、必要な肉厚を確保してください。",
        json!({"minimum_sample_mm": minimum, "threshold_mm": cfg.min_wall_mm,
            "sample_count": n, "thin_faces": thin, "sample_mm_by_face": samples,
            "locations_truncated": thin > locations.len()}),
    );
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

/// Bed-contact outline: corner count, longest boundary edge and longest straight run,
/// all `None` when the contact edges do not form a clean outline.
type BedBoundary = (Option<usize>, Option<f64>, Option<f64>);

fn bed_boundary(
    m: &Mesh,
    floor: f64,
    tolerance: f64,
    stop: &dyn Fn() -> bool,
) -> Result<BedBoundary, String> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut edges = BTreeMap::<(u32, u32), usize>::new();
    for (i, face) in m.triangles.iter().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        if face
            .iter()
            .all(|&v| m.vertices[v as usize][2] - floor <= tolerance)
        {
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
            return Ok((None, None, None));
        }
    }
    if neighbors.is_empty() || neighbors.values().any(|n| n.len() != 2) {
        return Ok((None, None, None));
    }
    let mut corners = BTreeSet::new();
    for (i, (&v, n)) in neighbors.iter().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        let a = sub(m.vertices[n[0] as usize], m.vertices[v as usize]);
        let b = sub(m.vertices[n[1] as usize], m.vertices[v as usize]);
        let scale = a[0].hypot(a[1]) * b[0].hypot(b[1]);
        if scale <= 0. {
            return Ok((None, None, None));
        }
        if (a[0] * b[1] - a[1] * b[0]).abs() > 1e-8 * scale || a[0] * b[0] + a[1] * b[1] > 0. {
            corners.insert(v);
        }
    }
    // Walk each straight run in both directions. Internal triangulation
    // vertices must not shorten the reported physical boundary.
    let mut longest_run: f64 = 0.;
    let mut traversed = 0usize;
    for &start in &corners {
        for &next in &neighbors[&start] {
            let mut previous = start;
            let mut current = next;
            let mut run = 0.;
            loop {
                if traversed.is_multiple_of(512) {
                    cancelled(stop)?;
                }
                traversed += 1;
                if traversed > 2 * neighbors.len() {
                    return Ok((None, None, None));
                }
                let d = sub(m.vertices[current as usize], m.vertices[previous as usize]);
                run += d[0].hypot(d[1]);
                if corners.contains(&current) {
                    break;
                }
                let n = &neighbors[&current];
                let following = if n[0] == previous { n[1] } else { n[0] };
                previous = current;
                current = following;
            }
            longest_run = longest_run.max(run);
        }
    }
    if traversed != 2 * neighbors.len() {
        return Ok((None, None, None));
    }
    Ok((Some(corners.len()), Some(longest), Some(longest_run)))
}

/// Include the six axis directions and a bounded azimuth/elevation grid.
/// Coarsen the requested step until all directions fit the face-work budget.
fn orientation_directions(face_count: usize, requested: u32) -> (Vec<Point>, u32) {
    let max_count = (MAX_ORIENTATION_FACE_TESTS / (2 * face_count)).clamp(6, MAX_ORIENTATIONS);
    let mut step = requested;
    while step < 90 {
        let estimate = 6 + (179 / step) * (359 / step + 1);
        if estimate as usize <= max_count {
            break;
        }
        step += 1;
    }
    let mut directions = Vec::new();
    for axis in 0..3 {
        for sign in [1., -1.] {
            let mut up = [0.; 3];
            up[axis] = sign;
            directions.push(up);
        }
    }
    for elevation in ((-90 + step as i32)..90).step_by(step as usize) {
        let e = f64::from(elevation).to_radians();
        for azimuth in (0..360).step_by(step as usize) {
            let a = f64::from(azimuth).to_radians();
            let up = [e.cos() * a.cos(), e.cos() * a.sin(), e.sin()];
            if directions.iter().all(|&p| dot(p, up) < 1. - 1e-12) {
                directions.push(up);
            }
        }
    }
    (directions, step)
}

fn orientations(
    m: &Mesh,
    part: usize,
    b: [Point; 2],
    cfg: Settings,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Finding>, String> {
    let mut ranks = Vec::new();
    let mut locations = Vec::new();
    let mut overhang_faces = 0;
    let (directions, step) = orientation_directions(m.triangles.len(), cfg.orientation_step_deg);
    for (direction, up) in directions.into_iter().enumerate() {
        cancelled(stop)?;
        let mut floor = f64::INFINITY;
        let mut ceiling = f64::NEG_INFINITY;
        for (i, face) in m.triangles.iter().enumerate() {
            if i.is_multiple_of(512) {
                cancelled(stop)?;
            }
            for &v in face {
                let z = dot(m.vertices[v as usize], up);
                floor = floor.min(z);
                ceiling = ceiling.max(z);
            }
        }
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
            if t.iter()
                .all(|p| dot(*p, up) - floor <= cfg.bed_tolerance_mm)
            {
                bed_area += 0.5 * norm * z.abs();
            } else if is_overhang_face([0., 0., z], cfg.overhang_deg) {
                overhang_area += 0.5 * norm;
                if direction == 4 {
                    overhang_faces += 1;
                    if locations.len() < MAX_LOCATIONS {
                        locations.push(Location {
                            part,
                            face: Some(i),
                            position_mm: centroid(t),
                        });
                    }
                }
            }
        }
        ranks.push(Orientation {
            up,
            overhang_area_mm2: overhang_area,
            bed_area_mm2: bed_area,
            height_mm: ceiling - floor,
        });
    }
    let current = ranks[4];
    let (corners, longest_edge, longest_run) =
        bed_boundary(m, b[0][2], cfg.bed_tolerance_mm, stop)?;
    ranks.sort_by(|a, b| {
        a.overhang_area_mm2
            .total_cmp(&b.overhang_area_mm2)
            .then(a.height_mm.total_cmp(&b.height_mm))
            .then(b.bed_area_mm2.total_cmp(&a.bed_area_mm2))
    });
    let mut overhang = finding(
        "overhang",
        vec![part],
        if overhang_faces > 0 {
            Severity::Warning
        } else {
            Severity::Info
        },
        Status::Approximate,
        "現在のZ方向、部品最下部を床とした角度検査。実際の支持材量ではありません。",
        "印刷方向や支持材をスライサーで確認してください。",
        json!({"area_mm2": current.overhang_area_mm2, "faces": overhang_faces,
            "locations_truncated": overhang_faces > locations.len()}),
    );
    overhang.locations = locations;
    Ok(vec![
        overhang,
        finding(
            "orientation",
            vec![part],
            if step > cfg.orientation_step_deg {
                Severity::Warning
            } else {
                Severity::Info
            },
            Status::Approximate,
            "6軸と角度格子の候補を張り出し面積、高さ、接地面積の順に比較。大域最適解ではありません。",
            "造形範囲、強度方向、材料も確認してください。",
            json!({"ranked": ranks, "requested_step_deg": cfg.orientation_step_deg,
                "effective_step_deg": step, "coarsened": step > cfg.orientation_step_deg}),
        ),
        finding(
            "warp_hint",
            vec![part],
            Severity::Info,
            Status::Approximate,
            "反りの目安であり予測ではありません。材料ごとに実機で確かめる必要があります。",
            "底面寸法、角、ベッド温度、ブリムを確認してください。",
            json!({"projected_bed_area_mm2": current.bed_area_mm2,
                "xy_bounding_span_mm": (b[1][0]-b[0][0]).max(b[1][1]-b[0][1]),
                "corner_count": corners, "longest_boundary_segment_mm": longest_edge,
                "longest_straight_boundary_run_mm": longest_run}),
        ),
    ])
}

/// Candidate vertical centerlines only. No cylinder radius/collision certificate.
fn supports(
    m: &Mesh,
    part: usize,
    floor: f64,
    cfg: Settings,
    stop: &dyn Fn() -> bool,
) -> Result<Finding, String> {
    let n = m.triangles.len();
    let budget = (MAX_RAYS / n).min(MAX_SUPPORTS);
    let mut segments = Vec::new();
    let mut locations = Vec::new();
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
            segments.push(
                json!({"face": i, "start_mm": [p[0], p[1], bottom + cfg.support_gap_mm],
                "end_mm": [p[0], p[1], top]}),
            );
            locations.push(Location {
                part,
                face: Some(i),
                position_mm: [p[0], p[1], top],
            });
        }
    }
    let mut row = finding(
        "support_candidates",
        vec![part],
        if examined < candidates {
            Severity::Warning
        } else {
            Severity::Info
        },
        Status::Approximate,
        "張り出し面中心から床または直下の面までの候補線。柱の半径・衝突・実機造形は未検証。",
        "スライサーで支持材を生成し、隙間と衝突を確認してください。",
        json!({"segments": segments, "candidate_faces": candidates, "examined_faces": examined,
            "truncated": examined < candidates, "gap_mm": cfg.support_gap_mm}),
    );
    row.locations = locations;
    Ok(row)
}

fn cavities(
    m: &Mesh,
    part: usize,
    cfg: Settings,
    stop: &dyn Fn() -> bool,
) -> Result<Finding, String> {
    let shells = split_islands(m, stop)?;
    if shells.len() > MAX_PARTS {
        return Ok(unknown(
            "cavity_candidates",
            vec![part],
            "殻の個数上限です。",
        ));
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
        let contains =
            |outer: &[Point; 2]| (0..3).all(|j| b[0][j] > outer[0][j] && b[1][j] < outer[1][j]);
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
                    && positive
                        .iter()
                        .any(|(id, outer)| *id == j && contains(outer))
                    && best.is_none_or(|(distance, _, _)| nearest < distance)
                {
                    let q = std::array::from_fn(|i| p[i] + nearest * d[i]);
                    best = Some((nearest, p, q));
                }
            }
        }
        if let Some((_, _, q)) = best {
            locations.push(Location {
                part,
                face: None,
                position_mm: q,
            });
        }
        candidates.push(json!({"shell": shell, "unsigned_volume_mm3": volume,
            "inside_positive_shell_aabb": contained, "drain_diameter_mm": cfg.drain_diameter_mm,
            "drain_position_mm": best.map(|(_, _, q)| q),
            "drain_centerline_mm": best.map(|(_, p, q)| [p, q]),
            "sampled_ray_count": if contained { count } else { 0 }}));
    }
    let mut row = finding(
        "cavity_candidates",
        vec![part],
        if candidates.is_empty() {
            Severity::Info
        } else {
            Severity::Warning
        },
        Status::Approximate,
        "負向きの分離殻と短い排液中心線候補。包含・穴径の衝突・排液連結は未検証。",
        "実際の穴を作る前に、空洞の連結・方向・穴径・残り肉厚を検証してください。",
        json!({"negative_shell_candidates": candidates, "drain_connectivity_verified": false}),
    );
    row.locations = locations;
    Ok(row)
}

/// Even-odd section intervals on a scanline, in the requested horizontal axis.
/// Half-open crossing convention avoids double counting vertices.
fn scan_intervals(loops: &[Vec<[f64; 2]>], axis: usize, line: f64) -> Option<Vec<[f64; 2]>> {
    let across = 1 - axis;
    let mut hits = Vec::new();
    for ring in loops {
        for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            if (a[across] <= line && line < b[across]) || (b[across] <= line && line < a[across]) {
                let t = (line - a[across]) / (b[across] - a[across]);
                hits.push(a[axis] + t * (b[axis] - a[axis]));
            }
        }
    }
    if !hits.len().is_multiple_of(2) || hits.iter().any(|x| !x.is_finite()) {
        return None;
    }
    hits.sort_by(f64::total_cmp);
    Some(hits.chunks_exact(2).map(|p| [p[0], p[1]]).collect())
}

/// Screens horizontal underside levels, rather than actual generated toolpaths.
/// Require material on both ends of the unsupported interval in the lower slice.
fn bridges(
    m: &Mesh,
    part: usize,
    b: [Point; 2],
    cfg: Settings,
    stop: &dyn Fn() -> bool,
) -> Result<Finding, String> {
    const MAX_LEVELS: usize = 32;
    const MAX_LINES: usize = 128;
    let mut levels = Vec::new();
    for i in 0..m.triangles.len() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        let t = triangle(m, i);
        let p = centroid(t);
        if p[2] > b[0][2] + cfg.layer_height_mm
            && t.iter()
                .all(|q| (q[2] - p[2]).abs() <= cfg.bed_tolerance_mm)
            && normal(t)[2] < 0.
        {
            levels.push(p[2]);
        }
    }
    levels.sort_by(f64::total_cmp);
    levels.dedup_by(|a, b| (*a - *b).abs() <= cfg.bed_tolerance_mm);
    if levels.len() > MAX_LEVELS {
        return Ok(unknown(
            "bridge",
            vec![part],
            "水平な張り出し高さの個数上限です。",
        ));
    }
    let mut work = 0usize;
    let mut spans = Vec::new();
    let mut count = 0;
    let mut longest: f64 = 0.;
    let mut max_spacing: f64 = 0.;
    let mut locations = Vec::new();
    for z in levels.iter().copied() {
        cancelled(stop)?;
        work = work.saturating_add(2 * m.triangles.len());
        if work > MAX_RAYS {
            return Ok(unknown("bridge", vec![part], "断面計算の作業上限です。"));
        }
        let low =
            crate::gcode::slice_plane(&m.vertices, &m.triangles, z - cfg.layer_height_mm / 2.);
        cancelled(stop)?;
        let high =
            crate::gcode::slice_plane(&m.vertices, &m.triangles, z + cfg.layer_height_mm / 2.);
        cancelled(stop)?;
        if high.is_empty() {
            continue;
        }
        let edges = low.iter().chain(&high).map(Vec::len).sum::<usize>();
        for axis in 0..2 {
            let across = 1 - axis;
            let width = b[1][across] - b[0][across];
            let lines = ((width / cfg.bridge_scan_spacing_mm).ceil() as usize).clamp(1, MAX_LINES);
            let spacing = width / lines as f64;
            max_spacing = max_spacing.max(spacing);
            work = work.saturating_add(edges.saturating_mul(lines));
            if work > MAX_RAYS {
                return Ok(unknown("bridge", vec![part], "断面走査の作業上限です。"));
            }
            for k in 0..lines {
                cancelled(stop)?;
                let line = b[0][across] + spacing * (k as f64 + 0.5);
                let Some(lower) = scan_intervals(&low, axis, line) else {
                    return Ok(unknown(
                        "bridge",
                        vec![part],
                        "下側断面の偶奇判定が無効です。",
                    ));
                };
                let Some(upper) = scan_intervals(&high, axis, line) else {
                    return Ok(unknown(
                        "bridge",
                        vec![part],
                        "上側断面の偶奇判定が無効です。",
                    ));
                };
                for pair in lower.windows(2) {
                    let [left, right] = [pair[0], pair[1]];
                    let gap = right[0] - left[1];
                    let u = upper.get(upper.partition_point(|u| u[1] <= left[1]));
                    if gap <= cfg.bed_tolerance_mm
                        || !u.is_some_and(|u| {
                            u[0].max(left[0]) + cfg.bed_tolerance_mm < left[1]
                                && right[0] + cfg.bed_tolerance_mm < u[1].min(right[1])
                        })
                    {
                        continue;
                    }
                    let mut start = [0., 0., z];
                    let mut end = start;
                    start[axis] = left[1];
                    end[axis] = right[0];
                    start[across] = line;
                    end[across] = line;
                    count += 1;
                    longest = longest.max(gap);
                    if spans.len() < MAX_LOCATIONS {
                        spans.push(json!({"start_mm": start, "end_mm": end, "length_mm": gap}));
                        locations.push(Location {
                            part,
                            face: None,
                            position_mm: std::array::from_fn(|j| 0.5 * start[j] + 0.5 * end[j]),
                        });
                    }
                }
            }
        }
    }
    let mut row = finding(
        "bridge",
        vec![part],
        if count > 0 {
            Severity::Warning
        } else {
            Severity::Info
        },
        Status::Approximate,
        "水平下面の上下断面をXY走査した両端支持の候補区間。スライス経路・実際の橋渡しは未検証。",
        "候補の長さと材料・冷却・印刷方向をスライサーで確認してください。",
        json!({"spans": spans, "sampled_span_count": count, "longest_sample_mm": longest,
            "levels": levels.len(), "layer_height_mm": cfg.layer_height_mm,
            "max_scan_spacing_mm": max_spacing, "locations_truncated": count > locations.len()}),
    );
    row.locations = locations;
    Ok(row)
}

fn curved_layer(
    m: &Mesh,
    part: usize,
    cfg: Settings,
    stop: &dyn Fn() -> bool,
) -> Result<Finding, String> {
    let mut upward_area = 0.;
    let mut steep_area = 0.;
    let mut steep_faces = 0;
    let mut locations = Vec::new();
    let limit = cfg.curved_slope_limit_deg.to_radians().cos();
    for i in 0..m.triangles.len() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        let t = triangle(m, i);
        let raw = normal(t);
        let norm = length(raw);
        let z = raw[2] / norm;
        if z > 1e-12 {
            upward_area += 0.5 * norm;
            if z < limit {
                steep_area += 0.5 * norm;
                steep_faces += 1;
                if locations.len() < MAX_LOCATIONS {
                    locations.push(Location {
                        part,
                        face: Some(i),
                        position_mm: centroid(t),
                    });
                }
            }
        }
    }
    let mut row = finding(
        "curved_layer",
        vec![part],
        if steep_faces > 0 {
            Severity::Warning
        } else {
            Severity::Info
        },
        Status::Approximate,
        "上向き面の傾斜だけを検査した曲面積層の予備指標。高さ場・経路・ノズル衝突・装置適性は未判定。",
        "装置の角度限界と高さ場、ノズル・造形物の干渉を別途検証してください。",
        json!({"upward_area_mm2": upward_area, "above_slope_limit_area_mm2": steep_area,
            "slope_limit_deg": cfg.curved_slope_limit_deg, "steep_faces": steep_faces,
            "locations_truncated": steep_faces > locations.len()}),
    );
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
    finding(
        "nesting",
        (0..boxes.len()).collect(),
        if skipped.is_empty() {
            Severity::Info
        } else {
            Severity::Warning
        },
        Status::Approximate,
        "XY境界箱の保守的な棚配置候補。形状は回転・変更しません。最適配置ではありません。",
        "未配置部品や実際の余白を確認してください。",
        json!({"placements": placements, "unplaced_parts": skipped, "clearance_mm": cfg.clearance_mm}),
    )
}

/// Returns no partial report on cancellation or invalid input. All expensive
/// per-check failures remain explicit unknowns, never successful passes.
pub fn inspect(parts: &[&Mesh], cfg: Settings, stop: &dyn Fn() -> bool) -> Result<Report, String> {
    cancelled(stop)?;
    cfg.validate()?;
    if parts.is_empty()
        || parts.len() > MAX_PARTS
        || parts
            .iter()
            .fold(0usize, |n, m| n.saturating_add(m.triangles.len()))
            > MAX_FACES
        || parts
            .iter()
            .fold(0usize, |n, m| n.saturating_add(m.vertices.len()))
            > MAX_VERTICES
    {
        return Err("製造検査: 部品・頂点・面の個数上限です。".into());
    }
    let mut rows = Vec::new();
    let mut boxes = Vec::new();
    let mut solid_candidates = Vec::new();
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
        rows.push(finding(
            "bed_fit",
            vec![part],
            if fits {
                Severity::Info
            } else {
                Severity::Error
            },
            Status::Checked,
            "現在の向きでの部品寸法と造形範囲。",
            "単位と造形範囲を確認してください。",
            json!({"size_mm": size, "fits": fits}),
        ));
        let self_clear = match self_contact_summary(m, stop) {
            Ok(summary) => {
                let clear = summary.count == 0;
                rows.push(contacts(vec![part], summary, true));
                clear
            }
            Err(error) => {
                rows.push(unknown("self_contact", vec![part], &error));
                false
            }
        };
        let mut solid_candidate = false;
        cancelled(stop)?;
        if closed {
            match signed_volume(m, stop) {
                Ok(volume) if volume > 0. => {
                    solid_candidate = self_clear;
                    rows.push(finding("volume", vec![part], Severity::Info, Status::Approximate,
                        "符号付き殻体積と中実PLA重量の目安。空洞の妥当性は未確認。",
                        "材質・充填率・空洞を確認してください。",
                        json!({"signed_volume_mm3": volume, "solid_pla_g": pla_weight_g(mm3_to_cm3(volume))})));
                    rows.push(wall(m, part, cfg, stop)?);
                    rows.extend(orientations(m, part, b, cfg, stop)?);
                    rows.push(supports(m, part, b[0][2], cfg, stop)?);
                    rows.push(bridges(m, part, b, cfg, stop)?);
                    rows.push(curved_layer(m, part, cfg, stop)?);
                    rows.push(match cavities(m, part, cfg, stop) {
                        Ok(row) => row,
                        Err(error) => unknown("cavity_candidates", vec![part], &error),
                    });
                }
                _ => {
                    for code in [
                        "volume",
                        "wall_sample",
                        "overhang",
                        "orientation",
                        "warp_hint",
                        "support_candidates",
                        "cavity_candidates",
                        "bridge",
                        "curved_layer",
                    ] {
                        rows.push(unknown(
                            code,
                            vec![part],
                            "正の符号付き体積を確定できません。",
                        ));
                    }
                }
            }
        } else {
            for code in [
                "volume",
                "wall_sample",
                "overhang",
                "orientation",
                "warp_hint",
                "support_candidates",
                "cavity_candidates",
                "bridge",
                "curved_layer",
            ] {
                rows.push(unknown(
                    code,
                    vec![part],
                    "閉じた一貫したメッシュが必要です。",
                ));
            }
        }
        solid_candidates.push(solid_candidate);
    }
    for i in 0..parts.len() {
        for j in i + 1..parts.len() {
            cancelled(stop)?;
            match part_contact_summary(parts[i], parts[j], stop) {
                Ok(summary) => {
                    let surface_clear = summary.count == 0;
                    rows.push(contacts(vec![i, j], summary, false));
                    if surface_clear {
                        if solid_candidates[i] && solid_candidates[j] {
                            rows.push(containment([parts[i], parts[j]], [i, j], stop)?);
                        } else {
                            rows.push(unknown(
                                "part_containment",
                                vec![i, j],
                                "包含検査には閉殻・正体積・自己接触候補なしが必要です。",
                            ));
                        }
                    }
                }
                Err(error) => {
                    rows.push(unknown("part_contact", vec![i, j], &error));
                    rows.push(unknown(
                        "part_containment",
                        vec![i, j],
                        "表面接触検査が未判定のため包含検査を実施しません。",
                    ));
                }
            }
        }
    }
    rows.push(nesting(&boxes, cfg));
    cancelled(stop)?;
    rows.sort_by_key(|r| r.severity);
    Ok(Report {
        schema_version: 1,
        units: "mm".into(),
        settings: cfg,
        printability_verified: false,
        findings: rows,
    })
}
