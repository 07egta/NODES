use super::*;

/// SolidCraft: the size (mm) the kernel's intersection is made for: the size larger operands are
/// brought to, and the size `TOLERANCE` (1e-6 mm) belongs to. Mirrors `ops::WORKING_SIZE`.
const WORKING_SIZE: f64 = 100.0;

/// SolidCraft: the share of the operands' size a boolean first tries its intersection at.
/// Mirrors the first tolerance the kernel's booleans pass (see `ops`), so that a curve's own
/// tolerance stays in proportion to the operands' size through every retry.
const BOOLEAN_TOLERANCE_SHARE: f64 = 2.0e-3;

/// SolidCraft: the share of a curve's own tolerance that holds its points to truck's `TOLERANCE`
/// at [`WORKING_SIZE`], and in the same proportion to the operands' size at any other size:
/// `TOLERANCE * size / WORKING_SIZE` (5e-6 of a curve's tolerance, which a boolean makes
/// [`BOOLEAN_TOLERANCE_SHARE`] of the size).
const TOLERANCE_SHARE: f64 = TOLERANCE / (BOOLEAN_TOLERANCE_SHARE * WORKING_SIZE);

/// SolidCraft: the finest distance (mm) a curve of a degenerate (zero-sized) body can ask its
/// points to be projected to within. Some 45 rounding steps of a coordinate 100 m out
/// (`f64::EPSILON * 1e5` = 2.2e-11 mm): finer than this, f64 can no longer tell a point from its
/// projection.
const FINEST_TOLERANCE: f64 = 1.0e-9;

/// SolidCraft: the distance (mm) the points of an intersection curve made with tolerance `tol`
/// are projected onto its two surfaces to within, and Newton's steps between them measured
/// against.
///
/// `tol` is the tolerance the curve was generated with, which the kernel keeps in proportion to
/// the operands' size (a boolean first tries [`BOOLEAN_TOLERANCE_SHARE`] of it, and
/// `ops::WorkingFrame::placed` scales it with the operands). `tol * TOLERANCE_SHARE` is therefore
/// the same 1e-8 of the operands' size at any size - `TOLERANCE * size / WORKING_SIZE` - so a
/// curve of a part 0.01 mm across is held to a thousandth of the distance a 100 mm part's is,
/// and the result keeps that share of its own size. truck's fixed `TOLERANCE` is the same 1e-8 of
/// 100 mm, but 1.7e-4 of a 0.04 mm torus's minor radius, where the same cut came out 2.8e-7 off
/// in area (about 1e-6 by 0.01 mm).
///
/// It is `TOLERANCE` at [`WORKING_SIZE`] and above, where the intersection is made anyway, and
/// no finer than [`FINEST_TOLERANCE`], so that a degenerate (zero-sized) tolerance cannot ask for
/// a distance f64 cannot hold. A tolerance that is not finite leaves truck's own.
#[doc(hidden)]
pub fn evaluation_tolerance(tol: f64) -> f64 {
    let fine = tol * TOLERANCE_SHARE;
    if fine.is_finite() { fine.clamp(FINEST_TOLERANCE, TOLERANCE) } else { TOLERANCE }
}

/// SolidCraft: the distances (mm) a curve's points are projected within: the one its own size
/// asks for ([`evaluation_tolerance`]), and then truck's own `TOLERANCE` where that is finer. A
/// meeting the finer distance cannot settle (the surfaces nearly tangent, where Newton stops
/// short of it) keeps the accuracy truck gave it, so a curve that evaluated before does not fail
/// to now.
fn projection_tolerances(tol: f64) -> impl Iterator<Item = f64> {
    std::iter::once(tol).chain((tol < TOLERANCE).then_some(TOLERANCE))
}

#[doc(hidden)]
pub fn double_projection<S>(
    surface0: &S,
    hint0: Option<(f64, f64)>,
    surface1: &S,
    hint1: Option<(f64, f64)>,
    point: Point3,
    normal: Vector3,
    trials: usize,
) -> Option<(Point3, Point2, Point2)>
where
    S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3>,
{
    double_projection_within(TOLERANCE, surface0, hint0, surface1, hint1, point, normal, trials)
}

