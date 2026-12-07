//! Physical-size flat patterns, separate from rendering UVs and sheet-metal simulation.
//! Exact analytic maps and sampled, strain-minimizing patterns are deliberately distinct.
use crate::model::Mesh;
use crate::surface_kernel::{ExactSurface, Surface};
use std::f64::consts::TAU;

type P2 = [f64; 2];
type P3 = [f64; 3];
type R<T> = Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevelopmentMode {
    /// Only supported, analytically isometric surface types; never fall back silently.
    Exact,
    /// A piecewise-linear pattern with measured distortion, not an isometry.
    Approximate,
}

#[derive(Clone, Copy, Debug)]
pub struct DevelopmentOptions {
    pub mode: DevelopmentMode,
    /// Normalized parameter intervals, in increasing order. Periodic seams are cut.
    pub u: [f64; 2],
    pub v: [f64; 2],
    pub u_segments: usize,
    pub v_segments: usize,
    pub iterations: usize,
    /// Relative penalty on stretched and compressed edges in the flat pattern.
    pub stretch_weight: f64,
    pub compression_weight: f64,
}

impl Default for DevelopmentOptions {
    fn default() -> Self {
        Self {
            mode: DevelopmentMode::Exact,
            u: [0., 1.],
            v: [0., 1.],
            u_segments: 32,
            v_segments: 16,
            iterations: 120,
            stretch_weight: 1.,
            compression_weight: 1.,
        }
    }
}

fn check(stop: &dyn Fn() -> bool) -> R<()> {
    if stop() {
        Err("計算を停止しました。".into())
    } else {
        Ok(())
    }
}

fn norm3(a: P3) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}

fn cross(a: P3, b: P3) -> P3 {
    [
        a[1].mul_add(b[2], -a[2] * b[1]),
        a[2].mul_add(b[0], -a[0] * b[2]),
        a[0].mul_add(b[1], -a[1] * b[0]),
    ]
}

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn norm(a: P2) -> f64 {
    a[0].hypot(a[1])
}

fn det(a: P2, b: P2) -> f64 {
    a[0].mul_add(b[1], -a[1] * b[0])
}

fn orient(a: P2, b: P2, c: P2) -> f64 {
    det(sub(b, a), sub(c, a))
}

fn valid_interval(a: P2) -> bool {
    (0. ..=1.).contains(&a[0]) && (0. ..=1.).contains(&a[1]) && a[0] < a[1]
}

fn in_interval(x: f64, a: P2) -> bool {
    (a[0]..=a[1]).contains(&x)
}

