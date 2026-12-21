//! A deliberately narrow enclosed-volume certificate for raw axial rational prisms.
//! No tolerance is used to close seams. Refused cases retain existing measurements.
use crate::body::Body;
use solidcraft_geom::brep::{Brep, Curve, Edge as PortableEdge, EdgeUse, Face, Shell, Surface};

pub(super) fn certified_volume(b: &Body) -> Option<f64> {
    let shells = b.shell_count();
    if b.is_mesh() || !(1..=8).contains(&shells) || b.face_count() != 4 * shells || b.vertex_count() != 4 * shells {
        return None;
    }
    let (desc, declared_tolerance) = b.inspection_topology().ok()?;
    if declared_tolerance.is_some() {
        return None;
    }
    let fence = certified_compound_interval(desc)?;
    let width = (fence.hi - fence.lo).next_up();
    if fence.lo <= 0. || !width.is_finite() || width > 1e-8_f64.max(fence.lo * 2e-11) {
        return None;
    }
    let value = fence.lo + width * 0.5;
    (value.is_finite() && (fence.lo..=fence.hi).contains(&value)).then_some(value)
}
// Every shell is independently a closed, positive prism. Add volumes only
// when all material is provably separate. A false negative falls through to
// the existing compound measurement; overlapping/nested shells never add.
fn certified_compound_interval(desc: Brep) -> Option<I> {
    if desc.shells.len() == 1 {
        return volume(&desc);
    }
    if !(2..=8).contains(&desc.shells.len()) {
        return None;
    }
    let mut previous: Vec<([I; 3], Brep)> = Vec::with_capacity(desc.shells.len());
    let mut total = I::p(0.)?;
    let mut budget = 1024;
    for shell in desc.shells {
        if shell.faces.len() != 4 || shell.vertices.len() != 4 {
            return None;
        }
        let bound = convex_edge_box(&shell)?;
        let shell = Brep { version: desc.version, shells: vec![shell] };
        let component = volume(&shell)?;
        if component.lo <= 0. {
            return None;
        }
        for (other, before) in &previous {
            if !bound.iter().zip(other).any(|(a, b)| a.hi < b.lo || b.hi < a.lo) && !refined_separated_xy(before, &shell, &mut budget)? {
                return None;
            }
        }
        total = total.add(component)?;
        previous.push((bound, shell));
    }
    Some(total)
}