/// SolidCraft: [`double_projection`] with `tol` (mm) as the distance a point is held to both
/// surfaces (and the step to the next one) within, instead of truck's fixed `TOLERANCE`.
#[doc(hidden)]
pub fn double_projection_within<S>(
    tol: f64,
    surface0: &S,
    hint0: Option<(f64, f64)>,
    surface1: &S,
    hint1: Option<(f64, f64)>,
    mut point: Point3,
    normal: Vector3,
    trials: usize,
) -> Option<(Point3, Point2, Point2)>
where
    S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3>,
{
    // Reject invalid seeds before asking a surface's parameter solver to handle them.
    let finite_point = |p: Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    let finite_vector = |v: Vector3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
    let finite_uv = |uv: (f64, f64)| uv.0.is_finite() && uv.1.is_finite();
    if !finite_point(point)
        || !finite_vector(normal)
        || hint0.is_some_and(|uv| !finite_uv(uv))
        || hint1.is_some_and(|uv| !finite_uv(uv))
    {
        return None;
    }
    #[cfg(all(test, debug_assertions))]
    let mut log = Vec::new();
    // SolidCraft: `nearest::project_within` also searches again where a surface's own search
    // fails on a point that only rounding keeps from settling (surfaces tens of metres across),
    // and settles at the curve's own `tol` rather than truck's fixed one.
    let mut uv0 = nearest::project_within(surface0, point, hint0, 10, tol)?;
    let mut uv1 = nearest::project_within(surface1, point, hint1, 10, tol)?;
    if !finite_uv(uv0) || !finite_uv(uv1) {
        return None;
    }
    // SolidCraft: `tol` is the distance the point is held to both surfaces, and the step to the
    // next one, within: truck's `TOLERANCE` (1e-6 mm) for the shape as it is first made, or the
    // share of it that belongs to a part's own size (see
    // [`IntersectionCurve::evaluation_tolerance`]).
    let tol2 = tol * tol;
    let near = |a: Point3, b: Point3| a.distance2(b) <= tol2;
    // SolidCraft: a point within `tol` of both surfaces is not yet within it of their
    // intersection: where the surfaces meet at a small angle θ, it can lie about `tol` / θ
    // off the curve (1.5e-4 for a plane cutting a cylinder 1e-5 below its top). Such a point is
    // kept as the answer of last resort, and Newton's steps go on until the next one is shorter
    // than `tol`: the step estimates the distance to the intersection, the residual does not.
    // Newton's convergence is quadratic there, so a few steps settle it; the cap only
    // bounds the work where the surfaces' own searches are noisier than that.
    //
    // Where the surfaces are (nearly) tangent the Newton system is singular or so ill-conditioned
    // that its step is noise amplified by 1 / θ. There, and whenever a step multiplied the
    // residual instead of reducing it, the step is a Levenberg–Marquardt one, solved in the
    // plane orthogonal to `normal` so that the cutting plane is still kept exactly: it minimises
    // d0² + d1² + λ‖δ‖² over the signed distances d0, d1 to the surfaces' tangent planes. A
    // rejected step returns to the last accepted point and raises λ, an accepted one lowers it
    // back towards plain Newton. Every iteration, rejected or not, counts against `trials`.
    const REFINEMENTS: usize = 8;
    // |det| of the Newton system over the product of its rows' lengths below which it is
    // treated as singular: a Newton step would amplify rounding in d0, d1 by 1e12 or more.
    const SINGULAR: f64 = 1.0e-12;
    // A step may let the residual grow by this factor before it is rejected: Newton's iterates
    // from a rough seed need not reduce it monotonically to converge.
    const GROWTH: f64 = 2.0;
    // With a zero `normal` there is no cutting plane to step in; as before, only a seed that is
    // already on both surfaces can be returned.
    let normal_length = normal.magnitude();
    let axis = normal / normal_length;
    let helper = if axis.x.abs() < 0.9 { Vector3::unit_x() } else { Vector3::unit_y() };
    let e1 = axis.cross(helper).normalize();
    let e2 = axis.cross(e1);
    // The last accepted iterate: its point, its parameters, its residual, and the reduced
    // system (rows n0, n1 in the e1, e2 frame) with its right-hand side (d0, d1).
    let mut accepted: Option<(Point3, (f64, f64), (f64, f64), f64, Matrix2, Vector2)> = None;
    let mut lambda = 0.0_f64;
    let lm_step = |a: Matrix2, r: Vector2, lambda: f64| -> Option<Vector3> {
        // Rows of `a` are n0, n1 in the e1, e2 frame: solve (aᵀa + λI) x = aᵀr.
        if normal_length == 0.0 {
            return None;
        }
        let at = a.transpose();
        let normal_matrix = at * a + Matrix2::identity() * lambda;
        let x = normal_matrix.invert()? * (at * r);
        let delta = e1 * x.x + e2 * x.y;
        (delta.x.is_finite() && delta.y.is_finite() && delta.z.is_finite()).then_some(delta)
    };
    let mut settled: Option<(Point3, Point2, Point2)> = None;
    let mut refinements = 0;
    for _ in 0..trials {
        #[cfg(all(test, debug_assertions))]
        log.push((point, uv0, uv1));
        let Some(next0) = nearest::project_within(surface0, point, Some(uv0), 10, tol) else {
            return settled;
        };
        let Some(next1) = nearest::project_within(surface1, point, Some(uv1), 10, tol) else {
            return settled;
        };
        if !finite_uv(next0) || !finite_uv(next1) {
            return settled;
        }
        let pt0 = surface0.subs(next0.0, next0.1);
        let pt1 = surface1.subs(next1.0, next1.1);
        if !finite_point(pt0) || !finite_point(pt1) {
            return settled;
        }
        let residual = (pt0 - point).magnitude().max((pt1 - point).magnitude());
        if let Some((prev, prev_uv0, prev_uv1, prev_residual, a, r)) = accepted {
            if residual > tol && residual > GROWTH * prev_residual {
                // The step made things worse: go back and take a shorter, damped one.
                lambda = if lambda == 0.0 {
                    1.0e-3 * (a.x.magnitude2() + a.y.magnitude2()).max(tol2)
                } else {
                    lambda * 10.0
                };
                let Some(delta) = lm_step(a, r, lambda) else {
                    return settled;
                };
                point = prev + delta;
                (uv0, uv1) = (prev_uv0, prev_uv1);
                if !finite_point(point) {
                    return settled;
                }
                continue;
            }
        }
        (uv0, uv1) = (next0, next1);
        let on_both = near(point, pt0) && near(point, pt1) && near(pt0, pt1);
        if on_both {
            settled = Some((point, Point2::from(uv0), Point2::from(uv1)));
            refinements += 1;
        }
        let n0 = surface0.normal(uv0.0, uv0.1);
        let n1 = surface1.normal(uv1.0, uv1.1);
        if !finite_vector(n0) || !finite_vector(n1) {
            return settled;
        }
        let (d0, d1) = ((pt0 - point).dot(n0), (pt1 - point).dot(n1));
        let a = Matrix2::new(n0.dot(e1), n1.dot(e1), n0.dot(e2), n1.dot(e2));
        let r = Vector2::new(d0, d1);
        accepted = Some((point, uv0, uv1, residual, a, r));
        let mat = Matrix3::from_cols(n0, n1, normal).transpose();
        let scale = n0.magnitude() * n1.magnitude() * normal_length;
        let well_posed = mat.determinant().abs() > SINGULAR * scale;
        let newton = match well_posed.then(|| mat.invert()).flatten() {
            // Solve for a displacement in the current point's frame, not an absolute
            // world-space position. The third equation preserves the cutting plane.
            // This avoids multiplying and cancelling huge translated coordinates.
            Some(inv) if lambda == 0.0 => Some(inv * Vector3::new(d0, d1, 0.0)),
            _ => None,
        };
        let delta = match newton {
            Some(delta) if finite_vector(delta) => delta,
            _ => {
                if lambda == 0.0 {
                    lambda = 1.0e-3 * (a.x.magnitude2() + a.y.magnitude2()).max(tol2);
                }
                let Some(delta) = lm_step(a, r, lambda) else {
                    return settled;
                };
                // An accepted damped step earns a less damped next one; once λ is negligible
                // and the system well posed, plain Newton takes over again.
                lambda /= 10.0;
                if well_posed && lambda < 1.0e-12 * (a.x.magnitude2() + a.y.magnitude2()) {
                    lambda = 0.0;
                }
                delta
            }
        };
        if on_both && (delta.magnitude2() <= tol2 || refinements > REFINEMENTS) {
            return settled;
        }
        point += delta;
        if !finite_point(point) {
            return settled;
        }
    }
    if settled.is_some() {
        return settled;
    }
    #[cfg(all(test, debug_assertions))]
    {
        eprintln!("Newton method is not converges");
        log.into_iter().for_each(|t| eprintln!("{t:?}"));
    }
    None
}

