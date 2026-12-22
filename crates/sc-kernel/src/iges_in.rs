//! IGES 5.3 import, written from the published specification. The file's manifold solid B-reps
//! (186) and trimmed or bounded surfaces (144, 143, sewn into shells by their shared edges) are
//! restated as an equivalent STEP exchange and read by the STEP reader, so both formats share
//! one geometry and topology path.
//!
//! Files are untrusted: sizes, entity counts, references and recursion are bounded; anything
//! that cannot be read becomes a warning.
//!
//! Transformation matrices (Type 124) are checked before any geometry is placed. Forms 0 and 1
//! are the right- and left-handed defining matrices; the three axes must be mutually orthogonal
//! and the determinant must have the sign the form declares, while any other form (including
//! 10-12, the special Node coordinate systems) and shear are refused. Orthogonality is judged
//! with a tolerance scaled by the axis lengths, because IGES writes decimal numbers: a rotation
//! rounded to six or seven decimals is accepted, a real shear is not.
//!
//! One scale factor per axis is a deliberate, non-standard extension of the defining matrix, and
//! it is accepted only where the geometry stays exact. Lines (110) and planes (108, 190) are
//! mapped point by point, with normals through the inverse transpose; B-spline curves and
//! surfaces (126, 128) are mapped through their control points. All of those keep their shape
//! under a per-axis scale. Analytic families whose image would belong to a different family —
//! circles and conic arcs (100, 104), cylinders and cones (192, 194), spheres (196), tori (198)
//! and surfaces of revolution (120) — would become ellipses or elliptical sections, so they are
//! refused with an explanation instead of being approximated. Assembly placements hand the
//! non-uniform operator to the STEP side unchanged.

use std::collections::HashMap;
use std::fmt::Write as _;

mod assembly;

/// Largest IGES file we read.
pub const MAX_IGES_BYTES: usize = 512 << 20;
const MAX_ENTITIES: usize = 2_000_000;
const MAX_DEPTH: usize = 32;
const MAX_LIST: usize = 1_000_000;
/// Entities visited and segments produced while expanding model curves. A composite curve
/// (102) lists its children by pointer, and nothing stops a tree whose every node names the
/// same child twice: 30 levels under the depth cap is 2^30 leaf visits and about 160 GB of
/// segments. The depth cap alone does not see fan-out, and a node that produces no segment
/// trips no output bound, so the visits are counted too.
const MAX_CURVE_WORK: usize = 4 * MAX_ENTITIES;

type R<T> = Result<T, String>;
type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: V3) -> Option<V3> {
    let n = norm(a);
    (n > 1e-300 && n.is_finite()).then(|| mul(a, 1.0 / n))
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// A Type 124 entry is decimal text. Writers keep six or seven decimals, so even a pure rotation
/// arrives orthonormal only to that quantum: an entry may be off by half a unit in its last
/// place, and an axis of length `L` therefore tilts by about `quantum / L` relative to the axes
/// it must be square to. A fixed 1e-8 cosine rejected such files, so the tolerance below is
/// scaled by the shortest axis instead of being absolute.
const XFORM_ROUNDING_QUANTUM: f64 = 1e-6;
/// Margin over the rounding bound: two axes, three entries each. A six-decimal rotation of unit
/// axes measured at most 1.4e-6 of tilt, and seven decimals an order less.
const XFORM_ROUNDING_SLACK: f64 = 4.0;
/// Smallest orthogonality tolerance, for long axes that carry relatively less rounding.
const XFORM_AXIS_COS_FLOOR: f64 = 1e-8;
/// Largest orthogonality tolerance: a shear this small is below what six decimals of a defining
/// matrix can resolve, while a real shear is orders of magnitude larger and still refused.
const XFORM_AXIS_COS_CEIL: f64 = 1e-4;
/// Relative floor between the longest and shortest scale axis of a transform.
const XFORM_AXIS_SPREAD: f64 = 1e-12;
/// Absolute floor for a transform axis length (below it the determinant and geometry underflow).
const XFORM_AXIS_FLOOR: f64 = 1e-150;

/// The orthogonality (cosine) tolerance for a matrix whose shortest axis is `min_len` long: the
/// same decimal rounding that tilts an axis by `quantum / min_len` also changes its length by
/// that fraction, so one bound serves both the shear and the uniform-scale checks.
fn rounding_tol(min_len: f64) -> f64 {
    (XFORM_ROUNDING_SLACK * XFORM_ROUNDING_QUANTUM / min_len.max(XFORM_AXIS_FLOOR)).clamp(XFORM_AXIS_COS_FLOOR, XFORM_AXIS_COS_CEIL)
}

/// Check a Type 124 defining matrix. IGES 5.3 defines Form 0 as the right-handed and Form 1 as
/// the left-handed defining matrix: their three axes must be finite, nonzero, mutually
/// orthogonal (uniform or per-axis scale is allowed; shear is not) and have the handedness the
/// form declares. Forms 10-12 belong to special Node (Type 134) coordinate systems.
fn validate_type124(t: i64, form: i64, m: &[[f64; 4]; 3]) -> R<()> {
    if !matches!(form, 0 | 1) {
        return Err(if matches!(form, 10..=12) {
            format!(
                "entity {t}: IGES Type 124 の Form {form}（Node (Type 134) の節点座標系用の特殊変換行列）は未対応（unsupported）です（Form 0: 右手系 / Form 1: 左手系のみ対応）"
            )
        } else {
            format!("entity {t}: IGES Type 124 の Form {form} は未対応（unsupported）です（Form 0: 右手系 / Form 1: 左手系のみ対応）")
        });
    }
    if !m.iter().flatten().all(|v| v.is_finite()) {
        return Err(format!("entity {t}: IGES Type 124 変換行列に非有限値（NaN/Inf）が含まれています"));
    }
    let cols = [[m[0][0], m[1][0], m[2][0]], [m[0][1], m[1][1], m[2][1]], [m[0][2], m[1][2], m[2][2]]];
    let norms = cols.map(|c| c[0].hypot(c[1]).hypot(c[2]));
    let max = norms.iter().copied().fold(0.0_f64, f64::max);
    let min = norms.iter().copied().fold(f64::INFINITY, f64::min);
    if !(max.is_finite() && max > XFORM_AXIS_FLOOR && min > max * XFORM_AXIS_SPREAD) {
        return Err(format!("entity {t}: IGES Type 124 変換行列が特異（縮退 / singular）しています（軸の長さが 0・非有限、または極端に不均一です）"));
    }
    let axes = [0, 1, 2].map(|i| mul(cols[i], 1.0 / norms[i]));
    let tol = rounding_tol(min);
    let orthogonal = [dot(axes[0], axes[1]), dot(axes[0], axes[2]), dot(axes[1], axes[2])].iter().all(|cos| cos.is_finite() && cos.abs() <= tol);
    if !orthogonal {
        return Err(format!("entity {t}: IGES Type 124 変換行列が非直交（せん断 / shear を含む変換は正確に表現できないため未対応）です"));
    }
    let turning = dot(axes[0], cross(axes[1], axes[2]));
    let expected = if form == 0 { "右手系 det>0" } else { "左手系 det<0" };
    if !turning.is_finite() || (form == 0 && turning <= 0.0) || (form == 1 && turning >= 0.0) {
        return Err(format!(
            "entity {t}: IGES Type 124 の Form {form} と変換行列の向き（行列式 det の符号）が一致しません（Form {form} は{expected}が必要です）"
        ));
    }
    Ok(())
}

/// A rigid (or general affine) map: rows of a 3×4 matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Xf([[f64; 4]; 3]);

impl Xf {
    const ID: Xf = Xf([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);
    fn point(&self, p: V3) -> V3 {
        let m = &self.0;
        [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3])
    }
    fn dir(&self, d: V3) -> V3 {
        let m = &self.0;
        [0, 1, 2].map(|i| m[i][0] * d[0] + m[i][1] * d[1] + m[i][2] * d[2])
    }
    /// `self` after `inner` (inner applied first).
    fn then(&self, inner: &Xf) -> Xf {
        let (a, b) = (&self.0, &inner.0);
        let mut m = [[0.0; 4]; 3];
        for i in 0..3 {
            for j in 0..4 {
                m[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum::<f64>() + if j == 3 { a[i][3] } else { 0.0 };
            }
        }
        Xf(m)
    }
    /// Scale of lengths (cube root of the determinant's size).
    fn scale(&self) -> f64 {
        let m = &self.0;
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        det.abs().cbrt()
    }
    /// Whether the linear part is an orthogonal frame with one uniform scale (including a
    /// reflection). Analytic readers apply one scale to radii and build frames from unit axes;
    /// any other transform would turn a circle into an ellipse or tilt a cylinder's section.
    fn is_uniform_scale(&self) -> bool {
        let m = &self.0;
        let cols = [[m[0][0], m[1][0], m[2][0]], [m[0][1], m[1][1], m[2][1]], [m[0][2], m[1][2], m[2][2]]];
        let norms = cols.map(|c| c[0].hypot(c[1]).hypot(c[2]));
        let max = norms.iter().copied().fold(0.0_f64, f64::max);
        let min = norms.iter().copied().fold(f64::INFINITY, f64::min);
        if !(max.is_finite() && min.is_finite() && max > 0.0 && min > 0.0) {
            return false;
        }
        let tol = rounding_tol(min);
        if (max - min) > max * tol {
            return false;
        }
        let axes = [0, 1, 2].map(|i| mul(cols[i], 1.0 / norms[i]));
        [dot(axes[0], axes[1]), dot(axes[0], axes[2]), dot(axes[1], axes[2])].iter().all(|cos| cos.is_finite() && cos.abs() <= tol)
    }
    /// The world direction of a local plane normal: the inverse transpose of the linear part,
    /// `C⁻ᵀ n`. For an invertible `C` that is the cofactor matrix `K = det(C)·C⁻ᵀ` applied to
    /// `n`, and the columns of `K` are the cross products of the columns of `C`. Applying `K`'s
    /// transpose instead would be `C⁻¹ n`, which for a rotation turns a normal backwards (a +X
    /// normal under a 90° turn about +Z would come out -Y instead of +Y). The positive scale is
    /// dropped; the determinant's sign is kept so reflections flip the normal as an orthogonal
    /// reflection does.
    fn normal(&self, n: V3) -> V3 {
        let m = &self.0;
        let c0 = [m[0][0], m[1][0], m[2][0]];
        let c1 = [m[0][1], m[1][1], m[2][1]];
        let c2 = [m[0][2], m[1][2], m[2][2]];
        let det = dot(c0, cross(c1, c2));
        let v = add(add(mul(cross(c1, c2), n[0]), mul(cross(c2, c0), n[1])), mul(cross(c0, c1), n[2]));
        if det < 0.0 { mul(v, -1.0) } else { v }
    }
}

/// Reject a transform that would change an analytic family (circle, cylinder, sphere, torus)
/// into a shape the STEP carrier cannot represent exactly.
fn require_uniform_scale(x: &Xf, seq: i64, kind: &str) -> R<()> {
    if x.is_uniform_scale() {
        Ok(())
    } else {
        Err(format!("entity {seq}: IGES Type 124 の非一様（非等方 / non-uniform）スケールは{kind}では正確に表現できないため未対応です"))
    }
}

/// One directory entry.
#[derive(Clone, Debug, Default)]
struct De {
    typ: i64,
    pd: usize,
    xform: i64,
    color: i64,
    lines: usize,
    form: i64,
    label: String,
}

/// The parsed file: directory entries (by DE sequence number) and their parameter tokens.
struct Iges {
    des: HashMap<usize, De>,
    params: HashMap<usize, Vec<String>>,
    /// Millimetres per model unit.
    unit: f64,
    /// Minimum resolution (model units).
    resolution: f64,
    /// Global section field 5: the system that wrote the file.
    native_system: String,
}

/// Split parameter text into fields at `delim`, stopping at `rdelim`; Hollerith strings (`nH…`)
/// may contain either.
fn tokens(s: &str, delim: char, rdelim: char) -> (Vec<String>, bool) {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == delim || c == rdelim {
            out.push(cur.trim().to_string());
            cur.clear();
            if c == rdelim {
                return (out, true);
            }
            i += 1;
            continue;
        }
        if (c == 'H' || c == 'h') && !cur.trim().is_empty() && cur.trim().chars().all(|d| d.is_ascii_digit()) {
            let n: usize = cur.trim().parse().unwrap_or(0).min(chars.len());
            let start = i + 1;
            let end = (start + n).min(chars.len());
            cur = chars.get(start..end).map(|x| x.iter().collect::<String>()).unwrap_or_default();
            out.push(cur.clone());
            cur.clear();
            i = end;
            // Skip to the next delimiter.
            while i < chars.len() && chars[i] != delim && chars[i] != rdelim {
                i += 1;
            }
            if i < chars.len() {
                if chars[i] == rdelim {
                    return (out, true);
                }
                i += 1;
            }
            continue;
        }
        cur.push(c);
        i += 1;
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    (out, false)
}

fn num(s: &str) -> Option<f64> {
    let t = s.trim().replace(['D', 'd'], "E");
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().filter(|x| x.is_finite())
}

fn int(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return Some(0);
    }
    t.parse::<i64>().ok().or_else(|| num(t).filter(|x| x.fract() == 0.0 && x.abs() < 1e15).map(|x| x as i64))
}

fn parse(text: &str) -> R<Iges> {
    let mut g = String::new();
    let mut d_lines: Vec<String> = Vec::new();
    let mut p_lines: HashMap<usize, (usize, String)> = HashMap::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches(['\r', '\n']);
        if line.trim().is_empty() {
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        if chars.len() < 73 {
            continue;
        }
        let sect = chars[72];
        let body = |a: usize, b: usize| chars.get(a..b.min(chars.len())).map(|x| x.iter().collect::<String>()).unwrap_or_default();
        match sect {
            'S' => {}
            'G' => g.push_str(&body(0, 72)),
            'D' => {
                let expected = d_lines.len() + 1;
                if body(73, 80).trim().parse::<usize>().ok() != Some(expected) {
                    return Err(format!("IGES directory sequence mismatch: expected D{expected}"));
                }
                d_lines.push(body(0, 72));
            }
            'P' => {
                let seq = body(73, 80).trim().parse::<usize>().ok().filter(|&n| n > 0).ok_or("invalid IGES parameter sequence")?;
                let owner = body(64, 72).trim().parse::<usize>().ok().filter(|&n| n > 0 && n % 2 == 1).ok_or("invalid IGES parameter owner")?;
                if p_lines.insert(seq, (owner, body(0, 64))).is_some() {
                    return Err(format!("duplicate IGES parameter sequence P{seq}"));
                }
            }
            'T' => break,
            'C' => return Err("compressed IGES is not supported".into()),
            'B' => return Err("binary IGES is not supported".into()),
            _ => {}
        }
        if d_lines.len() > 2 * MAX_ENTITIES {
            return Err("too many entities".into());
        }
    }
    // Global section: parameter and record delimiters, then fields from 3 on.
    let gc: Vec<char> = g.chars().collect();
    let (mut delim, mut rdelim, mut pos) = (',', ';', 0usize);
    if gc.len() >= 3 && gc[0] == '1' && (gc[1] == 'H' || gc[1] == 'h') {
        delim = gc[2];
        pos = 3;
    }
    if gc.get(pos) == Some(&delim) {
        pos += 1;
    }
    if gc.len() >= pos + 3 && gc[pos] == '1' && (gc[pos + 1] == 'H' || gc[pos + 1] == 'h') {
        rdelim = gc[pos + 2];
        pos += 3;
    }
    if gc.get(pos) == Some(&delim) {
        pos += 1;
    }
    let rest: String = gc.get(pos..).map(|x| x.iter().collect()).unwrap_or_default();
    let (gf, _) = tokens(&rest, delim, rdelim);
    // Field k (1-based) is gf[k - 3].
    let field = |k: usize| gf.get(k.wrapping_sub(3)).map(String::as_str).unwrap_or("");
    // IGES 5.3 §2.2.4.3.14: an explicitly defaulted Units Flag is inches.
    // Keep the historical fallback for truncated or unrecognized global data.
    let unit_flag = match gf.get(14 - 3).map(|value| value.trim()) {
        Some("") => 1,
        Some(value) => int(value).unwrap_or(2),
        None => 2,
    };
    let unit = match unit_flag {
        1 => 25.4,
        2 => 1.0,
        3 => match field(15).trim().to_ascii_uppercase().as_str() {
            "IN" | "INCH" => 25.4,
            "FT" => 304.8,
            "MI" => 1_609_344.0,
            "M" => 1000.0,
            "KM" => 1e6,
            "MIL" => 0.0254,
            "UM" => 1e-3,
            "CM" => 10.0,
            "UIN" => 2.54e-5,
            _ => 1.0,
        },
        4 => 304.8,
        5 => 1_609_344.0,
        6 => 1000.0,
        7 => 1e6,
        8 => 0.0254,
        9 => 1e-3,
        10 => 10.0,
        11 => 2.54e-5,
        _ => 1.0,
    };
    let resolution = num(field(19)).filter(|x| *x > 0.0).unwrap_or(1e-6);
    // Directory: two lines per entity, nine 8-column fields each.
    let mut des = HashMap::new();
    for (k, pair) in d_lines.chunks(2).enumerate() {
        let seq = 2 * k + 1;
        let [a, b] = pair else { return Err(format!("incomplete IGES directory entry D{seq}")) };
        let f = |s: &str, i: usize| s.chars().skip(i * 8).take(8).collect::<String>();
        let typ = f(a, 0).trim().parse::<i64>().map_err(|_| format!("invalid IGES entity type at D{seq}"))?;
        if f(b, 0).trim().parse::<i64>().ok() != Some(typ) {
            return Err(format!("IGES directory entity type mismatch at D{seq}"));
        }
        // Null entities are expressly ignored by IGES 5.3, section 4.2.
        let (pd, lines) = if typ == 0 {
            (0, 0)
        } else {
            let pd = f(a, 1).trim().parse::<usize>().ok().filter(|&n| n > 0).ok_or_else(|| format!("invalid parameter pointer at D{seq}"))?;
            let lines = f(b, 3)
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|&n| (1..=MAX_LIST).contains(&n))
                .ok_or_else(|| format!("invalid parameter line count at D{seq}"))?;
            (pd, lines)
        };
        let de = De {
            typ,
            pd,
            xform: int(&f(a, 6)).unwrap_or(0),
            color: int(&f(b, 2)).unwrap_or(0),
            lines,
            form: int(&f(b, 4)).unwrap_or(0),
            label: f(b, 7).trim().to_string(),
        };
        des.insert(seq, de);
    }
    let mut params = HashMap::new();
    // Nothing stops thousands of directory entries from naming the same parameter range, and
    // each one materialises that range as its own string and token list. Keep the total text
    // proportional to the parameter section the file actually carries.
    let max_lines = p_lines.len().saturating_mul(4).saturating_add(1024);
    let mut lines_used = 0usize;
    for de in des.values() {
        lines_used = lines_used.saturating_add(de.lines);
        if lines_used > max_lines {
            return Err("the file's parameter data is too large".into());
        }
    }
    for (&seq, de) in &des {
        if de.typ == 0 {
            params.insert(seq, Vec::new());
            continue;
        }
        let end = de.pd.checked_add(de.lines).ok_or_else(|| format!("parameter range overflow at D{seq}"))?;
        let mut s = String::new();
        for l in de.pd..end {
            // Columns 1–64 run on (a long string may continue on the next line).
            // Columns 65–72 must refer back to this directory entry, even on continuations.
            let (owner, data) = p_lines.get(&l).ok_or_else(|| format!("missing parameter line P{l} for D{seq}"))?;
            if *owner != seq {
                return Err(format!("parameter owner mismatch at P{l}: D{owner}, expected D{seq}"));
            }
            s.push_str(&format!("{data:<64}"));
        }
        let (t, terminated) = tokens(&s, delim, rdelim);
        if !terminated {
            return Err(format!("missing parameter record terminator at D{seq}"));
        }
        if t.first().and_then(|v| v.parse::<i64>().ok()) != Some(de.typ) {
            return Err(format!("parameter entity type mismatch at D{seq}"));
        }
        params.insert(seq, t);
    }
    if des.is_empty() {
        return Err("the file has no entities".into());
    }
    Ok(Iges { des, params, unit, resolution, native_system: field(5).trim().to_string() })
}

