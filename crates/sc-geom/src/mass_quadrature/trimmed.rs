//! Direct Gauss quadrature on explicitly authored, straight parameter-space trims.
//! The support is evaluated as a rational spline, never as a triangle mesh.

use super::{MAX_DEPTH, MAX_EVALUATIONS, W3, W5, X3, X5, budget_exceeded, invalid, surface_partials};
use crate::Vec3;
use crate::bspline::{HPoint, NurbsSurface, SplineResult};

const COMPONENTS: usize = 11;
const MAX_EDGES: usize = 256;
const MAX_CUTS: usize = 8192;
const MAX_CELLS: usize = 8192;
const MAX_PLAN_WORK: usize = 2_000_000;
type Values = [f64; COMPONENTS];
type Uv = [f64; 2];

/// Numerical moments of a trimmed NURBS face, with no display-mesh dependence.
///
/// The oriented area, signed volume contribution, and volume first moment change
/// sign when `forward` is false; area and its centroid do not. Volume and volume
/// centroid are meaningful only after summing contributions over a valid closed,
/// consistently oriented shell, using the same reference origin for every face.
/// This API does not certify shell topology or trim/support agreement.
#[derive(Clone, Copy, Debug)]
pub struct TrimmedSurfaceMass {
    pub area: f64,
    pub area_centroid: Vec3,
    /// First area moment relative to the supplied reference origin.
    pub area_moment: Vec3,
    pub oriented_area: Vec3,
    pub signed_volume_contribution: f64,
    /// First volume moment relative to the supplied reference origin.
    pub volume_moment: Vec3,
    /// Sum of local Gauss-rule differences, in normalized coordinates, ordered
    /// as area, area moment xyz, volume, volume moment xyz, oriented area xyz.
    /// These are numerical indicators, NOT certified geometric error bounds.
    pub normalized_error: [f64; 11],
    pub length_scale: f64,
    pub evaluations: usize,
}

#[derive(Clone, Copy)]
struct Segment {
    a: Uv,
    b: Uv,
}

impl Segment {
    fn at(self, v: f64) -> f64 {
        let t = (v - self.a[1]) / (self.b[1] - self.a[1]);
        (self.b[0] - self.a[0]).mul_add(t, self.a[0])
    }

    fn constant(u: f64, v: [f64; 2]) -> Self {
        Self { a: [u, v[0]], b: [u, v[1]] }
    }
}

#[derive(Clone, Copy)]
struct Cell {
    v: [f64; 2],
    left: Segment,
    right: Segment,
}

fn cross(a: Uv, b: Uv, c: Uv) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn within(p: Uv, a: Uv, b: Uv) -> bool {
    (0..2).all(|d| a[d].min(b[d]) <= p[d] && p[d] <= a[d].max(b[d]))
}

fn touches(a: Segment, b: Segment) -> bool {
    let x = cross(a.a, a.b, b.a);
    let y = cross(a.a, a.b, b.b);
    let z = cross(b.a, b.b, a.a);
    let w = cross(b.a, b.b, a.b);
    let opposite = |x: f64, y: f64| (x < 0.0 && y > 0.0) || (x > 0.0 && y < 0.0);
    (opposite(x, y) && opposite(z, w))
        || (x == 0.0 && within(b.a, a.a, a.b))
        || (y == 0.0 && within(b.b, a.a, a.b))
        || (z == 0.0 && within(a.a, b.a, b.b))
        || (w == 0.0 && within(a.b, b.a, b.b))
}

fn sorted_unique(xs: &mut Vec<f64>) {
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|a, b| *a == *b);
}

/// A periodic chart is admitted only when the spline is clamped at both ends
/// and has identical homogeneous boundary rows/columns. This is deliberately
/// stricter than a geometric seam proximity test.
fn closed_seam(s: &NurbsSurface, d: usize) -> bool {
    let [a, b] = s.domain()[d];
    let n = s.count()[d];
    let p = s.degree()[d];
    let knots = &s.knots()[d];
    if !knots.iter().take(p + 1).all(|&k| k == a) || !knots.iter().skip(n).all(|&k| k == b) {
        return false;
    }
    (0..s.count()[1 - d]).all(|i| {
        let (a, b) = if d == 0 { (s.point(0, i), s.point(n - 1, i)) } else { (s.point(i, 0), s.point(i, n - 1)) };
        a.x == b.x && a.y == b.y && a.z == b.z && a.w == b.w
    })
}

