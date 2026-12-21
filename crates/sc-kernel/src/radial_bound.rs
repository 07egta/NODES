//! Draft, not wired into Boolean. Arithmetic for a proof over raw native
//! quadratic Bézier controls. Stock recognition and all-surface coverage
//! must be established by the caller before judging a Boolean candidate.
#[derive(Clone, Copy, Debug)]
struct Range {
    lo: f64,
    hi: f64,
}

impl Range {
    fn new(lo: f64, hi: f64) -> Option<Self> {
        (lo.is_finite() && hi.is_finite() && lo <= hi).then_some(Self { lo, hi })
    }

    fn point(p: f64) -> Option<Self> {
        Self::new(p, p)
    }

    fn add(self, rhs: Self) -> Option<Self> {
        Self::new((self.lo + rhs.lo).next_down(), (self.hi + rhs.hi).next_up())
    }

    fn sub(self, rhs: Self) -> Option<Self> {
        Self::new((self.lo - rhs.hi).next_down(), (self.hi - rhs.lo).next_up())
    }

    fn mul(self, rhs: Self) -> Option<Self> {
        let products = [self.lo * rhs.lo, self.lo * rhs.hi, self.hi * rhs.lo, self.hi * rhs.hi];
        if products.iter().any(|p| !p.is_finite()) {
            return None;
        }
        Self::new(products.into_iter().fold(f64::INFINITY, f64::min).next_down(), products.into_iter().fold(f64::NEG_INFINITY, f64::max).next_up())
    }

    fn div_positive(self, denominator: Self) -> Option<Self> {
        if denominator.lo <= 0. {
            return None;
        }
        self.mul(Self::new((1. / denominator.hi).next_down(), (1. / denominator.lo).next_up())?)
    }

