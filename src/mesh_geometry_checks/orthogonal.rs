//! Bounded Boolean for closed axis-aligned polyhedra, not arbitrary triangle meshes.
//! Coordinate compression preserves the input coordinate planes without snapping.
//! Three independent directed sweeps must agree on the interior of every cell.
//! The output is the oriented boundary of the Boolean cell occupancy.
use super::{P, TOL, nonadjacent_contacts, tri};
use crate::engine::{cancelled, validate_mesh};
use crate::mesh_fabrication::{audit, signed_volume};
use crate::model::Mesh;
use crate::robust_geometry::orient2d;
use std::cmp::Ordering;
use std::collections::BTreeMap;

const MAX_LEVELS: usize = 64;
const MAX_CELLS: usize = 16_384;
const MAX_FACES: usize = 20_000;
const MAX_FACE_VISITS: usize = 2_000_000;

#[derive(Clone, Copy)]
pub enum OrthogonalOp {
    Union,
    Difference,
    Intersection,
}

struct Grid {
    levels: [Vec<f64>; 3],
    centers: [Vec<f64>; 3],
    dims: [usize; 3],
}

impl Grid {
    fn new(a: &Mesh, b: &Mesh) -> Result<Self, String> {
        let mut levels: [Vec<f64>; 3] = std::array::from_fn(|_| Vec::new());
        for p in a.vertices.iter().chain(&b.vertices) {
            for (axis, values) in levels.iter_mut().enumerate() {
                values.push(if p[axis] == 0. { 0. } else { p[axis] });
            }
        }
        let mut centers: [Vec<f64>; 3] = std::array::from_fn(|_| Vec::new());
        for (values, middle) in levels.iter_mut().zip(&mut centers) {
            values.sort_unstable_by(f64::total_cmp);
            values.dedup();
            if !(2..=MAX_LEVELS).contains(&values.len()) {
                return Err("直交Boolean: 座標平面の数が範囲外です。".into());
            }
            for w in values.windows(2) {
                let m = w[0] * 0.5 + w[1] * 0.5;
                if w[1] - w[0] <= TOL || !(w[0] < m && m < w[1]) {
                    return Err("直交Boolean: 座標平面間隔が公差内です。".into());
                }
                middle.push(m);
            }
        }
        let dims = std::array::from_fn(|axis| centers[axis].len());
        let grid = Self {
            levels,
            centers,
            dims,
        };
        if grid.len() > MAX_CELLS {
            return Err("直交Boolean: 座標分割セル数の上限です。".into());
        }
        Ok(grid)
    }

    fn len(&self) -> usize {
        self.dims.iter().product()
    }

    fn index(&self, p: [usize; 3]) -> usize {
        (p[0] * self.dims[1] + p[1]) * self.dims[2] + p[2]
    }

    fn point(&self, p: [usize; 3]) -> P {
        std::array::from_fn(|axis| self.levels[axis][p[axis]])
    }

    fn volume(&self, mask: &[bool]) -> f64 {
        let mut sum = 0.;
        for i in 0..self.dims[0] {
            for j in 0..self.dims[1] {
                for k in 0..self.dims[2] {
                    let p = [i, j, k];
                    if mask[self.index(p)] {
                        sum += (0..3)
                            .map(|axis| self.levels[axis][p[axis] + 1] - self.levels[axis][p[axis]])
                            .product::<f64>();
                    }
                }
            }
        }
        sum
    }
}

struct Face {
    level: usize,
    p: [[f64; 2]; 3], // counterclockwise after normal sign is recorded
    lo: [f64; 2],
    hi: [f64; 2],
    sign: i8,
}

