//! Binary morphology of sparse occupied voxel cells on an exterior-empty lattice.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! No mesh, world-coordinate conversion, attributes or point provenance are inferred.
use std::collections::BTreeSet;

pub type Cell = [i64; 3];

/// Match the proposed sparse voxel backend's integer index envelope (#806).
pub const MAX_CELL_INDEX: i64 = 1 << 40;
pub const MAX_CELLS: usize = 1_000_000;
pub const MAX_RADIUS: u32 = 32;
const MAX_NEIGHBOR_VISITS: usize = 100_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connectivity {
    /// Repeated face-neighbor steps: Manhattan (L1) ball.
    Faces6,
    /// Repeated face/edge/corner steps: Chebyshev (L-infinity) ball.
    Full26,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Dilate,
    Erode,
    Open,
    Close,
}

fn valid(cell: Cell) -> bool {
    cell.iter()
        .all(|v| (-MAX_CELL_INDEX..=MAX_CELL_INDEX).contains(v))
}

fn poll(stop: &dyn Fn() -> bool) -> Result<(), String> {
    if stop() {
        Err("Voxel morphology cancelled".into())
    } else {
        Ok(())
    }
}

fn offsets(connectivity: Connectivity) -> Vec<Cell> {
    let mut result = Vec::new();
    for x in -1_i64..=1 {
        for y in -1_i64..=1 {
            for z in -1_i64..=1 {
                if connectivity == Connectivity::Full26 || x.abs() + y.abs() + z.abs() <= 1 {
                    result.push([x, y, z]);
                }
            }
        }
    }
    result
}

fn neighbor(cell: Cell, offset: Cell) -> Cell {
    // Valid cells are bounded to +/-2^40, so a unit offset cannot overflow i64.
    [
        cell[0] + offset[0],
        cell[1] + offset[1],
        cell[2] + offset[2],
    ]
}

fn step(
    cells: &BTreeSet<Cell>,
    offsets: &[Cell],
    dilate: bool,
    stop: &dyn Fn() -> bool,
) -> Result<BTreeSet<Cell>, String> {
    let mut next = BTreeSet::new();
    for (i, &cell) in cells.iter().enumerate() {
        if i.is_multiple_of(256) {
            poll(stop)?;
        }
        if dilate {
            for &offset in offsets {
                let candidate = neighbor(cell, offset);
                if !valid(candidate) {
                    return Err("Voxel morphology exceeds the index envelope".into());
                }
                next.insert(candidate);
                if next.len() > MAX_CELLS {
                    return Err("Voxel morphology exceeds the cell budget".into());
                }
            }
        } else if offsets
            .iter()
            .all(|&offset| cells.contains(&neighbor(cell, offset)))
        {
            next.insert(cell);
        }
    }
    poll(stop)?;
    Ok(next)
}

/// Apply a radius in whole grid cells using a centered, symmetric structuring
/// element. Missing cells are empty; there is no clipping to the input bounding
/// box. Opening is erosion then dilation; closing is dilation then erosion,
/// using the same radius and connectivity in each stage.
///
/// Radius zero is identity. The input is never changed. Output has deterministic
/// lexicographic order. Budget overflow (including an intermediate closing
/// result), invalid indices or cancellation returns an error, not a partial set.
/// The caller owns grid origin/pitch and must separately validate world-space
/// precision; newly occupied cells have no authored sample attributes.
pub fn apply(
    input: &BTreeSet<Cell>,
    operation: Operation,
    radius: u32,
    connectivity: Connectivity,
    stop: &dyn Fn() -> bool,
) -> Result<BTreeSet<Cell>, String> {
    poll(stop)?;
    if radius > MAX_RADIUS || input.len() > MAX_CELLS {
        return Err("Voxel morphology exceeds the radius or input cell budget".into());
    }
    for (i, &cell) in input.iter().enumerate() {
        if i.is_multiple_of(256) {
            poll(stop)?;
        }
        if !valid(cell) {
            return Err("Voxel morphology input index is out of range".into());
        }
    }
    let mut cells = input.clone();
    let offsets = offsets(connectivity);
    let stages: &[bool] = match operation {
        Operation::Dilate => &[true],
        Operation::Erode => &[false],
        Operation::Open => &[false, true],
        Operation::Close => &[true, false],
    };
    let mut remaining = MAX_NEIGHBOR_VISITS;
    for &dilate in stages {
        for _ in 0..radius {
            if cells.is_empty() {
                poll(stop)?;
                return Ok(cells);
            }
            // Conservative bound: count even erosion's short-circuited probes.
            let visits = cells.len().saturating_mul(offsets.len());
            remaining = remaining
                .checked_sub(visits)
                .ok_or("Voxel morphology exceeds the neighbor-visit budget")?;
            cells = step(&cells, &offsets, dilate, stop)?;
        }
    }
    poll(stop)?;
    Ok(cells)
}