/// A model curve segment ready for an edge: STEP curve id, its end points, points a quarter and
/// three quarters of the way along and one at the middle (for matching shared edges), and
/// whether the curve runs from `b` to `a`.
#[derive(Clone, Copy, Debug)]
struct Seg {
    curve: u64,
    a: V3,
    b: V3,
    q: V3,
    q3: V3,
    mid: V3,
    rev: bool,
}

impl Seg {
    fn along(curve: u64, f: impl Fn(f64) -> V3) -> Seg {
        Seg { curve, a: f(0.0), b: f(1.0), q: f(0.25), q3: f(0.75), mid: f(0.5), rev: false }
    }
    fn reversed(self) -> Seg {
        Seg { a: self.b, b: self.a, q: self.q3, q3: self.q, rev: !self.rev, ..self }
    }
}

/// The STEP exchange being written.
struct Out {
    lines: Vec<String>,
}

impl Out {
    fn add(&mut self, s: impl Into<String>) -> u64 {
        self.lines.push(s.into());
        self.lines.len() as u64
    }
    fn point(&mut self, p: V3) -> u64 {
        self.add(format!("CARTESIAN_POINT('',({},{},{}))", r(p[0]), r(p[1]), r(p[2])))
    }
    fn dir(&mut self, d: V3) -> u64 {
        self.add(format!("DIRECTION('',({},{},{}))", r(d[0]), r(d[1]), r(d[2])))
    }
    fn placement(&mut self, o: V3, z: V3, x: V3) -> u64 {
        let (a, b, c) = (self.point(o), self.dir(z), self.dir(x));
        self.add(format!("AXIS2_PLACEMENT_3D('',#{a},#{b},#{c})"))
    }
}

fn r(x: f64) -> String {
    let s = format!("{x:?}");
    if s.contains('.') || s.contains('e') || s.contains('E') { s.replace('e', "E") } else { format!("{s}.") }
}

/// Any direction square to `z`.
fn perp(z: V3) -> V3 {
    let a = if z[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    unit(sub(a, mul(z, dot(a, z)))).unwrap_or([1.0, 0.0, 0.0])
}

/// A rational B-spline curve evaluated by de Boor's algorithm.
struct Nurbs {
    deg: usize,
    knots: Vec<f64>,
    pts: Vec<[f64; 4]>,
}

impl Nurbs {
    fn eval(&self, t: f64) -> Option<V3> {
        let h = self.eval_h(t)?;
        (h[3].abs() > 1e-300).then(|| [h[0] / h[3], h[1] / h[3], h[2] / h[3]])
    }
    /// The homogeneous point (x·w, y·w, z·w, w) at `t`.
    fn eval_h(&self, t: f64) -> Option<[f64; 4]> {
        let p = self.deg;
        let n = self.pts.len();
        if n == 0 || self.knots.len() != n + p + 1 {
            return None;
        }
        let (lo, hi) = (self.knots[p], self.knots[n]);
        let t = t.clamp(lo, hi);
        let mut k = p;
        while k + 1 < n && self.knots[k + 1] <= t {
            k += 1;
        }
        let mut d: Vec<[f64; 4]> = (0..=p).map(|j| self.pts[(k + j).saturating_sub(p).min(n - 1)]).collect();
        for rr in 1..=p {
            for j in (rr..=p).rev() {
                let i = k + j - p;
                let (a0, a1) = (self.knots[i], self.knots[(i + p + 1 - rr).min(self.knots.len() - 1)]);
                let alpha = if a1 > a0 { (t - a0) / (a1 - a0) } else { 0.0 };
                let (x, y) = (d[j - 1], d[j]);
                d[j] = [0, 1, 2, 3].map(|c| (1.0 - alpha) * x[c] + alpha * y[c]);
            }
        }
        d.get(p).copied()
    }
    fn range(&self) -> (f64, f64) {
        (self.knots.get(self.deg).copied().unwrap_or(0.0), self.knots.get(self.pts.len()).copied().unwrap_or(0.0))
    }

    /// Restrict a homogeneous carrier without approximating the geometry.
    fn restrict(&mut self, start: f64, end: f64) -> R<()> {
        use truck_modeling::{BSplineCurve, Cut, KnotVec, Vector4};

        let mut curve =
            BSplineCurve::try_new(KnotVec::from(self.knots.clone()), self.pts.iter().map(|&[x, y, z, w]| Vector4::new(x, y, z, w)).collect())
                .map_err(|error| format!("cannot trim B-spline: {error}"))?;
        if start > curve.knot(0) {
            curve = curve.cut(start);
        }
        if curve.control_points().is_empty() || curve.knot(0) != start {
            return Err("B-spline trim start cannot be retained exactly".into());
        }
        if end < curve.knot(curve.knot_vec().len() - 1) {
            let _ = curve.cut(end);
        }
        // Truck may snap a cut very near a neighbouring knot. An exact import
        // must not silently translate a different trim span in that case.
        if curve.control_points().is_empty() || curve.knot(curve.knot_vec().len() - 1) != end || curve.degree() != self.deg {
            return Err("B-spline trim interval cannot be retained exactly".into());
        }
        self.knots = curve.knot_vec().iter().copied().collect();
        self.pts = curve.control_points().iter().map(|p| [p.x, p.y, p.z, p.w]).collect();
        Ok(())
    }
}

/// A circular arc in its definition plane (at height `c[2]`), counter-clockwise from `a0` to
/// `a1` (radians, `a1 > a0`).
struct Arc {
    c: V3,
    rad: f64,
    a0: f64,
    a1: f64,
}

impl Arc {
    /// The arc placed by `x`, as an exact rational quadratic B-spline (pieces of at most a
    /// quarter turn).
    fn nurbs(&self, x: &Xf) -> Nurbs {
        let sweep = self.a1 - self.a0;
        let pieces = (sweep / std::f64::consts::FRAC_PI_2).ceil().clamp(1.0, 8.0) as usize;
        let step = sweep / pieces as f64;
        let w = (step / 2.0).cos();
        let on = |t: f64, k: f64| x.point([self.c[0] + k * t.cos(), self.c[1] + k * t.sin(), self.c[2]]);
        let mut pts = Vec::with_capacity(2 * pieces + 1);
        let mut knots = vec![0.0; 3];
        for i in 0..pieces {
            let t = self.a0 + step * i as f64;
            let (p, m) = (on(t, self.rad), on(t + step / 2.0, self.rad / w));
            pts.push([p[0], p[1], p[2], 1.0]);
            pts.push([m[0] * w, m[1] * w, m[2] * w, w]);
            if i > 0 {
                knots.extend([i as f64 / pieces as f64; 2]);
            }
        }
        let p = on(self.a1, self.rad);
        pts.push([p[0], p[1], p[2], 1.0]);
        knots.extend([1.0; 3]);
        Nurbs { deg: 2, knots, pts }
    }
}

/// Principal axes and centre of an IGES 104 ellipse, in definition space.
struct ConicEllipse {
    center: [f64; 2],
    axis_x: V3,
    axis_y: V3,
    radii: [f64; 2],
}

impl ConicEllipse {
    fn from_coefficients(coef: [f64; 6]) -> Option<Self> {
        let scale = coef[0].abs().max(coef[1].abs()).max(coef[2].abs());
        if !scale.is_finite() || scale == 0.0 {
            return None;
        }
        let [a, b, c, d, e, f] = coef.map(|v| v / scale);
        if ![a, b, c, d, e, f].iter().all(|v| v.is_finite()) || a.mul_add(c, -0.25 * b * b) <= 0.0 {
            return None;
        }
        // Diagonalise the symmetric quadratic form. When there is no cross
        // term, preserve the file's original axis order.
        let theta = if b == 0.0 { 0.0 } else { 0.5 * b.atan2(a - c) };
        let (s, t) = theta.sin_cos();
        let ax = [t, s, 0.0];
        let ay = [-s, t, 0.0];
        let lambda_x = a * t * t + b * t * s + c * s * s;
        let lambda_y = a * s * s - b * t * s + c * t * t;
        let (dx, dy) = (d * t + e * s, -d * s + e * t);
        // Complete the square in the principal frame.
        let (cx, cy) = (-0.5 * dx / lambda_x, -0.5 * dy / lambda_y);
        let level = -((0.5 * dx).mul_add(cx, (0.5 * dy).mul_add(cy, f)));
        let squared = [level / lambda_x, level / lambda_y];
        let center = [cx * t - cy * s, cx * s + cy * t];
        if center.iter().any(|v| !v.is_finite()) || !squared.iter().all(|v| v.is_finite() && *v > 0.0) {
            return None;
        }
        Some(Self { center, axis_x: ax, axis_y: ay, radii: squared.map(f64::sqrt) })
    }
}

struct Tr<'a> {
    f: &'a Iges,
    o: Out,
    warnings: Vec<String>,
    /// Sewing tolerance (mm).
    tol: f64,
    surf_cache: HashMap<(usize, [u64; 12]), u64>,
    /// Entities visited and segments produced while expanding curves (see `MAX_CURVE_WORK`).
    curve_work: usize,
    /// Composite curves (102) on the path being expanded.
    composites: Vec<i64>,
    /// Farthest a trim loop's end was moved to close a gap (mm; see `close_gaps`).
    snapped: f64,
}

