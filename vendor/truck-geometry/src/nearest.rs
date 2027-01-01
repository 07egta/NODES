//! SolidCraft: nearest-parameter searches that hold their tolerance as a distance where truck's
//! own test asks for more than the coordinates' rounding allows.
//!
//! `truck_geotrait::algo`'s Newton searches stop when the gradient of the squared distance is
//! below `TOLERANCE` times the parametrisation's speed capped at 1 (`|f| < TOLERANCE ·
//! min(|der|, 1)`). Where the speed is above 1, that asks for the point to be within
//! `TOLERANCE / |der|` of its projection: on a sphere of radius 1e5 mm, parametrised by angle,
//! within 1e-11 mm of a point whose coordinates are only rounded to about that much. The search
//! then runs out of trials on a point that is long settled, and every intersection curve
//! evaluated on such a surface fails. These searches take truck's answer where it gives one, so
//! nothing that worked changes, and otherwise search again from the same start, stopping once
//! the point is within the tolerance asked of it of its projection - truck's `TOLERANCE` unless
//! a caller passes its own, as an intersection curve with the share of it that belongs to its
//! part's size does - but only where truck's demand there was within [`ROUNDING_ULPS`] rounding
//! steps of the coordinates, the one case its test cannot meet. Anywhere else (any part up to
//! tens of metres across) they fail as truck's did.
use crate::base::*;

/// How many rounding steps of a coordinate truck's demanded distance may come within before
/// the demand counts as out of reach.
const ROUNDING_ULPS: f64 = 1.0e3;

/// Whether `TOLERANCE / speed`, the distance truck's test demands, is within [`ROUNDING_ULPS`]
/// rounding steps of a coordinate as large as `coordinate`.
fn demand_out_of_reach(speed: f64, coordinate: f64) -> bool {
    TOLERANCE < ROUNDING_ULPS * f64::EPSILON * coordinate * speed
}

/// The distance of `p` from the origin: how large its coordinates are.
fn coordinate<P>(p: P) -> f64
where
    P: EuclideanSpace<Scalar = f64>,
    P::Diff: InnerSpace<Scalar = f64>,
{
    (p - P::origin()).magnitude()
}

/// [`algo::curve::search_nearest_parameter`], then [`curve_by_distance`] from the same hint.
pub fn curve<C>(curve: &C, point: C::Point, hint: f64, trials: usize) -> Option<f64>
where
    C: ParametricCurve,
    C::Point: EuclideanSpace<Scalar = f64, Diff = C::Vector>,
    C::Vector: InnerSpace<Scalar = f64> + Tolerance,
{
    algo::curve::search_nearest_parameter(curve, point, hint, trials).or_else(|| curve_by_distance(curve, point, hint, trials))
}

/// truck's Newton search for the parameter of `curve` nearest `point`, stopped once the point is
/// within `TOLERANCE` of its projection; `None` at once where truck's own demand at `hint` is
/// within reach of the coordinates' rounding (there it is truck's search, which has failed).
fn curve_by_distance<C>(curve: &C, point: C::Point, hint: f64, trials: usize) -> Option<f64>
where
    C: ParametricCurve,
    C::Point: EuclideanSpace<Scalar = f64, Diff = C::Vector>,
    C::Vector: InnerSpace<Scalar = f64> + Tolerance,
{
    let reach = |pt: C::Point| coordinate(pt).max(coordinate(point));
    if !demand_out_of_reach(curve.der(hint).magnitude(), reach(curve.subs(hint))) {
        return None;
    }
    let mut t = hint;
    for _ in 0..=trials {
        let pt = curve.subs(t);
        let der = curve.der(t);
        let f = der.dot(pt - point);
        let fprime = curve.der2(t).dot(pt - point) + der.magnitude2();
        if f64::abs(f) < TOLERANCE * der.magnitude() || fprime.so_small() {
            return Some(t);
        }
        t -= f / fprime;
        if !t.is_finite() {
            return None;
        }
    }
    None
}

