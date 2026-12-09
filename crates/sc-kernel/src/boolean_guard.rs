//! The check every Boolean retry's result must pass before it is returned (issue #616).
//!
//! A retry moves things about (the tool nudged, faces pushed apart, pieces cut off and glued
//! back), so its result is held to what a join or a cut can do at all:
//! - it is closed;
//! - an intersection keeps only material inside both operands and has no new boundary away from them;
//! - these are sampled rejection checks, not certificates of geometric validity;
//! - a join never loses volume and a cut never gains any;
//! - outside the tool's box nothing changes: there, the result's surface is the target's and
//!   the target's surface is the result's. A join or a cut can only change the target where the
//!   tool is, so geometry anywhere else (a slit through a wall, a face moved) is wrong.
//!
//! A result that fails is refused with an error: a wrong result that looks right is worse.

use solidcraft_geom::{Aabb3, Mesh, Vec3};

use crate::body::Body;
use crate::{BoolOp, KernelError, Result};

/// Most triangles sampled from each surface (evenly spaced through the mesh).
const MAX_SAMPLES: usize = 20_000;

/// Distance from `p` to the triangle `abc`.
pub(crate) fn point_triangle_dist(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f64 {
    let n = (b - a).cross(c - a);
    let Some(nn) = n.normalized() else {
        return [(a, b), (b, c), (c, a)].iter().map(|(u, v)| p.dist_to_segment(*u, *v)).fold(f64::INFINITY, f64::min);
    };
    let h = (p - a).dot(nn);
    let q = p - nn * h;
    let inside = [(a, b), (b, c), (c, a)].iter().all(|(u, v)| (*v - *u).cross(q - *u).dot(n) >= 0.0);
    if inside { h.abs() } else { [(a, b), (b, c), (c, a)].iter().map(|(u, v)| p.dist_to_segment(*u, *v)).fold(f64::INFINITY, f64::min) }
}

/// The triangles of a mesh in a uniform grid of cells, each listing the triangles within `reach`
/// of it, to answer "is this point within `reach` of the surface?".
struct Near<'a> {
    mesh: &'a Mesh,
    min: Vec3,
    cell: f64,
    dims: [usize; 3],
    cells: Vec<Vec<u32>>,
    reach: f64,
}

impl<'a> Near<'a> {
    fn new(mesh: &'a Mesh, reach: f64) -> Option<Self> {
        let bounds = mesh.bounds();
        if bounds.is_empty() {
            return None;
        }
        let min = bounds.min - Vec3::new(reach, reach, reach);
        let size = bounds.size() + Vec3::new(2.0 * reach, 2.0 * reach, 2.0 * reach);
        // About a few triangles a cell, at most 64^3 cells.
        let n = (mesh.triangles.len().max(1) as f64).cbrt().clamp(1.0, 64.0);
        let cell = (size.x.max(size.y).max(size.z) / n).max(reach * 2.0).max(1e-9);
        let dims = [size.x, size.y, size.z].map(|s| ((s / cell).ceil() as usize).clamp(1, 256));
        let mut cells = vec![Vec::new(); dims[0] * dims[1] * dims[2]];
        for (i, t) in mesh.triangles.iter().enumerate() {
            let Some(tri) = mesh.tri(t) else { continue };
            let mut bx = Aabb3::EMPTY;
            for p in tri {
                bx.add(p);
            }
            let lo = Self::index(min, cell, dims, bx.min - Vec3::new(reach, reach, reach));
            let hi = Self::index(min, cell, dims, bx.max + Vec3::new(reach, reach, reach));
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        if let Some(c) = cells.get_mut((x * dims[1] + y) * dims[2] + z) {
                            c.push(i as u32);
                        }
                    }
                }
            }
        }
        Some(Near { mesh, min, cell, dims, cells, reach })
    }

    fn index(min: Vec3, cell: f64, dims: [usize; 3], p: Vec3) -> [usize; 3] {
        let d = p - min;
        let f = |v: f64, n: usize| ((v / cell).floor().max(0.0) as usize).min(n - 1);
        [f(d.x, dims[0]), f(d.y, dims[1]), f(d.z, dims[2])]
    }

    fn close(&self, p: Vec3) -> bool {
        let d = p - self.min;
        let s = [d.x, d.y, d.z];
        if s.iter().zip(self.dims).any(|(v, n)| *v < 0.0 || *v > self.cell * n as f64) {
            return false;
        }
        let [x, y, z] = Self::index(self.min, self.cell, self.dims, p);
        let Some(list) = self.cells.get((x * self.dims[1] + y) * self.dims[2] + z) else { return false };
        list.iter().any(|&t| {
            self.mesh.triangles.get(t as usize).and_then(|t| self.mesh.tri(t)).is_some_and(|[a, b, c]| point_triangle_dist(p, a, b, c) <= self.reach)
        })
    }
}