fn xf_key(x: &Xf) -> [u64; 12] {
    let mut k = [0u64; 12];
    for i in 0..3 {
        for j in 0..4 {
            k[i * 4 + j] = x.0[i][j].to_bits();
        }
    }
    k
}

impl<'a> Tr<'a> {
    fn warn(&mut self, s: impl Into<String>) {
        let s = s.into();
        if !self.warnings.contains(&s) && self.warnings.len() < 200 {
            self.warnings.push(s);
        }
    }
    fn de(&self, seq: i64) -> R<&'a De> {
        let f = self.f;
        usize::try_from(seq).ok().and_then(|s| f.des.get(&s)).ok_or_else(|| format!("missing entity {seq}"))
    }
    fn p(&self, seq: i64) -> R<&'a [String]> {
        let f = self.f;
        usize::try_from(seq).ok().and_then(|s| f.params.get(&s)).map(Vec::as_slice).ok_or_else(|| format!("missing parameters of entity {seq}"))
    }
    /// Field `i` of an entity (field 0 is the entity type).
    fn n(&self, seq: i64, i: usize) -> R<f64> {
        self.p(seq)?.get(i).and_then(|s| num(s)).ok_or_else(|| format!("entity {seq}: bad number in field {i}"))
    }
    fn i(&self, seq: i64, i: usize) -> R<i64> {
        self.p(seq)?.get(i).and_then(|s| int(s)).ok_or_else(|| format!("entity {seq}: bad integer in field {i}"))
    }
    /// The entity's own transformation (its chain), in millimetres.
    fn own_xf(&self, seq: i64, depth: usize) -> R<Xf> {
        self.own_xf_in(seq, depth, self.f.unit)
    }
    /// One Type 124 defining matrix with its translation in units of `unit` millimetres.
    fn xf124(&self, t: i64, unit: f64) -> R<Xf> {
        let de = self.de(t)?;
        if de.typ != 124 {
            return Err(format!("entity {t} is a Type {} entity, not Type 124", de.typ));
        }
        let mut m = [[0.0; 4]; 3];
        for (row, r) in m.iter_mut().enumerate() {
            for (col, x) in r.iter_mut().enumerate() {
                let field = 1 + row * 4 + col;
                *x = self
                    .n(t, field)
                    .map_err(|e| format!("entity {t}: IGES Type 124 変換行列に非有限値（NaN/Inf）または不正な数値が含まれています ({e})"))?;
            }
            r[3] *= unit;
        }
        validate_type124(t, de.form, &m)?;
        Ok(Xf(m))
    }
    /// The entity's own transformation with translations in units of `unit` millimetres (1 for
    /// a curve in a surface's parameter space, which has no length unit).
    ///
    /// A pointer to anything but a Type 124 matrix, a chain that returns to one of its own
    /// matrices, or a chain longer than `MAX_DEPTH` is an error: silently using the identity
    /// (or a truncated chain) would place the geometry somewhere the file does not say. Each
    /// matrix is checked by [`validate_type124`] before it is composed.
    fn own_xf_in(&self, seq: i64, depth: usize, unit: f64) -> R<Xf> {
        let mut xf = Xf::ID;
        let mut chain: Vec<i64> = Vec::new();
        let mut owner = seq;
        loop {
            let t = self.de(owner)?.xform;
            if t <= 0 {
                return Ok(xf);
            }
            if t == owner || chain.contains(&t) {
                return Err(format!("entity {seq}: cyclic transformation matrix chain (Type 124 entity {t} is reached again)"));
            }
            if depth + chain.len() >= MAX_DEPTH {
                return Err(format!("entity {seq}: transformation matrix chain is deeper than {MAX_DEPTH} Type 124 entities"));
            }
            let tde = self.de(t)?;
            if tde.typ != 124 {
                return Err(format!("entity {owner}: transformation matrix pointer {t} is a Type {} entity, not Type 124", tde.typ));
            }
            let matrix = self.xf124(t, unit)?;
            // The matrix's own transformation applies after it: parent ∘ child.
            xf = matrix.then(&xf);
            if !xf.0.iter().flatten().all(|v| v.is_finite()) {
                return Err(format!("entity {seq}: IGES Type 124 変換行列の合成結果が非有限値（NaN/Inf）になりました"));
            }
            chain.push(t);
            owner = t;
        }
    }
    fn pt(&self, seq: i64, i: usize) -> R<V3> {
        self.pt_in(seq, i, self.f.unit)
    }
    fn pt_in(&self, seq: i64, i: usize, u: f64) -> R<V3> {
        Ok([self.n(seq, i)? * u, self.n(seq, i + 1)? * u, self.n(seq, i + 2)? * u])
    }
    /// A point entity (116) or direction (123), placed.
    fn point_entity(&self, seq: i64, xf: &Xf) -> R<V3> {
        let x = xf.then(&self.own_xf(seq, 0)?);
        Ok(x.point(self.pt(seq, 1)?))
    }
    fn dir_entity(&self, seq: i64, xf: &Xf) -> R<V3> {
        let x = xf.then(&self.own_xf(seq, 0)?);
        unit(x.dir([self.n(seq, 1)?, self.n(seq, 2)?, self.n(seq, 3)?])).ok_or_else(|| format!("entity {seq}: zero direction"))
    }
    /// A direction entity (123) used as a plane normal, transformed by the inverse transpose.
    fn normal_dir_entity(&self, seq: i64, xf: &Xf) -> R<V3> {
        let x = xf.then(&self.own_xf(seq, 0)?);
        unit(x.normal([self.n(seq, 1)?, self.n(seq, 2)?, self.n(seq, 3)?])).ok_or_else(|| format!("entity {seq}: zero direction"))
    }

    /// Curve segments of a model-space curve entity (composite curves give several).
    fn curve(&mut self, seq: i64, xf: &Xf, depth: usize) -> R<Vec<Seg>> {
        if depth > MAX_DEPTH {
            return Err("curves nested too deeply".into());
        }
        self.curve_work = self.curve_work.saturating_add(1);
        if self.curve_work > MAX_CURVE_WORK {
            return Err("the file's curves are too complex".into());
        }
        let out = self.curve_parts(seq, xf, depth)?;
        self.curve_work = self.curve_work.saturating_add(out.len());
        if self.curve_work > MAX_CURVE_WORK {
            return Err("a curve has too many segments".into());
        }
        Ok(out)
    }

    fn line_segment(&mut self, a: V3, b: V3) -> R<Option<Seg>> {
        let delta = sub(b, a);
        let len = norm(delta);
        if !(len > 0.0) {
            return Ok(None);
        }
        let (pa, d) = (self.o.point(a), unit(delta).ok_or("zero-length line")?);
        let dd = self.o.dir(d);
        let v = self.o.add(format!("VECTOR('',#{dd},{})", r(len)));
        let c = self.o.add(format!("LINE('',#{pa},#{v})"));
        Ok(Some(Seg::along(c, |t| add(a, mul(delta, t)))))
    }

    /// Model-space IGES linear paths: form 11 uses a shared Z, form 12 XYZ tuples.
    fn linear_path(&mut self, seq: i64, form: i64, x: &Xf) -> R<Vec<Seg>> {
        let (stride, start, z) = match (form, self.i(seq, 1)?) {
            (11, 1) => (2, 4, self.n(seq, 3)? * self.f.unit),
            (12, 2) => (3, 3, 0.0),
            _ => return Err(format!("entity {seq}: invalid linear path interpretation")),
        };
        let n = usize::try_from(self.i(seq, 2)?)
            .ok()
            .filter(|n| (2..=MAX_LIST).contains(n))
            .ok_or_else(|| format!("entity {seq}: invalid linear path point count"))?;
        if self.p(seq)?.len() < start + stride * n {
            return Err(format!("entity {seq}: truncated linear path"));
        }
        // Charge the attempted segments, including coincident pairs and a
        // partially decoded path, against the shared document work budget.
        self.curve_work = self.curve_work.saturating_add(n - 1);
        if self.curve_work > MAX_CURVE_WORK {
            return Err("a curve has too many segments".into());
        }
        let point = |this: &Self, n: usize| -> R<V3> {
            let i = start + stride * n;
            let p = if stride == 2 { [this.n(seq, i)? * this.f.unit, this.n(seq, i + 1)? * this.f.unit, z] } else { this.pt(seq, i)? };
            Ok(x.point(p))
        };
        let mut a = point(self, 0)?;
        let mut segments = Vec::new();
        let watch = crate::watch::current();
        for i in 1..n {
            if i % 4096 == 0 && watch.as_ref().is_some_and(|w| w.cancelled()) {
                return Err("IGES import cancelled".into());
            }
            let b = point(self, i)?;
            if let Some(seg) = self.line_segment(a, b)? {
                segments.push(seg);
            }
            a = b;
        }
        // The outer curve wrapper counts these emitted segments itself.
        // Only the work not represented by an emitted segment stays charged here.
        self.curve_work -= segments.len();
        Ok(segments)
    }

    fn curve_parts(&mut self, seq: i64, xf: &Xf, depth: usize) -> R<Vec<Seg>> {
        let de = self.de(seq)?;
        let x = xf.then(&self.own_xf(seq, 0)?);
        match de.typ {
            110 => {
                let (a, b) = (x.point(self.pt(seq, 1)?), x.point(self.pt(seq, 4)?));
                Ok(self.line_segment(a, b)?.into_iter().collect())
            }
            106 if matches!(de.form, 11 | 12) => self.linear_path(seq, de.form, &x),
            100 => {
                require_uniform_scale(&x, seq, "円弧 (Type 100)")?;
                let Arc { c, rad, a0, a1 } = self.arc(seq)?;
                let zt = c[2];
                let at = |t: f64| x.point([c[0] + rad * t.cos(), c[1] + rad * t.sin(), zt]);
                let xa = unit(x.dir([1.0, 0.0, 0.0])).ok_or("degenerate arc frame")?;
                let [xx, xy, xz] = xa;
                let [yx, yy, yz] = unit(x.dir([0.0, 1.0, 0.0])).ok_or("degenerate arc frame")?;
                // A STEP placement's Y is Z × X. Derive Z from the two transformed
                // in-plane tangents so a left-handed IGES 124 placement does not
                // turn the authored sweep into its complementary arc.
                let z = unit([xy * yz - xz * yy, xz * yx - xx * yz, xx * yy - xy * yx]).ok_or("degenerate arc frame")?;
                let ax = self.o.placement(x.point(c), z, xa);
                let cid = self.o.add(format!("CIRCLE('',#{ax},{})", r(rad * x.scale())));
                Ok(vec![Seg::along(cid, |t| at(a0 + (a1 - a0) * t))])
            }
            102 => {
                // A composite curve that contains itself, directly or through another, would
                // expand until the depth cap; refusing it on the way down is clearer.
                if self.composites.contains(&seq) {
                    return Err(format!("entity {seq}: composite curve contains itself"));
                }
                let n = self.i(seq, 1)?.clamp(0, MAX_LIST as i64) as usize;
                let mut out = Vec::new();
                self.composites.push(seq);
                let r = (|| {
                    for k in 0..n {
                        let s = self.i(seq, 2 + k)?;
                        out.extend(self.curve(s, &x, depth + 1)?);
                    }
                    Ok(out)
                })();
                self.composites.pop();
                r
            }
            126 => {
                let nb = self.nurbs_curve(seq, &x)?;
                let (t0, t1) = nb.range();
                for k in 0..=4 {
                    nb.eval(t0 + (t1 - t0) * k as f64 / 4.0).ok_or_else(|| format!("entity {seq}: B-spline cannot be evaluated"))?;
                }
                let c = self.write_nurbs_curve(&nb);
                Ok(vec![Seg::along(c, |t| nb.eval(t0 + (t1 - t0) * t).unwrap_or([0.0; 3]))])
            }
            104 => {
                if de.form != 1 {
                    return Err(format!("entity {seq}: conic arc form {} is not read", de.form));
                }
                require_uniform_scale(&x, seq, "円錐曲線 (Type 104)")?;
                let coeff = [self.n(seq, 1)?, self.n(seq, 2)?, self.n(seq, 3)?, self.n(seq, 4)?, self.n(seq, 5)?, self.n(seq, 6)?];
                let ellipse = ConicEllipse::from_coefficients(coeff).ok_or_else(|| format!("entity {seq}: invalid ellipse coefficients"))?;
                let u = self.f.unit;
                let center = [ellipse.center[0] * u, ellipse.center[1] * u, self.n(seq, 7)? * u];
                let [ra, rb] = ellipse.radii.map(|r| r * u);
                if !center.iter().all(|v| v.is_finite()) || !ra.is_finite() || ra <= 0.0 || !rb.is_finite() || rb <= 0.0 {
                    return Err(format!("entity {seq}: ellipse is outside the representable range"));
                }
                let parameter = |field: usize| -> R<f64> {
                    let p = [self.n(seq, field)? * u, self.n(seq, field + 1)? * u, center[2]];
                    let delta = sub(p, center);
                    Ok((dot(delta, ellipse.axis_y) / rb).atan2(dot(delta, ellipse.axis_x) / ra))
                };
                let t0 = parameter(8)?;
                let mut t1 = parameter(10)?;
                while t1 <= t0 + 1e-12 {
                    t1 += std::f64::consts::TAU;
                }
                let at = |t: f64| x.point(add(center, add(mul(ellipse.axis_x, ra * t.cos()), mul(ellipse.axis_y, rb * t.sin()))));
                let z = unit(x.dir([0.0, 0.0, 1.0])).ok_or("degenerate ellipse frame")?;
                let xa = unit(x.dir(ellipse.axis_x)).ok_or("degenerate ellipse frame")?;
                let ax = self.o.placement(x.point(center), z, xa);
                let k = x.scale();
                let cid = if (ra - rb).abs() < 1e-12 * ra {
                    self.o.add(format!("CIRCLE('',#{ax},{})", r(ra * k)))
                } else {
                    self.o.add(format!("ELLIPSE('',#{ax},{},{})", r(ra * k), r(rb * k)))
                };
                Ok(vec![Seg::along(cid, |t| at(t0 + (t1 - t0) * t))])
            }
            130 => Err(format!("entity {seq}: offset curves are not read")),
            t => Err(format!("curve type {t} is not read")),
        }
    }

    /// A circular arc (100) in its definition plane, in millimetres.
    fn arc(&self, seq: i64) -> R<Arc> {
        let u = self.f.unit;
        let zt = self.n(seq, 1)? * u;
        let c = [self.n(seq, 2)? * u, self.n(seq, 3)? * u, zt];
        let s = [self.n(seq, 4)? * u, self.n(seq, 5)? * u, zt];
        let e = [self.n(seq, 6)? * u, self.n(seq, 7)? * u, zt];
        let rad = norm(sub(s, c));
        if !(rad > 0.0) {
            return Err(format!("entity {seq}: arc of zero radius"));
        }
        let a0 = (s[1] - c[1]).atan2(s[0] - c[0]);
        let mut a1 = (e[1] - c[1]).atan2(e[0] - c[0]);
        while a1 <= a0 + 1e-12 {
            a1 += std::f64::consts::TAU;
        }
        Ok(Arc { c, rad, a0, a1 })
    }

    /// A surface of revolution (120) whose generatrix is the circular arc `seq`, about the axis
    /// through `o` along `d`. A STEP surface of revolution turns the whole of its curve, and the
    /// whole circle turns into a whole sphere or torus (a sphere twice over when the arc is
    /// centred on the axis): the face's trim cannot pick its piece out of that, and the face
    /// meshed as the full ball. An arc in a plane through the axis is a sphere or a torus; any
    /// other arc turns as an exact rational B-spline of just the arc.
    fn revolved_arc(&mut self, seq: i64, xf: &Xf, o: V3, d: V3) -> R<u64> {
        let x = xf.then(&self.own_xf(seq, 0)?);
        require_uniform_scale(&x, seq, "円弧 (Type 100)")?;
        let arc = self.arc(seq)?;
        let n = unit(x.dir([0.0, 0.0, 1.0])).ok_or("degenerate arc frame")?;
        let (centre, rad) = (x.point(arc.c), arc.rad * x.scale());
        let off = sub(centre, o);
        let h = dot(off, d);
        let rho = norm(sub(off, mul(d, h)));
        let tol = self.tol.max(rad * 1e-9);
        if dot(n, d).abs() < 1e-7 && dot(off, n).abs() <= tol {
            let ax = self.o.placement(add(o, mul(d, h)), d, perp(d));
            if rho <= tol {
                return Ok(self.o.add(format!("SPHERICAL_SURFACE('',#{ax},{})", r(rad))));
            }
            if rad < rho {
                return Ok(self.o.add(format!("TOROIDAL_SURFACE('',#{ax},{},{})", r(rho), r(rad))));
            }
        }
        let nb = arc.nurbs(&x);
        let curve = self.write_nurbs_curve(&nb);
        let (pa, dd) = (self.o.point(o), self.o.dir(d));
        let a1 = self.o.add(format!("AXIS1_PLACEMENT('',#{pa},#{dd})"));
        Ok(self.o.add(format!("SURFACE_OF_REVOLUTION('',#{curve},#{a1})")))
    }

    fn nurbs_curve(&self, seq: i64, x: &Xf) -> R<Nurbs> {
        self.nurbs_curve_in(seq, x, self.f.unit)
    }
    fn nurbs_curve_in(&self, seq: i64, x: &Xf, unit: f64) -> R<Nurbs> {
        /// Knot spans shorter than this are moved onto (0, 1).
        const MIN_KNOT_SPAN: f64 = 1e-4;
        let k = self.i(seq, 1)?;
        let m = self.i(seq, 2)?;
        if !(0..=MAX_LIST as i64).contains(&k) || !(1..=32).contains(&m) || m > k.max(1) + 1 {
            return Err(format!("entity {seq}: bad B-spline size"));
        }
        let (k, m) = (k as usize, m as usize);
        let nk = k + m + 2;
        let mut knots = Vec::with_capacity(nk);
        for j in 0..nk {
            knots.push(self.n(seq, 7 + j)?);
        }
        let base_w = 7 + nk;
        let base_p = base_w + k + 1;
        let mut pts = Vec::with_capacity(k + 1);
        for j in 0..=k {
            let w = self.n(seq, base_w + j)?;
            if !(w > 0.0) {
                return Err(format!("entity {seq}: non-positive weight"));
            }
            let p = x.point(self.pt_in(seq, base_p + 3 * j, unit)?);
            pts.push([p[0] * w, p[1] * w, p[2] * w, w]);
        }
        if knots.windows(2).any(|w| w[1] < w[0]) {
            return Err(format!("entity {seq}: knots out of order"));
        }
        let mut nb = Nurbs { deg: m, knots, pts };
        let (a, b) = nb.range();
        let span = b - a;
        if !span.is_finite() || span <= 0.0 {
            return Err(format!("entity {seq}: empty parameter range"));
        }
        // Type 126 stores its start/end after the last control point. The
        // parameter interval need not span the entire knot domain.
        let first_trim = base_p + 3 * (k + 1);
        let mut start = self.n(seq, first_trim)?;
        let mut end = self.n(seq, first_trim + 1)?;
        if start < a || end > b || end <= start {
            return Err(format!("entity {seq}: invalid B-spline trim interval"));
        }
        let trimmed = start != a || end != b;
        // The STEP side merges very close knots. Normalise tiny knot spans
        // before inserting cuts, applying the same map to both trim limits.
        if span < MIN_KNOT_SPAN {
            let map = |t: f64| (t - a) / span;
            for knot in &mut nb.knots {
                *knot = map(*knot);
            }
            start = map(start);
            end = map(end);
        }
        if trimmed {
            nb.restrict(start, end).map_err(|error| format!("entity {seq}: {error}"))?;
            // A small retained span can lie inside a wider base domain.
            if end - start < MIN_KNOT_SPAN {
                for knot in &mut nb.knots {
                    *knot = (*knot - start) / (end - start);
                }
            }
        }
        Ok(nb)
    }

    fn knot_text(knots: &[f64]) -> (String, String) {
        let mut ks: Vec<f64> = Vec::new();
        let mut ms: Vec<usize> = Vec::new();
        for &k in knots {
            match ks.last() {
                Some(&l) if (k - l).abs() <= 1e-14 * (1.0 + k.abs()) => {
                    if let Some(m) = ms.last_mut() {
                        *m += 1;
                    }
                }
                _ => {
                    ks.push(k);
                    ms.push(1);
                }
            }
        }
        (ms.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(","), ks.iter().map(|k| r(*k)).collect::<Vec<_>>().join(","))
    }

    fn write_nurbs_curve(&mut self, nb: &Nurbs) -> u64 {
        let ids: Vec<String> = nb.pts.iter().map(|h| format!("#{}", self.o.point([h[0] / h[3], h[1] / h[3], h[2] / h[3]]))).collect();
        let (ms, ks) = Self::knot_text(&nb.knots);
        let rational = nb.pts.iter().any(|h| (h[3] - 1.0).abs() > 1e-12);
        if rational {
            let ws: Vec<String> = nb.pts.iter().map(|h| r(h[3])).collect();
            self.o.add(format!(
                "(BOUNDED_CURVE()B_SPLINE_CURVE({},({}),.UNSPECIFIED.,.U.,.U.)B_SPLINE_CURVE_WITH_KNOTS(({ms}),({ks}),.UNSPECIFIED.)CURVE()GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_CURVE(({}))REPRESENTATION_ITEM(''))",
                nb.deg,
                ids.join(","),
                ws.join(",")
            ))
        } else {
            self.o.add(format!("B_SPLINE_CURVE_WITH_KNOTS('',{},({}),.UNSPECIFIED.,.U.,.U.,({ms}),({ks}),.UNSPECIFIED.)", nb.deg, ids.join(",")))
        }
    }

    /// A surface entity as a STEP surface id.
    fn surface(&mut self, seq: i64, xf: &Xf) -> R<u64> {
        let key = (usize::try_from(seq).unwrap_or(0), xf_key(xf));
        if let Some(id) = self.surf_cache.get(&key) {
            return Ok(*id);
        }
        let id = self.surface_new(seq, xf)?;
        self.surf_cache.insert(key, id);
        Ok(id)
    }

    fn surface_new(&mut self, seq: i64, xf: &Xf) -> R<u64> {
        let de = self.de(seq)?;
        let x = xf.then(&self.own_xf(seq, 0)?);
        let u = self.f.unit;
        let k = x.scale();
        match de.typ {
            128 => {
                let (k1, k2, m1, m2) = (self.i(seq, 1)?, self.i(seq, 2)?, self.i(seq, 3)?, self.i(seq, 4)?);
                if !(0..=4096).contains(&k1) || !(0..=4096).contains(&k2) || !(1..=32).contains(&m1) || !(1..=32).contains(&m2) {
                    return Err(format!("entity {seq}: bad B-spline surface size"));
                }
                let (k1, k2, m1, m2) = (k1 as usize, k2 as usize, m1 as usize, m2 as usize);
                if (k1 + 1) * (k2 + 1) > MAX_LIST {
                    return Err(format!("entity {seq}: B-spline surface too large"));
                }
                let (n1, n2) = (k1 + m1 + 2, k2 + m2 + 2);
                let mut s_knots = Vec::new();
                for j in 0..n1 {
                    s_knots.push(self.n(seq, 10 + j)?);
                }
                let mut t_knots = Vec::new();
                for j in 0..n2 {
                    t_knots.push(self.n(seq, 10 + n1 + j)?);
                }
                let base_w = 10 + n1 + n2;
                let cnt = (k1 + 1) * (k2 + 1);
                let base_p = base_w + cnt;
                // IGES runs the first index fastest: entry (i, j) is at j * (k1 + 1) + i.
                let mut rows = Vec::new();
                let mut wrows = Vec::new();
                let mut rational = false;
                for i in 0..=k1 {
                    let mut row = Vec::new();
                    let mut wrow = Vec::new();
                    for j in 0..=k2 {
                        let idx = j * (k1 + 1) + i;
                        let w = self.n(seq, base_w + idx)?;
                        if !(w > 0.0) {
                            return Err(format!("entity {seq}: non-positive weight"));
                        }
                        rational |= (w - 1.0).abs() > 1e-12;
                        let p = x.point(self.pt(seq, base_p + 3 * idx)?);
                        row.push(format!("#{}", self.o.point(p)));
                        wrow.push(r(w));
                    }
                    rows.push(format!("({})", row.join(",")));
                    wrows.push(format!("({})", wrow.join(",")));
                }
                let (ms, ks) = Self::knot_text(&s_knots);
                let (mt_, kt) = Self::knot_text(&t_knots);
                Ok(if rational {
                    self.o.add(format!(
                        "(BOUNDED_SURFACE()B_SPLINE_SURFACE({m1},{m2},({}),.UNSPECIFIED.,.U.,.U.,.U.)B_SPLINE_SURFACE_WITH_KNOTS(({ms}),({mt_}),({ks}),({kt}),.UNSPECIFIED.)GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_SURFACE(({}))REPRESENTATION_ITEM('')SURFACE())",
                        rows.join(","),
                        wrows.join(",")
                    ))
                } else {
                    self.o.add(format!(
                        "B_SPLINE_SURFACE_WITH_KNOTS('',{m1},{m2},({}),.UNSPECIFIED.,.U.,.U.,.U.,({ms}),({mt_}),({ks}),({kt}),.UNSPECIFIED.)",
                        rows.join(",")
                    ))
                })
            }
            108 => {
                let n = [self.n(seq, 1)?, self.n(seq, 2)?, self.n(seq, 3)?];
                let d = self.n(seq, 4)? * u;
                let nn = unit(n).ok_or_else(|| format!("entity {seq}: plane without a normal"))?;
                let o = mul(nn, d / norm(n));
                let (o, z) = (x.point(o), unit(x.normal(nn)).ok_or("degenerate plane")?);
                let ax = self.o.placement(o, z, perp(z));
                Ok(self.o.add(format!("PLANE('',#{ax})")))
            }
            190 => {
                let o = self.point_entity(self.i(seq, 1)?, &x)?;
                let z = self.normal_dir_entity(self.i(seq, 2)?, &x)?;
                let xd = match self.i(seq, 3) {
                    Ok(p) if p > 0 && de.form == 1 => self.dir_entity(p, &x).unwrap_or_else(|_| perp(z)),
                    _ => perp(z),
                };
                let ax = self.o.placement(o, z, xd);
                Ok(self.o.add(format!("PLANE('',#{ax})")))
            }
            192 | 194 => {
                require_uniform_scale(&x, seq, "円筒・円錐面 (Type 192/194)")?;
                let o = self.point_entity(self.i(seq, 1)?, &x)?;
                let z = self.dir_entity(self.i(seq, 2)?, &x)?;
                let rad = self.n(seq, 3)? * u * k;
                let (angle, ref_field) = if de.typ == 194 { (self.n(seq, 4)?.to_radians(), 5) } else { (0.0, 4) };
                let xd = match self.i(seq, ref_field) {
                    Ok(p) if p > 0 && de.form == 1 => self.dir_entity(p, &x).unwrap_or_else(|_| perp(z)),
                    _ => perp(z),
                };
                let ax = self.o.placement(o, z, xd);
                Ok(if de.typ == 192 {
                    self.o.add(format!("CYLINDRICAL_SURFACE('',#{ax},{})", r(rad)))
                } else {
                    self.o.add(format!("CONICAL_SURFACE('',#{ax},{},{})", r(rad), r(angle)))
                })
            }
            196 => {
                require_uniform_scale(&x, seq, "球面 (Type 196)")?;
                let o = self.point_entity(self.i(seq, 1)?, &x)?;
                let rad = self.n(seq, 2)? * u * k;
                let (z, xd) = match (self.i(seq, 3), self.i(seq, 4)) {
                    (Ok(a), Ok(b)) if a > 0 && b > 0 && de.form == 1 => (self.dir_entity(a, &x)?, self.dir_entity(b, &x)?),
                    _ => (
                        unit(x.dir([0.0, 0.0, 1.0])).ok_or("degenerate sphere frame")?,
                        unit(x.dir([1.0, 0.0, 0.0])).ok_or("degenerate sphere frame")?,
                    ),
                };
                let ax = self.o.placement(o, z, xd);
                Ok(self.o.add(format!("SPHERICAL_SURFACE('',#{ax},{})", r(rad))))
            }
            198 => {
                require_uniform_scale(&x, seq, "トーラス面 (Type 198)")?;
                let o = self.point_entity(self.i(seq, 1)?, &x)?;
                let z = self.dir_entity(self.i(seq, 2)?, &x)?;
                let (big, small) = (self.n(seq, 3)? * u * k, self.n(seq, 4)? * u * k);
                let xd = match self.i(seq, 5) {
                    Ok(p) if p > 0 && de.form == 1 => self.dir_entity(p, &x).unwrap_or_else(|_| perp(z)),
                    _ => perp(z),
                };
                let ax = self.o.placement(o, z, xd);
                Ok(self.o.add(format!("TOROIDAL_SURFACE('',#{ax},{},{})", r(big), r(small))))
            }
            120 => {
                require_uniform_scale(&x, seq, "回転面 (Type 120)")?;
                // Axis line, generatrix, start and end angles (the face's trim bounds the turn).
                let axis = self.i(seq, 1)?;
                let generatrix = self.i(seq, 2)?;
                if self.de(axis)?.typ != 110 {
                    return Err(format!("entity {seq}: revolution axis is not a line"));
                }
                let ax_x = x.then(&self.own_xf(axis, 0)?);
                let (a, b) = (ax_x.point(self.pt(axis, 1)?), ax_x.point(self.pt(axis, 4)?));
                let d = unit(sub(b, a)).ok_or("zero-length revolution axis")?;
                if self.de(generatrix)?.typ == 100 {
                    return self.revolved_arc(generatrix, &x, a, d);
                }
                let segs = self.curve(generatrix, &x, 1)?;
                let [seg] = segs.as_slice() else {
                    return Err(format!("entity {seq}: composite generatrix is not read"));
                };
                let (pa, dd) = (self.o.point(a), self.o.dir(d));
                let a1 = self.o.add(format!("AXIS1_PLACEMENT('',#{pa},#{dd})"));
                Ok(self.o.add(format!("SURFACE_OF_REVOLUTION('',#{},#{a1})", seg.curve)))
            }
            122 => {
                let segs = self.curve(self.i(seq, 1)?, &x, 1)?;
                let [seg] = segs.as_slice() else {
                    return Err(format!("entity {seq}: composite directrix is not read"));
                };
                let end = x.point(self.pt(seq, 2)?);
                let v = sub(end, seg.a);
                let d = unit(v).ok_or("zero-length extrusion")?;
                let dd = self.o.dir(d);
                let vec = self.o.add(format!("VECTOR('',#{dd},{})", r(norm(v))));
                Ok(self.o.add(format!("SURFACE_OF_LINEAR_EXTRUSION('',#{},#{vec})", seg.curve)))
            }
            118 => Err(format!("entity {seq}: ruled surfaces are not read yet")),
            140 => Err(format!("entity {seq}: offset surfaces are not read")),
            t => Err(format!("surface type {t} is not read")),
        }
    }

    /// The start point of a curve in a surface's parameter space (the B curve of a curve on a
    /// surface, 142): its (u, v) are the first two coordinates. Lines, arcs, B-splines and
    /// composites of them, as the specification lists for parameter-space curves.
    fn param_start(&self, seq: i64, depth: usize) -> R<V3> {
        if depth > MAX_DEPTH {
            return Err("parameter-space curves nested too deeply".into());
        }
        let de = self.de(seq)?;
        let x = self.own_xf_in(seq, 0, 1.0)?;
        let p = match de.typ {
            110 => self.pt_in(seq, 1, 1.0)?,
            100 => [self.n(seq, 4)?, self.n(seq, 5)?, self.n(seq, 1)?],
            126 => {
                let nb = self.nurbs_curve_in(seq, &Xf::ID, 1.0)?;
                nb.eval(nb.range().0).ok_or_else(|| format!("entity {seq}: B-spline cannot be evaluated"))?
            }
            102 if self.i(seq, 1)? > 0 => self.param_start(self.i(seq, 2)?, depth + 1)?,
            t => return Err(format!("parameter-space curve type {t} is not read")),
        };
        Ok(x.point(p))
    }

    /// The point of a B-spline surface (128) at parameters (u, v), placed as `surface` places it.
    fn surface_point(&self, seq: i64, xf: &Xf, u: f64, v: f64) -> R<V3> {
        if self.de(seq)?.typ != 128 {
            return Err(format!("entity {seq}: only B-spline surfaces are evaluated"));
        }
        let x = xf.then(&self.own_xf(seq, 0)?);
        let (k1, k2, m1, m2) = (self.i(seq, 1)?, self.i(seq, 2)?, self.i(seq, 3)?, self.i(seq, 4)?);
        if !(0..=4096).contains(&k1) || !(0..=4096).contains(&k2) || !(1..=32).contains(&m1) || !(1..=32).contains(&m2) {
            return Err(format!("entity {seq}: bad B-spline surface size"));
        }
        let (k1, k2, m1, m2) = (k1 as usize, k2 as usize, m1 as usize, m2 as usize);
        let count =
            (k1 + 1).checked_mul(k2 + 1).filter(|&count| count <= MAX_LIST).ok_or_else(|| format!("entity {seq}: B-spline surface too large"))?;
        let (n1, n2) = (k1 + m1 + 2, k2 + m2 + 2);
        let s_knots: Vec<f64> = (0..n1).map(|j| self.n(seq, 10 + j)).collect::<R<_>>()?;
        let t_knots: Vec<f64> = (0..n2).map(|j| self.n(seq, 10 + n1 + j)).collect::<R<_>>()?;
        let base_w = 10 + n1 + n2;
        let base_p = base_w + count;
        // Each row of the net at u, then the column of those points at v (homogeneous, so the
        // weights combine as the rational tensor product does).
        let mut column = Vec::with_capacity(k2 + 1);
        for j in 0..=k2 {
            let mut row = Vec::with_capacity(k1 + 1);
            for i in 0..=k1 {
                let idx = j * (k1 + 1) + i;
                let w = self.n(seq, base_w + idx)?;
                let p = x.point(self.pt(seq, base_p + 3 * idx)?);
                row.push([p[0] * w, p[1] * w, p[2] * w, w]);
            }
            let h = Nurbs { deg: m1, knots: s_knots.clone(), pts: row }.eval_h(u).ok_or("surface cannot be evaluated")?;
            column.push(h);
        }
        Nurbs { deg: m2, knots: t_knots, pts: column }.eval(v).ok_or_else(|| "surface cannot be evaluated".into())
    }

    /// The natural boundary of a B-spline surface (its four edge curves), for trimmed surfaces
    /// with no outer curve.
    fn natural_boundary(&mut self, seq: i64, xf: &Xf) -> R<Vec<Seg>> {
        let de = self.de(seq)?;
        if de.typ != 128 {
            return Err(format!("entity {seq}: an untrimmed {} surface has no boundary", de.typ));
        }
        let x = xf.then(&self.own_xf(seq, 0)?);
        let (k1, k2, m1, m2) = (self.i(seq, 1)?, self.i(seq, 2)?, self.i(seq, 3)?, self.i(seq, 4)?);
        if !(0..=4096).contains(&k1) || !(0..=4096).contains(&k2) || !(1..=32).contains(&m1) || !(1..=32).contains(&m2) {
            return Err(format!("entity {seq}: bad B-spline surface size"));
        }
        let (k1, k2, m1, m2) = (k1 as usize, k2 as usize, m1 as usize, m2 as usize);
        let count =
            (k1 + 1).checked_mul(k2 + 1).filter(|&count| count <= MAX_LIST).ok_or_else(|| format!("entity {seq}: B-spline surface too large"))?;
        let (n1, n2) = (k1 + m1 + 2, k2 + m2 + 2);
        let s_knots: Vec<f64> = (0..n1).map(|j| self.n(seq, 10 + j)).collect::<R<_>>()?;
        let t_knots: Vec<f64> = (0..n2).map(|j| self.n(seq, 10 + n1 + j)).collect::<R<_>>()?;
        let base_w = 10 + n1 + n2;
        let base_p = base_w + count;
        let bounds = base_p + 3 * count;
        let (u0, u1, v0, v1) = (self.n(seq, bounds)?, self.n(seq, bounds + 1)?, self.n(seq, bounds + 2)?, self.n(seq, bounds + 3)?);
        let (su0, su1, tv0, tv1) = (s_knots[m1], s_knots[k1 + 1], t_knots[m2], t_knots[k2 + 1]);
        if u0 < su0 || u1 > su1 || u1 <= u0 || v0 < tv0 || v1 > tv1 || v1 <= v0 || !(su1 - su0).is_finite() || !(tv1 - tv0).is_finite() {
            return Err(format!("entity {seq}: invalid B-spline surface parameter rectangle"));
        }
        let h = |i: usize, j: usize| -> R<[f64; 4]> {
            let idx = j * (k1 + 1) + i;
            let w = self.n(seq, base_w + idx)?;
            let p = x.point(self.pt(seq, base_p + 3 * idx)?);
            Ok([p[0] * w, p[1] * w, p[2] * w, w])
        };
        // Clamped knot vectors: the boundary rows are the boundary curves.
        let row = |j: usize| -> R<Nurbs> { Ok(Nurbs { deg: m1, knots: s_knots.clone(), pts: (0..=k1).map(|i| h(i, j)).collect::<R<_>>()? }) };
        let col = |i: usize| -> R<Nurbs> { Ok(Nurbs { deg: m2, knots: t_knots.clone(), pts: (0..=k2).map(|j| h(i, j)).collect::<R<_>>()? }) };
        // Counter-clockwise in parameter space: v = v0 forward, u = u1 forward, v = v1 back, u = u0 back.
        let curves = if (u0, u1, v0, v1) == (su0, su1, tv0, tv1) {
            [(row(0)?, false), (col(k1)?, false), (row(k2)?, true), (col(0)?, true)]
        } else {
            // A bilinear carrier is bilinear in homogeneous coordinates.
            // The four edges of its exact subrectangle need only its four
            // evaluated corners; re-interpolating Euclidean points would
            // discard rational weights.
            if (k1, k2, m1, m2) != (1, 1, 1, 1) || s_knots != [su0, su0, su1, su1] || t_knots != [tv0, tv0, tv1, tv1] {
                return Err(format!("entity {seq}: restricted natural boundary supported only for bilinear surfaces"));
            }
            let a = row(0)?;
            let b = row(1)?;
            let point = |u, v| -> R<[f64; 4]> {
                let lo = a.eval_h(u).ok_or("B-spline surface boundary cannot be evaluated")?;
                let hi = b.eval_h(u).ok_or("B-spline surface boundary cannot be evaluated")?;
                let t = (v - tv0) / (tv1 - tv0);
                Ok(std::array::from_fn(|i| (1.0 - t) * lo[i] + t * hi[i]))
            };
            let [a, b, c, d] = [point(u0, v0)?, point(u1, v0)?, point(u1, v1)?, point(u0, v1)?];
            let side = |a, b| Nurbs { deg: 1, knots: vec![0.0, 0.0, 1.0, 1.0], pts: vec![a, b] };
            [(side(a, b), false), (side(b, c), false), (side(d, c), true), (side(a, d), true)]
        };
        let mut out = Vec::new();
        for (nb, rev) in curves {
            let (t0, t1) = nb.range();
            let ev = |t: f64| nb.eval(t0 + (t1 - t0) * t);
            let (Some(a), Some(b), Some(mid)) = (ev(0.0), ev(1.0), ev(0.5)) else {
                return Err("boundary cannot be evaluated".into());
            };
            if norm(sub(a, b)) <= self.tol && norm(sub(a, mid)) <= self.tol {
                continue; // a pole
            }
            let c = self.write_nurbs_curve(&nb);
            let seg = Seg::along(c, |t| ev(t).unwrap_or([0.0; 3]));
            out.push(if rev { seg.reversed() } else { seg });
        }
        Ok(out)
    }
}

