//! Offset surfaces (Surface › Offset): faces of a body copied out at a signed distance along
//! their normals, as a new surface body. Planes and circular cylinders move exactly (as Thicken
//! moves them); any other face gets a B-spline surface fitted through offset samples on a grid,
//! refined until it is within a tolerance of the true offset everywhere it is checked. An
//! offset approaching a sampled concave radius is refused to avoid folding the face over.
//! Sampling does not certify the absence of folds. Neighbouring faces moved to the
//! same place along their shared edge (meeting smoothly) keep sharing it; across a sharp edge
//! they come apart. Faces that close up make a solid.

use std::collections::HashMap;

use mt::{BoundedCurve, InnerSpace, ParametricCurve, ParametricSurface, ParametricSurface3D};
use solidcraft_geom::{Grid, Vec3};
use truck_modeling as mt;

use crate::body::{Body, from_p3, p3};
use crate::build::interpolate_net;
use crate::history::FaceOrigin;
use crate::nearest_search::NearestSearch;
use crate::surfaces::{Offset, map_curve, map_surface, surface_body};
use crate::{KernelError, Result, guard};

/// Grid samples a side of a fitted offset starts with, and the most it is refined to.
const START_GRID: usize = 12;
const MAX_GRID: usize = 96;
mod edge_fit;

/// How one face moves along its normals: exactly (a plane, a circular cylinder) or onto
/// surfaces fitted for the distances it was made for. Shared by Offset Surface and Thicken.
pub(crate) struct FaceMover {
    face: mt::Face,
    how: How,
}

enum How {
    Exact(Offset),
    /// Each fitted distance (by its bits) and its surface (absolute parameters of the face's own
    /// surface); the face's outward sign (its orientation).
    Fitted {
        surfaces: Vec<(u64, mt::BSplineSurface<mt::Point3>)>,
        sign: f64,
        tolerance: f64,
        /// The face's own surface, with its nearest-point search ready for the many samples of
        /// every moved edge (boxed: a surface is large beside the exact movers).
        search: Box<NearestSearch>,
    },
}

/// Newton trials of every nearest-point search here.
const SEARCH_TRIALS: usize = 100;

impl FaceMover {
    /// A mover for `face` at each of `distances` (along its outward normal), refused where a
    /// distance would fold it over; fitted faces within `tolerance`.
    pub(crate) fn new(face: &mt::Face, distances: &[f64], tolerance: f64) -> Result<FaceMover> {
        let how = match Offset::of(face) {
            Some(off) => {
                if let Offset::Cylinder { r, out, .. } = off
                    && let Some(d) = distances.iter().find(|d| r + out * **d <= tolerance)
                {
                    return Err(KernelError::Invalid(format!("{d} mm is as deep as the cylinder's radius ({r:.4} mm): it would fold the face over")));
                }
                How::Exact(off)
            }
            None => {
                let search = NearestSearch::new(face.surface());
                let mut surfaces = Vec::new();
                for d in distances.iter().filter(|d| **d != 0.0) {
                    if !surfaces.iter().any(|(b, _)| *b == d.to_bits()) {
                        surfaces.push((d.to_bits(), fit(face, &search, *d, tolerance)?));
                    }
                }
                How::Fitted { surfaces, sign: if face.orientation() { 1.0 } else { -1.0 }, tolerance, search: Box::new(search) }
            }
        };
        Ok(FaceMover { face: face.clone(), how })
    }

    /// Where the point `p` of the face goes at distance `d`.
    pub(crate) fn point(&self, p: Vec3, d: f64) -> Result<Vec3> {
        match &self.how {
            How::Exact(off) => Ok(off.map(p, d)),
            How::Fitted { .. } if d == 0.0 => Ok(p),
            How::Fitted { sign, search, .. } => offset_point(search, p, sign * d),
        }
    }

    /// An edge curve moved by `d` (exact, or a cubic checked at independent offset samples).
    pub(crate) fn curve(&self, c: &mt::Curve, d: f64) -> Result<mt::Curve> {
        match &self.how {
            How::Exact(off) => map_curve(off, c, d),
            How::Fitted { .. } if d == 0.0 => Ok(c.clone()),
            How::Fitted { tolerance, .. } => {
                let (t0, t1) = c.range_tuple();
                let span = t1 - t0;
                if !(t0.is_finite() && span.is_finite() && span > 0.0) {
                    return Err(KernelError::Invalid("offset edge: invalid source parameter range".into()));
                }
                let curve = edge_fit::fit(|t| self.point(from_p3(c.subs(t0 + span * t)), d), *tolerance)?;
                Ok(mt::Curve::BSplineCurve(curve))
            }
        }
    }

