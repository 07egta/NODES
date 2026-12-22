//! Mass properties of a B-rep body by quadrature on its trimmed faces
//! ([`solidcraft_geom::green_mass`]), with no tessellation.
//!
//! The kernel stores no parameter-space trim curves: each boundary edge is its model-space
//! curve (line, B-spline, rational B-spline or surface intersection), and its surface
//! parameters are found by projection at every quadrature point. An intersection edge is
//! solved on both of its surfaces, so its leader polyline is only the starting point. A
//! curved edge between two faces is solved the same way against those two faces' surfaces:
//! its stored curve is only the starting point, so a curve that is off its surfaces by more
//! than rounding (an arc fitted through the boolean's vertex points, say) does not bias the
//! mass properties.

use std::collections::HashMap;

use crate::{Body, KernelError, guard};
use mt::{BoundedCurve, ParametricCurve, ParametricSurface};
use solidcraft_geom::Vec3;
use solidcraft_geom::green_mass as gm;
use solidcraft_geom::green_mass::TrimCurve as _;
use truck_modeling as mt;

const MAX_FACES: usize = 512;
const MAX_EDGE_USES: usize = 4096;
const EVALUATIONS: usize = 12_000_000;

/// Area, volume and centroids from trimmed-face quadrature.
#[derive(Clone, Copy, Debug)]
pub struct QuadratureMass {
    pub area: f64,
    pub area_centroid: Vec3,
    /// Signed enclosed volume; meaningful for a closed body only.
    pub volume: f64,
    /// `None` when the signed volume is zero.
    pub volume_centroid: Option<Vec3>,
    /// Estimated quadrature error relative to the body size (not a certified bound).
    pub estimated_error: f64,
    /// Largest distance between a boundary curve and its face's surface, in mm.
    pub deviation: f64,
}

struct Surface(mt::Surface);

fn p3(p: mt::Point3) -> gm::P3 {
    [p.x, p.y, p.z]
}
fn v3(v: mt::Vector3) -> gm::P3 {
    [v.x, v.y, v.z]
}

fn distinct(knots: impl IntoIterator<Item = f64>) -> Vec<f64> {
    let mut out: Vec<f64> = knots.into_iter().collect();
    out.sort_by(f64::total_cmp);
    out.dedup();
    out
}

fn curve_knots(c: &mt::Curve) -> Vec<f64> {
    match c {
        mt::Curve::BSplineCurve(c) => distinct(c.knot_vec().iter().copied()),
        mt::Curve::NurbsCurve(c) => distinct(c.knot_vec().iter().copied()),
        mt::Curve::Line(_) | mt::Curve::IntersectionCurve(_) => Vec::new(),
    }
}

impl gm::TrimSurface for Surface {
    fn jet(&self, u: f64, v: f64) -> Option<gm::Jet> {
        Some(gm::Jet { p: p3(self.0.subs(u, v)), du: v3(self.0.uder(u, v)), dv: v3(self.0.vder(u, v)) })
    }

    fn bounds(&self, axis: usize) -> Option<[f64; 2]> {
        if matches!(self.0, mt::Surface::Plane(_)) {
            return None;
        }
        let (u, v) = self.0.parameter_range();
        let range = if axis == 0 { u } else { v };
        let value = |b: std::ops::Bound<f64>| match b {
            std::ops::Bound::Included(x) | std::ops::Bound::Excluded(x) => Some(x),
            std::ops::Bound::Unbounded => None,
        };
        Some([value(range.0)?, value(range.1)?])
    }

    fn breaks(&self, axis: usize) -> Vec<f64> {
        match &self.0 {
            mt::Surface::Plane(_) => Vec::new(),
            mt::Surface::BSplineSurface(s) => distinct(if axis == 0 { s.uknot_vec() } else { s.vknot_vec() }.iter().copied()),
            mt::Surface::NurbsSurface(s) => distinct(if axis == 0 { s.uknot_vec() } else { s.vknot_vec() }.iter().copied()),
            mt::Surface::RevolutedCurve(s) => {
                // A reversed placement swaps the profile and angle parameters.
                if (axis == 0) == s.orientation() {
                    curve_knots(s.entity().entity_curve())
                } else {
                    (1..4).map(|k| f64::from(k) * std::f64::consts::FRAC_PI_2).collect()
                }
            }
        }
    }
}

