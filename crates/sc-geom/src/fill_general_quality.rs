//! Bounded, sampled quality checks for the final general fill (not a proof of injectivity).

use std::cell::Cell;

use crate::bspline::{NurbsSurface, SplineError, SplineResult, invalid};
use crate::fill::inside_loop;
use crate::mass_quadrature::surface_partials;
use crate::mesh_distance::triangle_distance;
use crate::{Aabb3, Bvh, Vec3};

use super::{Developed, get2};

const MIN_SAMPLES: usize = 32;
const MAX_SAMPLES: usize = 128;
const MAX_PAIR_VISITS: usize = 2_000_000;

#[derive(Clone, Copy)]
struct Sample {
    point: Vec3,
    normal: Vec3,
    area: f64,
}

/// Check rank independently of absolute model scale, and keep the actual area change for
/// comparison with the rest of the patch. Unit partials avoid overflow in the angle test.
fn sample(surface: &NurbsSurface, q: [f64; 2]) -> SplineResult<Sample> {
    let point = surface.eval(q[0], q[1])?;
    let (su, sv) = surface_partials(surface, q[0], q[1])?;
    let (u, v) = (su.len(), sv.len());
    if !point.is_finite() || !(u > 0.0 && v > 0.0 && u.is_finite() && v.is_finite()) {
        return invalid("the final patch has a singular or non-finite sample");
    }
    let cross = (su / u).cross(sv / v);
    let sine = cross.len();
    let area = u * v * sine;
    if !(sine > 1e-5 && area > 0.0 && area.is_finite() && u.min(v) > 1e-5 * u.max(v)) {
        return Err(SplineError::Unsupported("the final patch has a singular or severely distorted sample".into()));
    }
    Ok(Sample { point, normal: cross / sine, area })
}

fn check_turn(a: Sample, b: Sample) -> SplineResult<()> {
    if a.normal.dot(b.normal) <= 0.0 {
        return Err(SplineError::Unsupported("the final patch folds between neighbouring samples".into()));
    }
    Ok(())
}

/// Sample both the carrier's interior and the developed trim boundary. Denser knot grids get
/// denser quality probes (including after crown knot insertion). This is a rejection heuristic:
/// a pass does not prove the continuous surface is free of folds or intersections.
pub(super) fn check_folds(surface: &NurbsSurface, dev: &Developed, lo: [f64; 2], hi: [f64; 2]) -> SplineResult<()> {
    let n = surface.count().into_iter().max().unwrap_or(4).saturating_sub(3).saturating_mul(2).clamp(MIN_SAMPLES, MAX_SAMPLES);
    let d = &dev.d;
    let extent = [hi[0] - lo[0], hi[1] - lo[1]];
    let mut grid = vec![None; (n + 1) * (n + 1)];
    let mut areas = Vec::new();
    for j in 0..=n {
        for i in 0..=n {
            let q = [lo[0] + extent[0] * i as f64 / n as f64, lo[1] + extent[1] * j as f64 / n as f64];
            if inside_loop(q, d) {
                let s = sample(surface, q)?;
                areas.push(s.area);
                grid[j * (n + 1) + i] = Some(s);
            }
        }
    }
    let at = |i: usize, j: usize| {
        if i <= n && j <= n { grid.get(j * (n + 1) + i).copied().flatten() } else { None }
    };
    for j in 0..=n {
        for i in 0..=n {
            let Some(a) = at(i, j) else { continue };
            for (x, y) in [(i + 1, j), (i, j + 1)] {
                if let Some(b) = at(x, y) {
                    // A concave trim can have two neighbouring grid points on opposite sides
                    // of a notch; do not compare their normals across the missing surface.
                    let mid = [lo[0] + extent[0] * (i + x) as f64 / (2 * n) as f64, lo[1] + extent[1] * (j + y) as f64 / (2 * n) as f64];
                    if inside_loop(mid, d) {
                        check_turn(a, b)?;
                    }
                }
            }
        }
    }

    // The padded rectangular grid can entirely miss a thin part of the trim. Probe the
    // boundary itself and a short distance along the developed inward direction.
    let mut interior = areas.len();
    let mut boundary = Vec::with_capacity(d.len());
    for (k, (&q, &nu)) in d.iter().zip(&dev.nu).enumerate() {
        let s = sample(surface, q)?;
        boundary.push(s);
        let prev = get2(d, k + d.len() - 1);
        let next = get2(d, k + 1);
        let step = (q[0] - prev[0]).hypot(q[1] - prev[1]).min((q[0] - next[0]).hypot(q[1] - next[1])) * 0.25;
        for fraction in [0.25, 1.0] {
            let p = [q[0] + step * fraction * nu[0], q[1] + step * fraction * nu[1]];
            if inside_loop(p, d) {
                let b = sample(surface, p)?;
                check_turn(s, b)?;
                areas.push(b.area);
                interior += 1;
            }
        }
    }
    if interior == 0 {
        return Err(SplineError::Unsupported("the final patch's developed interior is too thin to sample".into()));
    }
    for k in 0..boundary.len() {
        if let (Some(&a), Some(&b)) = (boundary.get(k), boundary.get((k + 1) % boundary.len())) {
            check_turn(a, b)?;
        }
    }
    // Preserve the previous interior-area-collapse test, now also sampling near the trim.
    areas.sort_by(f64::total_cmp);
    let median = areas.get(areas.len() / 2).copied().unwrap_or(0.0);
    let smallest = areas.first().copied().unwrap_or(0.0);
    if !(smallest > 1e-3 * median) || boundary.iter().any(|s| !(s.area > 1e-3 * median)) {
        return Err(SplineError::Unsupported("the final patch pinches at or inside its boundary".into()));
    }

    // Only triangulate cells known to be away from the sampled trim. In particular do not
    // bridge a concave cutout, which would introduce spurious mesh intersections.
    let mut touched = vec![false; n * n];
    let index = |p: f64, k: usize| (((p - lo[k]) / extent[k] * n as f64).floor() as usize).min(n - 1);
    for (k, &a) in d.iter().enumerate() {
        let b = get2(d, k + 1);
        let [x0, y0] = [index(a[0].min(b[0]), 0), index(a[1].min(b[1]), 1)];
        let [x1, y1] = [index(a[0].max(b[0]), 0), index(a[1].max(b[1]), 1)];
        for y in y0..=y1 {
            for x in x0..=x1 {
                touched[y * n + x] = true;
            }
        }
    }
    let mut triangles = Vec::new();
    for j in 0..n {
        for i in 0..n {
            if touched[j * n + i] {
                continue;
            }
            let (Some(a), Some(b), Some(c), Some(d)) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)) else { continue };
            triangles.push(Triangle { cell: [i, j], points: [a.point, b.point, c.point] });
            triangles.push(Triangle { cell: [i, j], points: [a.point, c.point, d.point] });
        }
    }
    check_sampled_crossings(&triangles)
}

