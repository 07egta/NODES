//! Perspective Make2D for trimmed planar B-reps, on top of the existing orthographic HLR.
//!
//! For a camera-space point (x, y, depth), map it to
//! (f*x/depth, f*y/depth, f*f/depth). Lines, planes, and homogeneous splines
//! remain lines, planes, and homogeneous splines. A ray through the eye becomes
//! a line parallel to Z, with larger Z nearer the eye. The existing HLR therefore
//! handles crossings, trimming, visibility, tangent edges and duplicate coverage
//! without a second occlusion engine. Its numerical/visibility limits still apply.
//! Curved faces and geometry crossing the near plane are not supported here.

use super::curve::C3;
use super::{Drawing, HlrError, Options, Placement, Source, View, hidden_lines, prepare_cancellable};
use crate::brep::{Brep, Curve, Edge, Face, Frame, Shell, Surface};
use crate::section::CurveAccuracy;
use crate::{Seg2, Vec2, Vec3};

const MAX_PLACEMENTS: usize = 4096;
const MAX_ITEMS: usize = crate::brep::MAX_ITEMS;

#[derive(Clone, Copy, Debug)]
pub struct PerspectiveView {
    eye: Vec3,
    basis: View,
    focal_mm: f64,
    near_mm: f64,
}

fn bounded(p: Vec3) -> bool {
    p.is_finite() && [p.x, p.y, p.z].iter().all(|v| v.abs() <= super::MAX_COORDINATE)
}

impl PerspectiveView {
    /// Direction points into the scene; up sets the image's vertical axis.
    /// The focal distance is in millimetres, not a field-of-view angle.
    pub fn new(eye: Vec3, direction: Vec3, up: Vec3, focal_mm: f64, near_mm: f64) -> Result<Self, HlrError> {
        if !bounded(eye)
            || !direction.is_finite()
            || !up.is_finite()
            || !(1e-6..=1e6).contains(&focal_mm)
            || !(1e-9..=super::MAX_COORDINATE).contains(&near_mm)
        {
            return Err(HlrError::Invalid("perspective camera"));
        }
        let basis = View::new(direction, up)?;
        if !basis.x.is_finite()
            || !basis.y.is_finite()
            || !basis.d.is_finite()
            || (basis.x.len() - 1.).abs() > 1e-9
            || (basis.y.len() - 1.).abs() > 1e-9
            || (basis.d.len() - 1.).abs() > 1e-9
            || basis.x.dot(basis.d).abs() > 1e-9
            || basis.y.dot(basis.d).abs() > 1e-9
        {
            return Err(HlrError::Invalid("perspective basis"));
        }
        Ok(Self { eye, basis, focal_mm, near_mm })
    }

    /// Project a point in front of the near plane to the image plane (mm).
    pub fn screen(&self, world: Vec3) -> Result<Vec2, HlrError> {
        let (p, _) = self.map(world)?;
        Ok(Vec2::new(p.x, p.y))
    }

    fn map(&self, world: Vec3) -> Result<(Vec3, f64), HlrError> {
        if !bounded(world) {
            return Err(HlrError::Invalid("perspective world point"));
        }
        let q = world - self.eye;
        let depth = q.dot(self.basis.d);
        if !depth.is_finite() || depth < self.near_mm {
            return Err(HlrError::Unsupported("perspective near-plane clipping"));
        }
        let f = self.focal_mm;
        let scale = f / depth;
        let p = Vec3::new(scale * q.dot(self.basis.x), scale * q.dot(self.basis.y), scale * f);
        if !bounded(p) || p.z <= 0. {
            return Err(HlrError::Invalid("perspective projected coordinate"));
        }
        Ok((p, depth))
    }
}

fn spend(budget: &mut usize, n: usize) -> Result<(), HlrError> {
    *budget = budget.checked_sub(n).ok_or(HlrError::Budget("perspective mapping"))?;
    Ok(())
}

fn poll(cancel: &dyn Fn() -> bool) -> Result<(), HlrError> {
    if cancel() { Err(HlrError::Cancelled) } else { Ok(()) }
}

