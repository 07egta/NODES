//! STEP topology (ISO 10303-42 topology entities) to kernel solids: breps, shells, faces, loops,
//! edges and vertices. A face that cannot be built is left out and reported; the rest of the
//! body is still imported (as an open body when a face is missing), except that an
//! unreadable declared cavity rejects the item rather than changing its material volume.

use std::collections::HashMap;

use mt::{BoundedCurve, InnerSpace, MetricSpace, ParametricCurve, ParametricSurface};
use truck_modeling as mt;

use super::Ctx;
use super::geom::{self, R, entity};
use super::p21::Param;
use crate::guard;

/// Most faces in one body.
const MAX_FACES: usize = 500_000;
/// Most edges in one loop.
const MAX_LOOP: usize = 100_000;
/// Most boundary loops on one face. Each bound clones its edge handles into a new wire and the
/// face extent then samples nine points per edge, so one face listing the same 100,000-edge
/// loop a million times would hold 1e11 handles.
const MAX_BOUNDS: usize = 10_000;

/// A body read from a brep entity.
pub(crate) struct BrepOut {
    pub solid: mt::Solid,
    /// Faces left out (with the reason).
    pub failed: Vec<String>,
    /// The shells are closed (a solid) rather than open (missing faces, or a surface model).
    pub closed: bool,
    /// A complete explicitly authored single open manifold shell, not a damaged solid.
    pub intentional_open: bool,
    /// Faces read from the file (before band faces are split for the kernel).
    pub file_faces: usize,
    /// The file face of each kernel face, in face order.
    pub face_origin: Vec<u64>,
}

#[derive(Default)]
struct Builder {
    vertices: HashMap<u64, mt::Vertex>,
    edges: HashMap<u64, Vec<mt::Edge>>,
    poly_edges: HashMap<(u64, u64), mt::Edge>,
    faces: usize,
    strict_open: bool,
    allow_periodic_cylinder: bool,
}

fn refs(p: Option<&Param>) -> Vec<u64> {
    p.and_then(Param::as_list).map(|v| v.iter().filter_map(Param::as_ref_id).collect()).unwrap_or_default()
}

fn checked_refs(p: Option<&Param>, what: &str, limit: usize) -> R<Vec<u64>> {
    let list = p.and_then(Param::as_list).ok_or_else(|| format!("{what}: expected a list"))?;
    if list.is_empty() || list.len() > limit {
        return Err(format!("{what}: invalid list length {}", list.len()));
    }
    let mut seen = std::collections::HashSet::new();
    let mut ids = Vec::with_capacity(list.len());
    for entry in list {
        let id = rid(Some(entry), what)?;
        if !seen.insert(id) {
            return Err(format!("{what}: duplicate reference #{id}"));
        }
        ids.push(id);
    }
    Ok(ids)
}

impl Builder {
    fn source_refs(&self, p: Option<&Param>, what: &str, limit: usize) -> R<Vec<u64>> {
        if self.strict_open { checked_refs(p, what, limit) } else { Ok(refs(p)) }
    }
    fn source_orientation(&self, p: Option<&Param>, what: &str) -> R<bool> {
        match p.and_then(Param::as_bool) {
            Some(v) => Ok(v),
            None if !self.strict_open => Ok(true),
            None => Err(format!("{what}: expected an orientation flag")),
        }
    }
}

fn rid(p: Option<&Param>, what: &str) -> R<u64> {
    p.and_then(Param::as_ref_id).ok_or_else(|| format!("{what}: expected a reference"))
}

/// A STEP closed loop can use one geometric seam twice: it is simple in the
/// cylinder's parameter strip, not in the periodic 3D wire. Admit only the
/// complete analytic cylindrical lateral face with authored transverse rims
/// and two explicit versions of the same axial pcurve on this surface.
struct CylinderSeam {
    frame: geom::Frame,
    radius: f64,
    low: f64,
    high: f64,
}

