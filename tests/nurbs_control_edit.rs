use nodes::curve_geometry::control_edit::ControlEdit;
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::model::Curve;
use nodes::surface_kernel::{NurbsSurface, Surface, SurfaceValue};

fn close(a: [f64; 3], b: [f64; 3]) {
    for (x, y) in a.into_iter().zip(b) {
        assert!((x - y).abs() < 1e-9, "{a:?} != {b:?}");
    }
}

fn quadratic() -> NurbsCurve {
    NurbsCurve::bezier(vec![[0., 0., 0.], [2., 2., 0.], [4., 0., 0.]]).unwrap()
}

fn patch() -> NurbsSurface {
    NurbsSurface::bilinear([0., 0., 0.], [0., 2., 0.], [2., 0., 0.], [2., 2., 0.]).unwrap()
}

#[test]
fn control_polygon_and_batch_move_are_exact_and_deduplicated() {
    let c = quadratic();
    let net = c.control_net().unwrap();
    assert_eq!(net.dimensions, [3, 1]);
    assert_eq!(net.edges, vec![[0, 1], [1, 2]]);
    assert_eq!(net.at_v(0).unwrap(), vec![0, 1, 2]);
    assert!(net.at_u(3).is_err());
    let e = ControlEdit::translation(1, [0., 0., 4.]);
    let out = c
        .edit_controls(&[e, e, ControlEdit::translation(2, [0., 0., 4.])], &[0])
        .unwrap();
    close(out.point(0.5).unwrap(), [2., 1., 3.]);
    assert_eq!(out.control_points()[0], c.control_points()[0]);
    assert_eq!(out.knots(), c.knots());
    assert_eq!(out.degree(), c.degree());
    assert_eq!(out.weights(), c.weights());
    close(c.point(0.5).unwrap(), [2., 1., 0.]);
    assert_eq!(c.edit_controls(&[], &[0]).unwrap(), c);
}

#[test]
fn curve_reweight_and_transactional_rejection() {
    let c = quadratic();
    let out = c
        .edit_controls(&[ControlEdit::reweight(1, 2.)], &[0, 2])
        .unwrap();
    close(out.point(0.5).unwrap(), [2., 4. / 3., 0.]);
    assert_eq!(out.weights(), vec![0.5, 1., 0.5]);
    assert_eq!(out.control_points(), c.control_points());
    for weight in [0., -1., f64::NAN, f64::INFINITY, 1e-30] {
        assert!(
            c.edit_controls(
                &[
                    ControlEdit::translation(0, [1., 0., 0.]),
                    ControlEdit::reweight(1, weight),
                ],
                &[],
            )
            .is_err()
        );
    }
    assert!(
        c.edit_controls(&[ControlEdit::translation(0, [1., 0., 0.])], &[0])
            .is_err()
    );
    assert!(
        c.edit_controls(&[ControlEdit::reweight(3, 1.)], &[])
            .is_err()
    );
    assert!(c.edit_controls(&[], &[3]).is_err());
    assert!(
        c.edit_controls(
            &[ControlEdit::reweight(1, 2.), ControlEdit::reweight(1, 3.)],
            &[],
        )
        .is_err()
    );
    close(c.point(0.5).unwrap(), [2., 1., 0.]);
}

#[test]
fn periodic_curve_has_one_handle_per_logical_control_and_preserves_seam() {
    let c = NurbsCurve::uniform(
        vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
        2,
        true,
    )
    .unwrap();
    let net = c.control_net().unwrap();
    assert_eq!(net.dimensions, [4, 1]);
    assert!(net.wraps_u);
    assert!(net.edges.contains(&[3, 0]));
    assert_eq!(c.edit_points().unwrap().len(), 4);
    let out = c
        .edit_controls(
            &[ControlEdit {
                index: 0,
                delta: [1., 0., 1.],
                weight: Some(0.5),
            }],
            &[1, 2, 3],
        )
        .unwrap();
    assert!(out.periodic());
    assert_eq!(out.knots(), c.knots());
    let points = out.control_points();
    let weights = out.weights();
    assert_eq!(&points[..2], &points[4..]);
    assert_eq!(&weights[..2], &weights[4..]);
    let [a, b] = out.domain();
    let da = out.derivatives(a).unwrap();
    let db = out.derivatives(b).unwrap();
    close(da[0], db[0]);
    close(da[1], db[1]);
    assert!(
        out.edit_controls(&[ControlEdit::translation(4, [1., 0., 0.])], &[])
            .is_err()
    );
}

