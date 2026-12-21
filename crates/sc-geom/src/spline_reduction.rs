//! Tolerance-checked knot removal and single-span degree reduction for positive-weight NURBS.
//!
//! Invert the ordinary Boehm insertion equations from both ends, choosing the
//! larger coefficient for each inverse step. For degree reduction, invert the
//! Bézier degree-elevation equations instead. Express the candidate in the
//! original spline space with outward-rounded intervals before accepting it. No
//! sampling assumption or external geometry implementation is needed.
//!
//! The bound is for the mathematical positions of the represented splines,
//! at identical parameters, not floating-point errors in downstream evaluators
//! or bounds on derivatives. This deliberately supports clamped spaces only.

use crate::bspline::{Dir, HPoint, MAX_SPLINE_DEGREE, NurbsSurface, SplineError, SplineResult, check_knots, find_span, invalid};

mod adaptive;
pub use adaptive::reduce_curve_knots;

/// A reduced spline and an upper bound in model units on its position change.
#[derive(Clone, Debug, PartialEq)]
pub struct SplineReduction<T> {
    pub value: T,
    pub position_error_bound: f64,
}

/// Remove one occurrence of an interior knot from a positive-weight curve.
/// Returns None if no such knot exists or a finite candidate within tolerance
/// cannot be established. The original curve is never modified.
pub fn remove_curve_knot(
    degree: usize,
    knots: &[f64],
    ctrl: &[HPoint],
    knot: f64,
    tolerance: f64,
) -> SplineResult<Option<SplineReduction<(Vec<f64>, Vec<HPoint>)>>> {
    check_tolerance(tolerance)?;
    validate_space(degree, knots, ctrl.len())?;
    validate_points(ctrl)?;
    let Some(plan) = Plan::for_knot(degree, knots, ctrl.len(), knot)? else {
        return Ok(None);
    };
    let mut bounds = Bounds::new();
    let Some(reduced) = plan.apply(ctrl, &mut bounds) else {
        return Ok(None);
    };
    let Some(error) = bounds.finish() else {
        return Ok(None);
    };
    Ok((error <= tolerance).then_some(SplineReduction { value: (plan.knots, reduced), position_error_bound: error }))
}

/// Reduce a single clamped Bézier span by one degree, provided its
/// position change is bounded by tolerance. Multi-span degree reduction
/// requires continuity constraints across spans and is not supported here.
pub fn reduce_bezier_degree(
    degree: usize,
    knots: &[f64],
    ctrl: &[HPoint],
    tolerance: f64,
) -> SplineResult<Option<SplineReduction<(Vec<f64>, Vec<HPoint>)>>> {
    check_tolerance(tolerance)?;
    validate_space(degree, knots, ctrl.len())?;
    validate_points(ctrl)?;
    let Some(plan) = Plan::degree_reduction(degree, knots, ctrl.len())? else {
        return Ok(None);
    };
    let mut bounds = Bounds::new();
    let Some(reduced) = plan.apply(ctrl, &mut bounds) else {
        return Ok(None);
    };
    let Some(error) = bounds.finish() else {
        return Ok(None);
    };
    Ok((error <= tolerance).then_some(SplineReduction { value: (plan.knots, reduced), position_error_bound: error }))
}

impl NurbsSurface {
    /// Remove one interior knot along a tensor direction, or leave the entire
    /// surface unchanged. The error bound is computed over the full control
    /// net, not independently per row (row weights affect the other direction).
    pub fn remove_knot_checked(&self, dir: Dir, knot: f64, tolerance: f64) -> SplineResult<Option<SplineReduction<Self>>> {
        check_tolerance(tolerance)?;
        let degree = self.degree();
        let [nu, nv] = self.count();
        validate_space(degree[0], &self.knots()[0], nu)?;
        validate_space(degree[1], &self.knots()[1], nv)?;
        validate_points(self.homogeneous())?;
        let d = dir.pick(0, 1);
        let len = dir.pick(nu, nv);
        let Some(plan) = Plan::for_knot(degree[d], &self.knots()[d], len, knot)? else {
            return Ok(None);
        };
        self.apply_reduction(dir, plan, degree, tolerance)
    }

