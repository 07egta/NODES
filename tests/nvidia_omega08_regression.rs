// SPDX-FileCopyrightText: Copyright (c) 2026 NVIDIA CORPORATION & AFFILIATES. All rights reserved.
// SPDX-License-Identifier: Apache-2.0
//! Adapted primitive cases from NVIDIA USD BRep TestSmPrimitives.cpp and
//! tangency-labs/solidcore primitive.api_primitives goldens. NODES-specific
//! assertions and independent mathematical oracles added; see the Ω08 report.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve, dot, norm, sub};
use nodes::kernel_bridge::{self as kb, BrepValue};
use solidcraft_geom::Vec3;
use solidcraft_kernel as sk;
use std::collections::BTreeSet;

fn close(case: &str, actual: f64, expected: f64, absolute: f64, relative: f64) {
    let allowed = absolute + relative * expected.abs();
    assert!(
        actual.is_finite() && (actual - expected).abs() <= allowed,
        "{case}: actual={actual:.17e}, expected={expected:.17e}, tolerance={allowed:.17e}"
    );
}

fn box_oracle(case: &str, b: &BrepValue, low: [f64; 3], high: [f64; 3]) {
    let [w, d, h] = sub(high, low);
    assert!(!b.body().is_mesh(), "{case}: faceted fallback");
    assert!(b.is_closed(), "{case}: open preview");
    assert_eq!(
        (
            b.body().vertex_count(),
            b.body().edge_count(),
            b.body().face_count(),
            b.body().shell_count()
        ),
        (8, 12, 6, 1),
        "{case}: native box topology"
    );
    let m = sk::measure_mass(b.body()).unwrap();
    close(case, m.volume, w * d * h, 1e-12, 1e-6);
    close(case, m.area, 2. * (w * d + d * h + h * w), 1e-12, 1e-6);
    for (i, p) in [m.centroid.x, m.centroid.y, m.centroid.z]
        .into_iter()
        .enumerate()
    {
        close(case, p, (low[i] + high[i]) / 2., 1e-8, 1e-8);
    }

    // Independent preview boundary and Euler check; do not equate raw triangle
    // counts with analytic face counts.
    let mesh = b.preview();
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut edges = BTreeSet::new();
    let mut vertices = BTreeSet::new();
    for t in &mesh.triangles {
        for i in 0..3 {
            let a = t[i];
            let z = t[(i + 1) % 3];
            assert_ne!(a, z, "{case}: degenerate triangle edge");
            let p = mesh.vertices[a as usize];
            vertices.insert(a);
            edges.insert((a.min(z), a.max(z)));
            for (j, coordinate) in p.into_iter().enumerate() {
                assert!(coordinate.is_finite(), "{case}: nonfinite vertex");
                min[j] = min[j].min(coordinate);
                max[j] = max[j].max(coordinate);
            }
        }
    }
    assert_eq!(
        vertices.len() + mesh.triangles.len(),
        edges.len() + 2,
        "{case}: Euler characteristic"
    );
    for (i, (lo, hi)) in min.into_iter().zip(max).enumerate() {
        close(case, lo, low[i], 1e-8, 1e-8);
        close(case, hi, high[i], 1e-8, 1e-8);
    }
}

#[test]
fn smapi_box_5_10_20_has_analytic_mass_boundary_and_topology() {
    // Same corner and dimensions as TestSmCreateBox / solidcore box_5_10_20.
    let body = sk::box_solid(Vec3::ZERO, Vec3::new(5., 10., 20.)).unwrap();
    let b = BrepValue::new(body, &|| false).unwrap();
    box_oracle("box_5_10_20", &b, [0.; 3], [5., 10., 20.]);
    assert!(b.body().validity().is_empty());
}

#[test]
fn boxes_at_small_and_large_scales_preserve_geometry() {
    for s in [0.01, 0.1, 1., 100., 1000.] {
        let b = kb::box_solid(5. * s, 10. * s, 20. * s, &|| false).unwrap();
        let case = format!("scaled_box_{s}");
        box_oracle(
            &case,
            &b,
            [-2.5 * s, -5. * s, 0.],
            [2.5 * s, 5. * s, 20. * s],
        );
    }
}