fn authored_full_cylinder_seam(cx: &Ctx, face: &[Param]) -> Option<CylinderSeam> {
    fn record<'a>(cx: &Ctx<'a>, id: u64, name: &str) -> Option<&'a [Param]> {
        let e = entity(cx, id).ok()?;
        (!e.is_complex() && e.name() == name).then(|| e.params())
    }
    fn frame_3d(cx: &Ctx, id: u64) -> Option<geom::Frame> {
        let p = record(cx, id, "AXIS2_PLACEMENT_3D")?;
        let [_, location, axis, reference] = p else { return None };
        let coordinates = record(cx, location.as_ref_id()?, "CARTESIAN_POINT")?.get(1)?.as_list()?;
        if coordinates.len() != 3 {
            return None;
        }
        let authored_dir = |param: &Param| -> Option<Option<mt::Vector3>> {
            if matches!(param, Param::Null) {
                return Some(None);
            }
            let id = param.as_ref_id()?;
            let ratios = record(cx, id, "DIRECTION")?.get(1)?.as_list()?;
            if ratios.len() != 3 {
                return None;
            }
            Some(Some(geom::direction(cx, id).ok()?))
        };
        let z = authored_dir(axis)?.unwrap_or_else(mt::Vector3::unit_z);
        if let Some(r) = authored_dir(reference)? {
            // The generic importer can repair explicitly parallel inputs.
            // A certified periodic seam cannot inherit that inferred axis.
            if (r - z * r.dot(z)).magnitude() <= 1e-9 {
                return None;
            }
        }
        geom::frame(cx, id).ok()
    }
    let rf = |p: &[Param], i: usize| p.get(i)?.as_ref_id();
    let value = |p: &[Param], i: usize| {
        let n = p.get(i)?.as_f64()?;
        n.is_finite().then_some(n)
    };
    let positive_flag = |p: &[Param], i: usize| p.get(i).and_then(Param::as_bool) == Some(true);
    let exact_2d = |id, kind| -> Option<[f64; 2]> {
        let a = record(cx, id, kind)?.get(1)?.as_list()?;
        let [x, y] = a else { return None };
        let x = x.as_f64()?;
        let y = y.as_f64()?;
        (x.is_finite() && y.is_finite()).then_some([x, y])
    };
    let sid = rf(face, 2)?;
    let cylinder = record(cx, sid, "CYLINDRICAL_SURFACE")?;
    let r = value(cylinder, 2)? * cx.len;
    let f = frame_3d(cx, rf(cylinder, 1)?)?;
    let dtol = cx.tol.clamp(1.0e-10, 1.0e-6);
    if !dtol.is_finite() || !r.is_finite() || r < 128. * dtol || r > 1.0e6 {
        return None;
    }
    let atol = (dtol / r).min(1e-8);
    let pcurve = |id| -> Option<([f64; 2], [f64; 2])> {
        let pc = record(cx, id, "PCURVE")?;
        if rf(pc, 1)? != sid {
            return None;
        }
        let def = record(cx, rf(pc, 2)?, "DEFINITIONAL_REPRESENTATION")?;
        let ctx = entity(cx, rf(def, 2)?).ok()?;
        if !matches!(ctx.record("GEOMETRIC_REPRESENTATION_CONTEXT"), Some([Param::Int(2)]))
            || !matches!(ctx.record("PARAMETRIC_REPRESENTATION_CONTEXT"), Some([]))
            || ctx.has("GLOBAL_UNIT_ASSIGNED_CONTEXT")
        {
            return None;
        }
        let [l] = def.get(1)?.as_list()? else { return None };
        let line = record(cx, l.as_ref_id()?, "LINE")?;
        let base = exact_2d(rf(line, 1)?, "CARTESIAN_POINT")?;
        let v = record(cx, rf(line, 2)?, "VECTOR")?;
        if value(v, 2)? <= 0. {
            return None;
        }
        let mut d = exact_2d(rf(v, 1)?, "DIRECTION")?;
        let n = d[0].hypot(d[1]);
        if n < 1e-12 || !n.is_finite() {
            return None;
        }
        d[0] /= n;
        d[1] /= n;
        Some((base, d))
    };
    let bounds = checked_refs(face.get(1), "cylinder bounds", 1).ok()?;
    let be = entity(cx, bounds[0]).ok()?;
    if be.is_complex() || !matches!(be.name(), "FACE_BOUND" | "FACE_OUTER_BOUND") {
        return None;
    }
    be.params().get(2)?.as_bool()?;
    let loop_ = record(cx, rf(be.params(), 1)?, "EDGE_LOOP")?;
    let ids = checked_refs(loop_.get(1), "cylinder loop", 4).ok()?;
    if ids.len() != 4 {
        return None;
    }
    let uses: Vec<_> = ids
        .into_iter()
        .map(|id| {
            let p = record(cx, id, "ORIENTED_EDGE")?;
            if !matches!((p.get(1), p.get(2)), (Some(Param::Derived), Some(Param::Derived))) {
                return None;
            }
            Some((rf(p, 3)?, p.get(4)?.as_bool()?))
        })
        .collect::<Option<_>>()?;
    let start = (0..2).find(|&i| uses[i].0 == uses[i + 2].0 && uses[i].1 != uses[i + 2].1)?;
    let [edge, rim0, _, rim1] = std::array::from_fn(|i| uses[(start + i) % 4]);
    if rim0.0 == rim1.0 || rim0.0 == edge.0 || rim1.0 == edge.0 || rim0.1 == rim1.1 {
        return None;
    }
    let ep = record(cx, edge.0, "EDGE_CURVE")?;
    let (a, b) = (rf(ep, 1)?, rf(ep, 2)?);
    if a == b || !positive_flag(ep, 4) {
        return None;
    }
    let vertex = |id| -> Option<mt::Point3> {
        let v = record(cx, id, "VERTEX_POINT")?;
        geom::point(cx, rf(v, 1)?).ok()
    };
    let (pa, pb) = (vertex(a)?, vertex(b)?);
    let axial = |p: mt::Point3| (p - f.o).dot(f.z);
    let radial = |p: mt::Point3| p - f.o - f.z * axial(p);
    if (axial(pa) - axial(pb)).abs() < 128. * dtol
        || (radial(pa) - radial(pb)).magnitude() > dtol
        || (radial(pa).magnitude() - r).abs() > dtol
        || (radial(pb).magnitude() - r).abs() > dtol
    {
        return None;
    }
    let seam = record(cx, rf(ep, 3)?, "SEAM_CURVE")?;
    if !matches!(seam.get(3)?.as_enum()?, "CURVE_3D" | "PCURVE_S1" | "PCURVE_S2") {
        return None;
    }
    let line = record(cx, rf(seam, 1)?, "LINE")?;
    let v = record(cx, rf(line, 2)?, "VECTOR")?;
    let direction = geom::direction(cx, rf(v, 1)?).ok()?;
    let origin = geom::point(cx, rf(line, 1)?).ok()?;
    if value(v, 2)? <= 0.
        || direction.cross(f.z).magnitude() > atol
        || (pb - pa).dot(direction) <= 0.
        || (pa - origin).cross(direction).magnitude() > dtol
        || (pb - origin).cross(direction).magnitude() > dtol
    {
        return None;
    }
    let pair = checked_refs(seam.get(2), "paired pcurves", 2).ok()?;
    let [p0, p1] = pair.as_slice() else { return None };
    let (([u0, v0], d0), ([u1, v1], d1)) = (pcurve(*p0)?, pcurve(*p1)?);
    let u0 = u0 * cx.ang;
    let u1 = u1 * cx.ang;
    if (u0.abs().max(u1.abs()) > 64. * std::f64::consts::TAU)
        || d0[0].abs().max(d1[0].abs()) > atol
        || (d0[1] - d1[1]).abs() > atol
        || d0[1] * direction.dot(f.z) <= 0.
    {
        return None;
    }
    if !cx.len.is_finite() || cx.len <= 0. || !cx.ang.is_finite() || cx.ang <= 0. {
        return None;
    }
    let endpoint_v = [axial(pa) / cx.len, axial(pb) / cx.len];
    let mut endpoint_u = [[0.; 2]; 2];
    for ((base_u, base_v, [du, dv]), evaluated) in [(u0, v0, d0), (u1, v1, d1)].into_iter().zip(&mut endpoint_u) {
        let slope = (du / dv) * cx.ang;
        let sweep = slope * (endpoint_v[1] - endpoint_v[0]);
        // Certify the unwrapped parameter run, not merely coincident radii:
        // a full turn could otherwise pass that comparison at both ends.
        if !sweep.is_finite() || sweep.abs() > 2. * atol {
            return None;
        }
        for ((v, p), actual) in endpoint_v.into_iter().zip([pa, pb]).zip(evaluated) {
            let u = slope.mul_add(v - base_v, base_u);
            *actual = u;
            if !u.is_finite() || u.abs() > 64. * std::f64::consts::TAU {
                return None;
            }
            let (y, x) = u.sin_cos();
            let authored = f.x * (x * r) + f.y * (y * r);
            if (authored - radial(p)).magnitude() > dtol {
                return None;
            }
        }
    }
    // Infinite pcurve lines may choose different axial origins. Compare
    // the two actual branches at corresponding geometric endpoints, not
    // the arbitrary origin coordinates in their LINE records.
    let gap = [endpoint_u[0][0] - endpoint_u[1][0], endpoint_u[0][1] - endpoint_u[1][1]];
    if gap[0].signum() != gap[1].signum() || gap.into_iter().any(|g| (g.abs() - std::f64::consts::TAU).abs() > atol) {
        return None;
    }
    let mut endpoints = Vec::new();
    for rim in [rim0, rim1] {
        let ep = record(cx, rim.0, "EDGE_CURVE")?;
        let e = rf(ep, 1)?;
        if e != rf(ep, 2)? || (e != a && e != b) || !positive_flag(ep, 4) {
            return None;
        }
        endpoints.push(e);
        let sc = record(cx, rf(ep, 3)?, "SURFACE_CURVE")?;
        if !matches!(sc.get(3)?.as_enum()?, "CURVE_3D" | "PCURVE_S1") {
            return None;
        }
        let circle = record(cx, rf(sc, 1)?, "CIRCLE")?;
        let cf = frame_3d(cx, rf(circle, 1)?)?;
        let z = axial(vertex(e)?);
        let refs = checked_refs(sc.get(2), "rim pcurve", 1).ok()?;
        let ([base_u, base_v], dir) = pcurve(refs[0])?;
        if (value(circle, 2)? * cx.len - r).abs() > dtol
            || cf.z.cross(f.z).magnitude() > atol
            || cf.z.dot(f.z) <= 0.
            || (cf.o - (f.o + f.z * z)).magnitude() > dtol
            || dir[1].abs() > atol
            || dir[0] <= 0.
        {
            return None;
        }
        let rim_u = base_u * cx.ang;
        let rim_offset = base_v.mul_add(cx.len, -z);
        let axial_per_rad = (dir[1] / dir[0]) * (cx.len / cx.ang);
        let rim_v = z / cx.len;
        let seam_u = |u: f64, v: f64, d: [f64; 2]| ((d[0] / d[1]) * cx.ang).mul_add(rim_v - v, u);
        let ends = [seam_u(u0, v0, d0), seam_u(u1, v1, d1)];
        let sweep = axial_per_rad * (ends[1] - ends[0]).abs().max(std::f64::consts::TAU);
        if !sweep.is_finite() || sweep.abs() > dtol {
            return None;
        }
        // Compare the entire affine rim against the circle's axial plane in
        // millimetres. A small slope in parameter units is not enough: a
        // degree/inch chart can accumulate more than the geometric tolerance.
        for u in ends {
            let miss = axial_per_rad.mul_add(u - rim_u, rim_offset);
            if !miss.is_finite() || miss.abs() > dtol {
                return None;
            }
        }
    }
    let (a, b) = (axial(pa), axial(pb));
    (endpoints[0] != endpoints[1]).then_some(CylinderSeam { frame: f, radius: r, low: a.min(b), high: a.max(b) })
}

