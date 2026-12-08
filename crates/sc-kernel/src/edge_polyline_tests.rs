//! The vendored edge division evaluates each parameter once (the ends of a piece are carried
//! along, its midpoint is the probe and an end of both halves). Regressions against the division
//! as it was, which evaluated both ends of every piece again: the polylines must be the same, bit
//! for bit, including the fallbacks for samples that do not evaluate.
#![allow(clippy::unwrap_used, clippy::panic)]
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use solidcraft_geom::Vec3;
use truck_meshalgo::prelude::PolylineCurve;
use truck_meshalgo::tessellation::{Deflection, TrySubs, bounded_polyline};
use truck_modeling::{BoundedCurve, Curve, EuclideanSpace, MetricSpace, ParameterDivision1D, ParameterRange, ParametricCurve, Point3, Vector3};

use crate::*;

/// A curve that counts its evaluations.
#[derive(Clone)]
struct Counted {
    curve: Curve,
    calls: Arc<AtomicUsize>,
}

impl Counted {
    fn new(curve: &Curve) -> Self {
        Counted { curve: curve.clone(), calls: Arc::default() }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

impl ParametricCurve for Counted {
    type Point = Point3;
    type Vector = Vector3;
    fn subs(&self, t: f64) -> Point3 {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.curve.subs(t)
    }
    fn der(&self, t: f64) -> Vector3 {
        self.curve.der(t)
    }
    fn der2(&self, t: f64) -> Vector3 {
        self.curve.der2(t)
    }
    fn parameter_range(&self) -> ParameterRange {
        self.curve.parameter_range()
    }
    fn period(&self) -> Option<f64> {
        self.curve.period()
    }
}

impl BoundedCurve for Counted {}

/// The division samples through `TrySubs`: count those evaluations.
impl TrySubs for Counted {
    fn try_subs(&self, t: f64) -> Option<Point3> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        TrySubs::try_subs(&self.curve, t)
    }
    fn approx_subs(&self, t: f64) -> Point3 {
        self.calls.fetch_add(1, Ordering::Relaxed);
        TrySubs::approx_subs(&self.curve, t)
    }
}

impl ParameterDivision1D for Counted {
    type Point = Point3;
    fn parameter_division(&self, range: (f64, f64), tol: f64) -> (Vec<f64>, Vec<Point3>) {
        self.curve.parameter_division(range, tol)
    }
}

/// `bounded_polyline` before it carried the end points: 4 evaluations per piece (both ends, the
/// probe and the midpoint), with the same fallbacks for samples that do not evaluate.
fn reference(curve: &Counted, range: (f64, f64), d: Deflection) -> PolylineCurve<Point3> {
    const MAX_EDGE_POINTS: usize = 20_000;
    let (tol, turn2) = (d.chord, d.turn2());
    let end = |t: f64| curve.try_subs(t).unwrap_or_else(|| curve.approx_subs(t));
    let probe = |t: f64| curve.try_subs(t).unwrap_or(Point3::new(f64::NAN, f64::NAN, f64::NAN));
    let mut out = vec![end(range.0)];
    let mut stack: Vec<(f64, f64, usize)> = vec![(range.0, range.1, 0)];
    while let Some((a, b, depth)) = stack.pop() {
        let (pa, pb) = (end(a), end(b));
        let t = a + (b - a) * 0.4729;
        let chord = pa + (pb - pa) * 0.4729;
        let d2 = probe(t).distance2(chord);
        let tm = 0.5 * (a + b);
        let dm = probe(tm).distance2(pa.midpoint(pb));
        let flat = !(d2 >= tol * tol || dm >= tol * tol);
        let flat = flat && !d.turns(turn2, d2.max(dm), pa.distance2(pb));
        if flat || depth >= 24 || out.len() + stack.len() >= MAX_EDGE_POINTS {
            out.push(pb);
        } else {
            stack.push((tm, b, depth + 1));
            stack.push((a, tm, depth + 1));
        }
    }
    PolylineCurve(out)
}

/// Divides `curve` both ways and checks the points, their order and the evaluations; returns
/// the polyline.
fn same_division(curve: &Curve, d: Deflection) -> Vec<Point3> {
    let range = curve.range_tuple();
    let (before, after) = (Counted::new(curve), Counted::new(curve));
    let old = reference(&before, range, d).0;
    let new = bounded_polyline(&after, range, d).0;
    let bits = |p: &Point3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
    assert_eq!(old.len(), new.len(), "{d:?}");
    for (i, (p, q)) in old.iter().zip(&new).enumerate() {
        assert_eq!(bits(p), bits(q), "point {i} of {}: {p:?} before, {q:?} now ({d:?})", new.len());
    }
    // Every piece is kept (one point) or halved: n points come from 2n - 3 pieces.
    let pieces = 2 * new.len() - 3;
    assert_eq!(before.calls(), 1 + 4 * pieces);
    assert_eq!(after.calls(), 2 + 2 * pieces);
    new
}

/// The chord tolerance alone (booleans), then with the display's facet angle.
fn deflections(tol: f64) -> [Deflection; 2] {
    [Deflection::chord(tol), Deflection { chord: tol, angle: DISPLAY_ANGLE, floor: tol * 0.05, display: true }]
}

#[test]
fn intersection_curves_of_a_drilled_cylinder_divide_as_before() {
    // The radial hole of a clamping hub: both cylinders are NURBS, so each point of the edges
    // is two grid searches.
    let hub = cylinder(Vec3::new(0.0, 0.0, -10.0), Vec3::Z, 8.0, 20.0).unwrap();
    let drill = cylinder(Vec3::new(-12.0, 0.0, 1.5), Vec3::X, 1.25, 24.0).unwrap();
    let drilled = boolean(&hub, &drill, BoolOp::Cut).unwrap().unwrap();
    let curves: Vec<Curve> = drilled.solid.edge_iter().map(|e| e.curve()).filter(|c| matches!(c, Curve::IntersectionCurve(_))).collect();
    assert!(curves.len() >= 2, "{} intersection curves", curves.len());
    // One curve with each deflection (each division takes about half a second here).
    for (curve, d) in curves.iter().zip(deflections(0.01)) {
        let points = same_division(curve, d);
        assert!(points.len() > 8, "{} points ({d:?})", points.len());
        // On the drill's wall.
        for p in &points {
            let r = (p.y * p.y + (p.z - 1.5) * (p.z - 1.5)).sqrt();
            assert!((r - 1.25).abs() < 1e-3, "{p:?} at {r} from the drill's axis");
        }
    }
}

#[test]
fn circle_divides_as_before() {
    let body = cylinder(Vec3::ZERO, Vec3::Z, 5.0, 10.0).unwrap();
    let circle = body.solid.edge_iter().map(|e| e.curve()).find(|c| !matches!(c, Curve::Line(_))).unwrap();
    for d in deflections(0.001) {
        let points = same_division(&circle, d);
        assert!(points.len() > 18, "{} points ({d:?})", points.len());
        for p in &points {
            assert!(((p.x * p.x + p.y * p.y).sqrt() - 5.0).abs() < 1e-9, "{p:?}");
        }
    }
}

// The legacy wrapper deliberately retains the default TrySubs hull method.
// It has no counters, so the paired benchmark does not charge only the old
// implementation for atomic instrumentation.
#[derive(Clone, Copy)]
struct SampledOnly<'a>(&'a Curve);

