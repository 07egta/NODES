//! Repeated cold nearest-point searches on one surface, answered as truck answers them.
//!
//! With no hint, truck pre-searches a surface by evaluating it on a fixed parameter grid for
//! every query (101 × 101 points for a revolved surface, 51 × 51 for a B-spline or NURBS one)
//! and starts its Newton search at the nearest grid point. Fitting a moved edge or measuring an
//! edge's seam asks hundreds of such queries of the same face, and those grid evaluations were
//! most of the time of Offset Surface, Thicken and the seam inspections. [`NearestSearch`]
//! evaluates the grid once, picks the nearest grid point in the same order with the same
//! comparison, and runs the same search from it, so every answer is bit-identical to
//! `surface.search_nearest_parameter(point, None, trials)`.

use std::sync::OnceLock;

use mt::{BoundedSurface, MetricSpace, ParametricSurface, SearchNearestParameter};
use truck_modeling as mt;

/// truck-modeling's pre-search division for a revolved surface.
const REVOLVED_DIVISION: usize = 100;
/// truck-geometry's `PRESEARCH_DIVISION`, used for B-spline and NURBS surfaces.
const NURBS_DIVISION: usize = 50;

/// One surface with its pre-search grid, evaluated on the first cold query.
pub(crate) struct NearestSearch {
    surface: mt::Surface,
    /// Parameters and the surface point there, in the order truck walks its grid (empty for a
    /// plane, which truck solves directly).
    grid: OnceLock<Vec<((f64, f64), mt::Point3)>>,
}

impl NearestSearch {
    pub(crate) fn new(surface: mt::Surface) -> NearestSearch {
        NearestSearch { surface, grid: OnceLock::new() }
    }

    pub(crate) fn surface(&self) -> &mt::Surface {
        &self.surface
    }

    /// `self.surface().search_nearest_parameter(point, None, trials)`, bit for bit.
    pub(crate) fn nearest(&self, point: mt::Point3, trials: usize) -> Option<(f64, f64)> {
        let grid = self.grid.get_or_init(|| presearch_grid(&self.surface));
        if grid.is_empty() {
            return self.surface.search_nearest_parameter(point, None, trials);
        }
        // As `truck_geotrait::algo::surface::presearch` keeps the first strictly nearer point.
        let mut hint = (0.0, 0.0);
        let mut min = f64::INFINITY;
        for &(uv, at) in grid {
            let dist = at.distance2(point);
            if dist < min {
                min = dist;
                hint = uv;
            }
        }
        // A parameter hint skips truck's pre-search and goes straight to the same search.
        self.surface.search_nearest_parameter(point, hint, trials)
    }
}

/// The grid truck's cold search of `surface` evaluates, empty where it evaluates none.
fn presearch_grid(surface: &mt::Surface) -> Vec<((f64, f64), mt::Point3)> {
    match surface {
        mt::Surface::Plane(_) => Vec::new(),
        mt::Surface::BSplineSurface(s) => grid(s.range_tuple(), NURBS_DIVISION, |u, v| s.subs(u, v)),
        mt::Surface::NurbsSurface(s) => grid(s.range_tuple(), NURBS_DIVISION, |u, v| s.subs(u, v)),
        mt::Surface::RevolutedCurve(s) => grid(s.range_tuple(), REVOLVED_DIVISION, |u, v| s.subs(u, v)),
    }
}

/// `truck_geotrait::algo::surface::presearch`'s parameters, with the point at each.
fn grid(((u0, u1), (v0, v1)): ((f64, f64), (f64, f64)), division: usize, at: impl Fn(f64, f64) -> mt::Point3) -> Vec<((f64, f64), mt::Point3)> {
    let mut out = Vec::with_capacity((division + 1) * (division + 1));
    for i in 0..=division {
        for j in 0..=division {
            let p = i as f64 / division as f64;
            let q = j as f64 / division as f64;
            let u = u0 * (1.0 - p) + u1 * p;
            let v = v0 * (1.0 - q) + v1 * q;
            out.push(((u, v), at(u, v)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{Body, from_p3, p3};
    use crate::{box_solid, fillet, offset_surface, sphere};
    use mt::{BoundedCurve, ParametricCurve};
    use solidcraft_geom::Vec3;

    /// Every face of `body` against truck's own cold search: points along its edges and at
    /// their mean, moved off the face either way from `centre`, sideways, and far away.
    /// Returns the queries made and the surface kinds seen (plane, B-spline, NURBS, revolved).
    fn same_as_truck(body: &Body, centre: Vec3) -> (usize, [bool; 4]) {
        let bits = |uv: Option<(f64, f64)>| uv.map(|(u, v)| (u.to_bits(), v.to_bits()));
        let (mut queries, mut kinds) = (0, [false; 4]);
        for face in body.solid.face_iter() {
            let s = face.surface();
            let kind = match s {
                mt::Surface::Plane(_) => 0,
                mt::Surface::BSplineSurface(_) => 1,
                mt::Surface::NurbsSurface(_) => 2,
                mt::Surface::RevolutedCurve(_) => 3,
            };
            kinds[kind] = true;
            let search = NearestSearch::new(s.clone());
            let mut probes = Vec::new();
            for e in face.absolute_boundaries().iter().flat_map(|w| w.edge_iter()) {
                let c = e.curve();
                let (t0, t1) = c.range_tuple();
                for k in 0..=12 {
                    probes.push(from_p3(c.subs(t0 + (t1 - t0) * k as f64 / 12.0)));
                }
            }
            let n = probes.len() as f64;
            probes.push(probes.iter().fold(Vec3::ZERO, |a, p| a + *p) * (1.0 / n));
            for q in probes {
                let out = q - centre;
                for p in [q, centre + out * 1.05, centre + out * 0.95, q + Vec3::new(0.3, -0.2, 0.1), centre + out * 20.0] {
                    let want = s.search_nearest_parameter(p3(p), None, 100);
                    assert_eq!(bits(search.nearest(p3(p), 100)), bits(want), "kind {kind} at {p:?}");
                    queries += 1;
                }
            }
        }
        (queries, kinds)
    }

    /// The kept grid answers exactly as truck's own search, query for query, on every kind of
    /// surface: a box's planes, a sphere's revolved patches, a fillet's rounds and the fitted
    /// B-splines of an offset sphere.
    #[test]
    fn kept_presearch_grid_answers_bit_for_bit_as_truck() {
        let centre = Vec3::new(1.0, -2.0, 0.5);
        let ball = sphere(centre, 10.0).unwrap();
        let block = box_solid(Vec3::new(-3.0, -4.0, -5.0), Vec3::new(6.0, 7.0, 8.0)).unwrap();
        let rounded = fillet(&block, &[Vec3::new(6.0, 7.0, 1.5)], 2.0).unwrap();
        let moved = offset_surface(&ball, &[0], 0.5, 0.01).unwrap();
        let mut seen = [false; 4];
        let mut queries = 0;
        for (body, at) in [(&ball, centre), (&block, Vec3::new(1.5, 1.5, 1.5)), (&rounded, Vec3::new(1.5, 1.5, 1.5)), (&moved, centre)] {
            let (count, kinds) = same_as_truck(body, at);
            queries += count;
            for (s, k) in seen.iter_mut().zip(kinds) {
                *s |= k;
            }
        }
        assert!(seen.iter().all(|s| *s), "kinds seen {seen:?}");
        assert!(queries > 2000, "{queries} queries");
    }
}
