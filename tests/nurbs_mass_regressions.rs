//! B-rep surface area and centroid against closed-form values.
use nodes::kernel_bridge as kb;
use nodes::kernel_ops as ko;
use nodes::model::{NodeKind as K, Value};
use nodes::nurbs_nodes;
use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

fn go() -> bool {
    false
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-300)
}

// Exercise the dependency-crate quadrature from the root CI, too. A
// high-degree Greville control net reproduces an affine plane exactly, even
// across nonuniform native knot spans. Its area is 5 * 12 = 60.
#[test]
fn native_degree_seven_area_keeps_analytic_value_across_knot_spans() {
    use solidcraft_geom::Vec3;
    use solidcraft_geom::bspline::NurbsSurface;
    use solidcraft_geom::mass_quadrature::surface_area;

    let degree = 7;
    let count = 10;
    let mut knots = vec![0.; degree + 1];
    knots.extend([0.125, 0.75]);
    knots.extend([1.; 8]);
    let greville: Vec<f64> = (0..count)
        .map(|i| knots[i + 1..=i + degree].iter().sum::<f64>() / degree as f64)
        .collect();
    let u = Vec3::new(3., 0., 4.);
    let v = Vec3::new(0., 12., 0.);
    let mut points = Vec::new();
    for &b in &greville {
        for &a in &greville {
            points.push(u * a + v * b);
        }
    }
    let surface = NurbsSurface::new(
        [degree; 2],
        [knots.clone(), knots],
        &points,
        &vec![1.; count * count],
    )
    .unwrap();
    let area = surface_area(&surface, 1e-9, 1e-10).unwrap();
    assert!(rel(area.area, 60.) < 1e-10, "{area:?}");
    assert_eq!(area.evaluations, 9 * 34);
}

#[test]
fn cylinder_mass_matches_closed_forms() {
    let c = kb::cylinder([1., 2., 3.], [0., 0., 1.], 10., 20., &go).unwrap();
    let m = ko::mass_properties(&c, &go).unwrap();
    assert!(rel(m.volume, PI * 100. * 20.) < 1e-3, "{m:?}");
    assert!(
        rel(m.area, 2. * PI * 100. + 2. * PI * 10. * 20.) < 1e-3,
        "{m:?}"
    );
    assert!((m.centroid[0] - 1.).abs() < 1e-3, "{m:?}");
    assert!((m.centroid[1] - 2.).abs() < 1e-3, "{m:?}");
    assert!((m.centroid[2] - 13.).abs() < 1e-3, "{m:?}");
}

#[test]
fn sphere_mass_matches_closed_forms() {
    let s = kb::sphere([5., -4., 2.], 10., &go).unwrap();
    let m = ko::mass_properties(&s, &go).unwrap();
    assert!(rel(m.volume, 4. / 3. * PI * 1000.) < 1e-3, "{m:?}");
    assert!(rel(m.area, 4. * PI * 100.) < 1e-3, "{m:?}");
    for (c, want) in m.centroid.iter().zip([5., -4., 2.]) {
        assert!((c - want).abs() < 1e-2, "{m:?}");
    }
}

#[test]
fn box_area_and_nodes() {
    let b = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &go).unwrap()));
    let area = nurbs_nodes::run(K::ExactArea, &[&b], &go).unwrap();
    let [Value::Number(a)] = area.as_slice() else {
        panic!("expected a number")
    };
    assert!(rel(*a, 2. * (200. + 300. + 600.)) < 1e-6, "{a}");
    let centroid = nurbs_nodes::run(K::ExactCentroid, &[&b], &go).unwrap();
    assert!(matches!(centroid.as_slice(), [Value::Point(p)] if p.iter().all(|v| v.is_finite())));
}

#[test]
fn curved_breps_have_exact_centroids() {
    use solidcraft_kernel::FaceSource;

    let cylinder = kb::cylinder([1., 2., 3.], [0., 0., 1.], 10., 20., &go).unwrap();
    let cap = cylinder
        .body()
        .face_sources()
        .unwrap()
        .iter()
        .position(|source| {
            matches!(
                source,
                Some(FaceSource::ExtrudeCap { .. } | FaceSource::CylinderCap { .. })
            )
        })
        .unwrap();
    let closed = Value::Brep(Arc::new(cylinder));
    assert_centroid(&closed, [1., 2., 13.]);

    let open = nurbs_nodes::run(
        K::ExactRemoveFace,
        &[&closed, &Value::Number(cap as f64)],
        &go,
    )
    .unwrap()
    .remove(0);
    // Side 400π centred at z = 13 and the remaining cap 100π at z = 3 or 23.
    let area = nurbs_nodes::run(K::ExactArea, &[&open], &go).unwrap();
    assert!(matches!(area.as_slice(), [Value::Number(a)] if rel(*a, 500. * PI) < 1e-8));
    let center = nurbs_nodes::run(K::ExactCentroid, &[&open], &go).unwrap();
    let [Value::Point(p)] = center.as_slice() else {
        panic!("expected a point");
    };
    assert!(
        (p[0] - 1.).abs() < 1e-8 && (p[1] - 2.).abs() < 1e-8,
        "{p:?}"
    );
    assert!(
        (p[2] - 11.).abs() < 1e-8 || (p[2] - 15.).abs() < 1e-8,
        "{p:?}"
    );
}

#[test]
fn open_planar_shell_centroid_weights_each_face_by_area() {
    use solidcraft_kernel::FaceSource;

    let box_brep = kb::box_solid(10.0, 20.0, 30.0, &go).unwrap();
    let bottom = box_brep
        .body()
        .face_sources()
        .unwrap()
        .iter()
        .position(|source| {
            matches!(
                source,
                Some(FaceSource::Box {
                    axis: 2,
                    high: false,
                    ..
                })
            )
        })
        .unwrap();
    let closed = Value::Brep(Arc::new(box_brep));
    assert_centroid(&closed, [0.0, 0.0, 15.0]);
    let open = nurbs_nodes::run(
        K::ExactRemoveFace,
        &[&closed, &Value::Number(bottom as f64)],
        &go,
    )
    .unwrap()
    .remove(0);
    // The 200 mm² top is at z=30; the 1800 mm² of side faces are centered at z=15.
    assert_centroid(&open, [0.0, 0.0, 16.5]);
}

