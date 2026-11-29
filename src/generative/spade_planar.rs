//! Large XY Delaunay backend. Spade supplies connectivity, NODES audits
//! the represented binary64 coordinates. This is a planar mesh, not a B-rep.
use crate::engine::{as_mesh, cancelled, finite_point};
use crate::model::{Mesh, Value};
use crate::robust_geometry::{incircle2d, orient2d};
use spade::{DelaunayTriangulation, Point2, Triangulation};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

const MAX_SITES: usize = 4096;

struct Edge {
    from: usize,
    to: usize,
    opposite: usize,
    paired: bool,
}

fn xy(p: [f64; 3]) -> [f64; 2] {
    [p[0], p[1]]
}

/// Stable exact-coordinate deduplication (including signed zero). Unlike
/// the legacy small-input path, no distance-based merging is performed.
pub(super) fn delaunay(
    input: &[[f64; 3]],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    if input.len() > MAX_SITES {
        return Err("ドロネー分割は 4096 点までです。".into());
    }
    let mut unique = BTreeSet::new();
    let mut vertices = Vec::with_capacity(input.len());
    for &p in input {
        cancelled(cancel)?;
        if !finite_point(p) {
            return Err("点の座標が不正です。".into());
        }
        let [x, y] = xy(p).map(|v| if v == 0. { 0. } else { v });
        if unique.insert((x.to_bits(), y.to_bits())) {
            vertices.push([x, y, 0.]);
        }
    }
    if vertices.len() < 3 {
        return Err("異なる 3 点以上が必要です。".into());
    }
    let points = vertices
        .iter()
        .map(|p| Point2::new(p[0], p[1]))
        .collect();
    // Bounded, non-interruptible library call. Check cancellation immediately
    // before and after; no partial result is published.
    cancelled(cancel)?;
    let dt = DelaunayTriangulation::<Point2<f64>>::bulk_load_stable(points)
        .map_err(|e| format!("ドロネー分割の入力が不正です: {e:?}"))?;
    cancelled(cancel)?;
    if dt.num_vertices() != vertices.len() {
        return Err("ドロネー分割で点数が変化しました。".into());
    }
    for v in dt.vertices() {
        let p = v.position();
        if vertices.get(v.index()) != Some(&[p.x, p.y, 0.]) {
            return Err("ドロネー分割の点順序が変化しました。".into());
        }
    }
    let mut triangles = Vec::with_capacity(dt.num_inner_faces());
    for face in dt.inner_faces() {
        cancelled(cancel)?;
        triangles.push(face.vertices().map(|v| v.index()));
    }
    audit(&vertices, &triangles, cancel)?;
    // Canonical order for stable output independently of face handle order.
    for t in &mut triangles {
        if t[1] < t[0] && t[1] < t[2] {
            t.rotate_left(1);
        } else if t[2] < t[0] && t[2] < t[1] {
            t.rotate_left(2);
        }
    }
    triangles.sort_unstable();
    as_mesh(
        Mesh {
            vertices,
            triangles: triangles
                .into_iter()
                .map(|t| t.map(|i| i as u32))
                .collect(),
        },
        cancel,
    )
}

fn audit(
    vertices: &[[f64; 3]],
    triangles: &[[usize; 3]],
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let mut used = vec![false; vertices.len()];
    let mut edges = BTreeMap::<(usize, usize), Edge>::new();
    let mut faces = BTreeSet::new();
    let invalid = || "ドロネー分割の位相または向きが不正です。".to_owned();
    for &[a, b, c] in triangles {
        cancelled(cancel)?;
        if [a, b, c].iter().any(|&i| i >= vertices.len()) {
            return Err(invalid());
        }
        let [p, q, r] = [a, b, c].map(|i| xy(vertices[i]));
        if orient2d(p, q, r).map(|v| v.sign) != Some(Ordering::Greater) {
            return Err(invalid());
        }
        let mut key = [a, b, c];
        key.sort_unstable();
        if !faces.insert(key) {
            return Err(invalid());
        }
        for i in [a, b, c] {
            used[i] = true;
        }
        for (from, to, opposite) in [(a, b, c), (b, c, a), (c, a, b)] {
            let edge = edges.entry((from.min(to), from.max(to))).or_insert(Edge {
                from,
                to,
                opposite,
                paired: false,
            });
            if edge.opposite == opposite {
                continue;
            }
            if edge.paired || edge.from != to || edge.to != from {
                return Err(invalid());
            }
            let [p, q, r, s] =
                [edge.from, edge.to, edge.opposite, opposite].map(|i| xy(vertices[i]));
            match incircle2d(p, q, r, s).map(|v| v.sign) {
                Some(Ordering::Less | Ordering::Equal) => edge.paired = true,
                _ => return Err("ドロネー条件を確認できません。".into()),
            }
        }
    }
    if triangles.is_empty()
        || used.iter().any(|v| !v)
        || vertices.len() + triangles.len() != edges.len() + 1
    {
        return Err(invalid());
    }
    // Boundary must form a single convex directed loop. Connectivity is
    // supplied by Spade; this is a local audit, not a full intersection proof.
    let mut boundary = BTreeMap::new();
    for edge in edges.values().filter(|e| !e.paired) {
        if boundary.insert(edge.from, edge.to).is_some() {
            return Err(invalid());
        }
    }
    let (&start, _) = boundary.first_key_value().ok_or_else(invalid)?;
    let mut current = start;
    for i in 0..boundary.len() {
        cancelled(cancel)?;
        let next = *boundary.get(&current).ok_or_else(invalid)?;
        let after = *boundary.get(&next).ok_or_else(invalid)?;
        let [a, b, c] = [current, next, after].map(|k| xy(vertices[k]));
        if orient2d(a, b, c).is_none_or(|v| v.sign == Ordering::Less) {
            return Err(invalid());
        }
        current = next;
        if current == start && i + 1 != boundary.len() {
            return Err(invalid());
        }
    }
    if current != start {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_preserves_area_and_original_order() {
        let mut p: Vec<_> = (0..289)
            .map(|i| [(i % 17) as f64, (i / 17) as f64, 5.])
            .collect();
        p.push([-0., 0., 7.]);
        let a = super::super::delaunay(&p, &|| false).unwrap();
        let Value::Mesh(m) = &a[0] else {
            panic!("mesh expected");
        };
        assert_eq!(m.vertices.len(), 289);
        assert_eq!(m.triangles.len(), 512);
        assert_eq!(m.vertices[288], [16., 16., 0.]);
        let area: f64 = m
            .triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| m.vertices[i as usize]);
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.
            })
            .sum();
        assert_eq!(area, 256.);
        assert_eq!(a, super::super::delaunay(&p, &|| false).unwrap());
    }

    #[test]
    fn rejects_degenerate_nonfinite_over_budget_and_cancelled() {
        let p: Vec<_> = (0..300).map(|i| [i as f64, 0., 0.]).collect();
        assert!(delaunay(&p, &|| false).is_err());
        assert!(delaunay(&p, &|| true).is_err());
        assert!(delaunay(&vec![[0.; 3]; MAX_SITES + 1], &|| false).is_err());
        assert!(delaunay(&[[f64::NAN, 0., 0.]; 300], &|| false).is_err());
    }

    #[test]
    fn local_audit_rejects_wrong_diagonal() {
        let p = [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 0.9, 0.]];
        assert!(audit(&p, &[[0, 1, 2], [0, 2, 3]], &|| false).is_err());
        assert!(audit(&p, &[[0, 1, 3], [1, 2, 3]], &|| false).is_ok());
    }
}