    /// Reduce one degree in a single-span tensor direction. The transverse
    /// direction may have multiple spans. All rows must pass one global
    /// geometric error bound; no partial reduction is returned.
    pub fn reduce_bezier_degree_checked(&self, dir: Dir, tolerance: f64) -> SplineResult<Option<SplineReduction<Self>>> {
        check_tolerance(tolerance)?;
        let mut degree = self.degree();
        let [nu, nv] = self.count();
        validate_space(degree[0], &self.knots()[0], nu)?;
        validate_space(degree[1], &self.knots()[1], nv)?;
        validate_points(self.homogeneous())?;
        let d = dir.pick(0, 1);
        let len = dir.pick(nu, nv);
        let Some(plan) = Plan::degree_reduction(degree[d], &self.knots()[d], len)? else {
            return Ok(None);
        };
        degree[d] -= 1;
        self.apply_reduction(dir, plan, degree, tolerance)
    }

    fn apply_reduction(&self, dir: Dir, plan: Plan, degree: [usize; 2], tolerance: f64) -> SplineResult<Option<SplineReduction<Self>>> {
        let d = dir.pick(0, 1);
        let [nu, nv] = self.count();
        let (lines, len) = dir.pick((nv, nu), (nu, nv));
        let mut bounds = Bounds::new();
        let mut net = vec![HPoint::ZERO; lines * (len - 1)];
        let mut row = Vec::with_capacity(len);
        for line in 0..lines {
            row.clear();
            for i in 0..len {
                row.push(dir.pick(self.point(i, line), self.point(line, i)));
            }
            let Some(reduced) = plan.apply(&row, &mut bounds) else {
                return Ok(None);
            };
            for (i, h) in reduced.into_iter().enumerate() {
                net[dir.pick(line * (len - 1) + i, i * lines + line)] = h;
            }
        }
        let Some(error) = bounds.finish() else {
            return Ok(None);
        };
        if error > tolerance {
            return Ok(None);
        }
        let mut knots = (*self.knots()).clone();
        knots[d] = plan.knots;
        let value = Self::from_homogeneous(degree, knots, net)?;
        Ok(Some(SplineReduction { value, position_error_bound: error }))
    }
}

fn check_tolerance(tolerance: f64) -> SplineResult<()> {
    if !tolerance.is_finite() || tolerance < 0.0 {
        return invalid("spline-reduction tolerance must be finite and nonnegative");
    }
    Ok(())
}

fn validate_space(p: usize, knots: &[f64], n: usize) -> SplineResult<()> {
    if !(1..=MAX_SPLINE_DEGREE).contains(&p) {
        return Err(SplineError::Unsupported("spline-reduction degree".into()));
    }
    check_knots(knots)?;
    if n <= p || n.checked_add(p + 1) != Some(knots.len()) {
        return invalid("knot-removal control and knot counts");
    }
    let (lo, hi) = (knots[p], knots[n]);
    if lo >= hi {
        return invalid("empty knot-removal domain");
    }
    if knots[..=p].iter().any(|&x| x != lo) || knots[n..].iter().any(|&x| x != hi) {
        return Err(SplineError::Unsupported("knot removal currently requires clamped (non-periodic) spaces".into()));
    }
    if knots[p + 1] == lo || knots[n - 1] == hi {
        return invalid("excessive endpoint knot multiplicity");
    }
    let mut run = 1;
    for pair in knots.windows(2) {
        run = if pair[0] == pair[1] { run + 1 } else { 1 };
        if run > p + 1 {
            return invalid("excessive knot multiplicity");
        }
    }
    Ok(())
}

