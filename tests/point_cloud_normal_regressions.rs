//! Analytic local normal fixtures; no graph, codec, or registration dependencies.
use nodes::point_cloud::{KdTree, Point, estimate_normals, fit_plane};
use std::time::Instant;

fn unit(p: Point) -> Point {
    let norm = p.iter().map(|x| x * x).sum::<f64>().sqrt();
    p.map(|x| x / norm)
}

fn angle(a: Point, b: Point) -> f64 {
    let dot: f64 = a.into_iter().zip(b).map(|(x, y)| x * y).sum();
    let cross = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    cross
        .iter()
        .map(|x| x * x)
        .sum::<f64>()
        .sqrt()
        .atan2(dot.abs())
        .to_degrees()
}

fn grid(curved: bool, nonuniform: bool, outliers: bool) -> (Vec<Point>, Vec<Point>) {
    let mut points = Vec::new();
    let mut truth = Vec::new();
    for i in 0..25 {
        for j in 0..25 {
            let warp = |v: f64| {
                if nonuniform {
                    v * v.abs()
                } else {
                    v
                }
            };
            let x = warp(i as f64 / 12. - 1.);
            let y = warp(j as f64 / 12. - 1.);
            if curved {
                points.push([x, y, 0.3 * (x * x + y * y)]);
                truth.push(unit([-0.6 * x, -0.6 * y, 1.]));
            } else {
                points.push([x, y, 0.3 * x - 0.2 * y]);
                truth.push(unit([-0.3, 0.2, 1.]));
            }
        }
    }
    if outliers {
        for i in (1..24).step_by(3) {
            for j in (1..24).step_by(3) {
                let mut p = points[i * 25 + j];
                p[2] += 0.095;
                points.push(p);
            }
        }
    }
    (points, truth)
}

fn sphere(n: usize) -> Vec<Point> {
    let golden = std::f64::consts::PI * (3. - 5_f64.sqrt());
    (0..n)
        .map(|i| {
            let z = 1. - 2. * (i as f64 + 0.5) / n as f64;
            let phi = i as f64 * golden;
            let r = (1. - z * z).sqrt();
            [r * phi.cos(), r * phi.sin(), z]
        })
        .collect()
}

// Historical unweighted fit on exactly the same nearest neighbors.
// Independent analytic normals below are the accuracy oracle, not this baseline.
fn baseline(points: &[Point], k: usize) -> Vec<Point> {
    let tree = KdTree::new(points, &|| false).unwrap();
    points
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let mut local = vec![p];
            local.extend(
                tree.nearest_k(p, k, Some(i), &|| false)
                    .unwrap()
                    .into_iter()
                    .map(|(j, _)| points[j]),
            );
            fit_plane(&local, &|| false).unwrap().normal
        })
        .collect()
}

fn errors(normals: &[Point], truth: &[Point]) -> (f64, f64) {
    assert!(normals.len() >= truth.len());
    for n in normals {
        assert!(n.iter().all(|v| v.is_finite()));
        assert!((n.iter().map(|x| x * x).sum::<f64>() - 1.).abs() < 1e-12);
    }
    let angles: Vec<_> = normals
        .iter()
        .zip(truth)
        .map(|(&n, &t)| angle(n, t))
        .collect();
    (
        angles.iter().sum::<f64>() / angles.len() as f64,
        angles.into_iter().fold(0., f64::max),
    )
}

fn compare(label: &str, points: &[Point], truth: &[Point]) -> ((f64, f64), (f64, f64)) {
    let start = Instant::now();
    let old = baseline(points, 24);
    let old_ms = start.elapsed().as_secs_f64() * 1000.;
    let start = Instant::now();
    let new = estimate_normals(points, 24, &|| false).unwrap();
    let new_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!(new.len(), points.len());
    let old_error = errors(&old, truth);
    let new_error = errors(&new, truth);
    println!(
        "{label}: points={} evaluated={} k=24 baseline_mean_deg={:.8} baseline_max_deg={:.8} robust_mean_deg={:.8} robust_max_deg={:.8} baseline_ms={old_ms:.3} robust_ms={new_ms:.3}",
        points.len(),
        truth.len(),
        old_error.0,
        old_error.1,
        new_error.0,
        new_error.1,
    );
    (old_error, new_error)
}

#[test]
fn analytic_plane_and_density() {
    for nonuniform in [false, true] {
        let (points, truth) = grid(false, nonuniform, false);
        let (_, new) = compare("plane", &points, &truth);
        assert!(new.1 < 1e-8);
    }
    let (points, truth) = grid(true, true, false);
    let (old, new) = compare("nonuniform paraboloid", &points, &truth);
    // Boundary bias remains; this fixture bounds it rather than promising
    // improvement of every sample or of the mean.
    assert!(new.0 < 1.5 && new.1 < 8.);
    assert!(new.1 < old.1);
}

#[test]
fn analytic_sphere_and_plane_contamination() {
    let points = sphere(1000);
    let (old, new) = compare("sphere", &points, &points);
    assert!(new.0 < old.0 && new.1 < old.1 && new.1 < 2.);
    let (points, truth) = grid(false, false, true);
    let (old, new) = compare("contaminated plane (inliers only)", &points, &truth);
    assert!(old.0 > 0.5 && new.1 < 0.1);
}

#[test]
fn scale_translation_small_support_and_degeneracy() {
    let (points, truth) = grid(false, false, false);
    let moved: Vec<_> = points
        .iter()
        .map(|p| p.map(|x| x * 1e-3 + 1e6))
        .collect();
    let normals = estimate_normals(&moved, 24, &|| false).unwrap();
    assert!(errors(&normals, &truth).1 < 0.001);
    let triangle = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
    let normals = estimate_normals(&triangle, 2, &|| false).unwrap();
    assert_eq!(normals, vec![[0., 0., 1.]; 3]);
    let line: Vec<_> = (0..32).map(|i| [i as f64, 0., 0.]).collect();
    assert!(estimate_normals(&line, 8, &|| false).is_err());
    assert!(estimate_normals(&[[0.; 3]; 32], 8, &|| false).is_err());
    assert!(estimate_normals(&points, 24, &|| true).is_err());
    assert!(estimate_normals(&points, 129, &|| false).is_err());
}