/// An edge after sewing: STEP curve, end vertices, sample points (curve direction).
struct Edge {
    curve: u64,
    /// The curve runs from `v[1]` to `v[0]`.
    rev: bool,
    v: [usize; 2],
    q: V3,
    mid: V3,
}

/// A face being assembled: surface, sense, loops of (edge, forward), colour.
struct FaceB {
    surface: u64,
    sense: bool,
    loops: Vec<Vec<(usize, bool)>>,
    color: Option<[f32; 3]>,
}

struct Sewer {
    tol: f64,
    verts: Vec<V3>,
    grid: HashMap<[i64; 3], Vec<usize>>,
    edges: Vec<Edge>,
    by_ends: HashMap<(usize, usize), Vec<usize>>,
}

impl Sewer {
    fn key(&self, p: V3) -> [i64; 3] {
        // Neighbouring buckets are this key plus or minus one, so leave room for that: a
        // coordinate near f64's range saturates the cast and the addition would overflow.
        let c = |x: f64| (x / self.tol).floor().clamp(-9e15, 9e15) as i64;
        [c(p[0]), c(p[1]), c(p[2])]
    }
    /// The vertex within the tolerance of `p`, if there is one.
    fn find(&self, p: V3) -> Option<usize> {
        let key = self.key(p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(list) = self.grid.get(&[key[0] + dx, key[1] + dy, key[2] + dz]) {
                        for &i in list {
                            if self.verts.get(i).is_some_and(|q| norm(sub(*q, p)) <= self.tol) {
                                return Some(i);
                            }
                        }
                    }
                }
            }
        }
        None
    }
    fn vertex(&mut self, p: V3) -> usize {
        if let Some(i) = self.find(p) {
            return i;
        }
        let key = self.key(p);
        self.verts.push(p);
        self.grid.entry(key).or_default().push(self.verts.len() - 1);
        self.verts.len() - 1
    }
    /// The edge for a segment (an existing one when another face already has it) and whether
    /// the segment runs along it.
    fn edge(&mut self, s: &Seg) -> (usize, bool) {
        let (a, b) = (self.vertex(s.a), self.vertex(s.b));
        let key = (a.min(b), a.max(b));
        let close = |x: V3, y: V3| norm(sub(x, y)) <= self.tol * 10.0 + 1e-9;
        if let Some(list) = self.by_ends.get(&key) {
            for &e in list {
                let Some(ed) = self.edges.get(e) else {
                    continue;
                };
                if !close(ed.mid, s.mid) {
                    continue;
                }
                let fwd = if a != b {
                    ed.v[0] == a
                } else {
                    // A closed edge: compare a point a quarter of the way along.
                    close(ed.q, s.q)
                };
                return (e, fwd);
            }
        }
        self.edges.push(Edge { curve: s.curve, rev: s.rev, v: [a, b], q: s.q, mid: s.mid });
        let e = self.edges.len() - 1;
        self.by_ends.entry(key).or_default().push(e);
        (e, true)
    }
}

