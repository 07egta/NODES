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
//! nothing that worked changes, and otherwise search again from the same hint, stopping once
//! the point is within `TOLERANCE` of its projection - but only where truck's demand was within
//! [`ROUNDING_ULPS`] rounding steps of the coordinates, the one case its test cannot meet. Below
//! that (any part up to tens of metres across) the second search fails just as the first did.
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

/// [`algo::curve::search_nearest_parameter`], then the search to `TOLERANCE` as a distance.
pub fn curve<C>(curve: &C, point: C::Point, hint: f64, trials: usize) -> Option<f64>
where
    C: ParametricCurve,
    C::Point: EuclideanSpace<Scalar = f64, Diff = C::Vector>,
    C::Vector: InnerSpace<Scalar = f64> + Tolerance,
{
    if let Some(t) = algo::curve::search_nearest_parameter(curve, point, hint, trials) {
        return Some(t);
    }
    let mut t = hint;
    for _ in 0..=trials {
        let pt = curve.subs(t);
        let der = curve.der(t);
        let f = der.dot(pt - point);
        let fprime = curve.der2(t).dot(pt - point) + der.magnitude2();
        let speed = der.magnitude();
        let reach = coordinate(pt).max(coordinate(point));
        if (f64::abs(f) < TOLERANCE * speed && demand_out_of_reach(speed, reach)) || fprime.so_small() {
            return Some(t);
        }
        t -= f / fprime;
        if !t.is_finite() {
            return None;
        }
    }
    None
}

/// [`algo::surface::search_nearest_parameter`], then the search to `TOLERANCE` as a distance.
pub fn surface<S>(surface: &S, point: S::Point, hint: (f64, f64), trials: usize) -> Option<(f64, f64)>
where
    S: ParametricSurface,
    S::Point: EuclideanSpace<Scalar = f64, Diff = S::Vector>,
    S::Vector: InnerSpace<Scalar = f64> + Tolerance,
{
    if let Some(uv) = algo::surface::search_nearest_parameter(surface, point, hint, trials) {
        return Some(uv);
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
        let speed = f64::min(ud.magnitude(), vd.magnitude());
        let reach = coordinate(s).max(coordinate(point));
        if (f.magnitude() < TOLERANCE * speed && demand_out_of_reach(speed, reach)) || fprime.determinant().so_small() {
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

/// The surface's own nearest-parameter search, then, where it fails, [`surface`]'s search from
/// `hint` or from the nearest of a grid of samples over the surface's parameter range. For
/// searches through types whose own search goes straight to truck's (a surface of revolution
/// inside `truck_modeling::Surface`), so the intersection curves on them evaluate at any size.
pub fn project<S>(surface: &S, point: Point3, hint: Option<(f64, f64)>, trials: usize) -> Option<(f64, f64)>
where S: ParametricSurface3D + SearchNearestParameter<D2, Point = Point3> {
    if let Some(uv) = surface.search_nearest_parameter(point, hint, trials) {
        return Some(uv);
    }
    let start = match (hint, surface.try_range_tuple()) {
        (Some(uv), _) => uv,
        (None, (Some(urange), Some(vrange))) => algo::surface::presearch(surface, point, (urange, vrange), crate::PRESEARCH_DIVISION),
        (None, _) => return None,
    };
    self::surface(surface, point, start, trials)
}