fn chart_lines(s: &NurbsSurface, d: usize, range: [f64; 2], periodic: bool) -> SplineResult<Vec<f64>> {
    let [a, b] = s.domain()[d];
    let period = b - a;
    if !period.is_finite() || period <= 0.0 || !((range[1] - range[0]).is_finite() && range[0] < range[1]) {
        return Err(invalid("invalid trimmed parameter chart"));
    }
    if periodic {
        if !closed_seam(s, d) || range[0] < a - period || range[1] > b + period || range[1] - range[0] > period {
            return Err(invalid("unverified periodic seam or trim spans more than one period"));
        }
    } else if range[0] < a || range[1] > b {
        return Err(invalid("trim outside the NURBS parameter domain"));
    }
    let mut lines = vec![range[0], range[1]];
    let shifts: &[f64] = if periodic { &[-1.0, 0.0, 1.0] } else { &[0.0] };
    for &shift in shifts {
        for &k in &s.knots()[d] {
            if (a..=b).contains(&k) {
                let x = k + shift * period;
                if x.is_finite() && range[0] < x && x < range[1] {
                    lines.push(x);
                    if lines.len() > MAX_CUTS {
                        return Err(budget_exceeded());
                    }
                }
            }
        }
    }
    sorted_unique(&mut lines);
    Ok(lines)
}

