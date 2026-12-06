//! Catmull-Clark limit positions at control vertices (not a surface tessellator).
use super::{Cage, MAX_CAGE_VERTICES, MAX_PREVIEW_FACES, MAX_SHARPNESS, P3, R, Stop, kb_stop, key};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Ring {
    neighbors: Vec<u32>,
    boundary: Vec<u32>,
    diagonals: Vec<u32>,
}

impl Cage {
    /// Limit positions corresponding to the original general-cage vertex IDs.
    ///
    /// Smooth manifold quad rings use the Catmull-Clark limit stencil; two
    /// sharp/boundary edges use the cubic crease stencil, and corners stay fixed.
    /// Non-quads and finite sharpness are refined first, within existing budgets.
    /// Grid/T-spline cages, permanent darts, and non-manifold rings are rejected
    /// explicitly. This does not evaluate arbitrary face UVs or surface normals.
    pub fn limit_vertices(&self, stop: Stop) -> R<Vec<P3>> {
        kb_stop(stop)?;
        if self.grid.is_some() || self.ts.is_some() {
            return Err("一般 SubD ケージの極限頂点のみ評価できます。".into());
        }
        let count = self.vertices.len();
        let mut cage = self.clone();
        let mut rings = cage.limit_rings(stop)?;
        while cage.faces.iter().any(|f| f.len() != 4)
            || cage.semi_sharp.values().any(|&w| w > 0.)
        {
            kb_stop(stop)?;
            cage = cage.catmull_clark(stop, MAX_CAGE_VERTICES)?;
            rings = cage.limit_rings(stop)?;
        }

        let mut result = Vec::with_capacity(count);
        for (i, ring) in rings.iter().take(count).enumerate() {
            kb_stop(stop)?;
            let p = cage.vertices[i];
            let sharp: Vec<u32> = ring
                .neighbors
                .iter()
                .copied()
                .filter(|&j| {
                    ring.boundary.contains(&j) || cage.creases.contains(&key(i as u32, j))
                })
                .collect();
            let position = match sharp.as_slice() {
                [] if ring.neighbors.is_empty() => p,
                [] => {
                    let n = ring.neighbors.len() as f64;
                    // n² P + 4 Σ N + Σ D, divided by n(n+5).
                    // Accumulate local differences for translation stability.
                    std::array::from_fn(|axis| {
                        let edges: f64 = ring
                            .neighbors
                            .iter()
                            .map(|&j| cage.vertices[j as usize][axis] - p[axis])
                            .sum();
                        let diagonals: f64 = ring
                            .diagonals
                            .iter()
                            .map(|&j| cage.vertices[j as usize][axis] - p[axis])
                            .sum();
                        p[axis] + (4. * edges + diagonals) / (n * (n + 5.))
                    })
                }
                [_] => return Err("単一の永久折り目（dart）の極限頂点は未対応です。".into()),
                [a, b] => std::array::from_fn(|axis| {
                    p[axis]
                        + ((cage.vertices[*a as usize][axis] - p[axis])
                            + (cage.vertices[*b as usize][axis] - p[axis]))
                            / 6.
                }),
                _ => p,
            };
            result.push(position);
        }
        Ok(result)
    }

    // A manifold vertex link is one cycle (interior) or one path (boundary).
    // Checking only edge incidence would miss two disjoint fans at a vertex.
    fn limit_rings(&self, stop: Stop) -> R<Vec<Ring>> {
        if self.refined_face_count() > MAX_PREVIEW_FACES {
            return Err("極限頂点評価の面数上限を超えています。".into());
        }
        let mut corners = vec![Vec::new(); self.vertices.len()];
        for face in &self.faces {
            kb_stop(stop)?;
            let n = face.len();
            if n < 3
                || face.iter().any(|&v| v as usize >= corners.len())
                || face.iter().copied().collect::<BTreeSet<_>>().len() != n
            {
                return Err("ケージの面に無効または重複した頂点があります。".into());
            }
            for (k, &v) in face.iter().enumerate() {
                kb_stop(stop)?;
                corners[v as usize].push((
                    face[(k + n - 1) % n],
                    face[(k + 1) % n],
                    face[(k + 2) % n],
                ));
            }
        }

        let mut rings = Vec::with_capacity(corners.len());
        for corner in corners {
            kb_stop(stop)?;
            if corner.is_empty() {
                rings.push(Ring::default());
                continue;
            }
            let mut adj: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
            let mut diagonals = Vec::with_capacity(corner.len());
            for (a, b, d) in corner {
                kb_stop(stop)?;
                for (from, to) in [(a, b), (b, a)] {
                    let link = adj.entry(from).or_default();
                    if link.len() >= 2 || link.contains(&to) {
                        return Err("ケージの頂点近傍が多様体ではありません。".into());
                    }
                    link.push(to);
                }
                diagonals.push(d);
            }
            let neighbors: Vec<u32> = adj.keys().copied().collect();
            let boundary: Vec<u32> = adj
                .iter()
                .filter_map(|(&v, link)| (link.len() == 1).then_some(v))
                .collect();
            if !(boundary.len() == 2 || (boundary.is_empty() && neighbors.len() >= 3)) {
                return Err("ケージの境界頂点が正しくありません。".into());
            }
            let mut visited = BTreeSet::new();
            let mut pending = vec![neighbors[0]];
            while let Some(v) = pending.pop() {
                kb_stop(stop)?;
                if visited.insert(v) {
                    if let Some(link) = adj.get(&v) {
                        pending.extend(link.iter().copied());
                    }
                }
            }
            if visited.len() != neighbors.len() {
                return Err("ケージの頂点に分離した面の扇があります。".into());
            }
            rings.push(Ring {
                neighbors,
                boundary,
                diagonals,
            });
        }

        for &(a, b) in self.creases.iter().chain(self.semi_sharp.keys()) {
            kb_stop(stop)?;
            if a >= b
                || !rings
                    .get(a as usize)
                    .is_some_and(|r| r.neighbors.binary_search(&b).is_ok())
            {
                return Err("ケージの折り目が実在する辺を参照していません。".into());
            }
        }
        if self
            .semi_sharp
            .values()
            .any(|w| !(0. ..=MAX_SHARPNESS).contains(w))
        {
            return Err("ケージの有限折り目の重みが無効です。".into());
        }
        Ok(rings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: P3, b: P3) {
        for axis in 0..3 {
            assert!((a[axis] - b[axis]).abs() < 1e-9, "{a:?} != {b:?}");
        }
    }

    #[test]
    fn cube_limit_matches_analytic_valence_three_and_refinement() {
        let no = &|| false;
        let cube = Cage::box_cage(40., 40., 40., no).unwrap();
        let limit = cube.limit_vertices(no).unwrap();
        close(limit[0], [-10., -10., 10.]);
        let mut refined = cube;
        let mut error = 10.;
        for expected in [10. / 9., 5. / 27., 5. / 162.] {
            refined = refined.catmull_clark(no, MAX_CAGE_VERTICES).unwrap();
            close(refined.limit_vertices(no).unwrap()[0], limit[0]);
            let e = (refined.vertices[0][0] - limit[0][0]).abs();
            assert!((e - expected).abs() < 1e-9);
            assert!(e < error);
            error = e;
        }
    }

    #[test]
    fn boundary_and_unused_vertices_remain_consistent() {
        let no = &|| false;
        let cage = Cage::from_stored(
            vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [1., 1., 0.],
                [0., 1., 0.],
                [3., 4., 5.],
            ],
            vec![vec![0, 1, 2, 3]],
            BTreeSet::new(),
            BTreeMap::new(),
            no,
        )
        .unwrap();
        let limit = cage.limit_vertices(no).unwrap();
        close(limit[0], [1. / 6., 1. / 6., 0.]);
        close(limit[4], [3., 4., 5.]);
        let refined = cage.catmull_clark(no, MAX_CAGE_VERTICES).unwrap();
        close(refined.vertices[4], [3., 4., 5.]);
        close(refined.limit_vertices(no).unwrap()[0], limit[0]);
    }

