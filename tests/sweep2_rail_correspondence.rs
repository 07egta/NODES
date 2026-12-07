//! Sweep2 bridge regressions with independent straight-rail geometry.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::kernel_bridge::{self as kb, BrepValue};
use nodes::model::Curve;
use solidcraft_geom::Vec3;

fn go() -> bool {
    false
}

fn poly(points: &[[f64; 3]], closed: bool) -> Curve {
    Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }
}

// Sample the native B-rep edge polylines rather than the display mesh or the
// sweep's own station calculations. All expected rail points are analytic.
fn rail_error(body: &BrepValue, start: Vec3, end: Vec3) -> f64 {
    let edges = body.body().edges(0.001).unwrap();
    (0..=40)
        .map(|i| {
            let p = start + (end - start) * (f64::from(i) / 40.0);
            edges
                .iter()
                .flat_map(|e| e.points.windows(2))
                .map(|w| {
                    let d = w[1] - w[0];
                    let t = if d.dot(d) > 0.0 {
                        ((p - w[0]).dot(d) / d.dot(d)).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    p.dist(w[0] + d * t)
                })
                .fold(f64::INFINITY, f64::min)
        })
        .fold(0.0, f64::max)
}

fn check_trapezoid(body: &BrepValue) {
    assert!(!body.native_is_closed());
    let a = rail_error(body, Vec3::ZERO, Vec3::new(0.0, 0.0, 40.0));
    let b = rail_error(
        body,
        Vec3::new(10.0, 0.0, 0.0),
        Vec3::new(20.0, 0.0, 40.0),
    );
    eprintln!("Sweep2 sampled native rail errors (mm): {a:.9e}, {b:.9e}");
    assert!(a < 0.005 && b < 0.005, "rail errors: {a}, {b}");
    let area = solidcraft_kernel::measure(body.body()).unwrap().area;
    assert!((area - 600.0).abs() < 0.6, "trapezoid area {area}");
}

#[test]
fn open_section_matches_both_rails_in_either_direction() {
    let section = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
    let left = [[0.0, 0.0, 0.0], [0.0, 0.0, 40.0]];
    let right = [[10.0, 0.0, 0.0], [20.0, 0.0, 40.0]];
    for (reverse_left, reverse_right, reverse_section) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (true, true, true),
        (false, false, true),
    ] {
        let (mut a, mut b, mut c) = (left, right, section);
        if reverse_left {
            a.reverse();
        }
        if reverse_right {
            b.reverse();
        }
        if reverse_section {
            c.reverse();
        }
        let body = kb::sweep2(&poly(&c, false), &poly(&a, false), &poly(&b, false), &go)
            .unwrap();
        check_trapezoid(&body);
    }
}

#[test]
fn open_section_with_unequal_nonuniform_rail_parameters() {
    let section = poly(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]], false);
    let left = poly(
        &[[0.0, 0.0, 0.0], [0.0, 0.0, 3.0], [0.0, 0.0, 40.0]],
        false,
    );
    // Collinear controls with nonuniform knot intervals and a domain not
    // equal to [0, 1]. Both rails describe the same analytic trapezoid.
    let n = NurbsCurve::new(
        1,
        vec![
            [10.0, 0.0, 0.0],
            [12.0, 0.0, 8.0],
            [19.0, 0.0, 36.0],
            [20.0, 0.0, 40.0],
        ],
        vec![1.0; 4],
        vec![2.0, 2.0, 2.1, 7.9, 8.0, 8.0],
    )
    .unwrap();
    let right = kb::curve_value(CurveGeometry::nurbs(n), &go).unwrap();
    check_trapezoid(&kb::sweep2(&section, &left, &right, &go).unwrap());
}

#[test]
fn open_section_rejects_unmatched_endpoint_or_end_station() {
    let section = poly(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]], false);
    let left = poly(&[[0.0, 0.0, 0.0], [0.0, 0.0, 40.0]], false);
    let detached = poly(&[[11.0, 0.0, 0.0], [20.0, 0.0, 40.0]], false);
    let overshooting = poly(&[[10.0, 0.0, 0.0], [20.0, 0.0, 50.0]], false);
    assert!(kb::sweep2(&section, &left, &detached, &go).is_err());
    assert!(kb::sweep2(&section, &left, &overshooting, &go).is_err());
}

#[test]
fn legacy_closed_profile_with_reversed_rails_stays_solid() {
    let section = poly(
        &[
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
        ],
        true,
    );
    let left = poly(&[[0.0, 0.0, 40.0], [0.0, 0.0, 0.0]], false);
    let right = poly(&[[10.0, 0.0, 40.0], [10.0, 0.0, 0.0]], false);
    let body = kb::sweep2(&section, &left, &right, &go).unwrap();
    assert!(body.is_closed());
    assert!((body.volume().unwrap() - 4000.0).abs() < 4.0);
    let a = rail_error(&body, Vec3::ZERO, Vec3::new(0.0, 0.0, 40.0));
    let b = rail_error(
        &body,
        Vec3::new(10.0, 0.0, 0.0),
        Vec3::new(10.0, 0.0, 40.0),
    );
    assert!(a < 0.005 && b < 0.005, "rail errors: {a}, {b}");
}
