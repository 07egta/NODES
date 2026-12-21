use rustc_hash::FxHashMap as HashMap;
use truck_base::{cgmath64::*, tolerance::*};
use truck_meshalgo::prelude::PolylineCurve;

/// Chains the interference segments of two meshes into polylines.
///
/// SolidCraft: points are one node when they are within `TOLERANCE` of each other (`near`),
/// found through a hashing grid of cells `2 · TOLERANCE` wide by looking in the 27 cells about a
/// point. truck took a point's cell for the node itself: two coordinates of one interference
/// point on either side of a cell wall were two nodes (a loop came out in open pieces), and two
/// points farther apart than `TOLERANCE` in one cell were one node with an edge to itself, which
/// put that point twice into the chain (a zero-length segment that made the whole intersection
/// curve fail to project) or cut the chain short. At a node where more than two segments meet
/// (a branch point) a chain goes on along the segment closest to straight ahead, so crossing
/// branches each stay smooth; chains start at the ends of branches, then at other nodes with an
/// odd number of segments, so an open branch is one chain from end to end, and every segment ends
/// up in exactly one chain.
pub fn construct_polylines(lines: &[(Point3, Point3)]) -> Vec<PolylineCurve<Point3>> {
    let mut graph = Graph::default();
    for &(p0, p1) in lines {
        graph.add_edge(p0, p1);
    }
    graph.into_polylines()
}

type Cell = [i64; 3];

fn cell(pt: Point3) -> Option<Cell> {
    let idx = pt.add_element_wise(TOLERANCE) / (2.0 * TOLERANCE);
    let idx = idx.map(f64::floor).cast::<i64>()?;
    Some(idx.into())
}

#[derive(Default)]
struct Graph {
    coords: Vec<Point3>,
    adjacency: Vec<Vec<usize>>,
    cells: HashMap<Cell, Vec<usize>>,
}

impl Graph {
    /// The node within `TOLERANCE` of `pt`, made if there is none. `None` for a point too far
    /// out (or not finite) to hash.
    fn node(&mut self, pt: Point3) -> Option<usize> {
        let [x, y, z] = cell(pt)?;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let found = self.cells.get(&[x + dx, y + dy, z + dz]).and_then(|nodes| {
                        nodes.iter().copied().find(|&i| self.coords[i].near(&pt))
                    });
                    if found.is_some() {
                        return found;
                    }
                }
            }
        }
        let idx = self.coords.len();
        self.coords.push(pt);
        self.adjacency.push(Vec::new());
        self.cells.entry([x, y, z]).or_default().push(idx);
        Some(idx)
    }

    fn add_edge(&mut self, p0: Point3, p1: Point3) {
        let (Some(i0), Some(i1)) = (self.node(p0), self.node(p1)) else {
            return;
        };
        if i0 != i1 && !self.adjacency[i0].contains(&i1) {
            self.adjacency[i0].push(i1);
            self.adjacency[i1].push(i0);
        }
    }

    fn remove_edge(&mut self, i0: usize, i1: usize) {
        self.adjacency[i0].retain(|&i| i != i1);
        self.adjacency[i1].retain(|&i| i != i0);
    }

    /// Follows unused segments from `start` until a node has none left.
    fn walk(&mut self, start: usize) -> PolylineCurve<Point3> {
        let mut wire = vec![self.coords[start]];
        let (mut prev, mut current) = (None, start);
        while !self.adjacency[current].is_empty() {
            let here = self.coords[current];
            let next = match prev {
                Some(prev) if self.adjacency[current].len() > 1 => {
                    let ahead: Vector3 = here - self.coords[prev];
                    let straightness = |i: usize| {
                        let step: Vector3 = self.coords[i] - here;
                        ahead.dot(step) / (ahead.magnitude() * step.magnitude())
                    };
                    self.adjacency[current]
                        .iter()
                        .copied()
                        .max_by(|&a, &b| straightness(a).total_cmp(&straightness(b)))
                        .unwrap()
                }
                _ => self.adjacency[current][0],
            };
            self.remove_edge(current, next);
            wire.push(self.coords[next]);
            (prev, current) = (Some(current), next);
        }
        PolylineCurve(wire)
    }

    fn into_polylines(mut self) -> Vec<PolylineCurve<Point3>> {
        let mut res = Vec::new();
        // Each chain from a node with an odd number of unused segments ends at another such
        // node, so afterwards every node has an even number and every chain is closed.
        // Ends of branches go first, so a chain through a branch point goes straight on there.
        for ends_only in [true, false] {
            for start in 0..self.coords.len() {
                let degree = |graph: &Self| graph.adjacency[start].len();
                while degree(&self) % 2 == 1 && (!ends_only || degree(&self) == 1) {
                    res.push(self.walk(start));
                }
            }
        }
        // Closed chains start where they pass through no branch point, if they can.
        for pass in [true, false] {
            for start in 0..self.coords.len() {
                let degree = |graph: &Self| graph.adjacency[start].len();
                while degree(&self) > 0 && (!pass || degree(&self) == 2) {
                    res.push(self.walk(start));
                }
            }
        }
        res
    }
}

#[cfg(test)]
mod tests;