/// Faces flipped so that every shared edge is used once each way (the trimmed surfaces of a
/// shell need not agree on their normals).
fn orient(faces: &mut [FaceB]) {
    let mut uses: HashMap<usize, Vec<(usize, bool)>> = HashMap::new();
    for (fi, f) in faces.iter().enumerate() {
        for &(e, d) in f.loops.iter().flatten() {
            uses.entry(e).or_default().push((fi, d));
        }
    }
    let mut flip: Vec<Option<bool>> = vec![None; faces.len()];
    for start in 0..faces.len() {
        if flip[start].is_some() {
            continue;
        }
        flip[start] = Some(false);
        let mut stack = vec![start];
        while let Some(fi) = stack.pop() {
            let fl = flip[fi].unwrap_or(false);
            let Some(f) = faces.get(fi) else { continue };
            for &(e, d) in f.loops.iter().flatten() {
                let d = d != fl;
                for &(g, dg) in uses.get(&e).into_iter().flatten() {
                    if g == fi || flip[g].is_some() {
                        continue;
                    }
                    // Neighbour must run the edge the other way.
                    flip[g] = Some(dg == d);
                    stack.push(g);
                }
            }
        }
    }
    for (f, fl) in faces.iter_mut().zip(flip) {
        if fl == Some(true) {
            f.sense = !f.sense;
            for l in &mut f.loops {
                l.reverse();
                for x in l.iter_mut() {
                    x.1 = !x.1;
                }
            }
        }
    }
}

