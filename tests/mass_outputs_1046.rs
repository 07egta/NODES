//! Independent analytic oracles for #1046 mass-property output lanes.
use nodes::kernel_bridge as kb;
use nodes::mass_outputs::{CENTROID_PORT, MEASURE_PORT, ports, solve};
use nodes::model::{Curve, DataType, Mesh, NodeKind as K, Tree, Value};
use nodes::multi_port::OutputPort;
use solidcraft_geom::{Loop2, Plane, Region2, Vec2};
use std::f64::consts::PI;
use std::sync::Arc;

fn no() -> bool {
    false
}

fn near(got: f64, expected: f64, tolerance: f64) {
    assert!((got - expected).abs() <= tolerance, "{got} != {expected}");
}

fn check(kind: K, input: Value, size: f64, center: [f64; 3], tolerance: f64) {
    let result = solve(kind, &Tree::single(input), &no).unwrap();
    let [(measure, sizes), (centroid, centers)] = result.as_slice() else {
        panic!("two independent output trees required");
    };
    assert_eq!(measure.id, MEASURE_PORT);
    assert_eq!(centroid.id, CENTROID_PORT);
    assert_eq!(measure.kind, DataType::Number);
    assert_eq!(centroid.kind, DataType::Point);
    let [Value::Number(actual)] = sizes.branches[&vec![0]].as_slice() else {
        panic!("numeric measure required");
    };
    let [Value::Point(point)] = centers.branches[&vec![0]].as_slice() else {
        panic!("point centroid required");
    };
    near(*actual, size, tolerance);
    for (actual, expected) in point.iter().zip(center) {
        near(*actual, expected, tolerance);
    }
}

fn tetra() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [6., 0., 0.], [0., 3., 0.], [0., 0., 2.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}

fn triangle() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [6., 0., 0.], [0., 3., 0.]],
        triangles: vec![[0, 1, 2]],
    }
}

fn mesh(m: Mesh) -> Value {
    Value::Mesh(Arc::new(m))
}

fn brep(body: solidcraft_kernel::Body) -> Value {
    Value::Brep(Arc::new(kb::BrepValue::new(body, &no).unwrap()))
}

#[test]
fn public_port_order_and_types_keep_legacy_ids_reserved() {
    for (kind, label) in [(K::ExactArea, "Area"), (K::ExactVolume, "Volume")] {
        assert_eq!(
            ports(kind),
            vec![
                OutputPort {
                    id: 4,
                    label,
                    kind: DataType::Number,
                },
                OutputPort {
                    id: 5,
                    label: "Centroid",
                    kind: DataType::Point,
                },
            ]
        );
    }
    // ExactCentroid chooses surface or volume based on its input, so it is
    // deliberately not an alias for either of the two distinct GH components.
    assert!(ports(K::ExactCentroid).is_empty());
}

#[test]
fn open_triangle_area_and_reversed_winding_are_identical() {
    let mut m = triangle();
    check(K::MeshArea, mesh(m.clone()), 9., [2., 1., 0.], 1e-12);
    m.triangles[0].swap(1, 2);
    check(K::MeshCenter, mesh(m), 9., [2., 1., 0.], 1e-12);
}

#[test]
fn volume_and_centroid_of_tetrahedron_and_its_reversal() {
    let mut m = tetra();
    check(K::MeshVolume, mesh(m.clone()), 6., [1.5, 0.75, 0.5], 1e-12);
    for face in &mut m.triangles {
        face.swap(1, 2);
    }
    check(K::MeshVolumeCentroid, mesh(m), -6., [1.5, 0.75, 0.5], 1e-12);
}

