//! Stitch should not weld edges that coincide only at their ends and midpoint.
use solidcraft_geom::{Loop2, Plane, Region2, Seg2, Vec2};
use solidcraft_kernel::{Body, measure, patch_region, stitch};

const A: Vec2 = Vec2 { x: 0.0, y: 0.0 };
const B: Vec2 = Vec2 { x: 20.0, y: 0.0 };

fn sheet(plane: &Plane, bottom: Seg2) -> Body {
    let c = Vec2::new(20.0, 10.0);
    let d = Vec2::new(0.0, 10.0);
    let outer = Loop2 { segs: vec![bottom, Seg2::Line { a: B, b: c }, Seg2::Line { a: c, b: d }, Seg2::Line { a: d, b: A }] };
    patch_region(plane, &Region2 { outer, holes: vec![] }).unwrap()
}

#[test]
fn stitch_does_not_replace_a_quartic_boundary_with_the_chord() {
    let flat = sheet(&Plane::XY, Seg2::Line { a: A, b: B });
    // The orthogonal sheet's bottom has height z=48t(1−t)(t−0.5)^2; it
    // touches the chord at t=0, 1/2, 1, but is 0.5625 mm away at both quarter points.
    let quartic = solidcraft_geom::bezier(&[A, Vec2::new(5.0, 3.0), Vec2::new(10.0, -4.0), Vec2::new(15.0, 3.0), B]).unwrap();
    let curved = sheet(&Plane::XZ, quartic);
    for inputs in [[&flat, &curved], [&curved, &flat]] {
        let result = stitch(&inputs, 1e-6).unwrap();
        assert_eq!(result.edge_count(), 8, "disjoint boundary curves must not share an edge");
        let area = measure(&result).unwrap().area;
        assert!((area - 392.0).abs() < 0.02, "the boundary should not move: {area}");
    }
}

#[test]
fn stitch_still_joins_coincident_edges_with_different_parameter_speeds() {
    let flat = sheet(&Plane::XY, Seg2::Line { a: A, b: B });
    let same = sheet(&Plane::XZ, Seg2::Cubic { p0: A, p1: Vec2::new(2.0, 0.0), p2: Vec2::new(18.0, 0.0), p3: B });
    for inputs in [[&flat, &same], [&same, &flat]] {
        let result = stitch(&inputs, 1e-6).unwrap();
        assert_eq!(result.edge_count(), 7);
        assert!((measure(&result).unwrap().area - 400.0).abs() < 1e-6);
    }
}

#[test]
fn native_arc_boundaries_still_stitch() {
    let outer = Loop2::polygon(&[A, B, Vec2::new(20.0, 20.0), Vec2::new(0.0, 20.0)]);
    let ring = Loop2::circle(Vec2::new(10.0, 10.0), 3.0);
    let plate = patch_region(&Plane::XY, &Region2 { outer, holes: vec![ring.reversed()] }).unwrap();
    let disk = patch_region(&Plane::XY, &Region2 { outer: ring, holes: vec![] }).unwrap();
    let result = stitch(&[&plate, &disk], 1e-6).unwrap();
    assert_eq!(result.edge_count(), 6);
    assert!((measure(&result).unwrap().area - 400.0).abs() < 0.03);
}
