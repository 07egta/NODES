//! Conservative exclusion of intersections of two positive-weight NURBS.
//! All boxes are in native knot coordinates, NOT normalized evaluator UV.
//! This is a search cover, not a curve tracer or a proof of existence.
use super::{NurbsSurface, Point3};
use crate::robust_geometry::Interval;

type I = Interval;
type H = [I; 4];

/// Closed parameter box (u_a, v_a, u_b, v_b).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParameterBox {
    pub axes: [[f64; 2]; 4],
}

impl ParameterBox {
    pub fn midpoint(self) -> [f64; 4] {
        self.axes.map(|[a, b]| a + (b - a) * 0.5)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnresolvedReason {
    ParameterResolution,
    DepthLimit,
    WorkLimit,
    Cancelled,
    FloatingPointResolution,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnresolvedBox {
    pub parameters: ParameterBox,
    pub reason: UnresolvedReason,
}

/// Ordinary floating-point evaluation, NOT an existence certificate.
/// Each point is evaluated on its own surface; residual is their distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumericalSample {
    pub uv_a: [f64; 2],
    pub uv_b: [f64; 2],
    pub point_a: Point3,
    pub point_b: Point3,
    pub residual: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct SearchOptions {
    pub max_boxes: usize,
    pub max_depth: usize,
    /// Stop refining when each parameter extent is at most this fraction of
    /// its original native domain. This is NOT a geometric error tolerance.
    pub parameter_fraction: f64,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            max_boxes: 25_000,
            max_depth: 56,
            parameter_fraction: 1.0 / 128.0,
        }
    }
}

#[derive(Debug)]
pub struct SearchReport {
    pub domain: ParameterBox,
    pub visited: usize,
    pub excluded: usize,
    pub subdivided: usize,
    /// The union of these closed boxes contains every possible exact root.
    /// Pending boxes are retained even on cancellation or work exhaustion.
    pub unresolved: Vec<UnresolvedBox>,
    /// Best observed numerical residual, optionally improved by bounded local
    /// refinement. Not a root or intersection-topology certificate.
    pub best_sample: Option<NumericalSample>,
}

impl SearchReport {
    /// A statement about exact mathematical surfaces represented by the
    /// binary64 inputs, not measurement error or a CAD contact tolerance.
    pub fn proven_disjoint(&self) -> bool {
        self.unresolved.is_empty()
    }
}

fn point(x: f64) -> Option<I> {
    I::new(x, x)
}

fn hull(a: I, b: I) -> Option<I> {
    let (al, ah) = a.bounds();
    let (bl, bh) = b.bounds();
    I::new(al.min(bl), ah.max(bh))
}

fn clip(a: I, b: I) -> Option<I> {
    let (al, ah) = a.bounds();
    let (bl, bh) = b.bounds();
    I::new(al.max(bl), ah.min(bh))
}

/// Division by a strictly positive enclosure, with outward rounding.
/// Return None on a nonpositive or non-finite denominator or overflow.
fn divide(a: I, b: I) -> Option<I> {
    let (al, ah) = a.bounds();
    let (bl, bh) = b.bounds();
    if bl <= 0.0 {
        return None;
    }
    let q = [al / bl, al / bh, ah / bl, ah / bh];
    if q.iter().any(|x| !x.is_finite()) {
        return None;
    }
    I::new(
        q.iter().copied().fold(f64::INFINITY, f64::min).next_down(),
        q.iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max)
            .next_up(),
    )
}

/// Positive B-spline support on a nonzero closed native interval. At its
/// right endpoint use the left limit; the validated knot multiplicities
/// ensure continuity, so interior knots and both outer endpoints are covered.
fn spans(knots: &[f64], n: usize, p: usize, [lo, hi]: [f64; 2]) -> Option<(usize, usize)> {
    // The knot vector is validated and nondecreasing. The asymmetric searches
    // retain the original right/left-limit convention even at repeated knots.
    let first = knots.partition_point(|&k| k <= lo).checked_sub(1)?;
    let last = knots.partition_point(|&k| k < hi).checked_sub(1)?;
    (p <= first
        && first <= last
        && last < n
        && knots[first] <= lo
        && lo < knots[first + 1]
        && knots[last] < hi
        && hi <= knots[last + 1])
        .then_some((first, last))
}

