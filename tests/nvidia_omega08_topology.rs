// SPDX-FileCopyrightText: Copyright (c) 2026 NVIDIA CORPORATION & AFFILIATES. All rights reserved.
// SPDX-License-Identifier: Apache-2.0
//! Adapted case geometry from NVIDIA and solidcore; see NVIDIA_OMEGA08_TOPOLOGY.md.
//! Independent NODES-specific mass, boundary and topology assertions.
use nodes::curve_geometry::CurveGeometry;
use nodes::kernel_bridge::{self as kb, BrepValue};
use nodes::model::{Curve, Mesh};
use nodes::surface_kernel::NurbsSurface;
use solidcraft_geom::Vec3;
use solidcraft_kernel as sk;
use solidcraft_kernel::boolean_checked::{BooleanStatus, boolean_checked};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

fn close(case: &str, actual: f64, expected: f64, abs: f64, rel: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= abs + rel * expected.abs(),
        "{case}: actual={actual:.17e}, expected={expected:.17e}, abs={abs}, rel={rel}"
    );
}

// An independently assembled edge-incidence graph; verify a connected closed
// orientable triangulation and its Euler characteristic, not its triangle count.
fn closed_mesh(case: &str, mesh: &Mesh, genus: usize) {
    let mut edges = BTreeMap::<(u32, u32), (usize, i32)>::new();
    let mut adjacent = BTreeMap::<u32, Vec<u32>>::new();
    for t in &mesh.triangles {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            assert_ne!(a, b, "{case}: repeated vertex");
            assert!(
                mesh.vertices[a as usize].iter().all(|x| x.is_finite()),
                "{case}: nonfinite vertex"
            );
            let (count, direction) = edges.entry((a.min(b), a.max(b))).or_default();
            *count += 1;
            *direction += if a < b { 1 } else { -1 };
            adjacent.entry(a).or_default().push(b);
            adjacent.entry(b).or_default().push(a);
        }
    }
    assert!(!adjacent.is_empty(), "{case}: empty mesh");
    for (edge, &(count, direction)) in &edges {
        assert_eq!((count, direction), (2, 0), "{case}: edge {edge:?}");
    }
    let mut visited = BTreeSet::new();
    let mut stack = vec![*adjacent.keys().next().unwrap()];
    while let Some(v) = stack.pop() {
        if visited.insert(v) {
            stack.extend(adjacent[&v].iter().copied());
        }
    }
    assert_eq!(visited.len(), adjacent.len(), "{case}: disconnected mesh");
    assert_eq!(
        adjacent.len() + mesh.triangles.len() + 2 * genus,
        edges.len() + 2,
        "{case}: wrong Euler characteristic for genus {genus}"
    );
}

fn mass(case: &str, body: &BrepValue, volume: f64, area: f64, rel: f64) {
    assert!(!body.body().is_mesh(), "{case}: faceted fallback");
    assert!(body.is_closed(), "{case}: open preview");
    assert_eq!(body.body().shell_count(), 1, "{case}: shell count");
    let m = sk::measure_mass(body.body()).unwrap();
    close(case, m.volume, volume, 1e-9, rel);
    close(case, m.area, area, 1e-9, rel);
}

#[test]
fn additional_primitive_refusals_match_pinned_solidcore_goldens() {
    let stop = || false;
    let results = [
        ("sphere_r0_fails", kb::sphere([0.; 3], 0., &stop), 1007),
        (
            "cylinder_r0_fails",
            kb::cylinder([0.; 3], [0., 0., 1.], 0., 5., &stop),
            1007,
        ),
        (
            "cylinder_negative_radius_fails",
            kb::cylinder([0.; 3], [0., 0., 1.], -1., 20., &stop),
            1007,
        ),
        ("torus_minor0", kb::torus(5., 0., &stop), 1001),
    ];
    for (name, result, reference_status) in results {
        assert_eq!(
            result.is_ok(),
            reference_status == 0,
            "{name}: reference status {reference_status}"
        );
    }
}

#[test]
fn solidcore_three_axis_box_boolean_cases_have_independent_mass_and_topology() {
    // solidcore fixtures/boolean.api_brep/arc_lengths.json: two 10 mm
    // cubes with a (5,5,5) offset. Its goldens record status [0] for all
    // three operations. NODES does not compare implementation-specific digests.
    let a = sk::box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.)).unwrap();
    let b = sk::box_solid(Vec3::new(5., 5., 5.), Vec3::new(15., 15., 15.)).unwrap();
    for (name, op, volume, area) in [
        ("arc_lengths_boxes_union", sk::BoolOp::Union, 1875., 1050.),
        (
            "arc_lengths_boxes_intersection",
            sk::BoolOp::Intersect,
            125.,
            150.,
        ),
        ("arc_lengths_boxes_difference", sk::BoolOp::Cut, 875., 600.),
    ] {
        let result = boolean_checked(&a, &b, op, &|| false);
        assert_eq!(
            result.status,
            BooleanStatus::Success,
            "{name}: {}",
            result.detail
        );
        let body = BrepValue::new(result.body.unwrap(), &|| false).unwrap();
        mass(name, &body, volume, area, 1e-6);
        closed_mesh(name, body.preview(), 0);
    }
}

