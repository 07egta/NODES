//! Reduction in disjoint batches. All error accounting is on native knot
//! spans, so removing a point at one end does not spend the other end's budget.
use super::{
    Coeff, HPoint, Interval, SplineReduction, SplineResult, check_tolerance, invalid, solve_interior, upper_add, validate_points, validate_space,
};
use std::ops::Range;

// Limit even the adversarial case in which only one new knot becomes
// removable per pass. A partial simplification still has the same guarantee.
const MAX_PASSES: usize = 64;

struct Removal {
    index: usize,
    row: Vec<HPoint>,
    change: f64,
}

impl Removal {
    // Reinsertion can change the original basis coefficients with indices
    // [r-p, r). Their support is contained in the spans [r-p, r+p).
    fn support(&self, p: usize) -> Range<usize> {
        self.index - p..self.index + p
    }
}

/// Remove interior knots of a clamped, positive-weight curve, keeping its
/// degree and parametrization. The returned bound is for the entire sequence,
/// relative to the input. This is a bounded greedy search, not a minimum-count
/// solver. None means cancellation; no applicable removal returns the input.
pub fn reduce_curve_knots(
    degree: usize,
    knots: &[f64],
    ctrl: &[HPoint],
    tolerance: f64,
    cancel: &dyn Fn() -> bool,
) -> SplineResult<Option<SplineReduction<(Vec<f64>, Vec<HPoint>)>>> {
    check_tolerance(tolerance)?;
    validate_space(degree, knots, ctrl.len())?;
    validate_points(ctrl)?;
    // An interior jump (multiplicity p+1) requires separate one-sided
    // handling. Continuous curves, including C0 joins, use the same bound.
    if knots[1..knots.len() - 1].windows(degree + 1).any(|w| w[0] == w[degree]) {
        return invalid("adaptive reduction requires a continuous spline");
    }
    let mut knots = knots.to_vec();
    let mut ctrl = ctrl.to_vec();
    let mut errors = vec![0.0_f64; knots.len()];
    for _ in 0..MAX_PASSES {
        if cancel() {
            return Ok(None);
        }
        let mut candidates = Vec::new();
        for r in degree + 1..ctrl.len() {
            if r % 32 == 0 && cancel() {
                return Ok(None);
            }
            if knots[r] == knots[r + 1] {
                continue;
            }
            if let Some(removal) = propose(&knots, &ctrl, degree, r) {
                let prior = errors[removal.support(degree)].iter().copied().fold(0.0, f64::max);
                if upper_add(prior, removal.change).is_some_and(|e| e <= tolerance) {
                    candidates.push(removal);
                }
            }
        }
        if candidates.is_empty() {
            break;
        }
        candidates.sort_by(|a, b| a.change.total_cmp(&b.change));
        let mut occupied = vec![false; knots.len()];
        let mut remove = vec![false; knots.len()];
        for (i, candidate) in candidates.into_iter().enumerate() {
            if i % 32 == 0 && cancel() {
                return Ok(None);
            }
            let spans = candidate.support(degree);
            if occupied[spans.clone()].contains(&true) {
                continue;
            }
            occupied[spans.clone()].fill(true);
            let r = candidate.index;
            for j in spans {
                if knots[j] < knots[j + 1] {
                    // Monotonicity and the prior check above imply a finite sum.
                    let Some(bound) = upper_add(errors[j], candidate.change) else {
                        return invalid("unrepresentable cumulative reduction bound");
                    };
                    errors[j] = bound;
                }
            }
            errors[r - 1] = errors[r - 1].max(errors[r]);
            // Only the interior controls change. Both anchors are retained,
            // and the redundant original control r-1 is dropped below.
            ctrl[r - degree..r - 1].copy_from_slice(&candidate.row[1..degree]);
            remove[r] = true;
        }
        let mut write = 0;
        for read in 0..knots.len() {
            if !remove[read] {
                knots[write] = knots[read];
                errors[write] = errors[read];
                write += 1;
            }
        }
        knots.truncate(write);
        errors.truncate(write);
        let mut write = 0;
        for read in 0..ctrl.len() {
            if !remove[read + 1] {
                ctrl[write] = ctrl[read];
                write += 1;
            }
        }
        ctrl.truncate(write);
    }
    let position_error_bound = errors.into_iter().fold(0.0, f64::max);
    Ok(Some(SplineReduction { value: (knots, ctrl), position_error_bound }))
}

