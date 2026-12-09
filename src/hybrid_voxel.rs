//! Sparse voxel occupancy derived from an attributed scan, without discarding
//! its original points. This is a sampled occupancy representation, not an SDF
//! or a reconstructed solid. Boundary quads can have edge/vertex-only contacts.
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use crate::point_cloud::MAX_POINTS;
use std::collections::BTreeMap;
use std::sync::Arc;

pub type Cell = [i64; 3];
const MAX_COORD: f64 = 1e9;
const MAX_INDEX: f64 = 1_099_511_627_776.; // 2^40; leave room for adjacent corners.

#[derive(Clone, Debug, PartialEq)]
pub struct ScanPoint {
    pub position: [f64; 3],
    pub rgba: Option<[u8; 4]>,
    /// Authored normal, not silently normalized or estimated.
    pub normal: Option<[f64; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointCloud {
    points: Arc<[ScanPoint]>,
}

fn tick(i: usize, stop: &dyn Fn() -> bool) -> Result<(), String> {
    if i.is_multiple_of(256) && stop() {
        Err("ボクセル処理を中断しました。".into())
    } else {
        Ok(())
    }
}

fn valid_position(p: [f64; 3]) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() <= MAX_COORD)
}

impl PointCloud {
    pub fn new(points: Vec<ScanPoint>, stop: &dyn Fn() -> bool) -> Result<Self, String> {
        if points.len() > MAX_POINTS {
            return Err("点群の点数が上限を超えています。".into());
        }
        tick(0, stop)?;
        for (i, p) in points.iter().enumerate() {
            tick(i, stop)?;
            if !valid_position(p.position)
                || p.normal.is_some_and(|n| n.iter().any(|v| !v.is_finite()))
            {
                return Err("点群の座標または法線が不正です。".into());
            }
        }
        tick(0, stop)?;
        Ok(Self {
            points: points.into(),
        })
    }

    pub fn points(&self) -> &[ScanPoint] {
        &self.points
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    origin: [f64; 3],
    pitch: f64,
}

impl Grid {
    /// Positions and pitch are in mm. Cells are half-open on their high sides.
    pub fn new(origin: [f64; 3], pitch: f64) -> Result<Self, String> {
        if !valid_position(origin) || !pitch.is_finite() || !(1e-9..=1e9).contains(&pitch) {
            return Err("ボクセルの原点または寸法が不正です。".into());
        }
        Ok(Self { origin, pitch })
    }

    pub fn origin(self) -> [f64; 3] {
        self.origin
    }

    pub fn pitch(self) -> f64 {
        self.pitch
    }

    fn coordinate(self, axis: usize, index: i64) -> f64 {
        self.pitch.mul_add(index as f64, self.origin[axis])
    }

    pub fn cell(self, p: [f64; 3]) -> Result<Cell, String> {
        if !valid_position(p) {
            return Err("点群の座標が不正です。".into());
        }
        let mut cell = [0; 3];
        for (axis, (&value, index)) in p.iter().zip(&mut cell).enumerate() {
            let q = ((value - self.origin[axis]) / self.pitch).floor();
            if !q.is_finite() || q.abs() > MAX_INDEX {
                return Err("ボクセルの添字が精度上限を超えています。".into());
            }
            *index = q as i64;
            let lo = self.coordinate(axis, *index);
            let hi = self.coordinate(axis, *index + 1);
            // Check the actual representable cell, including translations much
            // larger than pitch. Never silently merge collapsed boundaries.
            if !(lo < hi && lo <= value && value < hi) {
                return Err(
                    "座標に対してボクセル寸法が小さすぎるか、境界判定が不確実です。".into(),
                );
            }
        }
        Ok(cell)
    }

