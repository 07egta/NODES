//! Independent analytic and generation fixtures; synthetic audio only.
use nodes::advanced_generation::{audio, fractal, geometry4d};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Value};
use nodes::persistence::{Project, decode_project};
use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, TAU};

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} (tolerance {tolerance})"
    );
}

fn norm4(p: [f64; 4]) -> f64 {
    p.iter().map(|v| v * v).sum::<f64>().sqrt()
}

#[test]
fn all_six_rotations_preserve_lengths_and_have_expected_orientation() {
    for (plane, [a, b]) in geometry4d::PLANES.into_iter().enumerate() {
        let mut angles = [0.; 6];
        angles[plane] = FRAC_PI_2;
        let mut p = [0.; 4];
        p[a] = 2.;
        let result = geometry4d::rotate4(p, angles).unwrap();
        close(result[a], 0., 1e-14);
        close(result[b], 2., 1e-14);
        close(norm4(result), 2., 1e-14);
    }
    let p = [3., -4., 5., 6.];
    let rotated = geometry4d::rotate4(p, [0.2, -0.8, 1.1, 0.3, -0.7, 0.5]).unwrap();
    close(norm4(rotated), norm4(p), 1e-12);
    assert!(geometry4d::rotate4(p, [f64::NAN; 6]).is_err());
}

#[test]
fn tesseract_and_simplex_have_analytic_edges() {
    let cube = geometry4d::tesseract(10.).unwrap();
    assert_eq!((cube.vertices.len(), cube.edges.len()), (16, 32));
    let simplex = geometry4d::simplex4(10.).unwrap();
    assert_eq!((simplex.vertices.len(), simplex.edges.len()), (5, 10));
    for wire in [&cube, &simplex] {
        let mut degree = vec![0; wire.vertices.len()];
        for &[a, b] in &wire.edges {
            degree[a] += 1;
            degree[b] += 1;
            let delta = std::array::from_fn(|i| wire.vertices[a][i] - wire.vertices[b][i]);
            close(norm4(delta), 10., 1e-12);
        }
        assert!(degree.iter().all(|&n| n == 4));
        for axis in 0..4 {
            close(wire.vertices.iter().map(|p| p[axis]).sum(), 0., 1e-12);
        }
    }
    let orthogonal = cube
        .project([0.; 6], geometry4d::Projection::Orthographic, &|| false)
        .unwrap();
    assert_eq!(orthogonal.collapsed_edges, 8);
    assert_eq!(orthogonal.curves(&|| false).unwrap().len(), 24);
    let perspective = geometry4d::Projection::Perspective { distance: 20. };
    let projected = cube.project([0.; 6], perspective, &|| false).unwrap();
    assert_eq!(projected.collapsed_edges, 0);
    assert_eq!(projected.curves(&|| false).unwrap().len(), 32);
    assert_eq!(
        projected,
        cube.project([0.; 6], perspective, &|| false).unwrap()
    );
    let point = geometry4d::project4([3., 6., 9., 5.], perspective).unwrap();
    assert_eq!(point, [4., 8., 12.]);
    for w in [20., 21., 20. - 1e-13] {
        assert!(geometry4d::project4([1., 2., 3., w], perspective).is_err());
    }
    assert!(cube.project([0.; 6], perspective, &|| true).is_err());
    let mut invalid = cube;
    invalid.edges.push([0, 16]);
    assert!(invalid.project([0.; 6], perspective, &|| false).is_err());
}

