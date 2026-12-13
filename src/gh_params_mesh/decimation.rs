//! Indexed, geometry-producing QEM. Deliberately separate from the display LOD.
use super::{checked_mesh, extract_faces, finite_coords};
use crate::engine::cancelled;
use crate::model::{MAX_TRIANGLES, Mesh};
use solidcraft_geom::{Aabb3, Bvh, Vec3, compare::closest_on_triangle};
use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

const NORMAL_COS: f64 = 0.5;

#[derive(Clone, Copy, Default)]
struct Quadric([f64; 10]);

impl Quadric {
    fn plane(n: Vec3, p: Vec3) -> Self {
        let (a, b, c, d) = (n.x, n.y, n.z, -n.dot(p));
        Self([
            a * a,
            a * b,
            a * c,
            a * d,
            b * b,
            b * c,
            b * d,
            c * c,
            c * d,
            d * d,
        ])
    }

    fn sum(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + other.0[i]))
    }

    fn at(self, p: Vec3) -> f64 {
        let [aa, ab, ac, ad, bb, bc, bd, cc, cd, dd] = self.0;
        let (x, y, z) = (p.x, p.y, p.z);
        aa * x * x
            + 2. * ab * x * y
            + 2. * ac * x * z
            + 2. * ad * x
            + bb * y * y
            + 2. * bc * y * z
            + 2. * bd * y
            + cc * z * z
            + 2. * cd * z
            + dd
    }

    // Minimize on the edge segment (not an unrestricted, potentially distant point).
    fn parameter(self, a: Vec3, b: Vec3) -> f64 {
        let (f0, f1, fm) = (self.at(a), self.at(b), self.at((a + b) * 0.5));
        let quadratic = 2. * (f0 + f1 - 2. * fm);
        let t = if quadratic > 1e-15 {
            ((quadratic + f0 - f1) / (2. * quadratic)).clamp(0., 1.)
        } else {
            0.5
        };
        [t, 0.5, 0., 1.]
            .into_iter()
            .min_by(|x, y| {
                self.at(a + (b - a) * *x)
                    .max(0.)
                    .total_cmp(&self.at(a + (b - a) * *y).max(0.))
            })
            .unwrap_or(0.5)
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    cost: f64,
    length: f64,
    u: usize,
    v: usize,
    stamps: (u32, u32),
    t: f64,
}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.length.total_cmp(&self.length))
            .then_with(|| (other.u, other.v).cmp(&(self.u, self.v)))
            .then_with(|| (other.t - 0.5).abs().total_cmp(&(self.t - 0.5).abs()))
            .then_with(|| other.t.total_cmp(&self.t))
    }
}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Candidate {}

fn normal(points: [Vec3; 3]) -> Option<Vec3> {
    let [a, b, c] = points;
    let n = (b - a).cross(c - a);
    let len = n.len();
    (len > 0. && len.is_finite()).then(|| n * (1. / len))
}