fn canonical_cylinder_band(seam: CylinderSeam, source: &mt::Face) -> Option<Vec<mt::Face>> {
    use mt::{ParametricSurface3D, SearchParameter};
    use solidcraft_geom::{Plane, Seg2, Vec2, Vec3};
    let f = seam.frame;
    let vec = |v: mt::Vector3| Vec3::new(v.x, v.y, v.z);
    let plane = Plane::new(crate::body::from_p3(f.o), vec(f.x), vec(f.z))?;
    let profile = vec![Seg2::Line { a: Vec2::new(seam.radius, seam.low), b: Vec2::new(seam.radius, seam.high) }];
    // Same analytic lateral cylinder; split at deterministic meridians so no
    // writer/mesher must treat the repeated periodic edge as a 3D simple wire.
    let band = crate::revolve_sheet(&plane, &[profile], Vec2::new(0., 0.), Vec2::new(0., 1.), 0., std::f64::consts::TAU).ok()?;
    let mut out: Vec<_> = band.solid.face_iter().cloned().collect();
    let ray = f.x * 0.8 + f.y * 0.6;
    let probe = f.o + f.z * ((seam.low + seam.high) * 0.5) + ray * seam.radius;
    let sign = |face: &mt::Face| {
        let oriented = face.oriented_surface();
        let (u, v) = oriented.search_parameter(probe, mt::SPHint2D::None, 80)?;
        let d = oriented.normal(u, v).dot(ray);
        (d.is_finite() && d.abs() > 0.9).then_some(d.signum())
    };
    let a = sign(source)?;
    let b = out.iter().find_map(sign)?;
    if a != b {
        for face in &mut out {
            face.invert();
        }
    }
    Some(out)
}

/// A contractible outer loop whose winding opposes the surface's parameter normal.
/// Samples follow the wire through periodic seams; a loop that winds around a surface is
/// not a disk in parameter space and must retain the file's sense.
/// The point of a cone (a surface revolved from a line that meets its axis) when `ring`, a
/// face's only loop, goes once round the axis without touching it: the face then reaches the
/// point. `None` for any other surface or loop.
fn enclosed_apex(surface: &mt::Surface, ring: &mt::Wire, tol: f64) -> Option<mt::Point3> {
    use mt::Transform as _;
    let mt::Surface::RevolutedCurve(proc) = surface else { return None };
    let rc = proc.entity();
    let mt::Curve::Line(line) = rc.entity_curve() else { return None };
    let (o, axis) = (rc.origin(), rc.axis().normalize());
    // The rotation applied to the revolved surface, applied to its axis and profile too.
    let m = proc.transform();
    let (o, axis) = (m.transform_point(o), m.transform_vector(axis).normalize());
    let (p0, p1) = (m.transform_point(line.0), m.transform_point(line.1));
    let radius = |p: mt::Point3| (p - o).cross(axis).magnitude();
    let (r0, r1) = (radius(p0), radius(p1));
    if !((r0 - r1).abs() > 1e-9 * (r0 + r1)) {
        return None;
    }
    let apex = p0 + (p1 - p0) * (r0 / (r0 - r1));
    if !(radius(apex) <= tol.max(1e-9) * 10.0) {
        return None;
    }
    // Once round the axis, staying clear of it.
    let x = (p0 - o) - axis * (p0 - o).dot(axis);
    let x = if x.magnitude() > tol { x.normalize() } else { return None };
    let y = axis.cross(x);
    let mut turned = 0.0;
    let mut last: Option<f64> = None;
    let mut first: Option<f64> = None;
    for edge in ring.edge_iter() {
        let c = edge.oriented_curve();
        let (t0, t1) = c.range_tuple();
        for k in 0..16 {
            let q = c.subs(t0 + (t1 - t0) * f64::from(k) / 16.0);
            if radius(q) <= tol {
                return None;
            }
            let d = q - o;
            let ang = d.dot(y).atan2(d.dot(x));
            if let Some(l) = last {
                let mut step = ang - l;
                step -= (step / std::f64::consts::TAU).round() * std::f64::consts::TAU;
                turned += step;
            } else {
                first = Some(ang);
            }
            last = Some(ang);
        }
    }
    if let (Some(l), Some(f)) = (last, first) {
        let mut step = f - l;
        step -= (step / std::f64::consts::TAU).round() * std::f64::consts::TAU;
        turned += step;
    }
    ((turned.abs() - std::f64::consts::TAU).abs() < 0.1).then_some(apex)
}