fn chart_cells(s: &NurbsSurface, loops: &[Vec<Uv>], periodic: [bool; 2], stop: &dyn Fn() -> bool) -> SplineResult<Vec<Cell>> {
    let mut count = 0usize;
    let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    for lp in loops {
        if stop() {
            return Err(invalid("trimmed quadrature cancelled"));
        }
        count = count.checked_add(lp.len()).filter(|&n| n <= MAX_EDGES).ok_or_else(budget_exceeded)?;
        if lp.len() < 3 {
            return Err(invalid("a trim loop requires at least three distinct vertices"));
        }
        for p in lp {
            if p.iter().any(|x| !x.is_finite()) {
                return Err(invalid("non-finite trim coordinate"));
            }
            for d in 0..2 {
                bounds[d][0] = bounds[d][0].min(p[d]);
                bounds[d][1] = bounds[d][1].max(p[d]);
            }
        }
    }
    if count == 0 || bounds.iter().any(|[a, b]| !((b - a).is_finite() && a < b)) {
        return Err(invalid("empty or degenerate trim"));
    }
    let us = chart_lines(s, 0, bounds[0], periodic[0])?;
    let mut vs = chart_lines(s, 1, bounds[1], periodic[1])?;
    // Test segment intersections in a local chart so tiny and large parameter
    // domains do not underflow/overflow orientation products.
    let normalize = |p: Uv| std::array::from_fn(|d| (p[d] - bounds[d][0]) / (bounds[d][1] - bounds[d][0]));
    let mut edges = Vec::with_capacity(count);
    let mut checks = Vec::with_capacity(count);
    let mut signed_loops = Vec::with_capacity(loops.len());
    for (li, lp) in loops.iter().enumerate() {
        let mut twice_area = 0.0;
        let anchor = normalize(lp[0]);
        for i in 0..lp.len() {
            let a = lp[i];
            let b = lp[(i + 1) % lp.len()];
            let c = lp[(i + 2) % lp.len()];
            let (na, nb, nc) = (normalize(a), normalize(b), normalize(c));
            if na == nb || (cross(na, nb, nc) == 0.0 && within(nc, na, nb)) {
                return Err(invalid("collapsed or backtracking trim edge"));
            }
            // Also reject a collinear reversal whose third point passes the first.
            if cross(na, nb, nc) == 0.0 && (na[0] - nb[0]) * (nc[0] - nb[0]) + (na[1] - nb[1]) * (nc[1] - nb[1]) > 0.0 {
                return Err(invalid("overlapping adjacent trim edges"));
            }
            twice_area += cross(anchor, na, nb);
            checks.push((li, i, lp.len(), Segment { a: na, b: nb }));
            edges.push(Segment { a, b });
            vs.push(a[1]);
            if vs.len() > MAX_CUTS {
                return Err(budget_exceeded());
            }
        }
        signed_loops.push(twice_area);
    }
    if signed_loops.iter().any(|a| !a.is_finite() || *a == 0.0) {
        return Err(invalid("zero-area trim loop"));
    }
    for (i, &(li, ei, n, a)) in checks.iter().enumerate() {
        for &(lj, ej, _, b) in &checks[i + 1..] {
            let adjacent = li == lj && ((ei + 1) % n == ej || (ej + 1) % n == ei);
            if !adjacent && touches(a, b) {
                return Err(invalid("intersecting, touching or self-intersecting trim loops"));
            }
        }
    }

    // At every intersection with a vertical knot line add a horizontal cut.
    // Between cuts each horizontal trim interval clips to one fixed pair of
    // affine boundaries in every knot cell. No sampled polygon or tessellation.
    for e in &edges {
        if e.a[1] == e.b[1] || e.a[0] == e.b[0] {
            continue;
        }
        for &u in &us {
            if e.a[0].min(e.b[0]) < u && u < e.a[0].max(e.b[0]) {
                let t = (u - e.a[0]) / (e.b[0] - e.a[0]);
                let v = (e.b[1] - e.a[1]).mul_add(t, e.a[1]);
                if !(e.a[1].min(e.b[1]) < v && v < e.a[1].max(e.b[1])) {
                    return Err(invalid("trim/knot crossing below parameter precision"));
                }
                vs.push(v);
                if vs.len() > MAX_CUTS {
                    return Err(budget_exceeded());
                }
            }
        }
    }
    sorted_unique(&mut vs);
    let mut cells = Vec::new();
    let mut work = 0usize;
    for band in vs.windows(2) {
        if stop() {
            return Err(invalid("trimmed quadrature cancelled"));
        }
        let v = [band[0], band[1]];
        let m = v[0] + (v[1] - v[0]) * 0.5;
        if !(v[0] < m && m < v[1]) {
            return Err(invalid("trim band below parameter precision"));
        }
        work += edges.len();
        if work > MAX_PLAN_WORK {
            return Err(budget_exceeded());
        }
        let mut active: Vec<_> = edges.iter().copied().filter(|e| e.a[1].min(e.b[1]) < m && m < e.a[1].max(e.b[1])).map(|e| (e.at(m), e)).collect();
        active.sort_by(|a, b| a.0.total_cmp(&b.0));
        if active.len() % 2 != 0 || active.iter().any(|(u, _)| !u.is_finite()) || active.windows(2).any(|w| w[0].0 >= w[1].0) {
            return Err(invalid("ambiguous trim crossing order"));
        }
        for pair in active.as_chunks::<2>().0 {
            work += us.len();
            if work > MAX_PLAN_WORK {
                return Err(budget_exceeded());
            }
            let (lo, hi) = (pair[0], pair[1]);
            for knot in us.windows(2) {
                if lo.0.max(knot[0]) >= hi.0.min(knot[1]) {
                    continue;
                }
                let left = if lo.0 >= knot[0] { lo.1 } else { Segment::constant(knot[0], v) };
                let right = if hi.0 <= knot[1] { hi.1 } else { Segment::constant(knot[1], v) };
                // A crossing lost to rounding must not silently change the region.
                for endpoint in v {
                    let l = left.at(endpoint);
                    let r = right.at(endpoint);
                    let eps = 16.0 * f64::EPSILON * (knot[0].abs().max(knot[1].abs()).max((knot[1] - knot[0]).abs()));
                    if !(l.is_finite() && r.is_finite() && l <= r + eps && l >= knot[0] - eps && r <= knot[1] + eps) {
                        return Err(invalid("inconsistent trimmed knot cell"));
                    }
                }
                cells.push(Cell { v, left, right });
                if cells.len() > MAX_CELLS {
                    return Err(budget_exceeded());
                }
            }
        }
    }
    if cells.is_empty() {
        return Err(invalid("trim has no interior"));
    }
    Ok(cells)
}