fn color_of(t: &Tr, seq: i64) -> Option<[f32; 3]> {
    let de = t.de(seq).ok()?;
    match de.color {
        c if c < 0 => {
            let p = -c;
            if t.de(p).ok()?.typ != 314 {
                return None;
            }
            let ch = |i: usize| t.n(p, i).ok().map(|x| (x / 100.0).clamp(0.0, 1.0) as f32);
            Some([ch(1)?, ch(2)?, ch(3)?])
        }
        1 => Some([0.0, 0.0, 0.0]),
        2 => Some([1.0, 0.0, 0.0]),
        3 => Some([0.0, 1.0, 0.0]),
        4 => Some([0.0, 0.0, 1.0]),
        5 => Some([1.0, 1.0, 0.0]),
        6 => Some([1.0, 0.0, 1.0]),
        7 => Some([0.0, 1.0, 1.0]),
        8 => Some([1.0, 1.0, 1.0]),
        _ => None,
    }
}

/// Write faces sewn by `sw` as a shell; the shell's id and whether it closes.
fn write_shell(o: &mut Out, sw: &Sewer, faces: &[FaceB], styles: &mut Vec<(u64, [f32; 3])>) -> (u64, bool) {
    // Vertices are written as the shell's edges use them (a sewer may hold several shells).
    let mut vids: HashMap<usize, u64> = HashMap::new();
    let mut vertex = |o: &mut Out, i: usize| -> Option<u64> {
        if let Some(id) = vids.get(&i) {
            return Some(*id);
        }
        let c = o.point(*sw.verts.get(i)?);
        let id = o.add(format!("VERTEX_POINT('',#{c})"));
        vids.insert(i, id);
        Some(id)
    };
    let mut eids: HashMap<usize, u64> = HashMap::new();
    let mut count: HashMap<usize, (usize, usize)> = HashMap::new();
    for &(e, d) in faces.iter().flat_map(|f| f.loops.iter().flatten()) {
        let c = count.entry(e).or_insert((0, 0));
        if d {
            c.0 += 1;
        } else {
            c.1 += 1;
        }
    }
    let mut fids = Vec::new();
    for f in faces {
        let mut bounds = Vec::new();
        for (k, l) in f.loops.iter().enumerate() {
            let mut oes = Vec::new();
            for &(e, d) in l {
                let Some(ed) = sw.edges.get(e) else { continue };
                let id = match eids.get(&e) {
                    Some(id) => *id,
                    None => {
                        let (Some(a), Some(b)) = (vertex(o, ed.v[0]), vertex(o, ed.v[1])) else {
                            continue;
                        };
                        let id = o.add(format!("EDGE_CURVE('',#{a},#{b},#{},{})", ed.curve, if ed.rev { ".F." } else { ".T." }));
                        eids.insert(e, id);
                        id
                    }
                };
                oes.push(format!("#{}", o.add(format!("ORIENTED_EDGE('',*,*,#{id},{})", if d { ".T." } else { ".F." }))));
            }
            if oes.is_empty() {
                continue;
            }
            let lp = o.add(format!("EDGE_LOOP('',({}))", oes.join(",")));
            let kind = if k == 0 { "FACE_OUTER_BOUND" } else { "FACE_BOUND" };
            bounds.push(format!("#{}", o.add(format!("{kind}('',#{lp},.T.)"))));
        }
        if bounds.is_empty() {
            continue;
        }
        let id = o.add(format!("ADVANCED_FACE('',({}),#{},{})", bounds.join(","), f.surface, if f.sense { ".T." } else { ".F." }));
        if let Some(c) = f.color {
            styles.push((id, c));
        }
        fids.push(format!("#{id}"));
    }
    let closed = !count.is_empty() && count.values().all(|c| *c == (1, 1));
    let kind = if closed { "CLOSED_SHELL" } else { "OPEN_SHELL" };
    (o.add(format!("{kind}('',({}))", fids.join(","))), closed)
}

/// IGES text restated as a STEP exchange (millimetres), with what could not be read.
/// This was the one importer stage outside every panic guard, so a panic here reached the CLI
/// and the wasm build, where nothing catches it.
pub fn iges_to_step(text: &str) -> std::result::Result<(String, Vec<String>), String> {
    crate::guard("IGES import", || translate(text).map_err(crate::KernelError::Invalid)).map_err(|e| match e {
        crate::KernelError::Invalid(m) => m,
        other => other.to_string(),
    })
}

