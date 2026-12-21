//! Finite-radius, read-only support proposals. No printer qualification.
//! Uses the same angle convention as OverhangCheck and the existing certified
//! triangle-contact predicate. Enclosing boxes deliberately over-reject.

use super::is_overhang_face;
use crate::engine::{cancelled, cross, dot, length, sub};
use crate::mesh_fabrication::{audit, signed_volume};
use crate::mesh_geometry_checks::{mesh_exact_contacts, nonadjacent_contacts};
use crate::model::Mesh;

const MAX_FACES: usize = 20_000;
const MAX_VERTICES: usize = 60_000;
pub const MAX_COLUMNS: usize = 32;
const SIDES: usize = 16;
const EPS: f64 = 1e-7;
type Point = [f64; 3];

/// Geometric settings in model millimeters. Floor is explicit, not inferred
/// from the lowest vertex. A positive gap is required at non-bed contacts.
#[derive(Clone, Copy, Debug)]
pub struct ColumnSettings {
    pub floor_z: f64,
    pub limit_deg: f64,
    pub radius_mm: f64,
    pub gap_mm: f64,
    pub max_columns: usize,
}

impl Default for ColumnSettings {
    fn default() -> Self {
        Self {
            floor_z: 0.,
            limit_deg: 45.,
            radius_mm: 0.5,
            gap_mm: 0.2,
            max_columns: MAX_COLUMNS,
        }
    }
}

/// Each accepted proposal is its own mesh, separate from the model.
#[derive(Clone, Debug)]
pub struct Column {
    pub face: usize,
    pub start_mm: Point,
    pub end_mm: Point,
    pub mesh: Mesh,
}

#[derive(Debug)]
pub struct ColumnReport {
    pub columns: Vec<Column>,
    pub candidate_faces: usize,
    pub examined_faces: usize,
    pub rejected_faces: usize,
    pub truncated: bool,
}

impl ColumnReport {
    pub const NOTICE: &str =
        "支持柱候補の幾何検査です。実機で未検証。スライサーで隙間と造形条件を確認してください。";
}

fn tri(mesh: &Mesh, face: usize) -> [Point; 3] {
    mesh.triangles[face].map(|v| mesh.vertices[v as usize])
}

// Vertical ray projected into XY. Ambiguous vertical faces are dealt with
// by the later enclosing-volume check; this is only a candidate generator.
fn height_at(t: [Point; 3], p: Point) -> Option<f64> {
    let u = sub(t[1], t[0]);
    let v = sub(t[2], t[0]);
    let q = sub(p, t[0]);
    let d = u[0] * v[1] - u[1] * v[0];
    if d.abs() <= EPS * EPS {
        return None;
    }
    let a = (q[0] * v[1] - q[1] * v[0]) / d;
    let b = (u[0] * q[1] - u[1] * q[0]) / d;
    if a < -EPS || b < -EPS || a + b > 1. + EPS {
        return None;
    }
    let z = t[0][2] + a * u[2] + b * v[2];
    z.is_finite().then_some(z)
}

fn box_mesh(lo: Point, hi: Point) -> Mesh {
    let [x, y, z] = lo;
    let [a, b, c] = hi;
    Mesh {
        vertices: vec![
            [x, y, z],
            [a, y, z],
            [a, b, z],
            [x, b, z],
            [x, y, c],
            [a, y, c],
            [a, b, c],
            [x, b, c],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 4],
            [1, 5, 4],
            [1, 2, 5],
            [2, 6, 5],
            [2, 3, 6],
            [3, 7, 6],
            [3, 0, 7],
            [0, 4, 7],
        ],
    }
}

fn cylinder(start: Point, end: Point, radius: f64) -> Mesh {
    let mut mesh = Mesh::default();
    for p in [start, end] {
        for i in 0..SIDES {
            let angle = std::f64::consts::TAU * i as f64 / SIDES as f64;
            let (s, c) = angle.sin_cos();
            mesh.vertices
                .push([p[0] + radius * c, p[1] + radius * s, p[2]]);
        }
    }
    mesh.vertices.extend([start, end]);
    let n = SIDES as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.triangles.extend([
            [i, j, i + n],
            [j, j + n, i + n],
            [2 * n, j, i],
            [2 * n + 1, i + n, j + n],
        ]);
    }
    mesh
}

// Compensated solid-angle sum. Not a certified containment predicate;
// nonzero or ambiguous winding fails closed. Used only after surface
// separation and rejection of model vertices inside the enclosing box.
fn outside(mesh: &Mesh, p: Point, stop: &dyn Fn() -> bool) -> Result<bool, String> {
    let mut sum = 0.;
    let mut correction = 0.;
    for i in 0..mesh.triangles.len() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        let mut t = tri(mesh, i).map(|q| sub(q, p));
        for v in &mut t {
            let l = length(*v);
            if !l.is_finite() || l <= EPS {
                return Ok(false);
            }
            *v = v.map(|x| x / l);
        }
        let [a, b, c] = t;
        let angle = 2. * dot(a, cross(b, c)).atan2(1. + dot(a, b) + dot(b, c) + dot(c, a));
        let adjusted = angle - correction;
        let next = sum + adjusted;
        correction = (next - sum) - adjusted;
        sum = next;
    }
    Ok(sum.is_finite() && sum.abs() < 1e-6)
}

