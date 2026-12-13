//! The chaining of a boolean's mesh-interference segments into intersection polylines
//! (`construct_polylines`, run before `double_projection` refines each polyline into an
//! intersection curve). Points within truck's `TOLERANCE` are one point, points farther apart
//! are different points, wherever they fall on the hashing grid, and at a branch point each
//! polyline goes straight on.
use truck_modeling::{InnerSpace, Point3, PolylineCurve};
use truck_shapeops::construct_polylines;

/// truck's `TOLERANCE`.
const TOLERANCE: f64 = 1.0e-6;

fn segments(points: &[Point3]) -> Vec<(Point3, Point3)> {
    points.windows(2).map(|p| (p[0], p[1])).collect()
}

/// No polyline repeats a point: `IntersectionCurveWithParameters::try_new` drops a polyline with
/// a zero-length segment, and with it the whole intersection curve.
fn assert_no_repeated_point(polylines: &[PolylineCurve<Point3>]) {
    for polyline in polylines {
        for p in polyline.windows(2) {
            assert!((p[1] - p[0]).magnitude() > TOLERANCE, "{polyline:?} repeats {:?}", p[0]);
        }
    }
}

/// A closed loop whose two corners are each written as two coordinates 2e-12 apart on either side
/// of the hashing grid's cell walls (at odd multiples of `TOLERANCE`) is still one closed loop.
#[test]
fn a_loop_split_across_hashing_cells_stays_one_closed_loop() {
    let wall = TOLERANCE;
    let (a0, a1) = (Point3::new(wall - 1e-12, 0.0, 0.0), Point3::new(wall + 1e-12, 0.0, 0.0));
    let (c0, c1) = (Point3::new(1.0, 1.0 + 3.0 * wall - 1e-12, 0.0), Point3::new(1.0, 1.0 + 3.0 * wall + 1e-12, 0.0));
    let lines =
        vec![(a1, Point3::new(1.0, 0.0, 0.0)), (Point3::new(1.0, 0.0, 0.0), c0), (c1, Point3::new(0.0, 1.0, 0.0)), (Point3::new(0.0, 1.0, 0.0), a0)];
    let polylines = construct_polylines(&lines);
    assert_eq!(polylines.len(), 1, "{polylines:?}");
    let polyline = &polylines[0];
    assert_eq!(polyline.len(), 5, "{polyline:?}");
    assert_eq!(polyline[0], polyline[4], "{polyline:?} is not closed");
    assert_no_repeated_point(&polylines);
}

/// Two interference points 1.8e-6 apart, farther than `TOLERANCE` but in one hashing cell (the
/// short segments of a mesh near a tangency or of a small loop), are two points of the chain.
#[test]
fn two_points_in_one_hashing_cell_stay_two_points() {
    let points = [Point3::new(-1.0, 0.0, 0.0), Point3::new(-0.9e-6, 0.0, 0.0), Point3::new(0.9e-6, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)];
    let polylines = construct_polylines(&segments(&points));
    assert_no_repeated_point(&polylines);
    assert_eq!(polylines.len(), 1, "{polylines:?}");
    let mut chain = polylines[0].0.clone();
    if chain[0] != points[0] {
        chain.reverse();
    }
    assert_eq!(chain, points.to_vec());
}

/// A small closed loop, a few `TOLERANCE`s across, whose points fall two to a hashing cell, is a
/// closed polyline through all of its points.
#[test]
fn a_small_loop_keeps_all_its_points() {
    let points: Vec<_> = (0..12)
        .map(|k| {
            let t = std::f64::consts::TAU * f64::from(k) / 12.0;
            Point3::new(0.25 + 4.0e-6 * t.cos(), -0.5 + 4.0e-6 * t.sin(), 0.125)
        })
        .collect();
    let mut closed = points.clone();
    closed.push(points[0]);
    let polylines = construct_polylines(&segments(&closed));
    assert_no_repeated_point(&polylines);
    assert_eq!(polylines.len(), 1, "{polylines:?}");
    assert_eq!(polylines[0].len(), 13, "{:?}", polylines[0]);
    assert_eq!(polylines[0][0], polylines[0][12], "{:?} is not closed", polylines[0]);
}

/// Two intersection branches crossing at a point (the four segments meeting there): each polyline
/// follows one branch straight through the crossing instead of turning onto the other one.
#[test]
fn crossing_branches_go_straight_through_the_branch_point() {
    for k in 0..12 {
        let angle = 0.3 + f64::from(k) * 0.25;
        let (c, s) = (angle.cos(), angle.sin());
        let centre = Point3::new(0.5, 0.25, -0.75);
        let arm =
            |dx: f64, dy: f64| -> Vec<Point3> { (-3..=3).map(|i| centre + f64::from(i) * 0.1 * truck_modeling::Vector3::new(dx, dy, 0.0)).collect() };
        let (first, second) = (arm(c, s), arm(-s, c));
        let mut lines = segments(&first);
        lines.extend(segments(&second));
        let polylines = construct_polylines(&lines);
        assert_no_repeated_point(&polylines);
        assert_eq!(polylines.len(), 2, "angle {angle}: {polylines:?}");
        for polyline in &polylines {
            assert_eq!(polyline.len(), 7, "angle {angle}: {polyline:?}");
            let direction = (polyline[6] - polyline[0]).normalize();
            for p in polyline.iter() {
                let off = (*p - polyline[0]) - direction * (*p - polyline[0]).dot(direction);
                assert!(off.magnitude() < 1e-12, "angle {angle}: {polyline:?} turns at the crossing");
            }
        }
    }
}

/// Every segment ends up in exactly one polyline: none is dropped at a branch point where three
/// branches meet, and the open branches run from the branch point to their own ends.
#[test]
fn a_three_way_branch_point_keeps_every_segment() {
    let centre = Point3::new(0.0, 0.0, 0.0);
    let ends = [Point3::new(1.0, 0.0, 0.0), Point3::new(-1.0, 0.0, 0.0), Point3::new(0.0, 1.0, 0.0)];
    let mut lines = Vec::new();
    for end in ends {
        lines.push((centre, centre + (end - centre) * 0.5));
        lines.push((centre + (end - centre) * 0.5, end));
    }
    let polylines = construct_polylines(&lines);
    assert_no_repeated_point(&polylines);
    let used: usize = polylines.iter().map(|p| p.len() - 1).sum();
    assert_eq!(used, lines.len(), "{polylines:?}");
    // The two collinear branches are one straight polyline; the third ends at the branch point.
    assert_eq!(polylines.len(), 2, "{polylines:?}");
    assert!(polylines.iter().any(|p| p.len() == 5 && p.iter().all(|q| q.y == 0.0)), "{polylines:?}");
}
