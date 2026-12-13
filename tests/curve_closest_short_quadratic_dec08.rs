//! Asymmetric competing minima hidden in a short quadratic knot span.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve, Point3, norm, sub};
use std::{hint::black_box, time::Instant};

fn fixture() -> (CurveGeometry, Point3) {
    let a = 129. / 256.;
    let b = a + 2_f64.powi(-20);
    let curve = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![
                [0., 0., 0.],
                [0., 1., 0.],
                [0., 2., 0.],
                [4., -4., 0.],
                [0., 3., 0.],
                [0., 1., 0.],
                [0., 0., 0.],
            ],
            vec![1.; 7],
            vec![0., 0., 0., a, a, b, b, 1., 1., 1.],
        )
        .unwrap(),
    );
    // Independent quadratic Bernstein formula at an off-grid parameter.
    // The two lobes approach the query, but only one contains it.
    let s = 0.37_f64;
    let query = [
        8. * s * (1. - s),
        2. * (1. - s).powi(2) - 8. * s * (1. - s) + 3. * s * s,
        0.,
    ];
    (curve, query)
}

// Freeze the preceding PR's quadratic four-interval search as a comparator.
// Both searches use the public point API and the same golden refinement.
fn four_interval_search(curve: &CurveGeometry, query: Point3) -> f64 {
    let mut ts = curve.breaks();
    let mut extra = Vec::new();
    for span in ts.windows(2) {
        let [lo, hi] = [span[0], span[1]];
        if hi - lo < 4. / 128. {
            for i in 1..4 {
                let t = lo + (hi - lo) * (f64::from(i) / 4.);
                if lo < t && t < hi {
                    extra.push(t);
                }
            }
        }
    }
    ts.extend(extra);
    ts.extend((0..=128).map(|i| i as f64 / 128.));
    ts.sort_by(f64::total_cmp);
    ts.dedup();
    let dist = |t| norm(sub(curve.point(t).unwrap(), query));
    let ds: Vec<_> = ts.iter().map(|&t| dist(t)).collect();
    let mut best = (ts[0], ds[0]);
    for (i, &d) in ds.iter().enumerate() {
        if d < best.1 {
            best = (ts[i], d);
        }
        let left = i.saturating_sub(1);
        let right = (i + 1).min(ts.len() - 1);
        if d > ds[left] || d > ds[right] || d == ds[left] && d == ds[right] {
            continue;
        }
        let (mut a, mut b) = (ts[left], ts[right]);
        let mut probe = |t| {
            let d = dist(t);
            if d < best.1 {
                best = (t, d);
            }
            d
        };
        const GOLDEN: f64 = 0.618_033_988_749_894_9;
        let mut x = b - (b - a) * GOLDEN;
        let mut y = a + (b - a) * GOLDEN;
        if a < x && x < y && y < b {
            let (mut dx, mut dy) = (probe(x), probe(y));
            for _ in 0..34 {
                if dx < dy {
                    b = y;
                    y = x;
                    dy = dx;
                    x = b - (b - a) * GOLDEN;
                    if !(a < x && x < y) {
                        break;
                    }
                    dx = probe(x);
                } else {
                    a = x;
                    x = y;
                    dx = dy;
                    y = a + (b - a) * GOLDEN;
                    if !(x < y && y < b) {
                        break;
                    }
                    dy = probe(y);
                }
            }
        }
        probe(a + (b - a) * 0.5);
    }
    best.0
}

#[test]
fn short_quadratic_with_competing_minima_resolves_off_grid_global_candidate() {
    let (curve, query) = fixture();
    for curve in [curve.clone(), curve.reversed()] {
        let previous = four_interval_search(&curve, query);
        let current = curve.closest_parameter(query, &|| false).unwrap();
        let previous_error = norm(sub(curve.point(previous).unwrap(), query));
        let current_error = norm(sub(curve.point(current).unwrap(), query));
        assert!(previous_error > 0.05, "{previous_error}");
        assert!(current_error < 1e-7, "{current_error}");
    }
}

#[test]
#[ignore = "informational timing; not a CI threshold"]
fn compare_quadratic_seed_grid_time() {
    let (curve, query) = fixture();
    let mut before = Vec::new();
    let mut after = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        for _ in 0..100 {
            black_box(four_interval_search(&curve, black_box(query)));
        }
        before.push(start.elapsed());
        let start = Instant::now();
        for _ in 0..100 {
            black_box(
                curve
                    .closest_parameter(black_box(query), &|| false)
                    .unwrap(),
            );
        }
        after.push(start.elapsed());
    }
    before.sort_unstable();
    after.sort_unstable();
    println!(
        "100 queries: prior {:?}, candidate {:?}",
        before[3], after[3]
    );
}
