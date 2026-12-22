//! geom's B-spline curves and surfaces as truck's NURBS geometry, weights kept (homogeneous
//! control points carried over as they are).

use mt::{BoundedCurve, MetricSpace, ParametricCurve, ParametricSurface};
use solidcraft_geom::bspline::{HPoint, NurbsSurface};
use truck_modeling as mt;

use crate::body::p3;
use crate::{KernelError, Result};

fn fail(m: impl std::fmt::Display) -> KernelError {
    KernelError::Failed(format!("spline geometry: {m}"))
}

/// A homogeneous control point as truck's.
pub(crate) fn h4(h: HPoint) -> mt::Vector4 {
    mt::Vector4::new(h.x, h.y, h.z, h.w)
}

/// A NURBS curve of knots and homogeneous control points.
pub(crate) fn nurbs_curve(knots: mt::KnotVec, ctrl: &[HPoint]) -> Result<mt::Curve> {
    let c = mt::BSplineCurve::try_new(knots, ctrl.iter().copied().map(h4).collect()).map_err(fail)?;
    Ok(mt::Curve::NurbsCurve(mt::NurbsCurve::new(c)))
}

/// A NURBS surface of knots and homogeneous control points (`rows[i][j]`: i along u).
pub(crate) fn nurbs_surface(knots: (mt::KnotVec, mt::KnotVec), rows: Vec<Vec<mt::Vector4>>) -> Result<mt::Surface> {
    let s = mt::BSplineSurface::try_new(knots, rows).map_err(fail)?;
    Ok(mt::Surface::NurbsSurface(mt::NurbsSurface::new(s)))
}

/// geom's tensor surface as truck's.
pub(crate) fn surface(s: &NurbsSurface) -> Result<mt::Surface> {
    let [nu, nv] = s.count();
    let [ku, kv] = s.knots();
    let rows: Vec<Vec<mt::Vector4>> = (0..nu).map(|i| (0..nv).map(|j| h4(s.point(i, j))).collect()).collect();
    nurbs_surface((mt::KnotVec::from(ku.clone()), mt::KnotVec::from(kv.clone())), rows)
}

const BAD_TENSOR_BOUNDARY: &str = "短いノット区間の曲面で境界と頂点が一致しません";

/// Truck's topology constructors validate connectivity, not geometric
/// endpoint agreement. Only these freshly authored, full clamped patches
/// have a known correspondence between curve endpoints and corner vertices.
fn check_clustered_tensor_endpoints(s: &NurbsSurface) -> bool {
    let degree = s.degree();
    let clamped = |i: usize| {
        let k = &s.knots()[i];
        let n = degree[i] + 1;
        k.len() >= 2 * n && k[..n].iter().all(|x| *x == k[0]) && k[k.len() - n..].iter().all(|x| *x == k[k.len() - 1])
    };
    clamped(0)
        && clamped(1)
        && s.knots().iter().any(|knots| {
            knots.windows(2).any(|u| {
                let interval = u[1] - u[0];
                interval > 0. && interval <= mt::TOLERANCE
            })
        })
}

fn tensor_endpoints_match(a: mt::Point3, b: mt::Point3) -> bool {
    let delta = a.distance(b);
    delta.is_finite() && delta <= mt::TOLERANCE
}