impl DevelopmentOptions {
    fn validate(self) -> R<()> {
        if !valid_interval(self.u)
            || !valid_interval(self.v)
            || !(4..=64).contains(&self.u_segments)
            || !(4..=64).contains(&self.v_segments)
            || !(1..=200).contains(&self.iterations)
            || !(0.01..=100.).contains(&self.stretch_weight)
            || !(0.01..=100.).contains(&self.compression_weight)
        {
            return Err("展開領域、分割数、反復数または歪み重みが無効です。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
enum AnalyticKind {
    Plane { width: f64, vx: f64, vy: f64 },
    Frustum { r0: f64, dr: f64, slant: f64 },
}

/// Exact continuous isometry, not a polygonal approximation. Cylinder/cone
/// coordinates use a cancellation-resistant formula that also covers the
/// cylinder limit. A full revolution is cut at U=0/1.
#[derive(Clone, Copy, Debug)]
pub struct AnalyticDevelopment(AnalyticKind);

impl AnalyticDevelopment {
    pub fn from_surface(surface: &Surface) -> R<Self> {
        match surface.exact_form()? {
            ExactSurface::Plane { u, v, .. } => {
                let width = norm3(u);
                let vx = (0..3).map(|i| (u[i] / width) * v[i]).sum::<f64>();
                let vy = norm3(cross(u, v)) / width;
                if !width.is_finite() || !vx.is_finite() || !vy.is_finite() || vy <= 0. {
                    return Err("平面の展開基底が無効です。".into());
                }
                Ok(Self(AnalyticKind::Plane { width, vx, vy }))
            }
            ExactSurface::Frustum { r0, r1, h } => Self::frustum(r0, r1, h),
            _ => Err("この曲面の厳密展開は未対応です。近似展開を明示的に選択してください。".into()),
        }
    }

    /// Also accepts one zero radius for an ideal cone apex. The current
    /// Surface::frustum constructor itself only accepts positive radii.
    pub fn frustum(r0: f64, r1: f64, h: f64) -> R<Self> {
        if !(0. ..=1e6).contains(&r0)
            || !(0. ..=1e6).contains(&r1)
            || !(1e-3..=1e6).contains(&h)
            || r0.max(r1) < 1e-3
        {
            return Err("円筒・円錐の寸法が無効です。".into());
        }
        let dr = r1 - r0;
        Ok(Self(AnalyticKind::Frustum {
            r0,
            dr,
            slant: dr.hypot(h),
        }))
    }

    /// Map a point in normalized source UV to millimetres in the flat pattern.
    /// Seam sides are deliberately not identified.
    pub fn map(self, uv: P2) -> R<P2> {
        if !uv.iter().all(|x| (0. ..=1.).contains(x)) {
            return Err("マーキング点は曲面のUV範囲内に指定してください。".into());
        }
        let [u, v] = uv;
        let p = match self.0 {
            AnalyticKind::Plane { width, vx, vy } => [width.mul_add(u, vx * v), vy * v],
            AnalyticKind::Frustum { r0, dr, slant } => {
                let r = dr.mul_add(v, r0);
                let arc = TAU * u * r;
                let theta = TAU * u * (dr / slant);
                if theta == 0. {
                    [arc, slant * v]
                } else {
                    let sinc = theta.sin() / theta;
                    let half_sin = (theta * 0.5).sin();
                    let cosc = 2. * half_sin * (half_sin / theta);
                    [arc * sinc, (-arc).mul_add(cosc, slant * v)]
                }
            }
        };
        if p.iter().all(|x| x.is_finite()) {
            Ok(p)
        } else {
            Err("展開座標が有限値になりません。".into())
        }
    }

    /// Continuous region area, before sampling the boundary or mesh.
    pub fn area(self, u: P2, v: P2) -> R<f64> {
        if !valid_interval(u) || !valid_interval(v) {
            return Err("展開領域が無効です。".into());
        }
        let density = match self.0 {
            AnalyticKind::Plane { width, vy, .. } => width * vy,
            AnalyticKind::Frustum { r0, dr, slant } => {
                TAU * dr.mul_add((v[0] + v[1]) * 0.5, r0) * slant
            }
        };
        Ok(density * (u[1] - u[0]) * (v[1] - v[0]))
    }
}

/// Statistics compare the sampled planar triangles/edges with source metric
/// quadrature. For Exact mode the continuous map is an isometry; nonzero
/// sampled errors are chord discretization, NOT intrinsic material strain.
#[derive(Clone, Copy, Debug)]
pub struct DistortionReport {
    pub source_area_estimate: f64,
    pub flat_triangle_area: f64,
    pub relative_area_change: f64,
    /// Positive fractional increase, e.g. 0.02 means 2% longer in the flat pattern.
    pub max_edge_stretch: f64,
    /// Positive magnitude of fractional decrease.
    pub max_edge_compression: f64,
    pub rms_edge_strain: f64,
    pub max_triangle_area_strain: f64,
}

#[derive(Clone, Debug)]
pub struct Development {
    mode: DevelopmentMode,
    options: DevelopmentOptions,
    analytic: Option<AnalyticDevelopment>,
    mesh: Mesh,
    boundary: Vec<usize>,
    /// Measured statistics for the sampled pattern, not a certified error bound.
    pub distortion: DistortionReport,
    /// Exact analytic area, only present in Exact mode.
    pub continuous_area: Option<f64>,
    /// Approximate solver reached its improvement criterion (not global optimality).
    pub converged: bool,
}

impl Development {
    pub fn mode(&self) -> DevelopmentMode {
        self.mode
    }

    pub fn mesh(&self) -> &Mesh {
        &self.mesh
    }

    /// Closed boundary polyline, with the first point repeated at the end.
    /// The two sides of a periodic seam remain separate.
    pub fn boundary(&self) -> Vec<P2> {
        self.boundary
            .iter()
            .map(|&i| {
                let [x, y, _] = self.mesh.vertices[i];
                [x, y]
            })
            .collect()
    }

    /// Transfer marks specified in normalized source UV. Approximate mode
    /// uses the very same triangles as the returned mesh, not bilinear UVs.
    pub fn map_uv(&self, uv: P2) -> R<P2> {
        let o = self.options;
        if !in_interval(uv[0], o.u) || !in_interval(uv[1], o.v) {
            return Err("マーキング点は選択されたUV領域外です。".into());
        }
        if let Some(map) = self.analytic {
            return map.map(uv);
        }
        let x = ((uv[0] - o.u[0]) / (o.u[1] - o.u[0])) * o.u_segments as f64;
        let y = ((uv[1] - o.v[0]) / (o.v[1] - o.v[0])) * o.v_segments as f64;
        let i = (x.floor() as usize).min(o.u_segments - 1);
        let j = (y.floor() as usize).min(o.v_segments - 1);
        let s = (x - i as f64).clamp(0., 1.);
        let t = (y - j as f64).clamp(0., 1.);
        let a = j * (o.u_segments + 1) + i;
        let b = a + 1;
        let d = a + o.u_segments + 1;
        let c = d + 1;
        let (indices, weights) = if t <= s {
            ([a, b, c], [1. - s, s - t, t])
        } else {
            ([a, c, d], [1. - t, s, t - s])
        };
        Ok(std::array::from_fn(|k| {
            indices
                .iter()
                .zip(weights)
                .map(|(&index, weight)| self.mesh.vertices[index][k] * weight)
                .sum()
        }))
    }

    /// Transfer sampled curves/marks. Input is already on the source surface
    /// in UV; this does not project arbitrary world-space curves. Split
    /// periodic curves at the cut before calling this method.
    pub fn map_uv_polyline(&self, points: &[P2], stop: &dyn Fn() -> bool) -> R<Vec<P2>> {
        if points.len() > 20_000 {
            return Err("転写点が多すぎます。".into());
        }
        points
            .iter()
            .map(|&p| {
                check(stop)?;
                self.map_uv(p)
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct Edge {
    a: usize,
    b: usize,
    length: f64,
}

struct Grid {
    uv: Vec<P2>,
    triangles: Vec<[usize; 3]>,
    boundary: Vec<usize>,
    edges: Vec<Edge>,
    areas: Vec<f64>,
}

fn speed(surface: &Surface, uv: P2, delta: P2) -> R<f64> {
    let s = surface.evaluate(uv[0], uv[1])?;
    let speed = norm3(std::array::from_fn(|i| {
        s.du[i].mul_add(delta[0], s.dv[i] * delta[1])
    }));
    if speed.is_finite() {
        Ok(speed)
    } else {
        Err("曲面の距離評価が無効です。".into())
    }
}

/// Three-point Gauss rule on an edge in UV, measuring the source metric
/// instead of using a 3D chord that underestimates cylinder arc length.
fn metric_length(surface: &Surface, a: P2, b: P2) -> R<f64> {
    let d = sub(b, a);
    let q = (3_f64 / 5.).sqrt() * 0.5;
    let mut length = 0.;
    for (t, w) in [(0.5 - q, 5. / 18.), (0.5, 4. / 9.), (0.5 + q, 5. / 18.)] {
        let uv = [d[0].mul_add(t, a[0]), d[1].mul_add(t, a[1])];
        length += w * speed(surface, uv, d)?;
    }
    if length.is_finite() && length > 0. {
        Ok(length)
    } else {
        Err("展開領域に縮退した辺があります。極を避けて領域を指定してください。".into())
    }
}

fn density(surface: &Surface, uv: P2) -> R<f64> {
    let s = surface.evaluate(uv[0], uv[1])?;
    let area = norm3(cross(s.du, s.dv));
    let scale = norm3(s.du) * norm3(s.dv);
    if !area.is_finite() || !scale.is_finite() || scale == 0. || area <= scale * 1e-12 {
        Err("展開領域にUV特異点があります。領域を分割してください。".into())
    } else {
        Ok(area)
    }
}

fn metric_area(surface: &Surface, triangle: [P2; 3]) -> R<f64> {
    let [a, b, c] = triangle;
    let mut sum = 0.;
    // Degree-two barycentric quadrature; general NURBS estimates are not certified.
    for w in [[2. / 3., 1. / 6., 1. / 6.], [1. / 6., 2. / 3., 1. / 6.], [1. / 6., 1. / 6., 2. / 3.]] {
        let p = std::array::from_fn(|k| a[k] * w[0] + b[k] * w[1] + c[k] * w[2]);
        sum += density(surface, p)?;
    }
    let area = orient(a, b, c).abs() * sum / 6.;
    if area.is_finite() && area > 0. {
        Ok(area)
    } else {
        Err("展開領域の面積が無効です。".into())
    }
}

fn make_grid(surface: &Surface, o: DevelopmentOptions, stop: &dyn Fn() -> bool) -> R<Grid> {
    let (nu, nv) = (o.u_segments, o.v_segments);
    let index = |i, j| j * (nu + 1) + i;
    let mut uv = Vec::with_capacity((nu + 1) * (nv + 1));
    let axis = |i, n, bounds: P2| {
        if i == n {
            bounds[1]
        } else {
            (bounds[1] - bounds[0]).mul_add(i as f64 / n as f64, bounds[0])
        }
    };
    for j in 0..=nv {
        check(stop)?;
        for i in 0..=nu {
            let p = [axis(i, nu, o.u), axis(j, nv, o.v)];
            density(surface, p)?;
            uv.push(p);
        }
    }
    let mut edges = Vec::new();
    let mut triangles = Vec::new();
    let mut areas = Vec::new();
    for j in 0..=nv {
        check(stop)?;
        for i in 0..=nu {
            let a = index(i, j);
            for (di, dj) in [(1, 0), (0, 1), (1, 1)] {
                if i + di <= nu && j + dj <= nv {
                    let b = index(i + di, j + dj);
                    edges.push(Edge {
                        a,
                        b,
                        length: metric_length(surface, uv[a], uv[b])?,
                    });
                }
            }
            if i < nu && j < nv {
                let b = index(i + 1, j);
                let c = index(i + 1, j + 1);
                let d = index(i, j + 1);
                for triangle in [[a, b, c], [a, c, d]] {
                    areas.push(metric_area(surface, triangle.map(|k| uv[k]))?);
                    triangles.push(triangle);
                }
            }
        }
    }
    let mut boundary = Vec::new();
    boundary.extend((0..=nu).map(|i| index(i, 0)));
    boundary.extend((1..=nv).map(|j| index(nu, j)));
    boundary.extend((0..nu).rev().map(|i| index(i, nv)));
    boundary.extend((0..nv).rev().map(|j| index(0, j)));
    Ok(Grid {
        uv,
        triangles,
        boundary,
        edges,
        areas,
    })
}

fn positive_triangles(points: &[P2], triangles: &[[usize; 3]]) -> bool {
    triangles.iter().all(|&[a, b, c]| {
        let ab = sub(points[b], points[a]);
        let ac = sub(points[c], points[a]);
        let area = det(ab, ac);
        area.is_finite() && area > norm(ab) * norm(ac) * 1e-12
    })
}

fn segments_intersect(a: P2, b: P2, c: P2, d: P2) -> bool {
    if (0..2).any(|k| {
        a[k].max(b[k]) < c[k].min(d[k]) || c[k].max(d[k]) < a[k].min(b[k])
    }) {
        return false;
    }
    let opposite = |x: f64, y: f64| (x <= 0. && y >= 0.) || (x >= 0. && y <= 0.);
    opposite(orient(a, b, c), orient(a, b, d)) && opposite(orient(c, d, a), orient(c, d, b))
}

fn simple_boundary(points: &[P2], boundary: &[usize], stop: &dyn Fn() -> bool) -> R<bool> {
    let count = boundary.len() - 1;
    for i in 0..count {
        check(stop)?;
        for j in i + 2..count {
            if i == 0 && j == count - 1 {
                continue;
            }
            if segments_intersect(
                points[boundary[i]],
                points[boundary[i + 1]],
                points[boundary[j]],
                points[boundary[j + 1]],
            ) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn weight(strain: f64, o: DevelopmentOptions) -> f64 {
    if strain >= 0. {
        o.stretch_weight
    } else {
        o.compression_weight
    }
}

fn energy(points: &[P2], edges: &[Edge], scale: f64, o: DevelopmentOptions) -> f64 {
    edges
        .iter()
        .map(|e| {
            let strain = norm(sub(points[e.a], points[e.b])) / (e.length / scale) - 1.;
            0.5 * weight(strain, o) * strain * strain
        })
        .sum()
}

/// Diagonally preconditioned strain minimization with backtracking. Every
/// accepted step reduces energy and preserves triangle orientation. This is
/// a bounded local solver, not a proof of minimal distortion.
fn approximate(
    surface: &Surface,
    grid: &Grid,
    o: DevelopmentOptions,
    stop: &dyn Fn() -> bool,
) -> R<(Vec<P2>, bool)> {
    let um = (o.u[0] + o.u[1]) * 0.5;
    let vm = (o.v[0] + o.v[1]) * 0.5;
    let width = metric_length(surface, [o.u[0], vm], [o.u[1], vm])?;
    let height = metric_length(surface, [um, o.v[0]], [um, o.v[1]])?;
    let scale = width.max(height);
    let mut points: Vec<P2> = grid
        .uv
        .iter()
        .map(|p| {
            [
                (p[0] - o.u[0]) / (o.u[1] - o.u[0]) * (width / scale),
                (p[1] - o.v[0]) / (o.v[1] - o.v[0]) * (height / scale),
            ]
        })
        .collect();
    let mut diag = vec![0.; points.len()];
    for e in &grid.edges {
        let w = o.stretch_weight.max(o.compression_weight) / (e.length / scale).powi(2);
        diag[e.a] += w;
        diag[e.b] += w;
    }
    if diag.iter().any(|x| !x.is_finite() || *x <= 0.) {
        return Err("展開の数値条件が悪すぎます。領域を分割してください。".into());
    }
    let mut current = energy(&points, &grid.edges, scale, o);
    if !current.is_finite() {
        return Err("展開エネルギーが無効です。".into());
    }
    let mut converged = current <= 1e-20;
    for _ in 0..o.iterations {
        check(stop)?;
        if converged {
            break;
        }
        let mut gradient = vec![[0.; 2]; points.len()];
        for e in &grid.edges {
            let delta = sub(points[e.a], points[e.b]);
            let distance = norm(delta);
            let target = e.length / scale;
            if distance <= 0. || !distance.is_finite() {
                return Err("展開の途中で辺が縮退しました。".into());
            }
            let strain = distance / target - 1.;
            let coefficient = weight(strain, o) * strain / target;
            for (k, component) in delta.into_iter().enumerate() {
                let g = coefficient * (component / distance);
                gradient[e.a][k] += g;
                gradient[e.b][k] -= g;
            }
        }
        let mut step = 1.;
        let mut accepted = false;
        for _ in 0..18 {
            check(stop)?;
            let trial: Vec<P2> = points
                .iter()
                .zip(&gradient)
                .zip(&diag)
                .map(|((p, g), d)| {
                    std::array::from_fn(|k| p[k] - step * (g[k] / d))
                })
                .collect();
            let next = energy(&trial, &grid.edges, scale, o);
            if next.is_finite() && next < current && positive_triangles(&trial, &grid.triangles) {
                // Guard the global disk boundary as well as local triangle flips.
                if simple_boundary(&trial, &grid.boundary, stop)? {
                    converged = current - next <= 1e-10 * current.max(1.);
                    points = trial;
                    current = next;
                    accepted = true;
                    break;
                }
            }
            step *= 0.5;
        }
        if !accepted {
            break;
        }
    }
    // Restore millimetres and a deterministic translation.
    let anchor = points[0];
    for p in &mut points {
        *p = sub(*p, anchor).map(|x| x * scale);
    }
    Ok((points, converged))
}

fn report(grid: &Grid, points: &[P2], stop: &dyn Fn() -> bool) -> R<DistortionReport> {
    let mut max_edge_stretch: f64 = 0.;
    let mut max_edge_compression: f64 = 0.;
    let mut strain2 = 0.;
    for e in &grid.edges {
        check(stop)?;
        let strain = norm(sub(points[e.a], points[e.b])) / e.length - 1.;
        max_edge_stretch = max_edge_stretch.max(strain);
        max_edge_compression = max_edge_compression.max(-strain);
        strain2 += strain * strain;
    }
    let mut flat_triangle_area = 0.;
    let mut max_triangle_area_strain: f64 = 0.;
    for (&[a, b, c], &source) in grid.triangles.iter().zip(&grid.areas) {
        check(stop)?;
        let flat = orient(points[a], points[b], points[c]) * 0.5;
        flat_triangle_area += flat;
        max_triangle_area_strain = max_triangle_area_strain.max((flat / source - 1.).abs());
    }
    let source_area_estimate: f64 = grid.areas.iter().sum();
    let result = DistortionReport {
        source_area_estimate,
        flat_triangle_area,
        relative_area_change: flat_triangle_area / source_area_estimate - 1.,
        max_edge_stretch,
        max_edge_compression,
        rms_edge_strain: (strain2 / grid.edges.len() as f64).sqrt(),
        max_triangle_area_strain,
    };
    if [
        result.source_area_estimate,
        result.flat_triangle_area,
        result.relative_area_change,
        result.max_edge_stretch,
        result.max_edge_compression,
        result.rms_edge_strain,
        result.max_triangle_area_strain,
    ]
    .iter()
    .all(|x| x.is_finite())
    {
        Ok(result)
    } else {
        Err("展開の歪み評価が有限値になりません。".into())
    }
}

/// Develop one regular rectangular source chart. A general trimmed B-rep,
/// an arbitrary mesh atlas or a chart through a pole needs a separate
/// seam/trim topology adapter; never silently discard those features here.
pub fn develop(
    surface: &Surface,
    options: DevelopmentOptions,
    stop: &dyn Fn() -> bool,
) -> R<Development> {
    options.validate()?;
    check(stop)?;
    let analytic = match options.mode {
        DevelopmentMode::Exact => Some(AnalyticDevelopment::from_surface(surface)?),
        DevelopmentMode::Approximate => None,
    };
    let grid = make_grid(surface, options, stop)?;
    let (points, converged) = if let Some(map) = analytic {
        let points = grid
            .uv
            .iter()
            .map(|&uv| {
                check(stop)?;
                map.map(uv)
            })
            .collect::<R<Vec<_>>>()?;
        (points, true)
    } else {
        approximate(surface, &grid, options, stop)?
    };
    if !positive_triangles(&points, &grid.triangles)
        || !simple_boundary(&points, &grid.boundary, stop)?
    {
        return Err("展開図に反転または境界交差があります。領域を分割してください。".into());
    }
    let distortion = report(&grid, &points, stop)?;
    let continuous_area = analytic
        .map(|map| map.area(options.u, options.v))
        .transpose()?;
    let mesh = Mesh {
        vertices: points.iter().map(|&[x, y]| [x, y, 0.]).collect(),
        triangles: grid.triangles.iter().map(|t| t.map(|i| i as u32)).collect(),
    };
    check(stop)?;
    Ok(Development {
        mode: options.mode,
        options,
        analytic,
        mesh,
        boundary: grid.boundary,
        distortion,
        continuous_area,
        converged,
    })
}
