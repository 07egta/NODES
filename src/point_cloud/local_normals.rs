//! Robust local plane fitting; neighbor search and its budget stay in the parent.
use super::{MAX_NEIGHBORS, Point, eigen_symmetric, fit_plane, tick};

fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|j| a[j] - b[j])
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    let mid = values.len() / 2;
    if values.len().is_multiple_of(2) {
        (values[mid - 1] + values[mid]) * 0.5
    } else {
        values[mid]
    }
}

// Coordinates are query-relative and scaled to a bounded local frame.
// Reuse the existing symmetric eigensolver and its rank/ambiguity policy.
fn weighted_plane(points: &[Point], weights: &[f64]) -> Option<(Point, Point)> {
    let total: f64 = weights.iter().sum();
    if total <= 0. || weights.iter().filter(|&&w| w > 0.).count() < 3 {
        return None;
    }
    let mut center = [0.; 3];
    for (&p, &w) in points.iter().zip(weights) {
        for (c, x) in center.iter_mut().zip(p) {
            *c += x * (w / total);
        }
    }
    let mut cov = [[0.; 3]; 3];
    for (&p, &w) in points.iter().zip(weights) {
        let d = sub(p, center);
        for (j, row) in cov.iter_mut().enumerate() {
            for (k, v) in row.iter_mut().enumerate() {
                *v += d[j] * d[k] * (w / total);
            }
        }
    }
    let (values, vectors) = eigen_symmetric(cov).ok()?;
    let mut order = [0, 1, 2];
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let [a, b, c] = order;
    if values[c] <= 0.
        || values[b] <= values[c] * 1e-12
        || values[b] - values[a] <= values[c] * 1e-12
    {
        return None;
    }
    let mut normal = vectors.map(|row| row[a]);
    let length = dot(normal, normal).sqrt();
    if !length.is_finite() || length == 0. {
        return None;
    }
    normal = normal.map(|x| x / length);
    let dominant = (0..3).max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))?;
    if normal[dominant] < 0. {
        normal = normal.map(|x| -x);
    }
    Some((center, normal))
}

pub(super) fn estimate(local: &[Point], stop: &dyn Fn() -> bool) -> Result<Point, String> {
    // With too few samples robust rejection can leave an underdetermined plane.
    if local.len() < 6 {
        return Ok(fit_plane(local, stop)?.normal);
    }
    tick(0, stop)?;
    debug_assert!(local.len() <= MAX_NEIGHBORS + 1);
    let len = local.len();
    let mut coords = [[0.; 3]; MAX_NEIGHBORS + 1];
    let coords = &mut coords[..len];
    for (dst, &p) in coords.iter_mut().zip(local) {
        *dst = sub(p, local[0]);
    }
    let scale = coords
        .iter()
        .flatten()
        .copied()
        .map(f64::abs)
        .fold(0., f64::max);
    if scale == 0. || !scale.is_finite() {
        return Err("点群から一意な平面を推定できません。".into());
    }
    for p in coords.iter_mut() {
        *p = p.map(|x| x / scale);
    }

    // Median nonzero neighbor radius adapts to local sampling density.
    // Inverse-quartic taper reduces the leverage of distant samples.
    let mut distances = [0.; MAX_NEIGHBORS + 1];
    let mut scratch = [0.; MAX_NEIGHBORS + 1];
    let mut nonzero = 0;
    for (d, &p) in distances.iter_mut().zip(coords.iter()) {
        *d = dot(p, p).sqrt();
        if *d > 0. {
            scratch[nonzero] = *d;
            nonzero += 1;
        }
    }
    if nonzero == 0 {
        return Err("点群から一意な平面を推定できません。".into());
    }
    let radius = median(&mut scratch[..nonzero]);
    let mut spatial = [0.; MAX_NEIGHBORS + 1];
    for (w, &d) in spatial.iter_mut().zip(&distances) {
        *w = (1. + (d / radius).powi(2)).recip().powi(2);
    }
    let mut plane = weighted_plane(coords, &spatial[..len])
        .ok_or("点群から一意な平面を推定できません。")?;

    // Two bounded IRLS refinements. Center residuals by their median and
    // use Tukey bisquare weights with MAD-derived scale. The floor is in
    // the dimensionless local frame, not a fixed world-space tolerance.
    let mut residual = [0.; MAX_NEIGHBORS + 1];
    let mut weights = [0.; MAX_NEIGHBORS + 1];
    for _ in 0..2 {
        tick(0, stop)?;
        for (r, &p) in residual.iter_mut().zip(coords.iter()) {
            *r = dot(sub(p, plane.0), plane.1);
        }
        scratch[..len].copy_from_slice(&residual[..len]);
        let center = median(&mut scratch[..len]);
        for (s, &r) in scratch.iter_mut().zip(&residual[..len]) {
            *s = (r - center).abs();
        }
        let cutoff = (4.685 * 1.4826 * median(&mut scratch[..len])).max(1e-12);
        for ((w, &r), &s) in weights.iter_mut().zip(&residual).zip(&spatial) {
            let t = (r - center).abs() / cutoff;
            *w = s * (1. - t * t).max(0.).powi(2);
        }
        // Never replace a valid estimate with a rank-deficient refinement.
        let Some(refined) = weighted_plane(coords, &weights[..len]) else {
            break;
        };
        plane = refined;
    }
    Ok(plane.1)
}