fn validate_points(ctrl: &[HPoint]) -> SplineResult<()> {
    if ctrl.iter().any(|h| !h.is_finite() || h.w <= 0.0) {
        return invalid("knot removal requires finite controls with positive weights");
    }
    Ok(())
}

// Every successful operation encloses its real result, assuming ordinary
// IEEE-754 binary64 round-to-nearest arithmetic. An unbounded intermediate
// makes the removal inconclusive. Exact zero/one identities avoid introducing
// artificial intervals for unchanged controls or zero coefficients.
#[derive(Clone, Copy)]
struct Interval {
    lo: f64,
    hi: f64,
}

impl Interval {
    fn point(x: f64) -> Self {
        Self { lo: x, hi: x }
    }

    fn is(self, x: f64) -> bool {
        self.lo == x && self.hi == x
    }

    fn outward(lo: f64, hi: f64) -> Option<Self> {
        let lo = lo.next_down();
        let hi = hi.next_up();
        (lo.is_finite() && hi.is_finite()).then_some(Self { lo, hi })
    }

    fn add(self, b: Self) -> Option<Self> {
        if self.is(0.0) {
            return Some(b);
        }
        if b.is(0.0) {
            return Some(self);
        }
        Self::outward(self.lo + b.lo, self.hi + b.hi)
    }

    fn sub(self, b: Self) -> Option<Self> {
        if b.is(0.0) {
            return Some(self);
        }
        if self.is(b.lo) && b.is(b.lo) {
            return Some(Self::point(0.0));
        }
        Self::outward(self.lo - b.hi, self.hi - b.lo)
    }

    fn mul(self, b: Self) -> Option<Self> {
        if self.is(0.0) || b.is(0.0) {
            return Some(Self::point(0.0));
        }
        if self.is(1.0) {
            return Some(b);
        }
        if b.is(1.0) {
            return Some(self);
        }
        let v = [self.lo * b.lo, self.lo * b.hi, self.hi * b.lo, self.hi * b.hi];
        Self::extrema(v)
    }

    fn div(self, b: Self) -> Option<Self> {
        if b.lo <= 0.0 {
            return None;
        }
        if self.is(0.0) || b.is(1.0) {
            return Some(self);
        }
        let v = [self.lo / b.lo, self.lo / b.hi, self.hi / b.lo, self.hi / b.hi];
        Self::extrema(v)
    }

    fn extrema(v: [f64; 4]) -> Option<Self> {
        if v.iter().any(|x| !x.is_finite()) {
            return None;
        }
        Self::outward(v.into_iter().fold(f64::INFINITY, f64::min), v.into_iter().fold(f64::NEG_INFINITY, f64::max))
    }

    fn abs_upper(self) -> f64 {
        self.lo.abs().max(self.hi.abs())
    }

    fn unit(self) -> Self {
        Self { lo: self.lo.max(0.0), hi: self.hi.min(1.0) }
    }
}

fn upper_add(a: f64, b: f64) -> Option<f64> {
    Some(Interval::point(a).add(Interval::point(b))?.hi)
}

fn components(h: HPoint) -> [f64; 4] {
    [h.x, h.y, h.z, h.w]
}

fn inverse(q: HPoint, known: HPoint, a: f64, b: f64) -> HPoint {
    // q = a * unknown + b * known
    // Preserve constant components (in particular polynomial weights) exactly.
    let f = |x: f64, y: f64| if x == y { x } else { (-b).mul_add(y, x) / a };
    HPoint { x: f(q.x, known.x), y: f(q.y, known.y), z: f(q.z, known.z), w: f(q.w, known.w) }
}

#[derive(Clone, Copy)]
struct Coeff {
    a: f64,
    b: f64,
    ai: Interval,
    bi: Interval,
}