/// Mutable editor for `IntersectionCurve`.
#[doc(hidden)]
#[derive(Debug)]
pub struct IntersectionCurveEditor<'a, C, S> {
    pub surface0: &'a mut S,
    pub surface1: &'a mut S,
    pub leader: &'a mut C,
    pub tol: &'a mut f64,
}

impl<C, S> IntersectionCurve<C, S> {
    /// This curve is a part of intersection of `self.surface0()` and `self.surface1()`.
    #[inline(always)]
    pub fn surface0(&self) -> &S { &self.surface0 }
    /// This curve is a part of intersection of `self.surface0()` and `self.surface1()`.
    #[inline(always)]
    pub fn surface1(&self) -> &S { &self.surface1 }
    /// Returns the polyline leading this curve.
    #[inline(always)]
    pub fn leader(&self) -> &C { &self.leader }
    /// Returns editor for `IntersectionCurve`. This method is only for developers, do not use.
    #[doc(hidden)]
    #[inline(always)]
    pub fn editor(&mut self) -> IntersectionCurveEditor<'_, C, S> {
        IntersectionCurveEditor {
            surface0: &mut self.surface0,
            surface1: &mut self.surface1,
            leader: &mut self.leader,
            tol: &mut self.tol,
        }
    }
    /// Change leader.
    #[doc(hidden)]
    #[inline(always)]
    pub fn change_leader<D>(self, f: impl FnOnce(C) -> D) -> IntersectionCurve<D, S> {
        IntersectionCurve {
            surface0: self.surface0,
            surface1: self.surface1,
            leader: f(self.leader),
            tol: self.tol,
        }
    }
    /// The tolerance for generating this intersection curve.
    #[inline(always)]
    pub fn tolerance(&self) -> f64 { self.tol }
    /// SolidCraft: the distance (mm) this curve's points are projected onto its surfaces to
    /// within, and Newton's steps between them measured against: [`evaluation_tolerance`] of the
    /// tolerance it was made with. truck held every point of every curve to its fixed
    /// `TOLERANCE` (1e-6 mm), fine for the 100 mm the intersection is made for but 1e-4 of a
    /// part 0.01 mm across.
    #[doc(hidden)]
    pub fn evaluation_tolerance(&self) -> f64 { evaluation_tolerance(self.tol) }
    /// Creates intersection curve with unchecked bound. This method is only for developer of `truck`, deplicated for users.
    #[inline(always)]
    pub fn new_unchecked(surface0: Box<S>, surface1: Box<S>, leader: C, tol: f64) -> Self {
        Self {
            surface0,
            surface1,
            leader,
            tol,
        }
    }
}