    /// The face's surface moved by `d` (absolute: the face's orientation is kept apart).
    pub(crate) fn surface(&self, d: f64) -> Result<mt::Surface> {
        match &self.how {
            How::Exact(off) => map_surface(off, &self.face.surface(), d),
            How::Fitted { .. } if d == 0.0 => Ok(self.face.surface()),
            How::Fitted { surfaces, .. } => surfaces
                .iter()
                .find(|(b, _)| *b == d.to_bits())
                .map(|(_, s)| mt::Surface::BSplineSurface(s.clone()))
                .ok_or_else(|| KernelError::Failed("offset: no surface fitted for that distance".into())),
        }
    }
}

/// The picked faces of `body` (indices in its face order) offset by `distance` along their
/// outward normals (negative: against them) into one surface body. `tolerance`: how far a
/// fitted face may stray from the true offset. A distance of zero copies the faces. The
/// history is over `[body]`: each face is the offset of the one it came from.
pub fn offset_surface(body: &Body, faces: &[usize], distance: f64, tolerance: f64) -> Result<Body> {
    body.require_brep("offset")?;
    if !(distance.is_finite() && distance.abs() < 1e6) {
        return Err(KernelError::Invalid("the offset distance must be finite".into()));
    }
    if !(tolerance.is_finite() && (1e-6..=10.0).contains(&tolerance)) {
        return Err(KernelError::Invalid("the offset tolerance must be 0.000001…10 mm".into()));
    }
    let all: Vec<mt::Face> = body.solid.face_iter().cloned().collect();
    let mut picked: Vec<usize> = Vec::new();
    for &i in faces {
        if i >= all.len() {
            return Err(KernelError::Invalid("no such face".into()));
        }
        if !picked.contains(&i) {
            picked.push(i);
        }
    }
    if picked.is_empty() {
        return Err(KernelError::Invalid("pick the faces to offset".into()));
    }
    let chosen: Vec<(usize, &mt::Face)> = picked.iter().filter_map(|i| all.get(*i).map(|f| (*i, f))).collect();
    if distance == 0.0 {
        let copy = surface_body(chosen.iter().map(|(_, f)| (*f).clone()).collect());
        return Ok(crate::record::rebuilt_body(copy, &[&body.solid], &crate::record::Rebuild::default()));
    }
    let size = body.size().max(1e-6);
    let moves: Vec<FaceMover> = chosen.iter().map(|(_, f)| FaceMover::new(f, &[distance], tolerance)).collect::<Result<_>>()?;
    guard("offset surface", || {
        let near = |a: Vec3, b: Vec3| a.dist(b) <= tolerance.max(size * 1e-7) * 4.0;
        // Moved vertices and edges, shared while every face moves them to the same place.
        let mut verts: HashMap<mt::VertexID, Vec<mt::Vertex>> = HashMap::new();
        let mut edges: HashMap<mt::EdgeID, Vec<mt::Edge>> = HashMap::new();
        let mut out = Vec::with_capacity(chosen.len());
        let mut history = Vec::with_capacity(chosen.len());
        for ((i, f), mv) in chosen.iter().zip(&moves) {
            let map = |p: Vec3| mv.point(p, distance);
            let mut vertex = |v: &mt::Vertex| -> Result<mt::Vertex> {
                let at = map(from_p3(v.point()))?;
                let list = verts.entry(v.id()).or_default();
                if let Some(found) = list.iter().find(|m| near(from_p3(m.point()), at)) {
                    return Ok(found.clone());
                }
                let nv = mt::Vertex::new(p3(at));
                list.push(nv.clone());
                Ok(nv)
            };
            let mut wires = Vec::new();
            for w in f.absolute_boundaries() {
                let mut wire = Vec::new();
                for e in w.edge_iter() {
                    let abs = if e.orientation() { e.clone() } else { e.inverse() };
                    let (a, b) = (vertex(abs.front())?, vertex(abs.back())?);
                    let c = abs.curve();
                    let (t0, t1) = c.range_tuple();
                    let mid = map(from_p3(c.subs(0.5 * (t0 + t1))))?;
                    let list = edges.entry(abs.id()).or_default();
                    let shared = list.iter().find(|m| {
                        m.front().id() == a.id() && m.back().id() == b.id() && {
                            let mc = m.curve();
                            let (s0, s1) = mc.range_tuple();
                            near(from_p3(mc.subs(0.5 * (s0 + s1))), mid)
                        }
                    });
                    let moved = match shared {
                        Some(m) => m.clone(),
                        None => {
                            let curve = mv.curve(&c, distance)?;
                            let m = mt::Edge::new_unchecked(&a, &b, curve);
                            list.push(m.clone());
                            m
                        }
                    };
                    wire.push(if e.orientation() { moved } else { moved.inverse() });
                }
                wires.push(mt::Wire::from(wire));
            }
            let surface = mv.surface(distance)?;
            let mut nf = mt::Face::new_unchecked(wires, surface);
            if !f.orientation() {
                nf.invert();
            }
            out.push(nf);
            history.push(crate::record::generated(vec![FaceOrigin::Offset { operand: 0, face: *i }]));
        }
        let operand = crate::record::Operand::new(body);
        // Faces that close up (every face of a smooth closed body) make a solid, as Stitch makes
        // one.
        let shell = mt::Shell::from(out);
        let result = match shell.shell_condition() {
            mt::ShellCondition::Closed => match crate::body::Solid::try_new(vec![shell.clone()]) {
                Ok(solid) => Body::new(solid)?,
                Err(_) => surface_body(shell.into_iter().collect()),
            },
            _ => surface_body(shell.into_iter().collect()),
        };
        crate::record::attach(result, &[operand], Some(history), HashMap::new())
    })
}