#[derive(Clone, Copy, Default)]
struct Sum {
    value: Values,
    correction: Values,
}

impl Sum {
    fn add(&mut self, x: Values) {
        for ((sum, correction), x) in self.value.iter_mut().zip(&mut self.correction).zip(x) {
            let next = *sum + x;
            *correction += if sum.abs() >= x.abs() { (*sum - next) + x } else { (x - next) + *sum };
            *sum = next;
        }
    }

    fn total(self) -> Values {
        std::array::from_fn(|i| self.value[i] + self.correction[i])
    }
}

fn normalize_surface(s: &NurbsSurface, origin: Vec3) -> SplineResult<(NurbsSurface, f64)> {
    if !origin.is_finite() {
        return Err(invalid("non-finite quadrature origin"));
    }
    let mut scale = 0.0_f64;
    let mut max_weight = 0.0_f64;
    let mut min_weight = f64::INFINITY;
    for h in s.homogeneous() {
        let p = Vec3::new((-origin.x).mul_add(h.w, h.x) / h.w, (-origin.y).mul_add(h.w, h.y) / h.w, (-origin.z).mul_add(h.w, h.z) / h.w);
        if !p.is_finite() {
            return Err(invalid("non-finite local control point"));
        }
        scale = scale.max(p.x.abs()).max(p.y.abs()).max(p.z.abs());
        max_weight = max_weight.max(h.w);
        min_weight = min_weight.min(h.w);
    }
    // Very narrow rational boundary layers can fool two finite quadrature
    // rules. Decline extreme weights rather than implying a reliable answer.
    if !(scale > 0.0 && min_weight / max_weight >= 1e-4) {
        return Err(invalid("degenerate support or unresolved extreme rational weights"));
    }
    let ctrl = s
        .homogeneous()
        .iter()
        .map(|h| {
            let w = h.w / max_weight;
            let x = (-origin.x).mul_add(h.w, h.x) / max_weight / scale;
            let y = (-origin.y).mul_add(h.w, h.y) / max_weight / scale;
            let z = (-origin.z).mul_add(h.w, h.z) / max_weight / scale;
            HPoint { x, y, z, w }
        })
        .collect();
    Ok((NurbsSurface::from_homogeneous(s.degree(), s.knots().clone(), ctrl)?, scale))
}

struct Integrator<'a> {
    surface: &'a NurbsSurface,
    periodic: [bool; 2],
    forward: bool,
    stop: &'a dyn Fn() -> bool,
    evaluations: usize,
}

