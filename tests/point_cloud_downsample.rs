//! Independent analytical and provenance contracts for point-cloud reduction.
use nodes::point_cloud::downsample::{sample_count, voxel_representatives};
use nodes::point_cloud::{MAX_POINTS, Point, deviation_stats, directed_distances, voxel_centroids};
use std::collections::BTreeSet;
use std::time::Instant;

fn grid(side: usize) -> Vec<Point> {
    (0..side)
        .flat_map(|x| (0..side).map(move |y| [x as f64 / 128., y as f64 / 128., 0.]))
        .collect()
}

#[test]
fn voxel_boundaries_ties_and_attributes() {
    let points = [
        [-0.25, 0., 0.],
        [0.75, 0., 0.],
        [-0.75, 0., 0.],
        [0.25, 0., 0.],
    ];
    let attributes = [
        (11, [1., 0., 0.]),
        (22, [0., 1., 0.]),
        (33, [0., 0., 1.]),
        (44, [0., 0., -1.]),
    ];
    let samples = voxel_representatives(&points, 1., &|| false).unwrap();
    assert_eq!(samples.len(), 2);
    assert_eq!(samples[0].centroid, [-0.5, 0., 0.]);
    assert_eq!(samples[1].centroid, [0.5, 0., 0.]);
    assert!(samples.iter().all(|sample| sample.source_count == 2));
    assert_eq!(samples[0].source_index, 2);
    assert_eq!(samples[1].source_index, 3);
    assert_eq!(attributes[samples[0].source_index], (33, [0., 0., 1.]));
    assert_eq!(attributes[samples[1].source_index], (44, [0., 0., -1.]));
    assert_eq!(
        samples,
        voxel_representatives(&points, 1., &|| false).unwrap()
    );

    let boundary = [
        [-1., 0., 0.],
        [-0.000_1, 0., 0.],
        [0., 0., 0.],
        [1., 0., 0.],
    ];
    let samples = voxel_representatives(&boundary, 1., &|| false).unwrap();
    assert_eq!(samples.len(), 3);
    assert_eq!(samples[0].source_count, 2);
    assert_eq!(samples[1].source_index, 2);
    assert_eq!(samples[2].source_index, 3);
    let duplicate = [[0.25, 0., 0.]; 3];
    assert_eq!(
        voxel_representatives(&duplicate, 1., &|| false).unwrap()[0].source_index,
        0
    );
}

#[test]
fn translated_centroid_and_planar_grid() {
    let base = 999_999_999.;
    let points: Vec<_> = (0..10_000)
        .map(|i| [base + (2 * (i % 2) + 1) as f64 / 8192., 0., 0.])
        .collect();
    assert_eq!(
        voxel_centroids(&points, 1., &|| false).unwrap(),
        vec![[base + 2. / 8192., 0., 0.]]
    );

    let points = grid(64);
    let centroids = voxel_centroids(&points, 0.125, &|| false).unwrap();
    assert_eq!(centroids.len(), 16);
    assert_eq!(centroids[0], [7.5 / 128., 7.5 / 128., 0.]);
    assert_eq!(centroids[15], [55.5 / 128., 55.5 / 128., 0.]);
    let samples = voxel_representatives(&points, 0.125, &|| false).unwrap();
    assert_eq!(
        samples
            .iter()
            .map(|sample| sample.source_count)
            .sum::<usize>(),
        points.len()
    );
    assert_eq!(points[samples[0].source_index], [7. / 128., 7. / 128., 0.]);
}

#[test]
fn exact_count_and_input_order_contract() {
    let points: Vec<_> = (0..8).map(|i| [f64::from(i), 0., 0.]).collect();
    let expected = vec![1, 4, 6];
    assert_eq!(sample_count(&points, 3, &|| false).unwrap(), expected);
    assert_eq!(sample_count(&points, 3, &|| false).unwrap(), expected);
    let mut reverse = points.clone();
    reverse.reverse();
    let selected: Vec<_> = sample_count(&reverse, 3, &|| false)
        .unwrap()
        .into_iter()
        .map(|i| reverse[i])
        .collect();
    assert_eq!(
        selected,
        expected.iter().map(|&i| points[i]).collect::<Vec<_>>()
    );
    assert!(sample_count(&points, 0, &|| false).unwrap().is_empty());
    assert_eq!(
        sample_count(&points, 100, &|| false).unwrap(),
        (0..8).collect::<Vec<_>>()
    );
    let duplicates = [[1., 2., 3.]; 50];
    let indices = sample_count(&duplicates, 17, &|| false).unwrap();
    assert_eq!(indices.iter().copied().collect::<BTreeSet<_>>().len(), 17);
}

