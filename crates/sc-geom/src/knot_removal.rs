//! Tolerance-checked single interior knot removal for positive-weight NURBS.
//!
//! Invert the ordinary Boehm insertion equations from both ends, choosing the
//! larger coefficient for each inverse step. Reinsert in the original spline
//! space with outward-rounded intervals before accepting the candidate. No
//! sampling assumption or external geometry implementation is needed.
//!
//! The bound is for the mathematical positions of the represented splines,
//! at identical parameters, not floating-point errors in downstream evaluators
//! or bounds on derivatives. This deliberately supports clamped spaces only.

use crate::bspline::{
    Dir, HPoint, MAX_SPLINE_DEGREE, NurbsSurface, SplineError, SplineResult, check_knots,
    find_span, invalid,
};

/// A reduced spline and an upper bound in model units on its position change.
#[derive(Clone, Debug, PartialEq)]
pub struct KnotRemoval<T> {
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
) -> SplineResult<Option<KnotRemoval<(Vec<f64>, Vec<HPoint>)>>> {
    check_tolerance(tolerance)?;
    validate_space(degree, knots, ctrl.len())?;
    validate_points(ctrl)?;
    let Some(plan) = Plan::new(degree, knots, ctrl.len(), knot)? else {
        return Ok(None);
    };
    let mut bounds = Bounds::new();
    let Some(reduced) = plan.apply(ctrl, &mut bounds) else {
        return Ok(None);
    };
    let Some(error) = bounds.finish() else {
        return Ok(None);
    };
    Ok((error <= tolerance).then_some(KnotRemoval {
        value: (plan.knots, reduced),
        position_error_bound: error,
    }))
}

impl NurbsSurface {
    /// Remove one interior knot along a tensor direction, or leave the entire
    /// surface unchanged. The error bound is computed over the full control
    /// net, not independently per row (row weights affect the other direction).
    pub fn remove_knot_checked(
        &self,
        dir: Dir,
        knot: f64,
        tolerance: f64,
    ) -> SplineResult<Option<KnotRemoval<Self>>> {
        check_tolerance(tolerance)?;
        let degree = self.degree();
        let [nu, nv] = self.count();
        validate_space(degree[0], &self.knots()[0], nu)?;
        validate_space(degree[1], &self.knots()[1], nv)?;
        validate_points(self.homogeneous())?;
        let d = dir.pick(0, 1);
        let (lines, len) = dir.pick((nv, nu), (nu, nv));
        let Some(plan) = Plan::new(degree[d], &self.knots()[d], len, knot)? else {
            return Ok(None);
        };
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
        let mut knots = self.knots().clone();
        knots[d] = plan.knots;
        let value = Self::from_homogeneous(degree, knots, net)?;
        Ok(Some(KnotRemoval {
            value,
            position_error_bound: error,
        }))
    }
}

fn check_tolerance(tolerance: f64) -> SplineResult<()> {
    if !tolerance.is_finite() || tolerance < 0.0 {
        return invalid("knot-removal tolerance must be finite and nonnegative");
    }
    Ok(())
}