#[test]
fn closed_planar_prism_keeps_its_volume_centroid() {
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2};

    let region = Region2 {
        outer: Loop2::polygon(&[Vec2::ZERO, Vec2::new(30.0, 0.0), Vec2::new(0.0, 40.0)]),
        holes: vec![],
    };
    let body = solidcraft_kernel::extrude(&Plane::XY, &[region], 0.0, 20.0)
        .unwrap()
        .remove(0);
    let input = Value::Brep(Arc::new(kb::BrepValue::new(body, &go).unwrap()));
    assert_centroid(&input, [10.0, 40.0 / 3.0, 10.0]);
}

fn assert_centroid(input: &Value, expected: [f64; 3]) {
    let result = nurbs_nodes::run(K::ExactCentroid, &[input], &go).unwrap();
    let [Value::Point(point)] = result.as_slice() else {
        panic!("expected a point");
    };
    for (actual, expected) in point.iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-9, "{point:?}");
    }
}

fn sheet_with_offset_hole() -> solidcraft_kernel::Body {
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2};

    let region = Region2 {
        outer: Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec2::new(100.0, 100.0),
            Vec2::new(0.0, 100.0),
        ]),
        holes: vec![Loop2::circle(Vec2::new(70.0, 50.0), 10.0).reversed()],
    };
    solidcraft_kernel::patch_region(&Plane::XY, &region).unwrap()
}

fn offset_hole_centroid_x() -> f64 {
    (10_000.0 * 50.0 - 100.0 * PI * 70.0) / (10_000.0 - 100.0 * PI)
}

#[test]
fn planar_sheet_with_offset_circular_hole_has_exact_centroid() {
    let input = Value::Brep(Arc::new(
        kb::BrepValue::new(sheet_with_offset_hole(), &go).unwrap(),
    ));
    assert_centroid(&input, [offset_hole_centroid_x(), 50.0, 0.0]);
}

#[test]
fn rotated_and_translated_planar_sheet_has_exact_centroid() {
    use solidcraft_geom::Vec3;

    let body = solidcraft_kernel::transform(
        &sheet_with_offset_hole(),
        Vec3::new(1_000.0, -2_000.0, 300.0),
        Vec3::ZERO,
        Vec3::Y,
        FRAC_PI_2,
    )
    .unwrap();
    let input = Value::Brep(Arc::new(kb::BrepValue::new(body, &go).unwrap()));
    assert_centroid(
        &input,
        [1_000.0, -1_950.0, 300.0 - offset_hole_centroid_x()],
    );
}

#[test]
fn semicircle_centroid_includes_the_arc_moment_about_its_center() {
    use solidcraft_geom::{Loop2, Plane, Region2, Seg2, Vec2};

    let body = solidcraft_kernel::patch_region(
        &Plane::XY,
        &Region2 {
            outer: Loop2 {
                segs: vec![
                    Seg2::Arc {
                        center: Vec2::ZERO,
                        radius: 10.0,
                        start: 0.0,
                        sweep: PI,
                    },
                    Seg2::Line {
                        a: Vec2::new(-10.0, 0.0),
                        b: Vec2::new(10.0, 0.0),
                    },
                ],
            },
            holes: vec![],
        },
    )
    .unwrap();
    let input = Value::Brep(Arc::new(kb::BrepValue::new(body, &go).unwrap()));
    assert_centroid(&input, [0.0, 40.0 / (3.0 * PI), 0.0]);
}

// Build line-bounded faces with explicit chart origins and normals.
fn planar_faces(
    origin: solidcraft_geom::Vec3,
    outlines: &[(&[[f64; 2]], solidcraft_geom::Vec3)],
) -> solidcraft_kernel::Body {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{PlanarBodyCoedge, PlanarBodyEdge, PlanarBodyFace, PlanarBodyInput};

    let mut input = PlanarBodyInput {
        vertices: vec![],
        edges: vec![],
        faces: vec![],
        closed: false,
    };
    for &(points, normal) in outlines {
        let offset = input.vertices.len();
        input
            .vertices
            .extend(points.iter().map(|&[x, y]| Vec3::new(x, y, 0.0)));
        let mut boundary = Vec::new();
        for i in 0..points.len() {
            boundary.push(PlanarBodyCoedge {
                edge: input.edges.len(),
                forward: true,
            });
            input.edges.push(PlanarBodyEdge {
                start: offset + i,
                end: offset + (i + 1) % points.len(),
            });
        }
        input.faces.push(PlanarBodyFace {
            origin,
            normal,
            loops: vec![boundary],
        });
    }
    input.into_body().unwrap()
}

#[test]
fn distant_triangle_keeps_its_centroid_with_a_faraway_carrier_origin() {
    use solidcraft_geom::Vec3;

    let (x, y) = (1_000_000.0, -800_000.0);
    let (width, height) = (13.13, 7.37);
    let origin = Vec3::new(-x, -y, 0.0);
    let body = planar_faces(
        origin,
        &[(&[[x, y], [x + width, y], [x, y + height]], Vec3::Z)],
    );
    assert_eq!(body.planar_face(0).unwrap().origin, origin);
    let centroid = body.certified_planar_area_centroid(&go).unwrap();
    let expected = Vec3::new(x + width / 3.0, y + height / 3.0, 0.0);
    assert!(
        centroid.dist(expected) < 1e-9,
        "{centroid:?} vs {expected:?}"
    );
}

#[test]
fn coplanar_faces_with_opposite_orientation_have_positive_area_weights() {
    use solidcraft_geom::Vec3;

    let body = planar_faces(
        Vec3::ZERO,
        &[
            (&[[0., 0.], [20., 0.], [20., 10.], [0., 10.]], Vec3::Z),
            (&[[20., 0.], [20., 10.], [30., 10.], [30., 0.]], -Vec3::Z),
        ],
    );
    let centroid = body.certified_planar_area_centroid(&go).unwrap();
    // Areas 200 and 100 mm²; centroid positions x=10 and x=25.
    let expected = Vec3::new(15.0, 5.0, 0.0);
    assert!(
        centroid.dist(expected) < 1e-9,
        "{centroid:?} vs {expected:?}"
    );
}

