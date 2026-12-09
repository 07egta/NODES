//! Synthetic accuracy fixtures. No external scans or proprietary reference data.
use super::*;

fn options() -> RecognitionOptions {
    RecognitionOptions {
        tolerance: 0.08,
        sample_size: 1024,
        hypotheses: 640,
        min_fraction: 0.08,
        ..RecognitionOptions::default()
    }
}
fn noise(i: usize) -> f64 {
    (i as f64 * 1.713).sin() * 0.008
}
fn plane() -> Vec<Point> {
    (0..17)
        .flat_map(|i| (0..17).map(move |j| [i as f64 * 0.3, j as f64 * 0.3, noise(i * 17 + j)]))
        .collect()
}
fn cylinder() -> Vec<Point> {
    let axis = unit([1., 2., 3.]).unwrap();
    let (u, v) = frame(axis);
    let mut out = Vec::new();
    for i in 0..32 {
        let a = -1.9 + 3.8 * i as f64 / 31.;
        for j in 0..15 {
            if (i + j * 3) % 11 == 0 {
                continue;
            }
            let r = 3. + noise(i * 15 + j);
            out.push(add(
                [30., -40., 15.],
                add(
                    mul(axis, j as f64 * 0.4),
                    mul(add(mul(u, a.cos()), mul(v, a.sin())), r),
                ),
            ));
        }
    }
    out
}
fn sphere(center: Point) -> Vec<Point> {
    let mut out = Vec::new();
    for i in 0..26 {
        let a = -2.4 + 4.8 * i as f64 / 25.;
        for j in 0..18 {
            if (i * 3 + j) % 9 == 0 {
                continue;
            }
            let b = -0.95 + 1.9 * j as f64 / 17.;
            let r = 4. + noise(i * 18 + j);
            out.push(add(
                center,
                mul([a.cos() * b.cos(), a.sin() * b.cos(), b.sin()], r),
            ));
        }
    }
    out
}
fn append_outliers(points: &mut Vec<Point>) {
    for i in 0..30 {
        points.push([
            100. + i as f64,
            -100. + (i * 7 % 19) as f64,
            90. + (i * 3 % 11) as f64,
        ]);
    }
}
fn check_candidate(face: &FaceCandidate, points: &[Point], genuine: usize) {
    let true_positive = face.inliers.iter().filter(|&&i| i < genuine).count();
    assert!(
        true_positive as f64 / genuine as f64 > 0.90,
        "{}",
        face.summary()
    );
    assert!(true_positive as f64 / face.inliers.len() as f64 > 0.98);
    assert_eq!(face.inliers.len(), face.residuals.len());
    assert!(face.deviation.rms < 0.025, "{}", face.summary());
    assert!(face.deviation.max <= face.tolerance + 1e-10);
    assert!((0. ..=1.).contains(&face.confidence));
    for (&i, &r) in face.inliers.iter().zip(&face.residuals) {
        assert!((face.primitive().residual(points[i]) - r).abs() < 1e-7);
    }
    assert!(face.summary().contains("heuristic confidence"));
}
fn check_exact_support(face: &FaceCandidate) {
    let surface = face.observed_surface(&|| false).unwrap();
    for i in 0..=8 {
        for j in 0..=8 {
            let p = surface
                .geometry()
                .evaluate(i as f64 / 8., j as f64 / 8.)
                .unwrap()
                .point;
            assert!(face.primitive().residual(p) < 1e-7);
        }
    }
}
#[test]
fn noisy_plane_with_outliers() {
    let mut points = plane();
    let n = points.len();
    append_outliers(&mut points);
    let result = classify_patch(&points, options(), &|| false).unwrap();
    let best = &result[0];
    assert!(matches!(best.primitive(), Primitive::Plane { .. }));
    check_candidate(best, &points, n);
    check_exact_support(best);
    assert!(best.completed_curved_solid(&|| false).is_err());
}
#[test]
fn rotated_partial_cylinder_with_missing_samples() {
    let mut points = cylinder();
    let n = points.len();
    append_outliers(&mut points);
    let result = classify_patch(&points, options(), &|| false).unwrap();
    let best = &result[0];
    let Primitive::Cylinder { axis, radius, .. } = best.primitive() else {
        panic!("expected cylinder: {:?}", best.primitive());
    };
    assert!(dot(axis, unit([1., 2., 3.]).unwrap()).abs() > 0.995);
    assert!((radius - 3.).abs() < 0.12);
    check_candidate(best, &points, n);
    check_exact_support(best);
    assert!(best.completed_curved_solid(&|| false).unwrap().is_closed());
}
#[test]
fn translated_partial_sphere_with_holes() {
    let center = [-30., 20., 5.];
    let mut points = sphere(center);
    let n = points.len();
    append_outliers(&mut points);
    let result = classify_patch(&points, options(), &|| false).unwrap();
    let best = &result[0];
    let Primitive::Sphere { center: c, radius } = best.primitive() else {
        panic!("expected sphere: {:?}", best.primitive());
    };
    assert!(norm(sub(c, center)) < 0.12);
    assert!((radius - 4.).abs() < 0.12);
    check_candidate(best, &points, n);
    check_exact_support(best);
    assert!(best.completed_curved_solid(&|| false).unwrap().is_closed());
}
#[test]
fn mixed_cloud_labels_and_determinism() {
    let mut points = plane();
    let a = points.len();
    points.extend(cylinder());
    let b = points.len();
    points.extend(sphere([-30., 20., 5.]));
    let c = points.len();
    append_outliers(&mut points);
    let opts = RecognitionOptions {
        max_faces: 3,
        ..options()
    };
    let result = segment_primitives(&points, opts, &|| false).unwrap();
    assert_eq!(
        result,
        segment_primitives(&points, opts, &|| false).unwrap()
    );
    assert_eq!(result.faces.len(), 3);
    for (kind, range) in [(0, 0..a), (1, a..b), (2, b..c)] {
        let face = result
            .faces
            .iter()
            .position(|f| f.primitive().kind() == kind)
            .unwrap();
        let recall = range
            .clone()
            .filter(|&i| result.labels[i] == Some(face))
            .count();
        let precision = result.faces[face]
            .inliers
            .iter()
            .filter(|&&i| range.contains(&i))
            .count();
        assert!(recall as f64 / range.len() as f64 > 0.85);
        assert!(precision as f64 / result.faces[face].inliers.len() as f64 > 0.95);
    }
    assert!(result.unassigned.iter().filter(|&&i| i >= c).count() >= 29);
    for (i, label) in result.labels.iter().enumerate() {
        assert_eq!(label.is_none(), result.unassigned.binary_search(&i).is_ok());
    }
}
#[test]
fn large_world_coordinates_and_local_features() {
    let center = [1e8, -1e8, 1e8];
    let points = sphere(center);
    let best = &classify_patch(&points, options(), &|| false).unwrap()[0];
    let Primitive::Sphere { center: c, radius } = best.primitive() else {
        panic!("expected sphere");
    };
    assert!(norm(sub(c, center)) < 0.12);
    assert!((radius - 4.).abs() < 0.12);
    let features = local_features(&plane(), &[0, 144], 12, &|| false).unwrap();
    assert_eq!(features[1].index, 144);
    assert!(
        features
            .iter()
            .all(|f| f.normal.is_some_and(|n| n[2].abs() > 0.99))
    );
}
#[test]
fn invalid_degenerate_and_cancelled() {
    assert!(classify_patch(&[[f64::NAN, 0., 0.]], options(), &|| false).is_err());
    assert!(
        classify_patch(
            &plane(),
            RecognitionOptions {
                tolerance: 0.,
                ..options()
            },
            &|| false
        )
        .is_err()
    );
    assert!(segment_primitives(&plane(), options(), &|| true).is_err());
    let points: Vec<_> = (0..100).map(|i| [i as f64, 0., 0.]).collect();
    assert!(
        classify_patch(&points, options(), &|| false)
            .unwrap()
            .is_empty()
    );
    let f = local_features(&points, &[50], 8, &|| false).unwrap();
    assert!(f[0].normal.is_none());
    assert!(local_features(&points, &[100], 8, &|| false).is_err());
    assert!(Work(MAX_WORK - 1).charge(2).is_err());
}

#[test]
#[ignore = "opt-in recognition timing; not an asserted performance result"]
fn bench_scan_recognition_100k() {
    let mut points = Vec::new();
    for i in 0..500 {
        let a = -2.8 + 5.6 * i as f64 / 499.;
        for j in 0..200 {
            let r = 4. + noise(i * 200 + j);
            points.push([r * a.cos(), r * a.sin(), j as f64 * 0.025]);
        }
    }
    let start = std::time::Instant::now();
    let result = classify_patch(&points, RecognitionOptions::default(), &|| false).unwrap();
    assert!(matches!(result[0].primitive(), Primitive::Cylinder { .. }));
    println!(
        "points={} elapsed_ms={} sample_count={} {}",
        points.len(),
        start.elapsed().as_millis(),
        result[0].sample_count,
        result[0].summary()
    );
}
