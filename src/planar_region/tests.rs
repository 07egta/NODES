use super::*;

const STOP: &dyn Fn() -> bool = &|| false;

fn square(x: f64, y: f64, size: f64) -> Vec<Point2> {
    vec![[x, y], [x + size, y], [x + size, y + size], [x, y + size]]
}

fn region(rings: &[Vec<Point2>]) -> Region {
    Region::from_contours(Grid::new(1.0).unwrap(), rings, Fill::EvenOdd, STOP).unwrap()
}

fn mesh_area(mesh: &PlanarMesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.vertices[i]);
            ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) * 0.5
        })
        .sum()
}

#[test]
fn rectangles_boolean_area_identity_and_repeatability() {
    let a = region(&[square(0., 0., 10.)]);
    let b = region(&[square(5., 0., 10.)]);
    let union = a.boolean(&b, Boolean::Union, STOP).unwrap();
    let difference = a.boolean(&b, Boolean::Difference, STOP).unwrap();
    let intersection = a.boolean(&b, Boolean::Intersection, STOP).unwrap();
    assert_eq!(union.twice_grid_area(), 300);
    assert_eq!(difference.twice_grid_area(), 100);
    assert_eq!(intersection.twice_grid_area(), 100);
    assert_eq!(union.area() + intersection.area(), a.area() + b.area());
    assert_eq!(union, b.boolean(&a, Boolean::Union, STOP).unwrap());
    assert_eq!(
        intersection,
        b.boolean(&a, Boolean::Intersection, STOP).unwrap()
    );
    for r in [union, difference, intersection] {
        let mesh = r.triangulate(STOP).unwrap();
        assert_eq!(mesh_area(&mesh), r.area());
        assert_eq!(mesh, r.triangulate(STOP).unwrap());
    }
}

#[test]
fn hole_and_island_winding_and_triangulation() {
    let outer = square(0., 0., 100.);
    let hole = square(10., 10., 80.);
    let island = square(40., 40., 20.);
    let r = region(&[outer.clone(), hole.clone(), island.clone()]);
    assert_eq!(r.area(), 4000.);
    assert_eq!(r.locate([5., 5.]).unwrap(), Location::Inside);
    assert_eq!(r.locate([20., 20.]).unwrap(), Location::Outside);
    assert_eq!(r.locate([50., 50.]).unwrap(), Location::Inside);
    assert_eq!(r.locate([10., 20.]).unwrap(), Location::Boundary);
    assert_eq!(r.locate([-1., 50.]).unwrap(), Location::Outside);
    assert!(r.boundary_report().disjoint_loops());
    let info = r.contour_info(STOP).unwrap();
    assert_eq!(info.len(), 3);
    assert_eq!(info[0].parent, None);
    assert_eq!(info[1].parent, Some(0));
    assert_eq!(info[2].parent, Some(1));
    assert_eq!(info[2].depth, 2);
    assert!(info[1].is_hole());
    assert!(!info[2].is_hole());
    let mesh = r.triangulate(STOP).unwrap();
    assert_eq!(mesh_area(&mesh), 4000.);
    let reversed: Vec<_> = [island, hole, outer]
        .into_iter()
        .map(|mut ring| {
            ring.reverse();
            ring.rotate_left(1);
            ring
        })
        .collect();
    assert_eq!(r, region(&reversed));
    let filled = Region::from_contours(r.grid(), &reversed, Fill::NonZero, STOP).unwrap();
    assert_eq!(filled.area(), 10000.);
}