/// One face of a whole tensor surface: its four boundary curves as edges, sharing the corners.
/// This is what a patch built as a single control net (`bridge`, `boundary`, the T-spline sheet)
/// hands to the B-rep.
pub(crate) fn tensor_face(s: &NurbsSurface) -> Result<mt::Face> {
    let [nu, nv] = s.count();
    if nu < 2 || nv < 2 {
        return Err(fail("a face needs at least 2 x 2 control points"));
    }
    let [ku, kv] = s.knots();
    let corners = [s.point(0, 0), s.point(nu - 1, 0), s.point(nu - 1, nv - 1), s.point(0, nv - 1)];
    let mut v: Vec<mt::Vertex> = Vec::with_capacity(4);
    for c in corners {
        let p = c.project().ok_or_else(|| fail("a corner has no position"))?;
        v.push(mt::builder::vertex(p3(p)));
    }
    let row = |j: usize| -> Vec<HPoint> { (0..nu).map(|i| s.point(i, j)).collect() };
    let column = |i: usize| -> Vec<HPoint> { (0..nv).map(|j| s.point(i, j)).collect() };
    let (Some(v0), Some(v1), Some(v2), Some(v3)) = (v.first(), v.get(1), v.get(2), v.get(3)) else { return Err(fail("corners")) };
    let check_endpoints = check_clustered_tensor_endpoints(s);
    let edge = |a: &mt::Vertex, b: &mt::Vertex, c: mt::Curve| {
        if check_endpoints {
            let (first, last) = c.range_tuple();
            if !tensor_endpoints_match(c.subs(first), a.point()) || !tensor_endpoints_match(c.subs(last), b.point()) {
                return Err(fail(BAD_TENSOR_BOUNDARY));
            }
        }
        mt::Edge::try_new(a, b, c).map_err(fail)
    };
    let bottom = edge(v0, v1, nurbs_curve(mt::KnotVec::from(ku.clone()), &row(0))?)?;
    let right = edge(v1, v2, nurbs_curve(mt::KnotVec::from(kv.clone()), &column(nu - 1))?)?;
    let top = edge(v3, v2, nurbs_curve(mt::KnotVec::from(ku.clone()), &row(nv - 1))?)?;
    let left = edge(v0, v3, nurbs_curve(mt::KnotVec::from(kv.clone()), &column(0))?)?;
    let native = surface(s)?;
    if check_endpoints {
        let [[low_u, high_u], [low_v, high_v]] = s.domain();
        let samples = [(low_u, low_v, v0), (high_u, low_v, v1), (high_u, high_v, v2), (low_u, high_v, v3)];
        if samples.into_iter().any(|(u, v, vertex)| !tensor_endpoints_match(native.subs(u, v), vertex.point())) {
            return Err(fail(BAD_TENSOR_BOUNDARY));
        }
    }
    let wire: mt::Wire = vec![bottom, right, top.inverse(), left.inverse()].into();
    mt::Face::try_new(vec![wire], native).map_err(fail)
}

#[cfg(test)]
mod endpoint_guard_tests {
    use super::*;
    use solidcraft_geom::Vec3;

    fn panel(scale: f64, short_u: bool, coincident_start: bool) -> NurbsSurface {
        let k = vec![0., 0., 0., 0., 6e-7 * scale, 0.5 * scale, 0.5 * scale, 0.5 * scale, scale, scale, scale, scale];
        let linear = vec![0., 0., 1., 1.];
        let points = [1., 1.25, 1.5, 1.75, 1.5, 1.25, 1., 1.];
        let h = |i: usize, z| {
            let x = if coincident_start && i == 1 { 0. } else { i as f64 };
            HPoint::weighted(Vec3::new(x, 0.2 * (x * std::f64::consts::PI / 7.).sin(), z), points[i])
        };
        if short_u {
            let ctrl = [0., 1.].into_iter().flat_map(|z| (0..8).map(move |i| h(i, z))).collect();
            NurbsSurface::from_homogeneous([3, 1], [k, linear], ctrl).unwrap()
        } else {
            let ctrl = (0..8).flat_map(|i| [h(i, 0.), h(i, 1.)]).collect();
            NurbsSurface::from_homogeneous([1, 3], [linear, k], ctrl).unwrap()
        }
    }

    #[test]
    fn authored_tensor_short_u_and_v_report_inconsistent_boundary() {
        for short_u in [true, false] {
            let invalid = panel(1., short_u, false);
            assert!(check_clustered_tensor_endpoints(&invalid));
            let Err(error) = tensor_face(&invalid) else {
                panic!("accepted mismatching boundary U={short_u}");
            };
            assert!(error.to_string().contains(BAD_TENSOR_BOUNDARY), "{error}");
        }
    }

    #[test]
    fn valid_clustered_and_wide_tensor_patches_still_build() {
        for short_u in [true, false] {
            for (scale, coincident_start) in [(1., true), (16., false)] {
                let authored = panel(scale, short_u, coincident_start);
                assert_eq!(check_clustered_tensor_endpoints(&authored), scale == 1.);
                let face = tensor_face(&authored).unwrap_or_else(|e| panic!("U={short_u} scale={scale}: {e}"));
                let edges: Vec<_> = face.edge_iter().map(|e| e.absolute_clone()).collect();
                assert_eq!(edges.len(), 4);
                assert!(edges.iter().all(|e| e.is_geometric_consistent()));
                let [[a, b], [c, d]] = authored.domain();
                let support = face.surface();
                for (u, v) in [(a, c), (b, c), (a, d), (b, d)] {
                    assert!(tensor_endpoints_match(support.subs(u, v), p3(authored.eval(u, v).unwrap())));
                }
            }
        }
    }
}
