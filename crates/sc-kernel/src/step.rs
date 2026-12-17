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
    let (_, pts) = c.parameter_division(c.range_tuple(), tol);
    let pts: Vec<mt::Point3> = pts.into_iter().fold(Vec::new(), |mut v: Vec<mt::Point3>, p| {
        if v.last().is_none_or(|q| q.distance(p) > tol * 1e-3) {
            v.push(p);
        }
        v
    });
    let n = pts.len().checked_sub(1).filter(|n| *n >= 1 && *n < 1_000_000)?;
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
                    if b.solid.edge_iter().any(|edge| matches!(edge.curve(), mt::Curve::IntersectionCurve(_))) {
                        return Err(KernelError::Invalid("STEP export: open sheet has unsupported intersection curves".into()));
                    }
                    Ok((true, b.solid.compress()))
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

#[cfg(test)]
#[test]
fn step_cubic_keeps_distinct_close_knots_when_grouping_would_be_invalid() {
    let left = 0.5;
    let right = 0.5000006;
    let points = (0..10)
        .map(|i| mt::Point3::new(f64::from(i), f64::from(i % 3), 0.))
        .collect::<Vec<_>>();
    let knots = mt::KnotVec::from(vec![
        0., 0., 0., 0., left, left, left, right, right, right, 1., 1., 1., 1.,
    ]);
    let curve = mt::BSplineCurve::try_new(knots, points).unwrap();
    assert_eq!(curve.knot_vec().to_single_multi().1, [4, 6, 4]);
    let step = format!("{}", out::StepDisplay::new(&curve, 1));
    assert!(step.contains("(4, 3, 3, 4), (0.0, 0.5, 0.5000006, 1.0)"), "{step}");
    assert!(!step.contains("(4, 6, 4)"));
}

#[cfg(test)]
#[test]
fn step_cubic_rejects_exact_invalid_multiplicity_and_preserves_distinct_small_knots() {
    use std::fmt::Write;
    let poles = |n| (0..n).map(|i| mt::Point3::new(f64::from(i), 0., 0.)).collect::<Vec<_>>();
    let impossible = mt::BSplineCurve::try_new(
        mt::KnotVec::from(vec![0., 0., 0., 0., 0.5, 0.5, 0.5, 0.5, 1., 1., 1., 1.]),
        poles(8),
    ).unwrap();
    let mut text = String::new();
    assert!(write!(&mut text, "{}", out::StepDisplay::new(&impossible, 1)).is_err());

    let left = 0.005_f64;
    let right = f64::from_bits(left.to_bits() + 1);
    let very_close = mt::BSplineCurve::try_new(
        mt::KnotVec::from(vec![0., 0., 0., 0., left, left, left, right, right, right, 1., 1., 1., 1.]),
        poles(10),
    ).unwrap();
    let step = format!("{}", out::StepDisplay::new(&very_close, 1));
    let marker = "(4, 3, 3, 4), (";
    let (_, tail) = step.split_once(marker).expect("preserved knot multiplicities");
    let (array, _) = tail.split_once(')').unwrap();
    let knots: Vec<_> = array.split(',').map(|x| x.trim().parse::<f64>().unwrap()).collect();
    assert_eq!(knots, [0., left, right, 1.]);
    // Tests distinct STEP text only. A reader may still reject sub-ULP geometry.
}

#[cfg(test)]
#[test]
fn step_cubic_allows_unclamped_and_near_boundary_distinct_knots() {
    let poles = |n| (0..n).map(|i| mt::Point3::new(f64::from(i), 0., 0.)).collect::<Vec<_>>();
    let unclamped = mt::BSplineCurve::try_new(
        mt::KnotVec::from(vec![0.,1.,2.,3.,4.,5.,6.,7.]), poles(4)
    ).unwrap();
    let a = format!("{}", out::StepDisplay::new(&unclamped, 1));
    assert!(a.contains("(1, 1, 1, 1, 1, 1, 1, 1), (0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0)"));
    let clamped = mt::BSplineCurve::try_new(
        mt::KnotVec::from(vec![0.,0.,0.,0.,6e-7,1.,1.,1.,1.]), poles(5)
    ).unwrap();
    assert_eq!(clamped.knot_vec().to_single_multi().1, [5,4]);
    let b = format!("{}", out::StepDisplay::new(&clamped, 1));
    assert!(b.contains("(4, 1, 4), (0.0, 5.9999999999999997E-7, 1.0)")
        || b.split_once("(4, 1, 4), (").and_then(|(_, t)| t.split_once(')'))
            .is_some_and(|(k, _)| k.split(',').map(|v| v.trim().parse::<f64>().unwrap()).collect::<Vec<_>>() == [0.,6e-7,1.]));
}
