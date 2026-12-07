//! Broad phase for the sampled B-rep/B-rep intersection.
//! An integer box is the set of cells of the *previous* tolerance-dependent
//! grid, not a tighter geometric triangle box. The BVH accelerates exactly
//! that search; no new geometric rejection rule or solver is introduced.

use super::{Map2, Mesh, P3, R, Stop, limits, stopped, triangle, v3};
use solidcraft_geom::{Aabb3, Bvh};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CellBounds {
    lo: [i64; 3],
    hi: [i64; 3],
}

impl CellBounds {
    pub(super) fn from_triangle(tri: [P3; 3], cell: f64) -> Self {
        let key = |p: P3| p.map(|v| (v / cell).floor() as i64);
        Self {
            lo: key(tri[0].map2(tri[1], f64::min).map2(tri[2], f64::min)),
            hi: key(tri[0].map2(tri[1], f64::max).map2(tri[2], f64::max)),
        }
    }

    pub(super) fn count(self) -> i64 {
        (0..3)
            .map(|k| self.hi[k].saturating_sub(self.lo[k]).saturating_add(1))
            .fold(1i64, i64::saturating_mul)
    }

    fn aabb(self) -> Aabb3 {
        // Conversion is monotone, even beyond 2^53. Rounded boxes can
        // overlap spuriously, but cannot lose an integer overlap.
        Aabb3 {
            min: v3(self.lo.map(|v| v as f64)),
            max: v3(self.hi.map(|v| v as f64)),
        }
    }

    fn overlap(self, other: Self) -> Option<Self> {
        let lo = std::array::from_fn(|k| self.lo[k].max(other.lo[k]));
        let hi = std::array::from_fn(|k| self.hi[k].min(other.hi[k]));
        (0..3).all(|k| lo[k] <= hi[k]).then_some(Self { lo, hi })
    }
}

pub(super) struct MeshIntersectionIndex {
    bounds: Vec<Option<CellBounds>>,
    tree: Bvh,
}

impl MeshIntersectionIndex {
    pub(super) fn build(mesh: &Mesh, cell: f64, stop: Stop) -> R<Self> {
        let mut bounds = Vec::with_capacity(mesh.triangles.len());
        let mut boxes = Vec::with_capacity(mesh.triangles.len());
        let mut entries = 0usize;
        for t in &mesh.triangles {
            stopped(stop)?;
            let Some(tri) = triangle(mesh, t) else {
                bounds.push(None);
                boxes.push(Aabb3::EMPTY);
                continue;
            };
            let b = CellBounds::from_triangle(tri, cell);
            let count = b.count();
            // Preserve the legacy logical grid budgets, even though there
            // is no longer a physical grid allocation.
            if count > 4096 {
                return Err("交線の計算に必要な分割が大きすぎます。".into());
            }
            entries = entries.saturating_add(count as usize);
            if entries > limits::MAX_INTERSECTION_GRID_ENTRIES {
                return Err("交線の空間分割が大きすぎます。".into());
            }
            bounds.push(Some(b));
            boxes.push(b.aabb());
        }
        stopped(stop)?;
        let tree = Bvh::new(&boxes);
        stopped(stop)?;
        Ok(Self { bounds, tree })
    }

