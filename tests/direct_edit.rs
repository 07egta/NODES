use nodes::curve_geometry::CurveGeometry;
use nodes::direct_edit::{DirectCommand as Cmd, Stamp, prepare_direct};
use nodes::kernel_bridge as kb;
use nodes::model::Value;
use nodes::subd::Cage;
use nodes::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use std::sync::Arc;

const STAMP: Stamp = Stamp {
    session: 7,
    revision: 12,
};
fn never() -> bool {
    false
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}
fn near_point(a: [f64; 3], b: [f64; 3]) {
    for (a, b) in a.into_iter().zip(b) {
        near(a, b);
    }
}
fn box_value() -> Value {
    Value::Brep(Arc::new(kb::box_solid(10., 10., 10., &never).unwrap()))
}
fn brep(v: &Value) -> &kb::BrepValue {
    let Value::Brep(b) = v else {
        panic!("expected native B-rep");
    };
    assert!(!b.body().is_mesh());
    b
}
fn volume(v: &Value) -> f64 {
    let b = brep(v);
    assert!(b.native_is_closed());
    solidcraft_kernel::measure_volume(b.body()).unwrap().abs()
}
fn edit(input: &[Value], command: Cmd) -> Vec<Value> {
    prepare_direct(STAMP, input, &command, &never)
        .unwrap()
        .accept(STAMP, &never)
        .unwrap()
        .after
}

#[test]
fn pivoted_affine_point_commands_and_reversible_replacement() {
    let source = Value::Point([2., 1., 0.]);
    let preview = prepare_direct(
        STAMP,
        std::slice::from_ref(&source),
        &Cmd::Rotate {
            pivot: [1., 1., 0.],
            axis: [0., 0., 1.],
            degrees: 90.,
        },
        &never,
    )
    .unwrap();
    let replacement = preview.accept(STAMP, &never).unwrap();
    assert_eq!(replacement.before, vec![source.clone()]);
    let Value::Point(rotated) = replacement.after[0] else {
        panic!()
    };
    near_point(rotated, [1., 2., 0.]);
    let scaled = edit(
        &replacement.after,
        Cmd::Scale {
            pivot: [1., 1., 0.],
            factors: [2., 3., 1.],
        },
    );
    let Value::Point(p) = scaled[0] else { panic!() };
    near_point(p, [1., 4., 0.]);
    let mirrored = edit(
        &scaled,
        Cmd::Mirror {
            origin: [0., 3., 0.],
            normal: [0., 1., 0.],
        },
    );
    let Value::Point(p) = mirrored[0] else {
        panic!()
    };
    near_point(p, [1., 2., 0.]);
    // Scene owner can undo by replacing the accepted result with the exact original.
    // This checks the reversible payload, not a not-yet-integrated scene history.
    assert_eq!(replacement.before[0], source);
}

#[test]
fn exact_curve_transform_and_split_keep_the_mathematical_geometry() {
    let circle = CurveGeometry::circle([0.; 3], [0., 0., 1.], 5.).unwrap();
    let source = Value::Curve(Arc::new(kb::curve_value(circle.clone(), &never).unwrap()));
    let moved = edit(std::slice::from_ref(&source), Cmd::Move([2., 3., 4.]));
    let Value::Curve(c) = &moved[0] else { panic!() };
    let g = c.geometry.as_ref().unwrap();
    let [a, b] = g.domain();
    // The exact circle keeps its clamped native clock [0, 1] through Move.
    assert_eq!([a, b], [0., 1.]);
    let mid = (a + b) / 2.;
    let p = circle.point(mid).unwrap();
    near_point(g.point(mid).unwrap(), [p[0] + 2., p[1] + 3., p[2] + 4.]);
    let pieces = edit(&moved, Cmd::SplitCurve { parameter: mid });
    assert_eq!(pieces.len(), 2);
    for (value, interval) in pieces.iter().zip([[a, mid], [mid, b]]) {
        let Value::Curve(c) = value else { panic!() };
        let part = c.geometry.as_ref().unwrap();
        assert_eq!(part.domain(), interval);
        // `domain()` is the native interval, but `point()` takes the piece's own
        // normalized parameter. `g` has the native domain [0, 1], so a piece's
        // normalized s corresponds to g's parameter lerp(interval, s).
        for s in [0., 0.25, 0.5, 0.75, 1.] {
            let t = interval[0] + s * (interval[1] - interval[0]);
            near_point(part.point(s).unwrap(), g.point(t).unwrap());
        }
    }
    // Both pieces meet exactly at the split point.
    let ends: Vec<_> = pieces
        .iter()
        .zip([1., 0.])
        .map(|(value, s)| {
            let Value::Curve(c) = value else { panic!() };
            c.geometry.as_ref().unwrap().point(s).unwrap()
        })
        .collect();
    near_point(ends[0], g.point(mid).unwrap());
    near_point(ends[1], g.point(mid).unwrap());
    let trimmed = edit(&moved, Cmd::TrimCurve { start: a, end: mid });
    let Value::Curve(c) = &trimmed[0] else {
        panic!()
    };
    assert_eq!(c.geometry.as_ref().unwrap().domain(), [a, mid]);
}