    #[test]
    fn sculptural_five_quad_canopy_has_exact_extraordinary_limit() {
        let no = &|| false;
        // An open five-petal canopy with a raised valence-five centre.
        let mut points = vec![[0., 0., 2.]];
        for i in 0..5 {
            let angle = std::f64::consts::TAU * i as f64 / 5.;
            points.push([angle.cos(), angle.sin(), 0.]);
        }
        for i in 0..5 {
            let angle = std::f64::consts::TAU * (i as f64 + 0.5) / 5.;
            points.push([2. * angle.cos(), 2. * angle.sin(), 0.]);
        }
        let faces = (0u32..5)
            .map(|i| vec![0, i + 1, i + 6, (i + 1) % 5 + 1])
            .collect();
        let cage = Cage::from_stored(points, faces, BTreeSet::new(), BTreeMap::new(), no).unwrap();
        let limit = cage.limit_vertices(no).unwrap();
        close(limit[0], [0., 0., 1.]);
        let refined = cage.catmull_clark(no, MAX_CAGE_VERTICES).unwrap();
        close(refined.limit_vertices(no).unwrap()[0], limit[0]);
    }

    #[test]
    fn finite_sharpness_and_hard_corners() {
        let no = &|| false;
        let cube = Cage::box_cage(8., 8., 8., no).unwrap();
        let edges = cube.edges();
        let incident: Vec<_> = edges
            .iter()
            .enumerate()
            .filter_map(|(i, &(a, b))| (a == 0 || b == 0).then_some(i))
            .collect();
        let finite = cube.semi_sharp_crease(&incident[..2], 1.5, no).unwrap();
        let refined = finite
            .catmull_clark(no, MAX_CAGE_VERTICES)
            .unwrap()
            .catmull_clark(no, MAX_CAGE_VERTICES)
            .unwrap();
        close(
            finite.limit_vertices(no).unwrap()[0],
            refined.limit_vertices(no).unwrap()[0],
        );
        let dart = cube.crease(&incident[..1], no).unwrap();
        assert!(dart.limit_vertices(no).is_err());
        let corner = cube.crease(&incident, no).unwrap();
        // Endpoints of the three crease edges are darts, so the entire result
        // is rejected rather than silently evaluating them with a smooth mask.
        assert!(corner.limit_vertices(no).is_err());
        let all: Vec<_> = (0..edges.len()).collect();
        let hard = cube.crease(&all, no).unwrap();
        assert_eq!(hard.limit_vertices(no).unwrap(), cube.vertices);
    }

    #[test]
    fn non_manifold_vertex_and_cancellation_are_rejected() {
        let no = &|| false;
        let cage = Cage::from_stored(
            vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [1., 1., 0.],
                [0., 1., 0.],
                [-1., 0., 0.],
                [-1., -1., 0.],
                [0., -1., 0.],
            ],
            vec![vec![0, 1, 2, 3], vec![0, 4, 5, 6]],
            BTreeSet::new(),
            BTreeMap::new(),
            no,
        )
        .unwrap();
        assert!(cage.limit_vertices(no).is_err());
        let cube = Cage::box_cage(8., 8., 8., no).unwrap();
        assert!(cube.limit_vertices(&|| true).is_err());
    }
}
