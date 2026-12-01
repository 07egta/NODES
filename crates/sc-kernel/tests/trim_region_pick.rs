use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
use solidcraft_kernel::{Body, SplitTool, TrimKeep, measure, patch_region, trim_keep};

fn sheet() -> Body {
    let outer = Loop2::polygon(&[Vec2::ZERO, Vec2::new(100., 0.), Vec2::new(100., 100.), Vec2::new(0., 100.)]);
    patch_region(&Plane::XY, &Region2 { outer, holes: vec![] }).unwrap()
}

fn cut_at(x: f64) -> SplitTool<'static> {
    SplitTool::Plane(Plane::new(Vec3::new(x, 0., 0.), Vec3::Y, Vec3::Z).unwrap())
}

fn check_area(b: &Body, expected: f64) {
    let area = measure(b).unwrap().area;
    assert!((area - expected).abs() < 1e-8, "kept {area} mm² instead of {expected} mm²");
}

#[test]
fn region_pick_uses_triangle_interiors_on_uneven_trim_pieces() {
    let sheet = sheet();
    for x in [1., 3., 30., 99.] {
        let tool = cut_at(x);
        for (delta, expected) in [(-0.1, 100. * x), (0.1, 100. * (100. - x))] {
            for height in [0., 0.25] {
                let p = Vec3::new(x + delta, 50., height);
                let trimmed = trim_keep(&sheet, &tool, TrimKeep::Regions(&[p])).unwrap();
                assert_eq!(trimmed.face_count(), 1);
                check_area(&trimmed, expected);
            }
        }
    }
}

#[test]
fn region_picks_keep_both_pieces_and_side_pick_still_works() {
    let sheet = sheet();
    let tool = cut_at(1.);
    let points = [Vec3::new(0.9, 50., 0.), Vec3::new(1.1, 50., 0.)];
    let both = trim_keep(&sheet, &tool, TrimKeep::Regions(&points)).unwrap();
    assert_eq!(both.face_count(), 2);
    check_area(&both, 10000.);
    let right = trim_keep(&sheet, &tool, TrimKeep::Side(points[1])).unwrap();
    check_area(&right, 9900.);
}