/// A point of `from`'s surface outside `region` that is not on `onto`'s surface (within
/// `reach`), if there is one.
fn stray_point(from: &Mesh, onto: &Near, region: &Aabb3) -> Option<Vec3> {
    let step = from.triangles.len().div_ceil(MAX_SAMPLES).max(1);
    from.triangles.iter().step_by(step).filter_map(|t| from.tri(t)).find_map(|[a, b, c]| {
        let p = (a + b + c) / 3.0;
        let outside =
            p.x < region.min.x || p.y < region.min.y || p.z < region.min.z || p.x > region.max.x || p.y > region.max.y || p.z > region.max.z;
        (outside && !onto.close(p)).then_some(p)
    })
}

/// Sample a source boundary that should survive the regularized Boolean. A point
/// within the chord allowance of the other operand is ambiguous (coincidence,
/// contact, or seam), so do not classify it by mesh parity. Build the inside
/// index only if a missing, unambiguous point actually needs classification.
fn missing_required_point(from: &Mesh, other: &Near<'_>, other_mesh: &Mesh, result: &Near<'_>, keep_inside: bool) -> Option<Vec3> {
    let step = from.triangles.len().div_ceil(MAX_SAMPLES).max(1);
    let mut inside = None;
    for [a, b, c] in from.triangles.iter().step_by(step).filter_map(|tri| from.tri(tri)) {
        let p = a + (b - a) / 3.0 + (c - a) / 3.0;
        if other.close(p) || result.close(p) {
            continue;
        }
        if inside.get_or_insert_with(|| other_mesh.inside_index()).contains(p) == keep_inside {
            return Some(p);
        }
    }
    None
}

/// The smallest radius of a body's cylinders, spheres and tori (their tubes).
fn smallest_radius(body: &Body) -> Option<f64> {
    use crate::surface_kind::{FaceSurface, face_surface};
    (0..body.face_count())
        .filter_map(|i| match face_surface(body, i)? {
            FaceSurface::Cylinder { radius, .. } | FaceSurface::Sphere { radius, .. } => Some(radius),
            FaceSurface::Torus { minor, .. } => Some(minor),
            _ => None,
        })
        .filter(|r| r.is_finite() && *r > 0.0)
        .min_by(f64::total_cmp)
}

fn bad(op: BoolOp, what: String) -> KernelError {
    let verb = match op {
        BoolOp::Union => "join",
        BoolOp::Cut => "cut",
        BoolOp::Intersect => "intersect",
    };
    KernelError::Failed(format!(
        "the {verb} could not be computed reliably: {what}. The result was refused rather than kept wrong; \
         where the bodies only touch (faces flush with each other), overlapping them slightly usually helps"
    ))
}

/// Check the result of a Boolean that needed a retry (see the module docs). `result` is `None`
/// for an empty result.
pub(crate) fn check_retry(a: &Body, b: &Body, op: BoolOp, result: Option<&Body>) -> Result<()> {
    check_candidate(a, b, op, result, false)
}

/// Stronger necessary conditions for the strict API; samples can reject but never
/// certify an arbitrary curved B-rep. Tessellation is for validation only.
pub(crate) fn check_strict(a: &Body, b: &Body, op: BoolOp, result: &Body) -> Result<()> {
    if a.is_mesh() || b.is_mesh() || result.is_mesh() {
        return Err(bad(op, "strict validation requires native B-reps".into()));
    }
    check_candidate(a, b, op, Some(result), true)
}

