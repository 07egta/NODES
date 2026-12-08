//! Local endpoint index for the existing sampled-polyline Join contract.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use crate::engine::{cancelled, finite_point, length, sub};
use crate::model::{Curve, MAX_ITEMS, Value};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use super::plain_curve;

type Point = [f64; 3];
type Cell = [i64; 3];
type Grid = HashMap<Cell, BTreeSet<usize>>;

#[derive(Clone, Copy)]
enum Attachment {
    Tail,
    TailReversed,
    Head,
    HeadReversed,
}

fn close(a: Point, b: Point, tolerance: f64) -> bool {
    length(sub(a, b)) <= tolerance
}

fn ends(piece: &Curve) -> (Point, Point) {
    (piece.points[0], piece.points[piece.points.len() - 1])
}

fn attachment(
    first: Point,
    last: Point,
    piece: &Curve,
    tolerance: f64,
) -> Option<Attachment> {
    let (a, b) = ends(piece);
    // Preserve the old four-way priority, even at ambiguous junctions.
    if close(last, a, tolerance) {
        Some(Attachment::Tail)
    } else if close(last, b, tolerance) {
        Some(Attachment::TailReversed)
    } else if close(first, b, tolerance) {
        Some(Attachment::Head)
    } else if close(first, a, tolerance) {
        Some(Attachment::HeadReversed)
    } else {
        None
    }
}

fn cell(point: Point, width: f64) -> Cell {
    point.map(|x| (x / width).floor() as i64)
}

struct EndpointIndex {
    remaining: BTreeSet<usize>,
    grid: Option<Grid>,
    width: f64,
}

impl EndpointIndex {
    fn new(count: usize, scale: f64, tolerance: f64) -> Self {
        // Half-cell distance for ordinary tolerances; the scale floor keeps
        // quotient magnitudes <= 2^48 (including negative coordinates).
        // The absolute floor also covers underflow in the legacy squared norm,
        // even for zero tolerance. A 3x3x3 search is therefore conservative.
        // Coordinates have already passed finite_point (abs <= 1e9), so
        // capping the tolerance for bucket sizing cannot omit a candidate.
        let width = (2. * tolerance.min(2e9))
            .max(scale / 281_474_976_710_656.)
            .max(1e-150);
        Self {
            remaining: (0..count).collect(),
            grid: None,
            width,
        }
    }

    fn remove(&mut self, i: usize, pieces: &[&Arc<Curve>]) {
        self.remaining.remove(&i);
        if let Some(grid) = &mut self.grid {
            let (a, b) = ends(pieces[i]);
            for key in [cell(a, self.width), cell(b, self.width)] {
                if let Some(ids) = grid.get_mut(&key) {
                    ids.remove(&i);
                    if ids.is_empty() {
                        grid.remove(&key);
                    }
                }
            }
        }
    }

    fn next(
        &mut self,
        pieces: &[&Arc<Curve>],
        first: Point,
        last: Point,
        cursor: usize,
        tolerance: f64,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<(usize, Attachment)>, String> {
        cancelled(stop)?;
        // Ordered chains normally match the first unused input. Avoid building
        // a grid for that workload, and avoid scanning consumed input indices.
        let mut remaining = self.remaining.range(cursor..);
        for _ in 0..8 {
            let Some(&i) = remaining.next() else {
                return Ok(None);
            };
            if let Some(how) = attachment(first, last, pieces[i], tolerance) {
                return Ok(Some((i, how)));
            }
        }
        let Some(&lower) = remaining.next() else {
            return Ok(None);
        };

        if self.grid.is_none() {
            let mut grid = Grid::new();
            for &i in &self.remaining {
                cancelled(stop)?;
                let (a, b) = ends(pieces[i]);
                for key in [cell(a, self.width), cell(b, self.width)] {
                    grid.entry(key).or_default().insert(i);
                }
            }
            self.grid = Some(grid);
        }
        let grid = self.grid.as_ref().expect("endpoint grid initialized");
        let mut best = usize::MAX;
        for point in [last, first] {
            if best == lower {
                break;
            }
            let [x, y, z] = cell(point, self.width);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let Some(ids) = grid.get(&[x + dx, y + dy, z + dz]) else {
                            continue;
                        };
                        for &i in ids.range(lower..best) {
                            cancelled(stop)?;
                            let (a, b) = ends(pieces[i]);
                            // The grid only rejects distant candidates. The
                            // final distance test is exactly the legacy norm.
                            if close(point, a, tolerance) || close(point, b, tolerance) {
                                best = i;
                                break;
                            }
                        }
                    }
                }
            }
        }
        if best == usize::MAX {
            return Ok(None);
        }
        let how = attachment(first, last, pieces[best], tolerance)
            .ok_or("折れ線の端点候補が一致しません。")?;
        Ok(Some((best, how)))
    }
}

/// None means the caller must use the existing general-curve implementation.
/// Restrict this optimization to cached polylines and degree-one NURBS; it
/// deliberately does not alter the old sampled-point geometry policy.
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

    let mut index = EndpointIndex::new(pieces.len(), scale, tolerance);
    while let Some(&start) = index.remaining.first() {
        cancelled(stop)?;
        index.remove(start, &pieces);
        let mut chain = VecDeque::from(pieces[start].points.clone());
        let mut joined = false;
        let mut cursor = 0;
        loop {
            let first = chain[0];
            let last = chain[chain.len() - 1];
            let Some((i, how)) = index.next(&pieces, first, last, cursor, tolerance, stop)? else {
                if cursor != 0 {
                    // The original loop restarts from zero after a productive
                    // pass. A lower-index piece may now meet a new endpoint.
                    cursor = 0;
                    continue;
                }
                break;
            };
            let points = &pieces[i].points;
            match how {
                Attachment::Tail => chain.extend(points.iter().skip(1).copied()),
                Attachment::TailReversed => chain.extend(points.iter().rev().skip(1).copied()),
                Attachment::Head => {
                    for &p in points.iter().rev().skip(1) {
                        chain.push_front(p);
                    }
                }
                Attachment::HeadReversed => {
                    for &p in points.iter().skip(1) {
                        chain.push_front(p);
                    }
                }
            }
            index.remove(i, &pieces);
            joined = true;
            cursor = i + 1;
        }
        let closed = chain.len() >= 4 && close(chain[0], chain[chain.len() - 1], tolerance);
        if !joined && !closed {
            out.push(Value::Curve(Arc::clone(pieces[start])));
        } else {
            if closed {
                chain.pop_back();
            }
            out.push(plain_curve(chain.into(), closed)?);
        }
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests;
