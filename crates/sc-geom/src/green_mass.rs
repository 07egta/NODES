//! Area, volume and first moments of curved trimmed faces by Green's theorem.
//!
//! With `q = S - reference` and `n = S_u x S_v`, every mass property of a face is the integral
//! of a density `f` (`|n|`, `q |n|`, `q.n / 3`, `q (q.n) / 4`) over its region in the surface
//! parameters. For one parameter `z` and the other `p`, let `G(p, z) = integral of f from z0
//! to z`. Then the region integral is a closed integral of `G dp` over the trim loops, with a
//! sign fixed by the axis order. No region is ever split or triangulated:
//!
//! * `z` is chosen as the non-periodic parameter, so `G dp` is single valued across a seam.
//! * Where a loop passes a pole (`S_p = 0` at an end of `z`), the parameter boundary has a side
//!   with no model-space edge; its integral is added from the limits of `p` on both sides.
//! * Loops that wind a periodic parameter, pole sides, and a periodic `z` leave the result
//!   determined modulo the whole-surface integral; the multiple is fixed by `0 < area <= whole`.
//!
//! Trim curves are given in model space. The parameters of every quadrature point are found by
//! Newton projection (there is no polyline approximation), `p'` follows from
//! `C' = S_u u' + S_v v'`, and the largest distance between curve and surface is reported.
//! The outer integral is split where a loop crosses a surface knot or a curve breaks, the inner
//! one at the surface knots, so every Gauss-Legendre panel is smooth. The error estimate is the
//! difference between successive panel halvings; it is an indicator, not a certified bound.
//!
//! This file depends on nothing but the standard library.

use std::cell::Cell;

thread_local! {
    static TRACE_ON: Cell<bool> = const { Cell::new(false) };
    static TRACE_FAR: Cell<u32> = const { Cell::new(0) };
}

/// Temporary diagnostics: print every face, level and trim piece of the quadrature of this
/// thread.
pub fn set_trace(on: bool) {
    TRACE_ON.with(|flag| flag.set(on));
    TRACE_FAR.with(|count| count.set(0));
}

/// Whether [`set_trace`] is on.
pub fn tracing() -> bool {
    TRACE_ON.with(Cell::get)
}

/// A model-space point or vector.
pub type P3 = [f64; 3];

/// A surface point and its first partial derivatives.
#[derive(Clone, Copy, Debug)]
pub struct Jet {
    pub p: P3,
    pub du: P3,
    pub dv: P3,
}

/// A surface in its own parameters.
pub trait TrimSurface {
    fn jet(&self, u: f64, v: f64) -> Option<Jet>;
    /// The parameter range of `axis` (0 = u, 1 = v), or `None` for an unbounded direction.
    fn bounds(&self, axis: usize) -> Option<[f64; 2]>;
    /// Parameters of `axis` at which the surface is not smooth.
    fn breaks(&self, axis: usize) -> Vec<f64> {
        let _ = axis;
        Vec::new()
    }
}

/// A trim curve in model space, traversed from `range()[0]` to `range()[1]`.
pub trait TrimCurve {
    fn range(&self) -> [f64; 2];
    /// Interior parameters at which the curve is not smooth.
    fn breaks(&self) -> Vec<f64> {
        Vec::new()
    }
    /// Point and derivative.
    fn jet(&self, t: f64) -> Option<(P3, P3)>;
}

/// One face: a surface, its boundary loops running counter-clockwise for outer loops (and
/// clockwise for holes) in the surface's own `(u, v)`, and `sign = -1` when the face normal is
/// opposite to `S_u x S_v`.
pub struct Face<'a> {
    pub surface: &'a dyn TrimSurface,
    pub loops: Vec<Vec<&'a dyn TrimCurve>>,
    pub sign: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Largest accepted change between two panel halvings, relative to the body size.
    pub tolerance: f64,
    /// Largest accepted distance from a trim curve to its surface, relative to the body size.
    pub deviation: f64,
    /// Surface evaluations allowed for the whole body.
    pub max_evaluations: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self { tolerance: 1e-10, deviation: 1e-6, max_evaluations: 40_000_000 }
    }
}

/// Totals over all faces. `volume` and `volume_moment` mean something only for a closed shell.
#[derive(Clone, Copy, Debug)]
pub struct Mass {
    pub area: f64,
    /// Relative to the reference point.
    pub area_moment: P3,
    pub volume: f64,
    /// Relative to the reference point.
    pub volume_moment: P3,
    /// Estimated quadrature error relative to the body size.
    pub error: f64,
    /// Largest distance from a trim curve to its surface, in model units.
    pub deviation: f64,
    pub evaluations: usize,
}

pub const CANCELLED: &str = "計算を中止しました";
const BUDGET: &str = "求積の計算量が上限を超えました";
const NOT_CONVERGED: &str = "求積が目標精度に収束しませんでした";
const EVAL: &str = "曲面または境界曲線を評価できません";
const DEVIATION: &str = "境界曲線が曲面から離れすぎています";
const SEAM: &str = "境界ループが両方向の周期を回っています";
const TRACE: &str = "境界曲線をUV上で追跡できません";
const GAP: &str = "境界ループに隙間があります";
const DEGENERATE: &str = "面の向きまたは境界が確定できません";
const NESTING: &str = "面の穴が外周の内側にありません";

const N: usize = 8;
type Values = [f64; N];
const MAX_LEVEL: u32 = 4;
const SAMPLES: usize = 32;
const MAX_SAMPLES: usize = 2048;
const MAX_EDGES: usize = 20_000;
const X10: [f64; 5] = [0.148_874_338_981_631_2, 0.433_395_394_129_247_2, 0.679_409_568_299_024_4, 0.865_063_366_688_984_5, 0.973_906_528_517_171_7];
const W10: [f64; 5] = [0.295_524_224_714_752_9, 0.269_266_719_309_996_4, 0.219_086_362_515_982, 0.149_451_349_150_580_6, 0.066_671_344_308_688_1];

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn len(a: P3) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}
fn finite(a: P3) -> bool {
    a.iter().all(|x| x.is_finite())
}
fn add(total: &mut Values, x: &Values, scale: f64) {
    for (t, x) in total.iter_mut().zip(x) {
        *t += x * scale;
    }
}