/// Homogeneous interval de Boor on a single nonempty knot span. No
/// conversion to a rounded control polygon. Convexity permits clipping each
/// interpolation to the hull of its two input enclosures.
fn de_boor(mut d: Vec<H>, knots: &[f64], p: usize, span: usize, t: I) -> Option<H> {
    let unit = I::new(0.0, 1.0)?;
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = span - p + j;
            let den = point(knots[i + p + 1 - r])?.checked_sub(point(knots[i])?)?;
            let alpha = clip(divide(t.checked_sub(point(knots[i])?)?, den)?, unit)?;
            let left = d[j - 1];
            let right = d[j];
            for k in 0..4 {
                let delta = right[k].checked_sub(left[k])?;
                let lerp = left[k].checked_add(alpha.checked_mul(delta)?)?;
                d[j][k] = clip(lerp, hull(left[k], right[k])?)?;
            }
        }
    }
    Some(d[p])
}

fn control_hull(s: &NurbsSurface, us: (usize, usize), vs: (usize, usize)) -> Option<[I; 3]> {
    let first = s.points[us.0 * s.nv + vs.0];
    let mut bounds = [point(first[0])?, point(first[1])?, point(first[2])?];
    for i in us.0..=us.1 {
        for j in vs.0..=vs.1 {
            for (k, x) in s.points[i * s.nv + j].iter().enumerate() {
                bounds[k] = hull(bounds[k], point(*x)?)?;
            }
        }
    }
    Some(bounds)
}

fn refine(s: &NurbsSurface, u: [f64; 2], v: [f64; 2], su: usize, sv: usize) -> Option<[I; 3]> {
    let (u, v) = (I::new(u[0], u[1])?, I::new(v[0], v[1])?);
    let mut rows = Vec::with_capacity(s.pu + 1);
    for i in su - s.pu..=su {
        let mut row = Vec::with_capacity(s.pv + 1);
        for j in sv - s.pv..=sv {
            let k = i * s.nv + j;
            let w = point(s.weights[k])?;
            let c = s.points[k];
            let (x, y, z) = (point(c[0])?, point(c[1])?, point(c[2])?);
            row.push([x.checked_mul(w)?, y.checked_mul(w)?, z.checked_mul(w)?, w]);
        }
        rows.push(de_boor(row, &s.kv, s.pv, sv, v)?);
    }
    let h = de_boor(rows, &s.ku, s.pu, su, u)?;
    Some([
        divide(h[0], h[3])?,
        divide(h[1], h[3])?,
        divide(h[2], h[3])?,
    ])
}

/// Exact-real enclosure for the represented surface on a closed box.
/// If interval evaluation fails or spans several knots, retain the
/// conservative positive-weight control-point hull instead.
fn surface_bounds(s: &NurbsSurface, u: [f64; 2], v: [f64; 2]) -> Option<[I; 3]> {
    let Some((u0, u1)) = spans(&s.ku, s.nu, s.pu, u) else {
        return control_hull(s, (0, s.nu - 1), (0, s.nv - 1));
    };
    let Some((v0, v1)) = spans(&s.kv, s.nv, s.pv, v) else {
        return control_hull(s, (0, s.nu - 1), (0, s.nv - 1));
    };
    let coarse = control_hull(s, (u0 - s.pu, u1), (v0 - s.pv, v1))?;
    if u0 == u1
        && v0 == v1
        && let Some(tight) = refine(s, u, v, u0, v0)
    {
        return Some(std::array::from_fn(|i| {
            clip(coarse[i], tight[i]).unwrap_or(coarse[i])
        }));
    }
    Some(coarse)
}

fn strictly_separated(a: [I; 3], b: [I; 3]) -> bool {
    a.iter().zip(b).any(|(x, y)| {
        let (xl, xh) = x.bounds();
        let (yl, yh) = y.bounds();
        xh < yl || yh < xl
    })
}

/// Evaluate both native charts independently; keep the residual and the
/// Jacobian of their difference. Numerical samples are never root proofs.
fn sample_at(
    a: &NurbsSurface,
    b: &NurbsSurface,
    [u, v, s, t]: [f64; 4],
) -> Option<(NumericalSample, [Point3; 4])> {
    let (Ok(pa), Ok(pb)) = (a.evaluate_native(u, v), b.evaluate_native(s, t)) else {
        return None;
    };
    let delta = super::sub(pa.point, pb.point);
    let residual = delta[0].hypot(delta[1]).hypot(delta[2]);
    if !residual.is_finite() {
        return None;
    }
    Some((
        NumericalSample {
            uv_a: [u, v],
            uv_b: [s, t],
            point_a: pa.point,
            point_b: pb.point,
            residual,
        },
        [
            pa.du,
            pa.dv,
            super::mul(pb.du, -1.0),
            super::mul(pb.dv, -1.0),
        ],
    ))
}