/// A parametric edge curve.
struct Parametric {
    curve: mt::Curve,
    range: [f64; 2],
    breaks: Vec<f64>,
    id: mt::EdgeID,
}

impl gm::TrimCurve for Parametric {
    fn range(&self) -> [f64; 2] {
        self.range
    }
    fn breaks(&self) -> Vec<f64> {
        self.breaks.clone()
    }
    fn jet(&self, t: f64) -> Option<(gm::P3, gm::P3)> {
        Some((p3(self.curve.subs(t)), v3(self.curve.der(t))))
    }
}

/// An intersection edge before its two surfaces are borrowed.
struct Intersection {
    surfaces: [Surface; 2],
    range: [f64; 2],
    breaks: Vec<f64>,
    leader: gm::Leader,
}

enum Edge {
    Parametric(Parametric),
    Intersection(Box<Intersection>),
}

impl Edge {
    fn describe(&self) -> String {
        match self {
            Edge::Parametric(c) => {
                format!("{} range {:?} breaks {}", curve_kind(&c.curve), c.range, c.breaks.len())
            }
            Edge::Intersection(i) => format!("intersection range {:?} breaks {}", i.range, i.breaks.len()),
        }
    }
}

fn curve_kind(c: &mt::Curve) -> &'static str {
    match c {
        mt::Curve::Line(_) => "line",
        mt::Curve::BSplineCurve(_) => "bspline",
        mt::Curve::NurbsCurve(_) => "nurbs",
        mt::Curve::IntersectionCurve(_) => "intersection",
    }
}

fn surface_kind(s: &mt::Surface) -> &'static str {
    match s {
        mt::Surface::Plane(_) => "plane",
        mt::Surface::BSplineSurface(_) => "bspline",
        mt::Surface::NurbsSurface(_) => "nurbs",
        mt::Surface::RevolutedCurve(_) => "revolved",
    }
}