fn sign2(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> Result<Ordering, String> {
    orient2d(a, b, p)
        .map(|s| s.sign)
        .ok_or_else(|| "直交Boolean: 向き判定に失敗しました。".into())
}

impl Face {
    fn hits(&self, p: [f64; 2]) -> Result<bool, String> {
        if (0..2).any(|i| p[i] < self.lo[i] || self.hi[i] < p[i]) {
            return Ok(false);
        }
        for i in 0..3 {
            let a = self.p[i];
            let b = self.p[(i + 1) % 3];
            // Half-open edge rule: an internal diagonal is owned by exactly one
            // CCW triangle. Grid centers cannot coincide with input vertices.
            let owns_edge = a[1] < b[1] || (a[1] == b[1] && a[0] > b[0]);
            match sign2(a, b, p)? {
                Ordering::Less => return Ok(false),
                Ordering::Equal if !owns_edge => return Ok(false),
                _ => {}
            }
        }
        Ok(true)
    }
}

fn faces(mesh: &Mesh, grid: &Grid, stop: &dyn Fn() -> bool) -> Result<[Vec<Face>; 3], String> {
    let mut groups: [Vec<Face>; 3] = std::array::from_fn(|_| Vec::new());
    for i in 0..mesh.triangles.len() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        let t = tri(mesh, i);
        let axis = (0..3)
            .find(|&j| t[0][j] == t[1][j] && t[1][j] == t[2][j])
            .ok_or("直交Boolean: 軸に平行でない三角形は未対応です。")?;
        let level = grid.levels[axis]
            .iter()
            .position(|&x| x == t[0][axis])
            .ok_or("直交Boolean: 座標平面が見つかりません。")?;
        let mut p = t.map(|q| [q[(axis + 1) % 3], q[(axis + 2) % 3]]);
        let sign = match sign2(p[0], p[1], p[2])? {
            Ordering::Greater => 1,
            Ordering::Less => {
                p.swap(1, 2);
                -1
            }
            Ordering::Equal => return Err("直交Boolean: 退化面です。".into()),
        };
        let lo = std::array::from_fn(|j| p[0][j].min(p[1][j]).min(p[2][j]));
        let hi = std::array::from_fn(|j| p[0][j].max(p[1][j]).max(p[2][j]));
        groups[axis].push(Face {
            level,
            p,
            lo,
            hi,
            sign,
        });
    }
    Ok(groups)
}

