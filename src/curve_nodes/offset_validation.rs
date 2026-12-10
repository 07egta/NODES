//! Local validation of the single-polyline XY miter preview.
//! This does not trim, split, or certify an offset of the underlying smooth curve.
use crate::curve_geometry::{self as cg, Point3};
use crate::engine::cancelled;
use crate::robust_geometry::{SegmentContact, orient2d, segment_contact};
use std::cmp::Ordering;

const MAX_PAIR_CHECKS: usize = 2_000_000;
const COLLAPSE: &str = "オフセットで辺が消失・反転しました。";
const CONTACT: &str = "オフセット結果が自己接触・自己交差しています。";

struct Edge {
    index: usize,
    lo: [f64; 2],
    hi: [f64; 2],
}

fn xy(p: Point3) -> [f64; 2] {
    [p[0], p[1]]
}

/// Verify forward motion along every original support line. The local
/// roundoff margin is relative to tangential arithmetic, not a global length
/// tolerance: a genuinely short straight edge may still survive.
fn forward(a: Point3, b: Point3, c: Point3, d: Point3, frame: (Point3, f64)) -> Result<(), String> {
    let (normal, length) = frame;
    let direction = [normal[1], -normal[0], 0.];
    let progress = cg::dot(direction, [d[0] - c[0], d[1] - c[1], 0.]);
    let magnitude = |p: Point3, q: Point3| {
        (direction[0] * (p[0] - q[0])).abs() + (direction[1] * (p[1] - q[1])).abs()
    };
    let scale = length.max(magnitude(c, a)).max(magnitude(d, b));
    if !progress.is_finite() || !scale.is_finite() || progress <= 32. * f64::EPSILON * scale {
        return Err(COLLAPSE.into());
    }
    Ok(())
}

/// Adjacent edges are allowed to share their one endpoint, but not retrace.
fn adjacent_overlap(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let axis = usize::from(a[0] == b[0]);
    let same_ray =
        (a[axis] < b[axis] && c[axis] < b[axis]) || (a[axis] > b[axis] && c[axis] > b[axis]);
    same_ray && orient2d(a, b, c).is_some_and(|s| s.sign == Ordering::Equal)
}

pub(super) fn validate(
    source: &[Point3],
    output: &[Point3],
    frames: &[(Point3, f64)],
    closed: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let n = source.len();
    let count = n - usize::from(!closed);
    let mut edges = Vec::with_capacity(count);
    let mut lo = xy(output[0]);
    let mut hi = lo;
    for (i, &frame) in frames.iter().enumerate() {
        cancelled(cancel)?;
        let j = (i + 1) % n;
        forward(source[i], source[j], output[i], output[j], frame)?;
        let a = xy(output[i]);
        let b = xy(output[j]);
        let edge = Edge {
            index: i,
            lo: [a[0].min(b[0]), a[1].min(b[1])],
            hi: [a[0].max(b[0]), a[1].max(b[1])],
        };
        for k in 0..2 {
            lo[k] = lo[k].min(edge.lo[k]);
            hi[k] = hi[k].max(edge.hi[k]);
        }
        edges.push(edge);
    }
    for i in 0..count - usize::from(!closed) {
        let j = (i + 1) % n;
        let k = (i + 2) % n;
        cancelled(cancel)?;
        if adjacent_overlap(xy(output[i]), xy(output[j]), xy(output[k])) {
            return Err(CONTACT.into());
        }
    }

    // Sweep the wider axis. Reject only overlapping bounding-box candidates
    // with the existing exact predicate for represented f64 points.
    let axis = usize::from(hi[1] - lo[1] > hi[0] - lo[0]);
    let other = 1 - axis;
    edges.sort_unstable_by(|a, b| a.lo[axis].total_cmp(&b.lo[axis]));
    let mut work = 0;
    for (i, a) in edges.iter().enumerate() {
        cancelled(cancel)?;
        for b in &edges[i + 1..] {
            if b.lo[axis] > a.hi[axis] {
                break;
            }
            work += 1;
            if work > MAX_PAIR_CHECKS {
                return Err("オフセットの自己交差検査上限を超えました。".into());
            }
            if work.is_multiple_of(256) {
                cancelled(cancel)?;
            }
            let ia = a.index;
            let ib = b.index;
            if (ia + 1) % n == ib
                || (ib + 1) % n == ia
                || a.hi[other] < b.lo[other]
                || b.hi[other] < a.lo[other]
            {
                continue;
            }
            if segment_contact(
                xy(output[ia]),
                xy(output[(ia + 1) % n]),
                xy(output[ib]),
                xy(output[(ib + 1) % n]),
            ) != Some(SegmentContact::Disjoint)
            {
                return Err(CONTACT.into());
            }
        }
    }
    Ok(())
}
