//! Copy to tests/svg_w3c_independent.rs on the SVG implementation branch.
//! Hand-authored independent analytic expectations, not codec-derived goldens.
use nodes::curve_geometry::NurbsCurve;
use nodes::svg_io::{Command, CurvePath, Geometry, SvgDocument, encode_svg, parse_svg};
use std::f64::consts::PI;

const MEET: &str = include_str!("fixtures/svg_w3c_independent/meet-nested.svg");
const NONE: &str = include_str!("fixtures/svg_w3c_independent/nonuniform.svg");
const EPS: f64 = 1e-7; // mm; browser layout quantization has a separate tolerance.

fn point_eq(actual: [f64; 3], expected: [f64; 3]) {
    let error = (actual[0] - expected[0])
        .hypot(actual[1] - expected[1])
        .hypot(actual[2] - expected[2]);
    assert!(
        error <= EPS,
        "actual={actual:?} expected={expected:?} error_mm={error:e}"
    );
}

fn xy(p: [f64; 2]) -> [f64; 3] {
    [p[0], p[1], 0.]
}

fn by_id<'a>(paths: &'a [CurvePath], id: &str) -> &'a CurvePath {
    let mut matching = paths.iter().filter(|p| p.id.as_deref() == Some(id));
    let first = matching.next().expect("expected path ID");
    assert!(matching.next().is_none(), "duplicate path ID {id}");
    first
}

fn documents(input: &str) -> [SvgDocument; 2] {
    let a = parse_svg(input.as_bytes(), &|| false).unwrap();
    let svg = encode_svg(&a, &|| false).unwrap();
    let b = parse_svg(svg.as_bytes(), &|| false).unwrap();
    [a, b]
}

// Independent polynomial evaluation; no NURBS helper is used for the expected point.
fn de_casteljau(control: &[[f64; 3]], t: f64) -> [f64; 3] {
    let mut p = control.to_vec();
    for n in (1..p.len()).rev() {
        for i in 0..n {
            for k in 0..3 {
                p[i][k] = (1. - t) * p[i][k] + t * p[i + 1][k];
            }
        }
    }
    p[0]
}

fn polynomial(span: &NurbsCurve, controls: &[[f64; 3]]) {
    assert_eq!(span.degree(), controls.len() - 1);
    for i in 0..=32 {
        let t = i as f64 / 32.;
        point_eq(span.point(t).unwrap(), de_casteljau(controls, t));
    }
}

// Default xMidYMid meet: (x,y) -> (40+x,60-y) in CAD mm.
// Outer translate(5,17) scale(2,1), inner rotate(90) scale(-1,1):
// child (u,v) -> (45-2v,43+u).  No parser or matrix library in oracle.
fn nested(u: f64, v: f64) -> [f64; 3] {
    [45. - 2. * v, 43. + u, 0.]
}

#[test]
fn default_meet_nested_transform_bezier_and_closure() {
    for doc in documents(MEET) {
        point_eq(xy(doc.dimensions_mm()), [120., 80., 0.]);
        let paths = doc.curves_mm(&|| false).unwrap();
        assert_eq!(paths.len(), 6);
        let page = &by_id(&paths, "page").subpaths[0];
        assert!(!page.closed);
        assert_eq!(page.spans.len(), 1);
        polynomial(&page.spans[0], &[[30., 80., 0.], [90., 0., 0.]]);

        let subs = &by_id(&paths, "beziers").subpaths;
        assert_eq!(subs.len(), 2);
        assert!(subs[0].closed);
        assert!(!subs[1].closed); // coincident endpoint does not mean Z
        point_eq(xy(subs[0].start_mm), nested(2., 3.));
        point_eq(xy(subs[1].start_mm), nested(1., 2.));
        assert_eq!(subs[0].spans.len(), 5);
        assert_eq!(subs[1].spans.len(), 2);

        let controls = [
            vec![nested(2., 3.), nested(6., 11.), nested(10., 3.)],
            // T reflects the previous Q control; S reflects the previous C control.
            vec![nested(10., 3.), nested(14., -5.), nested(18., 3.)],
            vec![nested(18., 3.), nested(20., 7.), nested(24., -1.), nested(26., 3.)],
            vec![nested(26., 3.), nested(28., 7.), nested(32., 7.), nested(34., 3.)],
            vec![nested(34., 3.), nested(2., 3.)],
        ];
        for (span, control) in subs[0].spans.iter().zip(&controls) {
            polynomial(span, control);
        }
        polynomial(&subs[1].spans[0], &[nested(1., 2.), nested(4., 6.)]);
        polynomial(&subs[1].spans[1], &[nested(4., 6.), nested(1., 2.)]);
    }
}