// Only considered after both independent raw axial-prism volume certificates.
// Their fill, identical projected cap outlines and carried rails make XY
// support of that boundary sufficient for support of the *whole* extrusion.
fn refined_separated_xy(a: &Brep, b: &Brep, budget: &mut usize) -> Option<bool> {
    // Common representable coordinate frame for both bodies, never
    // independently subtract their centers. The carried inputs are enclosed
    // on read and every homogeneous operation below rounds outwards.
    fn span_set(body: &Brep) -> Option<Vec<Patch>> {
        let [shell] = body.shells.as_slice() else {
            return None;
        };
        let admitted = paired_caps::admit(body)?;
        let edges = live_edges(shell, admitted.upper)?;
        let mut spans = Vec::with_capacity(8);
        for edge in edges {
            spans.extend(around(edge, [0., 0.])?);
        }
        (!spans.is_empty() && spans.len() <= 8).then_some(spans)
    }

    #[derive(Clone, Copy)]
    struct Leaf {
        // Row [projected homogeneous numerator, homogeneous weight].
        points: [[I; 2]; 3],
        upper: f64,
        depth: u8,
    }

    struct Support {
        leaves: Vec<Leaf>,
        lower: f64,
    }

    impl Support {
        fn push(&mut self, points: [[I; 2]; 3], depth: u8, inherited: f64) -> Option<()> {
            let [a, b, c] = points;
            let [a, b, c] = [a[0].div(a[1])?, b[0].div(b[1])?, c[0].div(c[1])?];
            // The actual endpoints provide a lower bound for this support;
            // the internal control point is used only for the upper bound.
            self.lower = self.lower.max(a.lo).max(c.lo);
            let upper = inherited.min(a.hi.max(b.hi).max(c.hi));
            self.leaves.push(Leaf { points, upper, depth });
            Some(())
        }

        fn new(spans: &[Patch], [x, y]: [f64; 2]) -> Option<Self> {
            // The fixed 2e-8 endpoint allowance is expressed for direction
            // components no larger than one. Reject larger candidates here so
            // an accidental unnormalised direction cannot shrink that margin.
            if !x.is_finite() || !y.is_finite() || x.abs() > 1. || y.abs() > 1. || (x == 0. && y == 0.) {
                return None;
            }
            // The direction is only a candidate; the strict support
            // inequality below remains the sole acceptance test. Interval
            // multiplication encloses the projection for any finite direction.
            let (x, y) = (I::p(x)?, I::p(y)?);
            let mut support = Self { leaves: Vec::with_capacity(spans.len()), lower: f64::NEG_INFINITY };
            for &[a, b, c] in spans {
                let project = |[u, v, w]: [I; 3]| Some([u.mul(x)?.add(v.mul(y)?)?, w]);
                support.push([project(a)?, project(b)?, project(c)?], 0, f64::INFINITY)?;
            }
            Some(support)
        }

        fn top(&self) -> Option<(usize, Leaf)> {
            self.leaves.iter().copied().enumerate().max_by(|(_, a), (_, b)| a.upper.total_cmp(&b.upper).then_with(|| b.depth.cmp(&a.depth)))
        }

        fn split(&mut self, top: usize, budget: &mut usize) -> Option<()> {
            let top = self.leaves.swap_remove(top);
            if top.depth == 16 {
                return None;
            }
            *budget = budget.checked_sub(1)?;
            let half = I::p(0.5)?;
            let midpoint = |a: [I; 2], b: [I; 2]| Some([a[0].add(b[0])?.mul(half)?, a[1].add(b[1])?.mul(half)?]);
            let [a, b, c] = top.points;
            let d = midpoint(a, b)?;
            let e = midpoint(b, c)?;
            let f = midpoint(d, e)?;
            self.push([a, d, f], top.depth + 1, top.upper)?;
            self.push([f, e, c], top.depth + 1, top.upper)?;
            Some(())
        }
    }

    let vertices = |body: &Brep, x: f64, y: f64| {
        body.shells.first()?.vertices.iter().try_fold(f64::NEG_INFINITY, |upper, p| {
            let u = I::p(x)?.mul(I::p(p[0])?)?;
            let v = I::p(y)?.mul(I::p(p[1])?)?;
            Some(upper.max(u.add(v)?.hi))
        })
    };
    // The two cap seams give each axial prism four vertices; their XY mean is
    // the cap centre for the symmetric case. This average is only a direction
    // proposal, not a centre certificate and never an acceptance criterion.
    // Dividing by the largest component keeps both components inside the
    // constructor's absolute-value <= 1 precondition for the fixed 2e-8
    // endpoint allowance. The strict interval support test still decides
    // acceptance, so a bad candidate can only return an inconclusive fallback.
    let center = |body: &Brep| -> Option<[f64; 2]> {
        let shell = body.shells.first()?;
        if shell.vertices.is_empty() {
            return None;
        }
        let mut x = 0.;
        let mut y = 0.;
        for point in &shell.vertices {
            x += point[0];
            y += point[1];
        }
        let center = [x / shell.vertices.len() as f64, y / shell.vertices.len() as f64];
        center.into_iter().all(f64::is_finite).then_some(center)
    };
    let (a_body, b_body) = (a, b);
    let mut directions = vec![[1., 0.], [-1., 0.], [0., 1.], [0., -1.], [1., 1.], [-1., -1.], [1., -1.], [-1., 1.]];
    if let (Some(a_center), Some(b_center)) = (center(a_body), center(b_body)) {
        let difference = [b_center[0] - a_center[0], b_center[1] - a_center[1]];
        let scale = difference[0].abs().max(difference[1].abs());
        if scale.is_finite() && scale > 0. {
            directions.push([difference[0] / scale, difference[1] / scale]);
        }
    }
    let a = span_set(a_body)?;
    let b = span_set(b_body)?;
    for [x, y] in directions {
        let (mut a, mut b) = (Support::new(&a, [x, y])?, Support::new(&b, [-x, -y])?);
        let (a_vertices, b_vertices) = (vertices(a_body, x, y)?, vertices(b_body, -x, -y)?);
        for step in 0..=64 {
            let ((ia, la), (ib, lb)) = (a.top()?, b.top()?);
            // Include explicit vertices and the independently admitted raw
            // cap/rail endpoint residuals. Padding only makes the result
            // more conservative. Round it toward the unsafe side.
            let a_upper = (la.upper.max(a_vertices) + 2e-8).next_up();
            let b_upper = (lb.upper.max(b_vertices) + 2e-8).next_up();
            if a_upper < -b_upper {
                return Some(true);
            }
            if a.lower >= -b.lower || *budget == 0 || step == 64 {
                break;
            }
            let (first_a, first_b) = (la.depth < 16, lb.depth < 16);
            if !first_a && !first_b {
                break;
            }
            if first_a && (!first_b || la.upper - a.lower >= lb.upper - b.lower) {
                a.split(ia, budget)?;
            } else {
                b.split(ib, budget)?;
            }
        }
    }
    Some(false)
}

// The complete axial-prism proof subsequently validates that the sides use
// the same two projected cap outlines and that the caps are filled. Positive
// rational controls bound those outlines by their convex hull. The box of
// all carried points therefore bounds the entire proven component, not just
// its vertices or its display tessellation.
fn convex_edge_box(shell: &Shell) -> Option<[I; 3]> {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    let mut extend = |p: [f64; 3], w: f64| -> Option<()> {
        if !w.is_finite() || w <= 0. {
            return None;
        }
        for i in 0..3 {
            let v = p[i] / w;
            let hull = I::round(v, v)?;
            low[i] = low[i].min(hull.lo);
            high[i] = high[i].max(hull.hi);
        }
        Some(())
    };
    for &vertex in &shell.vertices {
        extend(vertex, 1.)?;
    }
    for edge in &shell.edges {
        match &edge.curve {
            Curve::Line { start, end } => {
                extend(*start, 1.)?;
                extend(*end, 1.)?;
            }
            Curve::RationalSpline { homogeneous, .. } => {
                for &[x, y, z, w] in homogeneous {
                    extend([x, y, z], w)?;
                }
            }
            _ => return None,
        }
    }
    Some([I::new(low[0], high[0])?, I::new(low[1], high[1])?, I::new(low[2], high[2])?])
}