fn sweep(
    grid: &Grid,
    axis: usize,
    faces: &[Face],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<bool>, String> {
    let u = (axis + 1) % 3;
    let v = (axis + 2) % 3;
    if faces
        .len()
        .saturating_mul(grid.dims[u])
        .saturating_mul(grid.dims[v])
        > MAX_FACE_VISITS
    {
        return Err("直交Boolean: 内外判定の計算上限です。".into());
    }
    let mut mask = vec![false; grid.len()];
    let mut events = vec![0_i8; grid.levels[axis].len()];
    for (i, &x) in grid.centers[u].iter().enumerate() {
        for (j, &y) in grid.centers[v].iter().enumerate() {
            cancelled(stop)?;
            events.fill(0);
            for (n, face) in faces.iter().enumerate() {
                if n.is_multiple_of(512) {
                    cancelled(stop)?;
                }
                if face.hits([x, y])? {
                    if events[face.level] != 0 {
                        return Err("直交Boolean: 同一平面上の面が重複しています。".into());
                    }
                    events[face.level] = face.sign;
                }
            }
            let mut depth = 0;
            let mut p = [0; 3];
            p[u] = i;
            p[v] = j;
            for (k, &event) in events.iter().enumerate() {
                depth -= event;
                if !(0..=1).contains(&depth) {
                    return Err("直交Boolean: 殻の方向または内外判定が不正です。".into());
                }
                if k < grid.dims[axis] {
                    p[axis] = k;
                    mask[grid.index(p)] = depth == 1;
                }
            }
            if depth != 0 {
                return Err("直交Boolean: 閉じていない断面です。".into());
            }
        }
    }
    Ok(mask)
}

fn occupancy(mesh: &Mesh, grid: &Grid, stop: &dyn Fn() -> bool) -> Result<Vec<bool>, String> {
    let groups = faces(mesh, grid, stop)?;
    let mask = sweep(grid, 0, &groups[0], stop)?;
    for (axis, group) in groups.iter().enumerate().skip(1) {
        if sweep(grid, axis, group, stop)? != mask {
            return Err("直交Boolean: 3方向の内外判定が一致しません。".into());
        }
    }
    let volume = signed_volume(mesh, stop)?;
    if volume <= 0. || (grid.volume(&mask) - volume).abs() > volume * 1e-8 {
        return Err("直交Boolean: 入力体積とセル体積が一致しません。".into());
    }
    Ok(mask)
}

fn boundary(grid: &Grid, mask: &[bool], stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
    let mut mesh = Mesh::default();
    let mut indices = BTreeMap::<[usize; 3], u32>::new();
    for i in 0..grid.dims[0] {
        for j in 0..grid.dims[1] {
            for k in 0..grid.dims[2] {
                cancelled(stop)?;
                let p = [i, j, k];
                if !mask[grid.index(p)] {
                    continue;
                }
                for axis in 0..3 {
                    let u = (axis + 1) % 3;
                    let v = (axis + 2) % 3;
                    for positive in [false, true] {
                        let mut q = p;
                        let neighbor = if positive {
                            q[axis] += 1;
                            q[axis] < grid.dims[axis] && mask[grid.index(q)]
                        } else if q[axis] > 0 {
                            q[axis] -= 1;
                            mask[grid.index(q)]
                        } else {
                            false
                        };
                        if neighbor {
                            continue;
                        }
                        let mut q = p;
                        q[axis] += usize::from(positive);
                        let mut corners = [q; 4];
                        corners[1][u] += 1;
                        corners[2][u] += 1;
                        corners[2][v] += 1;
                        corners[3][v] += 1;
                        let mut ids = corners.map(|key| {
                            *indices.entry(key).or_insert_with(|| {
                                let id = mesh.vertices.len() as u32;
                                mesh.vertices.push(grid.point(key));
                                id
                            })
                        });
                        if !positive {
                            ids.reverse();
                        }
                        mesh.triangles
                            .extend([[ids[0], ids[1], ids[2]], [ids[0], ids[2], ids[3]]]);
                    }
                }
            }
        }
    }
    Ok(mesh)
}

/// Exact coordinate-plane arrangement, not a general mesh Boolean. Inputs
/// must be nonempty closed oriented axis-aligned polyhedra. No vertex snapping,
/// voxel approximation, repair, or arbitrary-angle facets. The 2D predicate
/// signs are certified; coordinates/volumes remain binary64. Zero-volume
/// intersections return an empty mesh. Nonmanifold boundary results fail.
pub fn orthogonal_boolean(
    a: &Mesh,
    b: &Mesh,
    op: OrthogonalOp,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    for mesh in [a, b] {
        cancelled(stop)?;
        if mesh.triangles.is_empty() || mesh.triangles.len() > MAX_FACES {
            return Err("直交Boolean: 各入力は1〜20000面です。".into());
        }
        validate_mesh(mesh, stop)?;
        let report = audit(mesh, stop)?;
        if !report.closed_oriented()
            || report.duplicate_vertices != 0
            || report.isolated_vertices != 0
            || nonadjacent_contacts(mesh, stop)? != 0
        {
            return Err("直交Boolean: 閉じた一貫したメッシュが必要です。".into());
        }
    }
    let grid = Grid::new(a, b)?;
    let ma = occupancy(a, &grid, stop)?;
    let mb = occupancy(b, &grid, stop)?;
    let mask: Vec<bool> = ma
        .into_iter()
        .zip(mb)
        .map(|(a, b)| match op {
            OrthogonalOp::Union => a || b,
            OrthogonalOp::Difference => a && !b,
            OrthogonalOp::Intersection => a && b,
        })
        .collect();
    let mesh = boundary(&grid, &mask, stop)?;
    validate_mesh(&mesh, stop)?;
    if !mesh.triangles.is_empty() {
        let expected = grid.volume(&mask);
        let actual = signed_volume(&mesh, stop)?;
        if expected <= 0. || (actual - expected).abs() > expected * 1e-8 {
            return Err("直交Boolean: 出力体積が一致しません。".into());
        }
    }
    cancelled(stop)?;
    Ok(mesh)
}
