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

fn science(name: &str, inputs: &[&[f64]], stop: &dyn Fn() -> bool) -> Result<Vec<f64>, String> {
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

const SHAPES: [(geometry4d::Shape, [usize; 4]); 4] = [
    (geometry4d::Shape::Tesseract, [16, 32, 24, 8]),
    (geometry4d::Shape::Cell5, [5, 10, 10, 5]),
    (geometry4d::Shape::Cell16, [8, 24, 32, 16]),
    (geometry4d::Shape::Cell24, [24, 96, 96, 24]),
];

#[test]
fn regular_polytopes_have_analytic_counts_and_edges() {
    for (shape, [v, e, f, c]) in SHAPES {
        let solid = geometry4d::polytope(shape, 10.).unwrap();
        let counts = [
            solid.wire.vertices.len(),
            solid.wire.edges.len(),
            solid.faces.len(),
            solid.cells.len(),
        ];
        assert_eq!(counts, [v, e, f, c], "{shape:?}");
        assert_eq!(v + f, e + c, "Euler V-E+F-C=0 for {shape:?}");
        for &[a, b] in &solid.wire.edges {
            let delta =
                std::array::from_fn(|i| solid.wire.vertices[a][i] - solid.wire.vertices[b][i]);
            close(norm4(delta), 10., 1e-12);
        }
        let side = if shape == geometry4d::Shape::Tesseract {
            4
        } else {
            3
        };
        assert!(solid.faces.iter().all(|face| face.len() == side));
    }
}

#[test]
fn composed_rotations_are_orthogonal_and_preserve_lengths() {
    // Includes double rotations in the complementary planes XY/ZW, XZ/YW, XW/YZ.
    let cases = [
        [0.7, 0., 0., 0., 0., -1.9],
        [0., 2.4, 0., 0., 0.3, 0.],
        [0., 0., 1.1, 1.1, 0., 0.],
        [0.2, -0.8, 1.1, 0.3, -0.7, 0.5],
    ];
    for angles in cases {
        let m = geometry4d::rotation_matrix(angles).unwrap();
        for i in 0..4 {
            for j in 0..4 {
                let dot: f64 = (0..4).map(|k| m[k][i] * m[k][j]).sum();
                close(dot, f64::from(u8::from(i == j)), 1e-12);
            }
        }
        let solid = geometry4d::polytope(geometry4d::Shape::Cell24, 10.).unwrap();
        for &[a, b] in &solid.wire.edges {
            let p = geometry4d::rotate4(solid.wire.vertices[a], angles).unwrap();
            let q = geometry4d::rotate4(solid.wire.vertices[b], angles).unwrap();
            close(norm4(std::array::from_fn(|i| p[i] - q[i])), 10., 1e-12);
        }
    }
    assert!(geometry4d::rotation_matrix([f64::INFINITY; 6]).is_err());
}

#[test]
fn stereographic_projection_has_known_points_and_refuses_the_pole() {
    let stereo = geometry4d::Projection::Stereographic;
    let at = |p| geometry4d::project4(p, stereo);
    assert_eq!(at([5., 0., 0., 0.]).unwrap(), [5., 0., 0.]);
    assert_eq!(at([0., 0., 0., -5.]).unwrap(), [0., 0., 0.]);
    // r = 5, w = 3: xyz * r / (r - w) = xyz * 2.5.
    let p = at([4., 0., 0., 3.]).unwrap();
    close(p[0], 10., 1e-12);
    for bad in [[0., 0., 0., 5.], [0.01, 0., 0., 5.], [0.; 4], [f64::NAN; 4]] {
        assert!(at(bad).is_err(), "{bad:?}");
    }
}

/// Every directed edge occurs once, its reverse occurs once, and the signed
/// volume is positive (outward orientation).
fn watertight_volume(section: &geometry4d::Section) -> f64 {
    let mut edges = std::collections::BTreeSet::new();
    let mut volume = 0.;
    for t in &section.triangles {
        for k in 0..3 {
            assert!(edges.insert((t[k], t[(k + 1) % 3])), "edge used twice");
        }
        let [a, b, c] = t.map(|i| section.vertices[i as usize]);
        volume += (a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]))
            / 6.;
    }
    for &(a, b) in &edges {
        assert!(edges.contains(&(b, a)), "open edge {a}-{b}");
    }
    assert!(volume > 0.);
    volume
}

