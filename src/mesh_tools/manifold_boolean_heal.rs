//! Removes the near-zero-area triangles an exact Boolean can leave behind.
//!
//! Every mesh output is rejected when a triangle's doubled area
//! `|(b−a)×(c−a)|` is below 1e-12 (`validate_mesh`). The exact engine keeps
//! such triangles where a cut passes within a hair of an existing vertex or
//! edge: a cap (one corner almost on the opposite edge) or a tiny triangle.
//! A cap is removed by flipping its long edge, which leaves the surface where
//! it was; a tiny triangle by collapsing an edge shorter than [`MAX_COLLAPSE`].
//! Each change keeps the mesh closed, edge-manifold and consistently
//! oriented, or is not made. Anything left is still reported by the output
//! check instead of being hidden.
use crate::engine::cancelled;
use crate::model::Mesh;
use std::collections::{HashMap, HashSet};

/// The zero-area threshold of `validate_mesh` on `|(b−a)×(c−a)|`.
const ZERO_AREA: f64 = 1e-12;
/// Longest edge collapsed, in model units (10 nm): far below any feature a
/// mesh tool or printer resolves, so moving a vertex this far is invisible.
const MAX_COLLAPSE: f64 = 1e-5;
/// Each repair rescans the mesh, so only a handful are made.
const MAX_REPAIRS: usize = 64;

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normal(v: &[[f64; 3]], t: [u32; 3]) -> [f64; 3] {
    let [a, b, c] = t.map(|i| v[i as usize]);
    cross(sub(b, a), sub(c, a))
}

fn tiny(v: &[[f64; 3]], t: [u32; 3]) -> bool {
    dot(normal(v, t), normal(v, t)).sqrt() < ZERO_AREA
}

/// A replacement triangle is acceptable when it passes the output check and
/// faces the same way as the surface it replaces.
fn sound(v: &[[f64; 3]], t: [u32; 3], reference: [f64; 3]) -> bool {
    !tiny(v, t) && dot(normal(v, t), reference) > 0.
}

pub(super) fn heal_small_triangles(
    mesh: &mut Mesh,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    if !mesh.triangles.iter().any(|&t| tiny(&mesh.vertices, t)) {
        return Ok(());
    }
    for _ in 0..MAX_REPAIRS {
        cancelled(cancel)?;
        let edges: HashMap<(u32, u32), usize> = mesh
            .triangles
            .iter()
            .enumerate()
            .flat_map(|(i, t)| (0..3).map(move |k| ((t[k], t[(k + 1) % 3]), i)))
            .collect();
        let repaired = (0..mesh.triangles.len()).any(|i| {
            tiny(&mesh.vertices, mesh.triangles[i])
                && (flip_cap(mesh, &edges, i) || collapse_tiny(mesh, &edges, i))
        });
        if !repaired {
            break;
        }
    }
    let mut used = vec![u32::MAX; mesh.vertices.len()];
    let mut vertices = Vec::new();
    for t in &mut mesh.triangles {
        for i in t.iter_mut() {
            if used[*i as usize] == u32::MAX {
                used[*i as usize] = vertices.len() as u32;
                vertices.push(mesh.vertices[*i as usize]);
            }
            *i = used[*i as usize];
        }
    }
    mesh.vertices = vertices;
    Ok(())
}

