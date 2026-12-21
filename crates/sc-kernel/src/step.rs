use truck_modeling as mt;
use truck_stepio::out;

use crate::body::Body;
use crate::{KernelError, Result, guard};

/// Intersection-curve edges (from booleans) as cubic B-splines through the exact curve: STEP
/// readers get plain 3D geometry that lies on both faces, and the file does not repeat the two
/// surfaces for every such edge.
fn plain_curves(b: &Body) -> Result<mt::Solid> {
    let s = crate::ops::placed_topology(&b.solid, mt::Matrix4::from_scale(1.0))?;
    let size = b.size();
    let mut seen = std::collections::HashSet::new();
    for e in s.edge_iter() {
        if !seen.insert(e.id()) {
            continue;
        }
        if let mt::Curve::IntersectionCurve(ic) = e.curve()
            && let Some(c) = hermite_through(&ic, size * 1e-4)
        {
            e.set_curve(mt::Curve::BSplineCurve(c));
        }
    }
    Ok(s)
}

/// A C¹ cubic B-spline through exact points of `c` spaced so that chords deviate at most `tol`
/// (Catmull–Rom tangents over chord length; the cubic is far closer than the chords).
fn hermite_through<C>(c: &C, tol: f64) -> Option<mt::BSplineCurve<mt::Point3>>
where
    C: mt::ParametricCurve<Point = mt::Point3, Vector = mt::Vector3> + mt::BoundedCurve + mt::ParameterDivision1D<Point = mt::Point3>,
{
    use mt::{InnerSpace, MetricSpace};
    let range = c.range_tuple();
    let (_, pts) = c.parameter_division(range, tol);
    #[cfg(panic = "unwind")]
    let endpoints_only = pts.len() == 2;
    let pts: Vec<mt::Point3> = pts.into_iter().fold(Vec::new(), |mut v: Vec<mt::Point3>, p| {
        if v.last().is_none_or(|q| q.distance(p) > tol * 1e-3) {
            v.push(p);
        }
        v
    });
    let n = pts.len().checked_sub(1).filter(|n| *n >= 1 && *n < 1_000_000)?;
    // Truck's exact projection can panic after the sampler has returned
    // fallback points. On panic-abort targets preserve the previous fit.
    #[cfg(panic = "unwind")]
    if endpoints_only
        && n == 1
        && let Some(short) = short_intersection_tangent_cubic(c, range, pts[0], pts[1])
    {
        return Some(short);
    }
    let mut u = vec![0.0; n + 1];
    for i in 1..=n {
        u[i] = u[i - 1] + pts[i].distance(pts[i - 1]);
    }
    let tangent = |i: usize| {
        let (a, b) = (i.saturating_sub(1), (i + 1).min(n));
        (pts[b] - pts[a]) / (u[b] - u[a])
    };
    let mut ctrl = vec![pts[0]];
    let mut knots = vec![u[0]; 4];
    for i in 0..n {
        let h = u[i + 1] - u[i];
        ctrl.push(pts[i] + tangent(i) * (h / 3.0));
        ctrl.push(pts[i + 1] - tangent(i + 1) * (h / 3.0));
        ctrl.push(pts[i + 1]);
        knots.extend(std::iter::repeat_n(u[i + 1], if i + 1 == n { 4 } else { 3 }));
    }
    if ctrl.iter().any(|p| !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite())) || tangent(0).magnitude() == 0.0 {
        return None;
    }
    mt::BSplineCurve::try_new(mt::KnotVec::from(knots), ctrl).ok()
}

