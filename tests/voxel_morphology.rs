use nodes::voxel_morphology::{Cell, Connectivity, MAX_CELL_INDEX, MAX_RADIUS, Operation, apply};
use std::collections::BTreeSet;
use std::time::Instant;

fn cube(lo: i64, hi: i64) -> BTreeSet<Cell> {
    let mut cells = BTreeSet::new();
    for x in lo..=hi {
        for y in lo..=hi {
            for z in lo..=hi {
                cells.insert([x, y, z]);
            }
        }
    }
    cells
}

fn run(
    cells: &BTreeSet<Cell>,
    op: Operation,
    radius: u32,
    connectivity: Connectivity,
) -> BTreeSet<Cell> {
    apply(cells, op, radius, connectivity, &|| false).unwrap()
}

// Independent dense oracle: evaluate the full radius ball directly, rather
// than generating one-step neighbors or repeating the production algorithm.
// The tested coordinates are safely inside this padded finite search region.
fn oracle(
    cells: &BTreeSet<Cell>,
    radius: i64,
    connectivity: Connectivity,
    dilate: bool,
) -> BTreeSet<Cell> {
    let mut ball = Vec::new();
    for p in cube(-radius, radius) {
        let distance = p.iter().map(|x| x.abs()).sum::<i64>();
        if connectivity == Connectivity::Full26 || distance <= radius {
            ball.push(p);
        }
    }
    let mut result = BTreeSet::new();
    for p in cube(-8, 8) {
        let occupied = |q: &Cell| cells.contains(&[p[0] - q[0], p[1] - q[1], p[2] - q[2]]);
        let is_occupied = if dilate {
            ball.iter().any(occupied)
        } else {
            ball.iter().all(occupied)
        };
        if is_occupied {
            result.insert(p);
        }
    }
    result
}

#[test]
fn single_cell_has_analytic_balls() {
    let cell = BTreeSet::from([[0, 0, 0]]);
    let cross = BTreeSet::from([
        [0, 0, 0],
        [-1, 0, 0],
        [1, 0, 0],
        [0, -1, 0],
        [0, 1, 0],
        [0, 0, -1],
        [0, 0, 1],
    ]);
    let grown = run(&cell, Operation::Dilate, 1, Connectivity::Faces6);
    assert_eq!(grown, cross);
    assert_eq!(
        run(&cell, Operation::Dilate, 2, Connectivity::Faces6).len(),
        25
    );
    assert_eq!(
        run(&cell, Operation::Dilate, 2, Connectivity::Full26),
        cube(-2, 2)
    );
    assert!(run(&cell, Operation::Erode, 1, Connectivity::Faces6).is_empty());
}

#[test]
fn opening_removes_spur_and_closing_fills_cavity() {
    let solid = cube(-1, 1);
    let mut spurred = solid.clone();
    spurred.insert([2, 0, 0]);
    let mut hollow = solid.clone();
    hollow.remove(&[0, 0, 0]);
    let opened = run(&spurred, Operation::Open, 1, Connectivity::Full26);
    let closed = run(&hollow, Operation::Close, 1, Connectivity::Full26);
    assert_eq!(opened, solid);
    assert_eq!(closed, solid);
    assert!(opened.is_subset(&spurred));
    assert!(closed.is_superset(&hollow));
    let reopened = run(&opened, Operation::Open, 1, Connectivity::Full26);
    let reclosed = run(&closed, Operation::Close, 1, Connectivity::Full26);
    assert_eq!(reopened, opened);
    assert_eq!(reclosed, closed);
    assert_eq!(spurred.len(), 28);
    assert_eq!(hollow.len(), 26);
}