fn propose(knots: &[f64], ctrl: &[HPoint], p: usize, r: usize) -> Option<Removal> {
    let coeffs = Coeff::for_removal(knots, p, r)?;
    let local = &ctrl[r - p - 1..=r];
    let mut row = vec![HPoint::ZERO; p + 1];
    row[0] = local[0];
    row[p] = local[p + 1];
    solve_interior(&coeffs, local, &mut row)?;
    if row.iter().any(|h| h.w <= f64::MIN_POSITIVE || h.project().is_none()) {
        return None;
    }
    // On every affected span s, the source position is in the convex hull
    // of controls [s-p, s]. Include neighbours outside the inverse stencil.
    let hull = &ctrl[r.saturating_sub(2 * p)..(r + p).min(ctrl.len())];
    let change = local_bound(&coeffs, local, &row, hull)?;
    Some(Removal { index: r, row, change })
}

// One correctly rounded fused subtraction avoids cancellation at large world
// offsets. The origin is simply an arbitrary exactly represented translation.
fn centered(h: HPoint, origin: [f64; 3]) -> Option<[Interval; 3]> {
    let mut result = [Interval::point(0.0); 3];
    for ((slot, o), x) in result.iter_mut().zip(origin).zip([h.x, h.y, h.z]) {
        if o == 0.0 {
            *slot = Interval::point(x);
        } else if h.w != 1.0 || x != o {
            let d = (-o).mul_add(h.w, x);
            *slot = Interval::outward(d, d)?;
        }
    }
    Some(result)
}

// After reinsertion let G_i = H_i + (dX_i, dw_i), in a translated coordinate
// system. At a fixed parameter, G-C*G.w = sum N_i (dX_i - C*dw_i). Divide
// by G.w and bound this convex combination by the largest individual
// (|dX_i| + radius*|dw_i|) / G_i.w. All norms below are L1 upper bounds.
fn local_bound(coeffs: &[Coeff], original: &[HPoint], row: &[HPoint], hull: &[HPoint]) -> Option<f64> {
    let anchor = original[0].project()?;
    let origin = [anchor.x, anchor.y, anchor.z];
    let mut radius = 0.0_f64;
    if original.iter().any(|h| h.w != original[0].w) {
        for &h in hull {
            let mut norm = 0.0;
            for x in centered(h, origin)? {
                norm = upper_add(norm, x.div(Interval::point(h.w))?.abs_upper())?;
            }
            radius = radius.max(norm);
        }
    }
    let mut bound = 0.0_f64;
    for (i, c) in coeffs.iter().enumerate() {
        let (left, right, old) = (row[i], row[i + 1], original[i + 1]);
        let residual = |a: Interval, b: Interval, x: Interval| c.bi.mul(a.sub(x)?)?.add(c.ai.mul(b.sub(x)?)?);
        let dw = residual(Interval::point(left.w), Interval::point(right.w), Interval::point(old.w))?;
        let mut error = Interval::point(radius).mul(Interval::point(dw.abs_upper()))?.hi;
        let a = centered(left, origin)?;
        let b = centered(right, origin)?;
        let x = centered(old, origin)?;
        for axis in 0..3 {
            error = upper_add(error, residual(a[axis], b[axis], x[axis])?.abs_upper())?;
        }
        let weight = Interval::point(old.w).add(dw)?.lo.max(left.w.min(right.w));
        bound = bound.max(Interval::point(error).div(Interval::point(weight))?.hi);
    }
    Some(bound)
}