#[test]
fn invalid_and_degenerate_meshes_never_publish_a_centroid() {
    let mut open = tetra();
    open.triangles.pop();
    assert!(solve(K::MeshVolume, &Tree::single(mesh(open)), &no).is_err());

    let mut conflict = tetra();
    conflict.triangles[0].swap(1, 2);
    assert!(solve(K::MeshVolume, &Tree::single(mesh(conflict)), &no).is_err());

    let mut flat = tetra();
    flat.vertices[3][2] = 0.;
    assert!(solve(K::MeshVolume, &Tree::single(mesh(flat)), &no).is_err());
    assert!(solve(K::MeshArea, &Tree::single(mesh(Mesh::default())), &no).is_err());

    let mut broken = triangle();
    broken.triangles[0][0] = 999;
    assert!(solve(K::MeshArea, &Tree::single(mesh(broken)), &no).is_err());
    let mut bad = triangle();
    bad.vertices[0][0] = f64::NAN;
    assert!(solve(K::MeshArea, &Tree::single(mesh(bad)), &no).is_err());
}

#[test]
fn sparse_tree_keeps_both_lanes_aligned_and_rejects_errors_atomically() {
    let mut shifted = triangle();
    for p in &mut shifted.vertices {
        p[0] += 10.;
    }
    let mut input = Tree::default();
    input.branches.insert(vec![1], vec![]);
    input
        .branches
        .insert(vec![2, 7], vec![mesh(triangle()), mesh(shifted)]);
    let result = solve(K::MeshArea, &input, &no).unwrap();
    assert!(result[0].1.branches[&vec![1]].is_empty());
    assert!(result[1].1.branches[&vec![1]].is_empty());
    assert_eq!(
        result[0].1.branches[&vec![2, 7]],
        vec![Value::Number(9.), Value::Number(9.)]
    );
    let [Value::Point(first), Value::Point(second)] = result[1].1.branches[&vec![2, 7]].as_slice()
    else {
        panic!("two points in original order required");
    };
    for (point, expected) in [(first, [2., 1., 0.]), (second, [12., 1., 0.])] {
        for (actual, expected) in point.iter().zip(expected) {
            near(*actual, expected, 1e-12);
        }
    }
    let empty = solve(K::MeshArea, &Tree::default(), &no).unwrap();
    assert!(empty.iter().all(|(_, t)| t.branches.is_empty()));
    input.branches.insert(vec![9], vec![Value::Number(1.)]);
    assert!(solve(K::MeshArea, &input, &no).is_err());
    assert!(solve(K::MeshArea, &Tree::default(), &|| true).is_err());
}

#[test]
fn planar_brep_with_offset_hole_uses_subtracted_first_moment() {
    let region = Region2 {
        outer: Loop2::polygon(&[
            Vec2::ZERO,
            Vec2::new(100., 0.),
            Vec2::new(100., 100.),
            Vec2::new(0., 100.),
        ]),
        holes: vec![Loop2::circle(Vec2::new(70., 50.), 10.).reversed()],
    };
    let input = brep(solidcraft_kernel::patch_region(&Plane::XY, &region).unwrap());
    let area = 10_000. - 100. * PI;
    let x = (10_000. * 50. - 100. * PI * 70.) / area;
    check(K::ExactArea, input.clone(), area, [x, 50., 0.], 1e-8);
    assert!(solve(K::ExactVolume, &Tree::single(input), &no).is_err());
}

#[test]
fn closed_triangular_prism_distinguishes_surface_and_volume_centroids() {
    let region = Region2 {
        outer: Loop2::polygon(&[Vec2::ZERO, Vec2::new(30., 0.), Vec2::new(0., 40.)]),
        holes: vec![],
    };
    let body = solidcraft_kernel::extrude(&Plane::XY, &[region], 0., 20.)
        .unwrap()
        .remove(0);
    let input = brep(body);
    // Two 600-area ends, three side rectangles of areas 600, 800, 1000.
    // Their surface centroid has y = 52000 / 3600, unlike the solid centroid.
    check(
        K::ExactArea,
        input.clone(),
        3600.,
        [10., 52_000. / 3600., 10.],
        1e-8,
    );
    check(K::ExactVolume, input, 12_000., [10., 40. / 3., 10.], 1e-8);
}