fn reversed_outer(surface: &mt::Surface, wire: &mt::Wire, tol: f64) -> bool {
    if let mt::Surface::RevolutedCurve(proc) = surface {
        let rc = proc.entity();
        let curve = rc.entity_curve();
        let on_axis = |p: mt::Point3| (p - rc.origin()).cross(rc.axis()).magnitude() <= tol;
        // A compact support has two legitimate sides of a closed trim (a sphere's
        // hemispheres, for example); its winding must choose the side, not repair it.
        if (on_axis(curve.front()) && on_axis(curve.back())) || curve.front().distance(curve.back()) <= tol {
            return false;
        }
    }
    let periods = truck_meshalgo::tessellation::surface_periods(surface);
    let mut first = None::<[f64; 2]>;
    let mut previous = None::<[f64; 2]>;
    let (mut area, mut magnitude) = (0.0, 0.0);
    for edge in wire.edge_iter() {
        let curve = edge.oriented_curve();
        let (a, b) = curve.range_tuple();
        for k in 0..8 {
            let point = curve.subs(a + (b - a) * f64::from(k) / 8.0);
            let hint = previous.map(|p| (p[0], p[1]));
            let valid = |&(u, v): &(f64, f64)| u.is_finite() && v.is_finite() && surface.subs(u, v).distance(point) <= tol;
            let Some((u, v)) = truck_meshalgo::tessellation::project_trim_point(surface, point, hint, tol).filter(valid) else {
                return false;
            };
            // A pole has no unique parameter in its collapsed direction. Its arbitrary
            // search result cannot determine the winding of an outer loop.
            let (du, dv) = (surface.uder(u, v), surface.vder(u, v));
            if du.cross(dv).magnitude2() <= 1e-12 * (du.magnitude2() + dv.magnitude2()).powi(2) {
                return false;
            }
            let mut p = [u, v];
            let origin = *first.get_or_insert(p);
            if let Some(prev) = previous {
                for (d, x) in p.iter_mut().enumerate() {
                    if let Some(period) = periods.get(d).copied().flatten().filter(|p| *p > 0.0) {
                        *x -= ((*x - prev[d]) / period).round() * period;
                    }
                }
                let cross = (prev[0] - origin[0]) * (p[1] - origin[1]) - (p[0] - origin[0]) * (prev[1] - origin[1]);
                area += cross;
                magnitude += cross.abs();
            }
            previous = Some(p);
        }
    }
    let (Some(first), Some(last)) = (first, previous) else { return false };
    if periods.iter().enumerate().any(|(d, p)| p.is_some_and(|p| (first[d] - last[d]).abs() > p * 0.5)) {
        return false;
    }
    area < -16.0 * f64::EPSILON * magnitude
}

/// Derive a polygonal face's support plane from its effective outer loop,
/// in wire order. Canonical shared curve directions need not follow that loop.
fn polygonal_surface(wires: &[mt::Wire], outer: Option<usize>) -> R<mt::Surface> {
    let wire = wires.get(outer.unwrap_or(0)).ok_or("face without an outer boundary")?;
    let points: Vec<_> = wire
        .edge_iter()
        .flat_map(|edge| {
            let curve = edge.oriented_curve();
            let (start, end) = curve.range_tuple();
            (0..8).map(move |sample| curve.subs(start + (end - start) * f64::from(sample) / 8.0))
        })
        .collect();
    crate::plane_fit::plane_through(&points).map(mt::Surface::Plane).ok_or_else(|| "polygonal face without a plane".into())
}

impl Builder {
    fn vertex(&mut self, cx: &Ctx, id: u64) -> R<mt::Vertex> {
        if let Some(v) = self.vertices.get(&id) {
            return Ok(v.clone());
        }
        let e = entity(cx, id)?;
        if e.name() != "VERTEX_POINT" {
            return Err(format!("#{id}: expected VERTEX_POINT, found {}", e.name()));
        }
        let p = geom::point(cx, rid(e.params().get(1), "VERTEX_POINT")?)?;
        let v = mt::Vertex::new(p);
        self.vertices.insert(id, v.clone());
        Ok(v)
    }

    /// Kernel edges (start to end) of an EDGE_CURVE.
    fn edge_curve(&mut self, cx: &Ctx, id: u64) -> R<Vec<mt::Edge>> {
        if let Some(e) = self.edges.get(&id) {
            return Ok(e.clone());
        }
        let e = entity(cx, id)?;
        if e.name() != "EDGE_CURVE" {
            return Err(format!("#{id}: unsupported edge {}", e.name()));
        }
        let p = e.params();
        let (vs_id, ve_id) = (rid(p.get(1), "edge start")?, rid(p.get(2), "edge end")?);
        let vs = self.vertex(cx, vs_id)?;
        let ve = self.vertex(cx, ve_id)?;
        let sense = self.source_orientation(p.get(4), "edge curve")?;
        let g = geom::curve(cx, rid(p.get(3), "edge geometry")?, 0)?;
        let closed = vs_id == ve_id;
        let pieces =
            guard("step edge", || geom::edge_pieces(&g, vs.point(), ve.point(), sense, closed, cx.tol, cx.snap).map_err(crate::KernelError::Failed))
                .map_err(|e| e.to_string())?;
        let n = pieces.len();
        let mut out = Vec::with_capacity(n);
        let mut cur = vs.clone();
        for (i, c) in pieces.into_iter().enumerate() {
            let next = if i + 1 == n { ve.clone() } else { mt::Vertex::new(c.back()) };
            out.push(mt::Edge::new_unchecked(&cur, &next, c));
            cur = next;
        }
        self.edges.insert(id, out.clone());
        Ok(out)
    }

    /// Edges of an ORIENTED_EDGE (or a bare EDGE_CURVE) in loop order.
    fn oriented_edge(&mut self, cx: &Ctx, id: u64, depth: usize) -> R<Vec<mt::Edge>> {
        if depth > 4 {
            return Err("oriented edges nested too deeply".into());
        }
        let e = entity(cx, id)?;
        match e.name() {
            "ORIENTED_EDGE" => {
                let p = e.params();
                let inner = self.oriented_edge(cx, rid(p.get(3), "ORIENTED_EDGE")?, depth + 1)?;
                if self.source_orientation(p.get(4), "oriented edge")? { Ok(inner) } else { Ok(inner.iter().rev().map(mt::Edge::inverse).collect()) }
            }
            _ => self.edge_curve(cx, id),
        }
    }