#[test]
fn curve_edit_points_and_trimmed_reverse_use_native_clock() {
    let c = NurbsCurve::new(
        2,
        vec![[0., 0., 0.], [2., 2., 0.], [4., 0., 0.]],
        vec![1.; 3],
        vec![10., 10., 10., 14., 14., 14.],
    )
    .unwrap();
    let markers = c.edit_points().unwrap();
    assert_eq!(
        markers.iter().map(|p| p.parameter).collect::<Vec<_>>(),
        vec![10., 12., 14.]
    );
    close(markers[1].position, [2., 1., 0.]);
    let trimmed = CurveGeometry::nurbs(c)
        .subcurve(0.25, 0.75)
        .unwrap()
        .reversed();
    assert_eq!(trimmed.edit_points().unwrap().len(), 1);
    assert_eq!(trimmed.edit_points().unwrap()[0].parameter, 12.);
    let out = trimmed.move_edit_point(12., [0., 0., 3.], &[0, 2]).unwrap();
    assert_eq!(out.domain(), [13., 11.]);
    close(out.point(0.5).unwrap(), [2., 1., 3.]);
    close(out.as_nurbs().unwrap().control_points()[1], [2., 2., 6.]);
    assert!(
        trimmed
            .move_edit_point(12., [0., 0., 3.], &[0, 1, 2])
            .is_err()
    );
    assert!(trimmed.move_edit_point(10., [0., 0., 1.], &[]).is_err());
    close(trimmed.point(0.5).unwrap(), [2., 1., 0.]);
    let line = NurbsCurve::bezier(vec![[0., 0., 0.], [1., 0., 0.]]).unwrap();
    assert_eq!(line.edit_points().unwrap().len(), 2);
}

#[test]
fn surface_uv_rows_and_rational_weights() {
    let s = patch();
    let net = s.control_net().unwrap();
    assert_eq!(net.dimensions, [2, 2]);
    assert_eq!(net.at_u(1).unwrap(), vec![2, 3]);
    assert_eq!(net.at_v(0).unwrap(), vec![0, 2]);
    assert_eq!(net.edges.len(), 4);
    assert!(net.at_v(2).is_err());
    let edits: Vec<_> = net
        .at_u(1)
        .unwrap()
        .into_iter()
        .map(|i| ControlEdit::translation(i, [0., 0., 2.]))
        .collect();
    let out = s.edit_controls(&edits, &[0, 1]).unwrap();
    close(out.evaluate(0.5, 0.5).unwrap().point, [1., 1., 1.]);
    assert_eq!(out.native_domain(), s.native_domain());
    let weighted = s
        .edit_controls(&[ControlEdit::reweight(3, 2.)], &[0, 1, 2])
        .unwrap();
    close(weighted.evaluate(0.5, 0.5).unwrap().point, [1.2, 1.2, 0.]);
    for w in [0., f64::NAN, 1e-7, 1e7] {
        assert!(
            s.edit_controls(&[ControlEdit::reweight(3, w)], &[])
                .is_err()
        );
    }
    assert!(
        s.edit_controls(&[ControlEdit::translation(0, [1e10, 0., 0.])], &[])
            .is_err()
    );
    close(s.evaluate(0.5, 0.5).unwrap().point, [1., 1., 0.]);
}

#[test]
fn surface_edit_point_moves_only_unlocked_controls() {
    let s = patch();
    let markers = s.edit_points().unwrap();
    assert_eq!(markers.len(), 4);
    assert_eq!(markers[3].uv, [1., 1.]);
    let out = s
        .move_edit_point(0.5, 0.5, [0., 0., 2.], &[0, 1, 2])
        .unwrap();
    close(out.evaluate(0.5, 0.5).unwrap().point, [1., 1., 2.]);
    let points = out.control_net().unwrap().points;
    assert_eq!(&points[..3], &s.control_net().unwrap().points[..3]);
    close(points[3].position, [2., 2., 8.]);
    assert!(
        s.move_edit_point(0.5, 0.5, [0., 0., 2.], &[0, 1, 2, 3])
            .is_err()
    );
    assert!(s.move_edit_point(-0.1, 0.5, [0., 0., 1.], &[]).is_err());
}