fn translate(text: &str) -> std::result::Result<(String, Vec<String>), String> {
    if text.len() > MAX_IGES_BYTES {
        return Err("IGES file too large".into());
    }
    let f = parse(text)?;
    let tol = (f.resolution * f.unit).clamp(1e-6, 0.05).max(1e-5);
    let mut t = Tr {
        f: &f,
        o: Out { lines: Vec::new() },
        warnings: Vec::new(),
        tol,
        surf_cache: HashMap::new(),
        curve_work: 0,
        composites: Vec::new(),
        snapped: 0.0,
    };
    // Validate every Type 124 matrix in the file before reading any geometry: an invalid
    // transform must reject the file clearly, not become a per-face warning that drops geometry
    // or leaves other entities placed differently.
    for (&seq, de) in &f.des {
        if de.typ == 124 {
            t.xf124(seq as i64, f.unit)?;
            t.own_xf(seq as i64, 0)?;
        }
    }
    // Header: units and context.
    let mm = t.o.add("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))");
    let rad = t.o.add("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))");
    let sr = t.o.add("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())");
    let unc_line = t.o.lines.len();
    let unc = t.o.add(format!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({}),#{mm},'distance_accuracy_value','')", r(tol)));
    let ctx = t.o.add(format!(
        "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{unc}))GLOBAL_UNIT_ASSIGNED_CONTEXT((#{mm},#{rad},#{sr}))REPRESENTATION_CONTEXT('',''))"
    ));
    let mut seqs: Vec<usize> = f.des.keys().copied().collect();
    seqs.sort();
    // Entities used by others (a B-rep's faces, a trimmed surface's curves) are not roots;
    // physically dependent entities have status digits 01 in columns 3–4, but files are lax:
    // collect references instead.
    let assembly = assembly::Assembly::read(&t, &seqs)?;
    let mut solids = HashMap::new();
    let mut styles: Vec<(u64, [f32; 3])> = Vec::new();
    let mut n = 0usize;
    let mut fallback = String::new();
    let watch = crate::watch::current();
    for &s in &seqs {
        if watch.as_ref().is_some_and(|w| w.cancelled()) {
            return Err("IGES import cancelled".into());
        }
        let Some(de) = f.des.get(&s) else { continue };
        if de.typ != 186 {
            continue;
        }
        n += 1;
        let name = if let Some(name) = assembly::entity_name(&f, s) {
            name
        } else {
            fallback.clear();
            let _ = write!(fallback, "Body{n}");
            fallback.as_str()
        };
        match brep(&mut t, s as i64, &mut styles) {
            Ok((id, color)) => {
                if let Some(l) = t.o.lines.get_mut(id as usize - 1) {
                    *l = l.replacen("('',", &format!("('{}',", name.replace('\'', "''")), 1);
                }
                if let Some(c) = color {
                    styles.push((id, c));
                }
                solids.insert(s, id);
            }
            Err(e) => t.warn(format!("solid {name}: not read: {e}")),
        }
    }
    assembly.write(&mut t, &seqs, &solids, &mut styles, ctx)?;
    report_independent_curves(&mut t, &seqs);
    if t.snapped > 0.0 {
        // The STEP reader takes vertices up to ten times the stated accuracy off their curves:
        // state enough to cover the ends `close_gaps` moved, and no more.
        if let Some(l) = t.o.lines.get_mut(unc_line) {
            *l = format!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({}),#{mm},'distance_accuracy_value','')", r(tol.max(t.snapped * 0.2)));
        }
    }
    for (item, c) in styles {
        let rgb = t.o.add(format!("COLOUR_RGB('',{},{},{})", r(c[0] as f64), r(c[1] as f64), r(c[2] as f64)));
        let fasc = t.o.add(format!("FILL_AREA_STYLE_COLOUR('',#{rgb})"));
        let fas = t.o.add(format!("FILL_AREA_STYLE('',(#{fasc}))"));
        let ssfa = t.o.add(format!("SURFACE_STYLE_FILL_AREA(#{fas})"));
        let sss = t.o.add(format!("SURFACE_SIDE_STYLE('',(#{ssfa}))"));
        let ssu = t.o.add(format!("SURFACE_STYLE_USAGE(.BOTH.,#{sss})"));
        let psa = t.o.add(format!("PRESENTATION_STYLE_ASSIGNMENT((#{ssu}))"));
        t.o.add(format!("STYLED_ITEM('color',(#{psa}),#{item})"));
    }
    // The global section's native system ID (field 5) is the file's originating system.
    let native: String = f
        .native_system
        .chars()
        .filter(|c| c.is_ascii() && !c.is_ascii_control())
        .map(|c| if c == '\\' { ' ' } else { c })
        .collect::<String>()
        .replace('\'', "''");
    let mut s = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('IGES import'),'2;1');\nFILE_NAME('','',(''),(''),'SolidCraft IGES','{}','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n",
        native.trim()
    );
    for (i, l) in t.o.lines.iter().enumerate() {
        let _ = writeln!(s, "#{}={l};", i + 1);
    }
    s.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    Ok((s, t.warnings))
}

/// Stand-alone wire geometry has no translation yet. A model curve that no other entity
/// points to (not a boundary, a generatrix, a group member...) would be left out of the result
/// without a word, so name it. Pointers are integer parameters; a coordinate that happens to
/// equal a directory number is written with a decimal point and is not taken for one.
fn report_independent_curves(t: &mut Tr, seqs: &[usize]) {
    let is_curve = |d: &De| matches!(d.typ, 100 | 102 | 104 | 110 | 112 | 126 | 130) || (d.typ == 106 && matches!(d.form, 1..=3 | 11..=13 | 63));
    let curves: Vec<usize> = seqs.iter().copied().filter(|s| t.f.des.get(s).is_some_and(is_curve)).collect();
    if curves.is_empty() {
        return;
    }
    let mut referenced = std::collections::HashSet::new();
    for (&owner, params) in &t.f.params {
        for v in params.iter().skip(1).filter_map(|p| p.trim().parse::<i64>().ok()) {
            if let Ok(v) = usize::try_from(v)
                && v != owner
            {
                referenced.insert(v);
            }
        }
    }
    let dropped: Vec<usize> = curves.into_iter().filter(|s| !referenced.contains(s)).collect();
    if dropped.is_empty() {
        return;
    }
    let mut list = String::new();
    for (k, s) in dropped.iter().take(5).enumerate() {
        let typ = t.f.des.get(s).map_or(0, |d| d.typ);
        let _ = write!(list, "{}entity {s} (Type {typ})", if k == 0 { "" } else { ", " });
    }
    if dropped.len() > 5 {
        let _ = write!(list, " and {} more", dropped.len() - 5);
    }
    t.warn(format!("{} independent curve(s) not imported, stand-alone wire geometry is not supported: {list}", dropped.len()));
}

/// Sew surfaces within their owning group, keeping different parts separate.
fn sew_surfaces(
    t: &mut Tr,
    seqs: impl Iterator<Item = usize>,
    name: &str,
    styles: &mut Vec<(u64, [f32; 3])>,
    faces: &mut Vec<FaceB>,
    sw: &mut Sewer,
) -> R<Vec<u64>> {
    faces.clear();
    sw.verts.clear();
    sw.grid.clear();
    sw.edges.clear();
    sw.by_ends.clear();
    let watch = crate::watch::current();
    let mut drafts = Vec::new();
    for seq in seqs {
        if watch.as_ref().is_some_and(|w| w.cancelled()) {
            return Err("IGES import cancelled".into());
        }
        match trimmed(t, sw.tol, seq as i64) {
            Ok(face) => drafts.push(face),
            Err(e) => t.warn(format!("surface {seq}: not read: {e}")),
        }
    }
    close_gaps(t, &mut drafts, sw.tol);
    for d in drafts {
        let loops = d.loops.iter().map(|l| l.iter().map(|s| sw.edge(s)).collect()).collect();
        faces.push(FaceB { surface: d.surface, sense: true, loops, color: d.color });
    }
    if faces.is_empty() {
        return Ok(Vec::new());
    }
    orient(faces);
    // Faces that share no edge, directly or through others, are separate bodies: one shell of
    // two lumps is closed edge by edge but not a solid.
    let pieces = connected(faces);
    let name = name.replace('\'', "''");
    let mut items = Vec::with_capacity(pieces.len());
    for (k, piece) in pieces.into_iter().enumerate() {
        let (shell, closed) = write_shell(&mut t.o, sw, &piece, styles);
        let name = if k == 0 { name.clone() } else { format!("{name} {}", k + 1) };
        items.push(if closed {
            t.o.add(format!("MANIFOLD_SOLID_BREP('{name}',#{shell})"))
        } else {
            t.warn("the surfaces do not close into a solid: imported as an open body");
            t.o.add(format!("SHELL_BASED_SURFACE_MODEL('{name}',(#{shell}))"))
        });
    }
    Ok(items)
}

/// The faces in groups that share edges, taken out of `faces`.
fn connected(faces: &mut Vec<FaceB>) -> Vec<Vec<FaceB>> {
    let mut parent: Vec<usize> = (0..faces.len()).collect();
    let root = |parent: &[usize], mut i: usize| {
        while let Some(&p) = parent.get(i).filter(|p| **p != i) {
            i = p;
        }
        i
    };
    let mut first: HashMap<usize, usize> = HashMap::new();
    for (fi, f) in faces.iter().enumerate() {
        for &(e, _) in f.loops.iter().flatten() {
            let other = *first.entry(e).or_insert(fi);
            let (a, b) = (root(&parent, fi), root(&parent, other));
            if let Some(x) = parent.get_mut(a) {
                *x = b;
            }
        }
    }
    // In file order: a group comes where its first face does.
    let mut slot: HashMap<usize, usize> = HashMap::new();
    let mut out: Vec<Vec<FaceB>> = Vec::new();
    let roots: Vec<usize> = (0..faces.len()).map(|i| root(&parent, i)).collect();
    for (f, r) in faces.drain(..).zip(roots) {
        let k = *slot.entry(r).or_insert_with(|| {
            out.push(Vec::new());
            out.len() - 1
        });
        if let Some(g) = out.get_mut(k) {
            g.push(f);
        }
    }
    out
}

/// A face read from a trimmed or bounded surface, its loops not yet sewn.
struct Draft {
    surface: u64,
    loops: Vec<Vec<Seg>>,
    color: Option<[f32; 3]>,
}

/// Gaps between the pieces of a trim loop wider than this (mm) are left open: past it, the ends
/// may be different corners of the model rather than one corner written loosely.
const MAX_TRIM_GAP: f64 = 0.1;
/// ...and a gap must also be at most this share of the shorter piece on either side.
const MAX_TRIM_GAP_SHARE: f64 = 0.05;

/// Close the small gaps between consecutive pieces of the faces' trim loops. Some exporters
/// write each piece's model-space curve separately, and consecutive pieces can then miss by a
/// few micrometres to a tenth of a millimetre, well past the file's stated resolution: the loop
/// does not close, its face is lost and the shell stays open. The two ends of each such gap, and
/// every other piece end at either of them (the neighbouring faces at that corner), move to
/// their mean, so all the faces there sew to one vertex. A gap wider than `MAX_TRIM_GAP`, or not
/// small next to its pieces, is left open; the sewing tolerance stays the file's.
fn close_gaps(t: &mut Tr, faces: &mut [Draft], tol: f64) {
    let length = |s: &Seg| norm(sub(s.q, s.a)) + norm(sub(s.mid, s.q)) + norm(sub(s.q3, s.mid)) + norm(sub(s.b, s.q3));
    // The gaps' ends as vertices, joined into groups (union-find).
    let mut ends = Sewer { tol, verts: Vec::new(), grid: HashMap::new(), edges: Vec::new(), by_ends: HashMap::new() };
    let mut parent: Vec<usize> = Vec::new();
    let root = |parent: &[usize], mut i: usize| {
        while let Some(&p) = parent.get(i).filter(|p| **p != i) {
            i = p;
        }
        i
    };
    for l in faces.iter().flat_map(|f| f.loops.iter()) {
        for (i, prev) in l.iter().enumerate() {
            let Some(next) = l.get((i + 1) % l.len()) else {
                continue;
            };
            let gap = norm(sub(next.a, prev.b));
            if gap <= tol || gap > MAX_TRIM_GAP || gap > MAX_TRIM_GAP_SHARE * length(prev).min(length(next)) {
                continue;
            }
            let (a, b) = (ends.vertex(prev.b), ends.vertex(next.a));
            while parent.len() < ends.verts.len() {
                parent.push(parent.len());
            }
            let (ra, rb) = (root(&parent, a), root(&parent, b));
            if let Some(x) = parent.get_mut(ra) {
                *x = rb;
            }
        }
    }
    if ends.verts.is_empty() {
        return;
    }
    // Each group's mean; a group that spreads wider than a gap may be is left alone.
    let mut sums: HashMap<usize, (V3, usize)> = HashMap::new();
    for (i, p) in ends.verts.iter().enumerate() {
        let e = sums.entry(root(&parent, i)).or_insert(([0.0; 3], 0));
        e.0 = add(e.0, *p);
        e.1 += 1;
    }
    let mean: HashMap<usize, V3> = sums.into_iter().map(|(r, (s, n))| (r, mul(s, 1.0 / n as f64))).collect();
    let mut to: Vec<Option<V3>> = ends.verts.iter().enumerate().map(|(i, _)| mean.get(&root(&parent, i)).copied()).collect();
    for (i, p) in ends.verts.iter().enumerate() {
        if to.get(i).copied().flatten().is_some_and(|m| norm(sub(m, *p)) > MAX_TRIM_GAP / 2.0) {
            let r = root(&parent, i);
            for (k, x) in to.iter_mut().enumerate() {
                if root(&parent, k) == r {
                    *x = None;
                }
            }
        }
    }
    let mut moved = 0.0f64;
    let mut snap = |p: &mut V3| {
        if let Some(m) = ends.find(*p).and_then(|i| to.get(i).copied().flatten()) {
            moved = moved.max(norm(sub(m, *p)));
            *p = m;
        }
    };
    for s in faces.iter_mut().flat_map(|f| f.loops.iter_mut()).flat_map(|l| l.iter_mut()) {
        snap(&mut s.a);
        snap(&mut s.b);
    }
    t.snapped = t.snapped.max(moved);
}

