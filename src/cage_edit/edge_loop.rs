// SPDX-License-Identifier: MIT
// Portions Copyright (c) 2026 SolidCraft contributors.
// Adapted from SolidCraft Forms' edge_loop (MIT chosen for this reuse):
// https://github.com/tangency-labs/solidcraft/blob/ca720fa791dbd50fbadcda6916574ae11872b529/crates/ui-egui/src/forms_prototype/selection.rs#L110-L148
// Keep the upstream copyright and license notice when distributing this source.
// NODES changes: u32 control cage IDs, seed canonicalization, cap uniqueness scan at two.
use std::collections::{BTreeMap, BTreeSet};

type Edge = [u32; 2];

fn edge(a: u32, b: u32) -> Edge {
    [a.min(b), a.max(b)]
}

/// Expand a picked control-cage edge only through unambiguous continuation.
/// Accept a validated cage's logical faces, never render/preview triangles.
/// Selection-only: no geometry or mesh is modified.
fn edge_loop(faces: &[Vec<u32>], seed: Edge) -> BTreeSet<Edge> {
    let seed = edge(seed[0], seed[1]);
    let mut uses: BTreeMap<Edge, BTreeSet<usize>> = BTreeMap::new();
    let mut incident: BTreeMap<u32, BTreeSet<Edge>> = BTreeMap::new();
    for (id, face) in faces.iter().enumerate() {
        for (&a, &b) in face
            .iter()
            .zip(face.iter().cycle().skip(1))
            .take(face.len())
        {
            let e = edge(a, b);
            uses.entry(e).or_default().insert(id);
            incident.entry(a).or_default().insert(e);
            incident.entry(b).or_default().insert(e);
        }
    }
    if !uses.contains_key(&seed) {
        return BTreeSet::new();
    }
    let mut selected = BTreeSet::new();
    let mut pending = vec![seed];
    while let Some(e) = pending.pop() {
        if !selected.insert(e) {
            continue;
        }
        for v in e {
            let candidates: Vec<_> = incident
                .get(&v)
                .into_iter()
                .flatten()
                .copied()
                .filter(|other| {
                    *other != e
                        && uses
                            .get(&e)
                            .zip(uses.get(other))
                            .is_some_and(|(a, b)| a.is_disjoint(b))
                })
                .take(2)
                .collect();
            if candidates.len() == 1
                && let Some(&next) = candidates.first()
            {
                pending.push(next);
            }
        }
    }
    selected
}

/** Convert to the exact index order used by the cage overlay and edit commands. */
pub(super) fn expand(
    faces: &[Vec<u32>],
    display_edges: &[(u32, u32)],
    seed_index: usize,
) -> BTreeSet<usize> {
    let Some(&(a, b)) = display_edges.get(seed_index) else {
        return BTreeSet::new();
    };
    let picked = edge_loop(faces, [a, b]);
    display_edges
        .iter()
        .enumerate()
        .filter_map(|(i, &(p, q))| picked.contains(&edge(p, q)).then_some(i))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordered_edges(faces: &[Vec<u32>]) -> Vec<(u32, u32)> {
        faces
            .iter()
            .flat_map(|f| f.iter().zip(f.iter().cycle().skip(1)).take(f.len()))
            .map(|(&a, &b)| (a.min(b), a.max(b)))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    fn selected_edges(faces: &[Vec<u32>], key: Edge) -> BTreeSet<Edge> {
        let order = ordered_edges(faces);
        let seed = order.iter().position(|&(a, b)| edge(a, b) == key).unwrap();
        expand(faces, &order, seed)
            .into_iter()
            .map(|i| edge(order[i].0, order[i].1))
            .collect()
    }

    #[test]
    fn open_quad_grid_stops_at_endpoints_without_mutating_faces() {
        let faces: Vec<_> = (0..3)
            .flat_map(|j| {
                (0..4).map(move |i| {
                    let a = j * 5 + i;
                    vec![a, a + 1, a + 6, a + 5]
                })
            })
            .collect();
        let before = faces.clone();
        assert_eq!(
            selected_edges(&faces, [7, 12]),
            BTreeSet::from([[2, 7], [7, 12], [12, 17]])
        );
        assert_eq!(faces, before);
        assert!(expand(&faces, &[(7, 12)], 1).is_empty());
        assert!(expand(&faces, &[(100, 101)], 0).is_empty());
    }

    #[test]
    fn periodic_cylinder_wraps_once_and_preserves_overlay_edge_indices() {
        let faces: Vec<_> = (0..3)
            .flat_map(|j| {
                (0..8).map(move |i| {
                    let next = (i + 1) % 8;
                    vec![j * 8 + i, j * 8 + next, (j + 1) * 8 + next, (j + 1) * 8 + i]
                })
            })
            .collect();
        let expected = (0..8).map(|i| edge(8 + i, 8 + (i + 1) % 8)).collect();
        assert_eq!(selected_edges(&faces, [9, 10]), expected);
        let order = [(3, 6), (10, 9), (17, 16), (8, 15), (9, 8)];
        assert_eq!(expand(&faces, &order, 1), BTreeSet::from([1, 3, 4]));
    }

    #[test]
    fn extraordinary_pole_stops_instead_of_choosing_an_arbitrary_branch() {
        let faces: Vec<_> = (0..5)
            .map(|i| vec![0, 1 + i, 6 + i, 1 + (i + 1) % 5])
            .collect();
        assert_eq!(selected_edges(&faces, [0, 1]), BTreeSet::from([[0, 1]]));
    }
}