    /// Unique triangle IDs in the original grid's first-encounter order.
    /// The first shared cell is the componentwise maximum of the lower
    /// endpoints. Within a cell the old grid used mesh triangle order.
    /// Charge the exact old number of memberships to the pair budget.
    pub(super) fn candidates(
        &self,
        query: CellBounds,
        out: &mut Vec<([i64; 3], usize)>,
        pairs: &mut usize,
        stop: Stop,
    ) -> R<()> {
        stopped(stop)?;
        out.clear();
        let box_query = query.aabb();
        let failed = Cell::new(false);
        let mut result = Ok(());
        let mut visited = 0usize;
        self.tree.visit(
            |b| !failed.get() && b.meets(&box_query),
            |id| {
                if failed.get() {
                    return;
                }
                visited += 1;
                if visited.is_multiple_of(1024)
                    && let Err(e) = stopped(stop)
                {
                    result = Err(e);
                    failed.set(true);
                    return;
                }
                let j = id as usize;
                let Some(overlap) = self.bounds[j].and_then(|b| query.overlap(b)) else {
                    return;
                };
                *pairs = pairs.saturating_add(overlap.count() as usize);
                if *pairs > limits::MAX_INTERSECTION_PAIRS {
                    result = Err("交差候補が多すぎます。入力を分割してください。".into());
                    failed.set(true);
                    return;
                }
                out.push((overlap.lo, j));
            },
        );
        result?;
        stopped(stop)?;
        out.sort_unstable();
        stopped(stop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_bridge::{STOPPED, tol, triangle_triangle};
    use std::collections::{HashMap, HashSet};

    type Grid = HashMap<[i64; 3], Vec<usize>>;

    fn legacy_grid(mesh: &Mesh, cell: f64) -> Grid {
        let mut grid = Grid::new();
        for (i, t) in mesh.triangles.iter().enumerate() {
            let Some(tri) = triangle(mesh, t) else { continue };
            let CellBounds { lo, hi } = CellBounds::from_triangle(tri, cell);
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        grid.entry([x, y, z]).or_default().push(i);
                    }
                }
            }
        }
        grid
    }

    fn legacy_query(grid: &Grid, b: CellBounds, pairs: &mut usize) -> Vec<([i64; 3], usize)> {
        let mut tested = HashSet::new();
        let mut out = Vec::new();
        for x in b.lo[0]..=b.hi[0] {
            for y in b.lo[1]..=b.hi[1] {
                for z in b.lo[2]..=b.hi[2] {
                    let key = [x, y, z];
                    for &j in grid.get(&key).map(Vec::as_slice).unwrap_or(&[]) {
                        *pairs += 1;
                        if tested.insert(j) {
                            out.push((key, j));
                        }
                    }
                }
            }
        }
        out
    }

    fn push_triangle(mesh: &mut Mesh, tri: [P3; 3]) {
        let i = mesh.vertices.len() as u32;
        mesh.vertices.extend(tri);
        mesh.triangles.push([i, i + 1, i + 2]);
    }

    fn fixture(scale: f64, offset: f64) -> Mesh {
        let mut mesh = Mesh::default();
        for i in 0..128 {
            let x = offset + f64::from(i) * 4. * scale;
            push_triangle(
                &mut mesh,
                [
                    [x, 0., 0.],
                    [x + 2. * scale, 0., 0.],
                    [x, 2. * scale, scale],
                ],
            );
        }
        // Same geometry with distinct indices is *not* an index duplicate.
        mesh.triangles.push([0, 1, 2]);
        mesh.triangles.push([u32::MAX; 3]);
        mesh
    }

    #[test]
    fn cell_bvh_preserves_candidates_order_and_narrow_phase() {
        for (scale, offset) in [(1., 0.), (1e-9, 0.), (1., -1024.), (1., 1e12)] {
            let mesh = fixture(scale, offset);
            let cell = scale.max(tol::ABS * 1000.);
            let grid = legacy_grid(&mesh, cell);
            let index = MeshIntersectionIndex::build(&mesh, cell, &|| false).unwrap();
            let mut before = 0;
            let mut after = 0;
            let mut actual = Vec::new();
            for i in 0..128 {
                let x = offset + f64::from(i) * 4. * scale;
                for tri in [
                    [[x, 0., 0.], [x, scale, 0.], [x, 0., scale]],
                    [
                        [x + scale, 0., -scale],
                        [x + scale, scale, scale],
                        [x + scale, 0., scale],
                    ],
                    [
                        [x + 2. * scale, 0., 0.],
                        [x + 2. * scale, scale, 0.],
                        [x + 2. * scale, 0., scale],
                    ],
                ] {
                    let b = CellBounds::from_triangle(tri, cell);
                    let expected = legacy_query(&grid, b, &mut before);
                    index
                        .candidates(b, &mut actual, &mut after, &|| false)
                        .unwrap();
                    assert_eq!(actual, expected);
                    let hits = |pairs: &[([i64; 3], usize)]| {
                        pairs
                            .iter()
                            .filter_map(|&(_, j)| {
                                triangle_triangle(tri, triangle(&mesh, &mesh.triangles[j])?)
                            })
                            .collect::<Vec<_>>()
                    };
                    assert_eq!(hits(&actual), hits(&expected));
                }
            }
            assert_eq!(before, after);
        }
    }

    #[test]
    fn integer_overlap_disambiguates_rounded_float_boxes() {
        let a = CellBounds {
            lo: [i64::MAX - 2, 0, 0],
            hi: [i64::MAX - 2, 0, 0],
        };
        let b = CellBounds {
            lo: [i64::MAX - 1, 0, 0],
            hi: [i64::MAX, 0, 0],
        };
        assert!(a.aabb().meets(&b.aabb()));
        assert!(a.overlap(b).is_none());
        assert_eq!(b.overlap(b), Some(b));
    }

    #[test]
    fn cell_bvh_retains_work_limit_and_cancellation() {
        let mesh = fixture(1., 0.);
        let index = MeshIntersectionIndex::build(&mesh, 1., &|| false).unwrap();
        let b = CellBounds::from_triangle(triangle(&mesh, &mesh.triangles[0]).unwrap(), 1.);
        let mut out = Vec::new();
        let mut pairs = limits::MAX_INTERSECTION_PAIRS;
        assert!(
            index
                .candidates(b, &mut out, &mut pairs, &|| false)
                .is_err()
        );
        assert_eq!(
            index.candidates(b, &mut out, &mut 0, &|| true),
            Err(STOPPED.to_owned())
        );
        assert!(MeshIntersectionIndex::build(&mesh, 1., &|| true).is_err());
    }

    #[test]
    #[ignore = "manual timing; no wall-clock assertions"]
    fn cell_bvh_candidate_benchmark() {
        use std::time::Instant;

        let mut mesh = Mesh::default();
        for i in 0..4096 {
            let x = f64::from(i) * 10.;
            push_triangle(
                &mut mesh,
                [[x, 0., 0.], [x + 7., 7., 0.], [x, 0., 7.]],
            );
        }
        let queries: Vec<_> = mesh
            .triangles
            .iter()
            .map(|t| CellBounds::from_triangle(triangle(&mesh, t).unwrap(), 1.))
            .collect();
        let now = Instant::now();
        // Use a subset to keep the logical membership budget below 2M.
        mesh.triangles.truncate(2048);
        let grid = legacy_grid(&mesh, 1.);
        let grid_build = now.elapsed();
        let mut before = 0;
        let now = Instant::now();
        let expected: Vec<_> = queries
            .iter()
            .map(|&b| legacy_query(&grid, b, &mut before))
            .collect();
        let grid_query = now.elapsed();
        let now = Instant::now();
        let index = MeshIntersectionIndex::build(&mesh, 1., &|| false).unwrap();
        let bvh_build = now.elapsed();
        let mut after = 0;
        let mut actual = Vec::new();
        let now = Instant::now();
        for (&b, want) in queries.iter().zip(&expected) {
            index
                .candidates(b, &mut actual, &mut after, &|| false)
                .unwrap();
            assert_eq!(&actual, want);
        }
        let bvh_query = now.elapsed();
        assert_eq!(before, after);
        let unique: usize = expected.iter().map(Vec::len).sum();
        println!(
            "grid build={grid_build:?}, query={grid_query:?}; BVH build={bvh_build:?}, query={bvh_query:?}; memberships={before}, unique={unique}"
        );
    }
}