impl Coeff {
    // The index is the last occurrence of the knot being removed. Each
    // right-hand denominator knot lies after that slot in the original space.
    fn for_removal(knots: &[f64], degree: usize, index: usize) -> Option<Vec<Self>> {
        (index - degree..index).map(|i| Self::new(knots[i], knots[i + degree + 1], knots[index])).collect()
    }

    fn new(lo: f64, hi: f64, u: f64) -> Option<Self> {
        if lo > u || hi < u || lo >= hi {
            return None;
        }
        if u == lo || u == hi {
            let a = if u == lo { 0.0 } else { 1.0 };
            let b = 1.0 - a;
            return Some(Self { a, b, ai: Interval::point(a), bi: Interval::point(b) });
        }
        let (l, h, x) = (Interval::point(lo), Interval::point(hi), Interval::point(u));
        let den = h.sub(l)?;
        // Compute complementary coefficients independently: 1 - a can
        // erase the smaller coefficient in a densely clustered knot vector.
        let ai = x.sub(l)?.div(den)?.unit();
        let bi = h.sub(x)?.div(den)?.unit();
        let a = (u - lo) / (hi - lo);
        let b = (hi - u) / (hi - lo);
        Some(Self { a, b, ai, bi })
    }

    fn blend(self, left: HPoint, right: HPoint) -> Option<[Interval; 4]> {
        let l = components(left);
        let r = components(right);
        let mut out = [Interval::point(0.0); 4];
        for ((o, l), r) in out.iter_mut().zip(l).zip(r) {
            *o = Interval::point(l).mul(self.bi)?.add(Interval::point(r).mul(self.ai)?)?;
        }
        Some(out)
    }
}

struct Plan {
    knots: Vec<f64>,
    left: usize,
    right: usize,
    coeffs: Vec<Coeff>,
}

impl Plan {
    fn for_knot(p: usize, knots: &[f64], n: usize, u: f64) -> SplineResult<Option<Self>> {
        if !u.is_finite() || u <= knots[p] || u >= knots[n] {
            return invalid("knot removal requires a finite interior parameter");
        }
        let pos = knots.partition_point(|&x| x <= u);
        if knots[pos - 1] != u || n <= p + 1 {
            return Ok(None);
        }
        let mut reduced = knots.to_vec();
        reduced.remove(pos - 1);
        let Some(k) = find_span(&reduced, p, n - 1, u) else {
            return Ok(None);
        };
        let left = k - p;
        let right = k;
        let Some(coeffs) = Coeff::for_removal(knots, p, pos - 1) else {
            return Ok(None);
        };
        Ok(Some(Self { knots: reduced, left, right, coeffs }))
    }

    // Q_i = (i/p) P_{i-1} + (1-i/p) P_i, i=1..p-1.
    // This is exactly the same two-sided inverse problem as a knot
    // insertion, but the original comparison space is the elevated degree.
    fn degree_reduction(p: usize, knots: &[f64], n: usize) -> SplineResult<Option<Self>> {
        if n != p + 1 {
            return Err(SplineError::Unsupported("degree reduction currently requires one Bezier span in the reduced direction".into()));
        }
        if p <= 1 {
            return Ok(None);
        }
        let mut reduced = vec![knots[0]; p];
        reduced.extend(std::iter::repeat_n(knots[n], p));
        let mut coeffs = Vec::with_capacity(p - 1);
        for i in 1..p {
            let Some(c) = Coeff::new(0.0, p as f64, (p - i) as f64) else {
                return Ok(None);
            };
            coeffs.push(c);
        }
        Ok(Some(Self { knots: reduced, left: 0, right: p - 1, coeffs }))
    }

    fn coeff(&self, i: usize) -> Coeff {
        self.coeffs[i - self.left - 1]
    }