/// [`algo::surface::search_nearest_parameter`], then [`surface_by_distance`] from the same
/// hint.
pub fn surface<S>(surface: &S, point: S::Point, hint: (f64, f64), trials: usize) -> Option<(f64, f64)>
where
    S: ParametricSurface,
    S::Point: EuclideanSpace<Scalar = f64, Diff = S::Vector>,
    S::Vector: InnerSpace<Scalar = f64> + Tolerance,
{
    algo::surface::search_nearest_parameter(surface, point, hint, trials).or_else(|| surface_by_distance(surface, point, hint, trials))
}

/// [`curve_by_distance`] for a surface: speed is the slower of its two parametric directions.
fn surface_by_distance<S>(surface: &S, point: S::Point, hint: (f64, f64), trials: usize) -> Option<(f64, f64)>
where
    S: ParametricSurface,
    S::Point: EuclideanSpace<Scalar = f64, Diff = S::Vector>,
    S::Vector: InnerSpace<Scalar = f64> + Tolerance,
{
    let speed = |u: f64, v: f64| f64::min(surface.uder(u, v).magnitude(), surface.vder(u, v).magnitude());
    let reach = coordinate(surface.subs(hint.0, hint.1)).max(coordinate(point));
    if !demand_out_of_reach(speed(hint.0, hint.1), reach) {
        return None;
    }
    let (mut u, mut v) = hint;
    for _ in 0..=trials {
        let s = surface.subs(u, v);
        let (ud, vd) = (surface.uder(u, v), surface.vder(u, v));
        let f = Vector2::new(ud.dot(s - point), vd.dot(s - point));
        let a = surface.uuder(u, v).dot(s - point) + ud.dot(ud);
        let c = surface.uvder(u, v).dot(s - point) + ud.dot(vd);
        let b = surface.vvder(u, v).dot(s - point) + vd.dot(vd);
        let fprime = Matrix2::new(a, c, c, b);
        if f.magnitude() < TOLERANCE * speed(u, v) || fprime.determinant().so_small() {
            return Some((u, v));
        }
        let step = fprime.invert()? * f;
        (u, v) = (u - step.x, v - step.y);
        if !u.is_finite() || !v.is_finite() {
            return None;
        }
    }
    None
}

/// The surface's own nearest-parameter search, then, where it fails, [`surface_by_distance`]
/// from `hint` or from the nearest of a grid of samples over the surface's parameter range: for
/// surfaces whose own search goes straight to truck's (a surface of revolution inside
/// `truck_modeling::Surface`), so that intersection curves on them evaluate at any size.
pub fn project<S>(surface: &S, point: Point3, hint: Option<(f64, f64)>, trials: usize) -> Option<(f64, f64)>
where S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3> {
    project_within(surface, point, hint, trials, TOLERANCE)
}

/// SolidCraft: [`project`] settling at `tol` (mm) as the distance from the point to its
/// projection rather than truck's fixed `TOLERANCE`: the share of it that belongs to a part's
/// own size (see `decorators::IntersectionCurve::evaluation_tolerance`), so that a curve on a
/// small part keeps the accuracy relative to its size that truck's fixed millimetre has at the
/// size the intersection is made for.
pub fn project_within<S>(surface: &S, point: Point3, hint: Option<(f64, f64)>, trials: usize, tol: f64) -> Option<(f64, f64)>
where S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3> {
    if let Some(uv) = surface.search_nearest_parameter(point, hint, trials) {
        return Some(small_surface_settled(surface, point, uv, trials, tol).unwrap_or(uv));
    }
    // Truck's demand is out of reach only where speed times coordinate passes TOLERANCE over
    // ROUNDING_ULPS rounding steps (4.5e6 mm); the grid search below costs thousands of
    // evaluations, so a point within a metre of the origin, where that would take a
    // parametrisation faster than 4.5 m per unit, gives up as truck did without it.
    if hint.is_none() && coordinate(point) < 1.0e3 {
        return None;
    }
    let start = match (hint, surface.try_range_tuple()) {
        (Some(uv), _) => uv,
        (None, (Some(urange), Some(vrange))) => algo::surface::presearch(surface, point, (urange, vrange), crate::PRESEARCH_DIVISION),
        (None, _) => return None,
    };
    surface_by_distance(surface, point, start, trials)
}