impl ParametricCurve for SampledOnly<'_> {
    type Point = Point3;
    type Vector = Vector3;

    fn subs(&self, t: f64) -> Point3 {
        self.0.subs(t)
    }
    fn der(&self, t: f64) -> Vector3 {
        self.0.der(t)
    }
    fn der2(&self, t: f64) -> Vector3 {
        self.0.der2(t)
    }
    fn parameter_range(&self) -> ParameterRange {
        self.0.parameter_range()
    }
    fn period(&self) -> Option<f64> {
        self.0.period()
    }
}

impl BoundedCurve for SampledOnly<'_> {}
impl TrySubs for SampledOnly<'_> {
    fn try_subs(&self, t: f64) -> Option<Point3> {
        TrySubs::try_subs(self.0, t)
    }
    fn approx_subs(&self, t: f64) -> Point3 {
        TrySubs::approx_subs(self.0, t)
    }
}
impl ParameterDivision1D for SampledOnly<'_> {
    type Point = Point3;
    fn parameter_division(&self, range: (f64, f64), tol: f64) -> (Vec<f64>, Vec<Point3>) {
        self.0.parameter_division(range, tol)
    }
}

fn bezier(points: &[Point3]) -> Curve {
    use truck_modeling::{BSplineCurve, KnotVec};
    let mut knots = vec![0.0; points.len()];
    knots.extend(vec![1.0; points.len()]);
    Curve::BSplineCurve(BSplineCurve::new(KnotVec::from(knots), points.to_vec()))
}

fn rational_bezier(points: &[(Point3, f64)]) -> Curve {
    use truck_modeling::{BSplineCurve, KnotVec, NurbsCurve, Vector4};
    let mut knots = vec![0.0; points.len()];
    knots.extend(vec![1.0; points.len()]);
    let controls = points.iter().map(|(p, w)| Vector4::new(p.x * w, p.y * w, p.z * w, *w)).collect();
    Curve::NurbsCurve(NurbsCurve::new(BSplineCurve::new(KnotVec::from(knots), controls)))
}

fn near_line(origin: f64, scale: f64) -> Curve {
    bezier(&[
        Point3::new(origin, 0.0, 0.0),
        Point3::new(origin + 0.01 * scale, 0.0001 * scale, 0.0),
        Point3::new(origin + 0.1 * scale, -0.0001 * scale, 0.0),
        Point3::new(origin + scale, 0.0, 0.0),
    ])
}