#[test]
fn freeform_rational_surface_affine_preserves_weights_knots_and_coordinates() {
    let form = ExactSurface::Nurbs {
        nu: 2,
        nv: 2,
        pu: 1,
        pv: 1,
        ku: vec![0., 0., 1., 1.],
        kv: vec![0., 0., 1., 1.],
        points: vec![[0., 0., 0.], [0., 2., 1.], [2., 0., 0.], [2., 2., 3.]],
        weights: vec![1., 2., 3., 1.],
    };
    let original = SurfaceValue::new(Surface::from_exact_form(form).unwrap(), &never).unwrap();
    let sample = original.geometry().evaluate(0.3, 0.6).unwrap().point;
    let source = Value::Surface(Arc::new(original));
    let result = edit(
        &[source],
        Cmd::Scale {
            pivot: [1., 0., 0.],
            factors: [2., 3., 4.],
        },
    );
    let Value::Surface(surface) = &result[0] else {
        panic!("surface was converted")
    };
    near_point(
        surface.geometry().evaluate(0.3, 0.6).unwrap().point,
        [1. + 2. * (sample[0] - 1.), 3. * sample[1], 4. * sample[2]],
    );
    let ExactSurface::Nurbs {
        weights, ku, kv, ..
    } = surface.geometry().exact_form().unwrap()
    else {
        panic!()
    };
    assert_eq!(weights, vec![1., 2., 3., 1.]);
    assert_eq!(ku, vec![0., 0., 1., 1.]);
    assert_eq!(kv, ku);
}

#[test]
fn cage_control_edit_uses_existing_cage_and_preserves_unselected_controls() {
    let cage = Arc::new(Cage::box_cage(10., 10., 10., &never).unwrap());
    let source = Value::Cage(cage.clone());
    let result = edit(
        &[source],
        Cmd::MoveCageControls {
            indices: vec![0],
            delta: [0., 0., 1.],
        },
    );
    let Value::Cage(changed) = &result[0] else {
        panic!()
    };
    near_point(changed.vertices()[0], [-5., -5., 1.]);
    near_point(cage.vertices()[0], [-5., -5., 0.]);
    assert_eq!(&changed.vertices()[1..], &cage.vertices()[1..]);
    assert_eq!(changed.faces(), cage.faces());
}

#[test]
fn native_box_transforms_and_planar_split_preserve_topology_and_volume() {
    let source = box_value();
    let moved = edit(std::slice::from_ref(&source), Cmd::Move([20., 0., 0.]));
    near(volume(&moved[0]), 1000.);
    let rotated = edit(
        &moved,
        Cmd::Rotate {
            pivot: [20., 0., 0.],
            axis: [0., 0., 1.],
            degrees: 90.,
        },
    );
    near(volume(&rotated[0]), 1000.);
    let scaled = edit(
        &rotated,
        Cmd::Scale {
            pivot: [20., 0., 0.],
            factors: [2., 1., 1.],
        },
    );
    near(volume(&scaled[0]), 2000.);
    let mirrored = edit(
        &scaled,
        Cmd::Mirror {
            origin: [0.; 3],
            normal: [1., 0., 0.],
        },
    );
    near(volume(&mirrored[0]), 2000.);
    assert_eq!(brep(&mirrored[0]).face_count(), 6);
    let parts = edit(
        std::slice::from_ref(&source),
        Cmd::SplitPlane {
            origin: [0., 0., 4.],
            normal: [0., 0., 1.],
        },
    );
    assert_eq!(parts.len(), 2);
    let mut volumes: Vec<_> = parts.iter().map(volume).collect();
    volumes.sort_by(f64::total_cmp);
    near(volumes[0], 400.);
    near(volumes[1], 600.);
    let trim = edit(
        std::slice::from_ref(&source),
        Cmd::TrimPlane {
            origin: [0., 0., 4.],
            normal: [0., 0., 1.],
            keep_normal: true,
        },
    );
    near(volume(&trim[0]), 600.);
    near(volume(&source), 1000.);
}

#[test]
fn join_reassembles_native_box_sheets_without_discarding_faces() {
    let source = box_value();
    let (pieces, rest) = solidcraft_kernel::unstitch(brep(&source).body(), &[]).unwrap();
    assert!(rest.is_none());
    let sheets: Vec<_> = pieces
        .into_iter()
        .map(|b| Value::Brep(Arc::new(kb::BrepValue::new(b, &never).unwrap())))
        .collect();
    assert_eq!(sheets.len(), 6);
    let preview = prepare_direct(STAMP, &sheets, &Cmd::Join, &never).unwrap();
    let result = preview.accept(STAMP, &never).unwrap();
    assert_eq!(result.before.len(), 6);
    near(volume(&result.after[0]), 1000.);
    assert_eq!(brep(&result.after[0]).face_count(), 6);
}