impl Integrator<'_> {
    fn wrap(&self, x: f64, d: usize) -> f64 {
        let [a, b] = self.surface.domain()[d];
        if self.periodic[d] && x < a {
            x + (b - a)
        } else if self.periodic[d] && x > b {
            x - (b - a)
        } else {
            x
        }
    }

    fn rule<const N: usize>(&mut self, cell: Cell, rect: [[f64; 2]; 2], x: &[f64; N], w: &[f64; N]) -> SplineResult<Values> {
        let [[ta, tb], [va, vb]] = rect;
        let ht = (tb - ta) * 0.5;
        let hv = (vb - va) * 0.5;
        let mut out = Sum::default();
        for (&xv, &wv) in x.iter().zip(w) {
            let v = hv.mul_add(xv + 1.0, va);
            let (a, b) = (cell.left.at(v), cell.right.at(v));
            if !(va < v && v < vb && a < b && (b - a).is_finite()) {
                return Err(invalid("collapsed trimmed quadrature cell"));
            }
            for (&xt, &wt) in x.iter().zip(w) {
                if (self.stop)() {
                    return Err(invalid("trimmed quadrature cancelled"));
                }
                if self.evaluations >= MAX_EVALUATIONS {
                    return Err(budget_exceeded());
                }
                self.evaluations += 1;
                let t = ht.mul_add(xt + 1.0, ta);
                let u = (b - a).mul_add(t, a);
                if !(ta < t && t < tb && a < u && u < b) {
                    return Err(invalid("trimmed quadrature below parameter precision"));
                }
                let (u, v) = (self.wrap(u, 0), self.wrap(v, 1));
                let p = self.surface.eval(u, v)?;
                let (du, dv) = surface_partials(self.surface, u, v)?;
                // u = left(v) + t * width(v). The extra v derivative is
                // parallel to Su and cancels from the cross product.
                let n = (du * ((b - a) * ht)).cross(dv * hv) * (wt * wv);
                let area = n.x.hypot(n.y).hypot(n.z);
                let n = if self.forward { n } else { -n };
                let flux = p.dot(n);
                let value =
                    [area, p.x * area, p.y * area, p.z * area, flux / 3.0, p.x * flux / 4.0, p.y * flux / 4.0, p.z * flux / 4.0, n.x, n.y, n.z];
                if value.iter().any(|v| !v.is_finite()) {
                    return Err(invalid("non-finite trimmed surface moment"));
                }
                out.add(value);
            }
        }
        let result = out.total();
        if result.iter().any(|v| !v.is_finite()) {
            return Err(invalid("non-finite quadrature sum"));
        }
        Ok(result)
    }

    fn integrate(&mut self, cells: &[Cell], abs: f64, rel: f64) -> SplineResult<(Values, Values)> {
        let mut total = Sum::default();
        let mut errors = Sum::default();
        let tol = abs / cells.len() as f64;
        for &cell in cells {
            let mut stack = vec![([[0.0, 1.0], cell.v], tol, 0_u8)];
            while let Some((rect, tol, depth)) = stack.pop() {
                let low = self.rule(cell, rect, &X3, &W3)?;
                let high = self.rule(cell, rect, &X5, &W5)?;
                let error: Values = std::array::from_fn(|i| (high[i] - low[i]).abs());
                // Only area is nonnegative over every cell. Signed components
                // can cancel across cells; reserve their absolute error budget
                // locally instead of accepting a misleading relative error.
                if error[0] <= tol + rel * high[0].abs() && error[1..].iter().all(|&e| e <= tol) {
                    total.add(high);
                    errors.add(error);
                } else {
                    let [[a, b], [c, d]] = rect;
                    let m = a + (b - a) * 0.5;
                    let n = c + (d - c) * 0.5;
                    if depth == MAX_DEPTH || !(a < m && m < b && c < n && n < d) || tol * 0.25 == 0.0 {
                        return Err(budget_exceeded());
                    }
                    for t in [[a, m], [m, b]] {
                        for v in [[c, n], [n, d]] {
                            stack.push(([t, v], tol * 0.25, depth + 1));
                        }
                    }
                }
            }
        }
        let (total, errors) = (total.total(), errors.total());
        // The global test is necessary when signed flux/moments cancel.
        if total.iter().zip(errors).any(|(&v, e)| !v.is_finite() || !e.is_finite() || e > abs + rel * v.abs()) {
            return Err(invalid("trimmed moment error target not resolved after cancellation"));
        }
        Ok((total, errors))
    }
}