/// A two-sample fit with chord-derived endpoint tangents collapses to a line.
/// Try native endpoint tangents only on this path and keep the previous fit
/// unless independent interior evaluations verify an improvement.
#[cfg(panic = "unwind")]
fn short_intersection_tangent_cubic<C>(curve: &C, (t0, t1): (f64, f64), a: mt::Point3, d: mt::Point3) -> Option<mt::BSplineCurve<mt::Point3>>
where
    C: mt::ParametricCurve<Point = mt::Point3, Vector = mt::Vector3>,
{
    use mt::MetricSpace;
    const SAMPLE_BUDGET_MM: f64 = 1e-6;
    let dt = t1 - t0;
    if !dt.is_finite() || dt <= 0. {
        return None;
    }
    guard("STEP short intersection fit", || {
        let b = a + curve.der(t0) * (dt / 3.);
        if crate::watch::is_cancelled() {
            return Ok(None);
        }
        let c = d - curve.der(t1) * (dt / 3.);
        let points = [a, b, c, d];
        if points.iter().any(|p| !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite()) {
            return Ok(None);
        }
        let h = a.distance(d);
        if !h.is_finite() || h <= 0. {
            return Ok(None);
        }
        let lerp = |p: mt::Point3, q: mt::Point3, u: f64| p + (q - p) * u;
        let mut old_error = 0.0_f64;
        let mut new_error = 0.0_f64;
        for k in 1..8 {
            if crate::watch::is_cancelled() {
                return Ok(None);
            }
            let u = f64::from(k) / 8.0;
            let exact = curve.subs(t0 + dt * u);
            let p = lerp(a, b, u);
            let q = lerp(b, c, u);
            let r = lerp(c, d, u);
            let fitted = lerp(lerp(p, q, u), lerp(q, r, u), u);
            let old = exact.distance(lerp(a, d, u));
            let new = exact.distance(fitted);
            if !old.is_finite() || !new.is_finite() {
                return Ok(None);
            }
            old_error = old_error.max(old);
            new_error = new_error.max(new);
        }
        if old_error <= SAMPLE_BUDGET_MM || new_error > SAMPLE_BUDGET_MM || new_error >= old_error * 0.5 {
            return Ok(None);
        }
        let knot = mt::KnotVec::from(vec![0., 0., 0., 0., h, h, h, h]);
        Ok(mt::BSplineCurve::try_new(knot, points.to_vec()).ok())
    })
    .ok()
    .flatten()
}

/// A sheet exporter may only tag a connected, oriented manifold shell with
/// boundary as open. Deliberately refuse ambiguous multi-shell open bodies or
/// unsupported native intersection curves rather than mislabeling them solids.
pub(crate) fn is_step_open_sheet(b: &Body) -> bool {
    if b.is_mesh() {
        return false;
    }
    guard("STEP open topology", || {
        let boundaries = b.solid.boundaries();
        let [shell] = boundaries.as_slice() else { return Ok(false) };
        Ok(!shell.is_empty()
            && shell.is_connected()
            && shell.shell_condition() == mt::ShellCondition::Oriented
            && shell.singular_vertices().is_empty())
    })
    .unwrap_or(false)
}

/// truck's STEP text for the given bodies (geometry and topology; product data is ours).
pub(crate) fn truck_step(bodies: &[&Body], system: &str) -> Result<String> {
    if bodies.is_empty() {
        return Err(KernelError::Invalid("nothing to export".into()));
    }
    for b in bodies {
        b.require_brep("STEP export")?;
    }
    guard("step export", || {
        let cs: Vec<_> = bodies
            .iter()
            .map(|b| {
                if is_step_open_sheet(b) {
                    let has_intersection = |solid: &mt::Solid| solid.edge_iter().any(|edge| matches!(edge.curve(), mt::Curve::IntersectionCurve(_)));
                    if !has_intersection(&b.solid) {
                        return Ok((true, b.solid.compress()));
                    }
                    // The fitted boundary is in the same plane, and the topology and
                    // open-shell tag stay intact. Keep other open intersection cases refused.
                    let mut faces = b.solid.face_iter();
                    let one_planar_loop =
                        faces.next().is_some_and(|face| matches!(face.oriented_surface(), mt::Surface::Plane(_)) && face.boundaries().len() == 1)
                            && faces.next().is_none();
                    if !one_planar_loop {
                        return Err(KernelError::Invalid("STEP export: open sheet has unsupported intersection curves".into()));
                    }
                    let fitted = plain_curves(b)?;
                    if has_intersection(&fitted) {
                        return Err(KernelError::Invalid("STEP export: open sheet has unsupported intersection curves".into()));
                    }
                    Ok((true, fitted.compress()))
                } else if crate::boolean_checked::has_closed_native_shells(b) {
                    plain_curves(b).map(|solid| (false, solid.compress()))
                } else {
                    Err(KernelError::Invalid("STEP export: expected a closed solid or one oriented open sheet".into()))
                }
            })
            .collect::<Result<_>>()?;
        let mut models: out::StepModels<_, _, _> = out::StepModels::default();
        for (open, body) in &cs {
            if *open {
                let shell = body.boundaries.first().ok_or_else(|| KernelError::Invalid("STEP export: empty open shell".into()))?;
                models.push_shell(shell);
            } else {
                models.push_solid(body);
            }
        }
        let header = out::StepHeaderDescriptor { organization_system: system.to_owned(), ..Default::default() };
        written(&out::CompleteStepDisplay::new(models, header))
    })
}

