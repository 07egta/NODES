//! Exact point-in-mesh test of the mesh inclusion node.
//!
//! Every decision is a certified `orient3d`/`orient2d` sign of represented
//! binary64 coordinates (interval filter, exact integer fallback), so there is
//! no distance threshold, no hit-parameter threshold and no merging of nearby
//! hits. Ties are handled one way only:
//! - a point exactly on a face, edge or corner is inside (the solid is closed);
//! - a ray that touches an edge or corner ahead of the point, or runs inside a
//!   face's plane, decides nothing and the next direction is tried.
//!
//! A ray is the half-line from `o` through the represented point `q`, so its
//! direction never has to be rounded once more.
use super::{INSIDE_RAYS, checked_mesh, corners};
use crate::engine::cancelled;
use crate::model::{MAX_TRIANGLES, Mesh};
use crate::robust_geometry::{orient2d, orient3d};
use std::cmp::Ordering::{self, Equal, Greater, Less};

type P = [f64; 3];

/// Most ray directions tried before giving up.
const MAX_RAYS: usize = 32;
/// Clean rays whose parities are put to a majority vote (as before, for open meshes).
const VOTES: usize = 3;

fn side(a: P, b: P, c: P, d: P) -> Result<Ordering, String> {
    orient3d(a, b, c, d)
        .map(|s| s.sign)
        .ok_or_else(|| "座標が有限ではありません。".to_string())
}

/// Whether `p`, whose side of the triangle's plane is `at_p`, lies on the
/// closed triangle. Degenerate triangles hold no point.
fn on_triangle(p: P, [a, b, c]: [P; 3], at_p: Ordering) -> Result<bool, String> {
    if at_p != Equal {
        return Ok(false);
    }
    // Coplanar: dropping one coordinate is exact and keeps containment for any
    // projection in which the triangle keeps its area.
    for (i, j) in [(1, 2), (2, 0), (0, 1)] {
        let f = |x: P| [x[i], x[j]];
        let s2 = |u: P, v: P, w: P| orient2d(f(u), f(v), f(w)).map(|s| s.sign);
        let area = s2(a, b, c).ok_or("座標が有限ではありません。")?;
        if area == Equal {
            continue;
        }
        let edges = [s2(a, b, p), s2(b, c, p), s2(c, a, p)];
        return Ok(edges.iter().all(|&s| s == Some(Equal) || s == Some(area)));
    }
    Ok(false)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Miss,
    Cross,
    Touch,
}

/// How the half-line from `o` through `q` meets the closed triangle.
#[cfg(test)]
fn ray_crossing(o: P, q: P, face: [P; 3]) -> Result<Hit, String> {
    let at_o = side(face[0], face[1], face[2], o)?;
    crossing(o, q, face, at_o)
}

/// [`ray_crossing`] with `at_o = orient(a, b, c, o)` already known.
fn crossing(o: P, q: P, [a, b, c]: [P; 3], at_o: Ordering) -> Result<Hit, String> {
    // Plücker signs of the line against the three edges.
    let s = [side(o, q, a, b)?, side(o, q, b, c)?, side(o, q, c, a)?];
    if s.contains(&Less) && s.contains(&Greater) {
        return Ok(Hit::Miss);
    }
    let sigma = if s.contains(&Greater) {
        Greater
    } else if s.contains(&Less) {
        Less
    } else {
        // In the face's plane, or a degenerate face: undecidable here.
        return Ok(Hit::Touch);
    };
    // The edge signs sum to orient(a,b,c,q) - orient(a,b,c,o), so the line meets
    // the plane at t = -orient(a,b,c,o) / sum: ahead of `o` exactly when
    // orient(a,b,c,o) has the opposite sign of `sigma`.
    Ok(if at_o == sigma {
        Hit::Miss
    } else if at_o == Equal || s.contains(&Equal) {
        Hit::Touch
    } else {
        Hit::Cross
    })
}

/// A face with its coordinate bounds and, once a ray reaches its box, the side
/// of its plane the query point is on.
struct Face {
    corners: [P; 3],
    at_o: Option<Ordering>,
    lo: P,
    hi: P,
}