    fn poly_loop(&mut self, cx: &Ctx, pts: &[u64]) -> R<Vec<mt::Edge>> {
        let n = pts.len();
        if !(3..=MAX_LOOP).contains(&n) {
            return Err(format!("polygon loop with {n} points"));
        }
        let mut verts = Vec::with_capacity(n);
        for &id in pts {
            if let Some(v) = self.vertices.get(&id) {
                verts.push(v.clone());
            } else {
                let v = mt::Vertex::new(geom::point(cx, id)?);
                self.vertices.insert(id, v.clone());
                verts.push(v);
            }
        }
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let (Some(&a), Some(&b)) = (pts.get(i), pts.get((i + 1) % n)) else { continue };
            // A face bound may reverse its entire loop below. Share raw edges
            // in both directions before applying that bound orientation.
            if let Some(e) = self.poly_edges.get(&(a, b)) {
                out.push(e.clone());
                continue;
            }
            if let Some(e) = self.poly_edges.get(&(b, a)) {
                out.push(e.inverse());
                continue;
            }
            let (Some(va), Some(vb)) = (verts.get(i), verts.get((i + 1) % n)) else { continue };
            if va.point().distance(vb.point()) < 1e-12 {
                return Err("polygon loop with repeated points".into());
            }
            let e = mt::Edge::try_new(va, vb, mt::Curve::Line(mt::Line(va.point(), vb.point()))).map_err(|e| format!("polygon edge: {e}"))?;
            self.poly_edges.insert((a, b), e.clone());
            out.push(e);
        }
        Ok(out)
    }

    /// A face bound as a wire (oriented by the bound's orientation), or `None` for a vertex loop.
    fn bound(&mut self, cx: &Ctx, id: u64) -> R<Option<mt::Wire>> {
        let b = entity(cx, id)?;
        if !matches!(b.name(), "FACE_BOUND" | "FACE_OUTER_BOUND") {
            return Err(format!("#{id}: unsupported face bound {}", b.name()));
        }
        let lp_id = rid(b.params().get(1), "face bound loop")?;
        let orient = self.source_orientation(b.params().get(2), "face bound")?;
        let lp = entity(cx, lp_id)?;
        let edges = match lp.name() {
            "EDGE_LOOP" => {
                let ids = self.source_refs(lp.params().get(1), "edge loop", MAX_LOOP)?;
                if ids.is_empty() || ids.len() > MAX_LOOP {
                    return Err(format!("edge loop with {} edges", ids.len()));
                }
                let mut v: Vec<mt::Edge> = Vec::new();
                for oe in ids {
                    v.extend(self.oriented_edge(cx, oe, 0)?);
                }
                // A seam is used once each way; the same edge twice in one direction bounds
                // nothing (and a loop repeating it thousands of times stalls tessellation).
                let mut runs = std::collections::HashSet::new();
                if v.iter().any(|e| !runs.insert((e.id(), e.orientation()))) {
                    return Err(format!("edge loop #{lp_id} runs along the same edge twice in the same direction"));
                }
                v
            }
            "POLY_LOOP" => self.poly_loop(cx, &self.source_refs(lp.params().get(1), "polygon loop", MAX_LOOP)?)?,
            "VERTEX_LOOP" if !self.strict_open => return Ok(None),
            n => return Err(format!("unsupported loop {n}")),
        };
        let mut w: mt::Wire = edges.into();
        if !w.is_closed() {
            return Err("face boundary is not a closed loop".into());
        }
        if !orient {
            w.invert();
        }
        Ok(Some(w))
    }

    /// A face (ADVANCED_FACE, FACE_SURFACE, ORIENTED_FACE or a polygonal FACE).
    fn face(&mut self, cx: &Ctx, id: u64, depth: usize) -> R<mt::Face> {
        if depth > 4 {
            return Err("oriented faces nested too deeply".into());
        }
        self.faces += 1;
        if self.faces > MAX_FACES {
            return Err(format!("more than {MAX_FACES} faces"));
        }
        let e = entity(cx, id)?;
        let p = e.params();
        if e.name() == "ORIENTED_FACE" {
            let mut f = self.face(cx, rid(p.get(2), "ORIENTED_FACE")?, depth + 1)?;
            if !self.source_orientation(p.get(3), "oriented face")? {
                f.invert();
            }
            return Ok(f);
        }
        if !matches!(e.name(), "ADVANCED_FACE" | "FACE_SURFACE" | "FACE") {
            return Err(format!("unsupported face {}", e.name()));
        }
        let bounds = self.source_refs(p.get(1), "face bounds", MAX_BOUNDS)?;
        if bounds.len() > MAX_BOUNDS {
            return Err(format!("a face with more than {MAX_BOUNDS} boundary loops"));
        }
        let mut wires = Vec::new();
        let mut outer = None;
        let mut edges = 0usize;
        for b in bounds {
            if let Some(w) = self.bound(cx, b)? {
                if entity(cx, b)?.name() == "FACE_OUTER_BOUND" {
                    outer = Some(wires.len());
                }
                edges = edges.saturating_add(w.len());
                if edges > MAX_LOOP {
                    return Err(format!("a face with more than {MAX_LOOP} boundary edges"));
                }
                wires.push(w);
            }
        }
        if wires.is_empty() {
            return Err("face without boundary edges".into());
        }
        let extent: Vec<mt::Point3> = wires
            .iter()
            .filter(|_| e.name() != "FACE")
            .flat_map(|w| w.edge_iter())
            .flat_map(|e| {
                let c = e.curve();
                let (t0, t1) = c.range_tuple();
                (0..=8).map(move |i| c.subs(t0 + (t1 - t0) * i as f64 / 8.0)).collect::<Vec<_>>()
            })
            .collect();
        // Seam edges: used twice by the face's loops.
        let mut uses: HashMap<mt::EdgeID, usize> = HashMap::new();
        for e in wires.iter().flat_map(|w| w.edge_iter()) {
            *uses.entry(e.id()).or_default() += 1;
        }
        let mut seen = std::collections::HashSet::new();
        let seam: Vec<mt::Point3> = wires
            .iter()
            .flat_map(|w| w.edge_iter())
            .filter(|e| uses.get(&e.id()).copied().unwrap_or(0) > 1 && seen.insert(e.id()))
            .flat_map(|e| {
                let c = e.curve();
                let (t0, t1) = c.range_tuple();
                (0..=8).map(move |i| c.subs(t0 + (t1 - t0) * i as f64 / 8.0)).collect::<Vec<_>>()
            })
            .collect();
        let mut surface = if e.name() == "FACE" {
            polygonal_surface(&wires, outer)?
        } else {
            let sid = rid(p.get(2), "face geometry")?;
            let sense = self.source_orientation(p.get(3), "face surface")?;
            guard("step surface", || geom::surface(cx, sid, &extent, &seam, sense, 0).map_err(crate::KernelError::Failed))
                .map_err(|e| e.to_string())?
        };
        // An explicit outer bound encloses the face. Some exporters give its surface the
        // opposite sense; treating that loop as a hole meshes the rest of the supporting
        // cylinder instead. Match the surface to the outer loop without reversing
        // shared topological edges. Winding loops (bands and pole seams) are left alone.
        if e.name() != "FACE" && seam.is_empty() && outer.and_then(|i| wires.get(i)).is_some_and(|w| reversed_outer(&surface, w, cx.tol)) {
            let sid = rid(p.get(2), "face geometry")?;
            let sense = self.source_orientation(p.get(3), "face surface")?;
            surface = guard("step surface orientation", || geom::surface(cx, sid, &extent, &seam, !sense, 0).map_err(crate::KernelError::Failed))
                .map_err(|e| e.to_string())?;
        }
        // A cone face bounded only by a ring round its axis (no vertex at the point, or a
        // VERTEX_LOOP there, which has no edges) covers the cone up to its point. Its surface
        // was spanned over the ring alone, a sliver at the base; it is spanned to the apex,
        // and the ring is joined to the apex by a seam line out and back, as a cone with a
        // seam is written.
        let (mut wires, mut surface) = (wires, surface);
        if e.name() != "FACE"
            && seam.is_empty()
            && let [ring] = wires.as_slice()
            && let Some(apex) = enclosed_apex(&surface, ring, cx.tol)
            && let Some(first) = ring.edge_iter().next()
        {
            let v = first.front().clone();
            let a = mt::Vertex::new(apex);
            let line = mt::Edge::new_unchecked(&v, &a, mt::Curve::Line(mt::Line(v.point(), apex)));
            let mut to_apex = extent.clone();
            to_apex.push(apex);
            let seam_line = [v.point(), apex];
            let sid = rid(p.get(2), "face geometry")?;
            let sense = self.source_orientation(p.get(3), "face surface")?;
            let spanned =
                guard("step cone to its point", || geom::surface(cx, sid, &to_apex, &seam_line, sense, 0).map_err(crate::KernelError::Failed))
                    .map_err(|e| e.to_string())?;
            let mut edges: Vec<mt::Edge> = ring.edge_iter().cloned().collect();
            edges.push(line.clone());
            edges.push(line.inverse());
            wires = vec![edges.into()];
            surface = spanned;
        }
        // Loops on a surface of revolution start away from the axis: a pole (cone apex, sphere
        // pole) has no definite rotation parameter, and the mesher takes the first point's
        // parameter as the anchor for the rest of the loop.
        let wires: Vec<mt::Wire> = match &surface {
            mt::Surface::RevolutedCurve(rc) => {
                let (o, a) = (rc.entity().origin(), rc.entity().axis());
                let dist = |e: &mt::Edge| {
                    let v = e.front().point() - o;
                    (v - a * v.dot(a)).magnitude()
                };
                wires
                    .into_iter()
                    .map(|w| {
                        let edges: Vec<mt::Edge> = w.edge_iter().cloned().collect();
                        let start = edges.iter().enumerate().max_by(|x, y| dist(x.1).total_cmp(&dist(y.1))).map(|(i, _)| i).unwrap_or(0);
                        edges.iter().skip(start).chain(edges.iter().take(start)).cloned().collect::<Vec<_>>().into()
                    })
                    .collect()
            }
            // A loop passing a vertex twice (a figure eight through a pole, as written for a
            // torus whose tube touches its axis) starts at a vertex it passes once.
            _ => wires
                .into_iter()
                .map(|w| {
                    let edges: Vec<mt::Edge> = w.edge_iter().cloned().collect();
                    // Counted once: a loop may hold 100,000 edges, and asking per edge how
                    // often its front vertex appears would scan them all again each time.
                    let mut fronts: HashMap<_, usize> = HashMap::new();
                    for e in &edges {
                        *fronts.entry(e.front().id()).or_default() += 1;
                    }
                    let passes = |e: &mt::Edge| fronts.get(&e.front().id()).copied().unwrap_or(0);
                    match edges.first().map(passes) {
                        Some(n) if n > 1 => {
                            let start = edges.iter().position(|e| passes(e) == 1).unwrap_or(0);
                            edges.iter().skip(start).chain(edges.iter().take(start)).cloned().collect::<Vec<_>>().into()
                        }
                        _ => w,
                    }
                })
                .collect(),
        };
        // A loop that passes a vertex twice runs along a surface seam; a single open sheet on a
        // periodic B-spline surface legitimately repeats its seam edge, so `strict_open` cannot
        // reject it on truck's wire check alone. Cylinders and other revolved surfaces keep the
        // authored-seam certificate below: without it, malformed cylinder seams would be accepted.
        let periodic_seam = matches!(&surface, &mt::Surface::NurbsSurface(_) | &mt::Surface::BSplineSurface(_))
            && wires.iter().any(|w| {
                let mut fronts: HashMap<_, usize> = HashMap::new();
                for e in w.edge_iter() {
                    *fronts.entry(e.front().id()).or_default() += 1;
                }
                fronts.values().any(|n| *n > 1)
            });
        match mt::Face::try_new(wires.clone(), surface.clone()) {
            Ok(f) => Ok(f),
            // Faces on periodic surfaces run along a seam edge twice: valid in STEP.
            Err(truck_topology::errors::Error::NotSimpleWire)
                if !self.strict_open
                    || periodic_seam
                    || (self.allow_periodic_cylinder
                        && depth == 0
                        && e.name() == "ADVANCED_FACE"
                        && authored_full_cylinder_seam(cx, p).is_some()) =>
            {
                Ok(mt::Face::new_unchecked(wires, surface))
            }
            Err(e) => Err(format!("face: {e}")),
        }
    }

    fn shell(&mut self, cx: &Ctx, id: u64, failed: &mut Vec<String>, require_all_faces: bool) -> R<(mt::Shell, bool, usize, Vec<u64>)> {
        let e = entity(cx, id)?;
        let p = e.params();
        let face_refs = |value: Option<&Param>| -> R<Vec<u64>> {
            if self.strict_open {
                return checked_refs(value, "open shell faces", MAX_FACES);
            }
            if !require_all_faces {
                return Ok(refs(value));
            }
            let list = value.and_then(Param::as_list).ok_or("void shell without a face list")?;
            if list.len() > MAX_FACES {
                return Err(format!("shell with {} faces", list.len()));
            }
            list.iter().map(|face| rid(Some(face), "void shell face")).collect()
        };
        let (faces, flip, closed) = match e.name() {
            "CLOSED_SHELL" => (face_refs(p.get(1))?, false, true),
            "OPEN_SHELL" => (face_refs(p.get(1))?, false, false),
            "ORIENTED_CLOSED_SHELL" | "ORIENTED_OPEN_SHELL" => {
                let inner = entity(cx, rid(p.get(2), "oriented shell")?)?;
                if require_all_faces && inner.name() != "CLOSED_SHELL" {
                    return Err(format!("oriented void shell #{id} does not reference a closed shell"));
                }
                (face_refs(inner.params().get(1))?, !self.source_orientation(p.get(3), "face surface")?, e.name() == "ORIENTED_CLOSED_SHELL")
            }
            n => return Err(format!("unsupported shell {n}")),
        };
        if faces.len() > MAX_FACES {
            return Err(format!("shell with {} faces", faces.len()));
        }
        // Each face bounds a shell once; a list repeating one face thousands of times would
        // rebuild it each time.
        let mut listed = std::collections::HashSet::with_capacity(faces.len());
        if let Some(f) = faces.iter().find(|f| !listed.insert(**f)) {
            return Err(format!("shell #{id} lists face #{f} more than once"));
        }
        self.allow_periodic_cylinder = self.strict_open && !closed && faces.len() == 1;
        let allow_offset_ball = e.name() == "CLOSED_SHELL" && faces.len() == 1;
        let mut out = Vec::with_capacity(faces.len());
        let mut origin = Vec::with_capacity(faces.len());
        for f in faces {
            match self.face(cx, f, 0) {
                Ok(mut face) => {
                    if flip {
                        face.invert();
                    }
                    out.push(face);
                    origin.push(f);
                }
                Err(err) => {
                    if self.faces > MAX_FACES {
                        return Err(err);
                    }
                    let detail = format!("face #{f}: {err}");
                    if require_all_faces {
                        return Err(detail);
                    }
                    failed.push(detail);
                }
            }
        }
        if out.is_empty() {
            return Err("no face could be imported".into());
        }
        let read = out.len();
        if self.allow_periodic_cylinder
            && let ([source], [id]) = (out.as_slice(), origin.as_slice())
            && let Ok(record) = entity(cx, *id)
            && record.name() == "ADVANCED_FACE"
            && let Some(seam) = authored_full_cylinder_seam(cx, record.params())
        {
            let parts = canonical_cylinder_band(seam, source).ok_or("certified STEP cylinder seam could not be split")?;
            origin = vec![*id; parts.len()];
            out = parts;
        }
        let ball = match (out.as_slice(), origin.as_slice()) {
            ([face], [file_face]) => whole_sphere(cx, *file_face, face, allow_offset_ball).map(|patches| (*file_face, patches)),
            _ => None,
        };
        if let Some((file_face, patches)) = ball {
            origin = vec![file_face; patches.len()];
            out = patches;
        }
        let out = super::split::split_bands(out, &mut origin, failed, cx.tol);
        Ok((out.into(), closed, read, origin))
    }
}