/// Below this fraction of the product of its parametric speeds squared (`|uder|² |vder|²`) the
/// Hessian of the squared distance counts as singular in [`small_surface_settled`].
const SMALL_SINGULAR: f64 = 1.0e-6;

/// Where truck's search stopped on a singular-looking Hessian that is only small, the search
/// done again from where it stopped; `None` where truck's answer stands.
///
/// `truck_geotrait::algo::surface::search_nearest_parameter` also stops, and returns the
/// parameters it was at, when the determinant of the squared distance's Hessian is below
/// `TOLERANCE` (`so_small`). That determinant goes with the fourth power of the surface's size:
/// about `|uder|² |vder|²` away from the surface's centres of curvature. On a torus 0.044 mm
/// across (minor radius 0.006 mm, speeds 0.022 and 0.006 mm per radian) it is 1.7e-8, so every
/// search stopped at once on its hint, and an intersection curve on it never settled within
/// `TOLERANCE` of both surfaces: the result of a boolean of such parts could not be evaluated.
/// Searched again here only where truck stopped short of its own test (`|f| < TOLERANCE ·
/// min(speed, 1)`) on a determinant below `TOLERANCE` that is still above [`SMALL_SINGULAR`] of
/// `|uder|² |vder|²` - so only for surfaces whose speeds multiply to less than 1 mm², as truck's
/// own singular test cannot trigger there otherwise - and taken only where the Newton steps
/// meet the point's tolerance `tol` within `trials`. That tolerance is truck's `TOLERANCE` on
/// the shape as it is first made, and the share of it that belongs to the part's size on a
/// smaller part (see `decorators::IntersectionCurve::evaluation_tolerance`): the same accuracy
/// relative to the part's size that truck's fixed millimetre has at the size the intersection is
/// made for.
fn small_surface_settled<S>(surface: &S, point: Point3, uv: (f64, f64), trials: usize, tol: f64) -> Option<(f64, f64)>
where S: ParametricSurface3D {
    let tol2 = tol * tol;
    // truck's gradient and Hessian at (u, v), its convergence test, and whether the Hessian is
    // singular for its size.
    let state = |(u, v): (f64, f64)| {
        let s = surface.subs(u, v);
        let (ud, vd) = (surface.uder(u, v), surface.vder(u, v));
        let f = Vector2::new(ud.dot(s - point), vd.dot(s - point));
        let a = surface.uuder(u, v).dot(s - point) + ud.dot(ud);
        let c = surface.uvder(u, v).dot(s - point) + ud.dot(vd);
        let b = surface.vvder(u, v).dot(s - point) + vd.dot(vd);
        let fprime = Matrix2::new(a, c, c, b);
        let dermag2 = f64::min(1.0, ud.magnitude2()).min(vd.magnitude2());
        let settled = f.magnitude2() < tol2 * dermag2;
        let singular = fprime.determinant().abs() <= SMALL_SINGULAR * ud.magnitude2() * vd.magnitude2();
        (f, fprime, settled, singular)
    };
    let (_, fprime, settled, singular) = state(uv);
    if settled || singular || !fprime.determinant().so_small() {
        return None;
    }
    let mut at = uv;
    for _ in 0..=trials {
        let (f, fprime, settled, singular) = state(at);
        if settled {
            return Some(at);
        }
        if singular {
            return None;
        }
        let step = fprime.invert()? * f;
        at = (at.0 - step.x, at.1 - step.y);
        if !at.0.is_finite() || !at.1.is_finite() {
            return None;
        }
    }
    None
}