impl<C, S> IntersectionCurve<C, S>
where
    C: ParametricCurve3D,
    S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3>,
{
    /// Search triple value of the point corresponding to the parameter `t`.
    /// - the coordinate on 3D space
    /// - the uv coordinate on `self.surface0()`
    /// - the uv coordinate on `self.surface1()`
    #[inline(always)]
    pub fn search_triple(&self, t: f64) -> Option<(Point3, Point2, Point2)> {
        let tol = self.evaluation_tolerance();
        projection_tolerances(tol).find_map(|tol| {
            double_projection_within(
                tol,
                self.surface0(),
                None,
                self.surface1(),
                None,
                self.leader.subs(t),
                self.leader.der(t),
                100,
            )
        })
    }
}

impl<C, S> ParametricCurve for IntersectionCurve<C, S>
where
    C: ParametricCurve3D,
    S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3>,
{
    type Point = Point3;
    type Vector = Vector3;
    fn subs(&self, t: f64) -> Point3 { self.search_triple(t).unwrap().0 }
    fn der(&self, t: f64) -> Vector3 {
        let n = self.leader.der(t);
        let (_, p0, p1) = self.search_triple(t).unwrap();
        let d = self
            .surface0
            .normal(p0.x, p0.y)
            .cross(self.surface1.normal(p1.x, p1.y))
            .normalize();
        d * (n.dot(n) / d.dot(n))
    }
    /// This method is unimplemented! Should panic!!
    #[inline(always)]
    fn der2(&self, _: f64) -> Vector3 {
        unimplemented!();
    }
    #[inline(always)]
    fn parameter_range(&self) -> ParameterRange { self.leader.parameter_range() }
}