#[test]
fn all_operations_match_independent_dense_oracle() {
    let mut shape = cube(-2, 2);
    shape.remove(&[0, 0, 0]);
    shape.remove(&[-2, -2, -2]);
    shape.insert([3, 0, 0]);
    shape.insert([-4, 1, 1]);
    for connectivity in [Connectivity::Faces6, Connectivity::Full26] {
        for radius in [0, 1, 2] {
            let d = oracle(&shape, i64::from(radius), connectivity, true);
            let e = oracle(&shape, i64::from(radius), connectivity, false);
            for (op, expected) in [
                (Operation::Dilate, d.clone()),
                (Operation::Erode, e.clone()),
                (
                    Operation::Open,
                    oracle(&e, i64::from(radius), connectivity, true),
                ),
                (
                    Operation::Close,
                    oracle(&d, i64::from(radius), connectivity, false),
                ),
            ] {
                assert_eq!(run(&shape, op, radius, connectivity), expected);
            }
        }
    }
}

#[test]
fn empty_identity_negative_coordinates_and_limits() {
    let shape = BTreeSet::from([[-9, -2, -3], [-8, -2, -3]]);
    let empty = BTreeSet::new();
    for op in [
        Operation::Dilate,
        Operation::Erode,
        Operation::Open,
        Operation::Close,
    ] {
        assert_eq!(run(&shape, op, 0, Connectivity::Faces6), shape);
        assert_eq!(run(&empty, op, 2, Connectivity::Full26), empty);
    }
    let shifted = BTreeSet::from([[0, 0, 0], [1, 0, 0]]);
    let expected: BTreeSet<_> = run(&shifted, Operation::Dilate, 1, Connectivity::Faces6)
        .into_iter()
        .map(|[x, y, z]| [x - 9, y - 2, z - 3])
        .collect();
    let grown = run(&shape, Operation::Dilate, 1, Connectivity::Faces6);
    assert_eq!(grown, expected);
    let edge = BTreeSet::from([[MAX_CELL_INDEX, 0, 0]]);
    assert!(apply(&edge, Operation::Dilate, 1, Connectivity::Faces6, &|| false).is_err());
    assert!(run(&edge, Operation::Erode, 1, Connectivity::Faces6).is_empty());
    let invalid = BTreeSet::from([[i64::MIN, 0, 0]]);
    assert!(
        apply(&invalid, Operation::Erode, 0, Connectivity::Faces6, &|| {
            false
        })
        .is_err()
    );
    assert!(
        apply(
            &shape,
            Operation::Dilate,
            MAX_RADIUS + 1,
            Connectivity::Faces6,
            &|| false
        )
        .is_err()
    );
    let polls = std::cell::Cell::new(0);
    let stop = || {
        polls.set(polls.get() + 1);
        polls.get() >= 5
    };
    assert!(
        apply(
            &cube(0, 9),
            Operation::Close,
            2,
            Connectivity::Full26,
            &stop
        )
        .is_err()
    );
}

#[test]
fn large_dense_and_sparse_performance_fixture() {
    let dense = cube(0, 63);
    let start = Instant::now();
    let dilated = run(&dense, Operation::Dilate, 1, Connectivity::Faces6);
    let dilation_time = start.elapsed();
    assert_eq!(dilated.len(), 64_usize.pow(3) + 6 * 64_usize.pow(2));
    let start = Instant::now();
    let eroded = run(&dense, Operation::Erode, 1, Connectivity::Faces6);
    let erosion_time = start.elapsed();
    assert_eq!(eroded, cube(1, 62));

    // 32^3 separated cells: their radius-one crosses do not intersect.
    let sparse: BTreeSet<_> = cube(0, 31)
        .into_iter()
        .map(|[x, y, z]| [4 * x, 4 * y, 4 * z])
        .collect();
    let start = Instant::now();
    let grown = run(&sparse, Operation::Dilate, 1, Connectivity::Faces6);
    let sparse_time = start.elapsed();
    assert_eq!(grown.len(), 7 * sparse.len());
    eprintln!(
        "dense {} -> {} / {} cells: dilation {:?}, erosion {:?}; sparse {} -> {} cells: {:?}",
        dense.len(),
        dilated.len(),
        eroded.len(),
        dilation_time,
        erosion_time,
        sparse.len(),
        grown.len(),
        sparse_time
    );
    // Informational timings, not a hardware-dependent pass/fail threshold.
}