fn polygon(points: &[[f64; 3]], closed: bool) -> Curve {
    Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }
}

#[test]
fn smapi_trim_profile_with_two_holes_extrudes_to_genus_two() {
    // Adapt TestSmTrimSurfaceWith3dCurves: L-shaped outer boundary,
    // triangular inner boundary and an analytic circular inner boundary.
    let outer = polygon(
        &[
            [0., 0., 0.],
            [10., 0., 0.],
            [10., 5., 0.],
            [5., 5., 0.],
            [5., 10., 0.],
            [0., 10., 0.],
        ],
        true,
    );
    let triangle = polygon(&[[1., 5., 0.], [1., 8., 0.], [4., 5., 0.]], true);
    let g = CurveGeometry::circle([6., 2.5, 0.], [0., 0., 1.], 1.5).unwrap();
    let circle = kb::curve_value(g, &|| false).unwrap();
    let h = 4.;
    let body = kb::extrude(&outer, &[&triangle, &circle], h, &|| false).unwrap();
    let section = 75. - 4.5 - PI * 1.5 * 1.5;
    let perimeter = 40. + 6. + 18_f64.sqrt() + 3. * PI;
    mass(
        "two-hole extrusion",
        &body,
        section * h,
        2. * section + perimeter * h,
        2e-3,
    );
    closed_mesh("two-hole extrusion", body.preview(), 2);

    let open = polygon(&[[1., 5., 0.], [1., 8., 0.], [4., 5., 0.]], false);
    assert!(kb::extrude(&outer, &[&open, &circle], h, &|| false).is_err());
}

#[test]
fn smapi_ring_torus_has_one_handle_and_analytic_mass() {
    // TestSmCreateTorus / solidcore torus_10_5, with a periodic seam.
    let (major, minor) = (10., 5.);
    let body = kb::torus(major, minor, &|| false).unwrap();
    mass(
        "torus_10_5",
        &body,
        2. * PI * PI * major * minor * minor,
        4. * PI * PI * major * minor,
        2e-3,
    );
    closed_mesh("torus_10_5", body.preview(), 1);
}

#[test]
fn rational_bilinear_patch_matches_independent_quotient_rule() {
    // A separate mathematical oracle: normalized UV derivatives must be
    // correct even when the native knot domains differ from [0,1].
    let p = [[0., 0., 0.], [0., 3., 1.], [4., 0., -2.], [4., 3., 5.]];
    let w = [1., 2., 3., 4.];
    let surface = NurbsSurface::new(
        2,
        2,
        1,
        1,
        vec![2., 2., 5., 5.],
        vec![-4., -4., 1., 1.],
        p.to_vec(),
        w.to_vec(),
    )
    .unwrap();
    let weighted = |b: [f64; 4]| -> (f64, [f64; 3]) {
        let weights = std::array::from_fn::<_, 4, _>(|i| b[i] * w[i]);
        (
            weights.iter().sum(),
            std::array::from_fn(|axis| (0..4).map(|i| weights[i] * p[i][axis]).sum()),
        )
    };
    for i in 0..=8 {
        for j in 0..=8 {
            let u = f64::from(i) / 8.;
            let v = f64::from(j) / 8.;
            let (d, n) = weighted([(1. - u) * (1. - v), (1. - u) * v, u * (1. - v), u * v]);
            let (du, nu) = weighted([v - 1., -v, 1. - v, v]);
            let (dv, nv) = weighted([u - 1., 1. - u, -u, u]);
            let sample = surface.evaluate(u, v).unwrap();
            let case = format!("rational patch u={u} v={v}");
            for axis in 0..3 {
                let point = n[axis] / d;
                close(&case, sample.point[axis], point, 1e-12, 1e-12);
                close(
                    &case,
                    sample.du[axis],
                    (nu[axis] - du * point) / d,
                    1e-12,
                    1e-12,
                );
                close(
                    &case,
                    sample.dv[axis],
                    (nv[axis] - dv * point) / d,
                    1e-12,
                    1e-12,
                );
            }
        }
    }
}