#[derive(Clone, Copy, Debug)]
struct I {
    lo: f64,
    hi: f64,
}
impl I {
    fn new(lo: f64, hi: f64) -> Option<Self> {
        (lo.is_finite() && hi.is_finite() && lo <= hi).then_some(Self { lo, hi })
    }
    fn p(x: f64) -> Option<Self> {
        Self::new(x, x)
    }
    fn round(lo: f64, hi: f64) -> Option<Self> {
        Self::new(lo.next_down(), hi.next_up())
    }
    fn add(self, b: Self) -> Option<Self> {
        Self::round(self.lo + b.lo, self.hi + b.hi)
    }
    fn sub(self, b: Self) -> Option<Self> {
        Self::round(self.lo - b.hi, self.hi - b.lo)
    }
    fn mul(self, b: Self) -> Option<Self> {
        let p = [self.lo * b.lo, self.lo * b.hi, self.hi * b.lo, self.hi * b.hi];
        if !p.iter().all(|v| v.is_finite()) {
            return None;
        }
        Self::round(p.into_iter().reduce(f64::min)?, p.into_iter().reduce(f64::max)?)
    }
    fn div(self, b: Self) -> Option<Self> {
        if b.lo <= 0. {
            return None;
        }
        self.mul(Self::round(1. / b.hi, 1. / b.lo)?)
    }
    fn absmax(self) -> f64 {
        self.lo.abs().max(self.hi.abs())
    }
}

// Use a representable chart point near the middle of the cap. Its exact
// position as a floating-point number is the reference point; it does not
// stand for the unrounded geometric midpoint. Outward-rounded coordinates,
// the ray count, and the sign of the angular derivative still certify it.
fn chart_mid(a: f64, b: f64) -> Option<f64> {
    if !a.is_finite() || !b.is_finite() || a.abs().max(b.abs()) > 1e6 {
        return None;
    }
    let (u, v) = (a * 0.5, b * 0.5);
    if u * 2. != a || v * 2. != b {
        return None;
    }
    Some(u + v)
}
fn product(a: &[I], b: &[I]) -> Option<[I; 5]> {
    const CHOOSE: [[u64; 5]; 5] = [[1, 0, 0, 0, 0], [1, 1, 0, 0, 0], [1, 2, 1, 0, 0], [1, 3, 3, 1, 0], [1, 4, 6, 4, 1]];
    let (m, n) = (a.len().checked_sub(1)?, b.len().checked_sub(1)?);
    if m > 2 || n > 2 {
        return None;
    }
    let mut v = [I::p(0.)?; 5];
    for (i, x) in a.iter().enumerate() {
        for (j, y) in b.iter().enumerate() {
            let k = i + j;
            let f = I::p((CHOOSE[m][i] * CHOOSE[n][j]) as f64)?.div(I::p(CHOOSE[m + n][k] as f64)?)?;
            v[k] = v[k].add(x.mul(*y)?.mul(f)?)?;
        }
    }
    Some(v)
}
fn midpoint(a: [I; 3], b: [I; 3]) -> Option<[I; 3]> {
    let z = I::p(0.5)?;
    Some([a[0].add(b[0])?.mul(z)?, a[1].add(b[1])?.mul(z)?, a[2].add(b[2])?.mul(z)?])
}

const KNOTS: [f64; 9] = [0., 0., 0., 0.25, 0.5, 0.75, 1., 1., 1.];
type Pt = [I; 3];
type Patch = [Pt; 3];
#[derive(Clone, Copy)]
struct Edge<'a> {
    forward: bool,
    k: &'a [f64],
    p: &'a [[f64; 4]],
}
const SPLIT_KNOTS: [f64; 8] = [0., 0., 0., 0.5, 0.5, 1., 1., 1.];
type PatchIter = std::iter::Take<std::array::IntoIter<Patch, 4>>;

