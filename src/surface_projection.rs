//! Independent surface projection. Analytic primitives use closed forms.
//! General NURBS first run a bounded branch and bound over the Bezier patches
//! of every native knot cell (convex-hull distance bounds), then refine the
//! surviving basins locally. Within the node budget no patch that could hold
//! a nearer point is discarded; the result is still a numerical minimum.
use super::{
    Geometry, NurbsSurface, Point3, R, Sample, Surface, check_cancel, dot, fail, finite, sub,
};

const MAX_STARTS: usize = 32;
const MAX_ITERATIONS: usize = 64;

fn length(v: Point3) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

// Compare squared distances without first subtracting two potentially large,
// nearly equal squared residuals. This is not an exact geometric predicate.
fn better(candidate: Point3, incumbent: Point3, target: Point3) -> bool {
    let a = sub(candidate, target);
    let b = sub(incumbent, target);
    let sum = std::array::from_fn(|i| a[i] + b[i]);
    dot(sub(candidate, incumbent), sum) < 0.
}

#[derive(Clone, Copy)]
struct Cell {
    u: [f64; 2],
    v: [f64; 2],
}

impl Cell {
    fn native(self, uv: [f64; 2]) -> [f64; 2] {
        let native = |bounds: [f64; 2], t: f64| {
            if t == 0. {
                bounds[0]
            } else if t == 1. {
                bounds[1]
            } else {
                (bounds[1] - bounds[0])
                    .mul_add(t, bounds[0])
                    .clamp(bounds[0], bounds[1])
            }
        };
        [native(self.u, uv[0]), native(self.v, uv[1])]
    }

    fn sample(self, surface: &NurbsSurface, uv: [f64; 2]) -> R<Sample> {
        let [u, v] = self.native(uv);
        let mut s = surface.evaluate_native(u, v)?;
        s.du = s.du.map(|x| x * (self.u[1] - self.u[0]));
        s.dv = s.dv.map(|x| x * (self.v[1] - self.v[0]));
        Ok(s)
    }

    /// Second derivatives in the same cell-normalized chart as `sample`.
    fn second(self, surface: &NurbsSurface, uv: [f64; 2]) -> R<[Point3; 3]> {
        let [u, v] = self.native(uv);
        let jet = surface.evaluate_native2(u, v)?;
        let (a, b) = (self.u[1] - self.u[0], self.v[1] - self.v[0]);
        Ok([
            jet.duu.map(|x| x * a * a),
            jet.duv.map(|x| x * a * b),
            jet.dvv.map(|x| x * b * b),
        ])
    }
}

/// Bounded Newton step for f = |S - q|^2 / 2 with the exact Hessian
/// J'J + r.S''. Gauss-Newton drops r.S'', which overshoots by a factor of
/// about 1 + |r| * curvature: far queries and curved patches then exhaust
/// the iteration budget long before convergence. Axes at a bound whose
/// descent points outward are fixed (projected Newton on the free axes).
/// None when the reduced Hessian is not positive definite.
fn newton_step(surface: &NurbsSurface, start: &Seed, residual: Point3) -> R<Option<[f64; 2]>> {
    let [duu, duv, dvv] = start.cell.second(surface, start.uv)?;
    let (du, dv) = (start.sample.du, start.sample.dv);
    let g = [dot(du, residual), dot(dv, residual)];
    let h = [
        dot(du, du) + dot(duu, residual),
        dot(du, dv) + dot(duv, residual),
        dot(dv, dv) + dot(dvv, residual),
    ];
    let blocked = |t: f64, g: f64| (t == 0. && g > 0.) || (t == 1. && g < 0.);
    let mut free = [!blocked(start.uv[0], g[0]), !blocked(start.uv[1], g[1])];
    let outward = |t: f64, d: f64| (t == 0. && d < 0.) || (t == 1. && d > 0.);
    for _ in 0..2 {
        let delta = match free {
            [true, true] => {
                let det = h[0].mul_add(h[2], -h[1] * h[1]);
                if !(h[0] > 0. && det > 0.) {
                    return Ok(None);
                }
                [
                    h[1].mul_add(g[1], -h[2] * g[0]) / det,
                    h[1].mul_add(g[0], -h[0] * g[1]) / det,
                ]
            }
            [true, false] if h[0] > 0. => [-g[0] / h[0], 0.],
            [false, true] if h[2] > 0. => [0., -g[1] / h[2]],
            _ => return Ok(None),
        };
        if !delta.iter().all(|x| x.is_finite()) {
            return Ok(None);
        }
        // A full step that leaves through a bound keeps the other axis.
        let out = [
            outward(start.uv[0], delta[0]),
            outward(start.uv[1], delta[1]),
        ];
        if out == [false, false] {
            return Ok(Some(delta));
        }
        free = [free[0] && !out[0], free[1] && !out[1]];
    }
    Ok(None)
}

#[derive(Clone, Copy)]
struct Seed {
    cell: Cell,
    uv: [f64; 2],
    sample: Sample,
    distance: f64,
}

// The full and one-axis steps share exactly the same bounded line search.
// Clamping at a cell boundary can map several trial lengths to one UV.
fn line_search(
    surface: &NurbsSurface,
    start: Seed,
    seed: &mut Seed,
    target: Point3,
    delta: [f64; 2],
) -> R<()> {
    if !delta.iter().all(|x| x.is_finite()) {
        return Ok(());
    }
    let scale = 1_f64.max(delta[0].abs()).max(delta[1].abs());
    let mut previous = start.uv;
    for i in 0..6 {
        let factor = 0.5_f64.powi(i);
        let uv = [
            (start.uv[0] + delta[0] / scale * factor).clamp(0., 1.),
            (start.uv[1] + delta[1] / scale * factor).clamp(0., 1.),
        ];
        if uv == start.uv || uv == previous {
            continue;
        }
        previous = uv;
        let sample = start.cell.sample(surface, uv)?;
        if sample.point == target || better(sample.point, seed.sample.point, target) {
            seed.uv = uv;
            seed.sample = sample;
            break;
        }
    }
    Ok(())
}