impl Face {
    /// Whether the half-line from `o` through `q` certainly misses the face's
    /// bounding box. On every axis the half-line keeps the exact sign of
    /// `q - o`, so this compares represented coordinates only.
    fn behind(&self, o: P, q: P) -> bool {
        (0..3).any(|i| match q[i].total_cmp(&o[i]) {
            Greater => self.hi[i] < o[i],
            Less => self.lo[i] > o[i],
            Equal => self.hi[i] < o[i] || self.lo[i] > o[i],
        })
    }
}

/// Unit direction number `k`: the fixed inside rays, then a spherical
/// Fibonacci sequence with irrational offsets.
fn direction(k: usize) -> P {
    if let Some(d) = INSIDE_RAYS.get(k) {
        return *d;
    }
    let k = k as f64;
    let z = 1. - 2. * (k * 0.618_033_988_749_894_9 + 0.123_456_7).fract();
    let r = (1. - z * z).max(0.).sqrt();
    let phi = k * 2.399_963_229_728_653 + 0.5;
    [r * phi.cos(), r * phi.sin(), z]
}

/// Whether `o` is inside the closed mesh (boundary points included).
pub(super) fn inside(mesh: &Mesh, o: P, stop: &dyn Fn() -> bool) -> Result<bool, String> {
    checked_mesh(mesh, MAX_TRIANGLES)?;
    if o.iter().any(|x| !x.is_finite()) {
        return Err("点の座標が有限ではありません。".into());
    }
    let mut faces = Vec::with_capacity(mesh.triangles.len());
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index.is_multiple_of(4096) {
            cancelled(stop)?;
        }
        let face = corners(mesh, *t)?;
        let [a, b, c] = face;
        let bound = |f: fn(f64, f64) -> f64| [0, 1, 2].map(|i| f(f(a[i], b[i]), c[i]));
        let (lo, hi) = (bound(f64::min), bound(f64::max));
        // Only a face whose closed box holds `o` can hold `o`; the plane side
        // of every other face is left until a ray reaches its box.
        let mut at_o = None;
        if (0..3).all(|i| lo[i] <= o[i] && o[i] <= hi[i]) {
            let side_o = side(a, b, c, o)?;
            if on_triangle(o, face, side_o)? {
                return Ok(true);
            }
            at_o = Some(side_o);
        }
        faces.push(Face {
            corners: face,
            at_o,
            lo,
            hi,
        });
    }
    // A step comparable to the point's own size, so `q` differs from `o`.
    let size = o.iter().fold(1_f64, |m, x| m.max(x.abs()));
    let (mut votes, mut odd_votes) = (0, 0);
    for k in 0..MAX_RAYS {
        let d = direction(k);
        let q = [o[0] + d[0] * size, o[1] + d[1] * size, o[2] + d[2] * size];
        if q == o || q.iter().any(|x| !x.is_finite()) {
            continue;
        }
        let mut odd = false;
        let mut clean = true;
        for (index, face) in faces.iter_mut().enumerate() {
            if index.is_multiple_of(4096) {
                cancelled(stop)?;
            }
            if face.behind(o, q) {
                continue;
            }
            let at_o = match face.at_o {
                Some(at_o) => at_o,
                None => {
                    let [a, b, c] = face.corners;
                    *face.at_o.insert(side(a, b, c, o)?)
                }
            };
            match crossing(o, q, face.corners, at_o)? {
                Hit::Miss => {}
                Hit::Cross => odd = !odd,
                Hit::Touch => {
                    clean = false;
                    break;
                }
            }
        }
        if clean {
            votes += 1;
            odd_votes += usize::from(odd);
            if votes == VOTES {
                break;
            }
        }
    }
    if votes > 0 {
        return Ok(2 * odd_votes > votes);
    }
    Err("判定用の光線がどの方向でも辺や頂点に触れるため、内外を決められませんでした。".into())
}

#[cfg(test)]
mod tests;
