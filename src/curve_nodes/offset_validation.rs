//! Validity checks for the existing single-chain XY miter preview only.
//! A topological change requires a different representation; never publish a
//! reversed, collapsed or self-contacting chain as a successful offset.

use super::{R, cg};
use crate::curve_geometry::Point3;
use crate::engine::cancelled;

// Covers even the worst-case pair count of the 4096-point curve preview.
// Larger polylines can still pass when their bounding intervals separate.
const MAX_PAIR_CHECKS: usize = 8_388_608;

struct EdgeBounds {
    index: usize,
    low: [f64; 2],
    high: [f64; 2],
}

impl EdgeBounds {
    fn new(index: usize, a: Point3, b: Point3) -> Self {
        Self {
            index,
            low: [a[0].min(b[0]), a[1].min(b[1])],
            high: [a[0].max(b[0]), a[1].max(b[1])],
        }
    }
}

// Use local, independently scaled vectors, not products of world coordinates.
// Zero denotes collinearity OR an unresolved floating-point sign. In the latter
// case, overlapping edge boxes are conservatively refused rather than accepted.
fn orientation(a: Point3, b: Point3, c: Point3) -> i8 {
    let u = [b[0] - a[0], b[1] - a[1]];
    let v = [c[0] - a[0], c[1] - a[1]];
    let su = u[0].abs().max(u[1].abs());
    let sv = v[0].abs().max(v[1].abs());
    if su == 0. || sv == 0. || !su.is_finite() || !sv.is_finite() {
        return 0;
    }
    let left = (u[0] / su) * (v[1] / sv);
    let right = (u[1] / su) * (v[0] / sv);
    let det = left - right;
    let roundoff = 8. * f64::EPSILON * (left.abs() + right.abs());
    if det > roundoff {
        1
    } else if det < -roundoff {
        -1
    } else {
        0
    }
}

fn separated(a: Point3, b: Point3, c: Point3, d: Point3) -> bool {
    let first = orientation(a, b, c);
    first != 0 && first == orientation(a, b, d)
}

fn xy_direction(a: Point3, b: Point3) -> R<Point3> {
    cg::unit([b[0] - a[0], b[1] - a[1], 0.])
}

pub(super) fn validate(
    source: &[Point3],
    result: &[Point3],
    closed: bool,
    cancel: &dyn Fn() -> bool,
) -> R<()> {
    let n = result.len();
    let edge_count = if closed { n } else { n - 1 };
    let invalid_edge = "オフセットで辺が消滅、反転、または数値精度の限界に達しました。";
    let mut bounds = Vec::with_capacity(edge_count);
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    let mut first_direction = None;
    let mut previous_direction = None;
    for i in 0..n {
        cancelled(cancel)?;
        let p = result[i];
        if p.iter().any(|v| !v.is_finite())
            || (p[0] == source[i][0] && p[1] == source[i][1])
        {
            return Err(invalid_edge.into());
        }
        if i == edge_count {
            break;
        }
        let j = (i + 1) % n;
        let before = xy_direction(source[i], source[j]).map_err(|_| invalid_edge.to_owned())?;
        let after = xy_direction(p, result[j]).map_err(|_| invalid_edge.to_owned())?;
        // Miter construction retains one oriented carrier per source edge.
        // A non-positive projection means that carrier has collapsed or reversed.
        if cg::dot(before, after) <= 0. {
            return Err(invalid_edge.into());
        }
        // Rounding can also turn otherwise forward edges into an overlapping
        // adjacent pair. The stock corner gate excludes almost-reversals.
        if previous_direction.is_some_and(|v| cg::dot(v, after) <= -1. + 8. * f64::EPSILON) {
            return Err(invalid_edge.into());
        }
        if i == 0 {
            first_direction = Some(after);
        }
        if closed
            && i + 1 == edge_count
            && first_direction.is_some_and(|v| cg::dot(v, after) <= -1. + 8. * f64::EPSILON)
        {
            return Err(invalid_edge.into());
        }
        previous_direction = Some(after);
        let b = EdgeBounds::new(i, p, result[j]);
        for axis in 0..2 {
            low[axis] = low[axis].min(b.low[axis]);
            high[axis] = high[axis].max(b.high[axis]);
        }
        bounds.push(b);
    }

    // Sweep along the wider axis to avoid quadratic comparisons on long
    // horizontal or vertical chains. The other axis filters candidates.
    let axis = if high[1] - low[1] > high[0] - low[0] {
        1
    } else {
        0
    };
    let other = 1 - axis;
    bounds.sort_unstable_by(|a, b| a.low[axis].total_cmp(&b.low[axis]));
    let mut checks = 0_usize;
    for (i, a) in bounds.iter().enumerate() {
        cancelled(cancel)?;
        for b in &bounds[i + 1..] {
            if b.low[axis] > a.high[axis] {
                break;
            }
            checks += 1;
            if checks.is_multiple_of(256) {
                cancelled(cancel)?;
            }
            if checks > MAX_PAIR_CHECKS {
                return Err(
                    "オフセットの形状検査が上限に達しました。曲線を分割してください。".into(),
                );
            }
            let gap = a.index.abs_diff(b.index);
            if gap == 1
                || (closed && gap == edge_count - 1)
                || a.high[other] < b.low[other]
                || b.high[other] < a.low[other]
            {
                continue;
            }
            let p = result[a.index];
            let q = result[(a.index + 1) % n];
            let s = result[b.index];
            let t = result[(b.index + 1) % n];
            if !separated(p, q, s, t) && !separated(s, t, p, q) {
                return Err(
                    "オフセットが自己交差、自己接触、または判定不能な接近を生じました。".into(),
                );
            }
        }
    }
    Ok(())
}