fn envelope_clear(
    mesh: &Mesh,
    start: Point,
    end: Point,
    radius: f64,
    stop: &dyn Fn() -> bool,
) -> Result<bool, String> {
    // The box encloses the entire faceted cylinder. Inflate it in XY and
    // to avoid treating roundoff as lateral clearance.
    let lo = [start[0] - radius - EPS, start[1] - radius - EPS, start[2]];
    let hi = [end[0] + radius + EPS, end[1] + radius + EPS, end[2]];
    for (i, p) in mesh.vertices.iter().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        if (0..3).all(|k| p[k] >= lo[k] && p[k] <= hi[k]) {
            return Ok(false);
        }
    }
    if mesh_exact_contacts(mesh, &box_mesh(lo, hi), stop)? != 0 {
        return Ok(false);
    }
    outside(mesh, [start[0], start[1], (start[2] + end[2]) / 2.], stop)
}

/// Generates at most one proposal per examined overhanging face centroid.
/// This is not a coverage algorithm: narrow/oblique targets, ambiguous
/// containment, overlaps, and insufficient clearance can reject columns.
/// Invalid input, cancelled work or exhausted contact budget return an error
/// rather than a partial successful report.
pub fn propose_columns(
    mesh: &Mesh,
    cfg: ColumnSettings,
    stop: &dyn Fn() -> bool,
) -> Result<ColumnReport, String> {
    cancelled(stop)?;
    if mesh.triangles.is_empty()
        || mesh.triangles.len() > MAX_FACES
        || mesh.vertices.len() > MAX_VERTICES
        || !cfg.floor_z.is_finite()
        || cfg.floor_z.abs() > 1e6
        || !(0. ..=90.).contains(&cfg.limit_deg)
        || !(0.01..=100.).contains(&cfg.radius_mm)
        || !(0.001..=100.).contains(&cfg.gap_mm)
        || !(1..=MAX_COLUMNS).contains(&cfg.max_columns)
    {
        return Err("支持柱: 入力または計算上限が無効です。".into());
    }
    for (i, p) in mesh.vertices.iter().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        if p.iter().any(|x| !x.is_finite() || x.abs() > 1e6) || p[2] < cfg.floor_z - EPS {
            return Err("支持柱: 座標範囲または床の位置が無効です。".into());
        }
    }
    let topology = audit(mesh, stop)?;
    if !topology.closed_oriented()
        || topology.isolated_vertices != 0
        || topology.duplicate_vertices != 0
        || signed_volume(mesh, stop)? <= 0.
        || nonadjacent_contacts(mesh, stop)? != 0
    {
        return Err("支持柱: 閉じた外向きメッシュが必要です。自己接触候補も除外します。".into());
    }

    let mut report = ColumnReport {
        columns: Vec::new(),
        candidate_faces: 0,
        examined_faces: 0,
        rejected_faces: 0,
        truncated: false,
    };
    for i in 0..mesh.triangles.len() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        let t = tri(mesh, i);
        let raw = cross(sub(t[1], t[0]), sub(t[2], t[0]));
        let norm = length(raw);
        if !norm.is_finite() || norm <= EPS * EPS {
            return Err("支持柱: 退化した面です。".into());
        }
        if t.iter().all(|p| p[2] <= cfg.floor_z + EPS)
            || !is_overhang_face(raw.map(|x| x / norm), cfg.limit_deg)
        {
            continue;
        }
        report.candidate_faces += 1;
        if report.examined_faces >= cfg.max_columns {
            report.truncated = true;
            continue;
        }
        report.examined_faces += 1;
        let p: Point = std::array::from_fn(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.);
        let mut bottom = cfg.floor_z;
        for j in 0..mesh.triangles.len() {
            if j.is_multiple_of(512) {
                cancelled(stop)?;
            }
            if let Some(z) = height_at(tri(mesh, j), p)
                && z < p[2] - EPS
                && z > bottom + EPS
            {
                bottom = z;
            }
        }
        if bottom > cfg.floor_z + EPS {
            bottom += cfg.gap_mm;
        }
        let start = [p[0], p[1], bottom];
        let end = [p[0], p[1], p[2] - cfg.gap_mm];
        let overlaps = report.columns.iter().any(|c| {
            (c.start_mm[0] - start[0]).hypot(c.start_mm[1] - start[1]) <= 2. * cfg.radius_mm
                && c.start_mm[2] <= end[2]
                && start[2] <= c.end_mm[2]
        });
        if end[2] - start[2] <= EPS
            || overlaps
            || !envelope_clear(mesh, start, end, cfg.radius_mm, stop)?
        {
            report.rejected_faces += 1;
            continue;
        }
        report.columns.push(Column {
            face: i,
            start_mm: start,
            end_mm: end,
            mesh: cylinder(start, end, cfg.radius_mm),
        });
    }
    cancelled(stop)?;
    Ok(report)
}
