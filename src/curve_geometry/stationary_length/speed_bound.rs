//! Certified speed bounds on one polynomial piece of a NURBS curve.
//!
//! On a knot span the curve is C = A / w with A, w polynomials of degree p.
//! In Bernstein form on the span (local parameter s in [0, 1]) the numerator
//! of C' = (A' w - A w') / w^2 is a vector polynomial N of degree 2p - 1 with
//! Bezier coefficients N_k, and w has positive Bezier weights w_j. Hence
//! dist(0, hull{N_k}) / max w_j^2 <= |C'(s)| <= max |N_k| / min w_j^2.
//! Halving the piece (de Casteljau) shrinks the hulls towards the curve, so a
//! few levels separate a speed that stays well away from zero from one that
//! may come close to it.
use super::super::{H, MAX_DEGREE, NurbsCurve, Point3, dot, norm, span, sub};

/// Bezier degree of N is at most 2 * MAX_DEGREE - 1.
const N_MAX: usize = 2 * MAX_DEGREE;
/// Halving levels tried before a span is handed to the sampling search.
const MAX_LEVEL: usize = 5;
/// Iterations of the min-norm (Gilbert) search for a hull distance bound.
const HULL_STEPS: usize = 16;

#[derive(Clone, Copy)]
struct Piece {
    n: [Point3; N_MAX],
    w: [f64; MAX_DEGREE + 1],
}

fn binomial(n: usize, k: usize) -> f64 {
    (0..k).fold(1., |a, i| a * (n - i) as f64 / (i + 1) as f64)
}

fn mid(a: Point3, b: Point3) -> Point3 {
    std::array::from_fn(|i| 0.5 * (a[i] + b[i]))
}

/// Halve the Bernstein coefficients `c` (degree `c.len() - 1`) in place,
/// writing the right half to `right`.
fn halve<T: Copy>(c: &mut [T], right: &mut [T], avg: impl Fn(T, T) -> T) {
    let m = c.len();
    let mut tmp = [c[0]; N_MAX];
    tmp[..m].copy_from_slice(c);
    let mut left = [c[0]; N_MAX];
    left[0] = tmp[0];
    right[m - 1] = tmp[m - 1];
    for r in 1..m {
        for j in 0..m - r {
            tmp[j] = avg(tmp[j], tmp[j + 1]);
        }
        left[r] = tmp[0];
        right[m - 1 - r] = tmp[m - 1 - r];
    }
    c.copy_from_slice(&left[..m]);
}