/// The text of truck's STEP writer, or an error. The writer refuses some geometry by returning
/// `fmt::Error` after a line saying why; `to_string` would turn that into a panic (caught by
/// `guard` on the desktop, but the browser build aborts on any panic).
fn written(display: &impl std::fmt::Display) -> Result<String> {
    use std::fmt::Write;
    let mut text = String::new();
    match write!(text, "{display}") {
        Ok(()) => Ok(text),
        Err(_) => {
            let why = text.lines().last().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("unsupported geometry");
            Err(KernelError::Failed(format!("not supported yet: STEP export of this body ({why})")))
        }
    }
}

/// STEP (ISO 10303-21, AP242) text for the given bodies as one part (`Body1`…, with the
/// bodies' colours).
pub fn step_export(bodies: &[&Body], system: &str) -> Result<String> {
    let list: Vec<crate::ExportBody> =
        bodies.iter().enumerate().map(|(i, b)| crate::ExportBody { name: format!("Body{}", i + 1), body: b, color: b.color() }).collect();
    let header = crate::StepHeader { organization: system.to_string(), ..Default::default() };
    crate::step_out::step_export_bodies(&list, &header)
}

#[cfg(all(test, panic = "unwind"))]
mod short_intersection_tests {
    use super::*;
    use crate::step_in::p21::{self, Exchange, Param};
    use mt::{BoundedCurve, ParameterDivision1D, ParametricCurve};
    use solidcraft_geom::Vec3;

    #[derive(Clone)]
    struct TwoSamples {
        mode: FitControl,
        derivative_calls: std::cell::Cell<usize>,
    }

    #[derive(Clone, Copy)]
    enum FitControl {
        FailedProjection,
        NearStraight,
        BadTangents,
    }

    impl ParametricCurve for TwoSamples {
        type Point = mt::Point3;
        type Vector = mt::Vector3;

        fn subs(&self, t: f64) -> Self::Point {
            let s = if matches!(self.mode, FitControl::NearStraight) { 1e-6 } else { 0.01 };
            mt::Point3::new(t, s * t * (1.0 - t), 0.0)
        }

        fn der(&self, t: f64) -> Self::Vector {
            self.derivative_calls.set(self.derivative_calls.get() + 1);
            assert!(!matches!(self.mode, FitControl::FailedProjection), "exact projection failed");
            let s = if matches!(self.mode, FitControl::NearStraight) { 1e-6 } else { -0.01 };
            mt::Vector3::new(1.0, s * (1.0 - 2.0 * t), 0.0)
        }

        fn der2(&self, _: f64) -> Self::Vector {
            unreachable!("short fit only uses first derivatives")
        }

        fn parameter_range(&self) -> (std::ops::Bound<f64>, std::ops::Bound<f64>) {
            (std::ops::Bound::Included(0.0), std::ops::Bound::Included(1.0))
        }
    }