/// Unlike a generic periodic face, this authored boundary is a single
/// explicitly circular seam used once in each direction.
fn authored_offset_ball_circle(cx: &Ctx, face: u64) -> Option<(mt::Point3, f64)> {
    fn params<'a>(cx: &Ctx<'a>, id: u64, kind: &str) -> Option<&'a [Param]> {
        let e = entity(cx, id).ok()?;
        (!e.is_complex() && e.name() == kind).then(|| e.params())
    }
    let rf = |p: &[Param], i: usize| p.get(i)?.as_ref_id();
    let f = params(cx, face, "ADVANCED_FACE")?;
    let [bound] = f.get(1)?.as_list()? else { return None };
    let bound = params(cx, bound.as_ref_id()?, "FACE_OUTER_BOUND")?;
    let loop_ = params(cx, rf(bound, 1)?, "EDGE_LOOP")?;
    let [a, b] = loop_.get(1)?.as_list()? else { return None };
    let a = params(cx, a.as_ref_id()?, "ORIENTED_EDGE")?;
    let b = params(cx, b.as_ref_id()?, "ORIENTED_EDGE")?;
    let curve = rf(a, 3)?;
    if rf(b, 3)? != curve || a.get(4)?.as_bool()? == b.get(4)?.as_bool()? {
        return None;
    }
    let edge = params(cx, curve, "EDGE_CURVE")?;
    if rf(edge, 1)? == rf(edge, 2)? {
        return None;
    }
    let circle = rf(edge, 3)?;
    let cp = params(cx, circle, "CIRCLE")?;
    params(cx, rf(cp, 1)?, "AXIS2_PLACEMENT_3D")?;
    let geom::CurveGeo::Conic { f, a, b } = geom::curve(cx, circle, 0).ok()? else { return None };
    (a == b && a.is_finite() && a > 0.0).then_some((f.o, a))
}