impl<C, S> BoundedCurve for IntersectionCurve<C, S>
where
    C: ParametricCurve3D + BoundedCurve,
    S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3>,
{
}

impl<C, S> ParameterDivision1D for IntersectionCurve<C, S>
where
    C: ParametricCurve3D,
    S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3>,
{
    type Point = Point3;
    // SolidCraft: the division of `algo::curve::parameter_division` (the same split points and
    // the same order), but each point's projection onto the two surfaces starts from the
    // parameters of the point that begins its piece instead of a search of the whole surfaces:
    // that search ran for every point and made dividing an intersection edge on a large B-spline
    // surface take seconds. A point the hinted projection misses is searched for as before.
    fn parameter_division(&self, range: (f64, f64), tol: f64) -> (Vec<f64>, Vec<Point3>) {
        // SolidCraft: a tolerance finer than the one the points are projected to within (or not a
        // number) divides at that one instead of panicking: the points are only found to within
        // it anyway, so dividing finer would only recurse without end. truck asserted the
        // tolerance, and a join whose caller asked for less failed on the panic (#4623). That
        // tolerance is truck's `TOLERANCE` for the shape as it is first made, and finer on a part
        // small enough for the kernel to keep it in proportion (see `evaluation_tolerance`).
        let floor = self.evaluation_tolerance();
        let tol = if tol >= floor { tol } else { floor };
        let start = self.hinted_triple(range.0, None);
        let end = self.hinted_triple(range.1, None);
        hinted_sub_division(self, range, (start, end), tol, 100)
    }
}

// SolidCraft: a point of the curve with its parameters on both surfaces.
type Triple = (Point3, Point2, Point2);