fn check_candidate(a: &Body, b: &Body, op: BoolOp, result: Option<&Body>, strict: bool) -> Result<()> {
    if a.is_mesh() || b.is_mesh() {
        return Ok(());
    }
    let Some(r) = result else {
        // Empty intersection cannot be certified by this sampled guard. Preserve the legacy
        // caller's empty-candidate handling; the checked API reports it as ambiguous.
        if op == BoolOp::Intersect {
            return Ok(());
        }
        // Nothing left: only a cut whose tool covers the whole target (to within the meshes'
        // chords: a tool touching a round side of the target).
        let chord = a.size().max(b.size()) * 1e-3;
        let (Ok(ma), Ok(mb)) = (a.tessellate(chord), b.tessellate(chord)) else {
            return Err(bad(op, "the empty result could not be checked".into()));
        };
        let (ba, bb) = (ma.bounds(), mb.bounds());
        let tol = 2.0 * chord;
        let within = ba.min.x >= bb.min.x - tol
            && ba.min.y >= bb.min.y - tol
            && ba.min.z >= bb.min.z - tol
            && ba.max.x <= bb.max.x + tol
            && ba.max.y <= bb.max.y + tol
            && ba.max.z <= bb.max.z + tol;
        return if op == BoolOp::Cut && within { Ok(()) } else { Err(bad(op, "it came out empty".into())) };
    };
    if r.is_mesh()
        || r.solid.boundaries().is_empty()
        || r.solid.boundaries().iter().any(|s| s.shell_condition() != truck_modeling::ShellCondition::Closed)
    {
        return Err(bad(op, "the result is not closed".into()));
    }
    let size = a.size().max(b.size());
    let t = (size * 2e-4).max(1e-5);
    let (Ok(ma), Ok(mb), Ok(mr)) = (a.tessellate_with(t, true), b.tessellate_with(t, true), r.tessellate_with(t, true)) else {
        return Err(bad(op, "the result could not be checked".into()));
    };
    // A mesh as coarse as `t` on a round smaller than it has no inside to speak of (a through
    // hole 0.13 mm across in a 900 mm slab measured −30272 mm³, #1255): the volumes are measured
    // at a tenth of the bodies' smallest radius, where that is finer. All three at the same
    // tolerance, so the chords' error on the faces they share cancels. `scale` refines it all.
    let finest = [a, b, r].iter().filter_map(|x| smallest_radius(x)).fold(f64::INFINITY, f64::min);
    let fine = if finest * 0.1 < t { (finest * 0.1).max(t * 1e-2) } else { t };
    let volume = |body: &Body, mesh: &Mesh, scale: f64| -> Result<f64> {
        if fine == t && scale == 1.0 {
            return Ok(mesh.measure().volume);
        }
        body.tessellate_with(fine * scale, true).map(|m| m.measure().volume).map_err(|_| bad(op, "the result could not be checked".into()))
    };
    let judge = |scale: f64| -> Result<(bool, f64, f64, f64)> {
        let (va, vb, vr) = (volume(a, &ma, scale)?, volume(b, &mb, scale)?, volume(r, &mr, scale)?);
        // The larger operand must not give an intersection an unlimited error budget.
        let slack = if op == BoolOp::Intersect { 2e-4 * va.min(vb) } else { 2e-4 * (va.abs() + vb.abs()) + 1e-9 };
        let ok = [va, vb, vr].iter().all(|v| v.is_finite() && *v > 0.0)
            && match op {
                BoolOp::Union => vr >= va.max(vb) - slack && vr <= va + vb + slack,
                BoolOp::Cut => vr <= va + slack && vr >= va - vb - slack,
                BoolOp::Intersect => vr <= va.min(vb) + slack,
            };
        Ok((ok, va, vb, vr))
    };
    // A volume out of bounds is measured again ten times finer before it refuses the result:
    // the coarse meshes of a part with many rounds can be off by more than the slack (a 0.8 mm
    // hole through a plastic part's wall measured 6.8 mm³ more than the part, #1255).
    let (mut volume_ok, mut va, mut vb, mut vr) = judge(1.0)?;
    if !volume_ok {
        (volume_ok, va, vb, vr) = judge(0.1)?;
    }
    if !volume_ok {
        let what = match op {
            BoolOp::Union => format!("the joined body's volume would be {vr:.4} mm³ (the target is {va:.4} mm³, the tool {vb:.4} mm³)"),
            BoolOp::Cut => format!("the cut body's volume would be {vr:.4} mm³ (the target is {va:.4} mm³, the tool {vb:.4} mm³)"),
            BoolOp::Intersect => format!("the intersection volume would be {vr:.4} mm³ (operands {va:.4} and {vb:.4} mm³)"),
        };
        return Err(bad(op, what));
    }
    if op == BoolOp::Intersect {
        // An intersection is a subset of BOTH bodies. Boxes are only a necessary condition;
        // checking sampled boundary points against both source surfaces also detects invented faces.
        let reach = 3.0 * t + size * 1e-5;
        let (ba, bb, br) = (ma.bounds(), mb.bounds(), mr.bounds());
        if !box_within(&br, &ba, reach) || !box_within(&br, &bb, reach) {
            return Err(bad(op, "the intersection extends outside an operand's bounds".into()));
        }
        let (Some(near_a), Some(near_b)) = (Near::new(&ma, reach), Near::new(&mb, reach)) else {
            return Err(bad(op, "the intersection boundary could not be checked".into()));
        };
        let step = mr.triangles.len().div_ceil(MAX_SAMPLES).max(1);
        let mut inside_a = None;
        let mut inside_b = None;
        for tri in mr.triangles.iter().step_by(step) {
            let Some([a, b, c]) = mr.tri(tri) else {
                return Err(bad(op, "invalid intersection triangle".into()));
            };
            let p = a + (b - a) / 3.0 + (c - a) / 3.0;
            if ![p.x, p.y, p.z].iter().all(|v| v.is_finite()) {
                return Err(bad(op, "non-finite intersection boundary".into()));
            }
            let on_a = near_a.close(p);
            let on_b = near_b.close(p);
            if !on_a && !on_b {
                return Err(bad(op, format!("intersection boundary away from both operands at ({:.3}, {:.3}, {:.3})", p.x, p.y, p.z)));
            }
            // Lying on A is not enough: the point must also lie in or on B,
            // and conversely. Bounding boxes cannot detect holes or disconnected
            // pieces. Do not use parity within the chord allowance of either face.
            if (!on_a && !inside_a.get_or_insert_with(|| ma.inside_index()).contains(p))
                || (!on_b && !inside_b.get_or_insert_with(|| mb.inside_index()).contains(p))
            {
                return Err(bad(op, format!("intersection boundary outside an operand at ({:.3}, {:.3}, {:.3})", p.x, p.y, p.z)));
            }
        }
        if strict {
            let Some(near_r) = Near::new(&mr, reach) else {
                return Err(bad(op, "the intersection boundary could not be checked".into()));
            };
            if let Some(p) =
                missing_required_point(&ma, &near_b, &mb, &near_r, true).or_else(|| missing_required_point(&mb, &near_a, &ma, &near_r, true))
            {
                return Err(bad(op, format!("intersection loses an interior source boundary at ({:.3}, {:.3}, {:.3})", p.x, p.y, p.z)));
            }
        }
        return Ok(());
    }
    // Outside the tool's box (with room for the meshes' chords and a nudge) the result's
    // surface and the target's must be the same.
    let reach = 3.0 * t + size * 1e-5;
    let mut region = mb.bounds();
    region.min -= Vec3::new(reach, reach, reach) * 2.0;
    region.max += Vec3::new(reach, reach, reach) * 2.0;
    let (Some(near_a), Some(near_r)) = (Near::new(&ma, reach), Near::new(&mr, reach)) else {
        return Err(bad(op, "the result could not be checked".into()));
    };
    let at = |p: Vec3| format!("({:.3}, {:.3}, {:.3})", p.x, p.y, p.z);
    if strict {
        // The boundary of a regularized solid Boolean lies on a source boundary.
        // A cut cannot extend past A, nor a union past the combined operand bounds.
        let mut outer = ma.bounds();
        let bb = mb.bounds();
        if op == BoolOp::Union {
            outer.add(bb.min);
            outer.add(bb.max);
        }
        if !box_within(&mr.bounds(), &outer, reach) {
            return Err(bad(op, "result bounds exceed the allowed operand bounds".into()));
        }
        let Some(near_b) = Near::new(&mb, reach) else {
            return Err(bad(op, "the tool boundary could not be checked".into()));
        };
        let step = mr.triangles.len().div_ceil(MAX_SAMPLES).max(1);
        let mut inside_a = None;
        let mut inside_b = None;
        for tri in mr.triangles.iter().step_by(step) {
            let Some([p0, p1, p2]) = mr.tri(tri) else {
                return Err(bad(op, "invalid result triangle".into()));
            };
            let p = p0 + (p1 - p0) / 3.0 + (p2 - p0) / 3.0;
            if ![p.x, p.y, p.z].iter().all(|v| v.is_finite()) {
                return Err(bad(op, "non-finite result boundary".into()));
            }
            let on_a = near_a.close(p);
            let on_b = near_b.close(p);
            if !on_a && !on_b {
                return Err(bad(op, format!("new boundary away from both operands at {}", at(p))));
            }
            // Away from the other operand's surface, a union must not retain
            // an interior face. A cut may keep tool faces only inside A and
            // must not keep target faces strictly inside the tool.
            let wrong_side = if op == BoolOp::Union {
                (!on_a && inside_a.get_or_insert_with(|| ma.inside_index()).contains(p))
                    || (!on_b && inside_b.get_or_insert_with(|| mb.inside_index()).contains(p))
            } else {
                (!on_a && !inside_a.get_or_insert_with(|| ma.inside_index()).contains(p))
                    || (!on_b && inside_b.get_or_insert_with(|| mb.inside_index()).contains(p))
            };
            if wrong_side {
                return Err(bad(op, format!("result boundary on the wrong side of an operand at {}", at(p))));
            }
        }
        // The reverse test detects missing components and cavities that pass
        // loose volume bounds. A's exposed boundary survives both operations.
        // B's exposed boundary survives union; its interior boundary survives cut.
        if let Some(p) = missing_required_point(&ma, &near_b, &mb, &near_r, false)
            .or_else(|| missing_required_point(&mb, &near_a, &ma, &near_r, op == BoolOp::Cut))
        {
            return Err(bad(op, format!("result loses a required source boundary at {}", at(p))));
        }
    }
    if let Some(p) = stray_point(&mr, &near_a, &region) {
        return Err(bad(op, format!("it would change the body away from the tool, at {} (outside the tool's region)", at(p))));
    }
    if let Some(p) = stray_point(&ma, &near_r, &region) {
        return Err(bad(op, format!("it would remove part of the body away from the tool, at {} (outside the tool's region)", at(p))));
    }
    Ok(())
}