/// Triangle (p, q, r) with r almost on its longest edge pq, and the neighbour
/// (q, p, s) across that edge, become (r, p, s) and (r, s, q): the surface
/// is unchanged up to the cap's own height.
fn flip_cap(mesh: &mut Mesh, edges: &HashMap<(u32, u32), usize>, i: usize) -> bool {
    let v = &mesh.vertices;
    let t = mesh.triangles[i];
    let length = |k: usize| {
        let d = sub(v[t[(k + 1) % 3] as usize], v[t[k] as usize]);
        dot(d, d)
    };
    let k = (0..3)
        .max_by(|&a, &b| length(a).total_cmp(&length(b)))
        .unwrap_or(0);
    let (p, q, r) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
    let Some(&j) = edges.get(&(q, p)) else {
        return false;
    };
    let other = mesh.triangles[j];
    let Some(&s) = other.iter().find(|&&x| x != p && x != q) else {
        return false;
    };
    if s == r || edges.contains_key(&(r, s)) || edges.contains_key(&(s, r)) {
        return false;
    }
    let reference = normal(v, other);
    let (a, b) = ([r, p, s], [r, s, q]);
    // Two caps on the same long edge (both corners almost on it) give two
    // flat triangles here. Each is again a cap whose long edge borders a real
    // triangle, so the next flips finish the job; the topology stays closed.
    if !tiny(v, other) && !(sound(v, a, reference) && sound(v, b, reference)) {
        return false;
    }
    mesh.triangles[i] = a;
    mesh.triangles[j] = b;
    true
}

/// Collapses one short edge of triangle `i`, merging one end into the other.
/// Of the allowed collapses, the one that changes the volume least is taken.
fn collapse_tiny(mesh: &mut Mesh, edges: &HashMap<(u32, u32), usize>, i: usize) -> bool {
    let v = &mesh.vertices;
    let t = mesh.triangles[i];
    let mut best: Option<(f64, u32, u32, usize)> = None;
    for k in 0..3 {
        let (a, b) = (t[k], t[(k + 1) % 3]);
        let d = sub(v[b as usize], v[a as usize]);
        if dot(d, d) > MAX_COLLAPSE * MAX_COLLAPSE {
            continue;
        }
        let Some(&j) = edges.get(&(b, a)) else {
            continue;
        };
        for (from, to) in [(a, b), (b, a)] {
            if let Some(change) = collapse_change(mesh, i, j, from, to)
                && best.is_none_or(|(c, ..)| change < c)
            {
                best = Some((change, from, to, j));
            }
        }
    }
    let Some((_, from, to, j)) = best else {
        return false;
    };
    for t in &mut mesh.triangles {
        for x in t.iter_mut() {
            if *x == from {
                *x = to;
            }
        }
    }
    let (hi, lo) = (i.max(j), i.min(j));
    mesh.triangles.swap_remove(hi);
    mesh.triangles.swap_remove(lo);
    true
}

/// The absolute volume change of merging `from` into `to`, when the result
/// stays manifold (link condition) and no remaining triangle degenerates or
/// turns over; `i` and `j` are the two triangles on the edge.
fn collapse_change(mesh: &Mesh, i: usize, j: usize, from: u32, to: u32) -> Option<f64> {
    let v = &mesh.vertices;
    let ring = |x: u32| -> HashSet<u32> {
        mesh.triangles
            .iter()
            .filter(|t| t.contains(&x))
            .flatten()
            .copied()
            .filter(|&y| y != x)
            .collect()
    };
    let third = |t: [u32; 3]| t.into_iter().find(|&x| x != from && x != to);
    let (o1, o2) = (third(mesh.triangles[i])?, third(mesh.triangles[j])?);
    let shared: HashSet<u32> = ring(from).intersection(&ring(to)).copied().collect();
    // The opposite corners lose a neighbour: keep them on at least three, so
    // a whole tetrahedron never folds into a flat pair of triangles.
    if o1 == o2 || shared != HashSet::from([o1, o2]) || ring(o1).len() < 4 || ring(o2).len() < 4 {
        return None;
    }
    let origin = v[to as usize];
    let tet = |t: [u32; 3]| {
        let [a, b, c] = t.map(|x| sub(v[x as usize], origin));
        dot(a, cross(b, c)) / 6.
    };
    let mut change = 0.;
    for (n, &t) in mesh.triangles.iter().enumerate() {
        if !t.contains(&from) {
            continue;
        }
        change -= tet(t);
        if n == i || n == j {
            continue;
        }
        let moved = t.map(|x| if x == from { to } else { x });
        if !sound(v, moved, normal(v, t)) {
            return None;
        }
        change += tet(moved);
    }
    Some(change.abs())
}