#[test]
fn clockwise_major_sector_has_its_centroid_along_the_bisector() {
    use solidcraft_geom::brep::Surface;
    use solidcraft_geom::{Plane, Seg2, Vec3};
    use solidcraft_kernel::{nodes_topology, step_import};

    // The curve's -Z axis runs clockwise from +X to +Y on the +Z carrier.
    // A generic FACE_BOUND preserves that winding on import.
    let imported = step_import(
        "ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''),'2;1');
FILE_NAME('clockwise-sector','',(''),(''),'','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=CARTESIAN_POINT('',(10.,0.,0.));
#3=CARTESIAN_POINT('',(0.,10.,0.));
#4=VERTEX_POINT('',#1);
#5=VERTEX_POINT('',#2);
#6=VERTEX_POINT('',#3);
#7=DIRECTION('',(1.,0.,0.));
#8=DIRECTION('',(0.,0.,1.));
#9=DIRECTION('',(0.,0.,-1.));
#10=DIRECTION('',(0.,-1.,0.));
#11=AXIS2_PLACEMENT_3D('',#1,#9,#7);
#12=CIRCLE('',#11,10.);
#13=VECTOR('',#10,1.);
#14=VECTOR('',#7,1.);
#15=LINE('',#3,#13);
#16=LINE('',#1,#14);
#17=EDGE_CURVE('',#5,#6,#12,.T.);
#18=EDGE_CURVE('',#6,#4,#15,.T.);
#19=EDGE_CURVE('',#4,#5,#16,.T.);
#20=ORIENTED_EDGE('',*,*,#17,.T.);
#21=ORIENTED_EDGE('',*,*,#18,.T.);
#22=ORIENTED_EDGE('',*,*,#19,.T.);
#23=EDGE_LOOP('',(#20,#21,#22));
#24=FACE_BOUND('',#23,.T.);
#25=AXIS2_PLACEMENT_3D('',#1,#8,#7);
#26=PLANE('',#25);
#27=ADVANCED_FACE('',(#24),#26,.T.);
#28=OPEN_SHELL('',(#27));
#29=SHELL_BASED_SURFACE_MODEL('clockwise sector',(#28));
#30=MANIFOLD_SURFACE_SHAPE_REPRESENTATION('',(#29),$);
ENDSEC;
END-ISO-10303-21;",
    )
    .unwrap();
    let body = &imported.bodies[0].body;
    let edges = nodes_topology::face_edges(body, 0).unwrap();
    assert!(
        body.planar_edges(&Plane::XY, &edges)
            .iter()
            .flatten()
            .flatten()
            .any(|seg| matches!(seg, Seg2::Arc { sweep, .. } if *sweep < -PI))
    );
    // Verify the carrier used to certify the raw wire still points up.
    let (topology, _) = body.inspection_topology().unwrap();
    let Surface::PlaneThrough {
        origin,
        u_point,
        v_point,
    } = topology.shells[0].faces[0].surface
    else {
        panic!("expected the authored plane");
    };
    let u = Vec3::from(u_point) - Vec3::from(origin);
    let v = Vec3::from(v_point) - Vec3::from(origin);
    assert!(u.cross(v).dot(Vec3::Z) > 0.0);

    let alpha = 3.0 * PI / 4.0;
    let distance = 2.0 * 10.0 * alpha.sin() / (3.0 * alpha);
    let component = -distance / 2.0_f64.sqrt();
    let expected = Vec3::new(component, component, 0.0);
    let centroid = body.certified_planar_area_centroid(&go).unwrap();
    assert!(
        centroid.dist(expected) < 1e-9,
        "{centroid:?} vs {expected:?}"
    );
}

#[test]
fn exact_centroid_observes_cancellation_during_planar_validation() {
    use std::cell::Cell;

    let body = sheet_with_offset_hole();
    let calls = Cell::new(0);
    // The probe is true once inside certification and false on any later check.
    let stop_once = || {
        calls.set(calls.get() + 1);
        calls.get() == 16
    };
    assert_eq!(body.certified_planar_area_centroid(&stop_once), None);
    assert_eq!(calls.get(), 16);

    let input = Value::Brep(Arc::new(kb::BrepValue::new(body, &go).unwrap()));
    calls.set(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 16
    };
    let error = nurbs_nodes::run(K::ExactCentroid, &[&input], &stop).unwrap_err();
    assert!(error.contains("停止"), "{error}");
}

#[test]
fn planar_sheet_with_circular_hole_has_exact_area() {
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2};

    let square = Loop2::polygon(&[
        Vec2::new(0.0, 0.0),
        Vec2::new(100.0, 0.0),
        Vec2::new(100.0, 100.0),
        Vec2::new(0.0, 100.0),
    ]);
    let region = Region2 {
        outer: square,
        holes: vec![Loop2::circle(Vec2::new(50.0, 50.0), 10.0).reversed()],
    };
    let body = solidcraft_kernel::patch_region(&Plane::XY, &region).unwrap();
    let brep = kb::BrepValue::new(body, &go).unwrap();
    let approximated = ko::mass_properties(&brep, &go).unwrap().area;
    let input = Value::Brep(Arc::new(brep));

    let out = nurbs_nodes::run(K::ExactArea, &[&input], &go).unwrap();
    let [Value::Number(area)] = out.as_slice() else {
        panic!("expected a number")
    };
    let expected = 10_000.0 - 100.0 * PI;
    assert!(
        (area - expected).abs() < 1e-9,
        "area {area} != {expected} (difference {}, tessellated fallback {approximated})",
        (area - expected).abs()
    );
}