#[test]
fn hollow_prism_volume_subtracts_offset_hole() {
    let region = Region2 {
        outer: Loop2::polygon(&[
            Vec2::ZERO,
            Vec2::new(10., 0.),
            Vec2::new(10., 10.),
            Vec2::new(0., 10.),
        ]),
        holes: vec![
            Loop2::polygon(&[
                Vec2::new(2., 2.),
                Vec2::new(4., 2.),
                Vec2::new(4., 4.),
                Vec2::new(2., 4.),
            ])
            .reversed(),
        ],
    };
    let body = solidcraft_kernel::extrude(&Plane::XY, &[region], 0., 3.)
        .unwrap()
        .remove(0);
    let center = (100. * 5. - 4. * 3.) / 96.;
    check(
        K::ExactVolume,
        brep(body),
        288.,
        [center, center, 1.5],
        1e-8,
    );
}

#[test]
fn closed_polygon_and_open_curve_are_distinguished() {
    let mut curve = Curve {
        points: vec![
            [0., 0., 0.],
            [6., 0., 0.],
            [6., 2., 0.],
            [0., 2., 0.],
            [0., 0., 0.],
        ],
        closed: true,
        geometry: None,
    };
    check(
        K::CurveArea,
        Value::Curve(Arc::new(curve.clone())),
        12.,
        [3., 1., 0.],
        1e-8,
    );
    curve.points.reverse();
    check(
        K::CurveAreaCentroid,
        Value::Curve(Arc::new(curve.clone())),
        12.,
        [3., 1., 0.],
        1e-8,
    );
    let mut nonplanar = curve.clone();
    nonplanar.points[1][2] = 2.;
    assert!(
        solve(
            K::CurveArea,
            &Tree::single(Value::Curve(Arc::new(nonplanar))),
            &no,
        )
        .is_err()
    );
    curve.closed = false;
    curve.points.pop();
    assert!(
        solve(
            K::CurveArea,
            &Tree::single(Value::Curve(Arc::new(curve))),
            &no,
        )
        .is_err()
    );
}

#[test]
fn legacy_box_and_affine_plane_use_existing_measurements() {
    use nodes::surface_kernel::{ClosedSolid, Surface, SurfaceValue};

    let solid = Value::Solid(Arc::new(
        ClosedSolid::box_bounds([1., 2., 3.], [3., 5., 7.]).unwrap(),
    ));
    check(K::BrepArea, solid.clone(), 52., [2., 3.5, 5.], 1e-10);
    check(K::BrepVolume, solid, 24., [2., 3.5, 5.], 1e-10);
    let surface = Surface::plane(6., 4.).unwrap();
    let input = Value::Surface(Arc::new(SurfaceValue::new(surface, &no).unwrap()));
    check(K::SurfaceArea, input, 24., [0., 0., 0.], 1e-10);
}

#[test]
fn cylindrical_strip_crossing_signed_angle_cut_keeps_positive_moment_under_reversal() {
    use solidcraft_geom::Seg2;
    use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};

    let delta = 3. * FRAC_1_SQRT_2;
    let a = Vec2::new(-delta, delta);
    let b = Vec2::new(-delta, -delta);
    for (start, end) in [(a, b), (b, a)] {
        let arc = Seg2::Conic {
            a: start,
            apex: Vec2::new(-3. * SQRT_2, 0.),
            b: end,
            w: FRAC_1_SQRT_2,
        };
        let body = solidcraft_kernel::extrude_sheet(&Plane::XY, &[vec![arc]], -2., 5.).unwrap();
        let expected_area = 21. * PI / 2.;
        near(body.certified_area(&no).unwrap(), expected_area, 2e-8);
        assert!(
            body.certified_cylindrical_strip_area_centroid(&|| true)
                .is_none()
        );
        check(
            K::ExactArea,
            brep(body),
            expected_area,
            [-6. * SQRT_2 / PI, 0., 1.5],
            2e-8,
        );
    }
}