/// Necessary, not sufficient, containment of finite mesh bounds.
fn box_within(inner: &Aabb3, outer: &Aabb3, reach: f64) -> bool {
    !inner.is_empty()
        && !outer.is_empty()
        && [
            inner.min.x,
            inner.min.y,
            inner.min.z,
            inner.max.x,
            inner.max.y,
            inner.max.z,
            outer.min.x,
            outer.min.y,
            outer.min.z,
            outer.max.x,
            outer.max.y,
            outer.max.z,
            reach,
        ]
        .iter()
        .all(|x| x.is_finite())
        && inner.min.x >= outer.min.x - reach
        && inner.min.y >= outer.min.y - reach
        && inner.min.z >= outer.min.z - reach
        && inner.max.x <= outer.max.x + reach
        && inner.max.y <= outer.max.y + reach
        && inner.max.z <= outer.max.z + reach
}

#[cfg(test)]
mod omega92_tests {
    use super::*;
    use crate::box_solid;

    fn bx(x: f64, y: f64, z: f64, side: f64) -> Body {
        box_solid(Vec3::new(x, y, z), Vec3::new(x + side, y + side, z + side)).unwrap()
    }

    #[test]
    fn intersection_retry_rejects_invalid_candidates() {
        let a = bx(0., 0., 0., 10.);
        let b = bx(5., 0., 0., 10.);
        let oversized = bx(0., 0., 0., 15.);
        let far = bx(40., 0., 0., 1.);
        let invented = bx(6., 2., 2., 1.);
        for candidate in [&oversized, &far, &invented] {
            assert!(check_retry(&a, &b, BoolOp::Intersect, Some(candidate)).is_err());
        }
        let correct = box_solid(Vec3::new(5., 0., 0.), Vec3::new(10., 10., 10.)).unwrap();
        assert!(check_retry(&a, &b, BoolOp::Intersect, Some(&correct)).is_ok());
    }
}

