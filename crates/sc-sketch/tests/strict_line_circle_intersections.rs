use solidcraft_geom::Vec2;
use solidcraft_sketch::{CurveKind, OffsetChain, Shape, Sketch, intersections};
use std::f64::consts::TAU;

fn line_end(sk: &mut Sketch, name: &str, p: Vec2, q: Vec2) -> usize {
    let i = sk.add_line(p, q, None, None, Some(name)).unwrap();
    let CurveKind::Line { b, .. } = sk.curves[i].kind else { panic!("line") };
    b
}

#[test]
fn legacy_offset_rebuild_keeps_small_arc_radius_after_a_long_line() {
    let span = 2_f64.powi(19);
    let r = 2_f64.powi(-10);
    let d = r * 0.5;
    let mut sk = Sketch::new();
    let shared = line_end(&mut sk, "line", Vec2::new(-span, 0.), Vec2::new(r + d, 0.));
    sk.add_arc(Vec2::ZERO, Vec2::new(r + d, 0.), Vec2::new(0., r + d), [Some(0), Some(shared), None], Some("arc")).unwrap();
    let out_joint = line_end(&mut sk, "line-offset", Vec2::new(-span, d), Vec2::new(r, d));
    let arc = sk.add_arc(Vec2::ZERO, Vec2::new(r, d), Vec2::new(0., r), [Some(0), Some(out_joint), None], Some("arc-offset")).unwrap();
    sk.offsets.push(OffsetChain {
        sources: vec![("line".into(), true), ("arc".into(), true)],
        outputs: vec!["line-offset".into(), "arc-offset".into()],
        distance: d,
        closed: false,
        topology: None,
    });
    sk.refresh_offsets().unwrap();
    let want = Vec2::new((r * r - d * d).sqrt(), d);
    assert!(sk.point(out_joint).unwrap().dist(want) < 1e-16, "wrong arc joint {:?}", sk.point(out_joint));
    assert!((sk.radius(arc).unwrap() - r).abs() < 1e-16);
    let line = sk.curve_index("line-offset").unwrap();
    assert!(sk.shape(line).unwrap().point(1.).dist(sk.shape(arc).unwrap().point(0.)) < 1e-16);
}

#[test]
fn strict_small_circle_keeps_root_order_tangent_and_miss_semantics() {
    let r = 2_f64.powi(-10);
    let span = 2_f64.powi(19);
    for center in [Vec2::ZERO, Vec2::new(131072., -65536.)] {
        let circle = Shape::Round { c: center, r, start: 0., sweep: TAU };
        let chord = |y| Shape::Line { a: center + Vec2::new(-span, y), b: center + Vec2::new(2. * r, y) };
        let d = r * 0.5;
        let line = chord(d);
        let h = (r * r - d * d).sqrt();
        let out = intersections(&line, &circle);
        assert_eq!(out.len(), 2);
        assert!(out[0].dist(center + Vec2::new(-h, d)) < 3e-11, "{out:?}");
        assert!(out[1].dist(center + Vec2::new(h, d)) < 3e-11, "{out:?}");
        let Shape::Line { a, b } = line else { unreachable!() };
        assert_eq!(intersections(&circle, &Shape::Line { a: b, b: a }), vec![out[1], out[0]]);
        assert_eq!(intersections(&chord(r), &circle), vec![center + Vec2::Y * r; 2]);
        assert!(intersections(&chord(r * (1. + 2_f64.powi(-18))), &circle).is_empty());
    }
}