#[test]
fn translated_planar_sheet_with_two_holes_stays_exact() {
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};

    let square = Loop2::polygon(&[
        Vec2::new(0.0, 0.0),
        Vec2::new(100.0, 0.0),
        Vec2::new(100.0, 100.0),
        Vec2::new(0.0, 100.0),
    ]);
    let region = Region2 {
        outer: square,
        holes: vec![
            Loop2::circle(Vec2::new(25.0, 25.0), 5.0).reversed(),
            Loop2::circle(Vec2::new(75.0, 25.0), 3.0).reversed(),
        ],
    };
    let sheet = solidcraft_kernel::patch_region(&Plane::XY.offset(7.0), &region).unwrap();
    let moved = solidcraft_kernel::transform(
        &sheet,
        Vec3::new(1_000.0, -2_000.0, 300.0),
        Vec3::ZERO,
        Vec3::new(1.0, 2.0, 3.0),
        0.7,
    )
    .unwrap();
    let brep = kb::BrepValue::new(moved, &go).unwrap();
    let input = Value::Brep(Arc::new(brep));

    let out = nurbs_nodes::run(K::ExactArea, &[&input], &go).unwrap();
    let [Value::Number(area)] = out.as_slice() else {
        panic!("expected a number")
    };
    let expected = 10_000.0 - 25.0 * PI - 9.0 * PI;
    assert!(
        (area - expected).abs() < 1e-9,
        "area {area} != {expected} (difference {})",
        (area - expected).abs()
    );
}

#[test]
fn far_translated_planar_sheet_with_circle_stays_exact() {
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};

    let region = Region2 {
        outer: Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec2::new(100.0, 100.0),
            Vec2::new(0.0, 100.0),
        ]),
        holes: vec![Loop2::circle(Vec2::new(50.0, 50.0), 10.0).reversed()],
    };
    let sheet = solidcraft_kernel::patch_region(&Plane::XY, &region).unwrap();
    let moved = solidcraft_kernel::transform(
        &sheet,
        Vec3::new(1_000_000.0, -2_000_000.0, 300_000.0),
        Vec3::ZERO,
        Vec3::Z,
        0.0,
    )
    .unwrap();
    // The production node first builds its display mesh, which this existing open sheet cannot
    // do at this distance (see the limitation in the PR). The certificate itself is local-plane
    // based, so test it directly without expanding this change into display-mesh I/O.
    let area = moved
        .certified_planar_area(&go)
        .expect("far-translated native sheet");
    let expected = 10_000.0 - 100.0 * PI;
    assert!(
        (area - expected).abs() < 1e-9,
        "far-translated area {area} != {expected} (difference {})",
        (area - expected).abs()
    );
}

#[test]
fn free_form_planar_trim_has_exact_area_and_centroid() {
    use solidcraft_geom::{Loop2, Plane, Region2, Seg2, Vec2};

    let region = Region2 {
        outer: Loop2 {
            segs: vec![
                Seg2::Line {
                    a: Vec2::new(0.0, 0.0),
                    b: Vec2::new(100.0, 0.0),
                },
                Seg2::Cubic {
                    p0: Vec2::new(100.0, 0.0),
                    p1: Vec2::new(140.0, 30.0),
                    p2: Vec2::new(140.0, 70.0),
                    p3: Vec2::new(100.0, 100.0),
                },
                Seg2::Line {
                    a: Vec2::new(100.0, 100.0),
                    b: Vec2::new(0.0, 0.0),
                },
            ],
        },
        holes: vec![],
    };
    let body = solidcraft_kernel::patch_region(&Plane::XY, &region).unwrap();
    let brep = kb::BrepValue::new(body, &go).unwrap();
    // Triangle (area 5000) plus the Bezier bulge (area 2040), integrated in closed form.
    let [Value::Number(area)] = [measured(K::ExactArea, &brep)] else {
        panic!("expected a number")
    };
    assert!(rel(area, 7040.) < 1e-8, "{area}");
    let [Value::Point(center)] = [measured(K::ExactCentroid, &brep)] else {
        panic!("expected a point")
    };
    let moment = [
        5000. * 200. / 3. + 180_000. + 45_600. + 432_000. / 140.,
        5000. * 100. / 3. + 102_000.,
    ];
    assert!(rel(center[0], moment[0] / 7040.) < 1e-8, "{center:?}");
    assert!(rel(center[1], moment[1] / 7040.) < 1e-8, "{center:?}");
    assert!(center[2].abs() < 1e-8, "{center:?}");
}

#[test]
fn disconnected_planar_hole_keeps_the_measured_area() {
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2};

    let region = Region2 {
        outer: Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec2::new(100.0, 100.0),
            Vec2::new(0.0, 100.0),
        ]),
        holes: vec![Loop2::polygon(&[
            Vec2::new(120.0, 0.0),
            Vec2::new(130.0, 0.0),
            Vec2::new(130.0, 10.0),
            Vec2::new(120.0, 10.0),
        ])],
    };
    let body = solidcraft_kernel::patch_region(&Plane::XY, &region).unwrap();
    let brep = kb::BrepValue::new(body, &go).unwrap();
    let approximated = ko::mass_properties(&brep, &go).unwrap().area;
    let input = Value::Brep(Arc::new(brep));

    let out = nurbs_nodes::run(K::ExactArea, &[&input], &go).unwrap();
    let [Value::Number(area)] = out.as_slice() else {
        panic!("expected a number")
    };
    assert_eq!(
        *area, approximated,
        "a disconnected second loop must keep the measured area"
    );
    assert!(nurbs_nodes::run(K::ExactCentroid, &[&input], &go).is_err());
}