    fn corner(self, key: Cell) -> Result<[f64; 3], String> {
        let p = std::array::from_fn(|axis| self.coordinate(axis, key[axis]));
        if valid_position(p) {
            Ok(p)
        } else {
            Err("ボクセル境界が座標上限を超えています。".into())
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SparseVoxelCloud {
    grid: Grid,
    source: PointCloud,
    cells: BTreeMap<Cell, Vec<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Centroid {
    pub cell: Cell,
    pub position: [f64; 3],
    pub source_count: usize,
    /// Maximum measured distance to a member point; not a surface error bound.
    pub max_sample_distance_mm: f64,
}

/// A quad for each exposed voxel face, outward winding. Shared grid corners
/// are indexed once. Point- or edge-touching voxels may still be non-manifold.
/// Face source cells give access to original scan attributes via the cloud.
#[derive(Clone, Debug, PartialEq)]
pub struct QuadBoundary {
    pub vertices: Vec<[f64; 3]>,
    pub quads: Vec<[u32; 4]>,
    pub face_cells: Vec<Cell>,
}

impl SparseVoxelCloud {
    pub fn from_cloud(
        source: PointCloud,
        grid: Grid,
        stop: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        tick(0, stop)?;
        let mut cells = BTreeMap::<Cell, Vec<usize>>::new();
        for (i, p) in source.points().iter().enumerate() {
            tick(i, stop)?;
            cells.entry(grid.cell(p.position)?).or_default().push(i);
        }
        tick(0, stop)?;
        Ok(Self {
            grid,
            source,
            cells,
        })
    }

    pub fn grid(&self) -> Grid {
        self.grid
    }

    pub fn source(&self) -> &PointCloud {
        &self.source
    }

    pub fn cells(&self) -> &BTreeMap<Cell, Vec<usize>> {
        &self.cells
    }

    /// Deterministic cell order. Original positions, colors, and normals remain
    /// in source(); no color or normal averaging is implicit in this method.
    pub fn centroids(&self, stop: &dyn Fn() -> bool) -> Result<Vec<Centroid>, String> {
        tick(0, stop)?;
        let mut result = Vec::with_capacity(self.cells.len());
        for (&cell, members) in &self.cells {
            let anchor = self.source.points()[members[0]].position;
            let mut delta = [0.; 3];
            for (i, &index) in members.iter().enumerate() {
                tick(i, stop)?;
                let p = self.source.points()[index].position;
                for (axis, sum) in delta.iter_mut().enumerate() {
                    *sum += p[axis] - anchor[axis];
                }
            }
            let position =
                std::array::from_fn(|axis| anchor[axis] + delta[axis] / members.len() as f64);
            let mut max_distance: f64 = 0.;
            for (i, &index) in members.iter().enumerate() {
                tick(i, stop)?;
                let p = self.source.points()[index].position;
                let d = (p[0] - position[0])
                    .hypot(p[1] - position[1])
                    .hypot(p[2] - position[2]);
                max_distance = max_distance.max(d);
            }
            result.push(Centroid {
                cell,
                position,
                source_count: members.len(),
                max_sample_distance_mm: max_distance,
            });
        }
        tick(0, stop)?;
        Ok(result)
    }

    /// Only occupied cells are surfaced: no hole filling, interpolation,
    /// hidden interior inference, or claim of scan reconstruction.
    pub fn boundary(&self, stop: &dyn Fn() -> bool) -> Result<QuadBoundary, String> {
        tick(0, stop)?;
        let mut result = QuadBoundary {
            vertices: Vec::new(),
            quads: Vec::new(),
            face_cells: Vec::new(),
        };
        let mut vertex_ids = BTreeMap::<Cell, u32>::new();
        for (i, &cell) in self.cells.keys().enumerate() {
            tick(i, stop)?;
            for axis in 0..3 {
                let u = (axis + 1) % 3;
                let v = (axis + 2) % 3;
                for side in [-1, 1] {
                    let mut neighbor = cell;
                    neighbor[axis] += side;
                    if self.cells.contains_key(&neighbor) {
                        continue;
                    }
                    if result.quads.len() >= MAX_TRIANGLES / 2 {
                        return Err("ボクセル境界の面数が上限を超えています。".into());
                    }
                    let mut base = cell;
                    if side > 0 {
                        base[axis] += 1;
                    }
                    let mut keys = [base; 4];
                    keys[1][u] += 1;
                    keys[2][u] += 1;
                    keys[2][v] += 1;
                    keys[3][v] += 1;
                    if side < 0 {
                        keys.swap(1, 3);
                    }
                    let mut quad = [0; 4];
                    for (slot, key) in quad.iter_mut().zip(keys) {
                        *slot = if let Some(&id) = vertex_ids.get(&key) {
                            id
                        } else {
                            if result.vertices.len() >= MAX_VERTICES {
                                return Err("ボクセル境界の頂点数が上限を超えています。".into());
                            }
                            let id = result.vertices.len() as u32;
                            result.vertices.push(self.grid.corner(key)?);
                            vertex_ids.insert(key, id);
                            id
                        };
                    }
                    result.quads.push(quad);
                    result.face_cells.push(cell);
                }
            }
        }
        tick(0, stop)?;
        Ok(result)
    }
}

impl QuadBoundary {
    /// The legacy mesh carries positions and triangles only. Keep this quad
    /// boundary and its source cloud when provenance or attributes are needed.
    pub fn to_mesh(&self, stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
        tick(0, stop)?;
        if self.vertices.len() > MAX_VERTICES || self.quads.len() > MAX_TRIANGLES / 2 {
            return Err("ボクセル境界がメッシュ上限を超えています。".into());
        }
        let mut triangles = Vec::with_capacity(self.quads.len() * 2);
        for (i, &[a, b, c, d]) in self.quads.iter().enumerate() {
            tick(i, stop)?;
            if [a, b, c, d]
                .iter()
                .any(|&id| id as usize >= self.vertices.len())
            {
                return Err("ボクセル境界の頂点参照が不正です。".into());
            }
            triangles.extend([[a, b, c], [a, c, d]]);
        }
        tick(0, stop)?;
        Ok(Mesh {
            vertices: self.vertices.clone(),
            triangles,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(position: [f64; 3]) -> ScanPoint {
        ScanPoint {
            position,
            rgba: Some([10, 20, 30, 255]),
            normal: Some([0., 0., 1.]),
        }
    }

    fn cloud(positions: &[[f64; 3]]) -> SparseVoxelCloud {
        let source =
            PointCloud::new(positions.iter().copied().map(sample).collect(), &|| false).unwrap();
        SparseVoxelCloud::from_cloud(source, Grid::new([0.; 3], 1.).unwrap(), &|| false).unwrap()
    }

    #[test]
    fn attributes_and_membership_survive_conversion() {
        let c = cloud(&[[-0.25, 0., 0.], [0.25, 0., 0.], [0.75, 0., 0.]]);
        assert_eq!(c.cells()[&[-1, 0, 0]], vec![0]);
        assert_eq!(c.cells()[&[0, 0, 0]], vec![1, 2]);
        assert_eq!(c.source().points()[2], sample([0.75, 0., 0.]));
        let centers = c.centroids(&|| false).unwrap();
        assert_eq!(centers[1].position, [0.5, 0., 0.]);
        assert_eq!(centers[1].source_count, 2);
        assert_eq!(centers[1].max_sample_distance_mm, 0.25);
    }

    #[test]
    fn adjacent_cells_share_corners_and_remove_internal_face() {
        let c = cloud(&[[0.25, 0.25, 0.25], [1.25, 0.25, 0.25]]);
        let boundary = c.boundary(&|| false).unwrap();
        assert_eq!(boundary.vertices.len(), 12);
        assert_eq!(boundary.quads.len(), 10);
        assert_eq!(boundary.face_cells.len(), 10);
        let mesh = boundary.to_mesh(&|| false).unwrap();
        assert_eq!(mesh.triangles.len(), 20);
        let mut volume = 0.;
        for &[a, b, c] in &mesh.triangles {
            let a = mesh.vertices[a as usize];
            let b = mesh.vertices[b as usize];
            let c = mesh.vertices[c as usize];
            volume += a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0]);
        }
        assert_eq!(volume / 6., 2.);
    }

    #[test]
    fn rejects_invalid_and_unresolvable_grid_and_supports_cancellation() {
        assert!(Grid::new([0.; 3], 0.).is_err());
        assert!(
            Grid::new([1e9, 0., 0.], 1e-9)
                .unwrap()
                .cell([1e9, 0., 0.])
                .is_err()
        );
        assert!(PointCloud::new(vec![sample([f64::NAN, 0., 0.])], &|| false).is_err());
        let c = cloud(&[[0.; 3]]);
        assert!(c.boundary(&|| true).is_err());
        assert!(c.centroids(&|| true).is_err());
        assert!(SparseVoxelCloud::from_cloud(c.source().clone(), c.grid(), &|| true).is_err());
    }

    #[test]
    fn empty_cloud_is_not_filled() {
        let c = cloud(&[]);
        assert!(c.centroids(&|| false).unwrap().is_empty());
        assert!(c.boundary(&|| false).unwrap().quads.is_empty());
    }
}
