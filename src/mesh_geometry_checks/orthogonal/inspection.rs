//! Non-sampling inspection for the supported orthogonal coordinate arrangement.
//! Measurements are binary64 model units, not arbitrary-surface certificates.
use super::{Grid, MAX_FACES, P, TOL, occupancy, sign2, tri};
use crate::engine::{cancelled, validate_mesh};
use crate::mesh_fabrication::audit;
use crate::mesh_geometry_checks::{mesh_exact_contacts, nonadjacent_contacts};
use crate::model::Mesh;
use std::cmp::Ordering;

const MAX_INSPECTION_WORK: usize = 4_000_000;
const EXTERIOR: usize = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct FaceThickness {
    /// Minimum inward normal chord over positive-area subsets of this triangle.
    pub minimum: f64,
    pub thin: bool,
    /// Diagnostic display color, indexed in original triangle order.
    pub rgba: [u8; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrainCandidate {
    pub cavity_surface: P,
    pub exterior_surface: P,
    pub diameter: f64,
    pub wall_length: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cavity {
    pub volume: f64,
    pub interior_point: P,
    /// A bounded axis-aligned centerline candidate, not a machined hole.
    pub drain: Option<DrainCandidate>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OrthogonalInspection {
    pub minimum_normal_thickness: f64,
    pub faces: Vec<FaceThickness>,
    pub cavities: Vec<Cavity>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OrthogonalPartOverlap {
    /// Surface triangle pairs, including point and edge contact.
    pub boundary_contact_pairs: usize,
    /// Positive material overlap, including entirely contained components.
    pub overlap_volume: f64,
    /// Interior point of one positive-volume overlap cell, if present.
    pub overlap_point: Option<P>,
}

struct Work<'a> {
    count: usize,
    stop: &'a dyn Fn() -> bool,
}

impl Work<'_> {
    fn tick(&mut self) -> Result<(), String> {
        self.count += 1;
        if self.count > MAX_INSPECTION_WORK {
            return Err("直交形状検査: 計算上限です。結果は未判定です。".into());
        }
        if self.count.is_multiple_of(256) {
            cancelled(self.stop)?;
        }
        Ok(())
    }
}

fn validate_input(mesh: &Mesh, stop: &dyn Fn() -> bool) -> Result<(), String> {
    cancelled(stop)?;
    if mesh.triangles.is_empty()
        || mesh.triangles.len() > MAX_FACES
        || mesh.vertices.len() > MAX_FACES * 3
    {
        return Err("直交形状検査: 面数・頂点数が範囲外です。".into());
    }
    validate_mesh(mesh, stop)?;
    let report = audit(mesh, stop)?;
    if !report.closed_oriented()
        || report.duplicate_vertices != 0
        || report.isolated_vertices != 0
    {
        return Err("直交形状検査: 閉じた向きの一貫した非退化メッシュが必要です。".into());
    }
    if nonadjacent_contacts(mesh, stop)? != 0 {
        return Err("直交形状検査: 非隣接面の自己接触候補があります。".into());
    }
    Ok(())
}

fn checked_grid(a: &Mesh, b: &Mesh) -> Result<Grid, String> {
    let grid = Grid::new(a, b)?;
    let extent = grid.levels.iter().try_fold(1.0, |product, levels| {
        let width = levels[levels.len() - 1] - levels[0];
        let product = product * width;
        if width.is_finite() && product.is_finite() && product > 0. {
            Ok(product)
        } else {
            Err("直交形状検査: 数値範囲を超えています。".to_owned())
        }
    })?;
    if extent <= 0. {
        return Err("直交形状検査: 有効な体積範囲がありません。".into());
    }
    Ok(grid)
}

fn coords(grid: &Grid, index: usize) -> [usize; 3] {
    let yz = grid.dims[1] * grid.dims[2];
    [
        index / yz,
        (index % yz) / grid.dims[2],
        index % grid.dims[2],
    ]
}

fn center(grid: &Grid, p: [usize; 3]) -> P {
    std::array::from_fn(|axis| grid.centers[axis][p[axis]])
}

fn cell_volume(grid: &Grid, p: [usize; 3]) -> Result<f64, String> {
    let v = (0..3)
        .map(|axis| grid.levels[axis][p[axis] + 1] - grid.levels[axis][p[axis]])
        .product::<f64>();
    if !v.is_finite() || v <= 0. {
        return Err("直交形状検査: セル体積を解決できません。".into());
    }
    Ok(v)
}

fn neighbor(
    grid: &Grid,
    mut p: [usize; 3],
    axis: usize,
    positive: bool,
) -> Option<[usize; 3]> {
    p[axis] = if positive {
        p[axis] + 1
    } else {
        p[axis].checked_sub(1)?
    };
    (p[axis] < grid.dims[axis]).then_some(p)
}

// Walk a contiguous solid interval, starting at an occupied cell.
fn solid_end(
    grid: &Grid,
    mask: &[bool],
    mut p: [usize; 3],
    axis: usize,
    positive: bool,
    work: &mut Work<'_>,
) -> Result<[usize; 3], String> {
    while let Some(q) = neighbor(grid, p, axis, positive) {
        work.tick()?;
        if !mask[grid.index(q)] {
            break;
        }
        p = q;
    }
    Ok(p)
}

// Strict positive-area triangle/rectangle overlap: the separating axes
// are the two rectangle axes and the three triangle edge normals.
// Predicate signs are robust; touching only on a line or point is excluded.
fn positive_area_overlap(
    p: [[f64; 2]; 3],
    lo: [f64; 2],
    hi: [f64; 2],
) -> Result<bool, String> {
    for axis in 0..2 {
        let min = p[0][axis].min(p[1][axis]).min(p[2][axis]);
        let max = p[0][axis].max(p[1][axis]).max(p[2][axis]);
        if max <= lo[axis] || hi[axis] <= min {
            return Ok(false);
        }
    }
    let corners = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
    for i in 0..3 {
        let mut inside = false;
        for q in corners {
            if sign2(p[i], p[(i + 1) % 3], q)? == Ordering::Greater {
                inside = true;
                break;
            }
        }
        if !inside {
            return Ok(false);
        }
    }
    Ok(true)
}

fn face_minimum(
    grid: &Grid,
    mask: &[bool],
    triangle: [P; 3],
    work: &mut Work<'_>,
) -> Result<f64, String> {
    let axis = (0..3)
        .find(|&a| triangle[0][a] == triangle[1][a] && triangle[1][a] == triangle[2][a])
        .ok_or("直交形状検査: 軸に平行でない面は未対応です。")?;
    let u = (axis + 1) % 3;
    let v = (axis + 2) % 3;
    let mut projected = triangle.map(|p| [p[u], p[v]]);
    let positive = match sign2(projected[0], projected[1], projected[2])? {
        Ordering::Greater => false,
        Ordering::Less => {
            projected.swap(1, 2);
            true
        }
        Ordering::Equal => return Err("直交形状検査: 退化面です。".into()),
    };
    let level = grid.levels[axis]
        .iter()
        .position(|&x| x == triangle[0][axis])
        .ok_or("直交形状検査: 座標面がありません。")?;
    let first = if positive {
        level
    } else {
        level.checked_sub(1).ok_or("直交形状検査: 法線が不正です。")?
    };
    if first >= grid.dims[axis] {
        return Err("直交形状検査: 法線が不正です。".into());
    }

    let mut minimum = f64::INFINITY;
    for i in 0..grid.dims[u] {
        for j in 0..grid.dims[v] {
            work.tick()?;
            let lo = [grid.levels[u][i], grid.levels[v][j]];
            let hi = [grid.levels[u][i + 1], grid.levels[v][j + 1]];
            if !positive_area_overlap(projected, lo, hi)? {
                continue;
            }
            let mut p = [0; 3];
            p[axis] = first;
            p[u] = i;
            p[v] = j;
            if !mask[grid.index(p)]
                || neighbor(grid, p, axis, !positive).is_some_and(|q| mask[grid.index(q)])
            {
                return Err("直交形状検査: 面とセル境界が一致しません。".into());
            }
            let end = solid_end(grid, mask, p, axis, positive, work)?;
            let exit = grid.levels[axis][end[axis] + usize::from(positive)];
            let distance = (exit - grid.levels[axis][level]).abs();
            minimum = minimum.min(distance);
        }
    }
    if !minimum.is_finite() || minimum <= TOL {
        return Err("直交形状検査: 面の肉厚を確定できません。".into());
    }
    Ok(minimum)
}

fn flood(
    grid: &Grid,
    mask: &[bool],
    labels: &mut [usize],
    seed: usize,
    label: usize,
    work: &mut Work<'_>,
) -> Result<Vec<usize>, String> {
    let mut queue = vec![seed];
    labels[seed] = label;
    let mut cursor = 0;
    while cursor < queue.len() {
        work.tick()?;
        let p = coords(grid, queue[cursor]);
        cursor += 1;
        for axis in 0..3 {
            for positive in [false, true] {
                if let Some(q) = neighbor(grid, p, axis, positive) {
                    let id = grid.index(q);
                    if !mask[id] && labels[id] == 0 {
                        labels[id] = label;
                        queue.push(id);
                    }
                }
            }
        }
    }
    Ok(queue)
}

fn cavity_drain(
    grid: &Grid,
    mask: &[bool],
    labels: &[usize],
    cells: &[usize],
    diameter: f64,
    work: &mut Work<'_>,
) -> Result<Option<DrainCandidate>, String> {
    let radius = diameter * 0.5;
    let mut best: Option<DrainCandidate> = None;
    for &id in cells {
        let p = coords(grid, id);
        let middle = center(grid, p);
        for axis in 0..3 {
            // A circle must fit strictly within the unchanged transverse cell.
            // This is conservative: wider paths spanning multiple cells may be missed.
            if (0..3).filter(|&a| a != axis).any(|a| {
                middle[a] - grid.levels[a][p[a]] <= radius
                    || grid.levels[a][p[a] + 1] - middle[a] <= radius
            }) {
                continue;
            }
            for positive in [false, true] {
                work.tick()?;
                let Some(first) = neighbor(grid, p, axis, positive) else {
                    continue;
                };
                if !mask[grid.index(first)] {
                    continue;
                }
                let last = solid_end(grid, mask, first, axis, positive, work)?;
                if neighbor(grid, last, axis, positive)
                    .is_some_and(|q| labels[grid.index(q)] != EXTERIOR)
                {
                    continue;
                }
                let mut start = middle;
                let mut end = middle;
                start[axis] = grid.levels[axis][p[axis] + usize::from(positive)];
                end[axis] = grid.levels[axis][last[axis] + usize::from(positive)];
                let length = (end[axis] - start[axis]).abs();
                if best.as_ref().is_none_or(|b| length < b.wall_length) {
                    best = Some(DrainCandidate {
                        cavity_surface: start,
                        exterior_surface: end,
                        diameter,
                        wall_length: length,
                    });
                }
            }
        }
    }
    Ok(best)
}

fn cavities(
    grid: &Grid,
    mask: &[bool],
    diameter: f64,
    work: &mut Work<'_>,
) -> Result<Vec<Cavity>, String> {
    let mut labels = vec![0; grid.len()];
    // The implicit unbounded outside touches every empty boundary cell.
    for (id, &solid) in mask.iter().enumerate() {
        work.tick()?;
        let p = coords(grid, id);
        if !solid
            && labels[id] == 0
            && (0..3).any(|a| p[a] == 0 || p[a] + 1 == grid.dims[a])
        {
            flood(grid, mask, &mut labels, id, EXTERIOR, work)?;
        }
    }
    let mut result = Vec::new();
    for (id, &solid) in mask.iter().enumerate() {
        work.tick()?;
        if solid || labels[id] != 0 {
            continue;
        }
        let cells = flood(grid, mask, &mut labels, id, result.len() + 2, work)?;
        let mut volume = 0.;
        for &cell in &cells {
            work.tick()?;
            volume += cell_volume(grid, coords(grid, cell))?;
        }
        if !volume.is_finite() || volume <= 0. {
            return Err("直交形状検査: 空洞体積を確定できません。".into());
        }
        result.push(Cavity {
            volume,
            interior_point: center(grid, coords(grid, id)),
            drain: cavity_drain(grid, mask, &labels, &cells, diameter, work)?,
        });
    }
    Ok(result)
}

/// Enumerates coordinate cells, rather than a finite set of centroid rays.
/// Only closed axis-aligned polyhedra supported by the existing orthogonal
/// occupancy kernel are accepted. The minimum is an inward normal chord,
/// not a general Euclidean distance or curved CAD wall-thickness certificate.
/// A thin flag uses a strict less-than comparison in the caller's model units.
/// Point/edge-only void connections do not count as an open drainage path.
pub fn inspect_orthogonal(
    mesh: &Mesh,
    threshold: f64,
    diameter: f64,
    stop: &dyn Fn() -> bool,
) -> Result<OrthogonalInspection, String> {
    if !threshold.is_finite() || threshold <= 0. || !diameter.is_finite() || diameter <= TOL {
        return Err("直交形状検査: 肉厚しきい値・穴径が不正です。".into());
    }
    validate_input(mesh, stop)?;
    let grid = checked_grid(mesh, &Mesh::default())?;
    let mask = occupancy(mesh, &grid, stop)?;
    let mut work = Work { count: 0, stop };
    let mut faces = Vec::with_capacity(mesh.triangles.len());
    let mut minimum = f64::INFINITY;
    for i in 0..mesh.triangles.len() {
        cancelled(stop)?;
        let value = face_minimum(&grid, &mask, tri(mesh, i), &mut work)?;
        minimum = minimum.min(value);
        let thin = value < threshold;
        faces.push(FaceThickness {
            minimum: value,
            thin,
            rgba: if thin {
                [220, 55, 55, 255]
            } else {
                [95, 130, 160, 255]
            },
        });
    }
    let cavities = cavities(&grid, &mask, diameter, &mut work)?;
    cancelled(stop)?;
    Ok(OrthogonalInspection {
        minimum_normal_thickness: minimum,
        faces,
        cavities,
    })
}

/// Distinguishes boundary-only contact from positive-volume material overlap
/// for the supported orthogonal inputs. Zero boundary contacts alone do not
/// exclude containment. Unsupported or exhausted computations return Err.
pub fn inspect_orthogonal_overlap(
    a: &Mesh,
    b: &Mesh,
    stop: &dyn Fn() -> bool,
) -> Result<OrthogonalPartOverlap, String> {
    validate_input(a, stop)?;
    validate_input(b, stop)?;
    let grid = checked_grid(a, b)?;
    let ma = occupancy(a, &grid, stop)?;
    let mb = occupancy(b, &grid, stop)?;
    let boundary_contact_pairs = mesh_exact_contacts(a, b, stop)?;
    let mut overlap_volume = 0.;
    let mut overlap_point = None;
    for (id, (x, y)) in ma.into_iter().zip(mb).enumerate() {
        if id.is_multiple_of(256) {
            cancelled(stop)?;
        }
        if x && y {
            let p = coords(&grid, id);
            overlap_volume += cell_volume(&grid, p)?;
            if overlap_point.is_none() {
                overlap_point = Some(center(&grid, p));
            }
        }
    }
    if !overlap_volume.is_finite() {
        return Err("直交形状検査: 重複体積を確定できません。".into());
    }
    cancelled(stop)?;
    Ok(OrthogonalPartOverlap {
        boundary_contact_pairs,
        overlap_volume,
        overlap_point,
    })
}