#[test]
fn large_scale_near_line_free_form_is_not_certified_as_straight() {
    use solidcraft_geom::{Loop2, Plane, Region2, Seg2, Vec2};

    let extent = 1_000_000.0;
    let bow = 0.01;
    let region = Region2 {
        outer: Loop2 {
            segs: vec![
                Seg2::Line {
                    a: Vec2::new(0.0, 0.0),
                    b: Vec2::new(extent, 0.0),
                },
                Seg2::Cubic {
                    p0: Vec2::new(extent, 0.0),
                    p1: Vec2::new(extent + bow, extent / 3.0),
                    p2: Vec2::new(extent + bow, 2.0 * extent / 3.0),
                    p3: Vec2::new(extent, extent),
                },
                Seg2::Line {
                    a: Vec2::new(extent, extent),
                    b: Vec2::new(0.0, 0.0),
                },
            ],
        },
        holes: vec![],
    };
    let body = solidcraft_kernel::patch_region(&Plane::XY, &region).unwrap();
    let indices = solidcraft_kernel::nodes_topology::face_edges(&body, 0).unwrap();
    let body_scale = body.planar_edges(&Plane::XY, &indices);
    assert!(
        matches!(body_scale.get(1), Some(Some(segs)) if matches!(segs.as_slice(), [Seg2::Line { .. }])),
        "the body-scale projection should show the old false line: {body_scale:?}"
    );
    assert_eq!(
        body.certified_planar_area(&go),
        None,
        "a bowed free-form edge at body scale must not be certified as straight"
    );
    let brep = kb::BrepValue::new(body, &go).unwrap();
    // The bow adds bow * extent / 2 to the triangle; a straightened edge would lose it.
    let [Value::Number(area)] = [measured(K::ExactArea, &brep)] else {
        panic!("expected a number")
    };
    let expected = extent * extent / 2.0 + bow * extent / 2.0;
    assert!((area - expected).abs() < 100.0, "{area} != {expected}");
}

#[test]
fn exact_area_honours_cancellation() {
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2};

    let region = Region2 {
        outer: Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, 10.0),
        ]),
        holes: vec![],
    };
    let body = solidcraft_kernel::patch_region(&Plane::XY, &region).unwrap();
    let input = Value::Brep(Arc::new(kb::BrepValue::new(body, &go).unwrap()));
    match nurbs_nodes::run(K::ExactArea, &[&input], &|| true) {
        Err(error) => assert!(error.contains("停止"), "{error}"),
        Ok(value) => panic!("cancelled ExactArea returned {value:?}"),
    }
}

#[test]
fn nodes_are_registered_and_serialise_by_snake_case_name() {
    for (kind, name) in [
        (K::ExactArea, "exact_area"),
        (K::ExactCentroid, "exact_centroid"),
    ] {
        assert!(K::all().contains(&kind));
        assert!(nurbs_nodes::is_kind(kind));
        let text = serde_json::to_string(&kind).unwrap();
        assert_eq!(text, format!("\"{name}\""));
        assert_eq!(serde_json::from_str::<K>(&text).unwrap(), kind);
    }
    let m = ko::mass_properties(&kb::box_solid(1., 1., 1., &go).unwrap(), &|| true);
    assert!(m.is_err());
}

/// Regression tests moved from profile_local_centroid.rs.
mod profile_local_centroid {
    // A distant sketch coordinate origin must not move tiny region centroids or flip a revolve.
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
    use solidcraft_kernel::canonical_revolve_axis;

    fn rect(base: Vec2, w: f64, h: f64) -> Loop2 {
        Loop2::polygon(&[
            base,
            base + Vec2::new(w, 0.0),
            base + Vec2::new(w, h),
            base + Vec2::new(0.0, h),
        ])
    }

    #[test]
    fn small_rectangular_loop_centroid_is_not_a_world_scale_moment() {
        for base in [
            Vec2::ZERO,
            Vec2::new(950272.0, 950272.0),
            Vec2::new(-950272.0, -950272.0),
        ] {
            let lp = rect(base, 6.0 / 1024.0, 11.0 / 1024.0);
            let expected = base + Vec2::new(3.0 / 1024.0, 5.5 / 1024.0);
            let c = lp.centroid();
            assert!(
                c.dist(expected) < 3e-10,
                "base {base:?}: {c:?} instead of {expected:?}"
            );
            assert!(lp.reversed().centroid().dist(expected) < 3e-10);
        }
    }

    #[test]
    fn locally_small_profile_keeps_revolve_direction_after_rebasing_sketch() {
        for base in [Vec2::ZERO, Vec2::new(950272.0, 950272.0)] {
            let region = Region2 {
                outer: rect(base, 6.0 / 1024.0, 11.0 / 1024.0),
                holes: vec![],
            };
            let plane = Plane {
                origin: Vec3::new(-base.x, -base.y, 0.0),
                ..Plane::XY
            };
            let axis = canonical_revolve_axis(
                &plane,
                &region,
                base + Vec2::new(-0.125, 0.0),
                Vec2::new(0.0, 1.0),
            )
            .expect("valid outside axis");
            assert_eq!(
                axis,
                -Vec3::Y,
                "plane must send the same physical profile in +Z: base {base:?}"
            );
        }
    }

    #[test]
    fn asymmetric_void_has_the_same_weighted_center_after_translation() {
        let outer_area = 0.125 * 0.25;
        let inner_area = 0.0625 * 0.03125;
        let expected_local = (Vec2::new(0.0625, 0.125) * outer_area
            - Vec2::new(0.078125, 0.21875) * inner_area)
            / (outer_area - inner_area);
        for base in [Vec2::ZERO, Vec2::new(950272.0, -950272.0)] {
            let region = Region2 {
                outer: rect(base, 0.125, 0.25),
                holes: vec![rect(base + Vec2::new(0.046875, 0.203125), 0.0625, 0.03125).reversed()],
            };
            let c = region.centroid();
            assert!(
                c.dist(base + expected_local) < 3e-10,
                "{c:?} expected {:?}",
                base + expected_local
            );
        }
    }