/// Lower bound on dist(0, hull{points}), or None once the hull is seen to
/// come within `floor` of the origin (or the search gives up).
fn hull_distance_above(points: &[Point3], start: Point3, floor: f64) -> Option<f64> {
    let mut x = start;
    for _ in 0..HULL_STEPS {
        let len = norm(x);
        // NaN compares false: give up.
        let clear = len > floor;
        if !clear {
            return None;
        }
        let (v, support) = points
            .iter()
            .map(|&v| (v, dot(x, v)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        // Support function: every hull point y has (x / |x|) . y >= support / |x|.
        let lower = support / len;
        if lower > floor {
            return Some(lower);
        }
        let e = sub(x, v);
        let ee = dot(e, e);
        let moves = ee > 0.;
        if !moves {
            return None;
        }
        let t = (dot(x, e) / ee).clamp(0., 1.);
        x = std::array::from_fn(|i| x[i] - t * e[i]);
    }
    None
}

impl Piece {
    fn bounds(&self, deg_n: usize, deg_w: usize) -> Option<(f64, f64, f64)> {
        let (mut w_lo, mut w_hi) = (f64::INFINITY, 0_f64);
        for &w in &self.w[..=deg_w] {
            w_lo = w_lo.min(w);
            w_hi = w_hi.max(w);
        }
        let n = &self.n[..=deg_n];
        let top = n.iter().fold(0_f64, |m, &v| m.max(norm(v)));
        if !(w_lo > 0. && w_hi.is_finite() && top.is_finite()) {
            return None;
        }
        // Speed bounds in the span's s units, and the |C'| scale of N.
        Some((top / (w_lo * w_lo), w_hi * w_hi, top))
    }
    fn split(&mut self, deg_n: usize, deg_w: usize) -> Piece {
        let mut right = *self;
        halve(&mut self.n[..=deg_n], &mut right.n[..=deg_n], mid);
        halve(&mut self.w[..=deg_w], &mut right.w[..=deg_w], |a, b| {
            0.5 * (a + b)
        });
        right
    }
    /// N at the middle of the piece: a point of the hull near the curve.
    fn centre(&self, deg_n: usize) -> Point3 {
        let scale = 0.5_f64.powi(deg_n as i32);
        let mut c = [0.; 3];
        for (k, v) in self.n[..=deg_n].iter().enumerate() {
            let b = binomial(deg_n, k) * scale;
            for (c, v) in c.iter_mut().zip(v) {
                *c += b * v;
            }
        }
        c
    }
}

/// Bezier form of span `k` restricted to native [lo, hi] (inside the span):
/// blossom values with (p - j) arguments `lo` and j arguments `hi`, by the
/// same de Boor recurrence the evaluator uses.
fn bezier(n: &NurbsCurve, k: usize, lo: f64, hi: f64) -> [H; MAX_DEGREE + 1] {
    let p = n.degree;
    let knots = &n.knots;
    let mut out = [[0.; 4]; MAX_DEGREE + 1];
    for (j, b) in out.iter_mut().enumerate().take(p + 1) {
        let mut d = [[0.; 4]; MAX_DEGREE + 1];
        d[..=p].copy_from_slice(&n.h[k - p..=k]);
        for r in 1..=p {
            let t = if r <= j { hi } else { lo };
            for jj in (r..=p).rev() {
                let i = k - p + jj;
                let den = knots[i + p - r + 1] - knots[i];
                let alpha = if den == 0. { 0. } else { (t - knots[i]) / den };
                d[jj] = std::array::from_fn(|c| (1. - alpha) * d[jj - 1][c] + alpha * d[jj][c]);
            }
        }
        *b = d[p];
    }
    out
}

/// True when the speed on native [lo, hi] provably stays above
/// `ratio` times its maximum there (both measured in any one parameter).
/// `ends` are the speeds the evaluator reports at the two window ends in
/// normalized units, and `scale` converts this piece's s units to those.
pub(super) fn speed_stays_above(
    n: &NurbsCurve,
    lo: f64,
    hi: f64,
    scale: f64,
    ends: [f64; 2],
    ratio: f64,
) -> bool {
    let p = n.degree;
    if !(lo < hi && scale.is_finite() && scale > 0. && (2..=MAX_DEGREE).contains(&p)) {
        return false;
    }
    let count = n.h.len();
    let k = span(p, count, &n.knots, lo + (hi - lo) / 2.);
    if !(n.knots[k] <= lo && hi <= n.knots[k + 1]) {
        return false;
    }
    // At a knot where C' may jump, the evaluator reads the neighbouring piece
    // a few ulps inside the window; leave such spans to the sampling search.
    // The domain ends have no neighbouring piece.
    let (first, last) = (n.knots[p], n.knots[count]);
    let jump = |t: f64| first < t && t < last && n.knots.iter().filter(|&&u| u == t).count() >= p;
    if jump(lo) || jump(hi) {
        return false;
    }
    let b = bezier(n, k, lo, hi);
    let mut piece = Piece {
        n: [[0.; 3]; N_MAX],
        w: [0.; MAX_DEGREE + 1],
    };
    let a = |j: usize| -> Point3 { [b[j][0], b[j][1], b[j][2]] };
    for (w, b) in piece.w.iter_mut().zip(&b[..=p]) {
        *w = b[3];
    }
    // N = A' w - A w' as a product of Bernstein polynomials of degrees
    // p - 1 and p.
    let deg_n = 2 * p - 1;
    for i in 0..p {
        let da: Point3 = std::array::from_fn(|c| p as f64 * (b[i + 1][c] - b[i][c]));
        let dw = p as f64 * (b[i + 1][3] - b[i][3]);
        let ci = binomial(p - 1, i);
        for j in 0..=p {
            let f = ci * binomial(p, j) / binomial(deg_n, i + j);
            let aj = a(j);
            let wj = b[j][3];
            for ((x, da), aj) in piece.n[i + j].iter_mut().zip(da).zip(aj) {
                *x += f * (da * wj - dw * aj);
            }
        }
    }
    let (end_lo, end_hi) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
    if !(end_lo.is_finite() && end_hi.is_finite()) {
        return false;
    }
    // Rounding guard: evaluator speeds and these bounds agree to far better
    // than one part in 1e9 of the span's speed scale.
    const GUARD: f64 = 1e-9;
    // The window ends and the ends of every piece are actual speeds: once the
    // smallest seen is within `ratio` of the largest, no bound can certify,
    // so give up early (declining is always safe).
    let (mut seen_lo, mut seen_hi) = (end_lo, end_hi);
    let mut pending = vec![piece];
    // Certified (lower, upper) speed bounds of the pieces that passed.
    let mut passed: Vec<(f64, f64)> = Vec::new();
    let floor_of = |top: f64| ratio * top * (1. + GUARD) + GUARD * top;
    for level in 0..=MAX_LEVEL {
        let mut bounds = Vec::with_capacity(pending.len());
        // The current leaves cover the window, so this bounds its maximum.
        let mut top = passed.iter().fold(end_hi, |m, &(_, u)| m.max(u));
        for q in &pending {
            let Some((upper, w2, n_top)) = q.bounds(deg_n, p) else {
                return false;
            };
            top = top.max(upper * scale);
            bounds.push((upper * scale, w2, n_top));
        }
        for q in &pending {
            for (v, w) in [(q.n[0], q.w[0]), (q.n[deg_n], q.w[p])] {
                let speed = norm(v) / (w * w) * scale;
                seen_lo = seen_lo.min(speed);
                seen_hi = seen_hi.max(speed);
            }
        }
        let hopeful = seen_lo > floor_of(seen_hi);
        if !hopeful {
            return false;
        }
        let floor = floor_of(top);
        let mut next = Vec::new();
        for (mut q, (upper, w2, n_top)) in pending.into_iter().zip(bounds) {
            // Needed: dist(0, hull) * scale / w2 > floor.
            let need = floor * w2 / scale + GUARD * n_top;
            match hull_distance_above(&q.n[..=deg_n], q.centre(deg_n), need) {
                Some(d) => passed.push(((d - GUARD * n_top) * scale / w2, upper)),
                None if level < MAX_LEVEL => {
                    let right = q.split(deg_n, p);
                    next.extend([q, right]);
                }
                None => return false,
            }
        }
        if next.is_empty() {
            // Finer pieces can only lower the maximum, so earlier passes hold.
            let top = passed.iter().fold(end_hi, |m, &(_, u)| m.max(u));
            let floor = floor_of(top);
            return end_lo > floor && passed.iter().all(|&(d, _)| d > floor);
        }
        pending = next;
    }
    false
}
