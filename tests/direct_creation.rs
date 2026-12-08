use nodes::curve_geometry::{Point3, norm, sub};
use nodes::direct_creation::{Axes, CreateRequest, LoftMode, SurfaceNet};
use nodes::kernel_bridge as kb;
use nodes::kernel_ops;
use nodes::model::{Curve, Value};
use std::f64::consts::PI;
use std::sync::Arc;

fn create(request: CreateRequest) -> Value {
    request.prepare(&|| false).unwrap().into_value()
}

fn as_curve(value: Value) -> Arc<Curve> {
    let Value::Curve(curve) = value else {
        panic!("expected native curve");
    };
    assert!(curve.geometry.is_some());
    curve
}

fn close(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() <= tolerance, "{a} != {b}");
}

fn point_close(a: Point3, b: Point3) {
    assert!(norm(sub(a, b)) < 1e-8, "{a:?} != {b:?}");
}

fn length(curve: &Curve) -> f64 {
    curve
        .geometry
        .as_ref()
        .unwrap()
        .length_value(&|| false)
        .unwrap()
}

fn rectangle(z: f64, w: f64, d: f64) -> Arc<Curve> {
    as_curve(create(CreateRequest::Rectangle {
        corner: [0., 0., z],
        axes: Axes::XY,
        width: w,
        depth: d,
    }))
}

fn solid_volume(value: Value, expected: f64, tolerance: f64) {
    let Value::Brep(b) = value else {
        panic!("expected native solid");
    };
    assert!(!b.body().is_mesh());
    assert!(b.native_is_closed());
    let mass = kernel_ops::mass_properties(&b, &|| false).unwrap();
    close(mass.volume, expected, tolerance);
}

#[test]
fn point_line_and_polyline_world_coordinates() {
    let p = [10.25, -42.5, 7.];
    assert_eq!(create(CreateRequest::Point(p)), Value::Point(p));
    let c = as_curve(create(CreateRequest::Line {
        from: p,
        to: [13.25, -38.5, 7.],
    }));
    let g = c.geometry.as_ref().unwrap();
    point_close(g.point(0.).unwrap(), p);
    point_close(g.point(1.).unwrap(), [13.25, -38.5, 7.]);
    close(length(&c), 5., 1e-8);
    assert!(!c.closed);
    let c = as_curve(create(CreateRequest::Polyline {
        points: vec![[0., 0., 0.], [3., 0., 0.], [3., 4., 0.], [0., 0., 0.]],
        closed: true,
    }));
    assert!(c.closed);
    close(length(&c), 12., 1e-8);
}

#[test]
fn rectangle_and_exact_conics_in_rotated_plane() {
    let axes = Axes {
        x: [0., 1., 0.],
        y: [0., 0., 1.],
    };
    let center = [50., 10., -20.];
    let c = as_curve(create(CreateRequest::Rectangle {
        corner: center,
        axes,
        width: 3.,
        depth: 4.,
    }));
    close(length(&c), 14., 1e-8);
    let c = as_curve(create(CreateRequest::Circle {
        center,
        axes,
        radius: 5.,
    }));
    let g = c.geometry.as_ref().unwrap();
    assert!(c.closed);
    close(length(&c), 10. * PI, 1e-6);
    for i in 0..=20 {
        let p = g.point(f64::from(i) / 20.).unwrap();
        close(p[0], center[0], 1e-8);
        close(norm(sub(p, center)), 5., 1e-8);
    }
    let c = as_curve(create(CreateRequest::Arc {
        center,
        axes,
        radius: 5.,
        start_deg: 0.,
        sweep_deg: -90.,
    }));
    let g = c.geometry.as_ref().unwrap();
    point_close(g.point(0.).unwrap(), [50., 15., -20.]);
    point_close(g.point(1.).unwrap(), [50., 10., -25.]);
    close(length(&c), 2.5 * PI, 1e-6);
    let c = as_curve(create(CreateRequest::ArcThreePoints([
        [1., 0., 0.],
        [0., 1., 0.],
        [-1., 0., 0.],
    ])));
    close(length(&c), PI, 1e-6);
}