/// 10-point Gauss-Legendre over `[a, b]`.
fn gauss(a: f64, b: f64, mut f: impl FnMut(f64, f64) -> Result<(), &'static str>) -> Result<(), &'static str> {
    let half = 0.5 * (b - a);
    let mid = a + half;
    for (&x, &w) in X10.iter().zip(&W10) {
        f(mid - half * x, w * half)?;
        f(mid + half * x, w * half)?;
    }
    Ok(())
}

/// Shared work state: cancellation and the evaluation budget.
struct Work<'a> {
    evaluations: usize,
    limit: usize,
    stop: &'a dyn Fn() -> bool,
}

impl Work<'_> {
    fn jet(&mut self, s: &dyn TrimSurface, u: f64, v: f64) -> Result<Jet, &'static str> {
        self.evaluations += 1;
        if self.evaluations > self.limit {
            return Err(BUDGET);
        }
        if self.evaluations & 511 == 0 && (self.stop)() {
            return Err(CANCELLED);
        }
        let j = s.jet(u, v).ok_or(EVAL)?;
        if finite(j.p) && finite(j.du) && finite(j.dv) { Ok(j) } else { Err(EVAL) }
    }
}

/// A surface with what was learnt about its parameter rectangle.
struct Chart<'a> {
    s: &'a dyn TrimSurface,
    bounds: [Option<[f64; 2]>; 2],
    period: [Option<f64>; 2],
    breaks: [Vec<f64>; 2],
    /// `poles[z]`: model points to which an end of parameter `z` collapses.
    poles: [Vec<(f64, P3)>; 2],
    size: f64,
}

impl<'a> Chart<'a> {
    fn new(s: &'a dyn TrimSurface, size: f64, work: &mut Work<'_>) -> Result<Self, &'static str> {
        let bounds = [s.bounds(0), s.bounds(1)];
        let mut period = [None, None];
        let mut poles = [Vec::new(), Vec::new()];
        for axis in 0..2 {
            let (Some([a, b]), Some([c, d])) = (bounds[axis], bounds[1 - axis]) else { continue };
            if !(a < b && c < d && (b - a).is_finite() && (d - c).is_finite()) {
                return Err(EVAL);
            }
            let at = |x: f64, y: f64| if axis == 0 { (x, y) } else { (y, x) };
            let mut closed = true;
            for k in 0..5 {
                let y = c + (d - c) * (f64::from(k) + 0.3) / 5.0;
                let (p, q) = (at(a, y), at(b, y));
                let (p, q) = (work.jet(s, p.0, p.1)?, work.jet(s, q.0, q.1)?);
                closed &= len(sub(p.p, q.p)) <= 1e-9 * size;
            }
            if closed {
                period[axis] = Some(b - a);
            }
            // Does an end of `axis` collapse to a point?
            for end in [a, b] {
                let mut first = None;
                let mut point = true;
                for k in 0..5 {
                    let y = c + (d - c) * (f64::from(k) + 0.3) / 5.0;
                    let (u, v) = at(end, y);
                    let q = work.jet(s, u, v)?.p;
                    let f = *first.get_or_insert(q);
                    point &= len(sub(q, f)) <= 1e-9 * size;
                }
                if let (true, Some(f)) = (point, first) {
                    poles[axis].push((end, f));
                }
            }
        }
        let breaks = [s.breaks(0), s.breaks(1)];
        Ok(Self { s, bounds, period, breaks, poles, size })
    }

    fn wrap(&self, axis: usize, x: f64) -> f64 {
        match (self.period[axis], self.bounds[axis]) {
            (Some(p), Some([a, _])) => a + (x - a).rem_euclid(p),
            _ => x,
        }
    }

    fn eval(&self, uv: [f64; 2], work: &mut Work<'_>) -> Result<Jet, &'static str> {
        work.jet(self.s, self.wrap(0, uv[0]), self.wrap(1, uv[1]))
    }

    /// `x` moved by whole periods to the branch closest to `near`.
    fn near(&self, axis: usize, x: f64, near: f64) -> f64 {
        match self.period[axis] {
            Some(p) => x + ((near - x) / p).round() * p,
            None => x,
        }
    }

    /// Break parameters (all periodic images) strictly between `a` and `b`, ascending.
    fn cuts(&self, axis: usize, a: f64, b: f64) -> Vec<f64> {
        let (lo, hi) = (a.min(b), a.max(b));
        let margin = 1e-12 * (1.0 + lo.abs().max(hi.abs()));
        let mut list = self.breaks[axis].clone();
        if let Some(bounds) = self.bounds[axis] {
            list.extend(bounds);
        }
        let mut out = Vec::new();
        for x in list {
            let shifts: Vec<f64> = match self.period[axis] {
                Some(p) => {
                    let from = ((lo - x) / p).floor();
                    (0..5).map(|k| x + (from + f64::from(k)) * p).collect()
                }
                None => vec![x],
            };
            out.extend(shifts.into_iter().filter(|&y| y > lo + margin && y < hi - margin));
        }
        out.sort_by(f64::total_cmp);
        out.dedup_by(|a, b| (*a - *b).abs() <= margin);
        out
    }
}

/// Gauss-Newton projection of `target` onto the surface from `guess`.
fn project(chart: &Chart<'_>, target: P3, guess: [f64; 2], work: &mut Work<'_>) -> Result<([f64; 2], f64, Jet), &'static str> {
    let mut uv = guess;
    let mut jet = chart.eval(uv, work)?;
    let mut distance = len(sub(target, jet.p));
    for _ in 0..50 {
        let r = sub(target, jet.p);
        let (a, b, c) = (dot(jet.du, jet.du), dot(jet.du, jet.dv), dot(jet.dv, jet.dv));
        let (x, y) = (dot(jet.du, r), dot(jet.dv, r));
        let det = a * c - b * b;
        let tiny = (1e-9 * chart.size).powi(2);
        let mut step = if det > 1e-12 * a * c && a > 0.0 && c > 0.0 {
            [(c * x - b * y) / det, (a * y - b * x) / det]
        } else if a > c && a > tiny {
            [x / a, 0.0]
        } else if c > tiny {
            [0.0, y / c]
        } else {
            break;
        };
        for (d, s) in step.iter_mut().enumerate() {
            if let Some([lo, hi]) = chart.bounds[d] {
                let most = 0.25 * (hi - lo);
                *s = s.clamp(-most, most);
            }
        }
        let mut next = [uv[0] + step[0], uv[1] + step[1]];
        for (d, x) in next.iter_mut().enumerate() {
            if chart.period[d].is_none()
                && let Some([lo, hi]) = chart.bounds[d]
            {
                *x = x.clamp(lo, hi);
            }
        }
        let moved = (next[0] - uv[0]).abs().max((next[1] - uv[1]).abs());
        if moved == 0.0 {
            break;
        }
        let candidate = chart.eval(next, work)?;
        let d = len(sub(target, candidate.p));
        // Once on the surface, stop as soon as rounding stops the improvement. The floor is
        // rounding rather than a caller's tolerance: `SurfaceIntersection::solve` accepts a point
        // only when it lies within `1e-9 * size` of both surfaces, and a projection that stopped
        // at that same distance would leave that residual on the threshold, so the solve would
        // fail at scattered parameters and the trim curve would revert there to the leader chord,
        // which is orders coarser and not continuous with the solved points.
        if distance <= 1e-12 * chart.size && d >= distance {
            break;
        }
        uv = next;
        jet = candidate;
        distance = d;
        if moved <= 4.0 * f64::EPSILON * (1.0 + uv[0].abs().max(uv[1].abs())) {
            break;
        }
    }
    Ok((uv, distance, jet))
}