#[test]
fn boolean_hole_keeps_tool_and_shell_chamfer_fillet_use_native_results() {
    let source = box_value();
    let cutter = Value::Brep(Arc::new(kb::box_solid(2., 2., 20., &never).unwrap()));
    let cutter = edit(&[cutter], Cmd::Move([0., 0., -5.])).remove(0);
    let preview = prepare_direct(
        STAMP,
        &[source.clone(), cutter.clone()],
        &Cmd::Boolean(kb::Bool::Difference),
        &never,
    )
    .unwrap();
    let result = preview.accept(STAMP, &never).unwrap();
    assert_eq!(result.before.len(), 1, "Boolean tool must not be consumed");
    near(volume(&result.after[0]), 960.);
    near(volume(&cutter), 80.);
    for command in [
        Cmd::Chamfer {
            distance: 0.5,
            edges: vec![0],
        },
        Cmd::Fillet {
            radius: 0.5,
            edges: vec![0],
        },
    ] {
        let result = edit(std::slice::from_ref(&source), command);
        let v = volume(&result[0]);
        assert!(v > 0. && v < 1000., "{v}");
    }
    let hollow = edit(
        std::slice::from_ref(&source),
        Cmd::Shell {
            thickness: 1.,
            openings: vec![0],
        },
    );
    near(volume(&hollow[0]), 424.);
    near(volume(&source), 1000.);
}

#[test]
fn invalid_commands_stale_stamps_and_cancellation_never_replace_originals() {
    let source = box_value();
    for command in [
        Cmd::Fillet {
            radius: 1.,
            edges: vec![],
        },
        Cmd::Chamfer {
            distance: 1.,
            edges: vec![usize::MAX],
        },
        Cmd::Shell {
            thickness: 1.,
            openings: vec![0, 0],
        },
        Cmd::Scale {
            pivot: [0.; 3],
            factors: [0., 1., 1.],
        },
        Cmd::Move([f64::NAN, 0., 0.]),
        Cmd::Rotate {
            pivot: [0.; 3],
            axis: [0.; 3],
            degrees: 90.,
        },
    ] {
        assert!(prepare_direct(STAMP, std::slice::from_ref(&source), &command, &never).is_err());
    }
    let cmd = Cmd::Move([1., 0., 0.]);
    assert!(prepare_direct(STAMP, std::slice::from_ref(&source), &cmd, &|| true).is_err());
    let preview = prepare_direct(STAMP, std::slice::from_ref(&source), &cmd, &never).unwrap();
    assert!(
        preview
            .accept(
                Stamp {
                    revision: 13,
                    ..STAMP
                },
                &never
            )
            .is_err()
    );
    let preview = prepare_direct(STAMP, std::slice::from_ref(&source), &cmd, &never).unwrap();
    assert!(
        preview
            .accept(
                Stamp {
                    session: 8,
                    ..STAMP
                },
                &never
            )
            .is_err()
    );
    near(volume(&source), 1000.);
}

#[test]
fn batch_affine_preserves_selection_order_and_rejects_partial_results() {
    let source = vec![Value::Point([1., 2., 3.]), Value::Point([-1., -2., -3.])];
    let preview = prepare_direct(STAMP, &source, &Cmd::Move([4., 5., 6.]), &never).unwrap();
    assert_eq!(
        preview.result(),
        &[Value::Point([5., 7., 9.]), Value::Point([3., 3., 3.])]
    );
    let replacement = preview.accept(STAMP, &never).unwrap();
    assert_eq!(replacement.before, source);
    assert_eq!(replacement.after.len(), 2);

    let mixed = vec![Value::Point([1., 2., 3.]), Value::Number(5.)];
    let before = mixed.clone();
    assert!(prepare_direct(STAMP, &mixed, &Cmd::Move([4., 5., 6.]), &never).is_err());
    assert_eq!(mixed, before);
}

#[test]
fn offset_changes_native_dimensions_and_invalid_face_keeps_original() {
    let source = box_value();
    let result = edit(
        std::slice::from_ref(&source),
        Cmd::OffsetSolid {
            distance: 0.,
            face: None,
        },
    );
    near(volume(&result[0]), 1000.);
    assert_eq!(brep(&result[0]).face_count(), 6);
    let expanded = edit(
        std::slice::from_ref(&source),
        Cmd::OffsetSolid {
            distance: 1.,
            face: None,
        },
    );
    near(volume(&expanded[0]), 1728.);
    let contracted = edit(
        std::slice::from_ref(&source),
        Cmd::OffsetSolid {
            distance: -1.,
            face: None,
        },
    );
    near(volume(&contracted[0]), 512.);
    let invalid = Cmd::OffsetSolid {
        distance: 1.,
        face: Some(brep(&source).face_count()),
    };
    assert!(prepare_direct(STAMP, std::slice::from_ref(&source), &invalid, &never).is_err());
    near(volume(&source), 1000.);
}
