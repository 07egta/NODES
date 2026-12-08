//! Locate straight, two-ended unsupported runs on planned planar paths.
//! The lower slice is a geometric proxy for material, not actual extrusion.

use crate::engine::cancelled;
use crate::gcode_job::{GcodeJob, PathKind, Slice};

const EPS: f64 = 1e-8;
const MAX_WORK: usize = 2_000_000;
const MAX_SPANS: usize = 20_000;
type P = [f64; 2];

#[derive(Clone, Debug, PartialEq)]
pub struct BridgeSpan {
    pub path_index: usize,
    pub layer: u32,
    pub first_edge: usize,
    pub last_edge: usize,
    pub start_mm: [f64; 3],
    pub end_mm: [f64; 3],
    pub length_mm: f64,
}

#[derive(Debug, Default)]
pub struct BridgeReport {
    pub spans: Vec<BridgeSpan>,
    pub skipped_nonplanar_paths: usize,
    pub ambiguous_runs: usize,
}

impl BridgeReport {
    pub const NOTICE: &str =
        "直下の断面によるブリッジ推定です。実際の押出・材料・冷却条件は未検証です。";
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn norm(a: P) -> f64 {
    a[0].hypot(a[1])
}

fn xy(p: [f64; 3]) -> P {
    [p[0], p[1]]
}

fn at(a: P, d: P, t: f64) -> P {
    [a[0] + t * d[0], a[1] + t * d[1]]
}

struct Budget<'a> {
    remaining: usize,
    stop: &'a dyn Fn() -> bool,
}

impl Budget<'_> {
    fn tick(&mut self) -> Result<(), String> {
        if self.remaining == 0 {
            return Err("ブリッジ検査: 計算量の上限です。".into());
        }
        if self.remaining.is_multiple_of(256) {
            cancelled(self.stop)?;
        }
        self.remaining -= 1;
        Ok(())
    }
}

fn edges(slice: &Slice) -> impl Iterator<Item = (P, P)> + '_ {
    slice.loops.iter().flat_map(|lp| {
        lp.iter()
            .copied()
            .zip(lp.iter().copied().cycle().skip(1))
    })
}

fn valid_xy(p: P) -> bool {
    p.iter().all(|x| x.is_finite() && x.abs() <= 1e6)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Material {
    Inside,
    Outside,
    Boundary,
}

// Even-odd winding: holes and islands work independently of ring orientation.
// A centerline on the polygon boundary is not accepted as a firm anchor.
fn material(slice: &Slice, p: P, work: &mut Budget<'_>) -> Result<Material, String> {
    let mut inside = false;
    for (a, b) in edges(slice) {
        work.tick()?;
        let d = sub(b, a);
        let q = sub(p, a);
        let len = norm(d);
        if len <= EPS {
            continue;
        }
        if cross(d, q).abs() <= EPS * len
            && dot(q, d) >= -EPS * len
            && dot(sub(p, b), d) <= EPS * len
        {
            return Ok(Material::Boundary);
        }
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) * d[0] / d[1]
        {
            inside = !inside;
        }
    }
    Ok(if inside {
        Material::Inside
    } else {
        Material::Outside
    })
}

fn validate_slice(slice: &Slice, work: &mut Budget<'_>) -> Result<(), String> {
    for lp in &slice.loops {
        if lp.len() < 3 {
            return Err("ブリッジ検査: 無効な断面輪郭です。".into());
        }
        let origin = lp[0];
        let mut area = 0.;
        for (&a, &b) in lp.iter().zip(lp.iter().cycle().skip(1)) {
            work.tick()?;
            if !valid_xy(a) {
                return Err("ブリッジ検査: 断面座標が無効です。".into());
            }
            area += cross(sub(a, origin), sub(b, origin));
        }
        if !area.is_finite() || area.abs() <= EPS * EPS {
            return Err("ブリッジ検査: 断面積が無効です。".into());
        }
    }
    Ok(())
}