fn point_segment_error(p: Point3, a: Point3, b: Point3) -> f64 {
    use truck_modeling::InnerSpace;
    let v = b - a;
    let offset = p - a;
    let len2 = v.dot(v);
    if len2 == 0.0 {
        return p.distance(a);
    }
    let q = (offset.dot(v) / len2).clamp(0.0, 1.0);
    (offset - v * q).magnitude()
}

fn sampled_error(curve: &Curve, range: (f64, f64), points: &[Point3]) -> f64 {
    (0..=2048)
        .map(|i| {
            let p = curve.subs(range.0 + (range.1 - range.0) * f64::from(i) / 2048.0);
            points.windows(2).map(|w| point_segment_error(p, w[0], w[1])).fold(f64::INFINITY, f64::min)
        })
        .fold(0.0, f64::max)
}

fn check_hull_saves_segments(curve: &Curve, tol: f64) {
    let range = curve.range_tuple();
    let d = Deflection::chord(tol);
    let before = bounded_polyline(&SampledOnly(curve), range, d).0;
    let after = bounded_polyline(curve, range, d).0;
    assert!(before.len() > 2, "legacy points: {}", before.len());
    assert_eq!(after, vec![curve.subs(range.0), curve.subs(range.1)]);
    let before_error = sampled_error(curve, range, &before);
    let after_error = sampled_error(curve, range, &after);
    assert!(before_error <= tol, "{before_error} > {tol}");
    assert!(after_error <= tol, "{after_error} > {tol}");
    println!("segments {} -> {}, sampled error {:.9e} -> {:.9e}, tol {:.9e}", before.len() - 1, after.len() - 1, before_error, after_error, tol);
}

#[test]
fn chord_hull_nonuniform_polynomial_tiny_and_far_origin() {
    for (origin, scale) in [(0.0, 100.0), (0.0, 1e-9), (1e12, 100.0)] {
        check_hull_saves_segments(&near_line(origin, scale), scale * 0.001);
    }
}

#[test]
fn chord_hull_positive_rational_nonuniform_clock() {
    let curve = rational_bezier(&[(Point3::new(0.0, 0.0, 0.0), 1.0), (Point3::new(0.01, 0.0001, 0.0), 8.0), (Point3::new(10.0, 0.0, 0.0), 1.0)]);
    check_hull_saves_segments(&curve, 0.001);
}

fn check_hull_retains_sampled(curve: &Curve, range: (f64, f64), d: Deflection) -> Vec<Point3> {
    let old = bounded_polyline(&SampledOnly(curve), range, d).0;
    let new = bounded_polyline(curve, range, d).0;
    assert_eq!(new, old);
    new
}

#[test]
fn chord_hull_curved_closed_trimmed_and_angular_fallbacks() {
    let high = bezier(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 4.0, 0.0),
        Point3::new(2.0, -3.0, 0.0),
        Point3::new(3.0, 0.0, 0.0),
    ]);
    let closed = bezier(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(2.0, 3.0, 0.0),
        Point3::new(-2.0, 3.0, 0.0),
        Point3::new(0.0, 0.0, 0.0),
    ]);
    let tol = 0.001;
    for curve in [&high, &closed] {
        let points = check_hull_retains_sampled(curve, curve.range_tuple(), Deflection::chord(tol));
        assert!(points.len() > 2);
        assert!(sampled_error(curve, curve.range_tuple(), &points) <= tol);
    }
    let line = near_line(0.0, 100.0);
    check_hull_retains_sampled(&line, (0.1, 0.8), Deflection::chord(0.1));
    check_hull_retains_sampled(&line, line.range_tuple(), deflections(0.1)[1]);
    let backtracking = bezier(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(9.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(10.0, 0.0, 0.0),
    ]);
    check_hull_retains_sampled(&backtracking, backtracking.range_tuple(), Deflection::chord(tol));
    let far = near_line(1e12, 100.0);
    assert!(TrySubs::chord_hull_polyline(&far, far.range_tuple(), 1e-7).is_none());
}

#[test]
#[ignore = "manual paired timing; run in release with --nocapture"]
fn chord_hull_paired_timing() {
    use std::{hint::black_box, time::Instant};
    let curve = near_line(0.0, 100.0);
    let range = curve.range_tuple();
    let d = Deflection::chord(0.1);
    let legacy = SampledOnly(&curve);
    let repetitions = 1000;
    let old = || {
        let start = Instant::now();
        for _ in 0..repetitions {
            let _ = black_box(bounded_polyline(black_box(&legacy), range, d));
        }
        start.elapsed()
    };
    let new = || {
        let start = Instant::now();
        for _ in 0..repetitions {
            let _ = black_box(bounded_polyline(black_box(&curve), range, d));
        }
        start.elapsed()
    };
    for trial in 0..7 {
        let (before, after) = if trial % 2 == 0 {
            (old(), new())
        } else {
            let after = new();
            (old(), after)
        };
        println!("legacy {before:?}, hull {after:?} ({repetitions} iterations each)");
    }
}