#[test]
fn tesseract_sections_are_the_cube_and_the_regular_octahedron() {
    let solid = geometry4d::polytope(geometry4d::Shape::Tesseract, 10.).unwrap();
    let cut = |angles, w| solid.section(angles, w, &|| false).unwrap();
    // W = 0 through the middle, and W = ±5 where a whole cell lies in the plane.
    for w in [0., 2.5, 5., -5.] {
        let cube = cut([0.; 6], w);
        assert_eq!((cube.vertices.len(), cube.triangles.len()), (8, 12), "{w}");
        close(watertight_volume(&cube), 1000., 1e-9);
    }
    for w in [5.01, -6.] {
        assert!(cut([0.; 6], w).triangles.is_empty());
    }
    // Turn the (1,1,1,1) diagonal onto W; six vertices then lie on W = 0.
    let diagonal = [
        -std::f64::consts::FRAC_PI_4,
        -(1. / 2f64.sqrt()).atan(),
        std::f64::consts::FRAC_PI_3,
        0.,
        0.,
        0.,
    ];
    let octahedron = cut(diagonal, 0.);
    assert_eq!(
        (octahedron.vertices.len(), octahedron.triangles.len()),
        (6, 8)
    );
    for t in &octahedron.triangles {
        for k in 0..3 {
            let p = octahedron.vertices[t[k] as usize];
            let q = octahedron.vertices[t[(k + 1) % 3] as usize];
            let d: f64 = (0..3).map(|i| (p[i] - q[i]).powi(2)).sum();
            close(d.sqrt(), 10. * 2f64.sqrt(), 1e-9);
        }
    }
    // Regular octahedron of edge a: volume a^3 sqrt(2)/3.
    close(watertight_volume(&octahedron), 4000. / 3., 1e-9);
    // Contact in a single vertex is not a solid.
    assert!(cut(diagonal, 10.).triangles.is_empty());
    assert!(solid.section([0.; 6], f64::NAN, &|| false).is_err());
    assert!(solid.section([0.; 6], 0., &|| true).is_err());
}

#[test]
fn every_section_is_watertight_including_cuts_through_vertices() {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut solids = 0;
    for (shape, _) in SHAPES {
        let solid = geometry4d::polytope(shape, 10.).unwrap();
        for round in 0..400 {
            // Multiples of 45 degrees put many vertices exactly on the plane.
            let angles: [f64; 6] = std::array::from_fn(|_| {
                if round % 2 == 0 {
                    (next() % 8) as f64 * std::f64::consts::FRAC_PI_4
                } else {
                    (next() % 6284) as f64 / 1000.
                }
            });
            let w = if round % 4 < 2 {
                let v = solid.wire.vertices[next() as usize % solid.wire.vertices.len()];
                geometry4d::rotate4(v, angles).unwrap()[3]
            } else {
                (next() % 2001) as f64 / 100. - 10.
            };
            let section = solid.section(angles, w, &|| false).unwrap();
            if !section.triangles.is_empty() {
                watertight_volume(&section);
                solids += 1;
            }
        }
    }
    assert!(solids > 600, "{solids}");
}

#[test]
fn geometry4d_nodes_evaluate_and_survive_saving() {
    let mut graph = Graph::default();
    let wire = graph.add(NodeKind::Geometry4dWire, [0., 0.]).unwrap();
    let section = graph.add(NodeKind::Geometry4dSection, [0., 200.]).unwrap();
    let project = Project::new("4D", graph);
    let text = serde_json::to_string(&project).unwrap();
    assert!(text.contains("geometry4d_wire") && text.contains("geometry4d_section"));
    let restored = decode_project(text.as_bytes()).unwrap();
    let mut evaluator = Evaluator::default();
    let result = evaluator.evaluate(&restored.graph, &|| false);
    assert_eq!(result.outputs[&wire].as_ref().unwrap().item_count(), 32);
    let mesh = result.outputs[&section].as_ref().unwrap();
    assert_eq!(mesh.item_count(), 1);
    assert!(matches!(
        mesh.branches.values().flatten().next(),
        Some(Value::Mesh(mesh)) if mesh.triangles.len() == 12
    ));

    // Orthographic overlaps are merged; the arcs of a stereographic image are
    // sampled; a vertex at the pole is an error.
    let evaluate = |edits: &[(&str, f64)]| {
        let mut graph = restored.graph.clone();
        for &(key, value) in edits {
            graph
                .node_mut(wire)
                .unwrap()
                .params
                .insert(key.into(), value);
        }
        Evaluator::default()
            .evaluate(&graph, &|| false)
            .outputs
            .remove(&wire)
            .unwrap()
    };
    assert_eq!(evaluate(&[("projection", 0.)]).unwrap().item_count(), 12);
    let arcs = evaluate(&[("projection", 2.)]).unwrap();
    assert_eq!(arcs.item_count(), 32);
    for value in arcs.branches.values().flatten() {
        let Value::Curve(curve) = value else {
            panic!("curve expected");
        };
        assert_eq!(curve.points.len(), 25);
        assert!(curve.points.iter().flatten().all(|x| x.is_finite()));
    }
    assert!(evaluate(&[("projection", 2.), ("shape", 2.)]).is_err());
    assert!(evaluate(&[("distance", 1.)]).is_err());
}