    fn apply(&self, q: &[HPoint], bounds: &mut Bounds) -> Option<Vec<HPoint>> {
        let n = q.len() - 1;
        let mut p = vec![HPoint::ZERO; n];
        p[..=self.left].copy_from_slice(&q[..=self.left]);
        p[self.right..].copy_from_slice(&q[self.right + 1..]);

        solve_interior(&self.coeffs, &q[self.left..=self.right + 1], &mut p[self.left..=self.right])?;
        if p.iter().any(|h| !h.is_finite() || h.w <= f64::MIN_POSITIVE) {
            return None;
        }
        for (j, &original) in q.iter().enumerate() {
            let refined = if j <= self.left || j > self.right {
                None // unchanged control, bit for bit
            } else {
                Some(self.coeff(j).blend(p[j - 1], p[j])?)
            };
            bounds.observe(original, refined)?;
        }
        Some(p)
    }
}

// Both endpoints of the shorter row are known. Invert from either end
// using the better-conditioned coefficient. One middle equation remains
// as a residual for the independent reinsertion check.
fn solve_interior(coeffs: &[Coeff], q: &[HPoint], p: &mut [HPoint]) -> Option<()> {
    let mut i = 1;
    while i < coeffs.len() {
        let c = coeffs[i - 1];
        if c.a < c.b {
            break;
        }
        p[i] = inverse(q[i], p[i - 1], c.a, c.b);
        i += 1;
    }
    for j in (i + 1..=coeffs.len()).rev() {
        let c = coeffs[j - 1];
        if c.b < c.a {
            return None;
        }
        p[j - 1] = inverse(q[j], p[j], c.b, c.a);
    }
    Some(())
}

// The original H_i and reinserted G_i use the same nonnegative partition of
// unity N_i (including tensor products). With h_i = H_i.w, g_i = G_i.w,
// P_i = H_i.xyz/h_i, Q_i = G_i.xyz/g_i and D the diameter of the original
// projected control hull:
//
// |C'-C| <= max_i |Q_i-P_i| + D * max_i |g_i-h_i|/g_i.
//
// Proof: subtract C from the G-weighted average; add/subtract P_i and
// use sum N_i h_i(P_i-C) = 0. The remaining sums are convex combinations
// with weights N_i g_i / sum N_i g_i. L1 distances bound Euclidean ones.
// Each intermediate interval is rounded outward, including the coefficients
// of the exact reinsertion and the final sum.
struct Bounds {
    lo: [f64; 3],
    hi: [f64; 3],
    shift: f64,
    weight: f64,
}

impl Bounds {
    fn new() -> Self {
        Self { lo: [f64::INFINITY; 3], hi: [f64::NEG_INFINITY; 3], shift: 0.0, weight: 0.0 }
    }

    fn observe(&mut self, h: HPoint, g: Option<[Interval; 4]>) -> Option<()> {
        if h.w <= f64::MIN_POSITIVE {
            return None;
        }
        let hw = Interval::point(h.w);
        let hxyz = [h.x, h.y, h.z];
        let mut shift = 0.0;
        for (i, &x) in hxyz.iter().enumerate() {
            let p = Interval::point(x).div(hw)?;
            self.lo[i] = self.lo[i].min(p.lo);
            self.hi[i] = self.hi[i].max(p.hi);
            if let Some(q) = g {
                let d = q[i].div(q[3])?.sub(p)?.abs_upper();
                shift = upper_add(shift, d)?;
            }
        }
        self.shift = self.shift.max(shift);
        if let Some(q) = g {
            let relative = q[3].sub(hw)?.div(q[3])?.abs_upper();
            self.weight = self.weight.max(relative);
        }
        Some(())
    }

    fn finish(self) -> Option<f64> {
        if self.weight == 0.0 {
            return Some(self.shift);
        }
        let mut diameter = 0.0;
        for (hi, lo) in self.hi.into_iter().zip(self.lo) {
            let width = Interval::point(hi).sub(Interval::point(lo))?.hi;
            diameter = upper_add(diameter, width)?;
        }
        let term = Interval::point(diameter).mul(Interval::point(self.weight))?.hi;
        upper_add(self.shift, term)
    }
}