/// Projection without a starting point.
fn locate(chart: &Chart<'_>, target: P3, work: &mut Work<'_>) -> Result<[f64; 2], &'static str> {
    let (Some([a, b]), Some([c, d])) = (chart.bounds[0], chart.bounds[1]) else {
        return Ok(project(chart, target, [0.0, 0.0], work)?.0);
    };
    let mut seeds = Vec::new();
    for i in 0..12 {
        for j in 0..12 {
            let uv = [a + (b - a) * (f64::from(i) + 0.5) / 12.0, c + (d - c) * (f64::from(j) + 0.5) / 12.0];
            let p = chart.eval(uv, work)?.p;
            seeds.push((len(sub(target, p)), uv));
        }
    }
    seeds.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best: Option<(f64, [f64; 2])> = None;
    for &(_, seed) in seeds.iter().take(4) {
        let (uv, distance, _) = project(chart, target, seed, work)?;
        if best.is_none_or(|(d, _)| distance < d) {
            best = Some((distance, uv));
        }
    }
    best.map(|b| b.1).ok_or(TRACE)
}

fn curve_at(curve: &dyn TrimCurve, t: f64) -> Result<(P3, P3), &'static str> {
    let (p, d) = curve.jet(t).ok_or(EVAL)?;
    if finite(p) && finite(d) { Ok((p, d)) } else { Err(EVAL) }
}

/// A smooth stretch of one curve with sampled parameters for Newton's starting points.
struct Piece<'a> {
    curve: &'a dyn TrimCurve,
    t: [f64; 2],
    samples: Vec<(f64, [f64; 2])>,
}

impl Piece<'_> {
    fn guess(&self, t: f64) -> [f64; 2] {
        let i = self.samples.partition_point(|s| s.0 < t).clamp(1, self.samples.len().max(2) - 1);
        let (Some(a), Some(b)) = (self.samples.get(i - 1), self.samples.get(i)) else { return [0.0, 0.0] };
        let w = if b.0 > a.0 { (t - a.0) / (b.0 - a.0) } else { 0.0 };
        [a.1[0] + (b.1[0] - a.1[0]) * w, a.1[1] + (b.1[1] - a.1[1]) * w]
    }
}