#[cfg(test)]
mod omega06_tests {
    use super::*;
    use crate::box_solid;

    #[test]
    fn strict_union_rejects_discarded_exposed_tool() {
        let a = box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.)).unwrap();
        let b = box_solid(Vec3::new(8., 2., 2.), Vec3::new(13., 7., 7.)).unwrap();
        // A alone meets the old loose volume bounds and preserves A outside B.
        assert!(check_retry(&a, &b, BoolOp::Union, Some(&a)).is_ok());
        assert!(check_strict(&a, &b, BoolOp::Union, &a).is_err());
    }

    #[test]
    fn strict_cut_rejects_invented_cut_face() {
        let a = box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.)).unwrap();
        let b = box_solid(Vec3::new(5., -1., -1.), Vec3::new(15., 11., 11.)).unwrap();
        let wrong = box_solid(Vec3::ZERO, Vec3::new(8., 10., 10.)).unwrap();
        let right = box_solid(Vec3::ZERO, Vec3::new(5., 10., 10.)).unwrap();
        assert!(check_retry(&a, &b, BoolOp::Cut, Some(&wrong)).is_ok());
        assert!(check_strict(&a, &b, BoolOp::Cut, &wrong).is_err());
        assert!(check_strict(&a, &b, BoolOp::Cut, &right).is_ok());
    }
}