fn pcm16_wave(samples: &[i16], channels: u16) -> Vec<u8> {
    let rate = 8192u32;
    let block_align = channels * 2;
    let data_size = (2 * samples.len()) as u32;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    // Add an odd-length unknown JUNK chunk including its required pad byte.
    bytes.extend_from_slice(&(36 + 10 + data_size).to_le_bytes());
    bytes.extend_from_slice(b"WAVEJUNK");
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&[42, 0]);
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * u32::from(block_align)).to_le_bytes());
    bytes.extend_from_slice(&block_align.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_size.to_le_bytes());
    for value in samples {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

#[test]
fn wav_downmix_truncation_and_resample_contracts() {
    let bytes = pcm16_wave(&[16384, -16384, -32768, 0, 16384, 16384], 2);
    let pcm = audio::read_wave(bytes.as_slice(), &|| false).unwrap();
    assert_eq!(pcm.rate(), 8192);
    assert_eq!(pcm.samples(), &[0., -0.5, 0.5]);
    assert!(audio::parse_wave(&bytes[..bytes.len() - 1], &|| false).is_err());
    let mut malformed = bytes.clone();
    malformed[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(audio::parse_wave(&malformed, &|| false).is_err());
    assert!(audio::parse_wave(&bytes, &|| true).is_err());
    let ramp = audio::Pcm::new(8192, vec![-1., 0., 1.]).unwrap();
    let high = ramp.resample(16384, &|| false).unwrap();
    assert_eq!(high.samples(), &[-1., -0.5, 0., 0.5, 1.]);
    assert_eq!(high.resample(8192, &|| false).unwrap(), ramp);
    assert!(audio::Pcm::new(8192, vec![f64::NAN]).is_err());
}

#[test]
fn two_bin_spectrum_and_rms_have_independent_expected_amplitudes() {
    let n = 1024;
    let samples: Vec<_> = (0..n)
        .map(|i| {
            let phase = TAU * i as f64 / n as f64;
            0.5 * (13. * phase).sin() + 0.25 * (61. * phase).cos()
        })
        .collect();
    let spectrum = audio::fft_magnitudes(&samples, &|| false).unwrap();
    assert_eq!(spectrum.len(), 513);
    for (k, &value) in spectrum.iter().enumerate() {
        let expected = match k {
            13 => 0.5,
            61 => 0.25,
            _ => 0.,
        };
        close(value, expected, 1e-12);
    }
    let total_rms = (0.5 * (0.5f64.powi(2) + 0.25f64.powi(2))).sqrt();
    let pcm = audio::Pcm::new(8192, samples).unwrap();
    close(
        pcm.window_rms(n, n, &|| false).unwrap()[0],
        total_rms,
        1e-12,
    );
    close(
        audio::band_rms(&spectrum, 8192, 100., 110.).unwrap(),
        0.5 / 2f64.sqrt(),
        1e-12,
    );
    close(
        audio::band_rms(&spectrum, 8192, 0., 4096.).unwrap(),
        total_rms,
        1e-12,
    );
    let curve = audio::feature_curve(&spectrum, 8., 20., &|| false).unwrap();
    assert_eq!(curve.points.len(), 513);
    close(curve.points[13][0], 104., 1e-12);
    close(curve.points[13][1], 10., 1e-12);
    assert!(!curve.closed);
}

#[test]
fn silent_dc_nyquist_and_budget_edges() {
    assert_eq!(
        audio::fft_magnitudes(&[0.; 8], &|| false).unwrap(),
        vec![0.; 5]
    );
    let dc = audio::fft_magnitudes(&[0.5; 8], &|| false).unwrap();
    close(dc[0], 0.5, 1e-14);
    let ny = audio::fft_magnitudes(&[0.5, -0.5, 0.5, -0.5], &|| false).unwrap();
    close(ny[2], 0.5, 1e-14);
    close(
        audio::band_rms(&ny, 8192, 4000., 4096.).unwrap(),
        0.5,
        1e-14,
    );
    assert!(audio::fft_magnitudes(&[0.; 3], &|| false).is_err());
    assert!(audio::fft_magnitudes(&[0.; 32_768], &|| false).is_err());
    let calls = Cell::new(0);
    assert!(
        audio::fft_magnitudes(&[0.; 1024], &|| {
            calls.set(calls.get() + 1);
            calls.get() > 4
        })
        .is_err()
    );
    let pcm = audio::Pcm::new(8192, vec![0.; 65_536]).unwrap();
    assert!(pcm.window_rms(1, 1, &|| false).is_err());
    assert!(pcm.window_rms(8192, 1, &|| false).is_err());
    assert!(audio::feature_curve(&[0., 1.], 1e10, 1., &|| false).is_err());
}

#[test]
fn mandelbulb_classification_is_explicit_and_mesh_is_finite() {
    use fractal::MandelbulbSample;
    assert_eq!(
        fractal::mandelbulb_sample([0.; 3], 16, &|| false).unwrap(),
        MandelbulbSample::NotEscaped
    );
    let MandelbulbSample::Escaped { estimate } =
        fractal::mandelbulb_sample([3., 0., 0.], 16, &|| false).unwrap()
    else {
        panic!("outside bailout radius");
    };
    close(estimate, 1.5 * 3f64.ln(), 1e-14);
    assert!(fractal::mandelbulb_sample([0.; 3], 33, &|| false).is_err());
    assert!(fractal::mandelbulb_sample([f64::NAN; 3], 16, &|| false).is_err());
    let mesh = fractal::mandelbulb_mesh(12, 16, 10., &|| false).unwrap();
    assert!(!mesh.vertices.is_empty());
    assert!(!mesh.triangles.is_empty());
    assert!(mesh.vertices.iter().flatten().all(|v| v.is_finite()));
    assert!(
        mesh.triangles
            .iter()
            .flatten()
            .all(|&i| (i as usize) < mesh.vertices.len())
    );
    assert_eq!(
        mesh,
        fractal::mandelbulb_mesh(12, 16, 10., &|| false).unwrap()
    );
    assert!(fractal::mandelbulb_mesh(12, 49, 10., &|| false).is_err());
    assert!(fractal::mandelbulb_mesh(12, 16, 10., &|| true).is_err());
}

#[test]
fn saved_koch_and_plant_graphs_have_analytic_counts_and_lengths() {
    let mut graph = Graph::default();
    let koch = graph.add(NodeKind::KochSnowflake, [0., 0.]).unwrap();
    let plant = graph.add(NodeKind::BioLSystemPlant, [0., 100.]).unwrap();
    let params = &mut graph.node_mut(koch).unwrap().params;
    params.insert("size".into(), 9.);
    params.insert("depth".into(), 3.);
    let params = &mut graph.node_mut(plant).unwrap().params;
    params.insert("length".into(), 2.);
    params.insert("angle".into(), 90.);
    params.insert("iterations".into(), 1.);
    let project = Project::new("analytical recursive shapes", graph);
    let restored = decode_project(&serde_json::to_vec(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    let evaluated = Evaluator::default().evaluate(&restored.graph, &|| false);
    let koch_tree = evaluated.outputs[&koch].as_ref().unwrap();
    let Value::Curve(c) = koch_tree.branches.values().flatten().next().unwrap() else {
        panic!("expected Koch curve");
    };
    assert!(c.closed);
    assert_eq!(c.points.len(), 192);
    let length: f64 = c
        .points
        .iter()
        .zip(c.points.iter().cycle().skip(1))
        .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
        .sum();
    close(length, 64., 1e-10);

    let plant_tree = evaluated.outputs[&plant].as_ref().unwrap();
    let segments: Vec<_> = plant_tree.branches.values().flatten().collect();
    assert_eq!(segments.len(), 5);
    let expected = [
        [[0., 0., 0.], [0., 2., 0.]],
        [[0., 2., 0.], [-2., 2., 0.]],
        [[0., 2., 0.], [0., 4., 0.]],
        [[0., 4., 0.], [2., 4., 0.]],
        [[0., 4., 0.], [0., 6., 0.]],
    ];
    for (value, expected) in segments.into_iter().zip(expected) {
        let Value::Curve(c) = value else {
            panic!("expected plant segment");
        };
        assert_eq!(c.points.len(), 2);
        for (actual, expected) in c.points.iter().zip(expected) {
            for axis in 0..3 {
                close(actual[axis], expected[axis], 1e-12);
            }
        }
    }
    let again = Evaluator::default().evaluate(&restored.graph, &|| false);
    assert_eq!(again.outputs[&koch], evaluated.outputs[&koch]);
    assert_eq!(again.outputs[&plant], evaluated.outputs[&plant]);
}

fn science(
    name: &str,
    inputs: &[&[f64]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    let kind: NodeKind = serde_json::from_value(serde_json::Value::String(name.into()))
        .map_err(|e| format!("requires the #1173 registry: {e}"))?;
    let owned: Vec<Vec<Value>> = inputs
        .iter()
        .map(|list| list.iter().copied().map(Value::Number).collect())
        .collect();
    let borrowed: Vec<_> = owned.iter().map(Vec::as_slice).collect();
    nodes::scientific::run(kind, &borrowed, stop)?
        .iter()
        .map(Value::number)
        .collect()
}

#[test]
#[ignore = "requires integration of open PR #1173; run explicitly after integration"]
fn independent_ad_tensor_ode_heat_oracles_for_1173() {
    let inputs: &[&[f64]] = &[&[0., 3.], &[2., 0., 1., 4., 2., 0.], &[2.]];
    let hessian = science("scientific_tape_hessian", inputs, &|| false).unwrap();
    // f(x,y) = sin(x*y), at (0,3): f=0, grad=(3,0), mixed derivatives=1.
    assert_eq!(hessian, vec![0., 3., 0., 0., 1., 1., 0.]);
    assert_eq!(
        science("scientific_tape_gradient", inputs, &|| false).unwrap(),
        vec![0., 3., 0.]
    );
    let tensor: &[&[f64]] = &[&[1., 2., 3., 4., 5., 6.], &[2., 3.], &[0.]];
    assert_eq!(
        science("scientific_tensor_axis_sum", tensor, &|| false).unwrap(),
        vec![5., 7., 9.]
    );
    let ode: &[&[f64]] = &[
        &[0., -1., 1., 0.],
        &[1., 0.],
        &[FRAC_PI_2],
        &[1e-10],
        &[4096.],
    ];
    let y = science("scientific_ode_linear", ode, &|| false).unwrap();
    close(y[0], 0., 1e-7);
    close(y[1], 1., 1e-7);
    assert!(science("scientific_ode_linear", ode, &|| true).is_err());
    let heat: &[&[f64]] = &[&[0., 0., 16., 0., 0.], &[0.25], &[1.], &[1.], &[2.]];
    assert_eq!(
        science("scientific_heat1d", heat, &|| false).unwrap(),
        vec![0., 4., 6., 4., 0.]
    );
}
