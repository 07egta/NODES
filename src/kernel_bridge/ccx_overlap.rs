//! Coincident (overlapping) stretches of two curves for the curve-curve
//! intersection.
//!
//! Inside an overlap every parameter is a root of the gap, so the pointwise
//! refinement returns one point per sample pair: a cloud. Here an overlap is
//! found once, as a parameter interval on curve A, from both curves' dense
//! samples and exact projections, and reported by its two ends. See
//! [`coincident_runs`] for how it is told apart from a contact window.

use super::{
    P3, Piece, R, Sample, Stop, dist, dot, intersection_jet, intersection_jet2, stopped, sub, tol,
};

/// Largest gap at which two curves count as coincident. Exact coincidence of
/// independently built pieces is at round-off (about 1e-12 at 1000 mm from
/// the origin), well inside both this and [`FINE`].
pub(super) const GAP: f64 = tol::ABS * 1e-2;
/// The finer level used to tell an overlap from a contact window.
const FINE: f64 = GAP * 1e-2;

/// One curve as its exact pieces and dense samples. Global parameter
/// `g = piece + t`, in `[0, pieces]`.
pub(super) struct Dense<'a> {
    pub pieces: &'a [Piece],
    pub samples: &'a [Sample],
    pub closed: bool,
}

impl Dense<'_> {
    fn span(&self) -> f64 {
        self.pieces.len() as f64
    }

    fn locate(&self, g: f64) -> (usize, f64) {
        let n = self.span();
        let g = if self.closed {
            g.rem_euclid(n)
        } else {
            g.clamp(0., n)
        };
        let i = (g.floor() as usize).min(self.pieces.len() - 1);
        (i, (g - i as f64).clamp(0., 1.))
    }

    pub(super) fn point(&self, g: f64) -> P3 {
        let (i, t) = self.locate(g);
        self.pieces[i].point_at(t)
    }

    /// Nearest point of the curve to `p`: (global parameter, distance). The
    /// nearest dense segment seeds a Newton projection on its exact piece.
    pub(super) fn project(&self, p: P3) -> (f64, f64) {
        let mut best: Option<(usize, f64, f64, f64)> = None;
        for w in self.samples.windows(2) {
            let (x0, x1) = (w[0], w[1]);
            if x0.0 != x1.0 {
                continue;
            }
            let (s, d) = point_segment(p, x0.2, x1.2);
            if best.is_none_or(|b| d < b.2) {
                best = Some((x0.0, x0.1 + (x1.1 - x0.1) * s, d, dist(x0.2, x1.2)));
            }
        }
        let Some((i, mut t, d, len)) = best else {
            return (0., f64::INFINITY);
        };
        if d > len * 0.5 + tol::ABS * 10. {
            return (i as f64 + t, d);
        }
        let piece = &self.pieces[i];
        // Work relative to `p`: the jet's point is the offset from `p`.
        let gap = |t: f64| intersection_jet(piece, t, p).map(|(q, _)| dot(q, q));
        let Some(mut f) = gap(t) else {
            return (i as f64 + t, d);
        };
        for _ in 0..40 {
            let Some([q, dq, ddq]) = intersection_jet2(piece, t, p) else {
                break;
            };
            let g = dot(q, dq);
            let h = dot(dq, dq) + dot(q, ddq);
            let step = if h > 0. { -g / h } else { -g.signum() * 1e-3 };
            let mut factor = 1.;
            let mut moved = false;
            for _ in 0..30 {
                let next = (t + factor * step).clamp(0., 1.);
                if !next.is_finite() || next == t {
                    break;
                }
                if let Some(nf) = gap(next).filter(|nf| *nf < f) {
                    (t, f, moved) = (next, nf, true);
                    break;
                }
                factor *= 0.5;
            }
            if !moved {
                break;
            }
        }
        (i as f64 + t, f.sqrt())
    }
}