    impl BoundedCurve for TwoSamples {}
    impl ParameterDivision1D for TwoSamples {
        type Point = mt::Point3;

        fn parameter_division(&self, _: (f64, f64), _: f64) -> (Vec<f64>, Vec<Self::Point>) {
            (vec![0.0, 1.0], vec![self.subs(0.0), self.subs(1.0)])
        }
    }

    fn assert_original_chord(fit: &mt::BSplineCurve<mt::Point3>) {
        assert_eq!(
            fit.control_points().as_slice(),
            &[
                mt::Point3::new(0.0, 0.0, 0.0),
                mt::Point3::new(1.0 / 3.0, 0.0, 0.0),
                mt::Point3::new(1.0 - 1.0 / 3.0, 0.0, 0.0),
                mt::Point3::new(1.0, 0.0, 0.0),
            ],
        );
    }

    #[test]
    fn two_sample_controls_keep_the_original_chord() {
        for (mode, expected_calls) in [(FitControl::FailedProjection, 1), (FitControl::NearStraight, 2), (FitControl::BadTangents, 2)] {
            let curve = TwoSamples { mode, derivative_calls: 0.into() };
            assert_original_chord(&hermite_through(&curve, 0.1).unwrap());
            assert_eq!(curve.derivative_calls.get(), expected_calls);
        }
    }

    #[test]
    fn cancellation_avoids_both_optional_derivatives() {
        let curve = TwoSamples { mode: FitControl::FailedProjection, derivative_calls: 0.into() };
        let fallback = crate::watch::cancellable(std::sync::Arc::new(|| true), || hermite_through(&curve, 0.1)).unwrap();
        assert_original_chord(&fallback);
        assert_eq!(curve.derivative_calls.get(), 0);
    }

    fn xyz(ex: &Exchange, id: u64) -> Option<Vec3> {
        let e = ex.get(id)?;
        if e.name() != "CARTESIAN_POINT" {
            return None;
        }
        let [x, y, z] = e.params().get(1)?.as_list()? else { return None };
        Some(Vec3::new(x.as_f64()?, y.as_f64()?, z.as_f64()?))
    }
    fn vertex(ex: &Exchange, id: u64) -> Option<Vec3> {
        let e = ex.get(id)?;
        (e.name() == "VERTEX_POINT").then_some(())?;
        xyz(ex, e.params().get(1)?.as_ref_id()?)
    }