/// The point `p` on `s` (absolute) moved by `d` along the surface's own normal there.
fn offset_point(search: &NearestSearch, p: Vec3, d: f64) -> Result<Vec3> {
    let s = search.surface();
    let hint = search.nearest(p3(p), SEARCH_TRIALS).ok_or_else(|| KernelError::Failed("offset: a point off its face".into()))?;
    // Truck stops its search on an absolute determinant test. On a surface whose parameter
    // spans make a derivative tiny (a U span of 1e10 is enough) that test fires at once and
    // the coarse pre-search grid cell is returned, so every sample of a moved edge would jump
    // by a cell. Refining in the normalised parameter square keeps the solve well scaled.
    let (u, v) = refine_parameter(s, p, hint).unwrap_or(hint);
    let n = from_p3(mt::Point3::new(0.0, 0.0, 0.0) + s.normal(u, v));
    let n =
        n.normalized().ok_or_else(|| KernelError::Invalid("the face has a point with no normal (a pole or a crease): not supported yet".into()))?;
    Ok(from_p3(s.subs(u, v)) + n * d)
}

/// The nearest parameter of `p` on `s`, refined in the normalised parameter square.
///
/// `None` when the refinement cannot improve on `hint`, so the caller keeps the coarse result.
fn refine_parameter(s: &mt::Surface, p: Vec3, hint: (f64, f64)) -> Option<(f64, f64)> {
    // A plane (or any unbounded surface) has no finite range: keep the coarse result.
    let (Some((u0, u1)), Some((v0, v1))) = s.try_range_tuple() else {
        return None;
    };
    let (ru, rv) = (u1 - u0, v1 - v0);
    if !(u0.is_finite() && v0.is_finite() && ru.is_finite() && rv.is_finite() && ru > 0.0 && rv > 0.0) {
        return None;
    }
    let vector = |w: mt::Vector3| from_p3(mt::Point3::new(0.0, 0.0, 0.0) + w);
    let mut best = hint;
    let hint_distance = from_p3(s.subs(hint.0, hint.1)).dist(p);
    let mut best_distance = hint_distance;
    for _ in 0..32 {
        let (u, v) = best;
        let d = from_p3(s.subs(u, v)) - p;
        // The differentials are scaled to the unit square, where their magnitudes are O(size).
        let du = vector(s.uder(u, v)) * ru;
        let dv = vector(s.vder(u, v)) * rv;
        let a = vector(s.uuder(u, v)).dot(d) * ru * ru + du.dot(du);
        let b = vector(s.vvder(u, v)).dot(d) * rv * rv + dv.dot(dv);
        let c = vector(s.uvder(u, v)).dot(d) * ru * rv + du.dot(dv);
        let det = a * b - c * c;
        if !det.is_finite() || det.abs() < 1e-30 {
            break;
        }
        let (fu, fv) = (du.dot(d), dv.dot(d));
        let step_u = (b * fu - c * fv) / det;
        let step_v = (a * fv - c * fu) / det;
        if !(step_u.is_finite() && step_v.is_finite()) {
            break;
        }
        let next = ((u - step_u * ru).clamp(u0, u1), (v - step_v * rv).clamp(v0, v1));
        let distance = from_p3(s.subs(next.0, next.1)).dist(p);
        if distance >= best_distance {
            // Half a step while it still helps: the full step can overshoot a boundary or a fold.
            let half = ((u - 0.5 * step_u * ru).clamp(u0, u1), (v - 0.5 * step_v * rv).clamp(v0, v1));
            let half_distance = from_p3(s.subs(half.0, half.1)).dist(p);
            if half_distance < best_distance {
                best = half;
                best_distance = half_distance;
                continue;
            }
            break;
        }
        let step = step_u.abs().max(step_v.abs());
        best = next;
        best_distance = distance;
        if step < 1e-14 {
            break;
        }
    }
    (best_distance < hint_distance).then_some(best)
}

