//! Admission checks for straight-edge planar trim loops. No sampling or vertex welding.
use solidcraft_geom::{Loop2, Vec2, Vec3};

use super::{PlanarBodyEdge, PlanarBodyFace, plane_axes};

// Use local projected coordinates, and treat uncertain collinear orientations as contact.
fn orientation(a: Vec2, b: Vec2, c: Vec2) -> i8 {
    let u = b - a;
    let v = c - a;
    let left = u.x * v.y;
    let right = u.y * v.x;
    let det = left - right;
    let error = 16.0 * f64::EPSILON * (left.abs() + right.abs());
    if det > error {
        1
    } else if det < -error {
        -1
    } else {
        0
    }
}

fn on_box(a: Vec2, b: Vec2, p: Vec2) -> bool {
    p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

fn segments_touch(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let ab_c = orientation(a, b, c);
    let ab_d = orientation(a, b, d);
    let cd_a = orientation(c, d, a);
    let cd_b = orientation(c, d, b);
    (ab_c * ab_d < 0 && cd_a * cd_b < 0)
        || (ab_c == 0 && on_box(a, b, c))
        || (ab_d == 0 && on_box(a, b, d))
        || (cd_a == 0 && on_box(c, d, a))
        || (cd_b == 0 && on_box(c, d, b))
}

fn charge(work: &mut usize, amount: usize) -> Result<(), &'static str> {
    *work = work.checked_sub(amount).ok_or("boundary validation budget exceeded")?;
    Ok(())
}

fn contains(poly: &[Vec2], p: Vec2) -> bool {
    let mut inside = false;
    for (i, &a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y) {
            inside = !inside;
        }
    }
    inside
}

struct Segment {
    ring: usize,
    index: usize,
    a: Vec2,
    b: Vec2,
}

// Called only after references and topological loop closures have been checked.
pub(super) fn boundary_order(face: &PlanarBodyFace, positions: &[Vec3], edges: &[PlanarBodyEdge], work: &mut usize) -> Result<usize, &'static str> {
    let normal = face.normal.normalized().ok_or("invalid face normal")?;
    let (u, v) = plane_axes(normal);
    let first = face.loops[0][0];
    let e = edges[first.edge];
    let anchor = positions[if first.forward { e.start } else { e.end }];
    let mut polygons = Vec::with_capacity(face.loops.len());
    let mut outer = None;
    for (index, ring) in face.loops.iter().enumerate() {
        charge(work, ring.len())?;
        let mut poly = Vec::with_capacity(ring.len());
        for coedge in ring {
            let edge = edges[coedge.edge];
            let point = positions[if coedge.forward { edge.start } else { edge.end }];
            // Account for world-coordinate roundoff, but do not move or weld any vertices.
            let tolerance = 1e-9 + 32.0 * f64::EPSILON * point.len().max(face.origin.len());
            if !tolerance.is_finite() || (point - face.origin).dot(normal).abs() > tolerance {
                return Err("boundary vertex is off the face plane");
            }
            let delta = point - anchor;
            poly.push(Vec2::new(delta.dot(u), delta.dot(v)));
        }
        let area = Loop2::polygon(&poly).signed_area();
        if !area.is_finite() || area == 0.0 {
            return Err("zero or non-finite boundary area");
        }
        if area > 0.0 && outer.replace(index).is_some() {
            return Err("multiple outer boundaries or incorrect hole winding");
        }
        polygons.push(poly);
    }
    let outer = outer.ok_or("outer boundary disagrees with the face normal")?;
    let mut segments = Vec::new();
    for (ring, poly) in polygons.iter().enumerate() {
        let n = poly.len();
        for i in 0..n {
            let a = poly[i];
            let b = poly[(i + 1) % n];
            let previous = poly[(i + n - 1) % n];
            if a == b || (orientation(previous, a, b) == 0 && (previous - a).dot(b - a) > 0.0) {
                return Err("collapsed or backtracking boundary");
            }
            segments.push(Segment { ring, index: i, a, b });
        }
    }
    // Sorted bounding boxes prune separated segments; charge every candidate, including
    // discarded ones. Reject pathological inputs instead of accepting unchecked topology.
    charge(work, segments.len().saturating_mul(usize::BITS as usize - segments.len().leading_zeros() as usize))?;
    segments.sort_unstable_by(|a, b| a.a.x.min(a.b.x).total_cmp(&b.a.x.min(b.b.x)));
    for (i, s) in segments.iter().enumerate() {
        for t in &segments[i + 1..] {
            charge(work, 1)?;
            if t.a.x.min(t.b.x) > s.a.x.max(s.b.x) {
                break;
            }
            if s.ring == t.ring {
                let n = polygons[s.ring].len();
                if (s.index + 1) % n == t.index || (t.index + 1) % n == s.index {
                    continue;
                }
            }
            if segments_touch(s.a, s.b, t.a, t.b) {
                return Err("self-intersecting or touching boundaries");
            }
        }
    }

    // With no crossing or touching, one vertex suffices for containment. Nested holes
    // represent islands, which cannot be represented as a second hole of this face.
    for (i, hole) in polygons.iter().enumerate() {
        if i == outer {
            continue;
        }
        charge(work, polygons[outer].len())?;
        if !contains(&polygons[outer], hole[0]) {
            return Err("hole lies outside the outer boundary");
        }
        for (j, other) in polygons.iter().enumerate().skip(i + 1) {
            if j == outer {
                continue;
            }
            charge(work, hole.len().saturating_add(other.len()))?;
            if contains(hole, other[0]) || contains(other, hole[0]) {
                return Err("nested holes");
            }
        }
    }
    Ok(outer)
}