fn record_sample(
    a: &NurbsSurface,
    b: &NurbsSurface,
    cell: ParameterBox,
    report: &mut SearchReport,
) {
    if let Some((sample, _)) = sample_at(a, b, cell.midpoint())
        && report
            .best_sample
            .is_none_or(|p| sample.residual < p.residual)
    {
        report.best_sample = Some(sample);
    }
}

fn parameters(sample: NumericalSample) -> [f64; 4] {
    [
        sample.uv_a[0],
        sample.uv_a[1],
        sample.uv_b[0],
        sample.uv_b[1],
    ]
}

fn max_abs(v: Point3) -> f64 {
    v.into_iter().map(f64::abs).fold(0.0, f64::max)
}

/// Project a Newton or coordinate step into the closed native domain,
/// backtracking until independent evaluation actually improves the residual.
/// No trial changes the certified interval cover.
fn try_step(
    a: &NurbsSurface,
    b: &NurbsSurface,
    domain: ParameterBox,
    base: NumericalSample,
    step: [f64; 4],
    stop: &dyn Fn() -> bool,
) -> Option<(NumericalSample, [Point3; 4])> {
    let x = parameters(base);
    let mut fraction = 1.0;
    for _ in 0..8 {
        if stop() {
            return None;
        }
        let candidate = std::array::from_fn(|i| {
            let [lo, hi] = domain.axes[i];
            (x[i] + step[i] * fraction).clamp(lo, hi)
        });
        if candidate != x
            && candidate.iter().all(|v| v.is_finite())
            && let Some((sample, jac)) = sample_at(a, b, candidate)
            && sample.residual < base.residual
        {
            return Some((sample, jac));
        }
        fraction *= 0.5;
    }
    None
}

/// Refine a single best seed, not every box: at most 24 iterations, each
/// trying one 3-column Newton step and, if needed, four coordinate steps
/// with at most eight backtracking evaluations each. Column and residual
/// scaling avoid squaring world-coordinate magnitudes. Holding one chart
/// coordinate fixed removes the underdetermined fourth Newton unknown.
/// Near tangency, rank deficiency, or a constrained boundary, individual
/// least-squares steps may still improve the sample. Failure is benign.
fn refine_sample(
    a: &NurbsSurface,
    b: &NurbsSurface,
    domain: ParameterBox,
    seed: NumericalSample,
    stop: &dyn Fn() -> bool,
) -> NumericalSample {
    if stop() || seed.residual == 0.0 {
        return seed;
    }
    let Some((mut current, mut jac)) = sample_at(a, b, parameters(seed)) else {
        return seed;
    };
    if current.residual > seed.residual {
        return seed;
    }
    for _ in 0..24 {
        if stop() || current.residual == 0.0 {
            break;
        }
        let delta = super::sub(current.point_b, current.point_a);
        let residual_scale = max_abs(delta);
        if residual_scale == 0.0 || !residual_scale.is_finite() {
            break;
        }
        let rhs = delta.map(|v| v / residual_scale);
        let scales = jac.map(max_abs);
        let dirs: [Point3; 4] = std::array::from_fn(|i| {
            if scales[i] > 0.0 {
                jac[i].map(|v| v / scales[i])
            } else {
                [0.0; 3]
            }
        });
        let scaled_step = |coefficient: f64, axis: usize| {
            if coefficient == 0.0 {
                0.0
            } else {
                coefficient * (residual_scale / scales[axis])
            }
        };

        // Choose the most independent three normalized columns. Cramer's
        // rule here is for a tiny, bounded, well-conditioned 3x3 system;
        // reject the small determinant rather than amplify a singular solve.
        let mut basis: Option<([usize; 3], f64)> = None;
        for indices in [[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]] {
            let [i, j, k] = indices;
            let det = super::dot(dirs[i], super::cross(dirs[j], dirs[k]));
            if basis.is_none_or(|(_, best)| det.abs() > best.abs()) {
                basis = Some((indices, det));
            }
        }
        let mut next = None;
        if let Some(([i, j, k], det)) = basis
            && det.abs() > 1e-10
        {
            let mut step = [0.0; 4];
            step[i] = scaled_step(super::dot(rhs, super::cross(dirs[j], dirs[k])) / det, i);
            step[j] = scaled_step(super::dot(dirs[i], super::cross(rhs, dirs[k])) / det, j);
            step[k] = scaled_step(super::dot(dirs[i], super::cross(dirs[j], rhs)) / det, k);
            next = try_step(a, b, domain, current, step, stop);
        }
        if next.is_none() {
            for (i, dir) in dirs.into_iter().enumerate() {
                if scales[i] == 0.0 || stop() {
                    continue;
                }
                let mut step = [0.0; 4];
                step[i] = scaled_step(super::dot(rhs, dir) / super::dot(dir, dir), i);
                if let Some(candidate) = try_step(a, b, domain, current, step, stop)
                    && next.is_none_or(|(best, _)| candidate.0.residual < best.residual)
                {
                    next = Some(candidate);
                }
            }
        }
        let Some((sample, derivatives)) = next else {
            break;
        };
        current = sample;
        jac = derivatives;
    }
    current
}