    #[test]
    fn partial_revolve_stays_on_the_same_physical_side_after_rebasing() {
        let rounded = |base: Vec2| {
            let region = Region2 {
                outer: rect(base, 6.0 / 1024.0, 11.0 / 1024.0),
                holes: vec![],
            };
            let plane = Plane {
                origin: Vec3::new(-base.x, -base.y, 0.0),
                ..Plane::XY
            };
            let body = solidcraft_kernel::revolve(
                &plane,
                &[region],
                base + Vec2::new(-0.125, 0.0),
                Vec2::new(0.0, 1.0),
                0.6,
            )
            .unwrap();
            body[0].outline_bounds()
        };
        let at_origin = rounded(Vec2::ZERO);
        let rebased = rounded(Vec2::new(950_272.0, 950_272.0));
        assert!(at_origin.max.z > 0.07 && at_origin.min.z.abs() < 1e-12);
        assert!(
            rebased.min.dist(at_origin.min) < 1e-12 && rebased.max.dist(at_origin.max) < 1e-12,
            "{rebased:?} versus {at_origin:?}"
        );
    }
}

mod separated_closed_shells {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{BoolOp, boolean, box_solid, measure_mass, transform};

    #[test]
    fn distant_closed_shells_preserve_volume_and_first_moment() {
        let size = 0.125;
        let axis = Vec3::new(1.0, 2.0, 3.0);
        for distance in [10.0, 1e5, 1e6] {
            let w = Vec3::new(distance, distance, -distance);
            let source = box_solid(Vec3::ZERO, Vec3::new(size, 2.0 * size, 4.0 * size)).unwrap();
            let a = transform(&source, w, Vec3::ZERO, axis, 0.637).unwrap();
            let b = transform(&source, -w, Vec3::ZERO, axis, -0.389).unwrap();
            let joined = boolean(&a, &b, BoolOp::Union).unwrap().unwrap();
            assert_eq!(joined.shell_count(), 2);
            let (ma, mb) = (measure_mass(&a).unwrap(), measure_mass(&b).unwrap());
            let mm = measure_mass(&joined).unwrap();
            let v = ma.volume + mb.volume;
            assert!(
                (mm.volume - 0.03125).abs() < 1e-9,
                "distance {distance}: {}",
                mm.volume
            );
            assert!((mm.volume - v).abs() < 1e-12);
            assert!((mm.area - 0.875).abs() < 1e-9);
            let centroid = (ma.centroid * ma.volume + mb.centroid * mb.volume) / v;
            assert!(
                (mm.centroid - centroid).len() < 1e-7,
                "distance {distance}: {:?} vs {centroid:?}",
                mm.centroid
            );
        }
    }

    #[test]
    fn closed_cavity_remains_a_negative_signed_shell() {
        let outer = box_solid(Vec3::new(-5.0, -6.0, -7.0), Vec3::new(5.0, 6.0, 7.0)).unwrap();
        let inner = box_solid(Vec3::new(1.0, -2.0, -3.0), Vec3::new(3.0, 2.0, 3.0)).unwrap();
        let hollow = boolean(&outer, &inner, BoolOp::Cut).unwrap().unwrap();
        assert_eq!(hollow.shell_count(), 2);
        for offset in [Vec3::ZERO, Vec3::new(1e6, -1e6, 1e6)] {
            let b = transform(&hollow, offset, Vec3::ZERO, Vec3::Z, 0.0).unwrap();
            let m = measure_mass(&b).unwrap();
            assert!((m.volume - 1632.0).abs() < 1e-7);
            assert!((m.area - 944.0).abs() < 1e-7);
            let want = offset + Vec3::new(-96.0 / 1632.0, 0.0, 0.0);
            assert!(
                (m.centroid - want).len() < 1e-8,
                "{:?} vs {want:?}",
                m.centroid
            );
        }
    }
}

/// Imported or malformed planar face topology must not borrow the first wire as the outer loop
/// and subtract every other loop as a hole.
mod planar_area_validity {
    use super::*;
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2};

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Loop2 {
        Loop2::polygon(&[
            Vec2::new(x0, y0),
            Vec2::new(x1, y0),
            Vec2::new(x1, y1),
            Vec2::new(x0, y1),
        ])
    }

    fn certified(region: &Region2) -> Option<f64> {
        let body = solidcraft_kernel::patch_region(&Plane::XY, region).unwrap();
        body.certified_planar_area(&go)
    }

    #[test]
    fn a_valid_square_with_a_hole_is_certified() {
        let region = Region2 {
            outer: square(0., 0., 100., 100.),
            holes: vec![square(30., 30., 70., 70.).reversed()],
        };
        let area = certified(&region).expect("valid region");
        assert!((area - 8_400.0).abs() < 1e-9, "{area}");
    }

    #[test]
    fn many_separated_circular_holes_stay_certified() {
        let holes = (0..10)
            .map(|i| {
                let x = 20.0 + (i % 5) as f64 * 40.0;
                let y = if i < 5 { 50.0 } else { 150.0 };
                Loop2::circle(Vec2::new(x, y), 5.0).reversed()
            })
            .collect();
        let region = Region2 {
            outer: square(0., 0., 200., 200.),
            holes,
        };
        let area = certified(&region).expect("ten separated holes");
        let expected = 40_000.0 - 10.0 * std::f64::consts::PI * 25.0;
        assert!((area - expected).abs() < 1e-9, "{area} != {expected}");
    }

    #[test]
    fn a_simple_triangle_is_certified() {
        let region = Region2 {
            outer: Loop2::polygon(&[Vec2::new(0., 0.), Vec2::new(100., 0.), Vec2::new(0., 100.)]),
            holes: vec![],
        };
        let area = certified(&region).expect("valid triangle");
        assert!((area - 5_000.0).abs() < 1e-9, "{area}");
    }

    #[test]
    fn a_disconnected_second_outline_is_not_certified() {
        let region = Region2 {
            outer: square(0., 0., 20., 20.),
            holes: vec![square(30., 0., 40., 10.).reversed()],
        };
        assert_eq!(certified(&region), None);
    }

    #[test]
    fn a_self_intersecting_outer_outline_is_not_certified() {
        let region = Region2 {
            outer: Loop2::polygon(&[
                Vec2::new(0.0, 10.0),
                Vec2::new(-5.878, -8.090),
                Vec2::new(9.510, 3.090),
                Vec2::new(-9.510, 3.090),
                Vec2::new(5.878, -8.090),
            ]),
            holes: vec![],
        };
        assert_eq!(certified(&region), None);
    }

    #[test]
    fn a_hole_crossing_the_outer_outline_is_not_certified() {
        let region = Region2 {
            outer: square(0., 0., 100., 100.),
            holes: vec![square(90., 40., 110., 60.).reversed()],
        };
        assert_eq!(certified(&region), None);
    }

    #[test]
    fn nested_holes_are_not_certified() {
        let region = Region2 {
            outer: square(0., 0., 100., 100.),
            holes: vec![
                square(10., 10., 90., 90.).reversed(),
                square(20., 20., 40., 40.).reversed(),
            ],
        };
        assert_eq!(certified(&region), None);
    }

    #[test]
    fn a_hole_enclosing_the_outer_outline_is_not_certified() {
        let region = Region2 {
            outer: square(40., 40., 60., 60.),
            holes: vec![square(0., 0., 100., 100.).reversed()],
        };
        assert_eq!(certified(&region), None);
    }

    #[test]
    fn cancellation_is_observed_during_validation() {
        use std::cell::Cell;

        let region = Region2 {
            outer: square(0., 0., 100., 100.),
            holes: vec![],
        };
        let body = solidcraft_kernel::patch_region(&Plane::XY, &region).unwrap();
        let calls = Cell::new(0usize);
        let stop = || {
            let next = calls.get() + 1;
            calls.set(next);
            next > 7
        };
        assert_eq!(body.certified_planar_area(&stop), None);
        assert!(
            calls.get() >= 8,
            "validation loops must observe cancellation (calls {})",
            calls.get()
        );
    }

    #[test]
    fn a_closed_box_is_certified() {
        let body = kb::box_solid(10., 20., 30., &go).unwrap();
        let area = body.body().certified_planar_area(&go).expect("closed box");
        assert!((area - 2_200.0).abs() < 1e-9, "{area}");
    }
}