    #[test]
    fn real_short_intersection_export_preserves_cylindrical_radius() {
        let r = 5.;
        let tilt = 0.4_f64;
        let at = |a: f64| Vec3::new(r * a.cos(), r * a.sin(), 20. + r * a.sin() * tilt.tan());
        let pos = |p: mt::Point3| Vec3::new(p.x, p.y, p.z);
        let cyl = crate::cylinder(Vec3::ZERO, Vec3::Z, r, 40.).unwrap();
        let a = crate::box_solid(Vec3::new(-20., -20., 20.), Vec3::new(20., 20., 60.)).unwrap();
        let a = crate::ops::transform(&a, Vec3::ZERO, Vec3::new(0., 0., 20.), Vec3::X, tilt).unwrap();
        let cut = crate::boolean(&cyl, &a, crate::BoolOp::Cut).unwrap().unwrap();
        assert!(crate::boolean_checked::has_closed_native_shells(&cut));
        let mid = cut
            .solid
            .edge_iter()
            .find_map(|e| {
                let mt::Curve::IntersectionCurve(c) = e.curve() else { return None };
                let (a, b) = c.range_tuple();
                let p = pos(c.subs((a + b) * 0.5));
                (p.dist(pos(e.front().point())) > 0.5 && p.dist(pos(e.back().point())) > 0.5).then_some(p)
            })
            .expect("interior point of real native intersection");
        let angle = mid.y.atan2(mid.x);
        assert!(mid.dist(at(angle)) < 5e-6);
        let (lo, hi) = (at(angle - 0.01), at(angle + 0.01));
        let same = |a: Vec3, b: Vec3| (a.dist(lo) < 1e-5 && b.dist(hi) < 1e-5) || (a.dist(hi) < 1e-5 && b.dist(lo) < 1e-5);
        let split = crate::splitface::split_edges_at(&cut, &[lo, hi]).unwrap();
        assert!(crate::boolean_checked::has_closed_native_shells(&split));
        assert_eq!(split.edge_count(), cut.edge_count() + 2);
        assert_eq!(split.face_count(), cut.face_count());
        let mut seen = std::collections::HashSet::new();
        let target: Vec<_> =
            split.solid.edge_iter().filter(|e| seen.insert(e.id())).filter(|e| same(pos(e.front().point()), pos(e.back().point()))).collect();
        assert_eq!(target.len(), 1);
        let mt::Curve::IntersectionCurve(c) = target[0].curve() else { panic!("not a true short intersection") };
        let (t0, t1) = c.range_tuple();
        let p = pos(c.subs((t0 + t1) * 0.5));
        assert!((p.x.hypot(p.y) - r).abs() < 5e-6);
        assert_eq!(c.parameter_division((t0, t1), split.size() * 1e-4).1.len(), 2);
        let text = step_export(&[&split], "short intersection witness").unwrap();
        if let Some(path) = std::env::var_os("NODES_SHORT_INTERSECTION_STEP_RECEIPT") {
            use std::io::Write as _;
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).unwrap();
            file.write_all(text.as_bytes()).unwrap();
            file.sync_all().unwrap();
            drop(file);
            assert_eq!(std::fs::read(path).unwrap(), text.as_bytes());
        }
        let ex = p21::parse(&text).unwrap();
        let selected: Vec<_> = ex
            .entities
            .iter()
            .filter_map(|(id, e)| {
                if e.name() != "EDGE_CURVE" {
                    return None;
                }
                let a = vertex(&ex, e.params().get(1)?.as_ref_id()?)?;
                let b = vertex(&ex, e.params().get(2)?.as_ref_id()?)?;
                same(a, b).then(|| (*id, a, b, e.params()[3].as_ref_id().unwrap()))
            })
            .collect();
        assert_eq!(selected.len(), 1);
        let (edge, start, end, spline) = selected[0];
        let curve = ex.get(spline).unwrap();
        assert_eq!(curve.name(), "B_SPLINE_CURVE_WITH_KNOTS");
        assert_eq!(curve.params()[1].as_i64(), Some(3));
        let poles: Vec<_> = curve.params()[2].as_list().unwrap().iter().filter_map(Param::as_ref_id).filter_map(|id| xyz(&ex, id)).collect();
        let [a, b, c, d] = poles[..] else { panic!("not a four-pole cubic") };
        let mut radial = 0.0_f64;
        let mut plane = 0.0_f64;
        for i in 0..=32 {
            let t = f64::from(i) / 32.;
            let u = 1. - t;
            let p = a * (u * u * u) + b * (3. * u * u * t) + c * (3. * u * t * t) + d * (t * t * t);
            radial = radial.max((p.x.hypot(p.y) - r).abs());
            plane = plane.max((p.z - 20. - p.y * tilt.tan()).abs());
        }
        println!("STEP edge {edge} endpoints {start:?} {end:?}: radial {radial:.12} mm; tilted plane {plane:.12} mm");
        assert!(radial <= 1e-6 && plane <= 1e-6, "short STEP intersection has excessive sampled residual: {radial} / {plane}");
        let imported = crate::step_import(&text).unwrap();
        assert_eq!(imported.bodies.len(), 1);
        assert!(imported.bodies[0].closed && imported.warnings.is_empty());
    }
}

#[cfg(test)]
mod open_boolean_sheet_tests {
    use super::*;
    use crate::step_in::p21;
    use solidcraft_geom::Vec3;