#[cfg(test)]
mod membership_tests {
    use super::*;
    use crate::{boolean, box_solid};

    fn bx(min: [f64; 3], max: [f64; 3]) -> Body {
        box_solid(Vec3::new(min[0], min[1], min[2]), Vec3::new(max[0], max[1], max[2])).unwrap()
    }

    #[test]
    fn intersection_rejects_a_body_in_a_gap_between_disconnected_operands() {
        // A is wholly between B's two pieces. Its bounds fit B's combined
        // bounds, its volume is smaller, and every candidate face lies on A.
        // Neither source-boundary proximity nor volume/bounds can reject it.
        for shift in [0.0, 1000.0, -1000.0] {
            let a = bx([shift, 0., 0.], [shift + 2., 2., 2.]);
            let left = bx([shift - 5., -1., -1.], [shift - 2., 3., 3.]);
            let right = bx([shift + 4., -1., -1.], [shift + 7., 3., 3.]);
            let b = crate::ops::join_pieces(vec![left, right]).unwrap().unwrap();
            assert!(check_retry(&a, &b, BoolOp::Intersect, Some(&a)).is_err());
            assert!(check_retry(&b, &a, BoolOp::Intersect, Some(&a)).is_err());
        }
    }

    #[test]
    fn intersection_keeps_a_valid_slice_for_both_operand_orders() {
        let a = bx([0., 0., 0.], [2., 2., 2.]);
        let left = bx([-5., -1., -1.], [-2., 3., 3.]);
        let right = bx([1., -1., -1.], [7., 3., 3.]);
        let b = crate::ops::join_pieces(vec![left, right]).unwrap().unwrap();
        let expected = bx([1., 0., 0.], [2., 2., 2.]);
        assert!(check_strict(&a, &b, BoolOp::Intersect, &expected).is_ok());
        assert!(check_strict(&b, &a, BoolOp::Intersect, &expected).is_ok());
    }

    #[test]
    fn strict_cut_requires_the_small_internal_tool_boundary() {
        let a = bx([0., 0., 0.], [100., 100., 100.]);
        let b = bx([40., 40., 40.], [42., 42., 42.]);
        // Returning A unchanged meets volume bounds, because the missing 8 mm³
        // cavity is much smaller than the allowed tessellation volume slack.
        assert!(check_strict(&a, &b, BoolOp::Cut, &a).is_err());
        let correct = boolean(&a, &b, BoolOp::Cut).unwrap().unwrap();
        assert!(check_strict(&a, &b, BoolOp::Cut, &correct).is_ok());
        // The cavity's surface is strictly inside A, so it is not a union boundary.
        assert!(check_strict(&a, &b, BoolOp::Union, &correct).is_err());
        assert!(check_strict(&a, &b, BoolOp::Union, &a).is_ok());
    }
}