#[test]
fn closed_surface_keeps_seam_and_rejects_partial_support_edits() {
    let s = NurbsSurface::vase(10., 12., 8., 20.).unwrap();
    let net = s.control_net().unwrap();
    assert_eq!(net.dimensions, [8, 3]);
    assert!(net.wraps_u);
    assert_eq!(s.edit_points().unwrap().len(), 24);
    assert!(
        s.edit_controls(&[ControlEdit::translation(0, [1., 0., 0.])], &[])
            .is_err()
    );
    assert!(
        s.edit_controls(&[ControlEdit::reweight(0, 0.5)], &[])
            .is_err()
    );
    let out = s
        .edit_controls(&[ControlEdit::translation(13, [0., 0., 3.])], &[])
        .unwrap();
    assert_ne!(
        out.evaluate(0.5, 0.5).unwrap().point,
        s.evaluate(0.5, 0.5).unwrap().point
    );
    for v in [0., 0.25, 0.5, 0.75, 1.] {
        let a = out.evaluate(0., v).unwrap();
        let b = out.evaluate(1., v).unwrap();
        close(a.point, b.point);
        close(a.du, b.du);
        close(a.dv, b.dv);
        close(a.point, s.evaluate(0., v).unwrap().point);
    }
    let edits: Vec<_> = [0, 1, 2, 6, 7]
        .into_iter()
        .flat_map(|u| net.at_u(u).unwrap())
        .map(|i| ControlEdit::translation(i, [1., 2., 3.]))
        .collect();
    assert!(s.edit_controls(&edits, &[0]).is_err());
    let moved = s.edit_controls(&edits, &[]).unwrap();
    for v in [0., 0.5, 1.] {
        let a = moved.evaluate(0., v).unwrap();
        let b = moved.evaluate(1., v).unwrap();
        let original = s.evaluate(0., v).unwrap();
        close(a.point, b.point);
        close(a.du, b.du);
        close(a.dv, b.dv);
        close(
            a.point,
            [
                original.point[0] + 1.,
                original.point[1] + 2.,
                original.point[2] + 3.,
            ],
        );
    }
    assert!(s.move_edit_point(0., 0.5, [0., 0., 1.], &[]).is_err());
}

#[test]
fn exact_value_preview_is_regenerated_and_cancelled_without_mutation() {
    let g = CurveGeometry::nurbs(quadratic());
    let curve = Curve {
        points: g.preview(8, &|| false).unwrap(),
        closed: false,
        geometry: Some(g),
    };
    let edited = curve
        .edit_nurbs_controls(
            &[ControlEdit::translation(1, [0., 0., 2.])],
            &[],
            8,
            &|| false,
        )
        .unwrap();
    assert_ne!(edited.points, curve.points);
    close(
        edited.geometry.as_ref().unwrap().point(0.5).unwrap(),
        [2., 1., 1.],
    );
    assert!(
        curve
            .edit_nurbs_controls(
                &[ControlEdit::translation(1, [0., 0., 2.])],
                &[],
                8,
                &|| true,
            )
            .is_err()
    );
    close(
        curve.geometry.as_ref().unwrap().point(0.5).unwrap(),
        [2., 1., 0.],
    );
    let surface = Surface::nurbs(patch());
    let value = SurfaceValue::new(surface.clone(), &|| false).unwrap();
    let edits = [ControlEdit::translation(3, [0., 0., 2.])];
    let updated = value.edit_nurbs_controls(&edits, &[], &|| false).unwrap();
    assert_ne!(updated.preview(), value.preview());
    close(
        updated.geometry().evaluate(0.5, 0.5).unwrap().point,
        [1., 1., 0.5],
    );
    assert!(value.edit_nurbs_controls(&edits, &[], &|| true).is_err());
    assert_eq!(value.geometry(), &surface);
    assert!(Surface::plane(2., 2.).unwrap().control_net().is_err());
    assert!(
        Curve::default()
            .edit_nurbs_controls(&edits, &[], 8, &|| false)
            .is_err()
    );
}

#[test]
fn closed_surface_refuses_world_translation_that_rounds_away_local_detail() {
    let s = NurbsSurface::vase(0.0011, 0.0013, 0.0017, 0.0023).unwrap();
    let net = s.control_net().unwrap();
    let edits: Vec<_> = [0, 1, 2, 6, 7]
        .into_iter()
        .flat_map(|u| net.at_u(u).unwrap())
        .map(|i| ControlEdit::translation(i, [9e8, 0., 0.]))
        .collect();
    assert!(s.edit_controls(&edits, &[]).is_err());
    assert_eq!(s.control_net().unwrap(), net);
}

#[test]
fn periodic_edit_point_preserves_aliases_and_fixed_controls() {
    let c = NurbsCurve::uniform(
        vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
        2,
        true,
    )
    .unwrap();
    let [a, b] = c.domain();
    let before = c.point(a).unwrap();
    let edited = c.move_edit_point(a, [0., 0., 1.], &[1, 2, 3]).unwrap();
    let points = edited.control_points();
    assert_eq!(&points[1..4], &c.control_points()[1..4]);
    assert_eq!(&points[..2], &points[4..]);
    close(
        edited.point(a).unwrap(),
        [before[0], before[1], before[2] + 1.],
    );
    close(edited.point(a).unwrap(), edited.point(b).unwrap());
    close(
        edited.derivatives(a).unwrap()[1],
        edited.derivatives(b).unwrap()[1],
    );
}
