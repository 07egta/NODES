//! Mixed crease lineage on an open, folded two-quad cage.
//! These checks use control topology, not the triangulated preview or private refinement code.
use nodes::subd::Cage;
use std::collections::{BTreeMap, BTreeSet};

type Edge = (u32, u32);

fn go() -> bool {
    false
}

fn folded_strip(hard: BTreeSet<Edge>, finite: BTreeMap<Edge, f64>) -> Cage {
    Cage::from_stored(
        vec![
            [0., 0., 0.],
            [2., 0., 0.],
            [4., 0., 4.],
            [0., 2., 0.],
            [2., 2., 0.],
            [4., 2., 4.],
        ],
        vec![vec![0, 1, 4, 3], vec![1, 2, 5, 4]],
        hard,
        finite,
        &go,
    )
    .unwrap()
}

fn incidence(cage: &Cage) -> BTreeMap<Edge, usize> {
    let mut counts = BTreeMap::new();
    for face in cage.faces() {
        for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
            *counts.entry((a.min(b), a.max(b))).or_insert(0) += 1;
        }
    }
    counts
}

fn boundary(counts: &BTreeMap<Edge, usize>) -> BTreeSet<Edge> {
    counts
        .iter()
        .filter_map(|(&edge, &count)| (count == 1).then_some(edge))
        .collect()
}

// Identify the unique new vertex adjacent to both old endpoints by face incidence.
// No assumption about the order of newly allocated edge or face vertices.
fn children(edge: Edge, old_count: usize, new_edges: &BTreeSet<Edge>) -> [Edge; 2] {
    let (a, b) = edge;
    let mut mids = new_edges.iter().filter_map(|&(u, v)| {
        (u == a && v as usize >= old_count && new_edges.contains(&(b, v))).then_some(v)
    });
    let mid = mids.next().expect("missing edge descendant");
    assert!(mids.next().is_none(), "ambiguous descendants for {edge:?}");
    [(a, mid), (b, mid)]
}

fn split_all(
    edges: &BTreeSet<Edge>,
    old_count: usize,
    new_edges: &BTreeSet<Edge>,
) -> BTreeSet<Edge> {
    edges
        .iter()
        .flat_map(|&edge| children(edge, old_count, new_edges))
        .collect()
}

fn verify_step(old: &Cage, expected_counts: (usize, usize, usize)) -> Cage {
    let new = old.subdivide(&go).unwrap();
    let old_count = old.vertices().len();
    let old_boundary = boundary(&incidence(old));
    let new_incidence = incidence(&new);
    let new_edges = new_incidence.keys().copied().collect::<BTreeSet<_>>();
    let new_boundary = boundary(&new_incidence);

    assert_eq!(
        (new.vertices().len(), new.faces().len(), new_boundary.len()),
        expected_counts
    );
    assert!(new.faces().iter().all(|face| face.len() == 4));
    assert!(
        new_incidence
            .values()
            .all(|&count| count == 1 || count == 2)
    );
    assert_eq!(
        new_boundary,
        split_all(&old_boundary, old_count, &new_edges)
    );
    assert_eq!(
        new.creases(),
        &split_all(old.creases(), old_count, &new_edges)
    );

    let mut expected_finite = BTreeMap::new();
    for (&edge, &weight) in old.semi_sharp_edges() {
        if weight > 1. {
            for child in children(edge, old_count, &new_edges) {
                assert!(expected_finite.insert(child, weight - 1.).is_none());
            }
        }
    }
    assert_eq!(new.semi_sharp_edges(), &expected_finite);
    assert!(
        expected_finite
            .keys()
            .all(|edge| !new.creases().contains(edge))
    );
    new
}

fn near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 1e-12, "{actual:?} vs {expected:?}");
    }
}

#[test]
fn mixed_finite_seam_expires_without_losing_hard_or_implicit_boundary() {
    let hard = BTreeSet::from([(0, 1)]);
    let finite = BTreeMap::from([((1, 4), 2.5), ((4, 5), 1.)]);
    let base = folded_strip(hard.clone(), finite.clone());
    assert_eq!(base.creases(), &hard);
    assert_eq!(base.semi_sharp_edges(), &finite);
    assert_eq!(
        boundary(&incidence(&base)),
        BTreeSet::from([(0, 1), (0, 3), (1, 2), (2, 5), (3, 4), (4, 5)])
    );

    let first = verify_step(&base, (15, 8, 12));
    let second = verify_step(&first, (45, 32, 24));
    let third = verify_step(&second, (153, 128, 48));

    // The shared seam has two incident boundary edges at each endpoint.
    // Its first two levels act as a third fully sharp edge (corner).
    for cage in [&first, &second] {
        near(cage.vertices()[1], [2., 0., 0.]);
        near(cage.vertices()[4], [2., 2., 0.]);
    }
    // After two levels the boundary neighbors of vertex 1 are
    // (1.5,0,0) and (2.5,0,1). The 1/8 boundary stencil yields
    // (2,0,1/8), blended halfway toward the corner for residual 0.5.
    near(third.vertices()[1], [2., 0., 1. / 16.]);
    near(third.vertices()[4], [2., 2., 1. / 16.]);
    near(first.vertices()[0], [0.25, 0.25, 0.]);

    assert_eq!(first.semi_sharp_edges().len(), 2);
    assert_eq!(second.semi_sharp_edges().len(), 4);
    assert!(first.semi_sharp_edges().values().all(|&w| w == 1.5));
    assert!(second.semi_sharp_edges().values().all(|&w| w == 0.5));
    assert!(third.semi_sharp_edges().is_empty());
    assert_eq!(third.creases().len(), 8);
}

#[test]
fn permanent_seam_corners_survive_three_levels_with_finite_boundary_tag() {
    let hard = BTreeSet::from([(1, 4)]);
    let finite = BTreeMap::from([((0, 1), 2.)]);
    let base = folded_strip(hard.clone(), finite.clone());
    assert_eq!(base.creases(), &hard);
    assert_eq!(base.semi_sharp_edges(), &finite);

    let first = verify_step(&base, (15, 8, 12));
    let second = verify_step(&first, (45, 32, 24));
    let third = verify_step(&second, (153, 128, 48));

    for cage in [&first, &second, &third] {
        near(cage.vertices()[1], [2., 0., 0.]);
        near(cage.vertices()[4], [2., 2., 0.]);
        // Explicit hard descendants of the interior seam must not become boundary.
        assert!(cage.creases().is_disjoint(&boundary(&incidence(cage))));
    }
    assert_eq!(first.semi_sharp_edges().len(), 2);
    assert!(first.semi_sharp_edges().values().all(|&w| w == 1.));
    assert!(second.semi_sharp_edges().is_empty());
    assert!(third.semi_sharp_edges().is_empty());
    assert_eq!(third.creases().len(), 8);
}