#[test]
fn selected_solidcore_constructor_goldens_agree_on_rejection() {
    // Exact golden status values from primitive.api_primitives.jsonl.
    // API-specific numeric error codes are not interchangeable with Rust Result.
    let cases = [
        ("box_zero_length_fails", [0., 10., 20.], 1007),
        ("box_negative_width_fails", [5., -10., 20.], 1007),
        ("box_1e6_size_1e_6_refused", [1e-6; 3], 1001),
    ];
    for (name, [w, d, h], reference_status) in cases {
        let result = kb::box_solid(w, d, h, &|| false);
        assert_eq!(
            result.is_ok(),
            reference_status == 0,
            "{name}: reference status {reference_status}"
        );
    }
}

#[test]
fn malformed_primitive_inputs_return_errors_and_cancellation() {
    for bad in [0., -1., f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(kb::box_solid(bad, 10., 20., &|| false).is_err());
        assert!(kb::box_solid(5., bad, 20., &|| false).is_err());
        assert!(kb::box_solid(5., 10., bad, &|| false).is_err());
        assert!(kb::sphere([0.; 3], bad, &|| false).is_err());
        assert!(kb::cylinder([0.; 3], [0., 0., 1.], bad, 20., &|| false).is_err());
        assert!(kb::cylinder([0.; 3], [0., 0., 1.], 5., bad, &|| false).is_err());
    }
    assert!(kb::cylinder([0.; 3], [0.; 3], 5., 20., &|| false).is_err());
    assert!(kb::box_solid(5., 10., 20., &|| true).is_err());
}

#[test]
fn circle_locus_tangent_and_reversal_match_independent_invariants() {
    let center = [0.; 3];
    let radius = 10.;
    let circle = CurveGeometry::circle(center, [0., 0., 1.], radius).unwrap();
    let reversed = circle.reversed();
    for i in 0..=32 {
        let t = f64::from(i) / 32.;
        let [p, tangent, _] = circle.derivatives(t).unwrap();
        close("circle radius", norm(sub(p, center)), radius, 1e-10, 1e-10);
        close("circle plane", p[2], 0., 1e-10, 0.);
        close("circle tangent", dot(sub(p, center), tangent), 0., 1e-7, 0.);
        let q = reversed.point(1. - t).unwrap();
        close("reverse locus", norm(sub(p, q)), 0., 1e-9, 0.);
    }
}

#[test]
fn seeded_rational_quadratic_curves_match_bernstein_formula() {
    // Bounded, reproducible property campaign, not an unbounded fuzzer.
    let mut state = 0x08ab_2026u64;
    for case in 0..32 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let r = f64::from((state >> 32) as u32) / f64::from(u32::MAX);
        let controls = [[0., 1., 3.], [2., -4., r], [5., 6., -2.]];
        let weights = [1., 0.25 + r, 2. - r];
        let curve = NurbsCurve::new(
            2,
            controls.to_vec(),
            weights.to_vec(),
            vec![2., 2., 2., 5., 5., 5.],
        )
        .unwrap();
        for i in 0..=16 {
            let u = f64::from(i) / 16.;
            let basis = [(1. - u).powi(2), 2. * u * (1. - u), u.powi(2)];
            let factor: [f64; 3] = std::array::from_fn(|j| basis[j] * weights[j]);
            let den: f64 = factor.iter().sum();
            let expected: [f64; 3] = std::array::from_fn(|axis| {
                (0..3)
                    .map(|j| factor[j] * controls[j][axis])
                    .sum::<f64>()
                    / den
            });
            let actual = curve.point(2. + 3. * u).unwrap();
            close(
                &format!("seed 0x08ab_2026 case {case} sample {i}"),
                norm(sub(actual, expected)),
                0.,
                1e-10,
                0.,
            );
        }
    }
}

#[test]
fn refused_fillet_does_not_mutate_the_source_body() {
    let b = kb::box_solid(5., 10., 20., &|| false).unwrap();
    let original = b.preview().clone();
    for radius in [0., -1., f64::NAN, f64::INFINITY] {
        assert!(kb::fillet(&b, radius, &[], &|| false).is_err());
    }
    assert!(kb::fillet(&b, 1., &[usize::MAX], &|| false).is_err());
    assert_eq!(b.preview().as_ref(), original.as_ref());
    assert!(b.is_closed());
    close("unchanged volume", b.volume().unwrap(), 1000., 1e-9, 1e-6);
}