fn improve(
    surface: &NurbsSurface,
    mut seed: Seed,
    target: Point3,
    stop: &dyn Fn() -> bool,
) -> R<Seed> {
    let mut radius = 0.25_f64;
    for _ in 0..MAX_ITERATIONS {
        check_cancel(stop)?;
        if seed.sample.point == target {
            break;
        }
        let start = seed;
        let residual = sub(start.sample.point, target);
        if let Some(delta) = newton_step(surface, &start, residual)? {
            line_search(surface, start, &mut seed, target, delta)?;
            if seed.uv != start.uv {
                continue;
            }
            // A positive definite Newton step too short to reduce the
            // rounded distance: the remaining decrease is below rounding,
            // so pattern probes cannot resolve it either. Keep the Newton
            // point unless it is strictly farther, then stop.
            if delta.iter().all(|x| x.abs() <= 1e-7) {
                let uv = [
                    (start.uv[0] + delta[0]).clamp(0., 1.),
                    (start.uv[1] + delta[1]).clamp(0., 1.),
                ];
                let sample = start.cell.sample(surface, uv)?;
                if !better(start.sample.point, sample.point, target) {
                    seed.uv = uv;
                    seed.sample = sample;
                }
                break;
            }
        }
        let lu = length(start.sample.du);
        let lv = length(start.sample.dv);
        // A rank-deficient chart can still have a usable tangent along one
        // axis. Solve that one-dimensional least-squares problem before
        // falling back to the parameter-space pattern search.
        let normalized = |tangent: Point3, len: f64| {
            (len > 0. && len.is_finite()).then(|| tangent.map(|x| x / len))
        };
        let a = normalized(start.sample.du, lu);
        let b = normalized(start.sample.dv, lv);
        let x = a.map_or(0., |a| -dot(a, residual));
        let y = b.map_or(0., |b| -dot(b, residual));
        let axis_delta = [x / lu, y / lv];
        let mut try_axes = true;
        let mut attempted = None;
        if let (Some(a), Some(b)) = (a, b) {
            let correlation = dot(a, b);
            let det = (-correlation).mul_add(correlation, 1.);
            if det > 1e-12 {
                let delta = [
                    (-correlation).mul_add(y, x) / det / lu,
                    (-correlation).mul_add(x, y) / det / lv,
                ];
                // Remove an outward component before scaling the step.
                let outward = |t, d| (t == 0. && d < 0.) || (t == 1. && d > 0.);
                let blocked_u = outward(start.uv[0], delta[0]);
                let blocked_v = outward(start.uv[1], delta[1]);
                let delta = match (blocked_u, blocked_v) {
                    (true, true) => [0., 0.],
                    (true, false) => [0., axis_delta[1]],
                    (false, true) => [axis_delta[0], 0.],
                    (false, false) => delta,
                };
                try_axes = blocked_u || blocked_v || !delta.iter().all(|x| x.is_finite());
                attempted = Some(delta);
                line_search(surface, start, &mut seed, target, delta)?;
            }
        }
        // At a constrained corner, a blocked two-axis step does not imply
        // that both one-axis steps are blocked. Test each remaining direction
        // from the same start and retain the better feasible candidate.
        if try_axes && seed.uv == start.uv {
            for delta in [[axis_delta[0], 0.], [0., axis_delta[1]]] {
                if seed.sample.point == target {
                    break;
                }
                if Some(delta) != attempted {
                    line_search(surface, start, &mut seed, target, delta)?;
                }
            }
        }
        // Keep axial and diagonal probes for rank-zero charts, saddles and
        // curved regions where the linearized step cannot reduce distance.
        if seed.uv == start.uv {
            let mut previous_u = None;
            'pattern: for du in [-radius, 0., radius] {
                let u = (start.uv[0] + du).clamp(0., 1.);
                if previous_u == Some(u) {
                    continue;
                }
                previous_u = Some(u);
                let mut previous_v = None;
                for dv in [-radius, 0., radius] {
                    let v = (start.uv[1] + dv).clamp(0., 1.);
                    if previous_v == Some(v) {
                        continue;
                    }
                    previous_v = Some(v);
                    let uv = [u, v];
                    if uv == start.uv {
                        continue;
                    }
                    let sample = start.cell.sample(surface, uv)?;
                    if sample.point == target || better(sample.point, seed.sample.point, target) {
                        seed.uv = uv;
                        seed.sample = sample;
                        if sample.point == target {
                            break 'pattern;
                        }
                    }
                }
            }
            if seed.uv == start.uv {
                radius *= 0.5;
                if radius < 1e-10 {
                    break;
                }
            }
        }
    }
    Ok(seed)
}

type H = [f64; 4];

/// Node budget of the subdivision search per query (all knot cells).
const MAX_NODES: usize = 2048;
/// Halvings along each axis before a patch is always a refinement start.
const MAX_DEPTH: u8 = 16;
/// A patch whose center sample is within this fraction of its own lower
/// bound cannot hide a point nearer than the sample by more than that
/// fraction; it is resolved and becomes a refinement start.
const GAP: f64 = 1e-6;

/// Bezier extraction by Boehm insertion, raising every interior knot to
/// multiplicity p. Each control is a row of `width` homogeneous points
/// (flat storage), mixed elementwise, so one routine extracts both surface
/// directions. Returns native span bounds and the p+1 rows of each span.
fn bezier_spans(knots: &[f64], p: usize, width: usize, rows: Vec<H>) -> Vec<([f64; 2], Vec<H>)> {
    let mut k = knots.to_vec();
    let mut c = rows;
    let n = c.len() / width;
    let (a, b) = (k[p], k[n]);
    let mut breaks = vec![a];
    for &u in &knots[p + 1..n] {
        if u > a && u < b && breaks.last() != Some(&u) {
            breaks.push(u);
        }
    }
    breaks.push(b);
    for &u in &breaks[1..breaks.len() - 1] {
        let s = k.iter().filter(|&&x| x == u).count();
        for s in s..p {
            let n = c.len() / width;
            // Last knot equal to u; u is interior, so p <= idx < n.
            let idx = k.iter().rposition(|&x| x == u).unwrap_or(p);
            let mut next = Vec::with_capacity((n + 1) * width);
            for i in 0..=n {
                if i + p <= idx {
                    next.extend_from_slice(&c[i * width..(i + 1) * width]);
                } else if i + s > idx {
                    next.extend_from_slice(&c[(i - 1) * width..i * width]);
                } else {
                    let t = (u - k[i]) / (k[i + p] - k[i]);
                    for x in 0..width {
                        let (l, r) = (c[(i - 1) * width + x], c[i * width + x]);
                        next.push(std::array::from_fn(|q| (r[q] - l[q]).mul_add(t, l[q])));
                    }
                }
            }
            c = next;
            k.insert(idx + 1, u);
        }
    }
    breaks
        .windows(2)
        .enumerate()
        .map(|(j, w)| {
            (
                [w[0], w[1]],
                c[j * p * width..(j * p + p + 1) * width].to_vec(),
            )
        })
        .collect()
}