fn around(e: Edge<'_>, center: [f64; 2]) -> Option<PatchIter> {
    let count = match (e.k, e.p.len()) {
        (k, 6) if k == KNOTS => 6,
        (k, 5) if k == SPLIT_KNOTS => 5,
        _ => return None,
    };
    let mut p = [[I::p(0.)?; 3]; 6];
    for (q, &[x, y, z, w]) in p.iter_mut().zip(e.p) {
        if ![x, y, z, w].into_iter().all(f64::is_finite) || !(1e-6..=2.).contains(&w) {
            return None;
        }
        let x = (-center[0]).mul_add(w, x);
        let y = (-center[1]).mul_add(w, y);
        *q = [I::round(x, x)?, I::round(y, y)?, I::p(w)?];
    }
    if !e.forward {
        p[..count].reverse();
    }
    if count == 5 {
        // The double interior knot already separates these two Bezier spans.
        let a = [p[0], p[1], p[2]];
        let b = [p[2], p[3], p[4]];
        return Some([a, b, a, b].into_iter().take(2));
    }
    let a = midpoint(p[1], p[2])?;
    let b = midpoint(p[2], p[3])?;
    let c = midpoint(p[3], p[4])?;
    Some([[p[0], p[1], a], [a, p[2], b], [b, p[3], c], [c, p[4], p[5]]].into_iter().take(4))
}
fn sign(x: I) -> i8 {
    if x.lo > 0. {
        1
    } else if x.hi < 0. {
        -1
    } else {
        0
    }
}
fn strict_y_direction(p: Patch) -> Option<i8> {
    let [a, b, c] = [p[0][1].div(p[0][2])?, p[1][1].div(p[1][2])?, p[2][1].div(p[2][2])?];
    if a.hi < b.lo && b.hi < c.lo {
        Some(1)
    } else if a.lo > b.hi && b.lo > c.hi {
        Some(-1)
    } else {
        None
    }
}
// This counts transversal crossings only. Endpoints straddling the ray or
// any unproved potential crossing at the depth budget refuse, never round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Crossing {
    winding: i8,
    events: u8,
}
impl Crossing {
    const NONE: Self = Self { winding: 0, events: 0 };
    fn plus(self, b: Self) -> Option<Self> {
        Some(Self { winding: self.winding.checked_add(b.winding)?, events: self.events.checked_add(b.events)? })
    }
    fn one(self) -> Option<i8> {
        (self.events == 1 && self.winding.abs() == 1).then_some(self.winding)
    }
}
fn crossings(p: Patch, d: u8, visits: &mut u16) -> Option<Crossing> {
    *visits = visits.checked_add(1)?;
    if *visits > 1024 {
        return None;
    }
    if p.iter().all(|q| q[0].lo > 0.) || p.iter().all(|q| q[1].lo > 0.) || p.iter().all(|q| q[1].hi < 0.) {
        return Some(Crossing::NONE);
    }
    if p.iter().all(|q| q[0].hi < 0.) {
        let a = sign(p[0][1]);
        let b = sign(p[2][1]);
        if a != 0
            && b != 0
            && let Some(direction) = strict_y_direction(p)
        {
            if a == b {
                return Some(Crossing::NONE);
            }
            if a == -direction && b == direction {
                return Some(Crossing { winding: direction, events: 1 });
            }
            return None;
        }
    }
    if d == 12 {
        return None;
    }
    let a = midpoint(p[0], p[1])?;
    let b = midpoint(p[1], p[2])?;
    let z = midpoint(a, b)?;
    crossings([p[0], a, z], d + 1, visits)?.plus(crossings([z, b, p[2]], d + 1, visits)?)
}
fn ray_sum(edges: &[Edge<'_>], center: [f64; 2], visits: &mut u16) -> Option<Crossing> {
    if edges.is_empty() || edges.len() > 4 {
        return None;
    }
    let mut total = Crossing::NONE;
    for e in edges {
        for p in around(*e, center)? {
            total = total.plus(crossings(p, 0, visits)?)?;
        }
    }
    Some(total)
}
fn topological_endpoints(sh: &Shell, uses: &[EdgeUse]) -> Option<[[f64; 2]; 2]> {
    if uses.len() != 2 {
        return None;
    }
    let [a, b] = sh.edges.get(uses[0].edge as usize)?.vertices;
    let pa = sh.vertices.get(a as usize)?;
    let pb = sh.vertices.get(b as usize)?;
    Some([[pa[0], pa[1]], [pb[0], pb[1]]])
}
fn cap_levels(sh: &Shell, a: &paired_caps::Candidate<'_>) -> Option<[f64; 2]> {
    let height = |w: &[EdgeUse]| {
        let first = w.first()?;
        let e = sh.edges.get(first.edge as usize)?;
        Some(sh.vertices.get(e.vertices[0] as usize)?[2])
    };
    Some([height(a.lower)?, height(a.upper)?])
}
fn live_edges<'a>(sh: &'a Shell, uses: &[EdgeUse]) -> Option<Vec<Edge<'a>>> {
    uses.iter()
        .map(|e| {
            let Curve::RationalSpline { knots, homogeneous } = &sh.edges.get(e.edge as usize)?.curve else {
                return None;
            };
            Some(Edge { forward: e.forward, k: knots, p: homogeneous })
        })
        .collect()
}

mod paired_caps {
    use super::*;