/// Parameters along one curve where it must be cut: its own breaks and pole passes.
fn curve_cuts(chart: &Chart<'_>, curve: &dyn TrimCurve) -> Result<Vec<f64>, &'static str> {
    let [a, b] = curve.range();
    if !(a.is_finite() && b.is_finite() && a != b) {
        return Err(EVAL);
    }
    let mut cuts = vec![a, b];
    cuts.extend(curve.breaks().into_iter().filter(|&x| x > a.min(b) && x < a.max(b)));
    let near = 1e-7 * chart.size;
    for &(_, pole) in chart.poles.iter().flatten() {
        const M: usize = 64;
        let distance = |t: f64| curve_at(curve, t).map(|c| len(sub(c.0, pole)));
        let at = |i: usize| a + (b - a) * i as f64 / M as f64;
        let d: Vec<f64> = (0..=M).map(|i| distance(at(i))).collect::<Result<_, _>>()?;
        for (i, w) in d.windows(3).enumerate() {
            if !(w[1] <= w[0] && w[1] <= w[2]) {
                continue;
            }
            let (mut lo, mut hi) = (at(i), at(i + 2));
            for _ in 0..90 {
                let third = (hi - lo) / 3.0;
                if distance(lo + third)? < distance(hi - third)? {
                    hi -= third;
                } else {
                    lo += third;
                }
            }
            let t = 0.5 * (lo + hi);
            if distance(t)? <= near && (t - a).abs() > 1e-6 * (b - a).abs() && (t - b).abs() > 1e-6 * (b - a).abs() {
                cuts.push(t);
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|x, y| (*x - *y).abs() <= 1e-9 * (b - a).abs());
    if a > b {
        cuts.reverse();
    }
    // Deduplication must keep the true ends.
    if let Some(first) = cuts.first_mut() {
        *first = a;
    }
    if let Some(last) = cuts.last_mut() {
        *last = b;
    }
    Ok(cuts)
}

fn is_pole_point(chart: &Chart<'_>, p: P3) -> bool {
    chart.poles.iter().flatten().any(|&(_, q)| len(sub(p, q)) <= 1e-7 * chart.size)
}

/// Sample one smooth stretch, continuing from `previous` on periodic parameters.
fn trace<'a>(
    chart: &Chart<'_>,
    curve: &'a dyn TrimCurve,
    t: [f64; 2],
    previous: Option<[f64; 2]>,
    mut count: usize,
    work: &mut Work<'_>,
) -> Result<Piece<'a>, &'static str> {
    'refine: loop {
        let mut samples: Vec<(f64, [f64; 2])> = Vec::with_capacity(count + 1);
        let mut last = previous;
        let steps = count;
        for i in 0..=steps {
            let x = t[0] + (t[1] - t[0]) * i as f64 / steps as f64;
            let (p, _) = curve_at(curve, x)?;
            if is_pole_point(chart, p) {
                continue;
            }
            let guess = match samples.last() {
                Some(s) => s.1,
                None => locate(chart, p, work)?,
            };
            let (mut uv, distance, _) = project(chart, p, guess, work)?;
            if distance > 1e-5 * chart.size {
                let seed = locate(chart, p, work)?;
                uv = project(chart, p, seed, work)?.0;
            }
            if let Some(l) = last {
                for (d, x) in uv.iter_mut().enumerate() {
                    *x = chart.near(d, *x, l[d]);
                }
            }
            if let Some(s) = samples.last() {
                let jumps = (0..2).any(|d| chart.period[d].is_some_and(|p| (uv[d] - s.1[d]).abs() > 0.2 * p));
                if jumps {
                    if count >= MAX_SAMPLES {
                        return Err(TRACE);
                    }
                    count = steps * 4;
                    continue 'refine;
                }
            }
            last = Some(uv);
            samples.push((x, uv));
        }
        if samples.len() < 2 {
            return Err(TRACE);
        }
        if t[0] > t[1] {
            samples.reverse();
        }
        return Ok(Piece { curve, t, samples });
    }
}

/// Parameters of the point at `t`, on the branch of the piece's samples.
fn uv_at(chart: &Chart<'_>, piece: &Piece<'_>, t: f64, work: &mut Work<'_>) -> Result<([f64; 2], f64, Jet, P3), &'static str> {
    let (p, d) = curve_at(piece.curve, t)?;
    let (uv, distance, jet) = project(chart, p, piece.guess(t), work)?;
    if tracing() && distance > 1e-6 * chart.size {
        let n = TRACE_FAR.with(|c| {
            let v = c.get();
            c.set(v + 1);
            v
        });
        if n < 40 {
            eprintln!("[gm] far t {t} dist {:e} uv {uv:?}", distance / chart.size);
        }
    }
    Ok((uv, distance, jet, d))
}

/// `(at the start, at the end)` of a piece in traversal order. At a pole the parameter is
/// undefined, so it is extrapolated from inside.
fn ends(chart: &Chart<'_>, piece: &Piece<'_>, work: &mut Work<'_>) -> Result<[[f64; 2]; 2], &'static str> {
    let mut out = [[0.0; 2]; 2];
    for (k, slot) in out.iter_mut().enumerate() {
        let (t, other) = (piece.t[k], piece.t[1 - k]);
        let (p, _) = curve_at(piece.curve, t)?;
        *slot = if is_pole_point(chart, p) {
            let e = (other - t) * 1e-5;
            let near = uv_at(chart, piece, t + e, work)?.0;
            let far = uv_at(chart, piece, t + 2.0 * e, work)?.0;
            [2.0 * near[0] - far[0], 2.0 * near[1] - far[1]]
        } else {
            uv_at(chart, piece, t, work)?.0
        };
    }
    Ok(out)
}

/// The piece's parameter values where it crosses a surface break, plus its ends, ascending.
fn panels(chart: &Chart<'_>, piece: &Piece<'_>, work: &mut Work<'_>) -> Result<Vec<f64>, &'static str> {
    let mut cuts = vec![piece.t[0].min(piece.t[1]), piece.t[0].max(piece.t[1])];
    for pair in piece.samples.windows(2) {
        let [a, b] = pair else { continue };
        for d in 0..2 {
            for x in chart.cuts(d, a.1[d], b.1[d]) {
                let (mut lo, mut hi) = (a.0, b.0);
                let below = a.1[d] < x;
                for _ in 0..40 {
                    let mid = 0.5 * (lo + hi);
                    if (uv_at(chart, piece, mid, work)?.0[d] < x) == below {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                cuts.push(0.5 * (lo + hi));
            }
        }
    }
    // A sample sitting exactly on a break with the curve passing through it.
    for w in piece.samples.windows(3) {
        let [a, b, c] = w else { continue };
        for d in 0..2 {
            let x = b.1[d];
            let on = !chart.cuts(d, x - 1e-9, x + 1e-9).is_empty();
            if on && (a.1[d] - x) * (c.1[d] - x) < 0.0 {
                cuts.push(b.0);
            }
        }
    }
    // A trim curve that leaves the region: the projection clamps to the edge, so the path turns a
    // corner there and retraces the edge, and the integrand is continuous but not smooth across
    // that parameter. The crossing search above cannot find it, because a clamped sample sits
    // exactly on the edge instead of beyond it, so the corner is located from the samples here.
    for w in piece.samples.windows(2) {
        let [a, b] = w else { continue };
        for d in 0..2 {
            let Some([lo, hi]) = chart.bounds[d] else { continue };
            for x in [lo, hi] {
                let on_a = a.1[d] == x;
                if on_a == (b.1[d] == x) {
                    continue;
                }
                let (mut left, mut right) = (a.0, b.0);
                for _ in 0..60 {
                    let mid = 0.5 * (left + right);
                    if (uv_at(chart, piece, mid, work)?.0[d] == x) == on_a {
                        left = mid;
                    } else {
                        right = mid;
                    }
                }
                cuts.push(0.5 * (left + right));
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    let width = (piece.t[1] - piece.t[0]).abs();
    cuts.dedup_by(|x, y| (*x - *y).abs() <= 1e-10 * width);
    Ok(cuts)
}

/// The densities at one surface point.
fn density(j: &Jet, reference: P3) -> Values {
    let q = sub(j.p, reference);
    let n = cross(j.du, j.dv);
    let a = len(n);
    let f = dot(q, n);
    [a, q[0] * a, q[1] * a, q[2] * a, f / 3.0, q[0] * f / 4.0, q[1] * f / 4.0, q[2] * f / 4.0]
}

struct Integral<'c, 'a> {
    chart: &'c Chart<'a>,
    /// The antiderivative parameter.
    z: usize,
    z0: f64,
    reference: P3,
    split: u32,
}

impl Integral<'_, '_> {
    fn uv(&self, p: f64, z: f64) -> [f64; 2] {
        if self.z == 0 { [z, p] } else { [p, z] }
    }

    /// Gauss over `[a, b]` of parameter `axis`, split at breaks and then into `split` parts.
    fn over(&self, axis: usize, a: f64, b: f64, mut f: impl FnMut(f64, f64) -> Result<(), &'static str>) -> Result<(), &'static str> {
        let mut knots = self.chart.cuts(axis, a, b);
        if a > b {
            knots.reverse();
        }
        let mut from = a;
        for to in knots.into_iter().chain([b]) {
            for i in 0..self.split {
                let at = |i: u32| from + (to - from) * f64::from(i) / f64::from(self.split);
                gauss(at(i), at(i + 1), &mut f)?;
            }
            from = to;
        }
        Ok(())
    }

    /// `G(p, z)`.
    fn inner(&self, p: f64, z: f64, work: &mut Work<'_>) -> Result<Values, &'static str> {
        let mut total = [0.0; N];
        self.over(self.z, self.z0, z, |x, w| {
            let jet = self.chart.eval(self.uv(p, x), work)?;
            add(&mut total, &density(&jet, self.reference), w);
            Ok(())
        })?;
        Ok(total)
    }

    /// The whole parameter rectangle.
    fn whole(&self, work: &mut Work<'_>) -> Result<Values, &'static str> {
        let p = 1 - self.z;
        let (Some([a, b]), Some([c, d])) = (self.chart.bounds[p], self.chart.bounds[self.z]) else { return Err(DEGENERATE) };
        let mut total = [0.0; N];
        self.over(p, a, b, |x, w| {
            self.over(self.z, c, d, |y, v| {
                let jet = self.chart.eval(self.uv(x, y), work)?;
                add(&mut total, &density(&jet, self.reference), w * v);
                Ok(())
            })
        })?;
        Ok(total)
    }
}

struct Traced<'a> {
    loops: Vec<Vec<(Piece<'a>, Vec<f64>)>>,
    /// Limits of `(u, v)` at the start and end of every piece.
    ends: Vec<Vec<[[f64; 2]; 2]>>,
    /// Net parameter change around every loop.
    turns: Vec<[f64; 2]>,
}

fn trace_face<'a>(chart: &Chart<'_>, face: &Face<'a>, edges: &mut usize, work: &mut Work<'_>) -> Result<Traced<'a>, &'static str> {
    let mut out = Traced { loops: Vec::new(), ends: Vec::new(), turns: Vec::new() };
    for lp in &face.loops {
        let mut pieces = Vec::new();
        let mut limits = Vec::new();
        let mut previous: Option<[f64; 2]> = None;
        let mut turn = [0.0; 2];
        for &curve in lp {
            *edges += 1;
            if *edges > MAX_EDGES {
                return Err(BUDGET);
            }
            let cuts = curve_cuts(chart, curve)?;
            let samples = (4 * SAMPLES / cuts.len()).clamp(6, SAMPLES);
            for pair in cuts.windows(2) {
                let [a, b] = pair else { continue };
                let piece = trace(chart, curve, [*a, *b], previous, samples, work)?;
                let end = ends(chart, &piece, work)?;
                previous = Some(end[1]);
                for d in 0..2 {
                    turn[d] += end[1][d] - end[0][d];
                }
                let cuts = panels(chart, &piece, work)?;
                limits.push(end);
                pieces.push((piece, cuts));
            }
        }
        // The jumps between consecutive pieces count towards the turning number.
        for (i, end) in limits.iter().enumerate() {
            let Some(next) = limits.get((i + 1) % limits.len()) else { continue };
            for d in 0..2 {
                let jump = chart.near(d, next[0][d], end[1][d]) - end[1][d];
                turn[d] += jump;
            }
        }
        // An open loop would silently change the integral.
        for (i, (piece, _)) in pieces.iter().enumerate() {
            let Some((next, _)) = pieces.get((i + 1) % pieces.len()) else { continue };
            let (end, _) = curve_at(piece.curve, piece.t[1])?;
            let (start, _) = curve_at(next.curve, next.t[0])?;
            if len(sub(end, start)) > 1e-7 * chart.size {
                if tracing() {
                    eprintln!("[gm] loop gap {:e} of size", len(sub(end, start)) / chart.size);
                }
                return Err(GAP);
            }
        }
        out.loops.push(pieces);
        out.ends.push(limits);
        out.turns.push(turn);
    }
    Ok(out)
}

/// On a parameter rectangle without seams or poles a face is one outer loop with every other
/// loop a hole inside it. The closed integral would give a meaningless number for anything else.
fn check_nesting(traced: &Traced<'_>) -> Result<(), &'static str> {
    let polygons: Vec<Vec<[f64; 2]>> = traced
        .loops
        .iter()
        .map(|pieces| {
            let mut polygon = Vec::new();
            for (piece, _) in pieces {
                let samples = piece.samples.iter().map(|s| s.1);
                if piece.t[0] < piece.t[1] {
                    polygon.extend(samples);
                } else {
                    polygon.extend(samples.rev());
                }
            }
            polygon
        })
        .collect();
    let edges = |polygon: &[[f64; 2]]| {
        let next = polygon.iter().copied().cycle().skip(1);
        polygon.iter().copied().zip(next).collect::<Vec<_>>()
    };
    let turning: Vec<bool> = polygons
        .iter()
        .map(|polygon| {
            let origin = polygon.first().copied().unwrap_or_default();
            let twice: f64 =
                edges(polygon).iter().map(|(a, b)| (a[0] - origin[0]) * (b[1] - origin[1]) - (b[0] - origin[0]) * (a[1] - origin[1])).sum();
            twice > 0.0
        })
        .collect();
    let inside = |p: [f64; 2], polygon: &[[f64; 2]]| {
        edges(polygon).iter().filter(|(a, b)| (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])).count()
            % 2
            == 1
    };
    let mut outer = polygons.iter().zip(&turning).enumerate().filter(|(_, (_, ccw))| **ccw);
    let (Some((outer_index, (outer_loop, _))), None) = (outer.next(), outer.next()) else {
        return Err(NESTING);
    };
    for (i, hole) in polygons.iter().enumerate() {
        if i == outer_index {
            continue;
        }
        let Some(&point) = hole.first() else { return Err(NESTING) };
        let nested = polygons.iter().enumerate().any(|(j, other)| j != i && j != outer_index && inside(point, other));
        if !inside(point, outer_loop) || nested {
            return Err(NESTING);
        }
    }
    Ok(())
}

/// Integrate one face at one panel halving level.
#[allow(clippy::too_many_arguments)]
fn face_at_level(
    chart: &Chart<'_>,
    traced: &Traced<'_>,
    z: usize,
    reference: P3,
    level: u32,
    deviation: &mut f64,
    work: &mut Work<'_>,
) -> Result<Values, &'static str> {
    let p = 1 - z;
    let z0 = match chart.bounds[z] {
        Some([a, _]) => a,
        None => traced.loops.iter().flatten().flat_map(|x| x.0.samples.first()).map(|s| s.1[z]).next().unwrap_or(0.0),
    };
    let integral = Integral { chart, z, z0, reference, split: 1 << level };
    let sign = if z == 0 { 1.0 } else { -1.0 };
    let mut total = [0.0; N];
    let mut reduce = chart.period[z].is_some() || traced.loops.is_empty();
    for (k, ((pieces, limits), turn)) in traced.loops.iter().zip(&traced.ends).zip(&traced.turns).enumerate() {
        reduce |= chart.period[p].is_some_and(|period| turn[p].abs() > 0.5 * period);
        let before_loop = total[0];
        for (piece, cuts) in pieces {
            // The traversal direction of the curve parameter.
            let direction = if piece.t[1] > piece.t[0] { 1.0 } else { -1.0 };
            let before = total;
            for pair in cuts.windows(2) {
                let [a, b] = pair else { continue };
                if (work.stop)() {
                    return Err(CANCELLED);
                }
                for i in 0..integral.split {
                    let at = |i: u32| a + (b - a) * f64::from(i) / f64::from(integral.split);
                    let mut points = Vec::with_capacity(10);
                    gauss(at(i), at(i + 1), |t, w| {
                        points.push((t, w));
                        Ok(())
                    })?;
                    for (t, w) in points {
                        let (uv, distance, jet, tangent) = uv_at(chart, piece, t, work)?;
                        *deviation = deviation.max(distance);
                        let (e, f, g) = (dot(jet.du, jet.du), dot(jet.du, jet.dv), dot(jet.dv, jet.dv));
                        let (x, y) = (dot(jet.du, tangent), dot(jet.dv, tangent));
                        let det = e * g - f * f;
                        let rate = if det > 1e-14 * e * g && det > 0.0 {
                            [(g * x - f * y) / det, (e * y - f * x) / det]
                        } else {
                            return Err(TRACE);
                        };
                        let value = integral.inner(uv[p], uv[z], work)?;
                        add(&mut total, &value, sign * direction * w * rate[p]);
                    }
                }
            }
            if tracing() {
                eprintln!("[gm]     piece t {:?} dir {direction} area {:+.12e}", piece.t, total[0] - before[0]);
            }
        }
        // Sides of the parameter region that collapse to a pole.
        for (i, ((piece, _), end)) in pieces.iter().zip(limits).enumerate() {
            let Some(next) = limits.get((i + 1) % limits.len()) else { continue };
            let (point, _) = curve_at(piece.curve, piece.t[1])?;
            for &(at, pole) in &chart.poles[z] {
                let range = chart.bounds[z].map_or(0.0, |[a, b]| b - a);
                if len(sub(point, pole)) > 1e-7 * chart.size || (end[1][z] - at).abs() > 0.01 * range {
                    continue;
                }
                reduce = true;
                let from = end[1][p];
                let to = chart.near(p, next[0][p], from);
                let mut points = Vec::new();
                integral.over(p, from, to, |x, w| {
                    points.push((x, w));
                    Ok(())
                })?;
                for (x, w) in points {
                    let value = integral.inner(x, at, work)?;
                    add(&mut total, &value, sign * w);
                }
            }
        }
        if tracing() {
            eprintln!("[gm]     loop {k} contribution {:+.12e}", total[0] - before_loop);
        }
    }
    if reduce {
        let whole = integral.whole(work)?;
        if !(whole[0] > 0.0) {
            return Err(DEGENERATE);
        }
        let slack = 1e-7 * whole[0];
        let k = if traced.loops.is_empty() { 1.0 } else { ((slack - total[0]) / whole[0]).floor() + 1.0 };
        if tracing() {
            eprintln!("[gm]     reduce: partial area {:+.12e} whole {:+.12e} k {k}", total[0], whole[0]);
        }
        if !(k.abs() <= 16.0) {
            return Err(DEGENERATE);
        }
        add(&mut total, &whole, k);
    }
    if !(total[0] > 0.0) || total.iter().any(|x| !x.is_finite()) {
        return Err(DEGENERATE);
    }
    Ok(total)
}

/// Mass properties of a set of faces about `reference`. `size` is the diagonal of the body's
/// bounding box; all tolerances are relative to it. Errors are Japanese reasons for the user.
pub fn integrate(faces: &[Face<'_>], reference: P3, size: f64, options: Options, stop: &dyn Fn() -> bool) -> Result<Mass, &'static str> {
    if !(size.is_finite() && size > 0.0 && finite(reference)) || faces.is_empty() {
        return Err(EVAL);
    }
    let mut work = Work { evaluations: 0, limit: options.max_evaluations, stop };
    let scale = [size * size, size.powi(3), size.powi(3), size.powi(3), size.powi(3), size.powi(4), size.powi(4), size.powi(4)];
    let mut total = [0.0; N];
    let mut error: f64 = 0.0;
    let mut deviation: f64 = 0.0;
    let mut edges = 0;
    for (index, face) in faces.iter().enumerate() {
        if stop() {
            return Err(CANCELLED);
        }
        let chart = Chart::new(face.surface, size, &mut work)?;
        let traced = trace_face(&chart, face, &mut edges, &mut work)?;
        if tracing() {
            eprintln!(
                "[gm] face {index}: bounds {:?} breaks {:?} period {:?} poles ({}, {}) loops {} sign {} size {size:e}",
                chart.bounds,
                chart.breaks,
                chart.period,
                chart.poles[0].len(),
                chart.poles[1].len(),
                traced.loops.len(),
                face.sign
            );
            for (k, turn) in traced.turns.iter().enumerate() {
                eprintln!("[gm]   loop {k}: turn {turn:?} pieces {}", traced.loops[k].len());
                for (piece, cuts) in &traced.loops[k] {
                    eprintln!("[gm]     piece t {:?} cuts {:?} samples {}", piece.t, cuts, piece.samples.len());
                }
            }
            // The loop's area from the shape of its parameter path alone, by the shoelace rule on
            // dense samples, times the mean surface scale: independent of the quadrature.
            let never = || false;
            let mut own = Work { evaluations: 0, limit: 50_000_000, stop: &never };
            for (k, pieces) in traced.loops.iter().enumerate() {
                let mut twice = 0.0;
                let mut scale = 0.0;
                let mut count = 0.0;
                let mut skipped = 0;
                let mut previous: Option<[f64; 2]> = None;
                for (piece, _) in pieces {
                    for i in 0..=48u32 {
                        let t = piece.t[0] + (piece.t[1] - piece.t[0]) * f64::from(i) / 48.0;
                        let Ok((uv, _, jet, _)) = uv_at(&chart, piece, t, &mut own) else {
                            skipped += 1;
                            continue;
                        };
                        scale += len(cross(jet.du, jet.dv));
                        count += 1.0;
                        if let Some(a) = previous {
                            twice += a[0] * uv[1] - uv[0] * a[1];
                        }
                        previous = Some(uv);
                    }
                }
                let scale = if count > 0.0 { scale / count } else { 1.0 };
                eprintln!(
                    "[gm]   loop {k}: skipped {skipped}, shoelace {:+.12e} x scale {scale:.9} => area {:+.12e}",
                    0.5 * twice,
                    0.5 * twice * scale
                );
            }
        }
        let flat = chart.period.iter().all(Option::is_none) && chart.poles.iter().all(Vec::is_empty);
        if flat && traced.loops.len() > 1 {
            check_nesting(&traced)?;
        }
        let winds = |d: usize| chart.period[d].is_some_and(|p| traced.turns.iter().any(|t| t[d].abs() > 0.5 * p));
        // Antiderive along a parameter that does not need to close up.
        let z = match (chart.period[0].is_some(), chart.period[1].is_some()) {
            (true, false) => 1,
            (false, true) => 0,
            (true, true) => match (winds(0), winds(1)) {
                (false, _) => 0,
                (true, false) => 1,
                (true, true) => return Err(SEAM),
            },
            // A pole is an end of the antiderivative parameter.
            (false, false) => usize::from(chart.poles[0].is_empty() && !chart.poles[1].is_empty()),
        };
        if tracing() {
            eprintln!("[gm]   z {z} z0 {:?} p-periodic {}", chart.bounds[z], chart.period[1 - z].is_some());
        }
        let mut last: Option<Values> = None;
        let mut accepted = None;
        for level in 0..=MAX_LEVEL {
            let value = face_at_level(&chart, &traced, z, reference, level, &mut deviation, &mut work)?;
            if tracing() {
                eprintln!("[gm]   level {level} total {value:?} deviation {deviation:e}");
            }
            if let Some(last) = last {
                let change = (0..N).map(|i| (value[i] - last[i]).abs() / scale[i]).fold(0.0, f64::max);
                if change <= options.tolerance {
                    accepted = Some((value, change));
                    break;
                }
            }
            last = Some(value);
        }
        let (mut value, change) = accepted.ok_or(NOT_CONVERGED)?;
        if tracing() {
            eprintln!("[gm]   face done: area {:+.17e} volume {:+.17e} change {:e} deviation {deviation:e}", value[0], value[4], change);
        }
        if deviation > options.deviation * size {
            return Err(DEVIATION);
        }
        for x in &mut value[4..] {
            *x *= face.sign;
        }
        add(&mut total, &value, 1.0);
        error += change;
    }
    Ok(Mass {
        area: total[0],
        area_moment: [total[1], total[2], total[3]],
        volume: total[4],
        volume_moment: [total[5], total[6], total[7]],
        error,
        deviation,
        evaluations: work.evaluations,
    })
}

/// A guide near an intersection curve: at `t`, a point `L`, its derivative, and the normal `m`
/// (with derivative) of the plane through `L` in which the exact point is solved. `m` must be
/// continuous in `t`, so the solved curve is too.
pub type Leader = Box<dyn Fn(f64) -> Option<[P3; 4]>>;

/// The guide along a polyline, parameter `i` at vertex `i`, with its interior breaks. Plane
/// normals are interpolated between the vertex tangents, so vertices that are only near the
/// true curve leave no gap. `None` for fewer than two distinct points.
pub fn polyline_leader(mut points: Vec<P3>) -> Option<([f64; 2], Vec<f64>, Leader)> {
    points.dedup_by(|a, b| len(sub(*a, *b)) <= 1e-9);
    let last = points.len().checked_sub(1).filter(|&n| n > 0)?;
    let unit = |a: P3| {
        let l = len(a);
        [a[0] / l, a[1] / l, a[2] / l]
    };
    let segments: Vec<P3> = points.windows(2).filter_map(|w| Some(unit(sub(*w.get(1)?, *w.first()?)))).collect();
    let closed = points.first().zip(points.last()).is_some_and(|(a, b)| len(sub(*a, *b)) <= 1e-9);
    let tangents: Vec<P3> = (0..=last)
        .filter_map(|i| {
            let before = i.checked_sub(1).or_else(|| closed.then(|| last - 1));
            let after = if i < last { Some(i) } else { closed.then_some(0) };
            let mut t = [0.0; 3];
            for s in [before, after].into_iter().flatten() {
                for (t, x) in t.iter_mut().zip(segments.get(s)?) {
                    *t += x;
                }
            }
            (len(t) > 1e-6).then(|| unit(t))
        })
        .collect();
    if tangents.len() != points.len() {
        return None;
    }
    let breaks = (1..last).map(|i| i as f64).collect();
    let at = move |t: f64| {
        let i = (t.max(0.0).floor() as usize).min(last - 1);
        let (a, b) = (points.get(i)?, points.get(i + 1)?);
        let (m, n) = (tangents.get(i)?, tangents.get(i + 1)?);
        let s = t - i as f64;
        let d = sub(*b, *a);
        let turn = sub(*n, *m);
        Some([std::array::from_fn(|k| a[k] + s * d[k]), d, std::array::from_fn(|k| m[k] + s * turn[k]), turn])
    };
    let at: Leader = Box::new(at);
    Some(([0.0, last as f64], breaks, at))
}

type LeaderRef<'a> = &'a dyn Fn(f64) -> Option<[P3; 4]>;

/// How far a stored leader may lie from the true intersection of its two surfaces and still be
/// taken for an approximation of it: a boolean's polyline chords and a healed arc both sag by
/// thousandths of the body size, while the solved point it leads to is exact to rounding.
const LEADER_NEAR: f64 = 1e-2;

/// The intersection of two surfaces near a leader curve: each point is solved on both surfaces
/// in the leader's plane, so the trim is exact rather than the leader's chord.
pub struct SurfaceIntersection<'a> {
    charts: [Chart<'a>; 2],
    range: [f64; 2],
    breaks: Vec<f64>,
    leader: LeaderRef<'a>,
    size: f64,
    /// Parameters found last, the next Newton start.
    last: std::cell::Cell<Option<[[f64; 2]; 2]>>,
}

impl<'a> SurfaceIntersection<'a> {
    pub fn new(
        surfaces: [&'a dyn TrimSurface; 2],
        range: [f64; 2],
        breaks: Vec<f64>,
        leader: LeaderRef<'a>,
        size: f64,
    ) -> Result<Self, &'static str> {
        let never = || false;
        let mut work = Work { evaluations: 0, limit: 100_000, stop: &never };
        let charts = [Chart::new(surfaces[0], size, &mut work)?, Chart::new(surfaces[1], size, &mut work)?];
        Ok(Self { charts, range, breaks, leader, size, last: std::cell::Cell::new(None) })
    }

    /// Solve for the point near `start` on both surfaces and in the plane through `start`
    /// normal to `along`, from `warm` or from a search of the whole surfaces. The answer is
    /// accepted only when the point's residual distance to both surfaces and to that plane is
    /// at rounding level, and only when it stays near `start`.
    fn solve(&self, start: P3, along: P3, warm: Option<[[f64; 2]; 2]>, work: &mut Work<'_>) -> Option<([[f64; 2]; 2], [[f64; 3]; 2], P3)> {
        let al = len(along);
        let mut guesses = match warm {
            Some(g) => g,
            None => [locate(&self.charts[0], start, work).ok()?, locate(&self.charts[1], start, work).ok()?],
        };
        let mut p = start;
        let mut normals = [[0.0; 3]; 2];
        let mut best: Option<(f64, [[f64; 2]; 2], [[f64; 3]; 2], P3)> = None;
        for iteration in 0..40 {
            let mut gap = [0.0; 2];
            for i in 0..2 {
                let (mut uv, distance, mut jet) = project(&self.charts[i], p, guesses[i], work).ok()?;
                // A stale start may lead elsewhere on the surface.
                if iteration == 0 && distance > 0.01 * self.size {
                    let seed = locate(&self.charts[i], p, work).ok()?;
                    (uv, _, jet) = project(&self.charts[i], p, seed, work).ok()?;
                }
                guesses[i] = uv;
                let n = cross(jet.du, jet.dv);
                let l = len(n);
                if !(l > 0.0) {
                    return None;
                }
                normals[i] = [n[0] / l, n[1] / l, n[2] / l];
                gap[i] = dot(normals[i], sub(jet.p, p));
            }
            // Convergence is the residual itself: the distance from `p` to both surfaces and to
            // the plane, so a step that stopped shrinking cannot pass as solved.
            let rhs = [gap[0], gap[1], dot(along, sub(start, p))];
            let residual = rhs[0].abs().max(rhs[1].abs()).max((rhs[2] / al).abs());
            if !(residual > 0.0) || best.is_none_or(|b| residual < b.0) {
                best = Some((residual, guesses, normals, p));
            }
            if residual <= 1e-11 * self.size {
                break;
            }
            // Solve [n0; n1; along] delta = rhs by Cramer's rule.
            let c = [cross(normals[1], along), cross(along, normals[0]), cross(normals[0], normals[1])];
            let det = dot(normals[0], c[0]);
            if !(det.abs() > 1e-9 * al) {
                if tracing() {
                    eprintln!("[gm] fb solve det {:e}", det.abs() / al);
                }
                return None;
            }
            let delta: P3 = std::array::from_fn(|k| (rhs[0] * c[0][k] + rhs[1] * c[1][k] + rhs[2] * c[2][k]) / det);
            p = std::array::from_fn(|k| p[k] + delta[k]);
            if !finite(p) {
                break;
            }
        }
        let (residual, guesses, normals, p) = best?;
        // Rounding itself limits the residual when the coordinates are large; what is left is
        // still orders finer than the stored curve the leader came from.
        if !(residual <= 1e-9 * self.size) || len(sub(p, start)) > LEADER_NEAR * self.size {
            if tracing() {
                eprintln!("[gm] fb solve reject residual {:e} move {:e}", residual / self.size, len(sub(p, start)) / self.size);
            }
            return None;
        }
        Some((guesses, normals, p))
    }

    /// Whether this edge really is the intersection of its two surfaces: solved at nine
    /// parameters, with every point close to the stored curve and the surfaces meeting at a
    /// clear angle. A seam, where both sides are the same surface, has no such direction and is
    /// refused, so the stored curve stays the answer there.
    pub fn sound(&self) -> bool {
        let [a, b] = self.range;
        let never = || false;
        let mut work = Work { evaluations: 0, limit: 200_000, stop: &never };
        for k in 0..=8 {
            let t = a + (b - a) * f64::from(k) / 8.0;
            let Some([start, _, along, _]) = (self.leader)(t) else {
                return false;
            };
            let Some((_, normals, p)) = self.solve(start, along, None, &mut work) else {
                return false;
            };
            if !(len(cross(normals[0], normals[1])) > 0.2) {
                if tracing() {
                    eprintln!("[gm] fb sound angle {:e}", len(cross(normals[0], normals[1])));
                }
                return false;
            }
            if len(sub(p, start)) > LEADER_NEAR * self.size {
                if tracing() {
                    eprintln!("[gm] fb sound move {:e} at {k}", len(sub(p, start)));
                }
                return false;
            }
        }
        true
    }
}

impl TrimCurve for SurfaceIntersection<'_> {
    fn range(&self) -> [f64; 2] {
        self.range
    }
    fn breaks(&self) -> Vec<f64> {
        self.breaks.clone()
    }
    fn jet(&self, t: f64) -> Option<(P3, P3)> {
        let [start, step_along, along, bend] = (self.leader)(t)?;
        let al = len(along);
        if !(al > 0.0) {
            return None;
        }
        let never = || false;
        let mut work = Work { evaluations: 0, limit: 100_000, stop: &never };
        // The last parameters found are only a starting point: a stale one can lead to another
        // part of the intersection, so a failure falls back to a search of the whole surface.
        let mut solved = None;
        for warm in [self.last.get(), None] {
            if let Some(found) = self.solve(start, along, warm, &mut work) {
                solved = Some(found);
                break;
            }
        }
        let Some((guesses, normals, p)) = solved else {
            // The two surfaces do not determine this point; the stored curve is the answer.
            if tracing() {
                eprintln!("[gm] fb jet solved t {t}");
            }
            return Some((start, step_along));
        };
        self.last.set(Some(guesses));
        let d = cross(normals[0], normals[1]);
        let dl = len(d);
        let den = dot(d, along);
        // A seam, or two surfaces that touch at a shallow angle, leaves no intersection
        // direction: dividing by it would turn rounding into a huge tangent, so the stored
        // curve stays the answer.
        if !(dl > 0.2) || !(den.abs() > 1e-3 * dl * al) {
            if tracing() {
                eprintln!("[gm] fb jet angle t {t} dl {dl:e} den {:e}", den.abs() / (dl * al));
            }
            return Some((start, step_along));
        }
        let speed = (dot(along, step_along) - dot(sub(p, start), bend)) / den;
        if !speed.is_finite() {
            return Some((start, step_along));
        }
        Some((p, [d[0] * speed, d[1] * speed, d[2] * speed]))
    }
}