/// A ball written as one face on a sphere bounded only by its seam, run out and back from pole
/// to pole. Truck meshes a face on a revolved surface in parameter space, where that loop
/// encloses nothing, so the ball is built as the kernel's own sphere instead: six patches with
/// no pole or seam inside them (`build::sphere_patch_faces`), turned inside out for a void.
/// `None` for any other face.
fn whole_sphere(cx: &Ctx, file_face: u64, face: &mt::Face, allow_offset_ball: bool) -> Option<Vec<mt::Face>> {
    use mt::{ParametricSurface3D, SearchParameter};
    let surface = entity(cx, file_face).ok()?.params().get(2).and_then(Param::as_ref_id)?;
    let certified = match entity(cx, surface).ok()?.name() {
        "SPHERICAL_SURFACE" => None,
        "OFFSET_SURFACE" if allow_offset_ball => Some((geom::direct_offset_sphere(cx, surface)?, authored_offset_ball_circle(cx, file_face)?)),
        _ => return None,
    };
    let wires = face.boundaries();
    let edges: Vec<&mt::Edge> = wires.iter().flat_map(|w| w.edge_iter()).collect();
    let mut uses: HashMap<mt::EdgeID, usize> = HashMap::new();
    let mut poles: Vec<mt::Vertex> = Vec::new();
    for e in &edges {
        *uses.entry(e.id()).or_default() += 1;
        for v in [e.front(), e.back()] {
            if !poles.iter().any(|p| p.id() == v.id()) {
                poles.push(v.clone());
            }
        }
    }
    // Every edge a seam (used once each way), and the two vertices it joins are the poles.
    if uses.is_empty() || uses.values().any(|n| *n != 2) {
        return None;
    }
    let [a, b] = poles.as_slice() else { return None };
    let (a, b) = (a.point(), b.point());
    let center = a + (b - a) * 0.5;
    let radius = a.distance(b) * 0.5;
    let (center, radius, tol) = if let Some(((declared, declared_r), (circle, circle_r))) = certified {
        // Do not use imported model uncertainty to convert a mismatched seam
        // into a different solid. Allow ordinary serialization and ULP error.
        let max_coord = [a, b, declared, circle].iter().fold(1.0_f64, |scale, p| scale.max(p.x.abs()).max(p.y.abs()).max(p.z.abs()));
        let tol = (declared_r * 1e-7).max(64.0 * f64::EPSILON * max_coord);
        if !tol.is_finite()
            || tol > declared_r * 1e-5
            || ![
                center.distance(declared),
                circle.distance(declared),
                (radius - declared_r).abs(),
                (circle_r - declared_r).abs(),
                (a.distance(declared) - declared_r).abs(),
                (b.distance(declared) - declared_r).abs(),
            ]
            .iter()
            .all(|d| *d <= tol)
        {
            return None;
        }
        (declared, declared_r, tol)
    } else {
        (center, radius, cx.tol.max(radius * 1e-6))
    };
    // The seam is a meridian: all of it on the sphere whose diameter joins the poles.
    let samples = |e: &&mt::Edge| {
        let c = e.curve();
        let (t0, t1) = c.range_tuple();
        (0..=8).map(move |i| c.subs(t0 + (t1 - t0) * i as f64 / 8.0))
    };
    if !(radius.is_finite() && radius > tol) || !edges.iter().flat_map(samples).all(|p| (p.distance(center) - radius).abs() <= tol) {
        return None;
    }
    // Ball or void: the face's normal at the middle of the seam, against the way out of the centre.
    let probe = edges.first().and_then(|e| samples(e).nth(4))?;
    let oriented = face.oriented_surface();
    let (u, v) = oriented.search_parameter(probe, mt::SPHint2D::None, 100)?;
    let normal = oriented.normal(u, v);
    let sense = normal.dot(probe - center);
    if certified.is_some() {
        let length = normal.magnitude();
        if !sense.is_finite() || !length.is_finite() || length == 0.0 || sense.abs() / (length * radius) < 1.0 - 1e-6 {
            return None;
        }
    }
    let outward = sense > 0.0;
    let z = (crate::body::from_p3(a) - crate::body::from_p3(b)).normalized()?;
    let x = z.any_perp();
    let c = crate::body::from_p3(center);
    let mut patches = guard("step sphere", || crate::build::sphere_patch_faces(c, radius, [x, z.cross(x), z])).ok()?;
    if !outward {
        for f in &mut patches {
            f.invert();
        }
    }
    Some(patches)
}