    #[derive(Debug)]
    pub(super) struct Candidate<'a> {
        pub lower: &'a [EdgeUse],
        pub upper: &'a [EdgeUse],
    }

    fn finite(p: [f64; 3]) -> bool {
        p.into_iter().all(f64::is_finite)
    }
    fn plane_z(f: &Face, top: bool) -> Option<f64> {
        let Surface::PlaneThrough { origin: o, u_point: u, v_point: v } = &f.surface else {
            return None;
        };
        if !finite(*o) || !finite(*u) || !finite(*v) || o[2] != u[2] || o[2] != v[2] {
            return None;
        }
        let a = [u[0] - o[0], u[1] - o[1]];
        let b = [v[0] - o[0], v[1] - o[1]];
        let det = a[0] * b[1] - a[1] * b[0];
        if !det.is_finite() || det.abs() <= 1e-10 * (a[0] * b[1]).abs().max((a[1] * b[0]).abs()).max(1e-6) {
            return None;
        }
        ((f.forward == (det > 0.)) == top).then_some(o[2])
    }
    fn directed(e: &PortableEdge, d: EdgeUse) -> [u32; 2] {
        let [a, b] = e.vertices;
        if d.forward { [a, b] } else { [b, a] }
    }
    fn rail(e: &PortableEdge, vertices: &[[f64; 3]], low: f64, high: f64) -> Option<[u32; 2]> {
        let [ai, bi] = e.vertices;
        let (a, b) = (*vertices.get(ai as usize)?, *vertices.get(bi as usize)?);
        let Curve::Line { start, end } = &e.curve else {
            return None;
        };
        if start != &a || end != &b || a[..2] != b[..2] {
            return None;
        }
        if a[2] == low && b[2] == high {
            Some([ai, bi])
        } else if a[2] == high && b[2] == low {
            Some([bi, ai])
        } else {
            None
        }
    }
    fn check_endpoints(e: &PortableEdge, vertices: &[[f64; 3]], p: &[[f64; 4]], z: f64) -> Option<f64> {
        let mut error = 0.0_f64;
        for (i, c) in e.vertices.into_iter().zip([p.first()?, p.last()?]) {
            let v = *vertices.get(i as usize)?;
            if v[2] != z {
                return None;
            }
            for j in 0..3 {
                let numerator = (-v[j]).mul_add(c[3], c[j]).abs().next_up();
                error = error.max((numerator / c[3]).next_up());
            }
        }
        error.is_finite().then_some(error)
    }

    pub(super) fn admit(b: &Brep) -> Option<Candidate<'_>> {
        let [s] = b.shells.as_slice() else {
            return None;
        };
        let n = s.faces.len().checked_sub(2)?;
        if !(2..=16).contains(&n) || s.vertices.len() != 2 * n || s.edges.len() != 3 * n || s.vertices.iter().copied().any(|v| !finite(v)) {
            return None;
        }
        let mut lower = None;
        let mut upper = None;
        let mut used = vec![[0u8; 2]; s.edges.len()];
        for f in &s.faces {
            let [w] = f.loops.as_slice() else { return None };
            if w.is_empty() {
                return None;
            }
            let mut seen = 0u64;
            let mut chain = Vec::new();
            for &u in w {
                let i = u.edge as usize;
                let edge = s.edges.get(i)?;
                if edge.vertices[0] == edge.vertices[1] || edge.vertices.into_iter().any(|k| k as usize >= s.vertices.len()) {
                    return None;
                }
                let mask = 1u64 << i;
                if seen & mask != 0 {
                    return None;
                }
                seen |= mask;
                used[i][usize::from(u.forward)] += 1;
                chain.push(directed(edge, u));
            }
            if !chain.iter().zip(chain.iter().cycle().skip(1)).all(|(a, b)| a[1] == b[0]) {
                return None;
            }
            match &f.surface {
                Surface::PlaneThrough { .. } => {
                    if w.len() != n {
                        return None;
                    }
                    match (plane_z(f, false), plane_z(f, true)) {
                        (Some(z), None) if lower.is_none() => lower = Some((w.as_slice(), z)),
                        (None, Some(z)) if upper.is_none() => upper = Some((w.as_slice(), z)),
                        _ => return None,
                    }
                }
                Surface::RationalSpline { .. } if w.len() == 4 => {}
                _ => return None,
            }
        }
        if used.iter().any(|i| *i != [1, 1]) {
            return None;
        }
        let ((lower, lo), (upper, hi)) = (lower?, upper?);
        let height = hi - lo;
        if !height.is_finite() || height <= 1e-6 || height > 1e6 {
            return None;
        }
        let mut worst = 0.0_f64;
        for f in &s.faces {
            let Surface::RationalSpline { u_knots, v_knots, homogeneous: h } = &f.surface else {
                continue;
            };
            if v_knots != &[0., 0., 1., 1.]
                || !(3..=64).contains(&h.len())
                || u_knots.len() != h.len() + 3
                || u_knots.iter().any(|k| !k.is_finite())
                || u_knots.windows(2).any(|k| k[0] > k[1])
            {
                return None;
            }
            let mut caps = [None, None];
            let mut rails = Vec::new();
            for e in &f.loops[0] {
                let in_lower = lower.iter().any(|w| w.edge == e.edge);
                let in_upper = upper.iter().any(|w| w.edge == e.edge);
                if in_lower && in_upper {
                    return None;
                }
                if in_lower || in_upper {
                    if caps[usize::from(in_upper)].replace(e.edge).is_some() {
                        return None;
                    }
                } else {
                    rails.push(rail(&s.edges[e.edge as usize], &s.vertices, lo, hi)?);
                }
            }
            if rails.len() != 2 {
                return None;
            }
            let a = &s.edges[caps[0]? as usize];
            let b = &s.edges[caps[1]? as usize];
            let (Curve::RationalSpline { knots: ka, homogeneous: ca }, Curve::RationalSpline { knots: kb, homogeneous: cb }) = (&a.curve, &b.curve)
            else {
                return None;
            };
            if ka != u_knots || kb != u_knots || ca.len() != h.len() || cb.len() != h.len() {
                return None;
            }
            if !a.vertices.into_iter().zip(b.vertices).all(|(a, b)| rails.contains(&[a, b])) {
                return None;
            }
            for (r, (a, b)) in h.iter().zip(ca.iter().zip(cb)) {
                let [p, q] = r.as_slice() else { return None };
                if p != a || q != b || p[..2] != q[..2] || p[3] != q[3] || p[3] <= 0. || !p.iter().chain(q).all(|x| x.is_finite()) {
                    return None;
                }
                let numerator = (-lo).mul_add(p[3], p[2]).abs().max((-hi).mul_add(q[3], q[2]).abs()).next_up();
                let axial = (numerator / p[3]).next_up();
                if !axial.is_finite() || axial > 1e-9 {
                    return None;
                }
            }
            worst = worst.max(check_endpoints(a, &s.vertices, ca, lo)?).max(check_endpoints(b, &s.vertices, cb, hi)?);
        }
        if worst > 1e-8 {
            return None;
        }
        Some(Candidate { lower, upper })
    }

    /// Exact representation match, not merely equal intervals/areas.
    /// The caps must already have the same carried XY/w splines after reversing
    /// the bottom cycle, up to a cyclic rotation. Distinct parameterizations
    /// are refused rather than fitted together here.
    pub(super) fn same_projected_cycle(b: &Brep, c: &Candidate<'_>) -> Option<()> {
        let [s] = b.shells.as_slice() else {
            return None;
        };
        let n = c.upper.len();
        if n != c.lower.len() || n == 0 {
            return None;
        }
        let equal = |a: &EdgeUse, b: &EdgeUse| {
            let e = &s.edges[a.edge as usize];
            let f = &s.edges[b.edge as usize];
            if a.forward == b.forward {
                return false;
            } // one already ordered from the rear below
            let (Curve::RationalSpline { knots: ka, homogeneous: ca }, Curve::RationalSpline { knots: kb, homogeneous: cb }) = (&e.curve, &f.curve)
            else {
                return false;
            };
            ka == kb
                && ca.len() == cb.len()
                && ca.iter().zip(cb).all(|(a, b)| a[..2] == b[..2] && a[3] == b[3])
                && e.vertices.into_iter().zip(f.vertices).all(|(i, j)| s.vertices[i as usize][..2] == s.vertices[j as usize][..2])
        };
        (0..n).any(|shift| c.upper.iter().zip(c.lower.iter().rev().cycle().skip(shift)).all(|(a, b)| equal(a, b))).then_some(())
    }
}
#[derive(Debug, PartialEq, Eq)]
enum Refuse {
    Structure,
    OffCap,
    SideEndpoint,
    Orientation,
}