fn line_spans(
    slice: &Slice,
    a: P,
    b: P,
    work: &mut Budget<'_>,
) -> Result<(Vec<[f64; 2]>, bool), String> {
    let d = sub(b, a);
    let len = norm(d);
    if len <= EPS {
        return Ok((Vec::new(), false));
    }
    let t_eps = EPS / len;
    let mut cuts = vec![0., 1.];
    for (p, q) in edges(slice) {
        work.tick()?;
        let e = sub(q, p);
        let w = sub(p, a);
        let denom = cross(d, e);
        if denom == 0. {
            if cross(d, w).abs() <= EPS * len {
                for v in [p, q] {
                    let t = dot(sub(v, a), d) / dot(d, d);
                    if t > 0. && t < 1. {
                        cuts.push(t);
                    }
                }
            }
        } else {
            let t = cross(w, e) / denom;
            let u = cross(w, d) / denom;
            if (0. ..=1.).contains(&u) && (0. ..=1.).contains(&t) {
                cuts.push(t);
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|x, y| (*x - *y).abs() <= t_eps);
    let mut states = Vec::with_capacity(cuts.len().saturating_sub(1));
    for pair in cuts.windows(2) {
        work.tick()?;
        states.push(material(slice, at(a, d, (pair[0] + pair[1]) / 2.), work)?);
    }
    let mut spans = Vec::new();
    let mut ambiguous = states.contains(&Material::Boundary);
    let mut i = 0;
    while i < states.len() {
        work.tick()?;
        if states[i] != Material::Outside {
            i += 1;
            continue;
        }
        let first = i;
        while i < states.len() && states[i] == Material::Outside {
            work.tick()?;
            i += 1;
        }
        if first > 0
            && states[first - 1] == Material::Inside
            && states.get(i) == Some(&Material::Inside)
        {
            spans.push([cuts[first], cuts[i]]);
        } else {
            ambiguous = true;
        }
    }
    Ok((spans, ambiguous))
}

fn same_direction(a: P, b: P) -> bool {
    let scale = norm(a) * norm(b);
    scale > EPS * EPS && dot(a, b) > 0. && cross(a, b).abs() <= 1e-10 * scale
}

/// Scans contiguous collinear runs of actual planned paths against the
/// preceding geometric slice. Boundary-aligned, one-ended and nonplanar
/// spans are not classified as bridges. No G-code or settings are modified.
/// Closed paths are not joined across their stored seam.
pub fn inspect_bridges(job: &GcodeJob, stop: &dyn Fn() -> bool) -> Result<BridgeReport, String> {
    cancelled(stop)?;
    job.check_limits()?;
    let mut work = Budget {
        remaining: MAX_WORK,
        stop,
    };
    let mut result = BridgeReport::default();
    let mut validated = std::collections::BTreeSet::new();
    for (path_index, path) in job.paths.iter().enumerate() {
        work.tick()?;
        if path.layer == 0 {
            continue;
        }
        let layer = path.layer as usize;
        let slice = job
            .slices
            .get(layer)
            .ok_or("ブリッジ検査: 経路に対応する断面がありません。")?;
        let previous = &job.slices[layer - 1];
        if !slice.z_top.is_finite() || !previous.z_top.is_finite() || slice.z_top <= previous.z_top {
            return Err("ブリッジ検査: 断面高さが無効です。".into());
        }
        let mut planar = path.kind != PathKind::Spiral;
        for p in &path.pts {
            work.tick()?;
            if !valid_xy(xy(*p)) || !p[2].is_finite() {
                return Err("ブリッジ検査: 経路座標が無効です。".into());
            }
            planar &= (p[2] - slice.z_top).abs() <= EPS;
        }
        if !planar {
            result.skipped_nonplanar_paths += 1;
            continue;
        }
        if validated.insert(layer - 1) {
            validate_slice(previous, &mut work)?;
        }
        let count = path.edge_count();
        let mut first = 0;
        while first < count {
            work.tick()?;
            let a = xy(path.pts[first]);
            let mut last = first;
            let mut b = xy(path.pts[(last + 1) % path.pts.len()]);
            let d = sub(b, a);
            if norm(d) <= EPS {
                first += 1;
                continue;
            }
            while last + 1 < count {
                work.tick()?;
                let next = xy(path.pts[(last + 2) % path.pts.len()]);
                if !same_direction(d, sub(next, b)) {
                    break;
                }
                last += 1;
                b = next;
            }
            let (spans, ambiguous) = line_spans(previous, a, b, &mut work)?;
            if ambiguous {
                result.ambiguous_runs += 1;
            }
            let d = sub(b, a);
            for [start, end] in spans {
                if result.spans.len() == MAX_SPANS {
                    return Err("ブリッジ検査: 候補区間の上限です。".into());
                }
                let [x, y] = at(a, d, start);
                let [u, v] = at(a, d, end);
                result.spans.push(BridgeSpan {
                    path_index,
                    layer: path.layer,
                    first_edge: first,
                    last_edge: last,
                    start_mm: [x, y, slice.z_top],
                    end_mm: [u, v, slice.z_top],
                    length_mm: (end - start) * norm(d),
                });
            }
            first = last + 1;
        }
    }
    cancelled(stop)?;
    Ok(result)
}