#[test]
fn touching_edges_points_and_empty_operands() {
    let a = region(&[square(0., 0., 10.)]);
    let b = region(&[square(10., 0., 10.)]);
    let c = region(&[square(10., 10., 10.)]);
    let empty = a.boolean(&b, Boolean::Intersection, STOP).unwrap();
    assert!(empty.is_empty());
    assert!(empty.triangulate(STOP).unwrap().triangles.is_empty());
    assert_eq!(a.boolean(&empty, Boolean::Union, STOP).unwrap(), a);
    assert_eq!(empty.boolean(&a, Boolean::Union, STOP).unwrap(), a);
    assert_eq!(empty.boolean(&a, Boolean::Difference, STOP).unwrap(), empty);
    assert_eq!(a.boolean(&empty, Boolean::Difference, STOP).unwrap(), a);
    assert_eq!(
        a.boolean(&empty, Boolean::Intersection, STOP).unwrap(),
        empty
    );
    let joined = a.boolean(&b, Boolean::Union, STOP).unwrap();
    assert_eq!(joined.area(), 200.);
    assert!(joined.boundary_report().disjoint_loops());
    let point_joined = a.boolean(&c, Boolean::Union, STOP).unwrap();
    assert_eq!(point_joined.area(), 200.);
    assert!(point_joined.boundary_report().point_contact);
    assert_eq!(point_joined.locate([10., 10.]).unwrap(), Location::Boundary);
    assert_eq!(mesh_area(&point_joined.triangulate(STOP).unwrap()), 200.);
    assert!(
        a.boolean(&c, Boolean::Intersection, STOP)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn explicit_self_crossing_repair_and_strict_validation() {
    let grid = Grid::new(1.).unwrap();
    let bow = vec![[0., 0.], [4., 4.], [0., 4.], [4., 0.]];
    assert!(
        grid.validate_contours(std::slice::from_ref(&bow), STOP)
            .is_err()
    );
    let repaired = Region::from_contours(grid, &[bow], Fill::EvenOdd, STOP).unwrap();
    assert_eq!(repaired.area(), 8.);
    assert!(repaired.boundary_report().point_contact);
    assert_eq!(mesh_area(&repaired.triangulate(STOP).unwrap()), 8.);
    let mut duplicate = square(0., 0., 10.);
    duplicate.insert(1, duplicate[0]);
    duplicate.push(duplicate[0]);
    assert!(
        grid.validate_contours(std::slice::from_ref(&duplicate), STOP)
            .is_ok()
    );
    assert_eq!(region(&[duplicate]).area(), 100.);
    assert!(
        grid.validate_contours(&[square(0., 0., 10.), square(10., 1., 5.)], STOP)
            .is_err()
    );
    let backtrack = vec![[0., 0.], [5., 0.], [1., 0.], [5., 5.], [0., 5.]];
    assert!(grid.validate_contours(&[backtrack], STOP).is_err());
}

#[test]
fn tiny_regions_invalid_grid_and_cancellation() {
    let grid = Grid::new(1e-9).unwrap();
    let a = Region::from_contours(grid, &[square(0., 0., 1e-7)], Fill::EvenOdd, STOP).unwrap();
    let b = Region::from_contours(grid, &[square(2e-8, 2e-8, 6e-8)], Fill::EvenOdd, STOP).unwrap();
    let r = a.boolean(&b, Boolean::Difference, STOP).unwrap();
    assert_eq!(r.twice_grid_area(), 12800);
    assert!((r.area() - 6.4e-15).abs() < 1e-28);
    assert!((mesh_area(&r.triangulate(STOP).unwrap()) - r.area()).abs() < 1e-28);
    assert!(Grid::new(0.).is_err());
    assert!(Grid::new(f64::NAN).is_err());
    assert!(
        Region::from_contours(
            grid,
            &[vec![[0., 0.], [0.2e-9, 0.], [0., 1e-8]]],
            Fill::EvenOdd,
            STOP,
        )
        .is_err()
    );
    assert!(
        grid.validate_contours(&[square(0., 0., 1e6)], STOP)
            .is_err()
    );
    assert!(
        grid.validate_contours(&[square(f64::NAN, 0., 1.)], STOP)
            .is_err()
    );
    assert!(
        grid.validate_contours(&[vec![[0., 0.]; MAX_REGION_VERTICES + 1]], STOP)
            .is_err()
    );
    assert!(r.triangulate(&|| true).is_err());
    assert!(r.boolean(&a, Boolean::Union, &|| true).is_err());
    assert!(r.boolean(&region(&[]), Boolean::Union, STOP).is_err());
}

#[test]
fn arbitrary_plane_far_from_origin() {
    let frame = PlaneFrame::new([1e8, -1e8, 2e8], [1., 1., 0.], [-1., 1., 2.]).unwrap();
    let grid = Grid::new(1e-5).unwrap();
    let projected: Vec<_> = square(0., 0., 10.)
        .into_iter()
        .map(|p| frame.project(frame.lift(p).unwrap(), 1e-6).unwrap())
        .collect();
    let r = Region::from_contours(grid, &[projected], Fill::EvenOdd, STOP).unwrap();
    assert!((r.area() - 100.).abs() < 1e-10);
    let mut off = frame.lift([1., 2.]).unwrap();
    off[2] += 1.;
    assert!(frame.project(off, 1e-6).is_err());
    assert!(PlaneFrame::new([0.; 3], [1., 0., 0.], [2., 0., 0.]).is_err());
}

#[test]
fn deterministic_integer_rectangle_campaign() {
    for dx in -12i32..=12 {
        for dy in -12i32..=12 {
            let a = region(&[square(0., 0., 10.)]);
            let b = region(&[square(f64::from(dx), f64::from(dy), 10.)]);
            let expected = (10 - dx.abs()).max(0) * (10 - dy.abs()).max(0);
            let intersect = a.boolean(&b, Boolean::Intersection, STOP).unwrap();
            let union = a.boolean(&b, Boolean::Union, STOP).unwrap();
            let difference = a.boolean(&b, Boolean::Difference, STOP).unwrap();
            assert_eq!(intersect.area(), f64::from(expected));
            assert_eq!(union.area(), f64::from(200 - expected));
            assert_eq!(difference.area(), f64::from(100 - expected));
            assert_eq!(mesh_area(&union.triangulate(STOP).unwrap()), union.area());
        }
    }
}

#[test]
fn tangent_at_edge_interior_and_tangent_hole() {
    let a = region(&[square(0., 0., 10.)]);
    let b = region(&[vec![[10., 5.], [15., 3.], [15., 7.]]]);
    let joined = a.boolean(&b, Boolean::Union, STOP).unwrap();
    assert_eq!(joined.area(), 110.);
    assert!(joined.boundary_report().point_contact);
    assert_eq!(mesh_area(&joined.triangulate(STOP).unwrap()), 110.);
    let cutter = region(&[vec![[0., 5.], [3., 3.], [3., 7.]]]);
    let cut = a.boolean(&cutter, Boolean::Difference, STOP).unwrap();
    assert_eq!(cut.area(), 94.);
    assert!(cut.boundary_report().point_contact);
    assert_eq!(mesh_area(&cut.triangulate(STOP).unwrap()), 94.);
    assert_eq!(
        cut.contour_info(STOP)
            .unwrap()
            .iter()
            .filter(|c| c.is_hole())
            .count(),
        1
    );
}

#[test]
fn diagonal_intersection_and_large_grid_translation() {
    for offset in [0., 999_999_999_900.] {
        let a = region(&[vec![
            [offset, offset],
            [offset + 8., offset],
            [offset, offset + 8.],
        ]]);
        let b = region(&[square(offset + 2., offset + 2., 4.)]);
        let intersection = a.boolean(&b, Boolean::Intersection, STOP).unwrap();
        let union = a.boolean(&b, Boolean::Union, STOP).unwrap();
        let difference = a.boolean(&b, Boolean::Difference, STOP).unwrap();
        assert_eq!(intersection.area(), 8.);
        assert_eq!(union.area(), 40.);
        assert_eq!(difference.area(), 24.);
        for r in [intersection, union, difference] {
            assert_eq!(mesh_area(&r.triangulate(STOP).unwrap()), r.area());
        }
    }
}

#[test]
fn crossing_through_shared_vertices_is_not_tangency() {
    let a = vec![[0., 0.], [5., 0.], [5., 5.], [0., 5.]];
    let b = vec![[0., 0.], [2., 1.], [5., 5.], [7., 2.]];
    assert!(
        Grid::new(1.)
            .unwrap()
            .validate_contours(&[a, b], STOP)
            .is_err()
    );
}