#[test]
fn closed_native_shells_never_report_an_area_centroid_when_preview_welds_them() {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{box_solid, join_apart};

    let gap = 2_f64.powi(-22);
    let a = box_solid(Vec3::ZERO, Vec3::new(2., 2., 2.)).unwrap();
    let b = box_solid(
        Vec3::new(2. + gap, 2. + gap, 0.),
        Vec3::new(3. + gap, 3. + gap, 2.),
    )
    .unwrap();
    let native = join_apart(&[a, b]).unwrap().unwrap();
    let brep = kb::BrepValue::new(native, &go).unwrap();
    assert!(brep.native_is_closed());
    assert!(!brep.mesh_is_watertight());
    assert!(brep.body().certified_planar_area_centroid(&go).is_some());
    let input = Value::Brep(Arc::new(brep));
    let error = nurbs_nodes::run(K::ExactCentroid, &[&input], &go).unwrap_err();
    assert!(error.contains("体積重心"), "{error}");
}

// Trimmed-face quadrature against closed forms. Every value goes through the kernel's own
// faces and edge curves, and the nodes must report it as exact.
fn measured(kind: K, b: &kb::BrepValue) -> Value {
    let input = Value::Brep(Arc::new(b.clone()));
    let out = nurbs_nodes::run(kind, &[&input], &go).unwrap().remove(0);
    assert_eq!(ko::measurement_note(&out), None, "{kind:?} is approximate");
    out
}

fn check_solid(name: &str, b: &kb::BrepValue, area: f64, volume: f64) {
    let exact = b.body().quadrature_mass(&go);
    let exact = exact.unwrap_or_else(|why| panic!("{name}: {why}"));
    let [Value::Number(a), Value::Number(v)] =
        [measured(K::ExactArea, b), measured(K::ExactVolume, b)]
    else {
        panic!("{name}: expected numbers")
    };
    println!(
        "{name}: area {:.2e} volume {:.2e} deviation {:.2e}",
        rel(a, area),
        rel(v, volume),
        exact.deviation
    );
    assert!(rel(a, area) <= 1e-8, "{name}: area {a} != {area}");
    assert!(rel(v, volume) <= 1e-8, "{name}: volume {v} != {volume}");
}

#[test]
fn quadrature_sphere_cylinder_torus_and_cone() {
    let s = kb::sphere([0.; 3], 5., &go).unwrap();
    check_solid("sphere", &s, 100. * PI, 500. / 3. * PI);
    let c = kb::cylinder([1., 2., 3.], [0., 0., 1.], 10., 20., &go).unwrap();
    check_solid("cylinder", &c, 600. * PI, 2000. * PI);
    let t = kb::torus(10., 3., &go).unwrap();
    check_solid("torus", &t, 1184.352528130723, 1776.5287921960846);

    use solidcraft_geom::{Loop2, Plane, Region2, Vec2};
    let profile = Region2 {
        outer: Loop2::polygon(&[
            Vec2::ZERO,
            Vec2::new(5., 0.),
            Vec2::new(2., 7.),
            Vec2::new(0., 7.),
        ]),
        holes: vec![],
    };
    let body = solidcraft_kernel::revolve(
        &Plane::XZ,
        &[profile],
        Vec2::ZERO,
        Vec2::Y,
        std::f64::consts::TAU,
    )
    .unwrap()
    .remove(0);
    let frustum = kb::BrepValue::new(body, &go).unwrap();
    let slant = 58_f64.sqrt();
    check_solid(
        "cone frustum",
        &frustum,
        PI * (7. * slant + 29.),
        PI * 7. * 39. / 3.,
    );
}