fn leader(leader: &mt::Leader) -> Option<([f64; 2], Vec<f64>, gm::Leader)> {
    match leader {
        mt::Leader::Polyline(line) => {
            if line.0.len() > MAX_EDGE_USES {
                return None;
            }
            if gm::tracing() {
                let pts: Vec<gm::P3> = line.0.iter().copied().map(p3).collect();
                let seg: Vec<gm::P3> = pts.windows(2).map(|w| [w[1][0] - w[0][0], w[1][1] - w[0][1], w[1][2] - w[0][2]]).collect();
                let lens: Vec<f64> = seg.iter().map(|d| (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()).collect();
                let mut sorted = lens.clone();
                sorted.sort_by(f64::total_cmp);
                let n = sorted.len();
                let gap = (0..3).map(|k| (pts[n][k] - pts[0][k]).abs()).fold(0.0, f64::max);
                eprintln!(
                    "[tm] polyline {} pts: chord min {:.3e} p10 {:.3e} med {:.3e} p90 {:.3e} max {:.3e}, end gap {gap:.3e}",
                    pts.len(),
                    sorted[0],
                    sorted[n / 10],
                    sorted[n / 2],
                    sorted[9 * n / 10],
                    sorted[n - 1]
                );
                for i in 0..=n {
                    if !(27..=35).contains(&i) {
                        continue;
                    }
                    let turn = if i > 0 && i < n && lens[i - 1] > 0.0 && lens[i] > 0.0 {
                        let (a, b) = (&seg[i - 1], &seg[i]);
                        ((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (lens[i - 1] * lens[i])).clamp(-1.0, 1.0).acos()
                    } else {
                        0.0
                    };
                    eprintln!("[tm]   vertex {i}: chord {:.6e} turn {turn:.4}", if i < n { lens[i] } else { 0.0 });
                }
            }
            gm::polyline_leader(line.0.iter().copied().map(p3).collect())
        }
        mt::Leader::BSpline(curve) => {
            let curve = curve.clone();
            let (a, b) = curve.range_tuple();
            let breaks = distinct(curve.knot_vec().iter().copied());
            let at: gm::Leader = Box::new(move |t: f64| {
                let along = v3(curve.der(t));
                Some([p3(curve.subs(t)), along, along, v3(curve.der2(t))])
            });
            Some(([a, b], breaks, at))
        }
    }
}

fn edge(curve: mt::Curve, id: mt::EdgeID) -> Option<Edge> {
    if let mt::Curve::IntersectionCurve(c) = &curve {
        let (range, breaks, at) = leader(c.leader())?;
        let surfaces = [Surface(c.surface0().clone()), Surface(c.surface1().clone())];
        return Some(Edge::Intersection(Box::new(Intersection { surfaces, range, breaks, leader: at })));
    }
    let (a, b) = curve.range_tuple();
    let breaks = curve_knots(&curve);
    Some(Edge::Parametric(Parametric { curve, range: [a, b], breaks, id }))
}

/// A leader along an exact parametric curve: its point and derivative, with the plane normal
/// its unit tangent and that normal's change along the curve.
fn parametric_leader(curve: mt::Curve) -> gm::Leader {
    Box::new(move |t: f64| {
        let p = p3(curve.subs(t));
        let d = v3(curve.der(t));
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if !(l > 0.0) {
            return None;
        }
        let m = [d[0] / l, d[1] / l, d[2] / l];
        let dd = v3(curve.der2(t));
        let md = m[0] * dd[0] + m[1] * dd[1] + m[2] * dd[2];
        Some([p, d, m, [(dd[0] - m[0] * md) / l, (dd[1] - m[1] * md) / l, (dd[2] - m[2] * md) / l]])
    })
}

/// Temporary: the solved curve's speed, smoothness and leader agreement along one edge.
fn probe_edge(curve: &dyn gm::TrimCurve, edge: &Intersection) {
    let [a, b] = curve.range();
    let len = |d: gm::P3| (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let sub = |p: gm::P3, q: gm::P3| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let dot = |p: gm::P3, q: gm::P3| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    const N: usize = 600;
    let mut prev: Option<(f64, gm::P3)> = None;
    let (mut turn, mut turn_at) = (0.0f64, 0.0f64);
    let (mut off, mut off_at) = (0.0f64, 0.0f64);
    let (mut low, mut low_at) = (f64::INFINITY, 0.0f64);
    let (mut high, mut high_at) = (0.0f64, 0.0f64);
    let (mut slow, mut slow_at) = (f64::INFINITY, 0.0f64);
    let mut failed = 0;
    for j in 0..=N {
        let t = a + (b - a) * j as f64 / N as f64;
        let Some((p, d)) = gm::TrimCurve::jet(curve, t) else {
            failed += 1;
            continue;
        };
        if let Some([start, step, _, _]) = (edge.leader)(t) {
            let gap = len(sub(p, start));
            if gap > off {
                (off, off_at) = (gap, t);
            }
            let leader = len(step);
            let speed = len(d);
            if leader > 0.0 {
                let ratio = speed / leader;
                if ratio < low {
                    (low, low_at) = (ratio, t);
                }
                if ratio > high {
                    (high, high_at) = (ratio, t);
                }
            }
            if speed < slow {
                (slow, slow_at) = (speed, t);
            }
        }
        if let Some((previous, before)) = prev {
            let (u, v) = (len(before), len(d));
            if u > 0.0 && v > 0.0 && t > previous {
                let angle = (dot(before, d) / (u * v)).clamp(-1.0, 1.0).acos();
                if angle / (t - previous) > turn {
                    (turn, turn_at) = (angle / (t - previous), t);
                }
            }
        }
        prev = Some((t, d));
    }
    eprintln!(
        "[tm] probe {:?}: failed {failed}; leader gap {off:.3e} at {off_at:.4}; speed/leader {low:.6} at {low_at:.4} .. {high:.6} at {high_at:.4}; slowest {slow:.3e} at {slow_at:.4}; sharpest turn {turn:.4} rad per t at {turn_at:.4}",
        edge.range
    );
}

/// Whether `edge`'s two surfaces meet along its stored curve everywhere: the intersection is
/// solved at the ends and through the middle, and each solution must stay near the stored
/// curve (so a pair of surfaces that merely touch elsewhere, or coincide, is refused).
fn resolvable(edge: &Intersection, size: f64) -> bool {
    let Ok(curve) = gm::SurfaceIntersection::new([&edge.surfaces[0], &edge.surfaces[1]], edge.range, edge.breaks.clone(), edge.leader.as_ref(), size)
    else {
        return false;
    };
    let [a, b] = edge.range;
    for k in 0..=8 {
        let t = a + (b - a) * f64::from(k) / 8.0;
        let (Some([start, ..]), Some((p, _))) = ((edge.leader)(t), curve.jet(t)) else {
            return false;
        };
        let off = (0..3).map(|d| (p[d] - start[d]).abs()).fold(0.0, f64::max);
        if !(off <= 1e-3 * size) {
            return false;
        }
    }
    true
}

struct Face {
    surface: Surface,
    loops: Vec<Vec<Edge>>,
    sign: f64,
}

fn solve(body: &Body, stop: &dyn Fn() -> bool) -> Result<QuadratureMass, &'static str> {
    const UNSUPPORTED: &str = "この B-rep の面または稜線を読み取れません";
    const TOO_LARGE: &str = "面または稜線が多すぎます";
    if body.is_mesh() {
        return Err(UNSUPPORTED);
    }
    let size = body.size();
    let mut faces = Vec::new();
    let mut uses = 0usize;
    let mut sum = [0.0; 3];
    let mut vertices = 0usize;
    // The faces on either side of each edge, and the surface of every face, by index: a curved
    // edge is later solved against those two surfaces.
    let mut sides: HashMap<mt::EdgeID, Vec<usize>> = HashMap::new();
    let mut face_surfaces: Vec<mt::Surface> = Vec::new();
    let mut face_ids: Vec<mt::FaceID> = Vec::new();
    for face in body.solid.face_iter() {
        if stop() {
            return Err(gm::CANCELLED);
        }
        if faces.len() == MAX_FACES {
            return Err(TOO_LARGE);
        }
        let here = faces.len();
        face_surfaces.push(face.surface());
        face_ids.push(face.id());
        let mut loops = Vec::new();
        for wire in face.absolute_boundaries() {
            let mut edges = Vec::new();
            for e in wire.edge_iter() {
                uses += 1;
                if uses > MAX_EDGE_USES {
                    return Err(TOO_LARGE);
                }
                let id = e.id();
                let users = sides.entry(id).or_default();
                if !users.contains(&here) {
                    users.push(here);
                }
                let (front, back) = (p3(e.front().point()), p3(e.back().point()));
                for (s, x) in sum.iter_mut().zip(front) {
                    *s += x;
                }
                vertices += 1;
                let curve = e.oriented_curve();
                // An intersection curve's ends are solved later; the others must be trimmed
                // to exactly the edge they stand for.
                if !matches!(curve, mt::Curve::IntersectionCurve(_)) {
                    let (a, b) = curve.range_tuple();
                    let off = |t: f64, v: gm::P3| {
                        let p = p3(curve.subs(t));
                        (0..3).map(|k| (p[k] - v[k]).abs()).fold(0.0, f64::max)
                    };
                    if !(off(a, front) <= 1e-5 * size && off(b, back) <= 1e-5 * size) {
                        return Err(UNSUPPORTED);
                    }
                }
                edges.push(edge(curve, id).ok_or(UNSUPPORTED)?);
            }
            loops.push(edges);
        }
        let sign = if face.orientation() { 1.0 } else { -1.0 };
        let surface = Surface(face.surface());
        if gm::tracing() {
            eprintln!("[tm] face {} surface {} sign {sign}", faces.len(), surface_kind(&face.surface()));
            for (i, lp) in loops.iter().enumerate() {
                eprintln!("[tm]   loop {i}: {} edges", lp.len());
                for e in lp {
                    eprintln!("[tm]     {}", e.describe());
                }
            }
        }
        faces.push(Face { surface, loops, sign });
    }
    if faces.is_empty() {
        return Err(UNSUPPORTED);
    }
    // A curved edge between two faces is the intersection of their surfaces: solve it there
    // instead of trusting the stored curve, which a boolean may have fitted through points
    // that are only near both surfaces. Falls back to the stored curve wherever the two
    // surfaces do not meet along it (a seam of one surface, a split of a planar face).
    for face in &mut faces {
        for lp in &mut face.loops {
            for e in lp {
                let candidate = {
                    let Edge::Parametric(p) = &*e else { continue };
                    if !matches!(&p.curve, mt::Curve::BSplineCurve(_) | mt::Curve::NurbsCurve(_)) {
                        continue;
                    }
                    let Some(users) = sides.get(&p.id) else { continue };
                    let Some((&a, &b)) = users.first().zip(users.get(1)) else { continue };
                    if users.len() != 2 || face_ids[a] == face_ids[b] {
                        continue;
                    }
                    Intersection {
                        surfaces: [Surface(face_surfaces[a].clone()), Surface(face_surfaces[b].clone())],
                        range: p.range,
                        breaks: p.breaks.clone(),
                        leader: parametric_leader(p.curve.clone()),
                    }
                };
                if resolvable(&candidate, size) {
                    *e = Edge::Intersection(Box::new(candidate));
                }
            }
        }
    }
    let count = vertices.max(1) as f64;
    let reference = [sum[0] / count, sum[1] / count, sum[2] / count];
    if gm::tracing() {
        eprintln!("[tm] size {size:e} reference {reference:?} faces {}", faces.len());
    }

    // Borrow the stored curves and surfaces as the integrator's trait objects.
    let mut traced = Vec::new();
    for e in faces.iter().flat_map(|f| f.loops.iter().flatten()) {
        if let Edge::Intersection(i) = e {
            let [a, b] = &i.surfaces;
            traced.push(gm::SurfaceIntersection::new([a, b], i.range, i.breaks.clone(), i.leader.as_ref(), size)?);
        }
    }
    let mut next = traced.iter();
    if gm::tracing() {
        let mut k = 0;
        for e in faces.iter().flat_map(|f| f.loops.iter().flatten()) {
            let Edge::Intersection(i) = e else { continue };
            if let Some(curve) = traced.get(k) {
                probe_edge(curve, i);
            }
            k += 1;
        }
    }
    let mut input = Vec::with_capacity(faces.len());
    for face in &faces {
        let mut loops = Vec::with_capacity(face.loops.len());
        for lp in &face.loops {
            let mut curves: Vec<&dyn gm::TrimCurve> = Vec::with_capacity(lp.len());
            for e in lp {
                curves.push(match e {
                    Edge::Parametric(c) => c,
                    Edge::Intersection(_) => next.next().ok_or(UNSUPPORTED)?,
                });
            }
            loops.push(curves);
        }
        input.push(gm::Face { surface: &face.surface, loops, sign: face.sign });
    }
    let options = gm::Options { max_evaluations: EVALUATIONS, ..Default::default() };
    let mass = gm::integrate(&input, reference, size, options, stop)?;
    let centroid = |m: gm::P3, total: f64| Vec3::new(reference[0] + m[0] / total, reference[1] + m[1] / total, reference[2] + m[2] / total);
    let volume_centroid = (mass.volume.abs() > 1e-12).then(|| centroid(mass.volume_moment, mass.volume));
    Ok(QuadratureMass {
        area: mass.area,
        area_centroid: centroid(mass.area_moment, mass.area),
        volume: mass.volume,
        volume_centroid,
        estimated_error: mass.error,
        deviation: mass.deviation,
    })
}

impl Body {
    /// Mass properties by quadrature on the trimmed faces. The error is a Japanese reason why
    /// the body could not be integrated to the requested accuracy; nothing approximate is
    /// ever returned in its place.
    pub fn quadrature_mass(&self, stop: &dyn Fn() -> bool) -> Result<QuadratureMass, &'static str> {
        let mut result = Err("求積中にカーネルで問題が起きました");
        let ran = guard("trimmed face quadrature", || {
            result = solve(self, stop);
            Ok::<(), KernelError>(())
        });
        if ran.is_err() {
            return Err("求積中にカーネルで問題が起きました");
        }
        result
    }
}