/// Read a solid-like representation item: MANIFOLD_SOLID_BREP, BREP_WITH_VOIDS, FACETED_BREP,
/// or a SHELL_BASED_SURFACE_MODEL (closed shells give solids, open ones open bodies).
pub(crate) fn read_item(cx: &Ctx, id: u64) -> R<BrepOut> {
    let e = entity(cx, id)?;
    let p = e.params();
    let mut b = Builder::default();
    let mut failed = Vec::new();
    let mut shells = Vec::new();
    let mut closed = true;
    let mut file_faces = 0;
    // The file face each kernel face comes from (in face order).
    let mut face_origin = Vec::new();
    match e.name() {
        "MANIFOLD_SOLID_BREP" | "FACETED_BREP" | "BREP_WITH_VOIDS" => {
            let outer_id = rid(p.get(1), "brep outer shell")?;
            let (s, c, n, o) = b.shell(cx, outer_id, &mut failed, false)?;
            closed &= c;
            file_faces += n;
            shells.push(s);
            face_origin.extend(o);
            if e.name() == "BREP_WITH_VOIDS" {
                // Omitting an unreadable cavity would turn this item into a
                // different, sometimes still closed and exportable, solid.
                let voids = checked_refs(p.get(2), "void shell list", MAX_FACES)?;
                // A different ORIENTED_CLOSED_SHELL id can still denote the same
                // underlying CLOSED_SHELL. Count each source shell only once,
                // including the outer shell; otherwise material can be subtracted
                // repeatedly even though each individual shell is closed.
                let source = |id| -> R<u64> {
                    let shell = entity(cx, id)?;
                    if matches!(shell.name(), "ORIENTED_CLOSED_SHELL" | "ORIENTED_OPEN_SHELL") {
                        rid(shell.params().get(2), "oriented shell source")
                    } else {
                        Ok(id)
                    }
                };
                let mut used = std::collections::HashSet::from([source(outer_id)?]);
                for &v in &voids {
                    let id = source(v).map_err(|err| format!("void shell #{v}: {err}"))?;
                    if !used.insert(id) {
                        return Err(format!("void shell #{v}: duplicate or outer shell source #{id}"));
                    }
                }
                for v in voids {
                    let (s, is_closed, n, o) = b.shell(cx, v, &mut failed, true).map_err(|err| format!("void shell #{v}: {err}"))?;
                    if !is_closed {
                        return Err(format!("void shell #{v} is not closed"));
                    }
                    file_faces += n;
                    shells.push(s);
                    face_origin.extend(o);
                }
            }
        }
        "SHELL_BASED_SURFACE_MODEL" => {
            let shell_ids = checked_refs(p.get(1), "surface model shells", MAX_FACES)?;
            if let [id] = shell_ids.as_slice() {
                let shell = entity(cx, *id)?;
                b.strict_open = match shell.name() {
                    "OPEN_SHELL" => true,
                    "ORIENTED_OPEN_SHELL" => {
                        let parms = shell.params();
                        if parms.len() != 4 || !matches!(parms.get(1), Some(Param::Derived)) {
                            return Err(format!("oriented open shell #{id} lacks its derived face list"));
                        }
                        let inner = rid(parms.get(2), "oriented open shell source")?;
                        if entity(cx, inner)?.name() != "OPEN_SHELL" {
                            return Err(format!("oriented open shell #{id} does not reference a direct open shell"));
                        }
                        if parms[3].as_bool().is_none() {
                            return Err(format!("oriented open shell #{id} lacks an explicit orientation"));
                        }
                        true
                    }
                    _ => false,
                };
            }
            for s in shell_ids {
                match b.shell(cx, s, &mut failed, false) {
                    Ok((s, c, n, o)) => {
                        closed &= c;
                        file_faces += n;
                        shells.push(s);
                        face_origin.extend(o);
                    }
                    Err(err) => failed.push(format!("shell #{s}: {err}")),
                }
            }
        }
        n => return Err(format!("unsupported item {n}")),
    }
    if shells.is_empty() {
        return Err(failed.first().cloned().unwrap_or_else(|| "no shells".into()));
    }
    // `mt::Solid::try_new` only checks each shell (non-empty, connected, closed, no singular
    // vertex) and hands the shells back unchanged (truck-topology 0.6.0), so the same checks run
    // here on the borrowed shells. The successful path used to clone every face, edge, vertex,
    // curve and surface to keep a copy that was then dropped.
    let checked = guard("step solid", || {
        for shell in &shells {
            if shell.is_empty() {
                return Err(crate::KernelError::Failed("empty shell".into()));
            }
            if !shell.is_connected() {
                return Err(crate::KernelError::Failed("shell is not connected".into()));
            }
            if shell.shell_condition() != mt::ShellCondition::Closed {
                return Err(crate::KernelError::Failed("shell is not closed".into()));
            }
            if !shell.singular_vertices().is_empty() {
                return Err(crate::KernelError::Failed("shell is not manifold".into()));
            }
        }
        Ok(())
    });
    if checked.is_err() {
        closed = false;
    }
    // A void's faces face into the cavity, out of the material: it encloses volume of the
    // opposite sign to the outer shell. The ORIENTED_CLOSED_SHELL flag alone doesn't say so:
    // some exporters write .F. over a shell already facing into the cavity (#3730), others .T.
    // A void enclosing volume of the outer shell's sign is turned inside out.
    if e.name() == "BREP_WITH_VOIDS"
        && checked.is_ok()
        && let Some((outer, voids)) = shells.split_first_mut()
        && let Some(outside) = crate::body::shell_volume(outer)
    {
        for void in voids {
            if crate::body::shell_volume(void).is_some_and(|v| v * outside > 0.0) {
                for face in void.face_iter_mut() {
                    face.invert();
                }
            }
        }
    }
    let intentional_open = b.strict_open
        && !closed
        && failed.is_empty()
        && shells.len() == 1
        && guard("explicit open STEP shell", || {
            let shell = &shells[0];
            Ok(!shell.is_empty()
                && shell.is_connected()
                && shell.shell_condition() == mt::ShellCondition::Oriented
                && shell.singular_vertices().is_empty())
        })
        .unwrap_or(false);
    Ok(BrepOut { solid: mt::Solid::new_unchecked(shells), failed, closed, intentional_open, file_faces, face_origin })
}