#[test]
fn quadrature_sphere_cap_and_hemisphere_centroid() {
    use solidcraft_geom::{Plane, Vec3};
    let sphere = kb::sphere([0.; 3], 5., &go).unwrap();
    for h in [2., 5.] {
        let plane = Plane::from_normal(Vec3::new(0., 0., 5. - h), Vec3::Z).unwrap();
        let cap = solidcraft_kernel::split_by_plane(sphere.body(), &plane)
            .unwrap()
            .into_iter()
            .map(|b| kb::BrepValue::new(b, &go).unwrap())
            .find(|b| ko::mass_properties(b, &go).unwrap().centroid[2] > 5. - h)
            .expect("the part above the plane");
        let a = (25. - (5. - h) * (5. - h)).sqrt();
        check_solid(
            "cap",
            &cap,
            2. * PI * 5. * h + PI * a * a,
            PI * h * h * (15. - h) / 3.,
        );
        if h == 5. {
            let Value::Point(c) = measured(K::ExactCentroid, &cap) else {
                panic!("expected a point")
            };
            assert!((c[2] / (3. * 5. / 8.) - 1.).abs() <= 1e-8, "{c:?}");
            assert!(c[0].abs() <= 1e-8 && c[1].abs() <= 1e-8, "{c:?}");
        }
    }
}

#[test]
fn quadrature_box_with_a_cylindrical_through_hole() {
    let block = kb::box_solid(20., 20., 10., &go).unwrap();
    let drill = kb::cylinder([0., 0., -5.], [0., 0., 1.], 3., 20., &go).unwrap();
    let holed = kb::boolean(&block, &drill, kb::Bool::Difference, &go).unwrap();
    check_solid(
        "box with hole",
        &holed,
        2. * (400. - 9. * PI) + 800. + 60. * PI,
        4000. - 90. * PI,
    );
}

// The reference values come from an independent smooth 60-point Gauss-Legendre integral.
#[test]
fn quadrature_cylinder_with_a_round_hole_through_its_side() {
    let body = kb::cylinder([0.; 3], [0., 0., 1.], 10., 20., &go).unwrap();
    let drill = kb::cylinder([-15., 0., 10.], [1., 0., 0.], 3., 30., &go).unwrap();
    let holed = kb::boolean(&body, &drill, kb::Bool::Difference, &go).unwrap();
    check_solid(
        "cylinder with side hole",
        &holed,
        600. * PI - 57.20737662918592 + 368.3600315815798,
        2000. * PI - 559.0512870121996,
    );
}

#[test]
fn quadrature_keeps_accuracy_far_from_the_origin_and_at_other_scales() {
    // Far from the origin, but the whole shape (not only its centre) must stay inside the
    // kernel's ±1e6 mm coordinate envelope, which every tessellated vertex is checked against.
    let far = kb::sphere([1e6 - 10., 10. - 1e6, 1e6 - 10.], 5., &go).unwrap();
    check_solid("far sphere", &far, 100. * PI, 500. / 3. * PI);
    for r in [1e-2, 1e4] {
        let s = kb::sphere([0.; 3], r, &go).unwrap();
        check_solid(
            "scaled sphere",
            &s,
            4. * PI * r * r,
            4. / 3. * PI * r * r * r,
        );
    }
}

#[test]
fn quadrature_refuses_instead_of_guessing_when_cancelled() {
    let s = kb::sphere([0.; 3], 5., &go).unwrap();
    assert!(s.body().quadrature_mass(&|| true).is_err());
}

#[test]
fn zz_quadrature_trace() {
    use solidcraft_geom::{Plane, Vec3};
    let sphere = kb::sphere([0.; 3], 5., &go).unwrap();
    let plane = Plane::from_normal(Vec3::new(0., 0., 3.), Vec3::Z).unwrap();
    let parts = solidcraft_kernel::split_by_plane(sphere.body(), &plane).unwrap();
    for (i, part) in parts.iter().enumerate() {
        let brep = kb::BrepValue::new(part.clone(), &go).unwrap();
        let measured = ko::mass_properties(&brep, &go).map(|m| (m.area, m.volume));
        eprintln!("=== cap part {i}: tessellated {measured:?}");
        solidcraft_geom::green_mass::set_trace(true);
        let quad = part
            .quadrature_mass(&go)
            .map(|m| (m.area, m.volume, m.estimated_error, m.deviation));
        solidcraft_geom::green_mass::set_trace(false);
        eprintln!("=== cap part {i}: quadrature {quad:?}");
    }

    let body = kb::cylinder([0.; 3], [0., 0., 1.], 10., 20., &go).unwrap();
    let drill = kb::cylinder([-15., 0., 10.], [1., 0., 0.], 3., 30., &go).unwrap();
    let holed = kb::boolean(&body, &drill, kb::Bool::Difference, &go).unwrap();
    eprintln!(
        "=== side hole: tessellated {:?}",
        ko::mass_properties(&holed, &go).map(|m| (m.area, m.volume))
    );
    solidcraft_geom::green_mass::set_trace(true);
    let quad = holed
        .body()
        .quadrature_mass(&go)
        .map(|m| (m.area, m.volume, m.estimated_error, m.deviation));
    solidcraft_geom::green_mass::set_trace(false);
    eprintln!("=== side hole: quadrature {quad:?}");

    let far = kb::sphere([1e6 - 10., 10. - 1e6, 1e6 - 10.], 5., &go).unwrap();
    eprintln!(
        "=== far: tessellated {:?}",
        ko::mass_properties(&far, &go).map(|m| (m.area, m.volume))
    );
    solidcraft_geom::green_mass::set_trace(true);
    let quad = far
        .body()
        .quadrature_mass(&go)
        .map(|m| (m.area, m.volume, m.estimated_error, m.deviation));
    solidcraft_geom::green_mass::set_trace(false);
    eprintln!("=== far: quadrature {quad:?}");

    for r in [1e-2, 1e4] {
        let s = kb::sphere([0.; 3], r, &go).unwrap();
        eprintln!(
            "=== scaled {r:e}: tessellated {:?}",
            ko::mass_properties(&s, &go).map(|m| (m.area, m.volume))
        );
        solidcraft_geom::green_mass::set_trace(true);
        let quad = s
            .body()
            .quadrature_mass(&go)
            .map(|m| (m.area, m.volume, m.estimated_error, m.deviation));
        solidcraft_geom::green_mass::set_trace(false);
        eprintln!(
            "=== scaled {r:e}: quadrature {quad:?} expected {:?}",
            (4. * PI * r * r, 4. / 3. * PI * r * r * r)
        );
    }
    panic!("trace complete");
}