/// Split by largest relative extent; prefer an interior knot on that axis.
/// Children share the *same* represented split value, leaving no gap.
fn split(
    cell: ParameterBox,
    domain: ParameterBox,
    knots: [&[f64]; 4],
) -> Option<(ParameterBox, ParameterBox)> {
    let mut best = None;
    for (i, k) in knots.iter().enumerate() {
        let [lo, hi] = cell.axes[i];
        let mid = lo + (hi - lo) * 0.5;
        let at = k
            .iter()
            .copied()
            .filter(|&x| lo < x && x < hi)
            .min_by(|x, y| (x - mid).abs().total_cmp(&(y - mid).abs()))
            .unwrap_or(mid);
        if lo < at && at < hi {
            let width = (hi - lo) / (domain.axes[i][1] - domain.axes[i][0]);
            if best.is_none_or(|(_, _, w)| width > w) {
                best = Some((i, at, width));
            }
        }
    }
    let (i, at, _) = best?;
    let (mut left, mut right) = (cell, cell);
    left.axes[i][1] = at;
    right.axes[i][0] = at;
    Some((left, right))
}

/// Bounded, deterministic exclusion search. No mesh, seeds, or Newton
/// convergence are used to reject a region. The report does not classify
/// candidate topology or certify that any remaining box contains a root.
pub fn search(
    a: &NurbsSurface,
    b: &NurbsSurface,
    options: SearchOptions,
    stop: &dyn Fn() -> bool,
) -> Result<SearchReport, String> {
    let mut bound_evaluations = 0;
    search_impl::<true>(a, b, options, stop, &mut bound_evaluations)
}

// Cached enclosures belong to exactly the same native parameter rectangle.
// Distinguish a missing cache entry from an already attempted, failed bound.
type CachedBounds = Option<Option<[I; 3]>>;

