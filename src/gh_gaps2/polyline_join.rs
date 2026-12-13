//! Local endpoint index for the sampled-polyline Join contract.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use crate::engine::{cancelled, finite_point, length, sub};
use crate::model::{Curve, MAX_ITEMS, Value};
use std::collections::HashMap;
use std::sync::Arc;

use super::chain_linked_pieces;

type Point = [f64; 3];
type Cell = [i64; 3];
type Grid = HashMap<Cell, Vec<usize>>;

fn close(a: Point, b: Point, tolerance: f64) -> bool {
    length(sub(a, b)) <= tolerance
}

fn ends(piece: &Curve) -> (Point, Point) {
    (piece.points[0], piece.points[piece.points.len() - 1])
}

fn cell(point: Point, width: f64) -> Cell {
    point.map(|x| (x / width).floor() as i64)
}

/// Cell width for the 3x3x3 neighbor search.
fn cell_width(scale: f64, tolerance: f64) -> f64 {
    // Half-cell distance for ordinary tolerances; the scale floor keeps
    // quotient magnitudes <= 2^48 (including negative coordinates).
    // The absolute floor also covers underflow in the squared norm, even for
    // zero tolerance. A 3x3x3 search is therefore conservative. Coordinates
    // have already passed finite_point (abs <= 1e9), so capping the tolerance
    // for bucket sizing cannot omit a candidate.
    (2. * tolerance.min(2e9))
        .max(scale / 281_474_976_710_656.)
        .max(1e-150)
}

/// Same rule as `join_endpoint_links`: an endpoint is linked only when it and
/// its partner each have exactly one candidate within the tolerance. The grid
/// only rejects distant candidates; the final test is the same norm.
fn indexed_endpoint_links(
    pieces: &[&Arc<Curve>],
    tolerance: f64,
    width: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Option<usize>>, String> {
    let endpoints: Vec<Point> = pieces
        .iter()
        .flat_map(|c| {
            let (a, b) = ends(c);
            [a, b]
        })
        .collect();
    let mut grid = Grid::new();
    for (i, &p) in endpoints.iter().enumerate() {
        cancelled(stop)?;
        grid.entry(cell(p, width)).or_default().push(i);
    }
    // Only "none", "exactly one" and "more than one" matter, so stop at two.
    let mut candidates: Vec<(u8, Option<usize>)> = vec![(0, None); endpoints.len()];
    for (i, &p) in endpoints.iter().enumerate() {
        cancelled(stop)?;
        let [x, y, z] = cell(p, width);
        let mut found = (0u8, None);
        'search: for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(ids) = grid.get(&[x + dx, y + dy, z + dz]) else {
                        continue;
                    };
                    for &j in ids {
                        if j == i {
                            continue;
                        }
                        // Closing removes one sample; retain at least three
                        // vertex slots.
                        if i / 2 == j / 2 && pieces[i / 2].points.len() < 4 {
                            continue;
                        }
                        if close(p, endpoints[j], tolerance) {
                            found = (found.0 + 1, Some(j));
                            if found.0 > 1 {
                                break 'search;
                            }
                        }
                    }
                }
            }
        }
        candidates[i] = found;
    }
    Ok(candidates
        .iter()
        .map(|&(count, partner)| partner.filter(|&j| count == 1 && candidates[j].0 == 1))
        .collect())
}

/// None means the caller must use the existing general-curve implementation.
/// Restrict this optimization to cached polylines and degree-one NURBS; it
/// deliberately does not alter the sampled-point geometry policy.
pub(super) fn try_join(
    list: &[Value],
    tolerance: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Option<Vec<Value>>, String> {
    if !tolerance.is_finite()
        || tolerance < 0.
        || !list.iter().all(|v| {
            matches!(v, Value::Curve(c) if c.geometry.as_ref().is_none_or(|g| {
                g.as_nurbs().is_some_and(|n| n.degree() == 1)
            }))
        })
    {
        return Ok(None);
    }
    if list.len() > MAX_ITEMS {
        return Err(format!("つなぐ折れ線が多すぎます（{MAX_ITEMS} 本まで）。"));
    }
    let mut out = Vec::new();
    let mut pieces = Vec::new();
    let mut scale: f64 = 0.;
    for v in list {
        cancelled(stop)?;
        let Value::Curve(c) = v else {
            return Ok(None);
        };
        // Malformed inputs retain the existing path's behavior.
        if c.points.len() < 2 {
            return Ok(None);
        }
        for chunk in c.points.chunks(512) {
            cancelled(stop)?;
            if chunk.iter().any(|&p| !finite_point(p)) {
                return Ok(None);
            }
        }
        if c.closed {
            out.push(v.clone());
        } else {
            let (a, b) = ends(c);
            for coordinate in a.into_iter().chain(b) {
                scale = scale.max(coordinate.abs());
            }
            pieces.push(c);
        }
    }

    let width = cell_width(scale, tolerance);
    let links = indexed_endpoint_links(&pieces, tolerance, width, stop)?;
    chain_linked_pieces(out, &pieces, &links, stop).map(Some)
}

#[cfg(test)]
mod tests;