/// Bezier patches of every nonzero native knot cell, as homogeneous
/// controls of (point - origin), index i*(pv+1)+j.
fn bezier_cells(surface: &NurbsSurface, origin: Point3) -> Vec<(Cell, Vec<H>)> {
    let (m, n) = (surface.pu + 1, surface.pv + 1);
    let rows = surface
        .points
        .iter()
        .zip(&surface.weights)
        .map(|(&p, &w)| {
            let p = sub(p, origin);
            [p[0] * w, p[1] * w, p[2] * w, w]
        })
        .collect();
    let mut out = Vec::new();
    for (u, strip) in bezier_spans(&surface.ku, surface.pu, surface.nv, rows) {
        // Transpose the m x nv strip to nv rows of m u-controls.
        let columns = (0..surface.nv * m)
            .map(|k| strip[(k % m) * surface.nv + k / m])
            .collect();
        for (v, block) in bezier_spans(&surface.kv, surface.pv, m, columns) {
            let grid = (0..m * n).map(|k| block[(k % n) * m + k / n]).collect();
            out.push((Cell { u, v }, grid));
        }
    }
    out
}

/// Tensor Bezier patch of homogeneous controls relative to the query point,
/// index i*n+j. Positive weights keep the rational patch inside the convex
/// hull, hence inside the box, of its projected controls.
struct Patch {
    cell: usize,
    grid: Vec<H>,
    u: [f64; 2],
    v: [f64; 2],
    depth: [u8; 2],
    lower: f64,
    /// Distance of the patch's own center sample: an upper bound on the
    /// nearest distance inside the patch.
    upper: f64,
}

impl Patch {
    fn new(cell: usize, grid: Vec<H>, u: [f64; 2], v: [f64; 2], depth: [u8; 2]) -> Self {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for h in &grid {
            for k in 0..3 {
                let x = h[k] / h[3];
                lo[k] = lo[k].min(x);
                hi[k] = hi[k].max(x);
            }
        }
        // The query is the origin: distance from it to the box.
        let gap = std::array::from_fn(|k| lo[k].max(0.) + (-hi[k]).max(0.));
        let lower = length(gap);
        Self {
            cell,
            grid,
            u,
            v,
            depth,
            lower: if lower.is_nan() { 0. } else { lower },
            upper: f64::INFINITY,
        }
    }

    /// Every hull point x satisfies |x| >= x.e for a unit e, and the
    /// minimum of x.e over the hull is attained at a control. With e along
    /// the patch's own nearest sample this bound is far tighter than the box
    /// next to a foot point, where box bounds keep a whole disc of patches.
    fn tighten(&mut self, toward: Point3) {
        let len = length(toward);
        self.upper = len;
        if !(len > 0. && len.is_finite()) {
            return;
        }
        let e = toward.map(|x| x / len);
        let along = self
            .grid
            .iter()
            .map(|h| (h[0] * e[0] + h[1] * e[1] + h[2] * e[2]) / h[3])
            .fold(f64::INFINITY, f64::min);
        if along > self.lower {
            self.lower = along;
        }
    }

    /// Halve the patch along u (`along_u`) or v with de Casteljau steps.
    fn split(&self, m: usize, n: usize, along_u: bool) -> [Self; 2] {
        let (count, stride, lines, step) = if along_u { (m, n, n, 1) } else { (n, 1, m, n) };
        let mut left = self.grid.clone();
        let mut right = self.grid.clone();
        let mut work = vec![[0.; 4]; count];
        for line in 0..lines {
            let base = line * step;
            for (r, w) in work.iter_mut().enumerate() {
                *w = self.grid[base + r * stride];
            }
            for r in 0..count {
                left[base + r * stride] = work[0];
                right[base + (count - 1 - r) * stride] = work[count - 1 - r];
                for q in 0..count - 1 - r {
                    work[q] = std::array::from_fn(|k| 0.5 * (work[q][k] + work[q + 1][k]));
                }
            }
        }
        let mut depth = self.depth;
        depth[usize::from(!along_u)] += 1;
        let halves = |[a, b]: [f64; 2]| {
            let mid = 0.5 * (a + b);
            [[a, mid], [mid, b]]
        };
        if along_u {
            let [a, b] = halves(self.u);
            [
                Self::new(self.cell, left, a, self.v, depth),
                Self::new(self.cell, right, b, self.v, depth),
            ]
        } else {
            let [a, b] = halves(self.v);
            [
                Self::new(self.cell, left, self.u, a, depth),
                Self::new(self.cell, right, self.u, b, depth),
            ]
        }
    }

    /// Longest control polygon along u and along v.
    fn extents(&self, m: usize, n: usize) -> [f64; 2] {
        let point = |i: usize, j: usize| {
            let h = self.grid[i * n + j];
            [h[0] / h[3], h[1] / h[3], h[2] / h[3]]
        };
        let mut eu = 0_f64;
        for j in 0..n {
            eu = eu.max(
                (1..m)
                    .map(|i| length(sub(point(i, j), point(i - 1, j))))
                    .sum(),
            );
        }
        let mut ev = 0_f64;
        for i in 0..m {
            ev = ev.max(
                (1..n)
                    .map(|j| length(sub(point(i, j), point(i, j - 1))))
                    .sum(),
            );
        }
        [eu, ev]
    }
}

/// Min-heap order on the nonnegative lower bound.
struct Node(Patch);

impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        self.0.lower.to_bits() == other.0.lower.to_bits()
    }
}
impl Eq for Node {}
impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Node {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other.0.lower.to_bits().cmp(&self.0.lower.to_bits())
    }
}