struct Triangle {
    cell: [usize; 2],
    points: [Vec3; 3],
}

/// Reuse the existing broad and narrow phase for nonlocal triangle crossings. Adjacent
/// parameter cells are excluded: shared edges and vertices are legitimate contact.
/// A sampled crossing is grounds for rejection, not a certified NURBS intersection.
fn check_sampled_crossings(triangles: &[Triangle]) -> SplineResult<()> {
    let boxes: Vec<Aabb3> = triangles.iter().map(|t| t.points.into_iter().collect()).collect();
    let bvh = Bvh::new(&boxes);
    let visits = Cell::new(0usize);
    let crossing = Cell::new(false);
    let nonfinite = Cell::new(false);
    for (i, a) in triangles.iter().enumerate() {
        let Some(bounds) = boxes.get(i) else { continue };
        bvh.visit(
            |b| !crossing.get() && !nonfinite.get() && visits.get() < MAX_PAIR_VISITS && bounds.meets(b),
            |j| {
                if crossing.get() || nonfinite.get() || visits.get() >= MAX_PAIR_VISITS {
                    return;
                }
                visits.set(visits.get() + 1);
                let j = j as usize;
                if j <= i {
                    return;
                }
                let (Some(b), Some(other)) = (triangles.get(j), boxes.get(j)) else { return };
                if (a.cell[0].abs_diff(b.cell[0]) <= 1 && a.cell[1].abs_diff(b.cell[1]) <= 1) || !bounds.meets(other) {
                    return;
                }
                let (gap, ..) = triangle_distance(&a.points, &b.points);
                if !gap.is_finite() {
                    nonfinite.set(true);
                } else if gap == 0.0 {
                    crossing.set(true);
                }
            },
        );
        if crossing.get() {
            return Err(SplineError::Unsupported("the final patch's sampled interior has a nonlocal self-intersection".into()));
        }
        if nonfinite.get() {
            return invalid("the patch intersection sample is not finite");
        }
        if visits.get() >= MAX_PAIR_VISITS {
            return Err(SplineError::TooLarge("general patch sampled intersection check exceeded its pair budget".into()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_an_interior_rank_loss_even_with_finite_points() {
        // S(u,v) = ((u-1/2)^2, v, 0); its derivative vanishes at u=1/2.
        let p = [0.25, -0.25, 0.25].map(|x| Vec3::new(x, 0.0, 0.0));
        let points: Vec<_> = p.into_iter().chain(p.map(|x| x + Vec3::Y)).collect();
        let s = NurbsSurface::new([2, 1], [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]], &points, &[1.0; 6]).unwrap();
        assert!(sample(&s, [0.25, 0.5]).is_ok());
        assert!(sample(&s, [0.5, 0.5]).is_err());
    }

    #[test]
    fn distinguishes_nonlocal_crossings_from_adjacent_contacts_and_separated_sheets() {
        let a = Triangle { cell: [0, 0], points: [Vec3::ZERO, Vec3::X * 4.0, Vec3::Y * 4.0] };
        let cross = [Vec3::new(1.0, 1.0, -1.0), Vec3::new(1.0, 1.0, 1.0), Vec3::new(2.0, 1.0, 1.0)];
        let b = Triangle { cell: [4, 4], points: cross.map(|p| p + Vec3::Z * 3.0) };
        assert!(check_sampled_crossings(&[a, b]).is_ok());
        let a = Triangle { cell: [0, 0], points: [Vec3::ZERO, Vec3::X * 4.0, Vec3::Y * 4.0] };
        let adjacent = Triangle { cell: [1, 0], points: [Vec3::X * 4.0, Vec3::Y * 4.0, (Vec3::X + Vec3::Y) * 4.0] };
        let b = Triangle { cell: [4, 4], points: cross };
        assert!(check_sampled_crossings(&[a, adjacent]).is_ok());
        let a = Triangle { cell: [0, 0], points: [Vec3::ZERO, Vec3::X * 4.0, Vec3::Y * 4.0] };
        assert!(check_sampled_crossings(&[a, b]).is_err());
    }
}