    #[test]
    fn step_roundtrips_the_planar_face_left_after_removing_other_boolean_faces() {
        let cylinder = crate::cylinder(Vec3::ZERO, Vec3::Z, 5., 40.).unwrap();
        let cutter = crate::box_solid(Vec3::new(-20., -20., 20.), Vec3::new(20., 20., 60.)).unwrap();
        let cutter = crate::ops::transform(&cutter, Vec3::ZERO, Vec3::new(0., 0., 20.), Vec3::X, 0.4).unwrap();
        let closed = crate::boolean(&cylinder, &cutter, crate::BoolOp::Cut).unwrap().unwrap();
        assert!(crate::boolean_checked::has_closed_native_shells(&closed));
        let mut candidates = Vec::new();
        for (index, face) in closed.solid.face_iter().enumerate() {
            if closed.planar_face(index).is_some()
                && face.boundaries().iter().flat_map(|wire| wire.edge_iter()).any(|edge| matches!(edge.curve(), mt::Curve::IntersectionCurve(_)))
            {
                candidates.push(index);
            }
        }
        let [index] = candidates[..] else { panic!("unqualified setup: expected one planar cap with a native intersection boundary") };
        let keep = |body: &Body, index| {
            let delete: Vec<_> = (0..body.face_count()).filter(|i| *i != index).collect();
            let sheet = crate::remove_faces(body, &delete).unwrap();
            assert_eq!(sheet.face_count(), 1);
            assert!(is_step_open_sheet(&sheet));
            assert!(!crate::boolean_checked::has_closed_native_shells(&sheet));
            sheet
        };
        let sheet = keep(&closed, index);
        let has_intersection = |body: &Body| body.solid.edge_iter().any(|e| matches!(e.curve(), mt::Curve::IntersectionCurve(_)));
        assert!(has_intersection(&sheet));
        // A one-face curved sheet with the same kind of boundary is still unsupported.
        let curved_index = closed
            .solid
            .face_iter()
            .enumerate()
            .find_map(|(i, face)| {
                (closed.planar_face(i).is_none()
                    && face.boundaries().iter().flat_map(|wire| wire.edge_iter()).any(|e| matches!(e.curve(), mt::Curve::IntersectionCurve(_))))
                .then_some(i)
            })
            .expect("the opposing curved support is present");
        let curved = keep(&closed, curved_index);
        assert!(has_intersection(&curved));
        let refused = step_export(&[&curved], "unchanged curved open refusal").unwrap_err().to_string();
        assert!(refused.contains("open sheet has unsupported intersection curves"), "{refused}");
        let verify_sheet = |text: &str| {
            let exchange = p21::parse(text).unwrap();
            assert_eq!(exchange.entities.values().filter(|e| e.name() == "OPEN_SHELL").count(), 1);
            assert_eq!(exchange.entities.values().filter(|e| e.name() == "ADVANCED_FACE").count(), 1);
            assert!(!exchange.entities.values().any(|e| e.name() == "MANIFOLD_SOLID_BREP"));
            let imported = crate::step_import(text).unwrap();
            assert_eq!(imported.bodies.len(), 1);
            assert!(!imported.bodies[0].closed && imported.warnings.is_empty());
        };
        let cube = crate::box_solid(Vec3::ZERO, Vec3::new(2., 3., 4.)).unwrap();
        let control = keep(&cube, 0);
        assert!(!has_intersection(&control));
        verify_sheet(&step_export(&[&control], "ordinary open STEP control").unwrap());

        let text = step_export(&[&sheet], "open planar Boolean STEP witness")
            .unwrap_or_else(|err| panic!("connected planar Boolean face must export as an open sheet: {err}"));
        if let Some(path) = std::env::var_os("NODES_OPEN_INTERSECTION_SHEET_STEP_RECEIPT") {
            use std::io::Write as _;
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).unwrap();
            file.write_all(text.as_bytes()).unwrap();
            file.sync_all().unwrap();
            drop(file);
            assert_eq!(std::fs::read(path).unwrap(), text.as_bytes());
        }
        verify_sheet(&text);
        assert!(has_intersection(&sheet), "export must not mutate the original editable sheet");
    }
}