/// Integrate an exact polygonal domain in the native parameters of a rational
/// spline. Loops contain distinct vertices (implicit final closing segment),
/// use even/odd fill independent of winding, and must not touch/intersect.
/// Straight segments are the authored UV boundary, NOT samples of a curved
/// 3D edge. For periodic directions use a single unwrapped chart spanning at
/// most one period; only identical homogeneous clamped seams are admitted.
///
/// Absolute tolerance applies to every normalized moment component, where
/// the support is translated by `origin` and scaled by the largest local
/// Cartesian control coordinate. Relative tolerance is dimensionless. Choose
/// the same nearby origin for all faces when summing solid contributions.
/// Signed moments use the absolute target locally to remain safe under cancellation.
/// This is adaptive numerical estimation, not a proof of error or validity.
/// Unsupported trim curves, topology, extreme weights and nonconvergence
/// must not be treated as exact success or silently replaced by a mesh.
pub fn trimmed_surface_mass(
    s: &NurbsSurface,
    loops: &[Vec<[f64; 2]>],
    periodic: [bool; 2],
    forward: bool,
    origin: Vec3,
    absolute_tol: f64,
    relative_tol: f64,
    stop: &dyn Fn() -> bool,
) -> SplineResult<TrimmedSurfaceMass> {
    if !absolute_tol.is_finite() || absolute_tol <= 0.0 || !relative_tol.is_finite() || !(0.0..=1.0).contains(&relative_tol) {
        return Err(invalid("invalid trimmed quadrature tolerance"));
    }
    if stop() {
        return Err(invalid("trimmed quadrature cancelled"));
    }
    let cells = chart_cells(s, loops, periodic, stop)?;
    let (surface, scale) = normalize_surface(s, origin)?;
    let mut integrator = Integrator { surface: &surface, periodic, forward, stop, evaluations: 0 };
    let (v, normalized_error) = integrator.integrate(&cells, absolute_tol, relative_tol)?;
    if !(v[0] > 0.0) {
        return Err(invalid("zero trimmed surface area"));
    }
    let area = v[0] * scale.powi(2);
    let area_moment = Vec3::new(v[1], v[2], v[3]) * scale.powi(3);
    let area_centroid = origin + Vec3::new(v[1] / v[0], v[2] / v[0], v[3] / v[0]) * scale;
    let signed_volume_contribution = v[4] * scale.powi(3);
    let volume_moment = Vec3::new(v[5], v[6], v[7]) * scale.powi(4);
    let oriented_area = Vec3::new(v[8], v[9], v[10]) * scale.powi(2);
    if !(area.is_finite()
        && area > 0.0
        && area_centroid.is_finite()
        && area_moment.is_finite()
        && signed_volume_contribution.is_finite()
        && volume_moment.is_finite()
        && oriented_area.is_finite())
    {
        return Err(invalid("trimmed surface moments outside representable range"));
    }
    Ok(TrimmedSurfaceMass {
        area,
        area_centroid,
        area_moment,
        oriented_area,
        signed_volume_contribution,
        volume_moment,
        normalized_error,
        length_scale: scale,
        evaluations: integrator.evaluations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4};

    fn knots() -> Vec<f64> {
        vec![0.0, 0.0, 1.0, 1.0]
    }

    fn rect(a: f64, b: f64, c: f64, d: f64) -> Vec<Uv> {
        vec![[a, c], [b, c], [b, d], [a, d]]
    }

    fn plane(o: Vec3, u: Vec3, v: Vec3) -> SplineResult<NurbsSurface> {
        NurbsSurface::new([1, 1], [knots(), knots()], &[o, o + u, o + v, o + u + v], &[1.0; 4])
    }

    fn measure(s: &NurbsSurface, loops: &[Vec<Uv>], origin: Vec3) -> SplineResult<TrimmedSurfaceMass> {
        trimmed_surface_mass(s, loops, [false; 2], true, origin, 1e-11, 1e-9, &|| false)
    }

    #[test]
    fn hole_order_and_winding_do_not_change_area_or_centroid() -> SplineResult<()> {
        let o = Vec3::new(20.0, -10.0, 2.0);
        let s = plane(o, Vec3::X * 3.0, Vec3::Y * 4.0)?;
        let outer = rect(0.0, 1.0, 0.0, 1.0);
        let mut hole = rect(0.25, 0.75, 0.25, 0.5);
        let want = o + Vec3::new(1.5, (24.0 - 2.25) / 10.5, 0.0);
        for loops in [vec![outer.clone(), hole.clone()], {
            hole.reverse();
            vec![hole, outer]
        }] {
            let m = measure(&s, &loops, o)?;
            assert!((m.area - 10.5).abs() < 1e-10);
            assert!(m.area_centroid.dist(want) < 1e-10);
            assert!(m.oriented_area.dist(Vec3::Z * 10.5) < 1e-10);
            let flipped = trimmed_surface_mass(&s, &loops, [false; 2], false, o, 1e-11, 1e-9, &|| false)?;
            assert!(flipped.oriented_area.dist(-m.oriented_area) < 1e-10);
            assert!((flipped.area - m.area).abs() < 1e-10);
        }
        Ok(())
    }

    #[test]
    fn slanted_trim_crosses_knot_and_retains_triangle_area() -> SplineResult<()> {
        let s = plane(Vec3::ZERO, Vec3::X * 3.0, Vec3::Y * 4.0)?.insert_knot(crate::bspline::Dir::S, 0.3)?;
        let m = measure(&s, &[vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]], Vec3::ZERO)?;
        assert!((m.area - 6.0).abs() < 1e-10);
        assert!(m.area_centroid.dist(Vec3::new(1.0, 4.0 / 3.0, 0.0)) < 1e-10);
        Ok(())
    }

    #[test]
    fn rational_cylinder_partial_area_and_centroid() -> SplineResult<()> {
        let (r, h) = (3.0, 5.0);
        let s = NurbsSurface::new(
            [2, 1],
            [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], knots()],
            &[Vec3::new(r, 0.0, 0.0), Vec3::new(r, r, 0.0), Vec3::new(0.0, r, 0.0), Vec3::new(r, 0.0, h), Vec3::new(r, r, h), Vec3::new(0.0, r, h)],
            &[1.0, FRAC_1_SQRT_2, 1.0, 1.0, FRAC_1_SQRT_2, 1.0],
        )?;
        let m = measure(&s, &[rect(0.0, 0.5, 0.25, 0.75)], Vec3::ZERO)?;
        let angle = FRAC_PI_4;
        assert!((m.area - r * h * 0.5 * angle).abs() < 1e-8);
        assert!(m.area_centroid.dist(Vec3::new(r * angle.sin() / angle, r * (1.0 - angle.cos()) / angle, h * 0.5)) < 1e-8);
        Ok(())
    }

    #[test]
    fn periodic_trim_across_a_closed_rational_seam() -> SplineResult<()> {
        let (r, h) = (2.0, 3.0);
        let xy = [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [-1.0, 1.0], [-1.0, 0.0], [-1.0, -1.0], [0.0, -1.0], [1.0, -1.0], [1.0, 0.0]];
        let mut p = Vec::new();
        let mut w = Vec::new();
        for z in [0.0, h] {
            for (i, &[x, y]) in xy.iter().enumerate() {
                p.push(Vec3::new(r * x, r * y, z));
                w.push(if i % 2 == 0 { 1.0 } else { FRAC_1_SQRT_2 });
            }
        }
        let s = NurbsSurface::new([2, 1], [vec![0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0], knots()], &p, &w)?;
        let loops = [rect(-0.125, 0.125, 0.0, 1.0)];
        let m = trimmed_surface_mass(&s, &loops, [true, false], true, Vec3::ZERO, 1e-11, 1e-9, &|| false)?;
        assert!((m.area - r * h * FRAC_PI_2).abs() < 1e-8);
        assert!(m.area_centroid.dist(Vec3::new(r * 2.0_f64.sqrt() / FRAC_PI_2, 0.0, h * 0.5)) < 1e-8);
        assert!(measure(&s, &loops, Vec3::ZERO).is_err());
        Ok(())
    }

    #[test]
    fn closed_box_divergence_moments() -> SplineResult<()> {
        let o = Vec3::new(1.0, 2.0, 3.0);
        let (x, y, z) = (Vec3::X * 2.0, Vec3::Y * 3.0, Vec3::Z * 4.0);
        let faces = [(o, y, x), (o + z, x, y), (o, x, z), (o + y, z, x), (o, z, y), (o + x, y, z)];
        let mut volume = 0.0;
        let mut moment = Vec3::ZERO;
        let mut normals = Vec3::ZERO;
        let mut area = 0.0;
        for (p, u, v) in faces {
            let m = measure(&plane(p, u, v)?, &[rect(0.0, 1.0, 0.0, 1.0)], o)?;
            volume += m.signed_volume_contribution;
            moment += m.volume_moment;
            normals += m.oriented_area;
            area += m.area;
        }
        assert!((volume - 24.0).abs() < 1e-10);
        assert!((area - 52.0).abs() < 1e-10);
        assert!(normals.len() < 1e-10);
        assert!((o + moment / volume).dist(o + (x + y + z) * 0.5) < 1e-10);
        Ok(())
    }

    #[test]
    fn seeded_rectangular_holes_and_microscopic_translated_patches() -> SplineResult<()> {
        let mut seed = 0x6e6f646573_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((seed >> 32) as u32) as f64 / (u32::MAX as f64)
        };
        for k in 0..64 {
            let side = if k % 2 == 0 { 2.0_f64.powi(-20) } else { 2.0_f64.powi(5) };
            let origin = Vec3::new(16.0, -8.0, 4.0);
            let s = plane(origin, Vec3::X * side, Vec3::Y * side)?;
            let (a, b, c, d) = (0.1 + 0.2 * next(), 0.6 + 0.2 * next(), 0.1 + 0.2 * next(), 0.6 + 0.2 * next());
            let hole = (b - a) * (d - c);
            let m = measure(&s, &[rect(0.0, 1.0, 0.0, 1.0), rect(a, b, c, d)], origin)?;
            let expected = side * side * (1.0 - hole);
            assert!((m.area - expected).abs() < expected * 1e-9);
            let cx = (0.5 - hole * (a + b) * 0.5) / (1.0 - hole);
            let cy = (0.5 - hole * (c + d) * 0.5) / (1.0 - hole);
            assert!(m.area_centroid.dist(origin + Vec3::new(cx, cy, 0.0) * side) < side * 1e-8 + 1e-14);
        }
        Ok(())
    }

    #[test]
    fn sharply_curved_parabolic_patch_and_knot_refinement() -> SplineResult<()> {
        let k = 50.0;
        let s = NurbsSurface::new(
            [2, 1],
            [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], knots()],
            &[Vec3::ZERO, Vec3::X * 0.5, Vec3::new(1.0, 0.0, k), Vec3::Y, Vec3::new(0.5, 1.0, 0.0), Vec3::new(1.0, 1.0, k)],
            &[1.0; 6],
        )?;
        let primitive = |u: f64| {
            let t = 2.0 * k * u;
            0.5 * (u * 1.0_f64.hypot(t) + t.asinh() / (2.0 * k))
        };
        let expected = 0.6 * (primitive(0.4) - primitive(0.0));
        let loops = [rect(0.0, 0.4, 0.2, 0.8)];
        let a = measure(&s, &loops, Vec3::ZERO)?;
        let split = s.insert_knot(crate::bspline::Dir::S, 0.07)?;
        let b = measure(&split, &loops, Vec3::ZERO)?;
        assert!((a.area - expected).abs() < 1e-7, "{a:?}");
        assert!((b.area - expected).abs() < 1e-7, "{b:?}");
        assert!(a.area_centroid.dist(b.area_centroid) < 1e-6);
        Ok(())
    }

    #[test]
    fn invalid_loops_periodicity_and_cancellation_are_explicit_errors() -> SplineResult<()> {
        let s = plane(Vec3::ZERO, Vec3::X, Vec3::Y)?;
        let full = rect(0.0, 1.0, 0.0, 1.0);
        assert!(measure(&s, &[vec![[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]]], Vec3::ZERO).is_err());
        assert!(measure(&s, &[full.clone(), rect(0.0, 0.2, 0.3, 0.5)], Vec3::ZERO).is_err());
        assert!(trimmed_surface_mass(&s, std::slice::from_ref(&full), [true, false], true, Vec3::ZERO, 1e-11, 1e-9, &|| false).is_err());
        assert!(trimmed_surface_mass(&s, &[full], [false; 2], true, Vec3::ZERO, 1e-11, 1e-9, &|| true).is_err());
        Ok(())
    }
}