/// A trimmed (144) or bounded (143) surface, or a bare B-spline surface, as a face.
fn trimmed(t: &mut Tr, tol: f64, seq: i64) -> R<Draft> {
    let de = t.de(seq)?;
    let xf = t.own_xf(seq, 0)?;
    let color = color_of(t, seq);
    let loop_of = |segs: Vec<Seg>| -> Vec<Seg> { segs.into_iter().filter(|s| norm(sub(s.a, s.b)) > tol || norm(sub(s.a, s.mid)) > tol).collect() };
    match de.typ {
        144 => {
            let surf_seq = t.i(seq, 1)?;
            let surface = t.surface(surf_seq, &xf)?;
            let n1 = t.i(seq, 2)?;
            let n2 = t.i(seq, 3)?.clamp(0, MAX_LIST as i64) as usize;
            let mut loops = Vec::new();
            let outer = if n1 == 0 { t.natural_boundary(surf_seq, &xf)? } else { cos_curve(t, t.i(seq, 4)?, &xf, surf_seq)? };
            loops.push(loop_of(outer));
            for k in 0..n2 {
                let segs = cos_curve(t, t.i(seq, 5 + k)?, &xf, surf_seq)?;
                loops.push(loop_of(segs));
            }
            loops.retain(|l| !l.is_empty());
            if loops.is_empty() {
                return Err("no boundary".into());
            }
            Ok(Draft { surface, loops, color })
        }
        143 => {
            let surf_seq = t.i(seq, 2)?;
            let surface = t.surface(surf_seq, &xf)?;
            let n = t.i(seq, 3)?.clamp(0, MAX_LIST as i64) as usize;
            let mut loops = Vec::new();
            for k in 0..n {
                let b = t.i(seq, 4 + k)?;
                let segs = boundary_141(t, b, &xf)?;
                loops.push(loop_of(segs));
            }
            loops.retain(|l| !l.is_empty());
            if loops.is_empty() {
                return Err("no boundary".into());
            }
            Ok(Draft { surface, loops, color })
        }
        _ => {
            let surface = t.surface(seq, &Xf::ID)?;
            let outer = t.natural_boundary(seq, &Xf::ID)?;
            let l = loop_of(outer);
            Ok(Draft { surface, loops: vec![l], color })
        }
    }
}

/// The model-space curve of a curve on a surface (142) bounding a trimmed `surface`, its pieces
/// head to tail.
///
/// A curve on a surface is one curve given twice: B in the surface's parameter space and C in
/// model space, both running the same way (C = S∘B). A composite C must run each piece on from
/// the end of the one before, but some exporters write its pieces in order with some of them
/// reversed, so the loop does not close and the face is lost. The pieces are turned to run on,
/// starting where S(B) starts (the end of the first piece there), so the loop also keeps the
/// sense the file gives it (outer loop and holes the opposite ways round).
fn cos_curve(t: &mut Tr, seq: i64, xf: &Xf, surface: i64) -> R<Vec<Seg>> {
    let de = t.de(seq)?;
    if de.typ != 142 {
        return t.curve(seq, xf, 0);
    }
    let x = xf.then(&t.own_xf(seq, 0)?);
    let c = t.i(seq, 4)?;
    if c <= 0 {
        return Err("a curve on a surface without its model-space curve".into());
    }
    let segs = t.curve(c, &x, 0)?;
    let b = t.i(seq, 3).unwrap_or(0);
    let start = if b > 0 { t.param_start(b, 0).and_then(|p| t.surface_point(surface, xf, p[0], p[1])).ok() } else { None };
    Ok(head_to_tail(segs, start, t.tol))
}

/// Pieces of a composite curve turned so that each starts where the one before ends, the first
/// at the end nearer `start` (when known). A closed piece (its ends within `tol`, the sewing
/// tolerance that decides they are one vertex) keeps its direction.
fn head_to_tail(segs: Vec<Seg>, start: Option<V3>, tol: f64) -> Vec<Seg> {
    let mut prev = start;
    segs.into_iter()
        .map(|s| {
            let s = match prev {
                Some(p) if norm(sub(s.a, s.b)) > tol && norm(sub(s.b, p)) < norm(sub(s.a, p)) => s.reversed(),
                _ => s,
            };
            prev = Some(s.b);
            s
        })
        .collect()
}

/// The model-space curves of a boundary (141), each in its sense.
fn boundary_141(t: &mut Tr, seq: i64, xf: &Xf) -> R<Vec<Seg>> {
    let de = t.de(seq)?;
    if de.typ != 141 {
        return t.curve(seq, xf, 0);
    }
    let x = xf.then(&t.own_xf(seq, 0)?);
    let n = t.i(seq, 4)?.clamp(0, MAX_LIST as i64) as usize;
    let mut out = Vec::new();
    let mut idx = 5;
    for _ in 0..n {
        let c = t.i(seq, idx)?;
        let sense = t.i(seq, idx + 1)?;
        let k = t.i(seq, idx + 2)?.clamp(0, 1024) as usize;
        idx += 3 + k;
        let mut segs = t.curve(c, &x, 0)?;
        if sense == 2 {
            segs = segs.into_iter().rev().map(Seg::reversed).collect();
        }
        out.extend(segs);
    }
    Ok(out)
}

/// A manifold solid B-rep (186): its solid id and colour.
fn brep(t: &mut Tr, seq: i64, face_styles: &mut Vec<(u64, [f32; 3])>) -> R<(u64, Option<[f32; 3]>)> {
    let xf = t.own_xf(seq, 0)?;
    let shell = t.i(seq, 1)?;
    let sof = t.i(seq, 2)? != 0;
    let nv = t.i(seq, 3)?.clamp(0, 10_000) as usize;
    let mut shells = Vec::new();
    let (s0, closed) = brep_shell(t, shell, sof, &xf, face_styles)?;
    if !closed {
        t.warn("a solid's shell does not close");
    }
    shells.push(s0);
    for k in 0..nv {
        let v = t.i(seq, 4 + 2 * k)?;
        let vof = t.i(seq, 5 + 2 * k)? != 0;
        match brep_shell(t, v, vof, &xf, face_styles) {
            Ok((s, _)) => shells.push(s),
            Err(e) => t.warn(format!("void shell not read: {e}")),
        }
    }
    let id = if shells.len() == 1 {
        t.o.add(format!("MANIFOLD_SOLID_BREP('',#{s0})"))
    } else {
        let voids: Vec<String> = shells.iter().skip(1).map(|s| format!("#{s}")).collect();
        t.o.add(format!("BREP_WITH_VOIDS('',#{s0},({}))", voids.join(",")))
    };
    Ok((id, color_of(t, seq)))
}

/// A B-rep shell (514) of vertex lists (502), edge lists (504), loops (508) and faces (510).
fn brep_shell(t: &mut Tr, seq: i64, outward: bool, xf: &Xf, styles: &mut Vec<(u64, [f32; 3])>) -> R<(u64, bool)> {
    if t.de(seq)?.typ != 514 {
        return Err(format!("entity {seq} is not a shell"));
    }
    let nf = t.i(seq, 1)?.clamp(0, MAX_LIST as i64) as usize;
    let mut sw = Sewer { tol: t.tol, verts: Vec::new(), grid: HashMap::new(), edges: Vec::new(), by_ends: HashMap::new() };
    // Edge-list edges already turned into sewn edges.
    let mut done: HashMap<(i64, i64), (usize, bool)> = HashMap::new();
    let mut faces = Vec::new();
    for k in 0..nf {
        let fseq = t.i(seq, 2 + 2 * k)?;
        let of = t.i(seq, 3 + 2 * k)? != 0;
        match brep_face(t, &mut sw, &mut done, fseq, xf) {
            Ok(mut fb) => {
                // The face's normal: its surface's, flipped when the face or shell says so. Loops
                // run counter-clockwise about the surface normal, so a flipped face reverses them.
                fb.sense = of == outward;
                if !fb.sense {
                    for l in &mut fb.loops {
                        l.reverse();
                        for x in l.iter_mut() {
                            x.1 = !x.1;
                        }
                    }
                }
                faces.push(fb);
            }
            Err(e) => t.warn(format!("face {fseq}: not read: {e}")),
        }
    }
    if faces.is_empty() {
        return Err("no face could be read".into());
    }
    orient(&mut faces);
    Ok(write_shell(&mut t.o, &sw, &faces, styles))
}

fn brep_face(t: &mut Tr, sw: &mut Sewer, done: &mut HashMap<(i64, i64), (usize, bool)>, seq: i64, xf: &Xf) -> R<FaceB> {
    if t.de(seq)?.typ != 510 {
        return Err(format!("entity {seq} is not a face"));
    }
    let surface = t.surface(t.i(seq, 1)?, xf)?;
    let nl = t.i(seq, 2)?.clamp(0, MAX_LIST as i64) as usize;
    let mut loops = Vec::new();
    for k in 0..nl {
        let lseq = t.i(seq, 4 + k)?;
        if t.de(lseq)?.typ != 508 {
            continue;
        }
        let ne = t.i(lseq, 1)?.clamp(0, MAX_LIST as i64) as usize;
        let mut idx = 2;
        let mut l = Vec::new();
        for _ in 0..ne {
            let typ = t.i(lseq, idx)?;
            let list = t.i(lseq, idx + 1)?;
            let ndx = t.i(lseq, idx + 2)?;
            let of = t.i(lseq, idx + 3)? != 0;
            let kp = t.i(lseq, idx + 4)?.clamp(0, 1024) as usize;
            idx += 5 + 2 * kp;
            if typ != 0 {
                continue; // a vertex (a pole): no edge
            }
            let (e, fwd) = match done.get(&(list, ndx)) {
                Some(x) => *x,
                None => {
                    let x = brep_edge(t, sw, list, ndx, xf)?;
                    done.insert((list, ndx), x);
                    x
                }
            };
            l.push((e, fwd == of));
        }
        if !l.is_empty() {
            loops.push(l);
        }
    }
    if loops.is_empty() {
        return Err("no loops".into());
    }
    Ok(FaceB { surface, sense: true, loops, color: color_of(t, seq) })
}

/// Edge `ndx` (1-based) of an edge list (504) as a sewn edge.
fn brep_edge(t: &mut Tr, sw: &mut Sewer, list: i64, ndx: i64, xf: &Xf) -> R<(usize, bool)> {
    if t.de(list)?.typ != 504 {
        return Err(format!("entity {list} is not an edge list"));
    }
    let n = t.i(list, 1)?;
    if ndx < 1 || ndx > n {
        return Err(format!("edge {ndx} of a list of {n}"));
    }
    let base = usize::try_from(ndx)
        .ok()
        .and_then(|ndx| ndx.checked_sub(1))
        .and_then(|offset| offset.checked_mul(5))
        .and_then(|offset| offset.checked_add(2))
        .ok_or_else(|| format!("edge {ndx} of a list of {n}"))?;
    let curve = t.i(list, base)?;
    let vertex = |t: &Tr, vl: i64, vi: i64| -> R<V3> {
        if t.de(vl)?.typ != 502 {
            return Err(format!("entity {vl} is not a vertex list"));
        }
        let nv = t.i(vl, 1)?;
        if vi < 1 || vi > nv {
            return Err(format!("vertex {vi} of a list of {nv}"));
        }
        let index = usize::try_from(vi)
            .ok()
            .and_then(|vi| vi.checked_sub(1))
            .and_then(|offset| offset.checked_mul(3))
            .and_then(|offset| offset.checked_add(2))
            .ok_or_else(|| format!("vertex {vi} of a list of {nv}"))?;
        let x = xf.then(&t.own_xf(vl, 0)?);
        Ok(x.point(t.pt(vl, index)?))
    };
    let a = vertex(t, t.i(list, base + 1)?, t.i(list, base + 2)?)?;
    let b = vertex(t, t.i(list, base + 3)?, t.i(list, base + 4)?)?;
    let segs = t.curve(curve, xf, 0)?;
    let [s] = segs.as_slice() else {
        return Err("composite edge curves are not read".into());
    };
    // The edge runs from its start vertex to its end vertex; the curve may run the other way.
    let along = norm(sub(s.a, a)) + norm(sub(s.b, b)) <= norm(sub(s.a, b)) + norm(sub(s.b, a));
    let mut s = if along { *s } else { s.reversed() };
    s.a = a;
    s.b = b;
    Ok(sw.edge(&s))
}

/// Read IGES text: its solids, or its surfaces sewn into shells, as the STEP reader gives them.
pub fn iges_import(text: &str) -> crate::Result<crate::StepImport> {
    let (step, warnings) = iges_to_step(text).map_err(crate::KernelError::Invalid)?;
    let mut imp = crate::step_import(&step)?;
    imp.warnings.splice(0..0, warnings);
    imp.schema = "IGES".into();
    Ok(imp)
}

#[cfg(test)]
mod tests;