#[test]
fn invalid_and_cancelled_inputs() {
    for size in [0., -1., f64::NAN, f64::INFINITY, 1e-10] {
        assert!(voxel_centroids(&[[0.; 3]], size, &|| false).is_err());
        assert!(voxel_representatives(&[[0.; 3]], size, &|| false).is_err());
    }
    assert!(voxel_centroids(&[[1e9, 0., 0.]], 1e-9, &|| false).is_err());
    assert!(sample_count(&[[f64::NAN, 0., 0.]], 0, &|| false).is_err());
    assert!(voxel_representatives(&[[0., f64::INFINITY, 0.]], 1., &|| false).is_err());
    assert!(sample_count(&[], 10, &|| false).unwrap().is_empty());
    assert!(
        voxel_representatives(&[], 1., &|| false)
            .unwrap()
            .is_empty()
    );
    assert!(sample_count(&[], 0, &|| true).is_err());
    assert!(voxel_centroids(&[], 1., &|| true).is_err());
    assert!(voxel_representatives(&[[0.; 3]], 1., &|| true).is_err());
}

#[test]
fn spherical_representatives_remain_on_surface() {
    let mut points = Vec::new();
    for i in 0..32 {
        let z = -1. + (f64::from(i) + 0.5) / 16.;
        let radius = (1. - z * z).sqrt();
        for j in 0..64 {
            let angle = std::f64::consts::TAU * f64::from(j) / 64.;
            points.push([radius * angle.cos(), radius * angle.sin(), z]);
        }
    }
    let samples = voxel_representatives(&points, 0.25, &|| false).unwrap();
    let output: Vec<_> = samples
        .iter()
        .map(|sample| points[sample.source_index])
        .collect();
    let fixed = sample_count(&points, 257, &|| false).unwrap();
    assert_eq!(fixed.iter().copied().collect::<BTreeSet<_>>().len(), 257);
    for point in output.iter().chain(fixed.iter().map(|&i| &points[i])) {
        let radius = point.iter().map(|v| v * v).sum::<f64>().sqrt();
        assert!((radius - 1.).abs() < 1e-12);
    }
    let distances = directed_distances(&points, &output, &|| false).unwrap();
    assert!(deviation_stats(&distances).unwrap().max <= 3_f64.sqrt() * 0.25 + 1e-12);
}

fn measure(name: &str, points: &[Point], sample: impl Fn() -> Vec<Point>) {
    let mut elapsed = Vec::new();
    let mut output = Vec::new();
    for _ in 0..3 {
        let start = Instant::now();
        let next = sample();
        elapsed.push(start.elapsed().as_secs_f64() * 1000.);
        if !output.is_empty() {
            assert_eq!(output, next);
        }
        output = next;
    }
    elapsed.sort_by(f64::total_cmp);
    let distances = directed_distances(points, &output, &|| false).unwrap();
    let stats = deviation_stats(&distances).unwrap();
    let plane_max = output.iter().map(|p| p[2].abs()).fold(0., f64::max);
    println!(
        "mode={name} in={} out={} reduction_pct={:.6} rms={:.12} max={:.12} plane_max={:.12} median_ms={:.3}",
        points.len(),
        output.len(),
        100. * (1. - output.len() as f64 / points.len() as f64),
        stats.rms,
        stats.max,
        plane_max,
        elapsed[1]
    );
    let expected = match name {
        "centroid" => (3969, 0.050_719_914_881_878_5, 0.082_864_075_920_298_54),
        "representative" => (3969, 0.050_991_152_725_252_25, 0.088_388_347_648_318_45),
        "fixed" => (10_000, 0.037_531_315_863_025_06, 0.108_815_533_415_500_93),
        _ => unreachable!(),
    };
    assert_eq!(output.len(), expected.0);
    assert!((stats.rms - expected.1).abs() < 1e-9);
    assert!((stats.max - expected.2).abs() < 1e-12);
    assert_eq!(plane_max, 0.);
}

#[test]
#[ignore = "million-point release measurement; run explicitly with --nocapture"]
fn million_point_downsample_measurement() {
    let points = grid(1000);
    assert_eq!(points.len(), MAX_POINTS);
    measure("centroid", &points, || {
        voxel_centroids(&points, 0.125, &|| false).unwrap()
    });
    measure("representative", &points, || {
        voxel_representatives(&points, 0.125, &|| false)
            .unwrap()
            .into_iter()
            .map(|sample| points[sample.source_index])
            .collect()
    });
    measure("fixed", &points, || {
        sample_count(&points, 10_000, &|| false)
            .unwrap()
            .into_iter()
            .map(|i| points[i])
            .collect()
    });
}