fn search_impl<const REUSE_BOUNDS: bool>(
    a: &NurbsSurface,
    b: &NurbsSurface,
    options: SearchOptions,
    stop: &dyn Fn() -> bool,
    bound_evaluations: &mut usize,
) -> Result<SearchReport, String> {
    if !(1..=100_000).contains(&options.max_boxes)
        || options.max_depth > 128
        || !(options.parameter_fraction > 0.0 && options.parameter_fraction <= 1.0)
    {
        return Err("Invalid certified intersection search limits".into());
    }
    let [au, av] = a.native_domain();
    let [bu, bv] = b.native_domain();
    let domain = ParameterBox {
        axes: [au, av, bu, bv],
    };
    let knots: [&[f64]; 4] = [&a.ku, &a.kv, &b.ku, &b.kv];
    let mut report = SearchReport {
        domain,
        visited: 0,
        excluded: 0,
        subdivided: 0,
        unresolved: Vec::new(),
        best_sample: None,
    };
    let mut pending: Vec<(ParameterBox, usize, CachedBounds, CachedBounds)> =
        vec![(domain, 0, None, None)];
    while !pending.is_empty() {
        let interruption = if stop() {
            Some(UnresolvedReason::Cancelled)
        } else if report.visited >= options.max_boxes {
            Some(UnresolvedReason::WorkLimit)
        } else {
            None
        };
        if let Some(reason) = interruption {
            report.unresolved.extend(
                pending
                    .drain(..)
                    .map(|(parameters, _, _, _)| UnresolvedBox { parameters, reason }),
            );
            break;
        }
        let Some((cell, depth, cached_a, cached_b)) = pending.pop() else {
            break;
        };
        report.visited += 1;
        let [u, v, s, t] = cell.axes;
        let ba = cached_a.unwrap_or_else(|| {
            *bound_evaluations += 1;
            surface_bounds(a, u, v)
        });
        let bb = cached_b.unwrap_or_else(|| {
            *bound_evaluations += 1;
            surface_bounds(b, s, t)
        });
        if let (Some(ba), Some(bb)) = (ba, bb)
            && strictly_separated(ba, bb)
        {
            report.excluded += 1;
            continue;
        }
        if depth == 0 {
            record_sample(a, b, cell, &mut report);
        }
        let small = cell
            .axes
            .iter()
            .zip(domain.axes)
            .all(|([lo, hi], [a, b])| (hi - lo) / (b - a) <= options.parameter_fraction);
        let reason = if small {
            UnresolvedReason::ParameterResolution
        } else if depth >= options.max_depth {
            UnresolvedReason::DepthLimit
        } else if let Some((left, right)) = split(cell, domain, knots) {
            report.subdivided += 1;
            // Split changes exactly one of the four axes. Its other surface
            // has an identical rectangle in both children, so its enclosure
            // (including failure) is reusable without changing any proof.
            let (ca, cb) = if !REUSE_BOUNDS {
                (None, None)
            } else if left.axes[..2] == cell.axes[..2] {
                (Some(ba), None)
            } else {
                (None, Some(bb))
            };
            pending.push((right, depth + 1, ca, cb));
            pending.push((left, depth + 1, ca, cb));
            continue;
        } else {
            UnresolvedReason::FloatingPointResolution
        };
        record_sample(a, b, cell, &mut report);
        report.unresolved.push(UnresolvedBox {
            parameters: cell,
            reason,
        });
    }
    // Refinement is deliberately separate from exclusion. The box budget
    // still bounds the certified search, and cancellation never loses a
    // pending box. Only the diagnostic sample may change.
    if !report
        .unresolved
        .iter()
        .any(|b| b.reason == UnresolvedReason::Cancelled)
        && let Some(seed) = report.best_sample
    {
        report.best_sample = Some(refine_sample(a, b, domain, seed, stop));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane(z: f64) -> NurbsSurface {
        NurbsSurface::bilinear([0., 0., z], [0., 1., z], [1., 0., z], [1., 1., z]).unwrap()
    }

    // Exactly represented dyadic coefficients: z=(u-.5)^2+(v-.5)^2-r^2.
    fn bowl(r: f64) -> NurbsSurface {
        let c = [0.25, -0.25, 0.25];
        let mut p = Vec::new();
        for (i, x) in c.iter().enumerate() {
            for (j, y) in c.iter().enumerate() {
                p.push([i as f64 * 0.5, j as f64 * 0.5, x + y - r * r]);
            }
        }
        let k = vec![0., 0., 0., 1., 1., 1.];
        NurbsSurface::new(3, 3, 2, 2, k.clone(), k, p, vec![1.; 9]).unwrap()
    }

    fn run(a: &NurbsSurface, b: &NurbsSurface) -> SearchReport {
        search(
            a,
            b,
            SearchOptions {
                max_boxes: 12_000,
                parameter_fraction: 1.0 / 32.0,
                ..SearchOptions::default()
            },
            &|| false,
        )
        .unwrap()
    }

    fn assert_covered(report: &SearchReport, root: [f64; 4]) {
        assert!(report.unresolved.iter().any(|b| {
            b.parameters
                .axes
                .iter()
                .zip(root)
                .all(|([lo, hi], x)| *lo <= x && x <= *hi)
        }));
    }

    #[test]
    fn binary_span_search_matches_linear_search_at_repeated_knots() {
        let knots = [2., 2., 2., 3., 3., 5., 5., 5.];
        let samples = [1., 2., 2.5, 3., 4., 5., 6.];
        for lo in samples {
            for hi in samples {
                let first = (2..5).find(|&i| knots[i] <= lo && lo < knots[i + 1]);
                let last = (2..5).rev().find(|&i| knots[i] < hi && hi <= knots[i + 1]);
                let expected = first.zip(last).filter(|(a, b)| a <= b);
                assert_eq!(spans(&knots, 5, 2, [lo, hi]), expected);
            }
        }
    }

    #[test]
    fn reuse_preserves_search_cover_and_reduces_bound_evaluations() {
        let options = SearchOptions {
            max_boxes: 1_024,
            parameter_fraction: 1.0 / 16.0,
            ..Default::default()
        };
        for (a, b) in [
            (plane(0.), plane(1e-12)),
            (bowl(0.), plane(0.)),
            (bowl(0.125), plane(0.)),
            (plane(0.), plane(0.)),
        ] {
            let mut baseline_calls = 0;
            let mut cached_calls = 0;
            let baseline =
                search_impl::<false>(&a, &b, options, &|| false, &mut baseline_calls).unwrap();
            let cached =
                search_impl::<true>(&a, &b, options, &|| false, &mut cached_calls).unwrap();
            assert_eq!(cached.domain, baseline.domain);
            assert_eq!(cached.visited, baseline.visited);
            assert_eq!(cached.excluded, baseline.excluded);
            assert_eq!(cached.subdivided, baseline.subdivided);
            assert_eq!(cached.unresolved, baseline.unresolved);
            assert_eq!(cached.best_sample, baseline.best_sample);
            assert_eq!(baseline_calls, 2 * baseline.visited);
            assert_eq!(cached_calls, cached.visited + 1);
            if cached.visited > 1 {
                assert!(cached_calls < baseline_calls);
            }
        }
    }

    #[test]
    fn near_parallel_disjoint_is_proved() {
        let r = run(&plane(0.), &plane(1e-12));
        assert!(r.proven_disjoint());
        assert_eq!(r.excluded, 1);
    }

    #[test]
    fn tangency_is_not_a_false_negative() {
        let r = run(&bowl(0.), &plane(0.));
        assert_covered(&r, [0.5; 4]);
        assert!(!r.proven_disjoint());
        assert!(r.best_sample.unwrap().residual <= 1e-12);
    }

    #[test]
    fn tiny_closed_loop_has_all_four_known_roots_covered() {
        let d = 1.0 / 1024.0;
        let r = run(&bowl(d), &plane(0.));
        for (u, v) in [
            (0.5 + d, 0.5),
            (0.5 - d, 0.5),
            (0.5, 0.5 + d),
            (0.5, 0.5 - d),
        ] {
            assert_covered(&r, [u, v, u, v]);
        }
    }

    #[test]
    fn branch_and_boundary_roots_are_retained() {
        let saddle = NurbsSurface::bilinear(
            [0., 0., 0.25],
            [0., 1., -0.25],
            [1., 0., -0.25],
            [1., 1., 0.25],
        )
        .unwrap();
        let r = run(&saddle, &plane(0.));
        for (u, v) in [(0.5, 0.5), (0., 0.5), (1., 0.5), (0.5, 0.), (0.5, 1.)] {
            assert_covered(&r, [u, v, u, v]);
        }
    }

    #[test]
    fn overlap_preserves_frontier_when_budget_expires() {
        let a = plane(0.);
        let r = search(
            &a,
            &a,
            SearchOptions {
                max_boxes: 1,
                ..Default::default()
            },
            &|| false,
        )
        .unwrap();
        assert_eq!(r.visited, 1);
        assert_eq!(r.subdivided, 1);
        assert_eq!(r.unresolved.len(), 2);
        assert!(
            r.unresolved
                .iter()
                .all(|b| b.reason == UnresolvedReason::WorkLimit)
        );
        assert_covered(&r, [0.125, 0.875, 0.125, 0.875]);
        assert_covered(&r, [0.875, 0.125, 0.875, 0.125]);
    }

    #[test]
    fn cancel_before_search_preserves_entire_domain() {
        let a = plane(0.);
        let r = search(&a, &a, Default::default(), &|| true).unwrap();
        assert_eq!(r.visited, 0);
        assert_eq!(
            r.unresolved,
            vec![UnresolvedBox {
                parameters: r.domain,
                reason: UnresolvedReason::Cancelled,
            }]
        );
        assert!(!r.proven_disjoint());
    }

    #[test]
    fn repeated_knots_and_positive_weights_enclose_sampled_points() {
        // Degree 2 with a double inner knot, non-unit native domains and
        // varying rational weights. Include the knot from both sides.
        let mut p = Vec::new();
        for i in 0..5 {
            for j in 0..2 {
                p.push([i as f64, j as f64, ((i + j) % 2) as f64]);
            }
        }
        let s = NurbsSurface::new(
            5,
            2,
            2,
            1,
            vec![2., 2., 2., 3., 3., 5., 5., 5.],
            vec![-2., -2., 2., 2.],
            p,
            vec![1., 2., 0.5, 4., 2., 1., 8., 0.25, 1., 3.],
        )
        .unwrap();
        for u in [[2.75, 3.], [3., 3.25], [2.75, 3.25]] {
            let v = [-0.125, 0.25];
            let bounds = surface_bounds(&s, u, v).unwrap();
            for i in 0..=4 {
                for j in 0..=4 {
                    let p = s
                        .evaluate_native(
                            u[0] + (u[1] - u[0]) * i as f64 / 4.,
                            v[0] + (v[1] - v[0]) * j as f64 / 4.,
                        )
                        .unwrap()
                        .point;
                    for (b, x) in bounds.iter().zip(p) {
                        let (lo, hi) = b.bounds();
                        // Existing evaluator is floating-point, not an oracle.
                        assert!(lo - 1e-12 <= x && x <= hi + 1e-12);
                    }
                }
            }
        }
    }

    #[test]
    fn interval_refinement_is_tighter_than_full_control_hull() {
        let bounds = surface_bounds(&plane(0.), [0.25, 0.375], [0.25, 0.375]).unwrap();
        let (lo, hi) = bounds[0].bounds();
        assert!(lo > 0.0 && hi < 1.0);
        assert!(lo <= 0.25 && hi >= 0.375);
    }

    // Force the search to stop with its original root midpoint as the
    // only seed. Refinement must improve the diagnostic without discarding
    // either pending half of the exact search cover.
    fn one_box(a: &NurbsSurface, b: &NurbsSurface) -> SearchReport {
        search(
            a,
            b,
            SearchOptions {
                max_boxes: 1,
                ..Default::default()
            },
            &|| false,
        )
        .unwrap()
    }

    fn crossing(scale: f64, x: f64, y: f64, t: f64) -> (NurbsSurface, NurbsSurface) {
        let a = NurbsSurface::bilinear(
            [0., 0., 0.],
            [0., scale, 0.],
            [scale, 0., 0.],
            [scale, scale, 0.],
        )
        .unwrap();
        let p = |u: f64, v: f64| {
            [
                scale * (x + (u - 0.5) * 0.1),
                scale * (y + (u - 0.5) * 0.1),
                scale * (v - t),
            ]
        };
        let b = NurbsSurface::bilinear(p(0., 0.), p(0., 1.), p(1., 0.), p(1., 1.)).unwrap();
        (a, b)
    }

    #[test]
    fn numerical_refinement_resolves_random_scaled_crossings_without_changing_cover() {
        let mut state = 123_456_789_u32;
        let mut random = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(state) / 4_294_967_296.0
        };
        for _ in 0..512 {
            let scale = 10.0_f64.powf(16.0 * random() - 8.0);
            let (x, y, t) = (
                0.25 + 0.5 * random(),
                0.25 + 0.5 * random(),
                0.1 + 0.8 * random(),
            );
            let (a, b) = crossing(scale, x, y, t);
            let report = one_box(&a, &b);
            assert_eq!(report.visited, 1);
            assert_eq!(report.unresolved.len(), 2);
            assert_covered(&report, [x, y, 0.5, t]);
            let sample = report.best_sample.unwrap();
            let baseline = sample_at(&a, &b, [0.5; 4]).unwrap().0.residual;
            assert!(sample.residual <= baseline);
            assert!(sample.residual <= scale * 1e-11, "{sample:?}");
            assert!((sample.uv_b[1] - t).abs() <= 1e-10);
            assert!(sample.point_b[2].abs() <= scale * 1e-11);
        }
    }

    #[test]
    fn numerical_refinement_handles_off_center_quadratic_tangency() {
        let (u0, v0) = (0.375_f64, 0.625_f64);
        let coeff = |x: f64| [x * x, x * x - x, (1.0 - x) * (1.0 - x)];
        let mut points = Vec::new();
        for (i, x) in coeff(u0).into_iter().enumerate() {
            for (j, y) in coeff(v0).into_iter().enumerate() {
                points.push([i as f64 * 0.5, j as f64 * 0.5, x + y]);
            }
        }
        let k = vec![0., 0., 0., 1., 1., 1.];
        let a = NurbsSurface::new(3, 3, 2, 2, k.clone(), k, points, vec![1.; 9]).unwrap();
        let b = plane(0.);
        let report = one_box(&a, &b);
        assert_covered(&report, [u0, v0, u0, v0]);
        let sample = report.best_sample.unwrap();
        assert!(sample.residual <= 1e-10, "{sample:?}");
        assert!((sample.uv_a[0] - u0).abs() <= 2e-5);
        assert!((sample.uv_a[1] - v0).abs() <= 2e-5);
    }

    #[test]
    fn numerical_refinement_handles_rank_deficiency_and_native_domains() {
        let a = plane(0.);
        let p = [0.25, 0.75, 0.0];
        let b = NurbsSurface::new(
            2,
            2,
            1,
            1,
            vec![2., 2., 5., 5.],
            vec![-4., -4., -2., -2.],
            vec![p; 4],
            vec![1.; 4],
        )
        .unwrap();
        let report = one_box(&a, &b);
        assert_covered(&report, [p[0], p[1], 3.5, -3.0]);
        let sample = report.best_sample.unwrap();
        assert_eq!(sample.point_b, p);
        assert!(sample.residual <= 1e-12);
        assert!((2.0..=5.0).contains(&sample.uv_b[0]));
        assert!((-4.0..=-2.0).contains(&sample.uv_b[1]));
    }

    #[test]
    fn numerical_refinement_handles_small_patches_at_large_translation() {
        let o = 268_435_456.0;
        let s = 0.0625;
        let p = |x: f64, y: f64, z: f64| [o + s * x, o + s * y, o + s * z];
        let a = NurbsSurface::bilinear(p(0., 0., 0.), p(0., 1., 0.), p(1., 0., 0.), p(1., 1., 0.))
            .unwrap();
        let b = NurbsSurface::bilinear(
            p(0.25, 0., -0.75),
            p(0.25, 0., 0.25),
            p(0.25, 1., -0.75),
            p(0.25, 1., 0.25),
        )
        .unwrap();
        let report = one_box(&a, &b);
        assert_covered(&report, [0.25, 0.5, 0.5, 0.75]);
        let sample = report.best_sample.unwrap();
        assert!(sample.residual <= 1e-7, "{sample:?}");
    }

    #[test]
    fn numerical_refinement_does_not_turn_disjoint_or_cancelled_into_a_root() {
        let a = plane(0.);
        let b = plane(0.001);
        let report = one_box(&a, &b);
        assert!(report.proven_disjoint());
        assert!(report.best_sample.is_none());

        let (a, b) = crossing(1., 0.25, 0.75, 0.25);
        let checks = std::cell::Cell::new(0);
        let report = search(&a, &b, Default::default(), &|| {
            let count = checks.get();
            checks.set(count + 1);
            count >= 1
        })
        .unwrap();
        assert_eq!(report.visited, 1);
        assert_eq!(report.unresolved.len(), 2);
        assert!(
            report
                .unresolved
                .iter()
                .all(|b| b.reason == UnresolvedReason::Cancelled)
        );
        assert_eq!(report.best_sample.unwrap().uv_a, [0.5; 2]);
    }

    #[test]
    #[ignore = "manual timing; no wall-clock assertions"]
    fn numerical_refinement_benchmark() {
        use std::time::Instant;
        let cases: Vec<_> = (0..4096)
            .map(|i| {
                let t = f64::from(i % 997) / 997.0;
                crossing(1., 0.25 + t * 0.5, 0.75 - t * 0.5, 0.1 + t * 0.8)
            })
            .collect();
        let now = Instant::now();
        let seeds: Vec<_> = cases
            .iter()
            .map(|(a, b)| sample_at(a, b, [0.5; 4]).unwrap().0)
            .collect();
        let midpoint_time = now.elapsed();
        let now = Instant::now();
        let mut max_residual = 0.0_f64;
        let mut success = 0;
        for ((a, b), seed) in cases.iter().zip(seeds) {
            let report = refine_sample(
                a,
                b,
                ParameterBox {
                    axes: [[0., 1.]; 4],
                },
                seed,
                &|| false,
            );
            max_residual = max_residual.max(report.residual);
            success += usize::from(report.residual <= 1e-11);
        }
        println!(
            "cases={}, midpoint={midpoint_time:?}, refinement={:?}, success={success}, max_residual={max_residual:e}",
            cases.len(),
            now.elapsed()
        );
        assert_eq!(success, cases.len());
    }

    #[test]
    #[ignore = "manual timing; no wall-clock assertions"]
    fn stress_benchmark() {
        use std::time::Instant;
        for (name, a, b) in [
            ("near_parallel", plane(0.), plane(1e-12)),
            ("tangent", bowl(0.), plane(0.)),
            ("tiny_loop", bowl(1. / 1024.), plane(0.)),
            ("coincident", plane(0.), plane(0.)),
        ] {
            let options = SearchOptions {
                max_boxes: 12_000,
                parameter_fraction: 1.0 / 32.0,
                ..Default::default()
            };
            let mut baseline_calls = 0;
            let now = Instant::now();
            let baseline =
                search_impl::<false>(&a, &b, options, &|| false, &mut baseline_calls).unwrap();
            let baseline_time = now.elapsed();
            let mut cached_calls = 0;
            let now = Instant::now();
            let r = search_impl::<true>(&a, &b, options, &|| false, &mut cached_calls).unwrap();
            let cached_time = now.elapsed();
            assert_eq!(r.unresolved, baseline.unresolved);
            assert_eq!(r.best_sample, baseline.best_sample);
            println!(
                "{name}: baseline={baseline_time:?}, cached={cached_time:?}, bounds={baseline_calls}->{cached_calls}, visited={}, excluded={}, subdivided={}, unresolved={}, residual={:?}, disjoint={}",
                r.visited,
                r.excluded,
                r.subdivided,
                r.unresolved.len(),
                r.best_sample.map(|s| s.residual),
                r.proven_disjoint()
            );
        }
    }
}