#[test]
fn nonuniform_viewbox_and_explicit_alignment() {
    for (source, sx, offset) in [
        (NONE.to_owned(), 5., 0.),
        (NONE.replace("preserveAspectRatio=\"none\"", "preserveAspectRatio=\"xMaxYMin meet\""), 2.5, 50.),
    ] {
        for doc in documents(&source) {
            point_eq(xy(doc.dimensions_mm()), [100., 50., 0.]);
            let paths = doc.curves_mm(&|| false).unwrap();
            let d = &by_id(&paths, "diagonal").subpaths[0];
            let q = &by_id(&paths, "quadratic").subpaths[0];
            assert_eq!(d.spans.len(), 1);
            assert_eq!(q.spans.len(), 1);
            assert!(!d.closed && !q.closed);
            polynomial(&d.spans[0], &[[offset, 50., 0.], [offset + 20. * sx, 0., 0.]]);
            polynomial(&q.spans[0], &[[offset, 0., 0.], [offset + 10. * sx, 50., 0.], [offset + 20. * sx, 0., 0.]]);
        }
    }
}

#[test]
fn elliptical_arc_locus_direction_and_degeneracy() {
    for doc in documents(MEET) {
        let paths = doc.curves_mm(&|| false).unwrap();
        for (id, sweep, start, end) in [
            ("arc-short", PI / 2., nested(10., 16.), nested(6., 10.)),
            ("arc-long", -3. * PI / 2., nested(10., 16.), nested(6., 10.)),
            ("arc-correct", PI, nested(0., 0.), nested(8., 0.)),
        ] {
            let sub = &by_id(&paths, id).subpaths[0];
            assert!(!sub.closed && !sub.spans.is_empty());
            point_eq(xy(sub.start_mm), start);
            let mut last = start;
            let mut previous: Option<[f64; 2]> = None;
            let mut accumulated = 0.;
            for span in &sub.spans {
                assert_eq!(span.degree(), 2);
                assert!(span.weights().iter().any(|&w| w < 1.));
                point_eq(span.point(0.).unwrap(), last);
                for i in 0..=32 {
                    let p = span.point(i as f64 / 32.).unwrap();
                    let u = p[1] - 43.;
                    let v = (45. - p[0]) / 2.;
                    // Known center/radii, not endpoint-to-center algorithm:
                    // rotated ellipse: (10-4sin(theta),10+6cos(theta)).
                    // corrected ellipse: (4+4cos(theta),2sin(theta)).
                    let [c, s] = if id == "arc-correct" {
                        [(u - 4.) / 4., v / 2.]
                    } else {
                        [(v - 10.) / 6., (10. - u) / 4.]
                    };
                    let r = c.hypot(s);
                    assert!((r - 1.).abs() <= EPS, "{id}: ellipse radial residual={r}");
                    let (c, s) = (c / r, s / r);
                    let expected = if id == "arc-correct" {
                        nested(4. + 4. * c, 2. * s)
                    } else {
                        nested(10. - 4. * s, 10. + 6. * c)
                    };
                    point_eq(p, expected);
                    if let Some([pc, ps]) = previous {
                        let step = (pc * s - ps * c).atan2(pc * c + ps * s);
                        assert!(step * sweep.signum() >= -EPS, "{id}: reversed step");
                        accumulated += step;
                    }
                    previous = Some([c, s]);
                }
                last = span.point(1.).unwrap();
            }
            point_eq(last, end);
            assert!((accumulated - sweep).abs() <= EPS, "{id}: sweep={accumulated}");
        }

        let sub = &by_id(&paths, "arc-degenerate").subpaths[0];
        assert_eq!(sub.spans.len(), 1); // zero radius -> line; identical endpoints -> omit
        assert!(!sub.closed);
        polynomial(&sub.spans[0], &[nested(1., 1.), nested(4., 5.)]);
    }
}

#[test]
fn native_polynomial_export_axis_and_shape() {
    let control = [[8., 11., 0.], [12., 19., 0.], [20., 4., 0.], [23., 15., 0.]];
    let curve = NurbsCurve::bezier(control.to_vec()).unwrap();
    let doc = SvgDocument::from_polynomial_nurbs_mm(40., 30., &[curve], &|| false).unwrap();
    let Geometry::Group(children) = doc.root().geometry() else {
        panic!("missing group");
    };
    assert_eq!(children.len(), 1);
    let Geometry::Path(commands) = children[0].geometry() else {
        panic!("missing path");
    };
    assert_eq!(
        commands.as_slice(),
        &[Command::Move([8., 19.]), Command::Cubic([12., 11.], [20., 26.], [23., 15.])]
    );
    let output = encode_svg(&doc, &|| false).unwrap();
    let imported = parse_svg(output.as_bytes(), &|| false).unwrap();
    let paths = imported.curves_mm(&|| false).unwrap();
    assert_eq!(paths.len(), 1);
    let sub = &paths[0].subpaths[0];
    assert!(!sub.closed);
    assert_eq!(sub.spans.len(), 1);
    polynomial(&sub.spans[0], &control);
}

#[test]
fn documented_unsupported_viewports_are_not_silent_successes() {
    // Valid SVG rendering constructs outside the stated static CAD subset.
    let slice = NONE.replace("preserveAspectRatio=\"none\"", "preserveAspectRatio=\"xMidYMid slice\"");
    assert!(parse_svg(slice.as_bytes(), &|| false).is_err());
    let nested_viewport = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm"><svg x="2" y="3" width="10" height="10" viewBox="0 0 1 1"><path d="M0 0 L1 1"/></svg></svg>"#;
    assert!(parse_svg(nested_viewport.as_bytes(), &|| false).is_err());
}