fn array(p: Vec3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

fn sorted(mut face: [usize; 3]) -> [usize; 3] {
    face.sort_unstable();
    face
}

struct State {
    pos: Vec<Vec3>,
    world: Vec<Vec3>,
    faces: Vec<Option<[usize; 3]>>,
    original_normals: Vec<Vec3>,
    around: Vec<BTreeSet<usize>>,
    fixed: Vec<bool>,
    quadrics: Vec<Quadric>,
    stamps: Vec<u32>,
    queue: BinaryHeap<Candidate>,
    live: usize,
}

impl State {
    fn new(mesh: &Mesh, stop: &dyn Fn() -> bool) -> Result<Self, String> {
        checked_mesh(mesh, MAX_TRIANGLES)?;
        if mesh.triangles.is_empty() || mesh.vertices.len() > MAX_TRIANGLES * 3 {
            return Err("空のメッシュ、または頂点数の上限超過です。".into());
        }
        if mesh.vertices.iter().any(|p| !finite_coords(*p)) {
            return Err("頂点座標が不正です。".into());
        }
        let world: Vec<_> = mesh.vertices.iter().copied().map(Vec3::from).collect();
        let origin = world[mesh.triangles[0][0] as usize];
        let scale = world.iter().map(|p| (*p - origin).len()).fold(0., f64::max);
        if !(scale > 0. && scale.is_finite()) {
            return Err("メッシュの大きさが不正です。".into());
        }
        let pos: Vec<_> = world.iter().map(|p| (*p - origin) * (1. / scale)).collect();
        let n = pos.len();
        let mut state = Self {
            pos,
            world,
            faces: Vec::with_capacity(mesh.triangles.len()),
            original_normals: Vec::with_capacity(mesh.triangles.len()),
            around: vec![BTreeSet::new(); n],
            fixed: vec![false; n],
            quadrics: vec![Quadric::default(); n],
            stamps: vec![0; n],
            queue: BinaryHeap::new(),
            live: mesh.triangles.len(),
        };
        let mut edges = BTreeMap::<(usize, usize), (usize, i32)>::new();
        let mut unique = BTreeSet::new();
        for (i, face) in mesh.triangles.iter().enumerate() {
            if i.is_multiple_of(1024) {
                cancelled(stop)?;
            }
            let t = face.map(|v| v as usize);
            let points = t.map(|v| state.pos[v]);
            let nrm = normal(points).ok_or("縮退した面があります。")?;
            if !unique.insert(sorted(t)) {
                return Err("重複した面があります。".into());
            }
            let q = Quadric::plane(nrm, points[0]);
            state.faces.push(Some(t));
            state.original_normals.push(nrm);
            for k in 0..3 {
                let (u, v) = (t[k], t[(k + 1) % 3]);
                state.around[u].insert(i);
                state.quadrics[u] = state.quadrics[u].sum(q);
                let entry = edges.entry((u.min(v), u.max(v))).or_default();
                entry.0 += 1;
                entry.1 += if u < v { 1 } else { -1 };
            }
        }
        for (&(u, v), &(count, direction)) in &edges {
            match (count, direction) {
                (1, _) => {
                    state.fixed[u] = true;
                    state.fixed[v] = true;
                }
                (2, 0) => {}
                _ => return Err("非多様体または面の向きが不整合です。".into()),
            }
        }
        // Edge-manifold input alone does not exclude a bow-tie vertex.
        for (v, incident) in state.around.iter().enumerate() {
            if v.is_multiple_of(1024) {
                cancelled(stop)?;
            }
            let mut links = BTreeMap::<usize, Vec<usize>>::new();
            for &f in incident {
                let Some(t) = state.faces[f] else {
                    continue;
                };
                let other: Vec<_> = t.into_iter().filter(|&w| w != v).collect();
                links.entry(other[0]).or_default().push(other[1]);
                links.entry(other[1]).or_default().push(other[0]);
            }
            if let Some(&first) = links.keys().next() {
                let mut visited = BTreeSet::new();
                let mut todo = vec![first];
                while let Some(w) = todo.pop() {
                    if visited.insert(w) {
                        todo.extend(links[&w].iter().copied());
                    }
                }
                if visited.len() != links.len() {
                    return Err("頂点に複数の面の扇が接続されています。".into());
                }
            }
        }
        for (i, &(u, v)) in edges.keys().enumerate() {
            if i.is_multiple_of(1024) {
                cancelled(stop)?;
            }
            state.offer(u, v);
        }
        Ok(state)
    }

    fn neighbours(&self, v: usize) -> BTreeSet<usize> {
        self.around[v]
            .iter()
            .filter_map(|&f| self.faces[f])
            .flatten()
            .filter(|&w| w != v)
            .collect()
    }

    fn offer(&mut self, u: usize, v: usize) {
        if self.fixed[u] && self.fixed[v] {
            return;
        }
        let (u, v) = (u.min(v), u.max(v));
        let (a, b) = (self.pos[u], self.pos[v]);
        let q = self.quadrics[u].sum(self.quadrics[v]);
        let options = if self.fixed[u] {
            [0., 0., 0., 0.]
        } else if self.fixed[v] {
            [1., 1., 1., 1.]
        } else {
            [q.parameter(a, b), 0.5, 0., 1.]
        };
        // A cheaper point can fail the normal check even though an endpoint
        // would be safe. Queue alternatives at their own QEM cost.
        for (i, &t) in options.iter().enumerate() {
            if options[..i].contains(&t) {
                continue;
            }
            let cost = q.at(a + (b - a) * t).max(0.);
            if cost.is_finite() {
                self.queue.push(Candidate {
                    cost,
                    length: (a - b).len2(),
                    u,
                    v,
                    stamps: (self.stamps[u], self.stamps[v]),
                    t,
                });
            }
        }
    }

    fn collapse(&mut self, candidate: Candidate) -> bool {
        let Candidate { u, v, t, .. } = candidate;
        let (keep, drop) = if self.fixed[v] { (v, u) } else { (u, v) };
        let interpolate = |a: Vec3, b: Vec3| {
            if t == 0. {
                a
            } else if t == 1. {
                b
            } else {
                a + (b - a) * t
            }
        };
        let p = interpolate(self.pos[u], self.pos[v]);
        let world_p = interpolate(self.world[u], self.world[v]);
        let shared: BTreeSet<_> = self.around[u]
            .intersection(&self.around[v])
            .copied()
            .collect();
        // All boundary edges and vertices stay in place. Only interior edges collapse.
        if shared.len() != 2 || self.live <= 2 {
            return false;
        }
        let nu = self.neighbours(u);
        let nv = self.neighbours(v);
        if nu.intersection(&nv).count() != shared.len() {
            return false;
        }
        let incident: Vec<_> = self.around[u].union(&self.around[v]).copied().collect();
        let mut unique = BTreeSet::new();
        for &f in &incident {
            if shared.contains(&f) {
                continue;
            }
            let Some(face) = self.faces[f] else {
                return false;
            };
            // Validate the actual emitted coordinates, not only normalized QEM
            // coordinates: rounding at a large translation can flatten a face.
            let original = face.map(|w| self.world[w]);
            let moved = face.map(|w| {
                if w == u || w == v {
                    world_p
                } else {
                    self.world[w]
                }
            });
            let area = |[a, b, c]: [Vec3; 3]| (b - a).cross(c - a).len();
            if area(moved) < area(original) * 1e-8 {
                return false;
            }
            let Some(after) = normal(moved) else {
                return false;
            };
            let Some(before) = normal(original) else {
                return false;
            };
            if before.dot(after) < NORMAL_COS || self.original_normals[f].dot(after) < NORMAL_COS {
                return false;
            }
            // Full face-link guard: a tetrahedron edge, for example, would leave
            // two copies of the same triangle despite the vertex-link count.
            let mapped = face.map(|w| if w == drop { keep } else { w });
            if !unique.insert(sorted(mapped)) {
                return false;
            }
        }
        for f in incident {
            let Some(face) = self.faces[f] else {
                continue;
            };
            for w in face {
                self.around[w].remove(&f);
            }
            if shared.contains(&f) {
                self.faces[f] = None;
                self.live -= 1;
            } else {
                let mapped = face.map(|w| if w == drop { keep } else { w });
                self.faces[f] = Some(mapped);
                for w in mapped {
                    self.around[w].insert(f);
                }
            }
        }
        self.pos[keep] = p;
        self.world[keep] = world_p;
        self.quadrics[keep] = self.quadrics[u].sum(self.quadrics[v]);
        // Eligibility and costs of edges in the changed one-ring can change,
        // including edges previously rejected for topology or normal reasons.
        let mut affected: BTreeSet<_> = nu.union(&nv).copied().collect();
        affected.extend([u, v]);
        for &w in &affected {
            self.stamps[w] = self.stamps[w].wrapping_add(1);
        }
        let mut reoffer = BTreeSet::new();
        for w in affected {
            for x in self.neighbours(w) {
                reoffer.insert((w.min(x), w.max(x)));
            }
        }
        for (a, b) in reoffer {
            self.offer(a, b);
        }
        true
    }

    fn simplify(&mut self, target: usize, stop: &dyn Fn() -> bool) -> Result<(), String> {
        while self.live > target {
            cancelled(stop)?;
            let Some(c) = self.queue.pop() else {
                return Err(format!(
                    "境界・位相・法線を保持すると目標面数に達しません（残り {} 面）。",
                    self.live
                ));
            };
            if c.stamps != (self.stamps[c.u], self.stamps[c.v]) {
                continue;
            }
            self.collapse(c);
            if self.queue.len() > self.faces.len() * 12 {
                self.queue.clear();
                for v in 0..self.pos.len() {
                    if v.is_multiple_of(1024) {
                        cancelled(stop)?;
                    }
                    for w in self.neighbours(v) {
                        if v < w {
                            self.offer(v, w);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn output(self) -> Result<Mesh, String> {
        let triangles: Vec<_> = self
            .faces
            .into_iter()
            .flatten()
            .map(|f| f.map(|v| v as u32))
            .collect();
        let mesh = Mesh {
            vertices: self.world.into_iter().map(array).collect(),
            triangles,
        };
        extract_faces(&mesh, &mesh.triangles)
    }
}

// Sampled two-sided surface deviation, not an exact Hausdorff certificate.
struct Surface {
    triangles: Vec<[Vec3; 3]>,
    bvh: Bvh,
}

impl Surface {
    fn new(mesh: &Mesh) -> Self {
        let triangles: Vec<_> = mesh
            .triangles
            .iter()
            .map(|t| t.map(|v| Vec3::from(mesh.vertices[v as usize])))
            .collect();
        let boxes: Vec<_> = triangles
            .iter()
            .map(|t| {
                let mut bounds = Aabb3::EMPTY;
                for p in t {
                    bounds.add(*p);
                }
                bounds
            })
            .collect();
        Self {
            triangles,
            bvh: Bvh::new(&boxes),
        }
    }

    fn contains_sample(&self, p: Vec3, tolerance: f64) -> bool {
        let found = Cell::new(false);
        let gap = |b: &Aabb3| {
            let axis = |x: f64, lo: f64, hi: f64| (lo - x).max(x - hi).max(0.);
            Vec3::new(
                axis(p.x, b.min.x, b.max.x),
                axis(p.y, b.min.y, b.max.y),
                axis(p.z, b.min.z, b.max.z),
            )
            .len()
        };
        self.bvh.visit(
            |b| !found.get() && gap(b) <= tolerance,
            |i| {
                let [a, b, c] = self.triangles[i as usize];
                if closest_on_triangle(p, a, b, c).dist(p) <= tolerance {
                    found.set(true);
                }
            },
        );
        found.get()
    }

    fn within(
        &self,
        other: &Self,
        tolerance: f64,
        stop: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        for (i, &[a, b, c]) in self.triangles.iter().enumerate() {
            if i.is_multiple_of(256) {
                cancelled(stop)?;
            }
            let samples = [
                a,
                b,
                c,
                (a + b) * 0.5,
                (b + c) * 0.5,
                (c + a) * 0.5,
                (a + b + c) * (1. / 3.),
            ];
            if samples
                .iter()
                .any(|&p| !other.contains_sample(p, tolerance))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

pub(super) fn reduce(
    mesh: &Mesh,
    target: usize,
    tolerance: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    let mut state = State::new(mesh, stop)?;
    if target >= mesh.triangles.len() {
        return Ok(mesh.clone());
    }
    state.simplify(target, stop)?;
    let result = state.output()?;
    if tolerance > 0. {
        let original = Surface::new(mesh);
        let reduced = Surface::new(&result);
        if !original.within(&reduced, tolerance, stop)?
            || !reduced.within(&original, tolerance, stop)?
        {
            return Err(
                "元形状との差が許容誤差を超えています。目標面数を増やしてください。".into(),
            );
        }
    }
    cancelled(stop)?;
    Ok(result)
}