#[test]
fn exact_spline_and_weighted_curve() {
    let points = vec![[0., 0., 0.], [1., 2., 3.], [4., 5., 6.], [8., 0., 0.]];
    let c = as_curve(create(CreateRequest::Spline {
        points: points.clone(),
        degree: 3,
    }));
    let g = c.geometry.as_ref().unwrap();
    point_close(g.point(0.).unwrap(), points[0]);
    point_close(g.point(1.).unwrap(), points[3]);
    assert_eq!(g.as_nurbs().unwrap().degree(), 3);
    let c = as_curve(create(CreateRequest::NurbsCurve {
        points: vec![[1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        degree: 2,
        knots: vec![0., 0., 0., 1., 1., 1.],
        weights: vec![1., 0.5_f64.sqrt(), 1.],
    }));
    let p = c.geometry.as_ref().unwrap().point(0.5).unwrap();
    point_close(p, [0.5_f64.sqrt(), 0.5_f64.sqrt(), 0.]);
}

#[test]
fn plane_bilinear_and_explicit_nurbs_surface() {
    let Value::Surface(s) = create(CreateRequest::Plane {
        corner: [9., 8., 7.],
        axes: Axes {
            x: [0., 0., 1.],
            y: [1., 0., 0.],
        },
        width: 2.,
        depth: 3.,
    }) else {
        panic!("expected plane surface")
    };
    point_close(s.geometry().evaluate(0., 0.).unwrap().point, [9., 8., 7.]);
    point_close(s.geometry().evaluate(1., 1.).unwrap().point, [12., 8., 9.]);
    close(s.geometry().area(12, &|| false).unwrap(), 6., 1e-8);
    let points = [[0., 0., 0.], [0., 4., 0.], [3., 0., 0.], [3., 4., 2.]];
    let Value::Surface(s) = create(CreateRequest::BilinearSurface(points)) else {
        panic!("expected bilinear surface");
    };
    point_close(
        s.geometry().evaluate(0.5, 0.5).unwrap().point,
        [1.5, 2., 0.5],
    );
    let Value::Surface(n) = create(CreateRequest::NurbsSurface(SurfaceNet {
        counts: [2, 2],
        degrees: [1, 1],
        knots: [vec![0., 0., 1., 1.], vec![0., 0., 1., 1.]],
        points: points.to_vec(),
        weights: vec![1.; 4],
    })) else {
        panic!("expected NURBS surface")
    };
    point_close(n.geometry().evaluate(1., 1.).unwrap().point, points[3]);
}

#[test]
fn oriented_box_exact_bounds_and_mass() {
    let request = CreateRequest::Box {
        corner: [100., 20., -10.],
        axes: Axes {
            x: [0., 1., 0.],
            y: [0., 0., 1.],
        },
        width: 2.,
        depth: 3.,
        height: 4.,
    };
    let prepared = request.prepare(&|| false).unwrap();
    let Value::Brep(preview) = prepared.preview() else {
        panic!("expected solid preview")
    };
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in &preview.preview().vertices {
        for i in 0..3 {
            min[i] = min[i].min(p[i]);
            max[i] = max[i].max(p[i]);
        }
    }
    point_close(min, [100., 20., -10.]);
    point_close(max, [104., 22., -7.]);
    let preview_identity = Arc::clone(preview);
    let Value::Brep(committed) = prepared.into_value() else {
        panic!("expected same solid")
    };
    assert!(Arc::ptr_eq(&preview_identity, &committed));
    solid_volume(Value::Brep(committed), 24., 1e-7);
}

#[test]
fn sphere_and_cylinder_dimensions() {
    solid_volume(
        create(CreateRequest::Sphere {
            center: [5., -6., 7.],
            radius: 3.,
        }),
        36. * PI,
        0.5,
    );
    solid_volume(
        create(CreateRequest::Cylinder {
            base: [2., 3., 4.],
            axis: [1., 0., 0.],
            radius: 2.,
            height: 5.,
        }),
        20. * PI,
        0.25,
    );
}

#[test]
fn cone_is_a_native_revolution() {
    solid_volume(
        create(CreateRequest::Cone {
            base: [0., 0., 0.],
            axes: Axes::XY,
            radius: 3.,
            height: 4.,
        }),
        12. * PI,
        0.25,
    );
}

#[test]
fn planar_patch_extrusion_and_selected_source_immutability() {
    let outer = rectangle(0., 4., 5.);
    let snapshot = outer.as_ref().clone();
    let Value::Brep(sheet) = create(CreateRequest::Patch {
        boundary: Arc::clone(&outer),
    }) else {
        panic!("expected sheet");
    };
    assert!(!sheet.body().is_mesh());
    assert!(!sheet.native_is_closed());
    close(
        kernel_ops::exact_area(&sheet, &|| false).unwrap(),
        20.,
        1e-7,
    );
    let hole = as_curve(create(CreateRequest::Rectangle {
        corner: [1., 1., 0.],
        axes: Axes::XY,
        width: 1.,
        depth: 2.,
    }));
    solid_volume(
        create(CreateRequest::Extrude {
            profile: Arc::clone(&outer),
            holes: vec![hole],
            height: -3.,
        }),
        54.,
        1e-6,
    );
    assert_eq!(outer.as_ref(), &snapshot);
}

#[test]
fn revolve_loft_and_sweep_reuse_native_kernel() {
    let profile = as_curve(create(CreateRequest::Polyline {
        points: vec![[1., 0., 0.], [3., 0., 0.], [3., 0., 4.], [1., 0., 4.]],
        closed: true,
    }));
    solid_volume(
        create(CreateRequest::Revolve {
            profile,
            axis_point: [0.; 3],
            axis: [0., 0., 1.],
            angle_deg: 360.,
            close_open_profile: false,
        }),
        32. * PI,
        0.5,
    );
    solid_volume(
        create(CreateRequest::Loft {
            sections: vec![rectangle(0., 2., 3.), rectangle(4., 2., 3.)],
            mode: LoftMode::RuledSolid,
        }),
        24.,
        1e-6,
    );
    let rail = as_curve(create(CreateRequest::Line {
        from: [0.; 3],
        to: [0., 0., 5.],
    }));
    solid_volume(
        create(CreateRequest::Sweep {
            profile: rectangle(0., 2., 3.),
            rail,
        }),
        30.,
        1e-6,
    );
}

#[test]
fn sheet_loft_between_two_lines_preserves_order_and_exact_surface() {
    let a = as_curve(create(CreateRequest::Line {
        from: [10., 20., 30.],
        to: [14., 20., 30.],
    }));
    let b = as_curve(create(CreateRequest::Line {
        from: [10., 20., 33.],
        to: [14., 20., 33.],
    }));
    let request = CreateRequest::Loft {
        sections: vec![Arc::clone(&a), Arc::clone(&b)],
        mode: LoftMode::Sheet,
    };
    let prepared = request.prepare(&|| false).unwrap();
    let Value::Surface(preview) = prepared.preview() else {
        panic!("expected exact ruled surface");
    };
    let preview = Arc::clone(preview);
    let Value::Surface(final_surface) = prepared.into_value() else {
        panic!("expected exact ruled surface");
    };
    assert!(Arc::ptr_eq(&preview, &final_surface));
    let g = final_surface.geometry();
    for (u, v, expected) in [
        (0., 0., [10., 20., 30.]),
        (0., 1., [14., 20., 30.]),
        (1., 0., [10., 20., 33.]),
        (1., 1., [14., 20., 33.]),
        (0.5, 0.5, [12., 20., 31.5]),
    ] {
        point_close(g.evaluate(u, v).unwrap().point, expected);
    }
    close(g.area(12, &|| false).unwrap(), 12., 1e-8);

    let reversed = as_curve(create(CreateRequest::Line {
        from: [14., 23., 33.],
        to: [10., 26., 33.],
    }));
    let Value::Surface(s) = create(CreateRequest::Loft {
        sections: vec![Arc::clone(&a), reversed],
        mode: LoftMode::Sheet,
    }) else {
        panic!("expected exact ruled surface");
    };
    point_close(
        s.geometry().evaluate(1., 0.).unwrap().point,
        [14., 23., 33.],
    );
    point_close(
        s.geometry().evaluate(1., 1.).unwrap().point,
        [10., 26., 33.],
    );

    assert!(
        CreateRequest::Loft {
            sections: vec![Arc::clone(&a), Arc::clone(&a)],
            mode: LoftMode::Sheet,
        }
        .prepare(&|| false)
        .is_err()
    );
    assert!(
        CreateRequest::Loft {
            sections: vec![a, b],
            mode: LoftMode::RuledSolid,
        }
        .prepare(&|| false)
        .is_err()
    );
    assert!(request.prepare(&|| true).is_err());
}

#[test]
fn near_closed_open_rail_is_not_silently_closed_by_bridge() {
    let rail = as_curve(create(CreateRequest::Polyline {
        points: vec![[0., 0., 0.], [0., 0., 5.], [3., 0., 5.], [0.0005, 0., 0.]],
        closed: false,
    }));
    assert!(!rail.closed);
    assert!(kb::curve_pieces(&rail, &|| false).unwrap().1);
    let error = CreateRequest::Sweep {
        profile: rectangle(0., 2., 3.),
        rail,
    }
    .prepare(&|| false)
    .unwrap_err();
    assert!(error.contains("閉曲線"));
}

#[test]
fn cancellation_and_invalid_inputs_return_no_prepared_geometry() {
    let p = CreateRequest::Point([1., 2., 3.]);
    assert!(p.prepare(&|| true).is_err());
    for request in [
        CreateRequest::Point([f64::NAN, 0., 0.]),
        CreateRequest::Line {
            from: [0.; 3],
            to: [0.; 3],
        },
        CreateRequest::Polyline {
            points: Vec::new(),
            closed: true,
        },
        CreateRequest::Circle {
            center: [0.; 3],
            axes: Axes::XY,
            radius: -1.,
        },
        CreateRequest::Circle {
            center: [0.; 3],
            axes: Axes {
                x: [1., 0., 0.],
                y: [1., 0., 0.],
            },
            radius: 2.,
        },
        CreateRequest::ArcThreePoints([[0.; 3], [1., 0., 0.], [2., 0., 0.]]),
        CreateRequest::Cylinder {
            base: [0.; 3],
            axis: [0.; 3],
            radius: 2.,
            height: 5.,
        },
        CreateRequest::Loft {
            sections: vec![],
            mode: LoftMode::Sheet,
        },
    ] {
        assert!(request.prepare(&|| false).is_err());
    }
    let calls = std::cell::Cell::new(0);
    assert!(
        p.prepare(&|| {
            calls.set(calls.get() + 1);
            calls.get() > 1
        })
        .is_err()
    );
}

#[test]
fn unsupported_freeform_and_nonplanar_inputs_fail_without_approximation() {
    let profile = rectangle(0., 2., 3.);
    let curved = as_curve(create(CreateRequest::Spline {
        points: vec![[0.; 3], [1., 0., 2.], [2., 0., 5.]],
        degree: 2,
    }));
    assert!(
        CreateRequest::Sweep {
            profile: Arc::clone(&profile),
            rail: curved
        }
        .prepare(&|| false)
        .is_err()
    );
    let nonplanar = as_curve(create(CreateRequest::Polyline {
        points: vec![[0.; 3], [2., 0., 0.], [2., 3., 1.], [0., 3., 0.]],
        closed: true,
    }));
    assert!(
        CreateRequest::Extrude {
            profile: nonplanar,
            holes: vec![],
            height: 2.
        }
        .prepare(&|| false)
        .is_err()
    );
    let open = as_curve(create(CreateRequest::Line {
        from: [0.; 3],
        to: [2., 0., 0.],
    }));
    assert!(
        CreateRequest::Extrude {
            profile: open,
            holes: vec![],
            height: 2.
        }
        .prepare(&|| false)
        .is_err()
    );
    let legacy = Arc::new(Curve {
        points: profile.points.clone(),
        closed: true,
        geometry: None,
    });
    assert!(
        CreateRequest::Patch { boundary: legacy }
            .prepare(&|| false)
            .is_err()
    );
}

#[test]
fn step_round_trip_of_native_direct_box_without_graph_nodes() {
    let Value::Brep(b) = create(CreateRequest::Box {
        corner: [2., 3., 4.],
        axes: Axes::XY,
        width: 2.,
        depth: 3.,
        height: 4.,
    }) else {
        panic!("expected native box")
    };
    let step = kb::step_export(&[&b], &|| false).unwrap();
    let bodies = kb::step_import(&step, &|| false).unwrap();
    assert_eq!(bodies.len(), 1);
    for body in bodies {
        solid_volume(Value::Brep(Arc::new(body)), 24., 1e-5);
    }
}