fn parts(x: f64) -> Option<(bool, u128, i32)> {
    if !x.is_finite() {
        return None;
    }
    let b = x.to_bits();
    let e = ((b >> 52) & 2047) as i32;
    let m = (b & ((1 << 52) - 1)) | if e == 0 { 0 } else { 1 << 52 };
    if m == 0 {
        return Some((false, 0, 0));
    }
    let tz = m.trailing_zeros();
    let base = if e == 0 { -1074 } else { e - 1075 };
    Some((b >> 63 != 0, u128::from(m >> tz), base + tz as i32))
}

fn exact_product_eq(a: f64, b: f64, c: f64) -> Option<bool> {
    let ((sa, ma, ea), (sb, mb, eb), pc) = (parts(a)?, parts(b)?, parts(c)?);
    Some(if ma == 0 || mb == 0 {
        pc.1 == 0
    } else {
        // Binary64 significands are at most 53 bits. Reduced products fit u128
        // even when the mathematically exact product is beyond binary64.
        (sa ^ sb, ma * mb, ea + eb) == pc
    })
}

fn raw_boundary(b: &Brep) -> Result<(), Refuse> {
    use Refuse::*;
    let a = paired_caps::admit(b).ok_or(Structure)?;
    let sh = &b.shells[0];
    let [lo, hi] = cap_levels(sh, &a).ok_or(Structure)?;

    // Both filled plane caps must actually contain every boundary point.
    for (ring, z) in [(a.lower, lo), (a.upper, hi)] {
        for edge in ring {
            let Curve::RationalSpline { homogeneous, .. } = &sh.edges[edge.edge as usize].curve else {
                return Err(Structure);
            };
            for c in homogeneous {
                if exact_product_eq(z, c[3], c[2]) != Some(true) {
                    return Err(OffCap);
                }
            }
        }
    }

    for f in &sh.faces {
        let Surface::RationalSpline { homogeneous: h, .. } = &f.surface else {
            continue;
        };
        let w = &f.loops[0];
        let lower = w.iter().find(|u| a.lower.iter().any(|v| v.edge == u.edge)).ok_or(Structure)?;
        let upper = w.iter().find(|u| a.upper.iter().any(|v| v.edge == u.edge)).ok_or(Structure)?;
        let e0 = &sh.edges[lower.edge as usize];
        let e1 = &sh.edges[upper.edge as usize];
        // The representation gate above already proves lower/upper knots match
        // the side's U clock and their control rows equal S(u,0) / S(u,1).
        // Exact corners plus common positive weights prove the V rails agree
        // with the linear edge clocks, not just with their endpoints.
        for (u, row) in [(0, h.first().ok_or(Structure)?), (1, h.last().ok_or(Structure)?)] {
            for (v, edge) in [e0, e1].iter().enumerate() {
                let p = sh.vertices[edge.vertices[u] as usize];
                let c = row[v];
                if !(0..3).all(|i| exact_product_eq(p[i], c[3], c[i]) == Some(true)) {
                    return Err(SideEndpoint);
                }
            }
        }
        let corners = [e0.vertices[0], e0.vertices[1], e1.vertices[1], e1.vertices[0]];
        let mut twice_area = 0i32;
        let mut used = 0u8;
        let uv = [[0, 0], [1, 0], [1, 1], [0, 1]];
        for edge_use in w {
            let e = &sh.edges[edge_use.edge as usize];
            let mut vs = e.vertices;
            if !edge_use.forward {
                vs.reverse();
            }
            let i = corners.iter().position(|&c| c == vs[0]).ok_or(Structure)?;
            let j = corners.iter().position(|&c| c == vs[1]).ok_or(Structure)?;
            let boundary = if (i + 1) % 4 == j {
                i
            } else if (j + 1) % 4 == i {
                j
            } else {
                return Err(Structure);
            };
            if used & (1 << boundary) != 0 {
                return Err(Structure);
            }
            used |= 1 << boundary;
            twice_area += uv[i][0] * uv[j][1] - uv[i][1] * uv[j][0];
        }
        if used != 15 || twice_area != if f.forward { 2 } else { -2 } {
            return Err(Orientation);
        }
    }
    Ok(())
}

