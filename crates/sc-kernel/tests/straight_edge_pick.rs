use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
use solidcraft_kernel::{Body, chain, measure, patch_edges, patch_region};
use truck_modeling as mt;

fn sheet() -> Body {
    let p = Vec2::new;
    let outer = Loop2::polygon(&[p(0., 0.), p(1024., 0.), p(1024., 64.), p(0., 64.)]);
    let hole = Loop2::polygon(&[p(16., 1.), p(16., 32.), p(1008., 32.), p(1008., 1.)]);
    patch_region(&Plane::XY, &Region2 { outer, holes: vec![hole] }).unwrap()
}

#[test]
fn patches_the_picked_outer_loop_when_the_hole_has_a_closer_sample() {
    let sheet = sheet();
    for x in [16., 32., 1008.] {
        let picks = [Vec3::new(x, 0., 0.), Vec3::new(1024., 16., 0.), Vec3::new(512., 64., 0.), Vec3::new(0., 32., 0.)];
        let patch = patch_edges(&sheet, &picks).unwrap();
        assert_eq!(patch.face_count(), 1);
        let area = measure(&patch).unwrap().area;
        assert!((area - 1024. * 64.).abs() < 1e-8, "{area}");
    }
}

#[test]
fn straight_picking_clamps_to_endpoints_and_leaves_arc_picking_available() {
    let sheet = sheet();
    assert!(chain(&sheet, &[Vec3::new(-70., 0., 0.)]).is_err());
    // A direct pick on the lower hole edge must still select it.
    let inn = chain(&sheet, &[Vec3::new(512., 1., 0.)]).unwrap();
    assert_eq!(inn.len(), 1);
    assert_eq!(inn[0].front().point().y, 1.);
    assert_eq!(inn[0].back().point().y, 1.);
    let circle = patch_region(&Plane::XY, &Region2 { outer: Loop2::circle(Vec2::ZERO, 10.), holes: vec![] }).unwrap();
    let arc = chain(&circle, &[Vec3::new(0., 10., 0.)]).unwrap();
    assert_eq!(arc.len(), 1);
    assert!(!matches!(arc[0].curve(), mt::Curve::Line(_)));
}
