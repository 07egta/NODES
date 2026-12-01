//! Certified overlap of two closed, nondegenerate triangles. This module
//! classifies represented binary64 coordinates; it constructs no new points.
use super::P;
use crate::robust_geometry::{SegmentContact, orient2d, orient3d, segment_contact};
use std::cmp::Ordering::{self, Equal, Greater, Less};

fn project(p: P, axis: usize) -> [f64; 2] {
    [p[(axis + 1) % 3], p[(axis + 2) % 3]]
}

#[derive(Clone, Copy)]
struct Projection {
    axis: usize,
    sign: Ordering,
    triangle: [[f64; 2]; 3],
}

impl Projection {
    fn new(t: [P; 3]) -> Option<Self> {
        for axis in 0..3 {
            let triangle = t.map(|p| project(p, axis));
            let sign = orient2d(triangle[0], triangle[1], triangle[2])?.sign;
            if sign != Equal {
                return Some(Self {
                    axis,
                    sign,
                    triangle,
                });
            }
        }
        None
    }

    fn contains(self, p: [f64; 2]) -> Option<bool> {
        for i in 0..3 {
            let s = orient2d(self.triangle[i], self.triangle[(i + 1) % 3], p)?.sign;
            if s != Equal && s != self.sign {
                return Some(false);
            }
        }
        Some(true)
    }

    fn segment(self, p: P, q: P) -> Option<bool> {
        let (p, q) = (project(p, self.axis), project(q, self.axis));
        if self.contains(p)? || self.contains(q)? {
            return Some(true);
        }
        for i in 0..3 {
            let contact = segment_contact(p, q, self.triangle[i], self.triangle[(i + 1) % 3])?;
            if contact != SegmentContact::Disjoint {
                return Some(true);
            }
        }
        Some(false)
    }
}

pub(super) fn nondegenerate(t: [P; 3]) -> bool {
    Projection::new(t).is_some()
}

fn plane_signs(t: [P; 3], p: [P; 3]) -> Option<[Ordering; 3]> {
    Some([
        orient3d(t[0], t[1], t[2], p[0])?.sign,
        orient3d(t[0], t[1], t[2], p[1])?.sign,
        orient3d(t[0], t[1], t[2], p[2])?.sign,
    ])
}

fn strict_side(s: [Ordering; 3]) -> bool {
    s == [Less; 3] || s == [Greater; 3]
}

// Both endpoints on the plane: a closed 2D segment/triangle test.
// One endpoint on the plane: test that point directly.
// Otherwise a straddling segment pierces the triangle iff the three
// oriented tetrahedra around its line have consistent (inclusive) signs.
fn edge_hits(
    p: P,
    q: P,
    sp: Ordering,
    sq: Ordering,
    t: [P; 3],
    projection: Projection,
) -> Option<bool> {
    match (sp, sq) {
        (Equal, Equal) => return projection.segment(p, q),
        (Equal, _) => return projection.contains(project(p, projection.axis)),
        (_, Equal) => return projection.contains(project(q, projection.axis)),
        _ if sp == sq => return Some(false),
        _ => {}
    }
    let mut positive = false;
    let mut negative = false;
    for i in 0..3 {
        match orient3d(p, q, t[i], t[(i + 1) % 3])?.sign {
            Greater => positive = true,
            Less => negative = true,
            Equal => {}
        }
    }
    Some(!(positive && negative))
}

/// True exactly when two nondegenerate closed triangles intersect, including
/// point, edge and coplanar overlap. None means invalid/degenerate input.
/// There is no modelling tolerance and no intersection-coordinate construction.
pub fn triangle_contact(a: [P; 3], b: [P; 3]) -> Option<bool> {
    if a.iter().chain(&b).flatten().any(|p| !p.is_finite()) {
        return None;
    }
    let pa = Projection::new(a)?;
    let pb = Projection::new(b)?;
    let sa = plane_signs(b, a)?;
    let sb = plane_signs(a, b)?;
    if strict_side(sa) || strict_side(sb) {
        return Some(false);
    }
    // The endpoints of any nonempty line interval common to the triangles
    // lie on an edge of at least one triangle. The same edge enumeration
    // covers coplanar overlap, including complete containment.
    for i in 0..3 {
        let j = (i + 1) % 3;
        if edge_hits(a[i], a[j], sa[i], sa[j], b, pb)?
            || edge_hits(b[i], b[j], sb[i], sb[j], a, pa)?
        {
            return Some(true);
        }
    }
    Some(false)
}