fn certified_turn(p: Patch, ccw: bool) -> Option<()> {
    let x = p.map(|q| q[0]);
    let y = p.map(|q| q[1]);
    let dx = [x[1].sub(x[0])?, x[2].sub(x[1])?];
    let dy = [y[1].sub(y[0])?, y[2].sub(y[1])?];
    // The exact projected angular derivative has the sign of X*Y'-Y*X'.
    // The positive factor 2 and positive denominator need not be formed.
    let a = product(&x, &dy)?;
    let b = product(&y, &dx)?;
    for i in 0..4 {
        let c = a[i].sub(b[i])?;
        if ccw && c.lo <= 0. || !ccw && c.hi >= 0. {
            return None;
        }
    }
    Some(())
}
fn combination_row(n: usize) -> Option<Vec<u128>> {
    // n <= 96 from the enclosing polynomial bound; the recurrence
    // is integer-exact, and still guards the intermediate product.
    let mut row = Vec::with_capacity(n + 1);
    let mut c = 1_u128;
    for k in 0..=n {
        row.push(c);
        if k != n {
            c = c.checked_mul((n - k) as u128)? / (k + 1) as u128;
        }
    }
    Some(row)
}
fn prod_rows(a: &[I], b: &[I]) -> Option<Vec<I>> {
    let n = a.len().checked_sub(1)?;
    let m = b.len().checked_sub(1)?;
    if n + m > 96 {
        return None;
    }
    let ra = combination_row(n)?;
    let rb = combination_row(m)?;
    let denom = combination_row(n + m)?
        .into_iter()
        .map(|v| {
            let v = v as f64;
            I::round(v, v)
        })
        .collect::<Option<Vec<_>>>()?;
    let mut z = vec![I::p(0.)?; n + m + 1];
    for (i, &x) in a.iter().enumerate() {
        for (j, &y) in b.iter().enumerate() {
            let num = ra[i].checked_mul(rb[j])? as f64;
            let coeff = I::round(num, num)?.div(denom[i + j])?;
            z[i + j] = z[i + j].add(x.mul(y)?.mul(coeff)?)?;
        }
    }
    Some(z)
}
fn integrate_bernstein(p: &[I]) -> Option<I> {
    p.iter().try_fold(I::p(0.)?, |s, x| s.add(*x))?.div(I::p(p.len() as f64)?)
}
fn span_flux(p: Patch) -> Option<I> {
    let x = p.map(|q| q[0]);
    let y = p.map(|q| q[1]);
    let w = p.map(|q| q[2]);
    // Numerator uses half of the derivatives; this absorbs Green's 1/2.
    let d = |z: [I; 3]| Some([z[1].sub(z[0])?, z[2].sub(z[1])?]);
    let a = prod_rows(&x, &d(y)?)?;
    let b = prod_rows(&y, &d(x)?)?;
    let num = a.into_iter().zip(b).map(|(x, y)| x.sub(y)).collect::<Option<Vec<_>>>()?;
    let den = prod_rows(&w, &w)?;
    let denmin = den.iter().map(|x| x.lo).fold(f64::INFINITY, f64::min);
    let denmax = den.iter().map(|x| x.hi).fold(f64::NEG_INFINITY, f64::max);
    let scale = I::p((denmin + denmax) * 0.5)?;
    if scale.lo <= 0. {
        return None;
    }
    let one = I::p(1.)?;
    let q = den.into_iter().map(|d| one.sub(d.div(scale)?)).collect::<Option<Vec<_>>>()?;
    let rho = I::p(q.iter().map(|x| x.absmax()).fold(0., f64::max))?;
    if rho.hi >= 0.5 {
        return None;
    }
    let maxnum = I::p(num.iter().map(|x| x.absmax()).fold(0., f64::max))?;
    {
        // Avoid materializing high-degree polynomials on a span whose
        // proven convergence rate cannot meet the allowed term budget.
        let mut tail_pow = rho;
        let mut required = None;
        for terms_minus_one in 0..=22 {
            let tail = maxnum.mul(tail_pow)?.div(scale)?.div(one.sub(rho)?)?.hi;
            if tail <= 1e-11 {
                required = Some((terms_minus_one, tail));
                break;
            }
            tail_pow = tail_pow.mul(rho)?;
        }
        let (n, tail) = required?;
        let mut term = num;
        let mut sum = I::p(0.)?;
        for k in 0..=n {
            sum = sum.add(integrate_bernstein(&term)?)?;
            if k != n {
                term = prod_rows(&term, &q)?;
            }
        }
        sum.div(scale)?.add(I::new(-tail, tail)?)
    }
}
fn span_flux_or_split(p: Patch, depth: u8, visits: &mut u16) -> Option<I> {
    *visits = visits.checked_add(1)?;
    if *visits > 256 {
        return None;
    }
    if let Some(value) = span_flux(p) {
        return Some(value);
    }
    if depth >= 4 {
        return None;
    }
    let [a, b, c] = p;
    let d = midpoint(a, b)?;
    let e = midpoint(b, c)?;
    let f = midpoint(d, e)?;
    span_flux_or_split([a, d, f], depth + 1, visits)?.add(span_flux_or_split([f, e, c], depth + 1, visits)?)
}

fn volume(b: &Brep) -> Option<I> {
    raw_boundary(b).ok()?;
    let [sh] = b.shells.as_slice() else {
        return None;
    };
    let a = paired_caps::admit(b)?;
    paired_caps::same_projected_cycle(b, &a)?;
    let [l, r] = topological_endpoints(sh, a.lower)?;
    let center = [chart_mid(l[0], r[0])?, chart_mid(l[1], r[1])?];
    let edges = live_edges(sh, a.upper)?;
    let mut visits = 0;
    if ray_sum(&edges, center, &mut visits)?.one() != Some(-1) {
        return None;
    }
    let mut sum = I::p(0.)?;
    let mut series_visits = 0;
    for e in edges {
        for p in around(e, center)? {
            certified_turn(p, true)?;
            sum = sum.add(span_flux_or_split(p, 0, &mut series_visits)?)?;
        }
    }
    let [lo, hi] = cap_levels(sh, &a)?;
    sum.mul(I::p(hi)?.sub(I::p(lo)?)?)
}