/// Strong, deliberately narrow sufficient condition for probing inside a face.
/// Recognise spline_conv::tensor_face, not a rectangular-looking trim. Truck's
/// is_clamped counts near-equal knots; require exact endpoint multiplicities.
/// A different representation or winding simply keeps the previous checks.
pub(crate) fn full_tensor_face(face: &mt::Face, surface: &mt::Surface) -> bool {
    let [wire] = face.absolute_boundaries().as_slice() else { return false };
    let mt::Surface::NurbsSurface(n) = surface else { return false };
    if wire.len() != 4 || !wire.is_closed() || !wire.is_simple() || n.u_period().is_some() || n.v_period().is_some() {
        return false;
    }
    let clamped = |knots: &mt::KnotVec, degree: usize| {
        let Some((&lo, &hi)) = knots.first().zip(knots.last()) else { return false };
        degree > 0
            && lo < hi
            && knots.iter().all(|k| k.is_finite())
            && knots.windows(2).all(|k| k[0] <= k[1])
            && knots.iter().take_while(|&&k| k == lo).count() == degree + 1
            && knots.iter().rev().take_while(|&&k| k == hi).count() == degree + 1
    };
    let net = n.control_points();
    let (nu, nv) = (net.len(), net.first().map_or(0, Vec::len));
    if nu < 2 || nv < 2 || !clamped(n.uknot_vec(), n.udegree()) || !clamped(n.vknot_vec(), n.vdegree()) {
        return false;
    }
    if net
        .iter()
        .any(|row| row.len() != nv || row.iter().any(|p| !(p.w > 0.0 && p.w.is_finite() && p.x.is_finite() && p.y.is_finite() && p.z.is_finite())))
    {
        return false;
    }
    // Absolute edge order: bottom, right, top, left, the last two traversed
    // backwards. Face reversal doesn't change these absolute boundaries.
    let corners = [net[0][0], net[nu - 1][0], net[nu - 1][nv - 1], net[0][nv - 1]].map(|p| mt::Point3::new(p.x / p.w, p.y / p.w, p.z / p.w));
    for (i, edge) in wire.edge_iter().enumerate() {
        if edge.orientation() != (i < 2) || edge.front().point() != corners[i] || corners[..i].contains(&corners[i]) {
            return false;
        }
        let mt::Curve::NurbsCurve(c) = edge.curve() else { return false };
        // Exact knot vector and raw homogeneous controls, not projected samples.
        let expected = match i {
            0 => n.row_curve(0),
            1 => n.column_curve(nu - 1),
            2 => n.row_curve(nv - 1),
            _ => n.column_curve(0),
        };
        if c != expected {
            return false;
        }
    }
    true
}