fn project_nurbs(surface: &NurbsSurface, target: Point3, stop: &dyn Fn() -> bool) -> R<Seed> {
    // Global stage: branch and bound over the Bezier patches of every
    // nonzero knot cell. A patch whose control hull is no nearer than the
    // best known surface point cannot hold a nearer point and is discarded.
    // The surviving leaves seed the local refinement, nearest first.
    let (m, n) = (surface.pu + 1, surface.pv + 1);
    let mut cells = Vec::new();
    for u in surface.ku[surface.pu..=surface.nu].windows(2) {
        for v in surface.kv[surface.pv..=surface.nv].windows(2) {
            if u[0] < u[1] && v[0] < v[1] {
                cells.push(Cell {
                    u: [u[0], u[1]],
                    v: [v[0], v[1]],
                });
            }
        }
    }
    let seed_at = |cell: usize, uv: [f64; 2]| -> R<Seed> {
        let cell = cells[cell];
        let sample = cell.sample(surface, uv)?;
        Ok(Seed {
            cell,
            uv,
            sample,
            distance: length(sub(sample.point, target)),
        })
    };
    let center = |p: &Patch| [0.5 * (p.u[0] + p.u[1]), 0.5 * (p.v[0] + p.v[1])];
    let refine = |seed: Seed| -> R<Seed> {
        let mut seed = improve(surface, seed, target, stop)?;
        seed.distance = length(sub(seed.sample.point, target));
        Ok(seed)
    };
    let nearer = |a: &Seed, b: &Seed| {
        a.sample.point == target || better(a.sample.point, b.sample.point, target)
    };
    // The 3x3 samples of each cell give upper bounds; refining the nearest
    // one first (the previous first start) makes pruning effective.
    let mut best: Option<Seed> = None;
    let mut centers = Vec::with_capacity(cells.len());
    for cell in 0..cells.len() {
        check_cancel(stop)?;
        for uv in [0., 0.5, 1.]
            .into_iter()
            .flat_map(|a| [[a, 0.], [a, 0.5], [a, 1.]])
        {
            let seed = seed_at(cell, uv)?;
            if uv == [0.5, 0.5] {
                centers.push(seed.sample.point);
            }
            if best.is_none_or(|b| nearer(&seed, &b)) {
                best = Some(seed);
            }
        }
    }
    let mut best = refine(best.ok_or("NURBS の探索区間がありません。")?)?;
    if best.sample.point == target {
        return Ok(best);
    }
    // Global stage: branch and bound over the Bezier patches of every cell.
    // A patch whose control hull is no nearer than the best known surface
    // point cannot hold a nearer point and is discarded. The surviving
    // leaves seed further local refinement, nearest first.
    let mut heap = std::collections::BinaryHeap::new();
    for (index, (cell, grid)) in bezier_cells(surface, target).into_iter().enumerate() {
        check_cancel(stop)?;
        if cells
            .get(index)
            .is_none_or(|c| c.u != cell.u || c.v != cell.v)
        {
            return fail("NURBS の節点区間が一致しません。");
        }
        let mut patch = Patch::new(index, grid, [0., 1.], [0., 1.], [0, 0]);
        patch.tighten(sub(centers[index], target));
        heap.push(Node(patch));
    }
    let mut polished = vec![best];
    let mut refined = 1;
    let mut leaves = Vec::new();
    let mut nodes = 0;
    while let Some(Node(patch)) = heap.pop() {
        check_cancel(stop)?;
        // An equal bound cannot hold a strictly nearer point.
        if patch.lower >= best.distance {
            continue;
        }
        nodes += 1;
        // Split the longer control polygon until the patch is resolved:
        // its center sample is within GAP of its lower bound. Size against
        // the distance alone is not enough: far away, a whole wrapped patch
        // (a revolved seam, a pole) is small but holds several basins.
        let [eu, ev] = patch.extents(m, n);
        let can = |axis: usize, extent: f64| patch.depth[axis] < MAX_DEPTH && extent > 0.;
        let resolved = patch.upper - patch.lower <= GAP * patch.upper;
        let along_u = match (can(0, eu), can(1, ev)) {
            _ if nodes >= MAX_NODES || resolved => {
                leaves.push(patch);
                continue;
            }
            (true, true) => eu >= ev,
            (true, false) => true,
            (false, true) => false,
            (false, false) => {
                leaves.push(patch);
                continue;
            }
        };
        for mut child in patch.split(m, n, along_u) {
            let seed = seed_at(child.cell, center(&child))?;
            child.tighten(sub(seed.sample.point, target));
            if nearer(&seed, &best) {
                best = seed;
            }
            heap.push(Node(child));
        }
    }
    // Refine every surviving basin whose bound can still beat the
    // incumbent, nearest sample first; the incumbent may be a newer,
    // unrefined subdivision sample. A leaf next to an already refined
    // minimizer of its cell lies in that basin at leaf resolution, so
    // refining it again would only repeat the same descent.
    let covered = |leaf: &Patch, polished: &[Seed]| {
        let cell = cells[leaf.cell];
        let near = |[a, b]: [f64; 2], t: f64| t >= a - (b - a) && t <= b + (b - a);
        polished.iter().any(|p| {
            p.cell.u == cell.u
                && p.cell.v == cell.v
                && near(leaf.u, p.uv[0])
                && near(leaf.v, p.uv[1])
        })
    };
    let mut starts = vec![(0., None, best)];
    for leaf in &leaves {
        starts.push((leaf.lower, Some(leaf), seed_at(leaf.cell, center(leaf))?));
    }
    starts[1..].sort_by(|a, b| a.2.distance.total_cmp(&b.2.distance));
    for (lower, leaf, seed) in starts {
        check_cancel(stop)?;
        // An exact hit cannot be improved by another start.
        if best.sample.point == target || refined >= MAX_STARTS {
            break;
        }
        let repeated = match leaf {
            None => polished.iter().any(|p| p.sample.point == seed.sample.point),
            Some(leaf) => covered(leaf, &polished),
        };
        if lower >= best.distance || repeated {
            continue;
        }
        refined += 1;
        let candidate = refine(seed)?;
        polished.push(candidate);
        if nearer(&candidate, &best) {
            best = candidate;
        }
    }
    Ok(best)
}

impl Surface {
    /// Cancellable closest point on the bounded, untrimmed surface. Analytic
    /// primitives reuse the closed forms of `closest_point`. NURBS searches
    /// all knot cells by bounded subdivision before local refinement, so a
    /// nearer basin elsewhere in a cell is not lost to a local minimum; the
    /// result is numerical, not certified. Does not project onto a trimmed
    /// B-rep face.
    pub fn closest_point_cancellable(&self, p: Point3, stop: &dyn Fn() -> bool) -> R<Point3> {
        check_cancel(stop)?;
        if !finite(p) {
            return fail("点の座標が無効です。");
        }
        match &self.0 {
            Geometry::Nurbs(surface) => Ok(project_nurbs(surface, p, stop)?.sample.point),
            _ => self.closest_point(p),
        }
    }