#[cfg(test)]
mod refined_asymmetric_cases {
    use super::*;
    use solidcraft_geom::Vec3;

    fn cylinder([x, y, z]: [f64; 3], r: f64, h: f64) -> Brep {
        let body = crate::cylinder(Vec3::new(x, y, z), Vec3::Z, r, h).unwrap();
        let (raw, tolerance) = body.inspection_topology().unwrap();
        assert!(tolerance.is_none());
        raw.validate().unwrap();
        assert!(volume(&raw).is_some(), "single cap ({x}, {y}, {z})");
        raw
    }

    #[test]
    fn proves_near_separation_but_refuses_tangent_and_overlap() {
        let d = 2f64.powi(-12);
        let mut cases = vec![[8. + d, 0., 1.], [8., 0., 0.], [8. - d, 0., 0.], [5.7, 5.7, 1.]];
        for degrees in [22.5_f64, 11.25] {
            let angle = degrees.to_radians();
            for (radius, good) in [(8.1, 1.), (8., 0.), (8. - d, 0.)] {
                cases.push([radius * angle.cos(), radius * angle.sin(), good]);
            }
        }
        for [x, y] in [[0., 0.], [512., -512.], [65536., -65536.]] {
            let a = cylinder([x, y, 0.], 5., 10.);
            for &[dx, dy, good] in &cases {
                let b = cylinder([x + dx, y + dy, 0.], 3., 4.);
                for (a, b) in [(&a, &b), (&b, &a)] {
                    let (ab, bb) = (convex_edge_box(&a.shells[0]).unwrap(), convex_edge_box(&b.shells[0]).unwrap());
                    assert!(!ab.iter().zip(bb).any(|(u, v)| u.hi < v.lo || v.hi < u.lo));
                    let mut budget = 1024;
                    let direct = refined_separated_xy(a, b, &mut budget);
                    if good == 1. {
                        // A direct, nonzero-budget proof must actually return
                        // the positive result, not merely let the compound
                        // fallback succeed.
                        assert_eq!(direct, Some(true), "direct proof refused ({x},{y}) + ({dx},{dy})");
                    } else {
                        // Some(false) is no separation; None is an inconclusive
                        // early failure. Neither may be promoted to the
                        // positive proof.
                        assert_ne!(direct, Some(true), "direct proof fabricated ({x},{y}) + ({dx},{dy})");
                    }
                    let box_pair = Brep { version: a.version, shells: vec![a.shells[0].clone(), b.shells[0].clone()] };
                    let r = certified_compound_interval(box_pair);
                    if good == 1. {
                        let r = r.unwrap_or_else(|| panic!("refused gap/diagonal ({x},{y}) + ({dx},{dy})"));
                        assert!(((r.lo + r.hi) * 0.5 - 286. * std::f64::consts::PI).abs() < 3e-8);
                    } else {
                        assert!(r.is_none(), "added tangent/overlap at ({x},{y}) + ({dx},{dy})");
                    }
                }
            }
        }
    }

    #[test]
    fn exact_shared_cap_vertex_refuses_separation_in_both_orders() {
        let origin = 65_568.;
        let height = 4.;
        let radius = 4.;
        let a = cylinder([origin, origin, 0.], radius, height);
        let contact = *a.shells[0].vertices.iter().find(|p| p[2] == height).unwrap();
        let [x, y, z] = contact;

        // Place B's base in A's top plane, reflecting its XY centre about A's
        // carried seam vertex. The XY coordinates stay on the same binary64
        // grid, so the opposite seam vertex rounds back to the same point.
        let b = cylinder([x + (x - origin), y + (y - origin), z], radius, height);
        assert!(b.shells[0].vertices.contains(&contact), "expected an exact common vertex");

        for (a, b) in [(&a, &b), (&b, &a)] {
            let mut budget = 1024;
            assert_ne!(refined_separated_xy(a, b, &mut budget), Some(true), "certified separation despite an exact common vertex");
        }
    }

    #[test]
    fn zero_initial_budget_refuses_near_disjoint_pairs() {
        let d = 2f64.powi(-12);
        let mut gaps = vec![[8. + d, 0.], [5.7, 5.7]];
        for degrees in [22.5_f64, 11.25] {
            let angle = degrees.to_radians();
            gaps.push([8.1 * angle.cos(), 8.1 * angle.sin()]);
        }
        for [x, y] in [[0., 0.], [512., -512.], [65536., -65536.]] {
            let a = cylinder([x, y, 0.], 5., 10.);
            for &[dx, dy] in &gaps {
                let b = cylinder([x + dx, y + dy, 0.], 3., 4.);
                for (a, b) in [(&a, &b), (&b, &a)] {
                    // The budget starts at zero, so no refinement split can run.
                    // Even though these pairs are genuinely separated, the
                    // unrefined candidate must not be promoted to Some(true).
                    // This covers only the initial zero-budget refusal; it does
                    // not exercise budget consumption or exhaustion after a
                    // split. Keep this negative separate from tangent/overlap.
                    let mut budget = 0;
                    let direct = refined_separated_xy(a, b, &mut budget);
                    assert_ne!(direct, Some(true), "initial zero budget fabricated separation ({x},{y}) + ({dx},{dy})");
                    assert_eq!(budget, 0, "initial zero budget was consumed ({x},{y}) + ({dx},{dy})");
                }
            }
        }
    }
}