fn point_segment(p: P3, a: P3, b: P3) -> (f64, f64) {
    let d = sub(b, a);
    let l2 = dot(d, d);
    let s = if l2 > 0. {
        (dot(sub(p, a), d) / l2).clamp(0., 1.)
    } else {
        0.
    };
    let q = std::array::from_fn(|k| a[k] + d[k] * s);
    (s, dist(p, q))
}

/// A coincident stretch as a parameter interval `[g0, g1]` on curve A. On a
/// closed A the interval may run across the seam (`g0 < 0`); `whole` marks
/// two closed curves that coincide everywhere.
#[derive(Clone, Copy, Debug)]
pub(super) struct Run {
    pub g0: f64,
    pub g1: f64,
    pub whole: bool,
}

/// Every coincident stretch of A with B, in A's parameter order.
///
/// Candidates are maximal runs of A parameters (A's dense samples and the
/// projections of B's dense samples) whose gap and consecutive midpoint gaps
/// are within [`GAP`]. Each end is then located twice, within [`GAP`] and
/// within [`FINE`] = GAP / 100: pinned to the outermost exact end or piece
/// joint of either curve still coincident inside the end bracket, otherwise
/// by bisection. A true overlap has the same extent at both levels (its
/// interior gap is round-off and its ends are exact), while a contact window
/// shrinks: by 10x at a tangential touch (gap quadratic in the parameter) and
/// by 100x at a transverse or near-parallel crossing (linear). A candidate is
/// an overlap when it is longer than the point-identity distance and keeps at
/// least half its length at the finer level.
pub(super) fn coincident_runs(a: &Dense, b: &Dense, stop: Stop) -> R<Vec<Run>> {
    let n = a.span();
    let gap = |g: f64| b.project(a.point(g)).1;
    let mut params: Vec<f64> = a.samples.iter().map(|s| s.0 as f64 + s.1).collect();
    for s in b.samples {
        stopped(stop)?;
        let (g, d) = a.project(s.2);
        if d <= GAP {
            params.push(g);
        }
    }
    params.sort_by(f64::total_cmp);
    params.dedup_by(|x, y| (*x - *y).abs() <= 1e-12);
    let mut gaps = Vec::with_capacity(params.len());
    for &g in &params {
        stopped(stop)?;
        gaps.push(gap(g));
    }
    // Maximal stretches of coincident parameters with coincident midpoints,
    // each with the first non-coincident parameter outside either end (none
    // at an end of A).
    type Stretch = (usize, usize, Option<f64>, Option<f64>);
    let mut stretches: Vec<Stretch> = Vec::new();
    let mut k = 0;
    while k < params.len() {
        if gaps[k] > GAP {
            k += 1;
            continue;
        }
        let lo = k;
        let before = if k == 0 {
            None
        } else if gaps[k - 1] > GAP {
            Some(params[k - 1])
        } else {
            Some(0.5 * (params[k - 1] + params[k]))
        };
        let after = loop {
            if k + 1 >= params.len() {
                break None;
            }
            if gaps[k + 1] > GAP {
                break Some(params[k + 1]);
            }
            let mid = 0.5 * (params[k] + params[k + 1]);
            if gap(mid) > GAP {
                break Some(mid);
            }
            k += 1;
        };
        stretches.push((lo, k, before, after));
        k += 1;
    }
    if stretches.is_empty() {
        return Ok(Vec::new());
    }
    let last = params.len() - 1;
    // Exact places where a coincidence of analytic pieces can stop.
    let mut stops: Vec<f64> = (0..=a.pieces.len()).map(|i| i as f64).collect();
    for piece in b.pieces {
        stopped(stop)?;
        for p in [piece.point_at(0.), piece.point_at(1.)] {
            let (g, d) = a.project(p);
            if d <= GAP {
                stops.push(g);
            }
        }
    }
    // The end of a stretch between a coincident `inner` and a
    // non-coincident `outer` parameter: the boundary by bisection, pinned
    // back to the outermost coincident stop before it. The whole way from
    // `inner` must stay coincident; otherwise the bracket shrinks to the
    // first gap found and the search repeats.
    let locate = |inner: f64, outer: Option<f64>, limit: f64| -> f64 {
        let Some(mut outer) = outer else {
            return inner;
        };
        for _ in 0..8 {
            let (mut inside, mut outside) = (inner, outer);
            for _ in 0..52 {
                let mid = 0.5 * (inside + outside);
                if gap(mid) <= limit {
                    inside = mid;
                } else {
                    outside = mid;
                }
            }
            let (lo, hi) = (inner.min(inside), inner.max(inside));
            let end = stops
                .iter()
                .flat_map(|&g| if a.closed { [g - n, g, g + n] } else { [g; 3] })
                .filter(|&g| g >= lo && g <= hi && gap(g) <= limit)
                .min_by(|x, y| (x - inside).abs().total_cmp(&(y - inside).abs()))
                .unwrap_or(inside);
            match (1..8)
                .map(|k| inner + (end - inner) * k as f64 / 8.)
                .find(|&x| gap(x) > limit)
            {
                Some(x) => outer = x,
                None => return end,
            }
        }
        inner
    };
    let length = |g0: f64, g1: f64| -> f64 {
        (0..16)
            .map(|k| {
                let x = |k: usize| g0 + (g1 - g0) * k as f64 / 16.;
                dist(a.point(x(k)), a.point(x(k + 1)))
            })
            .sum()
    };
    // (parameter indices, start (inner, outer), end (inner, outer), whole).
    type Ends = (f64, Option<f64>);
    let mut candidates: Vec<(Vec<usize>, Ends, Ends, bool)> = Vec::new();
    let (first, tail) = (stretches[0], stretches[stretches.len() - 1]);
    if a.closed && stretches.len() == 1 && first.0 == 0 && first.1 == last {
        candidates.push(((0..=last).collect(), (0., None), (n, None), true));
    } else {
        // On a closed A the first and last parameters are one point, so the
        // stretches through them are one stretch across the seam.
        let wraps = a.closed && stretches.len() >= 2 && first.0 == 0 && tail.1 == last;
        let body = if wraps {
            candidates.push((
                (tail.0..=tail.1).chain(first.0..=first.1).collect(),
                (params[tail.0] - n, tail.2.map(|g| g - n)),
                (params[first.1], first.3),
                false,
            ));
            &stretches[1..stretches.len() - 1]
        } else {
            &stretches[..]
        };
        for &(lo, hi, before, after) in body {
            candidates.push((
                (lo..=hi).collect(),
                (params[lo], before),
                (params[hi], after),
                false,
            ));
        }
    }
    let mut runs = Vec::new();
    for (indices, start, end, whole) in candidates {
        stopped(stop)?;
        if indices.iter().any(|&i| gaps[i] > FINE) {
            continue;
        }
        let coarse = length(locate(start.0, start.1, GAP), locate(end.0, end.1, GAP));
        let (g0, g1) = (locate(start.0, start.1, FINE), locate(end.0, end.1, FINE));
        if coarse > tol::ABS * 100. && length(g0, g1) >= 0.5 * coarse {
            runs.push(Run { g0, g1, whole });
        }
    }
    runs.sort_by(|x, y| x.g0.total_cmp(&y.g0));
    Ok(runs)
}

/// True when a refined point candidate belongs to a coincident stretch: its
/// parameter on A is inside the stretch, or A stays within `reach` of B all
/// the way from the stretch end to it (the residual allowance spill-over of
/// the pointwise refinement around an end).
pub(super) fn absorbed(a: &Dense, b: &Dense, run: &Run, g: f64, reach: f64) -> bool {
    let n = a.span();
    let shifts: &[f64] = if a.closed { &[0., -n, n] } else { &[0.] };
    for &s in shifts {
        let x = g + s;
        if x >= run.g0 - 1e-12 && x <= run.g1 + 1e-12 {
            return true;
        }
    }
    for &s in shifts {
        let x = g + s;
        for e in [run.g0, run.g1] {
            if (x - e).abs() > 1. {
                continue;
            }
            if (1..=16).all(|k| b.project(a.point(e + (x - e) * k as f64 / 16.)).1 <= reach) {
                return true;
            }
        }
    }
    false
}