/// The fitted offset of a face that is not a plane or a circular cylinder.
fn fit(f: &mt::Face, search: &NearestSearch, distance: f64, tolerance: f64) -> Result<mt::BSplineSurface<mt::Point3>> {
    let s = search.surface();
    let sign = if f.orientation() { 1.0 } else { -1.0 };
    let d = sign * distance;
    // Folding over: moving a point by d along its normal shrinks lengths along a principal
    // direction by 1 - d·k (k > 0 where the surface bends toward its normal); at zero the
    // offset reaches the centre of curvature and folds. Refused with a margin, naming the
    // tightest sampled radius on that side.
    let mut tightest: Option<f64> = None;
    let check_fold = |u, v, tightest: &mut Option<f64>| {
        let (k1, k2) = principal_curvatures(&s, u, v)?;
        let k = if d > 0.0 { k1.max(k2) } else { k1.min(k2) };
        if d * k > 0.0 && 1.0 - d * k <= 0.05 {
            let r = 1.0 / k.abs();
            *tightest = Some(tightest.map_or(r, |t: f64| t.min(r)));
        }
        Some(d * k)
    };
    // A slow chart can leave the initial projection in the wrong grid cell.
    // Only trust a parameter that maps back to this trim point within 1e-6 mm.
    let (ur, vr) = s.try_range_tuple();
    let on_edge = |q: mt::Point3, hint: (f64, f64)| {
        let matches = |&(u, v): &(f64, f64)| {
            ur.is_none_or(|(lo, hi)| (lo..=hi).contains(&u))
                && vr.is_none_or(|(lo, hi)| (lo..=hi).contains(&v))
                && (s.subs(u, v) - q).magnitude2() <= 1e-12
        };
        Some(hint).filter(matches).or_else(|| refine_parameter(&s, from_p3(q), hint).filter(matches))
    };
    // The face's span in its surface's parameters: its boundary, found on the surface.
    let (mut u0, mut u1, mut v0, mut v1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for e in f.absolute_boundaries().iter().flat_map(|w| w.edge_iter()) {
        let c = e.curve();
        let (t0, t1) = c.range_tuple();
        let mut samples = [None; 17];
        for (i, slot) in samples.iter_mut().enumerate() {
            let q = c.subs(t0 + (t1 - t0) * i as f64 / 16.0);
            if let Some((u, v)) = search.nearest(q, SEARCH_TRIALS) {
                (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
                if (1..16).contains(&i)
                    && let Some((a, b)) = on_edge(q, (u, v))
                {
                    *slot = check_fold(a, b, &mut tightest).map(|ratio| (ratio, (a, b)));
                }
            }
        }
        // Probe a narrow peak between grid lines. Three trim samples suggest a
        // parabolic vertex, never a reason to refuse without an actual witness.
        // Break equal peaks to the left. At most seven extra probes per edge.
        for (i, triple) in samples.windows(3).enumerate() {
            let [Some((left, _)), Some((peak, uv)), Some((right, _))] = *triple else { continue };
            if peak <= 0.0 || peak <= left || peak < right {
                continue;
            }
            let (a, b) = (peak - left, peak - right);
            let shift = 0.5 * (a - b) / (a + b);
            if !shift.is_finite() || shift == 0.0 {
                continue;
            }
            let q = c.subs(t0 + (t1 - t0) * ((i + 1) as f64 + shift) / 16.0);
            if let Some((u, v)) = on_edge(q, uv) {
                let _ = check_fold(u, v, &mut tightest);
            }
        }
    }
    if !(u0.is_finite() && u1 > u0 && v0.is_finite() && v1 > v0) {
        return Err(KernelError::Failed("offset: the face's span on its surface".into()));
    }
    let at = |a: f64, b: f64| -> Result<Vec3> {
        let (u, v) = (u0 + (u1 - u0) * a, v0 + (v1 - v0) * b);
        let n = from_p3(mt::Point3::new(0.0, 0.0, 0.0) + s.normal(u, v));
        let n = n
            .normalized()
            .ok_or_else(|| KernelError::Invalid("the face has a point with no normal (a pole or a crease): not supported yet".into()))?;
        Ok(from_p3(s.subs(u, v)) + n * d)
    };
    let mut peak = (0.0, 0.0, 0.0);
    let uv = |i: f64, j: f64| (u0 + (u1 - u0) * i / START_GRID as f64, v0 + (v1 - v0) * j / START_GRID as f64);
    for i in 0..=START_GRID {
        for j in 0..=START_GRID {
            let (u, v) = uv(i as f64, j as f64);
            if let Some(ratio) = check_fold(u, v, &mut tightest)
                && ratio > peak.0
                && (1..START_GRID).contains(&i)
                && (1..START_GRID).contains(&j)
            {
                peak = (ratio, i as f64, j as f64);
            }
        }
    }
    // A narrow interior peak may be invisible on every trim. Only extend the
    // witness set on a known full chart: the UV box of a trim may contain holes.
    // At most 3 × 8 additional actual curvature samples, never an extrapolation.
    if tightest.is_none()
        && peak.0 > 0.0
        && full_tensor_face(f, &s)
        && let (Some((ua, ub)), Some((va, vb))) = (ur, vr)
    {
        for h in [0.5, 0.25, 0.125] {
            let (_, i, j) = peak;
            for di in [0.0, -h, h] {
                for dj in [0.0, -h, h] {
                    if di == 0.0 && dj == 0.0 {
                        continue;
                    }
                    let (u, v) = uv(i + di, j + dj);
                    if u > ua
                        && u < ub
                        && v > va
                        && v < vb
                        && let Some(ratio) = check_fold(u, v, &mut tightest)
                        && ratio > peak.0
                    {
                        peak = (ratio, i + di, j + dj);
                    }
                }
            }
        }
    }
    if let Some(r) = tightest {
        return Err(KernelError::Invalid(format!(
            "the offset approaches or exceeds a sampled concave radius ({r:.4} mm) on that side: risk of a fold"
        )));
    }
    let mut n = START_GRID;
    loop {
        let grid = Grid::from_fn([n + 1, n + 1], |i, j| at(i as f64 / n as f64, j as f64 / n as f64))
            .ok_or_else(|| KernelError::TooLarge("offset: the sample grid".into()))?
            .try_map(|p| p)?;
        let surface = interpolate_net(&grid).map(|fit| fit.surface).ok_or_else(|| KernelError::Failed("offset: fitting the surface".into()))?;
        // The midpoint alone can miss oscillation within a cell or along
        // the boundary. Check additional independent positions before accepting.
        let worst = sampled_fit_error(n, |a, b| Ok(from_p3(surface.subs(a, b)).dist(at(a, b)?)))?;
        if worst <= tolerance {
            // Re-parameterised to the face's own surface span, so boundary points found on the
            // old surface map onto it.
            return Ok(reparameterised(surface, (u0, u1), (v0, v1)));
        }
        if n >= MAX_GRID {
            return Err(KernelError::Invalid(format!(
                "the offset can't be fitted within {tolerance} mm (off by up to {worst:.4} mm): try a larger tolerance"
            )));
        }
        n = (n * 2).min(MAX_GRID);
    }
}

/// Sample the candidate's residual at cell centres, four quarter-cell points,
/// and boundary midpoints. This is a bounded diagnostic, not a proof of an
/// error bound between samples. Never treat a non-finite residual as zero.
fn sampled_fit_error(n: usize, mut error: impl FnMut(f64, f64) -> Result<f64>) -> Result<f64> {
    let mut worst = 0.0f64;
    let mut probe = |u, v| -> Result<()> {
        let residual = error(u, v)?;
        if !residual.is_finite() || residual < 0.0 {
            return Err(KernelError::Invalid("offset: non-finite or invalid fit residual".into()));
        }
        worst = worst.max(residual);
        Ok(())
    };
    let scale = n as f64;
    for i in 0..n {
        for j in 0..n {
            for (a, b) in [(0.5, 0.5), (0.25, 0.25), (0.25, 0.75), (0.75, 0.25), (0.75, 0.75)] {
                probe((i as f64 + a) / scale, (j as f64 + b) / scale)?;
            }
        }
    }
    for i in 0..n {
        let t = (i as f64 + 0.5) / scale;
        probe(0.0, t)?;
        probe(1.0, t)?;
        probe(t, 0.0)?;
        probe(t, 1.0)?;
    }
    Ok(worst)
}

/// The principal curvatures of `s` at (u, v), signed: positive where the surface bends toward
/// its normal there. `None` where it has no normal.
fn principal_curvatures(s: &mt::Surface, u: f64, v: f64) -> Option<(f64, f64)> {
    let (su, sv) = (s.uder(u, v), s.vder(u, v));
    let n = s.normal(u, v);
    if !(n.magnitude2() > 0.5) {
        return None;
    }
    let (lu, lv) = (su.magnitude(), sv.magnitude());
    if !(lu.is_finite() && lv.is_finite() && lu > 0.0 && lv > 0.0) {
        return None;
    }
    // First remove the parameter units, then express the second fundamental form
    // in an orthonormal tangent basis. A slow but regular chart is not singular.
    let (tu, tv) = (su / lu, sv / lv);
    let sin = tu.cross(tv).magnitude();
    if !(sin > 1e-9) {
        return None;
    }
    let cos = tu.dot(tv).clamp(-1.0, 1.0);
    let a = s.uuder(u, v).dot(n) / lu / lu;
    let m = s.uvder(u, v).dot(n) / lu / lv;
    let q = s.vvder(u, v).dot(n) / lv / lv;
    // Start with tu, then take the component of tv perpendicular to tu.
    let b = (m - cos * a) / sin;
    let c = (q - cos * (m + (m - cos * a))) / (sin * sin);
    let mean = 0.5 * a + 0.5 * c;
    let spread = (0.5 * a - 0.5 * c).hypot(b);
    let (hi, lo) = (mean + spread, mean - spread);
    (hi.is_finite() && lo.is_finite()).then_some((hi, lo))
}

/// `s` (on [0, 1]²) with its knots stretched onto `u` × `v`.
fn reparameterised(s: mt::BSplineSurface<mt::Point3>, u: (f64, f64), v: (f64, f64)) -> mt::BSplineSurface<mt::Point3> {
    let stretch = |kv: &mt::KnotVec, (a, b): (f64, f64)| mt::KnotVec::from(kv.iter().map(|k| a + (b - a) * k).collect::<Vec<_>>());
    let (ku, kv) = (stretch(s.uknot_vec(), u), stretch(s.vknot_vec(), v));
    mt::BSplineSurface::new((ku, kv), s.control_points().clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{box_solid, cylinder, measure, sphere};
    use mt::SearchNearestParameter;

    fn rel(a: f64, b: f64) -> f64 {
        (a - b).abs() / b.abs().max(1e-9)
    }
    fn face_at(b: &Body, p: Vec3) -> usize {
        crate::surfaces::nearest_face(b, p).unwrap()
    }
    fn edges(b: &Body) -> usize {
        b.solid.edge_iter().map(|e| e.id()).collect::<std::collections::HashSet<_>>().len()
    }

    #[test]
    fn principal_curvatures_of_a_sheared_saddle_are_signed_and_unit_independent() {
        let surface = |u: f64, y_scale: f64| {
            let ku = mt::KnotVec::from(vec![0.0, 0.0, 0.0, u, u, u]);
            let kv = mt::KnotVec::bezier_knot(2);
            // x = 2s+t, y = t, z = x²-y² = 4s²+4st, where s and t are the unit-box parameters.
            let rows = (0..3)
                .map(|i| {
                    (0..3)
                        .map(|j| {
                            let t = j as f64 / 2.0;
                            mt::Point3::new(i as f64 + t, y_scale * t, 4.0 * f64::from(i == 2) + 2.0 * i as f64 * t)
                        })
                        .collect()
                })
                .collect();
            mt::Surface::BSplineSurface(mt::BSplineSurface::new((ku, kv), rows))
        };
        for u_span in [1.0, 1e10] {
            let (hi, lo) = principal_curvatures(&surface(u_span, 1.0), 0.0, 0.0).unwrap();
            assert!((hi - 2.0).abs() < 1e-12 && (lo + 2.0).abs() < 1e-12, "{hi} {lo}");
        }
        // Both tangents in the same direction: no regular normal and no curvature claimed.
        assert!(principal_curvatures(&surface(1.0, 0.0), 0.0, 0.0).is_none());
    }

    /// Planes move exactly: a box's top 5 up is a 10 × 10 square at z = 15. Two faces across a
    /// sharp edge come apart (8 edges, none shared); a zero distance copies.
    #[test]
    fn planes_move_and_sharp_edges_come_apart() {
        let b = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap();
        let top = face_at(&b, Vec3::new(5.0, 5.0, 10.0));
        let up = offset_surface(&b, &[top], 5.0, 0.01).unwrap();
        let m = measure(&up).unwrap();
        assert!(up.is_surface() && rel(m.area, 100.0) < 1e-9 && (m.bbox.min.z - 15.0).abs() < 1e-9, "{m:?}");
        let side = face_at(&b, Vec3::new(5.0, 0.0, 5.0));
        let two = offset_surface(&b, &[top, side], 1.0, 0.01).unwrap();
        assert!(two.face_count() == 2 && edges(&two) == 8);
        let copy = offset_surface(&b, &[top, side], 0.0, 0.01).unwrap();
        assert!(copy.face_count() == 2 && rel(measure(&copy).unwrap().area, 200.0) < 1e-9);
    }

    /// A cylinder's side (two halves) moved out by 2 keeps its halves joined, with radius 12:
    /// area 2π·12·20. Moved in past its axis, refused.
    #[test]
    fn a_cylinder_side_changes_radius() {
        let c = cylinder(Vec3::ZERO, Vec3::Z, 10.0, 20.0).unwrap();
        let d = 10.0 / 2f64.sqrt();
        let halves = [face_at(&c, Vec3::new(d, d, 10.0)), face_at(&c, Vec3::new(-d, -d, 10.0))];
        let out = offset_surface(&c, &halves, 2.0, 0.01).unwrap();
        assert!(out.face_count() == 2);
        let want = 2.0 * std::f64::consts::PI * 12.0 * 20.0;
        assert!(rel(measure(&out).unwrap().area, want) < 1e-3, "{} vs {want}", measure(&out).unwrap().area); // (measured on meshes)
        let joined = offset_surface(&c, &halves, 0.0, 0.01).unwrap();
        assert_eq!(edges(&out), edges(&joined), "the halves still share their seams");
        assert!(offset_surface(&c, &halves, -10.5, 0.01).is_err());
    }

    /// A sphere (fitted faces) moved out by 2: area 4π·12², within the tolerance; moved in to
    /// its centre, refused with its radius named.
    #[test]
    fn a_sphere_is_fitted_and_refused_past_its_centre() {
        let s = sphere(Vec3::ZERO, 10.0).unwrap();
        let all: Vec<usize> = (0..s.face_count()).collect();
        let out = offset_surface(&s, &all, 2.0, 0.01).unwrap();
        let want = 4.0 * std::f64::consts::PI * 144.0;
        assert!(rel(measure(&out).unwrap().area, want) < 2e-3, "{} vs {want}", measure(&out).unwrap().area); // (measured on meshes)
        // The patches meet smoothly: their offsets still share every edge, and close up.
        assert_eq!(edges(&out), edges(&s));
        assert!(!out.is_surface(), "the offset sphere closes into a solid");
        assert!(rel(measure(&out).unwrap().volume, 4.0 / 3.0 * std::f64::consts::PI * 1728.0) < 2e-3, "outward"); // (measured on meshes)
        let e = offset_surface(&s, &all, -10.0, 0.01).unwrap_err().to_string();
        assert!(e.contains("10.0000"), "{e}");
    }

    /// A doubly curved patch (a saddle, a B-spline height field) moved by 1.5: every point of the
    /// offset lies 1.5 from the patch, within the tolerance.
    #[test]
    fn a_bspline_patch_is_offset_within_the_tolerance() {
        let b = box_solid(Vec3::new(-14.0, -14.0, 0.0), Vec3::new(14.0, 14.0, 20.0)).unwrap();
        let tool = cylinder(Vec3::new(0.0, -60.0, 50.0), Vec3::Y, 40.0, 120.0).unwrap();
        let cup = crate::boolean(&b, &tool, crate::BoolOp::Cut).unwrap().unwrap();
        let z = |x: f64| 50.0 - (1600.0 - x * x).sqrt();
        let rim = [Vec3::new(14.0, 0.0, z(14.0)), Vec3::new(0.0, 14.0, z(0.0)), Vec3::new(-14.0, 0.0, z(-14.0)), Vec3::new(0.0, -14.0, z(0.0))];
        let cover = crate::patch_edges(&cup, &rim).unwrap();
        let face = cover.solid.face_iter().next().unwrap().clone();
        let out = offset_surface(&cover, &[0], 1.5, 0.01).unwrap();
        let mesh = out.tessellate(0.05).unwrap();
        let s = face.surface();
        for p in mesh.positions.iter().step_by(7) {
            let (u, v) = s.search_nearest_parameter(p3(*p), None, 100).unwrap();
            let dist = from_p3(s.subs(u, v)).dist(*p);
            assert!((dist - 1.5).abs() < 0.03, "{dist} at {p:?}");
        }
    }
}

#[cfg(test)]
mod offset_fit_residual_tests {
    use super::*;

    #[test]
    fn quarter_cell_probes_detect_midpoint_aliasing() {
        let n = 12;
        let error = |u: f64, v: f64| {
            let a = std::f64::consts::TAU * n as f64;
            Ok((a * u).sin().abs() * (a * v).sin().abs() * 0.02)
        };
        // The old midpoint-only grid reports approximately zero.
        let old = error(0.5 / n as f64, 0.5 / n as f64).unwrap();
        assert!(old < 1e-12);
        let worst = sampled_fit_error(n, error).unwrap();
        assert!((worst - 0.02).abs() < 1e-12);
    }

    #[test]
    fn boundary_probes_and_invalid_residuals() {
        assert_eq!(sampled_fit_error(12, |_, _| Ok(0.0)).unwrap(), 0.0);
        assert_eq!(sampled_fit_error(12, |u, _| Ok(if u == 0.0 { 0.03 } else { 0.0 })).unwrap(), 0.03);
        assert!(sampled_fit_error(12, |_, _| Ok(f64::NAN)).is_err());
        assert!(sampled_fit_error(12, |_, _| Ok(f64::INFINITY)).is_err());
        assert!(sampled_fit_error(12, |_, _| Ok(-1.0)).is_err());
    }

    #[test]
    fn inward_spherical_offset_keeps_signed_radius_and_volume() {
        let body = crate::sphere(Vec3::ZERO, 10.0).unwrap();
        let faces: Vec<usize> = (0..body.face_count()).collect();
        let result = offset_surface(&body, &faces, -2.0, 0.01).unwrap();
        assert!(!result.is_surface());
        let expected = 4.0 / 3.0 * std::f64::consts::PI * 8.0f64.powi(3);
        let measured = crate::measure(&result).unwrap().volume;
        assert!((measured - expected).abs() / expected < 2e-3);
        assert!(offset_surface(&body, &faces, -10.0, 0.01).is_err());
    }
}
