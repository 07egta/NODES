#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod offset_dimension_tangent {
    use crate::{ConstraintKind, DimFrame, OffsetChain, Sketch, dim_frame};
    use solidcraft_geom::Vec2;

    fn roundtrip_offset(mut sk: Sketch, forward: bool, signed_distance: f64) -> (Sketch, ConstraintKind) {
        sk.offsets.push(OffsetChain {
            sources: vec![("source".into(), forward)],
            outputs: vec!["offset".into()],
            distance: signed_distance,
            closed: false,
            topology: None,
        });
        let dim = ConstraintKind::OffsetDistance { output: "offset".into(), value: signed_distance.abs(), reverse: signed_distance < 0.0 };
        sk.add_constraint(dim.clone(), None).unwrap();
        let mut sk: Sketch = serde_json::from_str(&serde_json::to_string(&sk).unwrap()).unwrap();
        sk.refresh_offsets().unwrap();
        (sk, dim)
    }

    #[test]
    fn translated_small_offset_preserves_its_drawable_driving_dimension() {
        let half = 2_f64.powi(-14);
        for x in [0.0, 2_f64.powi(29), -2_f64.powi(29)] {
            for (forward, distance) in [(true, 0.5), (false, 0.5), (true, -0.5)] {
                let mut sk = Sketch::new();
                let (a, b) = (Vec2::new(x - half, 12.0), Vec2::new(x + half, 12.0));
                sk.add_line(a, b, None, None, Some("source")).unwrap();
                sk.add_line(a, b, None, None, Some("offset")).unwrap();
                let (sk, dim) = roundtrip_offset(sk, forward, distance);
                let shift = if forward { distance } else { -distance };
                let output = sk.curve_index("offset").unwrap();
                assert_eq!(sk.segs(output)[0].point_at(0.5), Vec2::new(x, 12.0 + shift));
                assert_eq!(
                    dim_frame(&sk, &dim),
                    Some(DimFrame::Linear { p0: Vec2::new(x, 12.0), p1: Vec2::new(x, 12.0 + shift), dir: Vec2::Y * shift.signum() }),
                    "x={x}, forward={forward}, signed distance={distance}"
                );
            }
        }
    }

    #[test]
    fn ordinary_circle_offset_still_measures_inward_on_the_first_half_arc() {
        let mut sk = Sketch::new();
        let center = Vec2::new(30.0, 20.0);
        sk.add_circle(center, 8.0, None, Some("source")).unwrap();
        sk.add_circle(center, 8.0, None, Some("offset")).unwrap();
        let (sk, dim) = roundtrip_offset(sk, true, 0.5);
        assert_eq!(sk.radius(sk.curve_index("offset").unwrap()), Some(7.5));
        let Some(DimFrame::Linear { p0, p1, dir }) = dim_frame(&sk, &dim) else {
            panic!("ordinary offset dimension must be drawable");
        };
        assert!(p0.dist(center + Vec2::Y * 8.0) < 1e-12);
        assert!(p1.dist(center + Vec2::Y * 7.5) < 1e-12);
        assert!(dir.dist(-Vec2::Y) < 1e-12);
    }

    #[test]
    fn offset_dimension_endpoint_is_on_the_translated_diagonal_offset_line() {
        let mut sk = Sketch::new();
        let a = Vec2::new(2_f64.powi(24), 12.0);
        let b = a + Vec2::new(2_f64.powi(-6), 3.0 * 2_f64.powi(-7));
        sk.add_line(a, b, None, None, Some("source")).unwrap();
        sk.add_line(a, b, None, None, Some("offset")).unwrap();
        let (sk, dim) = roundtrip_offset(sk, true, 0.5);
        let offset_mid = sk.segs(sk.curve_index("offset").unwrap())[0].point_at(0.5);
        let Some(DimFrame::Linear { p0, p1, .. }) = dim_frame(&sk, &dim) else {
            panic!("valid diagonal offset dimension must be drawable");
        };
        assert_eq!(p0, a.lerp(b, 0.5));
        assert!(p1.dist(offset_mid) <= 4e-9, "annotation {:?} misses the offset midpoint {:?}", p1, offset_mid);
    }
}