    fn square(self) -> Option<Self> {
        let a = self.lo * self.lo;
        let b = self.hi * self.hi;
        let lo = if self.lo <= 0. && self.hi >= 0. { 0. } else { a.min(b).next_down().max(0.) };
        Self::new(lo, a.max(b).next_up())
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RadialReference {
    center: [Range; 2],
    reference_sq: Range,
}

impl RadialReference {
    pub(crate) fn from_opposite_vertices(a: [f64; 2], b: [f64; 2]) -> Option<Self> {
        let half = Range::point(0.5)?;
        let mid = |x, y| Range::point(x)?.add(Range::point(y)?)?.mul(half);
        let center = [mid(a[0], b[0])?, mid(a[1], b[1])?];
        let reference_sq = Self::distance_squared(center, a)?;
        (reference_sq.lo > 0.).then_some(Self { center, reference_sq })
    }

    fn distance_squared(center: [Range; 2], point: [f64; 2]) -> Option<Range> {
        Self::distance_squared_enclosure(center, [Range::point(point[0])?, Range::point(point[1])?])
    }

    fn distance_squared_enclosure(center: [Range; 2], point: [Range; 2]) -> Option<Range> {
        point[0].sub(center[0])?.square()?.add(point[1].sub(center[1])?.square()?)
    }

    /// Bound an exact raw 3-pole homogeneous quadratic Bézier span, not
    /// control points derived by an unbounded approximate conversion.
    pub(crate) fn span_radius_sq_upper(self, poles: [[f64; 3]; 3]) -> Option<f64> {
        let mut xy = [[Range::point(0.)?; 3]; 2];
        let mut w = [Range::point(0.)?; 3];
        for (i, [x, y, weight]) in poles.into_iter().enumerate() {
            if weight <= 0. {
                return None;
            }
            w[i] = Range::point(weight)?;
            xy[0][i] = Range::point(x)?.sub(self.center[0].mul(w[i])?)?;
            xy[1][i] = Range::point(y)?.sub(self.center[1].mul(w[i])?)?;
        }
        let lower_w = w.iter().map(|v| v.lo).fold(f64::INFINITY, f64::min);
        let upper_w = w.iter().map(|v| v.hi).fold(0., f64::max);
        let denominator = Range::new(lower_w, upper_w)?.square()?;
        let quadratic = [1., 2., 1.];
        let quartic = [1., 4., 6., 4., 1.];
        let mut residual_upper = f64::NEG_INFINITY;
        let mut residual_lower = f64::INFINITY;
        for (k, d) in quartic.into_iter().enumerate() {
            let mut coefficient = Range::point(0.)?;
            for i in 0..=2 {
                let Some(j) = k.checked_sub(i).filter(|j| *j <= 2) else {
                    continue;
                };
                let scale = Range::point(quadratic[i] * quadratic[j])?.div_positive(Range::point(d)?)?;
                let radial = xy[0][i].mul(xy[0][j])?.add(xy[1][i].mul(xy[1][j])?)?;
                let reference = self.reference_sq.mul(w[i])?.mul(w[j])?;
                coefficient = coefficient.add(radial.sub(reference)?.mul(scale)?)?;
            }
            residual_upper = residual_upper.max(coefficient.hi);
            residual_lower = residual_lower.min(coefficient.lo);
        }
        self.reference_sq.add(Range::new(residual_lower, residual_upper)?.div_positive(denominator)?).map(|r| r.hi)
    }

    /// Sound only after all live stock boundary surfaces are covered by
    /// `stock_radius_sq_upper`. Equal, ambiguous and unsupported all return false.
    pub(crate) fn vertex_proves_outside(self, point: [f64; 2], stock_radius_sq_upper: f64) -> bool {
        stock_radius_sq_upper.is_finite()
            && stock_radius_sq_upper > 0.
            && Self::distance_squared(self.center, point).is_some_and(|r| r.lo > stock_radius_sq_upper)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_quarter_bound_and_near_tangent_endpoint() {
        let c = [65536., -32768.];
        let a = [c[0] + 10., c[1]];
        let b = [c[0] - 10., c[1]];
        let reference = RadialReference::from_opposite_vertices(a, b).unwrap();
        let quarter = [[a[0], a[1], 1.], [(c[0] + 10.) * 0.5, (c[1] + 10.) * 0.5, 0.5], [c[0] * 0.5, (c[1] + 10.) * 0.5, 0.5]];
        let bound = reference.span_radius_sq_upper(quarter).unwrap();
        assert!((100.0..100.000_001).contains(&bound), "{bound}");
        assert!(!reference.vertex_proves_outside(a, bound));
        assert!(!reference.vertex_proves_outside([a[0] - 2_f64.powi(-18), a[1]], bound));
        assert!(reference.vertex_proves_outside([a[0] + 2_f64.powi(-18), a[1]], bound));
        let mut nonpositive = quarter;
        nonpositive[1][2] = 0.;
        assert!(reference.span_radius_sq_upper(nonpositive).is_none());
    }
}

// Source-only bridge draft for the native kernel. The narrow gate intentionally
// declines face types and raw knot layouts it cannot prove.
const CIRC: [f64; 8] = [0., 0., 0., 0.5, 0.5, 1., 1., 1.];
const AXIAL: [f64; 4] = [0., 0., 1., 1.];
const PARTS: [[usize; 3]; 2] = [[0, 1, 2], [2, 3, 4]];

type Pole = [f64; 3];
use crate::Body;
use truck_modeling as mt;

fn xyw(p: mt::Vector4) -> Option<Pole> {
    (p.x.is_finite() && p.y.is_finite() && p.z.is_finite() && p.w.is_finite() && p.w > 0.).then_some([p.x, p.y, p.w])
}

fn cap_poles(curve: &mt::Curve) -> Option<[Pole; 5]> {
    let mt::Curve::NurbsCurve(curve) = curve else {
        return None;
    };
    let raw = curve.non_rationalized();
    let [a, b, c, d, e] = raw.control_points().as_slice() else {
        return None;
    };
    let knots: &[f64] = raw.knot_vec().as_ref();
    if knots != CIRC {
        return None;
    }
    Some([xyw(*a)?, xyw(*b)?, xyw(*c)?, xyw(*d)?, xyw(*e)?])
}

fn wall_layers(ku: &[f64], kv: &[f64], points: &[Vec<mt::Vector4>]) -> Option<[[Pole; 5]; 2]> {
    let mut layers = [[[0.; 3]; 5]; 2];
    if ku == CIRC && kv == AXIAL {
        if points.len() != 5 || points.iter().any(|row| row.len() != 2) {
            return None;
        }
        for (i, row) in points.iter().enumerate() {
            for (layer, p) in layers.iter_mut().zip(row) {
                layer[i] = xyw(*p)?;
            }
        }
    } else if ku == AXIAL && kv == CIRC {
        if points.len() != 2 || points.iter().any(|row| row.len() != 5) {
            return None;
        }
        for (layer, row) in layers.iter_mut().zip(points) {
            for (slot, p) in layer.iter_mut().zip(row) {
                *slot = xyw(*p)?;
            }
        }
    } else {
        return None;
    }
    // Only the primitive axial positive-W basis of this narrow fast proof.
    // The two XY layers need not be identical: for each circumferential
    // parameter the wall's projected point is a convex combination of them,
    // because the axial linear basis is nonnegative and both layer W > 0.
    (layers.iter().all(|p| p.map(|v| v[2]) == [1., 0.5, 0.5, 0.5, 1.])).then_some(layers)
}

fn curve_endpoints(curve: &mt::Curve) -> Option<[[Range; 3]; 2]> {
    let point3 = |p: mt::Point3| Some([Range::point(p.x)?, Range::point(p.y)?, Range::point(p.z)?]);
    match curve {
        mt::Curve::Line(l) => Some([point3(l.0)?, point3(l.1)?]),
        mt::Curve::NurbsCurve(curve) => {
            let raw = curve.non_rationalized();
            let poles = raw.control_points();
            let knots = raw.knot_vec().as_ref();
            if poles.len() < 2 || poles.len() > 256 {
                return None;
            }
            let order = knots.len().checked_sub(poles.len())?;
            let start = *knots.first()?;
            let end = *knots.last()?;
            if order < 2
                || order > poles.len()
                || !start.is_finite()
                || !end.is_finite()
                || start >= end
                || !knots[..order].iter().all(|&u| u == start)
                || !knots[knots.len() - order..].iter().all(|&u| u == end)
                || knots.get(order).is_none_or(|&u| u <= start)
                || knots.get(knots.len() - order - 1).is_none_or(|&u| u >= end)
                || !knots.windows(2).all(|w| w[0] <= w[1])
            {
                return None;
            }
            let project = |p: mt::Vector4| -> Option<[Range; 3]> {
                let w = Range::point(p.w)?;
                Some([Range::point(p.x)?.div_positive(w)?, Range::point(p.y)?.div_positive(w)?, Range::point(p.z)?.div_positive(w)?])
            };
            Some([project(*poles.first()?)?, project(*poles.last()?)?])
        }
        _ => None,
    }
}

fn vertex_agrees(endpoint: [Range; 3], vertex: mt::Point3) -> bool {
    // A topology identity, or the much wider arrangement snap corridor,
    // cannot by itself prove the trim reaches an exterior vertex.
    endpoint
        .into_iter()
        .zip([vertex.x, vertex.y, vertex.z])
        .all(|(position, scalar)| Range::point(scalar).and_then(|p| position.sub(p)).is_some_and(|r| r.lo >= -1.0e-8 && r.hi <= 1.0e-8))
}

#[derive(Debug)]
pub(crate) struct StockEnvelope {
    reference: RadialReference,
    upper_sq: f64,
    cap_levels: [f64; 2],
}

impl StockEnvelope {
    fn add_point(&mut self, point: mt::Point3) -> Option<()> {
        if !point.z.is_finite() {
            return None;
        }
        let bound = RadialReference::distance_squared(self.reference.center, [point.x, point.y])?;
        self.upper_sq = self.upper_sq.max(bound.hi);
        Some(())
    }

    fn add_curve(&mut self, curve: [Pole; 5]) -> Option<()> {
        for part in PARTS {
            let upper = self.reference.span_radius_sq_upper(part.map(|i| curve[i]))?;
            self.upper_sq = self.upper_sq.max(upper);
        }
        Some(())
    }

    /// Prove a projected disk containing the entire bounded material. The
    /// disk is not asserted to be the stock's actual boundary or empty space.
    /// Every face support/trim is considered, including warped wall layers.
    pub(crate) fn from_small_native_stock(stock: &Body) -> Option<Self> {
        let shells = stock.solid.boundaries();
        if shells.len() != 1 {
            return None;
        }
        let shell = &shells[0];
        if stock.is_mesh() || shell.len() != 4 {
            return None;
        }
        // Bound native traversal before asking Truck for shell incidence.
        // absolute_boundaries borrows wires without orienting/cloning them.
        for face in stock.solid.face_iter() {
            let wires = face.absolute_boundaries();
            if wires.len() != 1 || !(2..=4).contains(&wires[0].len()) {
                return None;
            }
        }
        if !crate::boolean_checked::has_closed_native_shells(stock) {
            return None;
        }
        let mut faces = stock.solid.face_iter();
        let cap = faces.find(|f| matches!(f.surface(), mt::Surface::Plane(_)))?;
        let seed = cap.edge_iter().next()?;
        cap_poles(&seed.curve())?;
        let a = seed.absolute_front().point();
        let b = seed.absolute_back().point();
        let reference = RadialReference::from_opposite_vertices([a.x, a.y], [b.x, b.y])?;
        let mut out = Self { reference, upper_sq: 0., cap_levels: [0.; 2] };
        let (mut caps, mut walls) = (0, 0);
        for face in stock.solid.face_iter() {
            match face.surface() {
                mt::Surface::Plane(support) => {
                    // Only finite, bounded native XY caps. The disk is convex,
                    // thus any bounded planar trim fill lies within its
                    // boundary's convex hull, regardless of loop orientation.
                    let origin = support.origin();
                    let (u, v) = (support.u_axis(), support.v_axis());
                    if ![origin.x, origin.y, origin.z, u.x, u.y, u.z, v.x, v.y, v.z].into_iter().all(f64::is_finite) {
                        return None;
                    }
                    // A cap built away from z = 0 picks up rounding in its
                    // axes (e.g. v.z = 1.8e-15 for a cap at z = -2, #2078).
                    // Accept only tilt at that rounding scale; the level is
                    // used to select the near-tangent case, not to bound it.
                    let scale = [origin.x, origin.y, origin.z, u.x, u.y, v.x, v.y].into_iter().fold(1., |m: f64, x| m.max(x.abs()));
                    if u.z.abs().max(v.z.abs()) > 64. * f64::EPSILON * scale {
                        return None;
                    }
                    *out.cap_levels.get_mut(caps)? = origin.z;
                    caps += 1;
                }
                mt::Surface::NurbsSurface(support) => {
                    let raw = support.non_rationalized();
                    let (ku, kv) = raw.knot_vecs();
                    for layer in wall_layers(ku.as_ref(), kv.as_ref(), raw.control_points())? {
                        out.add_curve(layer)?;
                    }
                    walls += 1;
                }
                _ => return None,
            }
            // Bound the actual native trims as well as the wall support net.
            // We do not assume stale history, facet vertices, or sample fit.
            let mut count = 0usize;
            for edge in face.edge_iter() {
                count += 1;
                if count > 4 {
                    return None;
                }
                out.add_point(edge.absolute_front().point())?;
                out.add_point(edge.absolute_back().point())?;
                let curve = edge.curve();
                match &curve {
                    mt::Curve::Line(line) => {
                        out.add_point(line.0)?;
                        out.add_point(line.1)?;
                    }
                    mt::Curve::NurbsCurve(_) => out.add_curve(cap_poles(&curve)?)?,
                    _ => return None,
                }
            }
            if !(2..=4).contains(&count) {
                return None;
            }
        }
        out.cap_levels.sort_by(f64::total_cmp);
        (caps == 2 && walls == 2 && out.cap_levels[0] < out.cap_levels[1] && out.upper_sq.is_finite() && out.upper_sq > 0.).then_some(out)
    }

    /// Cheap applicability filter, not part of the containment proof.
    /// We deliberately start with through-cut near an inner tangency.
    pub(crate) fn near_through_inner_tangency(&self, cutter: &Self) -> bool {
        if cutter.cap_levels[0] >= self.cap_levels[0] || cutter.cap_levels[1] <= self.cap_levels[1] {
            return false;
        }
        let middle = |r: Range| r.lo * 0.5 + r.hi * 0.5;
        let r_stock = middle(self.reference.reference_sq).sqrt();
        let r_cut = middle(cutter.reference.reference_sq).sqrt();
        let gap = r_stock - r_cut;
        let dx = middle(self.reference.center[0]) - middle(cutter.reference.center[0]);
        let dy = middle(self.reference.center[1]) - middle(cutter.reference.center[1]);
        gap > 0. && (dx.hypot(dy) - gap).abs() <= 1.0e-4
    }

    fn proves_xy_disjoint(&self, other: &Self) -> Option<bool> {
        let dx = self.reference.center[0].sub(other.reference.center[0])?;
        let dy = self.reference.center[1].sub(other.reference.center[1])?;
        let gap_sq = dx.square()?.add(dy.square()?)?;
        let a = Range::point(self.upper_sq.sqrt().next_up())?;
        let b = Range::point(other.upper_sq.sqrt().next_up())?;
        // Keep a small separation floor rather than dispatch through trim uncertainty.
        let reach_sq = a.add(b)?.add(Range::point(1e-6)?)?.square()?;
        Some(gap_sq.lo > reach_sq.hi)
    }

    /// Inflate a certified upper bound by an explicit policy allowance in mm.
    /// This is distinct from the interval's own outward numeric padding.
    fn upper_with_clearance(&self, clearance_mm: f64) -> Option<f64> {
        if clearance_mm < 0. || !clearance_mm.is_finite() {
            return None;
        }
        if clearance_mm == 0. {
            return Some(self.upper_sq);
        }
        Range::point(self.upper_sq.sqrt().next_up())?.add(Range::point(clearance_mm)?)?.square().map(|r| r.hi)
    }

    /// Require the actual clamped trim carrier to agree with an exterior
    /// topology endpoint. A large gap between vertex and curve, or the
    /// absence of a witness, does not certify a valid Cut.
    pub(crate) fn rejects_cut_candidate(&self, candidate: &Body, clearance_mm: f64) -> bool {
        let Some(limit) = self.upper_with_clearance(clearance_mm) else {
            return false;
        };
        if candidate.is_mesh() {
            return false;
        }
        let mut remaining = 4096usize;
        for face in candidate.solid.face_iter().take(1024) {
            let wires = face.absolute_boundaries();
            if wires.len() > 64 || wires.iter().any(|wire| wire.len() > 64) {
                continue;
            }
            for edge in face.edge_iter().take(64) {
                let Some(next) = remaining.checked_sub(1) else {
                    return false;
                };
                remaining = next;
                let Some(ends) = curve_endpoints(&edge.curve()) else {
                    continue;
                };
                let vertices = [edge.absolute_front().point(), edge.absolute_back().point()];
                for end in ends {
                    let outside = RadialReference::distance_squared_enclosure(self.reference.center, [end[0], end[1]]).is_some_and(|r| r.lo > limit);
                    if outside && vertices.iter().any(|&p| vertex_agrees(end, p) && self.reference.vertex_proves_outside([p.x, p.y], limit)) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// A strict negative intersection test using two certified stock enclosures.
/// The rough seed distances limit work only. Touching or uncertified material
/// reaches the ordinary Boolean with no tolerance or lineage policy change.
pub(crate) fn small_native_stocks_prove_disjoint(a: &Body, b: &Body) -> bool {
    let hint = |body: &Body| -> Option<([f64; 2], f64)> {
        if body.is_mesh() || body.boundary_tol.is_some() || body.face_count() != 4 || body.shell_count() != 1 {
            return None;
        }
        let cap = body.solid.face_iter().find(|f| matches!(f.surface(), mt::Surface::Plane(_)))?;
        let wires = cap.absolute_boundaries();
        if wires.len() != 1 || wires[0].len() != 2 {
            return None;
        }
        let seed = cap.edge_iter().next()?;
        let p = seed.absolute_front().point();
        let q = seed.absolute_back().point();
        let center = [p.x * 0.5 + q.x * 0.5, p.y * 0.5 + q.y * 0.5];
        let radius = (p.x - center[0]).hypot(p.y - center[1]);
        (center.iter().all(|v| v.is_finite()) && radius.is_finite() && radius > 0.).then_some((center, radius))
    };
    let axial_wall_layers_match = |body: &Body| {
        let mut walls = 0;
        for face in body.solid.face_iter() {
            if let mt::Surface::NurbsSurface(support) = face.surface() {
                let raw = support.non_rationalized();
                let (ku, kv) = raw.knot_vecs();
                let Some([bottom, top]) = wall_layers(ku.as_ref(), kv.as_ref(), raw.control_points()) else {
                    return false;
                };
                if bottom != top {
                    return false;
                }
                walls += 1;
            }
        }
        walls == 2
    };
    crate::guard("native stock separation", || {
        if crate::watch::is_cancelled() {
            return Ok(false);
        }
        let (Some((a_hint, ra)), Some((b_hint, rb))) = (hint(a), hint(b)) else {
            return Ok(false);
        };
        // No sampled endpoint, cap source tag, or rounded distance may
        // establish the answer. Poor hints simply decline this fast path.
        if (a_hint[0] - b_hint[0]).hypot(a_hint[1] - b_hint[1]) <= ra + rb + 1e-9 {
            return Ok(false);
        }
        if !axial_wall_layers_match(a) || !axial_wall_layers_match(b) {
            return Ok(false);
        }
        let Some(ea) = StockEnvelope::from_small_native_stock(a) else {
            return Ok(false);
        };
        if crate::watch::is_cancelled() {
            return Ok(false);
        }
        let Some(eb) = StockEnvelope::from_small_native_stock(b) else {
            return Ok(false);
        };
        Ok(ea.proves_xy_disjoint(&eb).unwrap_or(false))
    })
    .unwrap_or(false)
}

#[cfg(test)]
mod stock_tests {
    use super::*;
    use solidcraft_geom::Vec3;

    #[test]
    fn separated_native_stock_intersection_admits_neither_touch_nor_overlap() {
        use crate::{BoolOp, boolean, cylinder};

        for origin in [Vec3::ZERO, Vec3::new(65_536., -32_768., 0.)] {
            let a = cylinder(origin, Vec3::Z, 10., 12.).unwrap();
            for (d, empty, proven) in [(19.96875, false, false), (20., true, false), (20.03125, true, true)] {
                let b = cylinder(origin + Vec3::new(d, 0., 0.), Vec3::Z, 10., 12.).unwrap();
                for (x, y) in [(&a, &b), (&b, &a)] {
                    assert_eq!(small_native_stocks_prove_disjoint(x, y), proven, "{origin:?}, {d}");
                    assert_eq!(boolean(x, y, BoolOp::Intersect).unwrap().is_none(), empty, "{origin:?}, {d}");
                }
            }
            let b = cylinder(origin + Vec3::new(20.03125, 0., 0.), Vec3::Z, 10., 12.).unwrap();
            let tilted = cylinder(origin + Vec3::new(20.03125, 0., 0.), Vec3::new(0., 0.125, 1.), 10., 12.).unwrap();
            assert!(!small_native_stocks_prove_disjoint(&a, &tilted));
            let barely = cylinder(origin + Vec3::new(20. + 2_f64.powi(-23), 0., 0.), Vec3::Z, 10., 12.).unwrap();
            assert!(!small_native_stocks_prove_disjoint(&a, &barely));
            // Horizontal caps alone do not make a strictly axial wall.
            let far = cylinder(origin + Vec3::new(100., 0., 0.), Vec3::Z, 10., 12.).unwrap();
            let sheared = crate::transform_matrix(&far, [[1., 0., 0., 0.], [0., 1., 0., 0.], [0.125, 0., 1., 0.], [0., 0., 0., 1.]]).unwrap();
            assert!(crate::boolean_checked::has_closed_native_shells(&sheared));
            let ea = StockEnvelope::from_small_native_stock(&a).unwrap();
            let es = StockEnvelope::from_small_native_stock(&sheared).unwrap();
            assert_eq!(ea.proves_xy_disjoint(&es), Some(true));
            assert!(!small_native_stocks_prove_disjoint(&a, &sheared));
            let marked = b.with_boundary_tol(Some(1e-3));
            assert!(!small_native_stocks_prove_disjoint(&a, &marked));
        }
    }

    #[test]
    fn native_positive_z_cylinder_stock_proof_is_tight_at_far_origin() {
        let stock = crate::build::cylinder(Vec3::new(65536., -32768., 0.), Vec3::Z, 10., 12.).unwrap();
        let envelope = StockEnvelope::from_small_native_stock(&stock).expect("native 5x2 walls and XY caps");
        assert!((99.999_999..100.000_001).contains(&envelope.upper_sq), "{envelope:?}");
        assert!(!envelope.rejects_cut_candidate(&stock, 1.0e-7));
        let witness = [65546. + 2_f64.powi(-18), -32768.];
        assert!(envelope.reference.vertex_proves_outside(witness, envelope.upper_sq));
    }

    #[test]
    fn actual_native_clamped_trim_endpoint_disproves_containment() {
        let origin = Vec3::new(65536., -32768., 0.);
        let stock = crate::build::cylinder(origin, Vec3::Z, 10., 12.).unwrap();
        let envelope = StockEnvelope::from_small_native_stock(&stock).unwrap();
        // A same-size displaced cylinder is a small deterministically bad
        // subset witness, with real native edges rather than an injected point.
        let shifted = crate::build::cylinder(origin + Vec3::new(2_f64.powi(-18), 0., 0.), Vec3::Z, 10., 12.).unwrap();
        let smaller = crate::build::cylinder(origin + Vec3::new(2_f64.powi(-18), 0., 0.), Vec3::Z, 9.75, 12.).unwrap();
        assert!(envelope.rejects_cut_candidate(&shifted, 1.0e-7));
        assert!(!envelope.rejects_cut_candidate(&smaller, 1.0e-7));
        assert!(!envelope.rejects_cut_candidate(&shifted, 1.0e-5));
        assert!(!envelope.rejects_cut_candidate(&shifted, f64::NAN));
    }

    #[test]
    fn wall_projection_layout_refuses_nonfinite_axial_controls() {
        let mut points = vec![vec![mt::Vector4::new(0., 0., 0., 0.5); 2]; 5];
        for i in [0, 4] {
            for p in &mut points[i] {
                p.w = 1.;
            }
        }
        assert!(wall_layers(&CIRC, &AXIAL, &points).is_some());
        points[4][1].z = f64::NAN;
        assert!(wall_layers(&CIRC, &AXIAL, &points).is_none());
    }

    #[test]
    fn applicability_selects_only_through_near_inner_tangency() {
        let cyl = |x, z, r, h| crate::build::cylinder(Vec3::new(x, 0., z), Vec3::Z, r, h).unwrap();
        let stock = StockEnvelope::from_small_native_stock(&cyl(0., 0., 10., 12.)).unwrap();
        for (x, z, h, expected) in [(0.25, -2., 16., true), (0.251, -2., 16., false), (0.25, 0., 10., false)] {
            let tool = StockEnvelope::from_small_native_stock(&cyl(x, z, 9.75, h)).unwrap();
            assert_eq!(stock.near_through_inner_tangency(&tool), expected);
        }
    }

    #[test]
    fn stock_certificate_does_not_guess_for_box() {
        let b = crate::build::box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.)).unwrap();
        assert!(StockEnvelope::from_small_native_stock(&b).is_none());
    }
}