thread_local! {
    // SolidCraft: a point of an intersection curve projected onto neither surface since the last
    // `take_projection_failure` (the leader's point stood in for it).
    static PROJECTION_FAILED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// SolidCraft: whether `parameter_division` of an intersection curve met a point that projects
/// onto neither surface on this thread since the last call, which clears it. Such a division
/// holds the leader's points there and stops dividing: a Boolean gives up on the curve, as it
/// did when the failure panicked, instead of carrying approximate points on (#5562).
#[doc(hidden)]
pub fn take_projection_failure() -> bool { PROJECTION_FAILED.with(|f| f.replace(false)) }

impl<C, S> IntersectionCurve<C, S>
where
    C: ParametricCurve3D,
    S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3>,
{
    // SolidCraft: `search_triple` started from `hint`'s parameters, falling back to the search
    // from nothing. Where that fails too, the leader's point stands in and the failure is
    // recorded (`take_projection_failure`): `subs` unwrapped that same failed search and
    // panicked, failing a revolve cut through a box's corner (#5562). A hinted result is taken
    // only within the curve's tolerance of the leader's point, where the leader lies: started
    // from a neighbour (or from a periodic surface's seam), the projection can settle on another
    // part of a surface, such as the far side of a small hole, which the search from nothing
    // would not.
    fn hinted_triple(&self, t: f64, hint: Option<Triple>) -> Triple {
        let lead = self.leader.subs(t);
        // SolidCraft: a hinted point is taken only where it lies within the tolerance the curve
        // was generated with (which is the leader's own accuracy) of the leader's point.
        let near = self.tol.max(TOLERANCE);
        let hinted = hint.and_then(|(_, uv0, uv1)| {
            let tol = self.evaluation_tolerance();
            projection_tolerances(tol)
                .find_map(|tol| {
                    double_projection_within(
                        tol,
                        self.surface0(),
                        Some((uv0.x, uv0.y)),
                        self.surface1(),
                        Some((uv1.x, uv1.y)),
                        lead,
                        self.leader.der(t),
                        100,
                    )
                })
                .filter(|(p, _, _)| p.distance(lead) <= near)
        });
        match hinted.or_else(|| self.search_triple(t)) {
            Some(triple) => triple,
            None => {
                PROJECTION_FAILED.with(|f| f.set(true));
                (lead, Point2::origin(), Point2::origin())
            }
        }
    }
}

// SolidCraft: `algo::curve::sub_parameter_division`, carrying each end's parameters.
fn hinted_sub_division<C, S>(
    curve: &IntersectionCurve<C, S>,
    range: (f64, f64),
    ends: (Triple, Triple),
    tol: f64,
    trials: usize,
) -> (Vec<f64>, Vec<Point3>)
where
    C: ParametricCurve3D,
    S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3>,
{
    let (p0, p1) = (ends.0 .0, ends.1 .0);
    let gen = p0.midpoint(p1);
    let p = 0.5 + (0.2 * HashGen::hash1(gen) - 0.1);
    let t = range.0 * (1.0 - p) + range.1 * p;
    let mid = p0 + (p1 - p0) * p;
    let dist2 = curve.hinted_triple(t, Some(ends.0)).0.distance2(mid);
    // SolidCraft: a point that projects nowhere ends the division (see `take_projection_failure`).
    let failed = PROJECTION_FAILED.with(std::cell::Cell::get);
    if dist2 < tol * tol || trials == 0 || failed {
        (vec![range.0, range.1], vec![p0, p1])
    } else {
        let mid_param = (range.0 + range.1) / 2.0;
        let mid_value = curve.hinted_triple(mid_param, Some(ends.0));
        let (mut params, mut pts) =
            hinted_sub_division(curve, (range.0, mid_param), (ends.0, mid_value), tol, trials - 1);
        let _ = (params.pop(), pts.pop());
        let (new_params, new_pts) =
            hinted_sub_division(curve, (mid_param, range.1), (mid_value, ends.1), tol, trials - 1);
        params.extend(new_params);
        pts.extend(new_pts);
        (params, pts)
    }
}

impl<C, S> Cut for IntersectionCurve<C, S>
where
    C: Cut<Point = Point3, Vector = Vector3>,
    S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3>,
{
    #[inline(always)]
    fn cut(&mut self, t: f64) -> Self {
        Self {
            surface0: self.surface0.clone(),
            surface1: self.surface1.clone(),
            leader: self.leader.cut(t),
            tol: self.tol,
        }
    }
}

impl<C: Invertible, S: Clone> Invertible for IntersectionCurve<C, S> {
    fn invert(&mut self) { self.leader.invert(); }
}

impl<C, S> SearchParameter<D1> for IntersectionCurve<C, S>
where
    C: ParametricCurve3D + SearchNearestParameter<D1, Point = Point3>,
    S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3>,
{
    type Point = Point3;
    fn search_parameter<H: Into<SPHint1D>>(
        &self,
        point: Point3,
        hint: H,
        trials: usize,
    ) -> Option<f64> {
        let t = self
            .leader()
            .search_nearest_parameter(point, hint, trials)?;
        let pt = self.search_triple(t)?.0;
        match pt.near(&point) {
            true => Some(t),
            false => None,
        }
    }
}

/// Only derive from leading curve. Not precise.
impl<C, S> SearchNearestParameter<D1> for IntersectionCurve<C, S>
where
    C: ParametricCurve3D + SearchNearestParameter<D1, Point = Point3>,
    S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3>,
{
    type Point = Point3;
    fn search_nearest_parameter<H: Into<SPHint1D>>(
        &self,
        point: Point3,
        hint: H,
        trials: usize,
    ) -> Option<f64> {
        self.leader().search_nearest_parameter(point, hint, trials)
    }
}

impl<C, S> Transformed<Matrix4> for IntersectionCurve<C, S>
where
    C: Transformed<Matrix4>,
    S: Transformed<Matrix4>,
{
    fn transform_by(&mut self, trans: Matrix4) {
        self.surface0.transform_by(trans);
        self.surface1.transform_by(trans);
        self.leader.transform_by(trans);
        self.tol *= trans.norm_l2();
    }
}

impl<C: BoundedCurve> IntersectionCurve<C, Plane> {
    /// Optimizes intersection curve of [`Plane`] into [`Line`].
    #[inline]
    pub fn optimize(&self) -> Line<C::Point> {
        let (s, t) = self.leader.range_tuple();
        Line(self.leader.subs(s), self.leader.subs(t))
    }
}