fn map_point(view: &PerspectiveView, place: &Placement, p: [f64; 3]) -> Result<[f64; 3], HlrError> {
    Ok(view.map(place.apply(Vec3::from(p)))?.0.into())
}

/// Map positive homogeneous controls using the projective matrix, then apply one
/// common weight scale to the entire spline. All controls must be in front of
/// the near plane; positivity and the convex-hull property then certify this
/// for the curve too. Refuse an ill-conditioned weight range, not a clipped chord.
fn map_spline(
    view: &PerspectiveView,
    place: &Placement,
    knots: Vec<f64>,
    ctrl: &[[f64; 4]],
    budget: &mut usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Curve, HlrError> {
    spend(budget, knots.len())?;
    spend(budget, ctrl.len())?;
    let mut mapped = Vec::with_capacity(ctrl.len());
    let mut largest: f64 = 0.;
    for (i, h) in ctrl.iter().enumerate() {
        if i % 256 == 0 {
            poll(cancel)?;
        }
        let w = h[3];
        if !w.is_finite() || w <= 0. {
            return Err(HlrError::Invalid("perspective spline weight"));
        }
        let p = Vec3::new(h[0] / w, h[1] / w, h[2] / w);
        let (q, depth) = view.map(place.apply(p))?;
        let weight = depth * w;
        if !weight.is_finite() || weight <= 0. {
            return Err(HlrError::Invalid("perspective spline weight"));
        }
        largest = largest.max(weight);
        mapped.push((q, weight));
    }
    let mut homogeneous = Vec::with_capacity(ctrl.len());
    for (p, w) in mapped {
        let w = w / largest;
        if !(1e-12..=1.).contains(&w) {
            return Err(HlrError::Unsupported("perspective spline weight range"));
        }
        homogeneous.push([p.x * w, p.y * w, p.z * w, w]);
    }
    Ok(Curve::RationalSpline { knots, homogeneous })
}

/// Convert an analytic arc to connected rational quadratic spans before the
/// projective map. No polyline approximation or inferred ellipse is introduced.
fn arc_controls(frame: &Frame, radii: [f64; 2], angle: [f64; 2]) -> (Vec<f64>, Vec<[f64; 4]>) {
    let o = Vec3::from(frame.origin);
    let x = Vec3::from(frame.x_axis) * radii[0];
    let y = Vec3::from(frame.y_axis) * radii[1];
    // Evaluate the absolute start once: reducing a large angle by a rounded
    // TAU or adding a short increment to it can lose significant digits.
    let (sin, cos) = angle[0].sin_cos();
    let u = x * cos + y * sin;
    let v = y * cos - x * sin;
    let at = |a: f64| o + u * a.cos() + v * a.sin();
    let span = angle[1] - angle[0];
    let n = (span / std::f64::consts::FRAC_PI_2).ceil().clamp(1., 5.) as usize;
    let hpoint = |p: Vec3, w: f64| [p.x * w, p.y * w, p.z * w, w];
    let mut points = vec![hpoint(at(0.), 1.)];
    let mut knots = vec![0.; 3];
    for i in 0..n {
        let a = span * i as f64 / n as f64;
        let b = span * (i + 1) as f64 / n as f64;
        let m = (a + b) * 0.5;
        let w = ((b - a) * 0.5).cos();
        points.push(hpoint(o + (u * m.cos() + v * m.sin()) / w, w));
        points.push(hpoint(at(b), 1.));
        knots.extend([i as f64 + 1.; 2]);
    }
    knots.push(n as f64);
    (knots, points)
}

fn map_curve(view: &PerspectiveView, place: &Placement, curve: &Curve, budget: &mut usize, cancel: &dyn Fn() -> bool) -> Result<Curve, HlrError> {
    match curve {
        Curve::Line { start, end } => {
            spend(budget, 2)?;
            Ok(Curve::Line { start: map_point(view, place, *start)?, end: map_point(view, place, *end)? })
        }
        Curve::Polyline { points } => {
            spend(budget, points.len())?;
            let mut result = Vec::with_capacity(points.len());
            for (i, p) in points.iter().enumerate() {
                if i % 256 == 0 {
                    poll(cancel)?;
                }
                result.push(map_point(view, place, *p)?);
            }
            Ok(Curve::Polyline { points: result })
        }
        Curve::CircleArc { frame, radius, angle } => {
            let (knots, ctrl) = arc_controls(frame, [*radius; 2], *angle);
            map_spline(view, place, knots, &ctrl, budget, cancel)
        }
        Curve::EllipseArc { frame, radii, angle } => {
            let (knots, ctrl) = arc_controls(frame, *radii, *angle);
            map_spline(view, place, knots, &ctrl, budget, cancel)
        }
        Curve::Spline { knots, points } => {
            let ctrl: Vec<[f64; 4]> = points.iter().map(|p| [p[0], p[1], p[2], 1.]).collect();
            map_spline(view, place, knots.clone(), &ctrl, budget, cancel)
        }
        Curve::RationalSpline { knots, homogeneous } => map_spline(view, place, knots.clone(), homogeneous, budget, cancel),
        // Model-space fitting tolerances cannot be reused in image coordinates.
        Curve::Intersection { .. } | Curve::SurfaceIntersection { .. } => Err(HlrError::Unsupported("perspective intersection edge")),
    }
}

/// Image of a plane n·(p-eye)=c has equation
/// nx*X + ny*Y - (c/f)*Z = -nd*f in mapped coordinates.
/// Anchor its orthonormal chart near a real boundary vertex instead of projecting
/// arbitrary chart axes (which may extend behind the camera even for a valid face).
fn map_plane(view: &PerspectiveView, place: &Placement, surface: &Surface, anchor: Vec3) -> Result<Surface, HlrError> {
    let (o, u, v) = match surface {
        Surface::Plane { origin, u_axis, v_axis } => (Vec3::from(*origin), Vec3::from(*u_axis), Vec3::from(*v_axis)),
        Surface::PlaneThrough { origin, u_point, v_point } => {
            let o = Vec3::from(*origin);
            (o, Vec3::from(*u_point) - o, Vec3::from(*v_point) - o)
        }
        _ => return Err(HlrError::Unsupported("perspective nonplanar face")),
    };
    let n = u.cross(v).normalized().ok_or(HlrError::Invalid("perspective plane normal"))?;
    let [a, b, c] = place.rotation;
    let n = a * n.x + b * n.y + c * n.z;
    let c = n.dot(place.apply(o) - view.eye);
    let q = Vec3::new(n.dot(view.basis.x), n.dot(view.basis.y), -c / view.focal_mm);
    let len = q.len();
    if !len.is_finite() || len <= 0. {
        return Err(HlrError::Invalid("perspective plane"));
    }
    let n2 = q / len;
    let offset = -n.dot(view.basis.d) * view.focal_mm / len;
    let origin = anchor + n2 * (offset - anchor.dot(n2));
    if !bounded(origin) {
        return Err(HlrError::Invalid("perspective plane origin"));
    }
    let u = n2.any_perp().normalized().ok_or(HlrError::Invalid("perspective plane axes"))?;
    let v = n2.cross(u);
    Ok(Surface::Plane { origin: origin.into(), u_axis: u.into(), v_axis: v.into() })
}

fn map_body(body: &Brep, view: &PerspectiveView, place: &Placement, budget: &mut usize, cancel: &dyn Fn() -> bool) -> Result<Brep, HlrError> {
    body.validate().map_err(|_| HlrError::Invalid("perspective portable B-rep"))?;
    let mut shells = Vec::with_capacity(body.shells.len());
    for shell in &body.shells {
        poll(cancel)?;
        spend(budget, shell.vertices.len())?;
        spend(budget, shell.edges.len())?;
        spend(budget, shell.faces.len())?;
        let mut vertices = Vec::with_capacity(shell.vertices.len());
        for (i, p) in shell.vertices.iter().enumerate() {
            if i % 256 == 0 {
                poll(cancel)?;
            }
            vertices.push(map_point(view, place, *p)?);
        }
        let mut edges = Vec::with_capacity(shell.edges.len());
        for edge in &shell.edges {
            poll(cancel)?;
            edges.push(Edge { vertices: edge.vertices, curve: map_curve(view, place, &edge.curve, budget, cancel)? });
        }
        let mut faces = Vec::with_capacity(shell.faces.len());
        for face in &shell.faces {
            poll(cancel)?;
            for wire in &face.loops {
                spend(budget, wire.len())?;
            }
            let edge = face
                .loops
                .first()
                .and_then(|w| w.first())
                .and_then(|u| edges.get(u.edge as usize))
                .ok_or(HlrError::Invalid("perspective face boundary"))?;
            let p = vertices.get(edge.vertices[0] as usize).ok_or(HlrError::Invalid("perspective face vertex"))?;
            faces.push(Face { loops: face.loops.clone(), surface: map_plane(view, place, &face.surface, Vec3::from(*p))?, forward: face.forward });
        }
        shells.push(Shell { vertices, edges, faces });
    }
    Ok(Brep { version: body.version, shells })
}

/// Restrict a homogeneous quadratic Bézier using its symmetric bilinear blossom.
/// Its image is still a rational quadratic; normalising both end weights to one
/// reparameterises the same locus, rather than moving any point on the curve.
fn conic(ctrl: &[[f64; 4]], lo: f64, hi: f64) -> Option<Seg2> {
    let [a, b, c] = ctrl else { return None };
    let blossom =
        |s: f64, t: f64| -> [f64; 4] { std::array::from_fn(|i| (1. - s) * (1. - t) * a[i] + (s * (1. - t) + t * (1. - s)) * b[i] + s * t * c[i]) };
    let p = blossom(lo, lo);
    let q = blossom(lo, hi);
    let r = blossom(hi, hi);
    if [p[3], q[3], r[3]].iter().any(|w| !w.is_finite() || *w <= 0.) {
        return None;
    }
    let point = |h: [f64; 4]| Vec2::new(h[0] / h[3], h[1] / h[3]);
    let (a, apex, b) = (point(p), point(q), point(r));
    let w = q[3] / (p[3].sqrt() * r[3].sqrt());
    (a.is_finite() && apex.is_finite() && b.is_finite() && a != b && (1e-12..=1e12).contains(&w)).then_some(Seg2::Conic { a, apex, b, w })
}

fn exact_quadratics(c: &C3, range: [f64; 2]) -> Option<Vec<Seg2>> {
    let C3::Spline { degree: 2, knots, pieces, .. } = c else { return None };
    // Only use the existing Bezier extraction on continuous, clamped splines.
    // A fully repeated interior knot can be a discontinuity; do not certify it.
    if knots.len() < 6
        || knots[0] != knots[2]
        || knots[knots.len() - 3] != knots[knots.len() - 1]
        || knots[3..knots.len() - 3].windows(3).any(|w| w[0] == w[2])
    {
        return None;
    }
    let mut result = Vec::new();
    let mut cursor = range[0];
    let first = pieces.partition_point(|(domain, _)| domain[1] <= range[0]);
    for (domain, ctrl) in &pieces[first..] {
        if domain[0] >= range[1] {
            break;
        }
        let [a, b] = *domain;
        let (lo, hi) = (range[0].max(a), range[1].min(b));
        if hi <= lo {
            continue;
        }
        if lo != cursor || b <= a {
            return None;
        }
        result.push(conic(ctrl, (lo - a) / (b - a), (hi - a) / (b - a))?);
        cursor = hi;
    }
    (!result.is_empty() && cursor == range[1]).then_some(result)
}

/// Perspective counterpart of [hidden_lines]. Placements index the original
/// bodies just as in HLR; the output's placement and flattened edge indices
/// refer to them. The input B-reps are not mutated. Piece parameters are in the
/// mapped curve's chart, not original model parameters (arc spans are numbered
/// 0..n). Image-plane geometry uses mm; unlike orthographic drawings, the
/// resulting coordinates do not have one fixed model scale.
///
/// No near clipping, curved-face silhouettes or approximated intersection
/// records are claimed. Unsupported trim diagnostics and uncertain visibility
/// from the existing HLR are preserved. Exact geometry does not imply certified
/// visibility. The original orthographic API is unchanged.
pub fn perspective_hidden_lines(
    bodies: &[Brep],
    scene: &[Placement],
    view: &PerspectiveView,
    opts: &Options,
    cancel: &dyn Fn() -> bool,
) -> Result<Drawing, HlrError> {
    poll(cancel)?;
    if scene.len() > MAX_PLACEMENTS {
        return Err(HlrError::Budget("perspective placements"));
    }
    let mut budget = MAX_ITEMS;
    let mut mapped = Vec::with_capacity(scene.len());
    let mut defs = Vec::with_capacity(scene.len());
    let mut placements = Vec::with_capacity(scene.len());
    for (i, p) in scene.iter().enumerate() {
        poll(cancel)?;
        if !p.rigid() {
            return Err(HlrError::Invalid("perspective placement"));
        }
        let body = bodies.get(p.body).ok_or(HlrError::Invalid("perspective body index"))?;
        let body = map_body(body, view, p, &mut budget, cancel)?;
        defs.push(prepare_cancellable(&body, opts, cancel)?);
        mapped.push(body);
        placements.push(Placement { body: i, rotation: [Vec3::X, Vec3::Y, Vec3::Z], translation: Vec3::ZERO });
    }
    // X right, Y up, -Z into the scene. The frontmost point has greatest Z.
    let parallel = View::new(-Vec3::Z, Vec3::Y)?;
    let mut drawing = hidden_lines(&defs, &placements, &parallel, opts, cancel)?;

    // Preserve exact projected quadratic geometry even when it is not a circle:
    // a tilted circular rim becomes a general conic. Visibility/covers are the
    // existing HLR's decisions and are not changed by this representation step.
    // Reuse the extracted spans for all pieces of each edge.
    let edge_records: Vec<Vec<&Edge>> = mapped.iter().map(|b| b.shells.iter().flat_map(|s| &s.edges).collect()).collect();
    for line in &mut drawing.lines {
        poll(cancel)?;
        let Source::Edge { edge, .. } = line.source else { continue };
        if !line.pieces.iter().any(|p| matches!(p.accuracy, CurveAccuracy::Sampled { .. })) {
            continue;
        }
        let Some(record) = edge_records.get(line.placement).and_then(|edges| edges.get(edge)) else {
            return Err(HlrError::Invalid("perspective source edge"));
        };
        if !matches!(&record.curve, Curve::RationalSpline { knots, homogeneous } if knots.len() == homogeneous.len() + 3) {
            continue;
        }
        let (curve, _) = C3::new(&record.curve)?;
        for piece in &mut line.pieces {
            poll(cancel)?;
            if matches!(piece.accuracy, CurveAccuracy::Sampled { .. })
                && let Some(geometry) = exact_quadratics(&curve, piece.t)
            {
                piece.geometry = geometry;
                piece.accuracy = CurveAccuracy::Analytic;
            }
        }
    }
    Ok(drawing)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> Placement {
        Placement { body: 0, rotation: [Vec3::X, Vec3::Y, Vec3::Z], translation: Vec3::ZERO }
    }

    #[test]
    fn central_projection_agrees_with_the_pinhole_equation_and_depth_order() {
        let camera = PerspectiveView::new(Vec3::new(1., -2., 3.), Vec3::Y, Vec3::Z, 12., 0.5).unwrap();
        let p = Vec3::new(3., 4., 6.);
        let q = camera.screen(p).unwrap();
        assert!((q - Vec2::new(4., 6.)).len() < 1e-12);
        let far = camera.eye + (p - camera.eye) * 2.;
        assert!((camera.screen(far).unwrap() - q).len() < 1e-12);
        assert!(camera.map(p).unwrap().0.z > camera.map(far).unwrap().0.z);
        assert!(camera.screen(camera.eye).is_err());
        assert!(camera.screen(camera.eye - Vec3::Y).is_err());
    }

    #[test]
    fn tilted_elliptic_arc_stays_rational_quadratic_after_perspective_and_trimming() {
        let view = PerspectiveView::new(Vec3::ZERO, Vec3::Y, Vec3::Z, 10., 1.).unwrap();
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let frame = Frame { origin: [0., 10., 0.], x_axis: [1., 0., 0.], y_axis: [0., s, s] };
        let original = Curve::EllipseArc { frame, radii: [2., 3.], angle: [0., std::f64::consts::FRAC_PI_2] };
        let mut budget = MAX_ITEMS;
        let mapped = map_curve(&view, &identity(), &original, &mut budget, &|| false).unwrap();
        let (curve, _) = C3::new(&mapped).unwrap();
        // The rational quadratic's middle parameter corresponds to the
        // ellipse at 45 degrees before the camera projection.
        let expected = view.screen(Vec3::new(2. * s, 11.5, 1.5)).unwrap();
        let p = curve.at(0.5);
        assert!((Vec2::new(p.x, p.y) - expected).len() < 1e-10);

        // Restrict in the rational chart, then check both endpoints against
        // independent evaluation of the transformed source.
        let g = exact_quadratics(&curve, [0.2, 0.8]).unwrap();
        let [Seg2::Conic { a, apex, b, w }] = g.as_slice() else { panic!("one exact conic expected") };
        let xy = |t| {
            let p = curve.at(t);
            Vec2::new(p.x, p.y)
        };
        assert!((*a - xy(0.2)).len() < 1e-10);
        assert!((*b - xy(0.8)).len() < 1e-10);
        assert!(apex.is_finite() && *w > 0.);
        // End-weight normalization changes parameterization. The locus is
        // checked at its midpoint with the corresponding rational parameter.
        let Curve::RationalSpline { homogeneous, .. } = mapped else { unreachable!() };
        let weight_at = |t: f64| (1. - t).powi(2) * homogeneous[0][3] + 2. * t * (1. - t) * homogeneous[1][3] + t.powi(2) * homogeneous[2][3];
        let k = (weight_at(0.2) / weight_at(0.8)).sqrt();
        let u = 1. / (1. + k);
        let v = 1. - u;
        let q = (*a * (v * v) + *apex * (2. * u * v * *w) + *b * (u * u)) / (v * v + 2. * u * v * *w + u * u);
        assert!((q - expected).len() < 1e-10);
    }

    #[test]
    fn projective_plane_chart_contains_its_projected_boundary() {
        let view = PerspectiveView::new(Vec3::new(2., -4., 1.), Vec3::Y, Vec3::Z, 7., 1.).unwrap();
        let o = Vec3::new(1., 10., 2.);
        let u = Vec3::new(2., 1., 0.);
        let v = Vec3::new(0., 1., 3.);
        let plane = Surface::Plane { origin: o.into(), u_axis: u.into(), v_axis: v.into() };
        let place = Placement { body: 0, rotation: [Vec3::Z, Vec3::Y, -Vec3::X], translation: Vec3::new(3., 1., 4.) };
        let p = view.map(place.apply(o)).unwrap().0;
        let result = map_plane(&view, &place, &plane, p).unwrap();
        let Surface::Plane { origin, u_axis, v_axis } = result else { panic!("plane expected") };
        let n = Vec3::from(u_axis).cross(Vec3::from(v_axis));
        for (s, t) in [(0., 0.), (1., 0.), (0., 1.), (0.4, 0.6), (1., 1.)] {
            let q = view.map(place.apply(o + u * s + v * t)).unwrap().0;
            assert!(n.dot(q - Vec3::from(origin)).abs() < 1e-10);
        }
    }
}