    /// Reuse the NURBS closest-point search for its normalized UV. Analytic
    /// surfaces return None so existing callers can keep their own fallback.
    pub(crate) fn closest_nurbs_uv_cancellable(
        &self,
        p: Point3,
        stop: &dyn Fn() -> bool,
    ) -> R<Option<[f64; 2]>> {
        let Geometry::Nurbs(surface) = &self.0 else {
            return Ok(None);
        };
        check_cancel(stop)?;
        if !finite(p) {
            return fail("点の座標が無効です。");
        }
        let seed = project_nurbs(surface, p, stop)?;
        let native = seed.cell.native(seed.uv);
        let domain = surface.native_domain();
        Ok(Some(std::array::from_fn(|i| {
            let [lo, hi] = domain[i];
            ((native[i] - lo) / (hi - lo)).clamp(0., 1.)
        })))
    }
}

#[cfg(test)]
#[path = "surface_projection_props.rs"]
mod props;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface_kernel::PlaneSurface;

    fn check_projection(
        surface: &Surface,
        query: Point3,
        expected: Point3,
        expected_uv: [f64; 2],
        expected_distance: f64,
        tolerance: f64,
    ) {
        let point = surface.closest_point_cancellable(query, &|| false).unwrap();
        let uv = surface
            .closest_nurbs_uv_cancellable(query, &|| false)
            .unwrap()
            .unwrap();
        near(point, expected, tolerance);
        for (actual, expected) in uv.into_iter().zip(expected_uv) {
            assert!(
                (actual - expected).abs() <= tolerance,
                "UV {actual} != {expected}"
            );
        }
        near(
            surface.evaluate(uv[0], uv[1]).unwrap().point,
            expected,
            tolerance,
        );
        let distance = length(sub(point, query));
        let distance_tolerance = tolerance.max(expected_distance * (4. * f64::EPSILON));
        assert!(
            (distance - expected_distance).abs() <= distance_tolerance,
            "distance {distance} != {expected_distance}"
        );
    }

    #[test]
    fn distant_queries_preserve_the_correct_knot_cell() {
        // S(u,v)=(20u,v,0) with 20 native knot cells. Ported from #2114,
        // whose shortlist lost cells when all hypot distances rounded to the
        // same value. Main's projection rejects coordinates beyond 1e9 mm
        // (`finite`), so probe at that limit, where the in-plane offsets are
        // within a few ulps of the distance, instead of #2114's 1e12/1e308.
        let mut knots = vec![0.];
        knots.extend((0..=20).map(f64::from));
        knots.push(20.);
        let points = (0..=20)
            .flat_map(|i| [[f64::from(i), 0., 0.], [f64::from(i), 1., 0.]])
            .collect();
        let surface = Surface::nurbs(
            NurbsSurface::new(
                21,
                2,
                1,
                1,
                knots,
                vec![0., 0., 1., 1.],
                points,
                vec![1.; 42],
            )
            .unwrap(),
        );
        for height in [1e9, -1e9] {
            check_projection(
                &surface,
                [18.37, 0.37, height],
                [18.37, 0.37, 0.],
                [18.37 / 20., 0.37],
                height.abs(),
                1e-7,
            );
            check_projection(
                &surface,
                [23., 0.37, height],
                [20., 0.37, 0.],
                [1., 0.37],
                height.abs(),
                1e-7,
            );
            check_projection(
                &surface,
                [23., -2., height],
                [20., 0., 0.],
                [1., 0.],
                height.abs(),
                1e-7,
            );
        }
    }

    #[test]
    fn parabola_strip_with_two_local_minima() {
        // S=(x,v,x^2), x=4u-2. For query (5/32,0.37,2), the
        // stationary cubic is 2x^3-3x-5/32=0. Its unique positive
        // root x=5/4 is globally best: reflecting a negative x lowers
        // the distance, and the derivative has only one positive root.
        let surface = Surface::nurbs(
            NurbsSurface::new(
                3,
                2,
                2,
                1,
                vec![0., 0., 0., 1., 1., 1.],
                vec![0., 0., 1., 1.],
                vec![
                    [-2., 0., 4.],
                    [-2., 1., 4.],
                    [0., 0., -4.],
                    [0., 1., -4.],
                    [2., 0., 4.],
                    [2., 1., 4.],
                ],
                vec![1.; 6],
            )
            .unwrap(),
        );
        check_projection(
            &surface,
            [5. / 32., 0.37, 2.],
            [1.25, 0.37, 1.5625],
            [0.8125, 0.37],
            (35_f64 / 32.).hypot(7. / 16.),
            2e-6,
        );
    }

    #[test]
    fn rational_quarter_cylinder_interior_and_rim() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let surface = Surface::nurbs(
            NurbsSurface::new(
                3,
                2,
                2,
                1,
                vec![0., 0., 0., 1., 1., 1.],
                vec![0., 0., 1., 1.],
                vec![
                    [2., 0., 0.],
                    [2., 0., 4.],
                    [2., 2., 0.],
                    [2., 2., 4.],
                    [0., 2., 0.],
                    [0., 2., 4.],
                ],
                vec![1., 1., w, w, 1., 1.],
            )
            .unwrap(),
        );
        // Exact rational quadratic circle at t=1/4, radius two.
        let (a, b, c) = (9. / 16., 6. * w / 16., 1. / 16.);
        let den = a + b + c;
        let x = 2. * (a + b) / den;
        let y = 2. * (b + c) / den;
        check_projection(
            &surface,
            [3. * x, 3. * y, 1.48],
            [x, y, 1.48],
            [0.25, 0.37],
            4.,
            2e-6,
        );
        check_projection(
            &surface,
            [3. * x, 3. * y, 7.],
            [x, y, 4.],
            [0.25, 1.],
            5.,
            2e-6,
        );
    }

    #[test]
    fn rational_sphere_octant_radial_projection() {
        // Tensor product of exact rational circular quadrants; the
        // midpoint of each parameter is a 45-degree angle.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for (x, y, wu) in [(1., 0., 1.), (1., 1., w), (0., 1., 1.)] {
            for (rho, z, wv) in [(2., 0., 1.), (2., 2., w), (0., 2., 1.)] {
                points.push([rho * x, rho * y, z]);
                weights.push(wu * wv);
            }
        }
        let surface = Surface::nurbs(
            NurbsSurface::new(
                3,
                3,
                2,
                2,
                vec![0., 0., 0., 1., 1., 1.],
                vec![0., 0., 0., 1., 1., 1.],
                points,
                weights,
            )
            .unwrap(),
        );
        let z = std::f64::consts::SQRT_2;
        check_projection(
            &surface,
            [3., 3., 3. * z],
            [1., 1., z],
            [0.5, 0.5],
            4.,
            2e-6,
        );
    }

    fn near(actual: Point3, expected: Point3, tolerance: f64) {
        assert!(
            length(sub(actual, expected)) <= tolerance,
            "{actual:?} != {expected:?}"
        );
    }

    fn rank_one_patch() -> NurbsSurface {
        // S(u,v)=(0,1e9*v,0): the U tangent is identically zero.
        NurbsSurface::bilinear([0.; 3], [0., 1e9, 0.], [0.; 3], [0., 1e9, 0.]).unwrap()
    }

    fn collapsed_patch() -> NurbsSurface {
        // S(u,v)=(u*v,v,0): the entire v=0 edge collapses to one point.
        NurbsSurface::bilinear([0.; 3], [0., 1., 0.], [0.; 3], [1., 1., 0.]).unwrap()
    }

    fn curved_patch() -> NurbsSurface {
        // Polynomial S(u,v)=(u,v,100*u^2), not sampled geometry.
        NurbsSurface::new(
            3,
            2,
            2,
            1,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
            vec![
                [0., 0., 0.],
                [0., 1., 0.],
                [0.5, 0., 0.],
                [0.5, 1., 0.],
                [1., 0., 100.],
                [1., 1., 100.],
            ],
            vec![1.; 6],
        )
        .unwrap()
    }

    fn closed_cylinder_patch() -> NurbsSurface {
        // Four exact rational quadrants with a geometrically closed U seam.
        // This is a clamped NURBS, not a new periodic knot representation.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for (x, y, weight) in [
            (2., 0., 1.),
            (2., 2., w),
            (0., 2., 1.),
            (-2., 2., w),
            (-2., 0., 1.),
            (-2., -2., w),
            (0., -2., 1.),
            (2., -2., w),
            (2., 0., 1.),
        ] {
            for z in [0., 1.] {
                points.push([x, y, z]);
                weights.push(weight);
            }
        }
        NurbsSurface::new(
            9,
            2,
            2,
            1,
            vec![0., 0., 0., 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1., 1., 1.],
            vec![0., 0., 1., 1.],
            points,
            weights,
        )
        .unwrap()
    }

    fn check_closest(surface: &Surface, query: Point3, expected: Point3, tolerance: f64) {
        let p = surface.closest_point_cancellable(query, &|| false).unwrap();
        near(p, expected, tolerance);
        let uv = surface
            .closest_nurbs_uv_cancellable(query, &|| false)
            .unwrap()
            .unwrap();
        assert!(uv.iter().all(|x| (0.0..=1.0).contains(x)));
        near(
            surface.evaluate(uv[0], uv[1]).unwrap().point,
            expected,
            tolerance,
        );
        let distance_error = (length(sub(p, query)) - length(sub(expected, query))).abs();
        assert!(
            distance_error <= tolerance,
            "distance error {distance_error}"
        );
    }

    #[test]
    fn rank_one_tangents_preserve_world_space_accuracy() {
        let surface = Surface::nurbs(rank_one_patch());
        let y = 371_234_567.890_123_4;
        check_closest(&surface, [0., y, 3.], [0., y, 0.], 1e-5);
        let collinear = Surface::nurbs(
            NurbsSurface::bilinear([0.; 3], [10., 0., 0.], [10., 0., 0.], [20., 0., 0.]).unwrap(),
        );
        check_closest(
            &collinear,
            [7.123_456_789, 4., 0.],
            [7.123_456_789, 0., 0.],
            1e-8,
        );
    }

    #[test]
    fn collapsed_edge_and_skew_corner_remain_feasible() {
        let surface = Surface::nurbs(collapsed_patch());
        check_closest(
            &surface,
            [0.000_012_34, 0.000_037, 1.],
            [0.000_012_34, 0.000_037, 0.],
            1e-8,
        );
        check_closest(&surface, [0., -2., 1.], [0.; 3], 1e-8);
        let skew = Surface::nurbs(
            NurbsSurface::bilinear([0.; 3], [-2., 0.1, 0.], [1., 0., 0.], [-1., 0.1, 0.]).unwrap(),
        );
        // The unconstrained UV is outside both axes at the origin;
        // the feasible solution moves along the v=0 edge.
        check_closest(&skew, [0.71, -0.1, 1.], [0.71, 0., 0.], 1e-7);
    }

    #[test]
    fn rational_closed_seam_and_rim_keep_the_nearest_point() {
        let surface = Surface::nurbs(closed_cylinder_patch());
        for angle in [-1e-5_f64, 1e-5] {
            let (s, c) = angle.sin_cos();
            for (height, expected_height) in [(0.37, 0.37), (3., 1.)] {
                check_closest(
                    &surface,
                    [3. * c, 3. * s, height],
                    [2. * c, 2. * s, expected_height],
                    2e-7,
                );
            }
        }
    }

    #[test]
    fn high_curvature_projection_matches_independent_normal_oracle() {
        let surface = Surface::nurbs(curved_patch());
        let u = 0.0137;
        let v = 0.37;
        let expected = [u, v, 100. * u * u];
        check_closest(&surface, expected, expected, 1e-7);
        // The outward normal of the convex epigraph points along
        // (200*u,0,-1); a positive offset has a unique closest point.
        let query = [u + 0.1 * 200. * u, v, expected[2] - 0.1];
        check_closest(&surface, query, expected, 2e-7);
    }

    /// Degree-six (u) by linear (v) single-cell patch S(u,v)=(x(u),v,z(u)).
    /// Every control row shares its weight across v, so the distance from a
    /// query with y in [0,1] separates: the exact minimizer has v=query.y and
    /// u minimizing a one-dimensional rational Bezier distance.
    const BUMP_X: [f64; 7] = [0., 1. / 6., 2. / 6., 0.5, 4. / 6., 5. / 6., 1.];
    const BUMP_Z: [f64; 7] = [0., 2.2, -1.5, 0., -1.5, 3.5, 0.];

    fn bump_patch(weights: [f64; 7]) -> NurbsSurface {
        let mut points = Vec::new();
        let mut grid_weights = Vec::new();
        for i in 0..7 {
            for y in [0., 1.] {
                points.push([BUMP_X[i], y, BUMP_Z[i]]);
                grid_weights.push(weights[i]);
            }
        }
        NurbsSurface::new(
            7,
            2,
            6,
            1,
            vec![0., 0., 0., 0., 0., 0., 0., 1., 1., 1., 1., 1., 1., 1.],
            vec![0., 0., 1., 1.],
            points,
            grid_weights,
        )
        .unwrap()
    }

    /// Independent oracle: explicit rational Bernstein sums (not the NODES
    /// basis), dense sampling of u, then golden refinement of every sampled
    /// basin. Returns the exact closest point of the separable patch.
    fn bump_oracle(weights: [f64; 7], query: Point3) -> Point3 {
        let binomial = [1., 6., 15., 20., 15., 6., 1.];
        let curve = |u: f64| {
            let (mut x, mut z, mut w) = (0., 0., 0.);
            for i in 0..7 {
                let b = binomial[i] * u.powi(i as i32) * (1. - u).powi(6 - i as i32) * weights[i];
                x += b * BUMP_X[i];
                z += b * BUMP_Z[i];
                w += b;
            }
            [x / w, query[1], z / w]
        };
        let distance = |u: f64| length(sub(curve(u), query));
        let n: usize = 20_000;
        let ds: Vec<f64> = (0..=n).map(|i| distance(i as f64 / n as f64)).collect();
        let mut best = (0., ds[0]);
        for i in 0..=n {
            let l = i.saturating_sub(1);
            let r = (i + 1).min(n);
            if ds[i] > ds[l] || ds[i] > ds[r] {
                continue;
            }
            let (mut a, mut b) = (l as f64 / n as f64, r as f64 / n as f64);
            for _ in 0..200 {
                let x = a + (b - a) * 0.381_966_011_250_105_1;
                let y = a + (b - a) * 0.618_033_988_749_894_9;
                if distance(x) < distance(y) {
                    b = y;
                } else {
                    a = x;
                }
            }
            for u in [a, b, l as f64 / n as f64, r as f64 / n as f64] {
                if distance(u) < best.1 {
                    best = (u, distance(u));
                }
            }
        }
        curve(best.0)
    }

    #[test]
    fn bezier_extraction_and_split_reproduce_the_surface() {
        // Rational, double interior knots (cylinder) and a uniform bicubic.
        let mut net = Vec::new();
        for i in 0..6 {
            for j in 0..5 {
                let (x, y) = (f64::from(i), f64::from(j));
                net.push([x, y, (x * 1.3).sin() + y * y * 0.1]);
            }
        }
        let wavy = NurbsSurface::new(
            6,
            5,
            3,
            2,
            vec![0., 0., 0., 0., 0.3, 0.7, 1., 1., 1., 1.],
            vec![0., 0., 0., 0.5, 0.8, 1., 1., 1.],
            net,
            (0..30).map(|k| 1. + 0.1 * f64::from(k % 7)).collect(),
        )
        .unwrap();
        for surface in [closed_cylinder_patch(), wavy] {
            let (m, n) = (surface.pu + 1, surface.pv + 1);
            let origin = [0.25, -0.5, 0.125];
            let cells = bezier_cells(&surface, origin);
            let spans =
                |k: &[f64], p: usize, n: usize| k[p..=n].windows(2).filter(|w| w[0] < w[1]).count();
            assert_eq!(
                cells.len(),
                spans(&surface.ku, surface.pu, surface.nu)
                    * spans(&surface.kv, surface.pv, surface.nv)
            );
            let at = |grid: &[H], i: usize, j: usize| {
                let h = grid[i * n + j];
                [
                    h[0] / h[3] + origin[0],
                    h[1] / h[3] + origin[1],
                    h[2] / h[3] + origin[2],
                ]
            };
            for (cell, grid) in cells {
                let patch = Patch::new(0, grid.clone(), [0., 1.], [0., 1.], [0, 0]);
                for (i, a) in [(0, 0.), (m - 1, 1.)] {
                    for (j, b) in [(0, 0.), (n - 1, 1.)] {
                        let expected = cell.sample(&surface, [a, b]).unwrap().point;
                        near(at(&grid, i, j), expected, 1e-12);
                    }
                }
                // The shared corner of the two halves is the surface point
                // at the parameter midpoint.
                let [left, _] = patch.split(m, n, true);
                near(
                    at(&left.grid, m - 1, 0),
                    cell.sample(&surface, [0.5, 0.]).unwrap().point,
                    1e-12,
                );
                let [_, upper] = patch.split(m, n, false);
                near(
                    at(&upper.grid, m - 1, 0),
                    cell.sample(&surface, [1., 0.5]).unwrap().point,
                    1e-12,
                );
            }
        }
    }

    #[test]
    fn competing_bumps_inside_one_knot_cell_return_the_global_minimum() {
        // The 3x3 cell samples at u=0,1/2,1 all lie at z~0; the nearest
        // samples sit beside the low bump, whose basin is only a local
        // minimum. The global minimum is on the taller bump near u=0.86.
        for weights in [[1.; 7], [1., 2., 0.5, 1., 3., 1.5, 1.]] {
            let surface = Surface::nurbs(bump_patch(weights));
            for query in [[0.25, 0.5, 3.], [0.1, 0.37, 2.5], [0.3, 0.8, 4.]] {
                let expected = bump_oracle(weights, query);
                check_closest(&surface, query, expected, 1e-6);
            }
        }
    }

    #[test]
    #[ignore = "informational before/after native projection benchmark"]
    fn projection_convergence_timings() {
        let angle = 1e-5_f64;
        let (s, c) = angle.sin_cos();
        let y = 371_234_567.890_123_4;
        let u = 0.0137;
        let v = 0.37;
        let z = 100. * u * u;
        let rational = [1., 2., 0.5, 1., 3., 1.5, 1.];
        let panel = NurbsSurface::panel(40., 30., 12.).unwrap();
        let sample = panel.evaluate(0.237, 0.681).unwrap();
        let on_panel = sample.point;
        let normal = sample.normal().unwrap();
        let above_panel = std::array::from_fn(|i| on_panel[i] + 0.5 * normal[i]);
        // Bicubic 12x12 control net, 81 knot cells, gentle waves.
        let knots: Vec<f64> = [0.; 3]
            .into_iter()
            .chain((0..=9).map(|i| f64::from(i) / 9.))
            .chain([1.; 3])
            .collect();
        let mut net = Vec::new();
        for i in 0..12 {
            for j in 0..12 {
                let (x, y) = (f64::from(i), f64::from(j));
                net.push([x, y, 0.8 * x.sin() * y.cos()]);
            }
        }
        let wavy =
            NurbsSurface::new(12, 12, 3, 3, knots.clone(), knots, net, vec![1.; 144]).unwrap();
        let sample = wavy.evaluate(0.537, 0.281).unwrap();
        let on_wavy = sample.point;
        let normal = sample.normal().unwrap();
        let above_wavy = std::array::from_fn(|i| on_wavy[i] + 0.05 * normal[i]);
        let cases = [
            ("rank_one", rank_one_patch(), [0., y, 3.], [0., y, 0.]),
            (
                "collapsed_edge",
                collapsed_patch(),
                [0.000_012_34, 0.000_037, 1.],
                [0.000_012_34, 0.000_037, 0.],
            ),
            (
                "closed_seam_rim",
                closed_cylinder_patch(),
                [3. * c, 3. * s, 3.],
                [2. * c, 2. * s, 1.],
            ),
            (
                "high_curvature",
                curved_patch(),
                [u + 0.1 * 200. * u, v, z - 0.1],
                [u, v, z],
            ),
            (
                "competing_bumps",
                bump_patch([1.; 7]),
                [0.1, 0.37, 2.5],
                bump_oracle([1.; 7], [0.1, 0.37, 2.5]),
            ),
            (
                "rational_bumps",
                bump_patch(rational),
                [0.3, 0.8, 4.],
                bump_oracle(rational, [0.3, 0.8, 4.]),
            ),
            ("panel_on_surface", panel.clone(), on_panel, on_panel),
            ("panel_above", panel, above_panel, on_panel),
            ("wavy_on_surface", wavy.clone(), on_wavy, on_wavy),
            ("wavy_above", wavy, above_wavy, on_wavy),
        ];
        for (name, surface, query, expected) in cases {
            let checks = std::cell::Cell::new(0_usize);
            let hit = project_nurbs(&surface, query, &|| {
                checks.set(checks.get() + 1);
                false
            })
            .unwrap();
            let point_error = length(sub(hit.sample.point, expected));
            let distance_error =
                (length(sub(hit.sample.point, query)) - length(sub(expected, query))).abs();
            // Cancellation polls: proportional to search plus refinement work.
            let polls = checks.get();
            let loops = 32_u32;
            let start = std::time::Instant::now();
            for _ in 0..loops {
                std::hint::black_box(project_nurbs(&surface, query, &|| false).unwrap());
            }
            let micros = start.elapsed().as_secs_f64() * 1e6 / f64::from(loops);
            println!(
                "{name}: point_error={point_error:e}, distance_error={distance_error:e}, polls={polls}, us/query={micros:.3}"
            );
        }
    }

    #[test]
    fn analytic_primitives_and_degeneracies() {
        let sphere = Surface::sphere(5.).unwrap();
        near(
            sphere
                .closest_point_cancellable([0., 0., 10.], &|| false)
                .unwrap(),
            [0., 0., 5.],
            1e-12,
        );
        near(
            sphere
                .closest_point_cancellable([0.; 3], &|| false)
                .unwrap(),
            [5., 0., 0.],
            1e-12,
        );
        let cone = Surface::frustum(2., 4., 6.).unwrap();
        near(
            cone.closest_point_cancellable([3., 0., 3.], &|| false)
                .unwrap(),
            [3., 0., 3.],
            1e-12,
        );
        near(
            cone.closest_point_cancellable([1., 0., -10.], &|| false)
                .unwrap(),
            [2., 0., 0.],
            1e-12,
        );
        let torus = Surface::torus(10., 2.).unwrap();
        near(
            torus.closest_point_cancellable([0.; 3], &|| false).unwrap(),
            [8., 0., 0.],
            1e-12,
        );
        near(
            torus
                .closest_point_cancellable([10., 0., 5.], &|| false)
                .unwrap(),
            [10., 0., 2.],
            1e-12,
        );
    }

    #[test]
    fn plane_keeps_existing_projection() {
        let plane = PlaneSurface::xy(10., 20.).unwrap();
        let p = [9., -2., 7.];
        let expected = plane.closest(p).unwrap();
        assert_eq!(
            Surface::from_plane(plane)
                .closest_point_cancellable(p, &|| false)
                .unwrap(),
            expected
        );
    }

    #[test]
    fn bilinear_interior_and_boundary() {
        let s = Surface::nurbs(
            NurbsSurface::bilinear([0., 0., 0.], [0., 10., 0.], [10., 0., 0.], [10., 10., 0.])
                .unwrap(),
        );
        near(
            s.closest_point_cancellable([2.3, 7.1, 5.], &|| false)
                .unwrap(),
            [2.3, 7.1, 0.],
            1e-7,
        );
        near(
            s.closest_point_cancellable([-4., 3.7, 1.], &|| false)
                .unwrap(),
            [0., 3.7, 0.],
            1e-7,
        );
    }

    #[test]
    fn curved_nurbs_point_round_trip() {
        let surface = Surface::nurbs(NurbsSurface::panel(40., 30., 12.).unwrap());
        let p = surface.evaluate(0.237, 0.681).unwrap().point;
        near(
            surface.closest_point_cancellable(p, &|| false).unwrap(),
            p,
            1e-6,
        );
    }

    #[test]
    fn narrow_native_knot_span() {
        let surface = Surface::nurbs(
            NurbsSurface::new(
                3,
                2,
                1,
                1,
                vec![0., 0., 1e-7, 1., 1.],
                vec![0., 0., 1., 1.],
                vec![
                    [0., 0., 0.],
                    [0., 10., 0.],
                    [10., 0., 0.],
                    [10., 10., 0.],
                    [11., 0., 0.],
                    [11., 10., 0.],
                ],
                vec![1.; 6],
            )
            .unwrap(),
        );
        near(
            surface
                .closest_point_cancellable([2.3, 7.1, 5.], &|| false)
                .unwrap(),
            [2.3, 7.1, 0.],
            1e-7,
        );
    }

    #[test]
    fn cancel_and_invalid_point() {
        let surface = Surface::nurbs(NurbsSurface::panel(40., 30., 12.).unwrap());
        assert!(
            surface
                .closest_point_cancellable([0.; 3], &|| true)
                .is_err()
        );
        assert!(
            surface
                .closest_point_cancellable([f64::NAN, 0., 0.], &|| false)
                .is_err()
        );
        let calls = std::cell::Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 2
        };
        assert!(
            surface
                .closest_point_cancellable([1., 2., 3.], &stop)
                .is_err()
        );
    }
}