fn validate_space(p: usize, knots: &[f64], n: usize) -> SplineResult<()> {
    if !(1..=MAX_SPLINE_DEGREE).contains(&p) {
        return Err(SplineError::Unsupported("knot-removal degree".into()));
    }
    check_knots(knots)?;
    if n <= p || n.checked_add(p + 1) != Some(knots.len()) {
        return invalid("knot-removal control and knot counts");
    }
    let (lo, hi) = (knots[p], knots[n]);
    if lo >= hi {
        return invalid("empty knot-removal domain");
    }
    if knots[..=p].iter().any(|&x| x != lo)
        || knots[n..].iter().any(|&x| x != hi)
    {
        return Err(SplineError::Unsupported(
            "knot removal currently requires clamped (non-periodic) spaces".into(),
        ));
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
        Self::outward(
            v.into_iter().fold(f64::INFINITY, f64::min),
            v.into_iter().fold(f64::NEG_INFINITY, f64::max),
        )
    }

    fn abs_upper(self) -> f64 {
        self.lo.abs().max(self.hi.abs())
    }

    fn unit(self) -> Self {
        Self {
            lo: self.lo.max(0.0),
            hi: self.hi.min(1.0),
        }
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
    let f = |x: f64, y: f64| (-b).mul_add(y, x) / a;
    HPoint {
        x: f(q.x, known.x),
        y: f(q.y, known.y),
        z: f(q.z, known.z),
        w: f(q.w, known.w),
    }
}

#[derive(Clone, Copy)]
struct Coeff {
    a: f64,
    b: f64,
    ai: Interval,
    bi: Interval,
}

impl Coeff {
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
        for j in 0..4 {
            out[j] = Interval::point(l[j])
                .mul(self.bi)?
                .add(Interval::point(r[j]).mul(self.ai)?)?;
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
    fn new(p: usize, knots: &[f64], n: usize, u: f64) -> SplineResult<Option<Self>> {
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
        let mut coeffs = Vec::with_capacity(p);
        for i in left + 1..=right {
            let Some(c) = Coeff::new(reduced[i], reduced[i + p], u) else {
                return Ok(None);
            };
            coeffs.push(c);
        }
        Ok(Some(Self { knots: reduced, left, right, coeffs }))
    }

    fn coeff(&self, i: usize) -> Coeff {
        self.coeffs[i - self.left - 1]
    }

    fn apply(&self, q: &[HPoint], bounds: &mut Bounds) -> Option<Vec<HPoint>> {
        let n = q.len() - 1;
        let mut p = vec![HPoint::ZERO; n];
        p[..=self.left].copy_from_slice(&q[..=self.left]);
        p[self.right..].copy_from_slice(&q[self.right + 1..]);

        // The insertion coefficients are nonincreasing in i. Sweep from
        // either end using the better-conditioned coefficient, leaving one
        // middle equation as a residual rather than amplifying small divisors.
        let mut i = self.left + 1;
        while i < self.right {
            let c = self.coeff(i);
            if c.a < c.b {
                break;
            }
            p[i] = inverse(q[i], p[i - 1], c.a, c.b);
            i += 1;
        }
        for j in (i + 1..=self.right).rev() {
            let c = self.coeff(j);
            if c.b < c.a {
                return None;
            }
            p[j - 1] = inverse(q[j], p[j], c.b, c.a);
        }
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
        Self {
            lo: [f64::INFINITY; 3],
            hi: [f64::NEG_INFINITY; 3],
            shift: 0.0,
            weight: 0.0,
        }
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
        for i in 0..3 {
            let width = Interval::point(self.hi[i]).sub(Interval::point(self.lo[i]))?.hi;
            diameter = upper_add(diameter, width)?;
        }
        let term = Interval::point(diameter).mul(Interval::point(self.weight))?.hi;
        upper_add(self.shift, term)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Vec3, bspline::insert_knot};

    fn missing() -> SplineError {
        SplineError::Invalid("expected a removable knot".into())
    }

    // Independent point oracle: de Boor recursion, not the removal equations
    // or the production local-basis evaluator.
    fn de_boor(p: usize, knots: &[f64], ctrl: &[HPoint], u: f64) -> SplineResult<Vec3> {
        let n = ctrl.len();
        let k = if u == knots[n] {
            n - 1
        } else {
            knots[..n].partition_point(|&x| x <= u) - 1
        };
        let mut d = ctrl[k - p..=k].to_vec();
        for r in 1..=p {
            for j in (r..=p).rev() {
                let i = k - p + j;
                let den = knots[i + p + 1 - r] - knots[i];
                let a = (u - knots[i]) / den;
                d[j] = d[j - 1] * (1.0 - a) + d[j] * a;
            }
        }
        d[p].project().ok_or_else(missing)
    }

    #[test]
    fn fixed_seed_all_degrees_and_scales() -> SplineResult<()> {
        let mut seed = 0x259_2026_1206_u64;
        let mut rand = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 11) as f64 / ((1_u64 << 53) as f64)
        };
        for p in 1..=MAX_SPLINE_DEGREE {
            for case in 0..256 {
                let scale = [1e-7, 1.0, 1e6][case % 3];
                let mut knots = vec![0.0; p + 1];
                knots.extend(std::iter::repeat_n(0.3, 1 + case % p));
                knots.extend([0.7]);
                knots.extend(std::iter::repeat_n(1.0, p + 1));
                let ctrl: Vec<_> = (0..knots.len() - p - 1)
                    .map(|_| HPoint::weighted(
                        Vec3::new(rand(), rand(), rand()) * scale,
                        0.25 + 3.75 * rand(),
                    ))
                    .collect();
                let u = if case % 2 == 0 { 0.3 } else { 0.05 + 0.9 * rand() };
                let (k, c) = insert_knot(p, &knots, &ctrl, u)?;
                let removed = remove_curve_knot(p, &k, &c, u, scale * 1e-8)?
                    .ok_or_else(missing)?;
                let (rk, rc) = removed.value;
                assert_eq!(rk, knots);
                assert_eq!(rc.len(), ctrl.len());
                for j in 0..=16 {
                    let t = j as f64 / 16.0;
                    let a = de_boor(p, &k, &c, t)?;
                    let b = de_boor(p, &rk, &rc, t)?;
                    assert!(a.dist(b) <= removed.position_error_bound + scale * 1e-13);
                    let original = de_boor(p, &knots, &ctrl, t)?;
                    assert!(original.dist(b) <= scale * 1e-9);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn rational_circle_repeated_knots_and_clustered_knots() -> SplineResult<()> {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let ctrl = [
            HPoint::weighted(Vec3::X, 1.0),
            HPoint::weighted(Vec3::new(1.0, 1.0, 0.0), w),
            HPoint::weighted(Vec3::Y, 1.0),
        ];
        for u in [f64::EPSILON, 0.25, 1.0 - f64::EPSILON] {
            let (k, c) = insert_knot(2, &knots, &ctrl, u)?;
            let (kk, cc) = insert_knot(2, &k, &c, u)?;
            let a = remove_curve_knot(2, &kk, &cc, u, 1e-10)?.ok_or_else(missing)?;
            let b = remove_curve_knot(2, &a.value.0, &a.value.1, u, 1e-10)?
                .ok_or_else(missing)?;
            assert_eq!(b.value.0, knots);
            for i in 0..=100 {
                let t = i as f64 / 100.0;
                let q = de_boor(2, &b.value.0, &b.value.1, t)?;
                assert!((q.len() - 1.0).abs() < 1e-12);
                assert!(q.dist(de_boor(2, &knots, &ctrl, t)?) < 1e-12);
            }
        }
        Ok(())
    }

    #[test]
    fn genuine_corner_requires_nonzero_tolerance() -> SplineResult<()> {
        let k = [0.0, 0.0, 0.5, 1.0, 1.0];
        let c = [
            HPoint::weighted(Vec3::ZERO, 1.0),
            HPoint::weighted(Vec3::new(0.5, 1.0, 0.0), 1.0),
            HPoint::weighted(Vec3::X, 1.0),
        ];
        assert!(remove_curve_knot(1, &k, &c, 0.5, 0.1)?.is_none());
        let r = remove_curve_knot(1, &k, &c, 0.5, 1.01)?.ok_or_else(missing)?;
        assert!((1.0..=1.01).contains(&r.position_error_bound));
        assert_eq!(r.value.1, vec![c[0], c[2]]);
        Ok(())
    }

    #[test]
    fn tensor_weight_change_is_not_just_row_error() -> SplineResult<()> {
        let s = NurbsSurface::new(
            [1, 1],
            [vec![0.0, 0.0, 0.5, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]],
            &[Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::X * 100.0,
              Vec3::X * 100.0, Vec3::X * 100.0],
            &[1.0, 2.0, 1.0, 1.0, 1.0, 1.0],
        )?;
        // Each row is a constant Cartesian curve, yet modifying its weights
        // changes how rows blend across v. A row-only geometry test is unsafe.
        assert!(s.remove_knot_checked(Dir::S, 0.5, 1.0)?.is_none());
        let r = s.remove_knot_checked(Dir::S, 0.5, 101.0)?.ok_or_else(missing)?;
        let change = s.eval(0.5, 0.5)?.dist(r.value.eval(0.5, 0.5)?);
        assert!(change > 16.0 && change <= r.position_error_bound);
        Ok(())
    }

    #[test]
    fn tensor_roundtrip_in_both_directions() -> SplineResult<()> {
        let points: Vec<_> = (0..12)
            .map(|i| Vec3::new((i % 3) as f64, (i / 3) as f64, (i % 5) as f64))
            .collect();
        let weights: Vec<_> = (0..12).map(|i| 0.3 + i as f64 * 0.25).collect();
        let s = NurbsSurface::new(
            [2, 3],
            [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
             vec![2.0, 2.0, 2.0, 2.0, 5.0, 5.0, 5.0, 5.0]],
            &points, &weights,
        )?;
        let refined = s.insert_knot(Dir::S, 0.2)?.insert_knot(Dir::T, 4.2)?;
        let u = refined.remove_knot_checked(Dir::S, 0.2, 1e-10)?.ok_or_else(missing)?;
        let v = u.value.remove_knot_checked(Dir::T, 4.2, 1e-10)?.ok_or_else(missing)?;
        assert_eq!(v.value.count(), s.count());
        assert_eq!(v.value.knots(), s.knots());
        for i in 0..=20 {
            for j in 0..=20 {
                let x = i as f64 / 20.0;
                let y = 2.0 + 3.0 * j as f64 / 20.0;
                assert!(s.eval(x, y)?.dist(v.value.eval(x, y)?) < 1e-10);
                assert!(refined.eval(x, y)?.dist(v.value.eval(x, y)?)
                    <= u.position_error_bound + v.position_error_bound + 1e-12);
            }
        }
        Ok(())
    }

    #[test]
    fn extreme_inputs_are_bounded_or_refused() -> SplineResult<()> {
        let k = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        for (scale, weights) in [
            (1e-150, [1.0, 1.0, 1.0]),
            (1e150, [1e-100, 2e-100, 3e-100]),
            (1.0, [1e-100, 1e100, 1e-100]),
        ] {
            let c = [
                HPoint::weighted(Vec3::X * scale, weights[0]),
                HPoint::weighted(Vec3::Y * scale, weights[1]),
                HPoint::weighted(Vec3::Z * scale, weights[2]),
            ];
            let (kk, cc) = insert_knot(2, &k, &c, 0.5)?;
            let got = remove_curve_knot(2, &kk, &cc, 0.5, scale * 1e-8)?;
            if weights[1] < 1e50 {
                assert!(got.is_some());
            }
            if let Some(got) = got {
                assert!(got.position_error_bound <= scale * 1e-8);
                for i in 0..=16 {
                    let t = i as f64 / 16.0;
                    let a = de_boor(2, &kk, &cc, t)?;
                    let b = de_boor(2, &got.value.0, &got.value.1, t)?;
                    assert!(a.dist(b) <= got.position_error_bound + scale * 1e-13);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn invalid_inputs_and_missing_knots() -> SplineResult<()> {
        let k = [0.0, 0.0, 0.5, 1.0, 1.0];
        let c = [HPoint::weighted(Vec3::ZERO, 1.0); 3];
        assert!(remove_curve_knot(1, &k, &c, 0.4, 1e-6)?.is_none());
        assert!(remove_curve_knot(1, &k, &c, 0.0, 1e-6).is_err());
        assert!(remove_curve_knot(1, &k, &c, 0.5, f64::NAN).is_err());
        assert!(remove_curve_knot(1, &k, &c[..2], 0.5, 1e-6).is_err());
        assert!(remove_curve_knot(1, &[-1.0, 0.0, 0.5, 1.0, 2.0], &c, 0.5, 1e-6).is_err());
        let mut bad = c;
        bad[1].w = -1.0;
        assert!(remove_curve_knot(1, &k, &bad, 0.5, 1e-6).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "manual release-mode throughput measurement"]
    fn benchmark_knot_removal() -> SplineResult<()> {
        let k = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let c = [
            HPoint::weighted(Vec3::ZERO, 1.0),
            HPoint::weighted(Vec3::Y, 0.7),
            HPoint::weighted(Vec3::X, 1.0),
        ];
        let (knots, ctrl) = insert_knot(2, &k, &c, 0.4)?;
        let now = std::time::Instant::now();
        for _ in 0..100_000 {
            let result = remove_curve_knot(2, &knots, &ctrl, 0.4, 1e-10)?
                .ok_or_else(missing)?;
            std::hint::black_box(result);
        }
        eprintln!("100000 checked removals: {:?}", now.elapsed());
        Ok(())
    }
}
