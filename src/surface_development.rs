//! Fabrication-oriented surface development, independent of texture UVs.
//!
//! Analytic maps preserve the continuous first fundamental form. The sampled
//! solver instead minimizes distortion of a cut triangulation, never claiming
//! that a general NURBS or a doubly curved surface is exactly developable.
use crate::surface_kernel::{ExactSurface, Point3, Surface};
use std::f64::consts::TAU;

pub type Uv = [f64; 2];
pub type Point2 = [f64; 2];
type R<T> = Result<T, String>;

fn cancel(stop: &dyn Fn() -> bool) -> R<()> {
    if stop() {
        Err("曲面展開を停止しました。".into())
    } else {
        Ok(())
    }
}

fn dot(a: Point3, b: Point3) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm(a: Point3) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}

fn difference_of_products(a: f64, b: f64, c: f64, d: f64) -> f64 {
    let cd = c * d;
    a.mul_add(b, -cd) + (-c).mul_add(d, cd)
}

fn cross(a: Point3, b: Point3) -> Point3 {
    [
        difference_of_products(a[1], b[2], a[2], b[1]),
        difference_of_products(a[2], b[0], a[0], b[2]),
        difference_of_products(a[0], b[1], a[1], b[0]),
    ]
}

fn sub3(a: Point3, b: Point3) -> Point3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn sub(a: Point2, b: Point2) -> Point2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn length(a: Point2) -> f64 {
    a[0].hypot(a[1])
}

fn orient(a: Point2, b: Point2, c: Point2) -> f64 {
    let ab = sub(b, a);
    let ac = sub(c, a);
    difference_of_products(ab[0], ac[1], ab[1], ac[0])
}

/// Rectangular normalized surface parameter patch. A periodic seam is cut,
/// not welded: opposite edges remain distinct in the developed pattern.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    min: Uv,
    max: Uv,
}

impl Patch {
    pub fn new(min: Uv, max: Uv) -> R<Self> {
        if (0..2).any(|i| {
            !(0.0..=1.0).contains(&min[i]) || !(0.0..=1.0).contains(&max[i]) || max[i] <= min[i]
        }) {
            return Err("展開のUV範囲が無効です。".into());
        }
        Ok(Self { min, max })
    }

    pub fn full() -> Self {
        Self {
            min: [0., 0.],
            max: [1., 1.],
        }
    }

    fn span(self) -> Uv {
        sub(self.max, self.min)
    }

    fn at(self, t: Uv) -> Uv {
        std::array::from_fn(|i| {
            if t[i] == 1. {
                self.max[i]
            } else {
                self.min[i] + self.span()[i] * t[i]
            }
        })
    }

    fn local(self, uv: Uv) -> R<Uv> {
        if (0..2).any(|i| !(self.min[i]..=self.max[i]).contains(&uv[i])) {
            return Err("マーキング点が展開パッチの外です。".into());
        }
        Ok(std::array::from_fn(|i| {
            (uv[i] - self.min[i]) / self.span()[i]
        }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AnalyticMap {
    Plane { u: Point2, v: Point2 },
    Frustum { r0: f64, r1: f64, slant: f64 },
}

/// An analytic isometry (up to floating-point rounding), not a flattened mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct AnalyticDevelopment {
    patch: Patch,
    map: AnalyticMap,
    area: f64,
}

impl AnalyticDevelopment {
    /// Analytic continuous area, equal in 3D and 2D. The sampled outline's
    /// polygonal area is not this exact area.
    pub fn area(&self) -> f64 {
        self.area
    }

    /// Map a point already located in surface UV. Seam sides are explicit.
    pub fn point(&self, uv: Uv) -> R<Point2> {
        self.patch.local(uv)?;
        let [u, v] = sub(uv, self.patch.min);
        let p = match self.map {
            AnalyticMap::Plane { u: a, v: b } => [a[0] * u + b[0] * v, a[1] * u + b[1] * v],
            AnalyticMap::Frustum { r0, r1, slant } => {
                let dr = r1 - r0;
                let r = (1. - uv[1]) * r0 + uv[1] * r1;
                let phi = TAU * u * (dr.abs() / slant);
                // Avoid enormous cone-apex coordinates and cancellation as
                // dr tends to zero: R*phi = r*TAU*u.
                let arc = r * TAU * u;
                let sinc = if phi == 0. { 1. } else { phi.sin() / phi };
                let half = phi / 2.;
                let half_sinc = if half == 0. { 1. } else { half.sin() / half };
                let cosc = half.sin() * half_sinc;
                [arc * sinc, slant * v - dr.signum() * arc * cosc]
            }
        };
        if p.iter().all(|x| x.is_finite()) {
            Ok(p)
        } else {
            Err("解析展開の座標が有限値ではありません。".into())
        }
    }

    /// Transfer UV curve samples; this is not a fitted exact 2D spline.
    pub fn map_samples(&self, uv: &[Uv], stop: &dyn Fn() -> bool) -> R<Vec<Point2>> {
        transfer(uv, stop, |p| self.point(p))
    }

    /// Four sampled sides, ordered counterclockwise, with first point repeated.
    pub fn boundary(&self, segments: usize, stop: &dyn Fn() -> bool) -> R<Vec<Point2>> {
        if !(1..=4096).contains(&segments) {
            return Err("境界の分割数は1〜4096です。".into());
        }
        let mut outline = self.map_samples(&boundary_uv(self.patch, segments, segments), stop)?;
        // A true cone's apex collapses an entire UV side to one point.
        outline.dedup();
        if outline.first() != outline.last()
            && let Some(&first) = outline.first()
        {
            outline.push(first);
        }
        Ok(outline)
    }
}

/// Strict analytic mode: unsupported surfaces return an error, not a silent
/// approximation. Positive-radius frusta include cylinders and cut cones.
pub fn unroll(surface: &Surface, patch: Patch, stop: &dyn Fn() -> bool) -> R<AnalyticDevelopment> {
    cancel(stop)?;
    let [du, dv] = patch.span();
    let (map, area) = match surface.exact_form()? {
        ExactSurface::Plane { u, v, .. } => {
            let a = norm(u);
            let jac = norm(cross(u, v));
            (
                AnalyticMap::Plane {
                    u: [a, 0.],
                    v: [dot(u.map(|x| x / a), v), jac / a],
                },
                jac * du * dv,
            )
        }
        ExactSurface::Frustum { r0, r1, h } => {
            return unroll_frustum(r0, r1, h, patch, stop);
        }
        _ => {
            return Err(
                "厳密展開は解析平面・円筒・円錐台のみ対応します。近似展開を明示的に選択してください。"
                    .into(),
            );
        }
    };
    if !area.is_finite() || area <= 0. {
        return Err("展開パッチの面積が無効です。".into());
    }
    Ok(AnalyticDevelopment { patch, map, area })
}

/// Analytic cylinder, truncated cone or true cone. A zero radius is
/// permitted at exactly one end, unlike the current Surface constructor.
/// The axis is Z and U is azimuth / 2π, matching Surface::frustum.
pub fn unroll_frustum(
    r0: f64,
    r1: f64,
    height: f64,
    patch: Patch,
    stop: &dyn Fn() -> bool,
) -> R<AnalyticDevelopment> {
    cancel(stop)?;
    if ![r0, r1]
        .iter()
        .all(|r| *r == 0. || (0.001..=1e6).contains(r))
        || r0.max(r1) == 0.
        || !(0.001..=1e6).contains(&height)
    {
        return Err("円錐・円筒の半径または高さが範囲外です。".into());
    }
    let [du, dv] = patch.span();
    let dr = r1 - r0;
    let slant = dr.hypot(height);
    if du * (dr.abs() / slant) >= 1. {
        return Err("円錐台の展開シームを数値的に分離できません。U範囲を分割してください。".into());
    }
    let middle = patch.min[1] + dv / 2.;
    let radius = (1. - middle) * r0 + middle * r1;
    let area = TAU * du * radius * slant * dv;
    if !area.is_finite() || area <= 0. {
        return Err("展開パッチの面積が無効です。".into());
    }
    Ok(AnalyticDevelopment {
        patch,
        map: AnalyticMap::Frustum { r0, r1, slant },
        area,
    })
}

fn transfer(uv: &[Uv], stop: &dyn Fn() -> bool, map: impl Fn(Uv) -> R<Point2>) -> R<Vec<Point2>> {
    if uv.len() > 100_000 {
        return Err("転写点は100000点までです。".into());
    }
    cancel(stop)?;
    let mut result = Vec::with_capacity(uv.len());
    for &p in uv {
        cancel(stop)?;
        result.push(map(p)?);
    }
    Ok(result)
}

fn boundary_uv(patch: Patch, nu: usize, nv: usize) -> Vec<Uv> {
    let mut uv = Vec::with_capacity(2 * (nu + nv) + 1);
    for i in 0..nu {
        uv.push(patch.at([i as f64 / nu as f64, 0.]));
    }
    for j in 0..nv {
        uv.push(patch.at([1., j as f64 / nv as f64]));
    }
    for i in (1..=nu).rev() {
        uv.push(patch.at([i as f64 / nu as f64, 1.]));
    }
    for j in (1..=nv).rev() {
        uv.push(patch.at([0., j as f64 / nv as f64]));
    }
    uv.push(patch.min);
    uv
}

/// Bounds keep optimization work deterministic. Weights are relative penalties,
/// not material coefficients. Positive strain means the 2D pattern is larger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ApproximationOptions {
    pub divisions: [usize; 2],
    pub iterations: usize,
    pub boundary_weight: f64,
    pub area_weight: f64,
}

impl Default for ApproximationOptions {
    fn default() -> Self {
        Self {
            divisions: [24, 24],
            iterations: 80,
            boundary_weight: 4.,
            area_weight: 1.,
        }
    }
}

impl ApproximationOptions {
    fn validate(self) -> R<()> {
        if self.divisions.iter().any(|n| !(2..=64).contains(n))
            || self.iterations > 200
            || !(1.0..=100.0).contains(&self.boundary_weight)
            || !(0.0..=10.0).contains(&self.area_weight)
        {
            Err("近似展開の分割数・反復回数・重みが範囲外です。".into())
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Termination {
    SmallImprovement,
    LineSearchStalled,
    IterationLimit,
}

/// Relative changes are flat / source - 1, measured on the sampled mesh.
/// A positive value denotes expansion during flattening, not during forming.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeStrain {
    pub vertices: [usize; 2],
    pub relative_change: f64,
    pub boundary: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Distortion {
    pub source_mesh_area: f64,
    pub flat_mesh_area: f64,
    pub relative_area_change: f64,
    pub min_edge_strain: f64,
    pub max_edge_strain: f64,
    pub rms_edge_strain: f64,
    pub max_abs_boundary_strain: f64,
    pub max_abs_triangle_area_strain: f64,
    /// The unique mesh edges and their signed relative length changes.
    pub edge_strains: Vec<EdgeStrain>,
    /// Same order as the output triangles.
    pub triangle_area_strains: Vec<f64>,
    pub initial_energy: f64,
    pub final_energy: f64,
    pub iterations: usize,
    pub termination: Termination,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ApproximateDevelopment {
    patch: Patch,
    divisions: [usize; 2],
    vertices: Vec<Point2>,
    triangles: Vec<[usize; 3]>,
    distortion: Distortion,
}

impl ApproximateDevelopment {
    pub fn vertices(&self) -> &[Point2] {
        &self.vertices
    }

    pub fn triangles(&self) -> &[[usize; 3]] {
        &self.triangles
    }

    pub fn distortion(&self) -> &Distortion {
        &self.distortion
    }

    /// Transfer by the same piecewise affine triangular map as the result.
    /// Input is UV, not a 3D point requiring ambiguous closest-point search.
    pub fn point(&self, uv: Uv) -> R<Point2> {
        let t = self.patch.local(uv)?;
        let [nu, nv] = self.divisions;
        let x = t[0] * nu as f64;
        let y = t[1] * nv as f64;
        let i = (x.floor() as usize).min(nu - 1);
        let j = (y.floor() as usize).min(nv - 1);
        let s = (x - i as f64).clamp(0., 1.);
        let t = (y - j as f64).clamp(0., 1.);
        let a = j * (nu + 1) + i;
        let b = a + 1;
        let d = a + nu + 1;
        let c = d + 1;
        let (indices, weights) = if s >= t {
            ([a, b, c], [1. - s, s - t, t])
        } else {
            ([a, c, d], [1. - t, s, t - s])
        };
        Ok(std::array::from_fn(|k| {
            indices
                .iter()
                .zip(weights)
                .map(|(&index, w)| self.vertices[index][k] * w)
                .sum()
        }))
    }

    pub fn map_samples(&self, uv: &[Uv], stop: &dyn Fn() -> bool) -> R<Vec<Point2>> {
        transfer(uv, stop, |p| self.point(p))
    }

    pub fn boundary(&self, stop: &dyn Fn() -> bool) -> R<Vec<Point2>> {
        self.map_samples(
            &boundary_uv(self.patch, self.divisions[0], self.divisions[1]),
            stop,
        )
    }
}

#[derive(Clone, Copy)]
struct Edge {
    a: usize,
    b: usize,
    rest: f64,
    weight: f64,
    boundary: bool,
}

#[derive(Clone, Copy)]
struct Triangle {
    indices: [usize; 3],
    double_area: f64,
}

fn edge(
    source: &[Point3],
    a: usize,
    b: usize,
    boundary: bool,
    options: ApproximationOptions,
) -> R<Edge> {
    let rest = norm(sub3(source[b], source[a]));
    if !rest.is_finite() || rest <= 0. || !rest.recip().powi(2).is_finite() {
        return Err("退化した辺があります。特異点を避けてパッチを分割してください。".into());
    }
    Ok(Edge {
        a,
        b,
        rest,
        weight: if boundary {
            options.boundary_weight
        } else {
            1.
        },
        boundary,
    })
}

fn triangle(source: &[Point3], indices: [usize; 3]) -> R<Triangle> {
    let [a, b, c] = indices.map(|i| source[i]);
    let ab = sub3(b, a);
    let ac = sub3(c, a);
    let double_area = norm(cross(ab, ac));
    if !double_area.is_finite() || double_area <= 1e-10 * norm(ab) * norm(ac) || double_area <= 0. {
        return Err("退化した三角形があります。UV特異点を避けてください。".into());
    }
    Ok(Triangle {
        indices,
        double_area,
    })
}

/// Relative squared length and signed area residuals. Reject inverted faces
/// before considering the objective, including when area_weight is zero.
fn objective(
    points: &[Point2],
    edges: &[Edge],
    triangles: &[Triangle],
    area_weight: f64,
    mut gradient: Option<&mut [Point2]>,
) -> Option<f64> {
    let mut energy = 0.;
    for e in edges {
        let delta = sub(points[e.a], points[e.b]);
        let len = length(delta);
        if !len.is_finite() || len <= 0. {
            return None;
        }
        let strain = len / e.rest - 1.;
        energy += 0.5 * e.weight * strain * strain;
        if let Some(g) = gradient.as_deref_mut() {
            let factor = e.weight * strain / e.rest;
            for (k, d) in delta.into_iter().enumerate() {
                let value = factor * (d / len);
                g[e.a][k] += value;
                g[e.b][k] -= value;
            }
        }
    }
    for t in triangles {
        let [a, b, c] = t.indices.map(|i| points[i]);
        let ratio = orient(a, b, c) / t.double_area;
        if !ratio.is_finite() || ratio <= 1e-8 {
            return None;
        }
        let strain = ratio - 1.;
        energy += 0.5 * area_weight * strain * strain;
        if let Some(g) = gradient.as_deref_mut() {
            let factor = area_weight * strain / t.double_area;
            let derivatives = [
                [b[1] - c[1], c[0] - b[0]],
                [c[1] - a[1], a[0] - c[0]],
                [a[1] - b[1], b[0] - a[0]],
            ];
            for (index, derivative) in t.indices.into_iter().zip(derivatives) {
                for (k, d) in derivative.into_iter().enumerate() {
                    g[index][k] += factor * d;
                }
            }
        }
    }
    energy.is_finite().then_some(energy)
}

fn on_segment(a: Point2, b: Point2, p: Point2) -> bool {
    (0..2).all(|k| (a[k].min(b[k])..=a[k].max(b[k])).contains(&p[k]))
}

fn intersects(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let o = [
        orient(a, b, c),
        orient(a, b, d),
        orient(c, d, a),
        orient(c, d, b),
    ];
    if (o[0] > 0. && o[1] < 0. || o[0] < 0. && o[1] > 0.)
        && (o[2] > 0. && o[3] < 0. || o[2] < 0. && o[3] > 0.)
    {
        return true;
    }
    o[0] == 0. && on_segment(a, b, c)
        || o[1] == 0. && on_segment(a, b, d)
        || o[2] == 0. && on_segment(c, d, a)
        || o[3] == 0. && on_segment(c, d, b)
}

fn simple_boundary(points: &[Point2], nu: usize, nv: usize) -> bool {
    let stride = nu + 1;
    let mut ids = Vec::with_capacity(2 * (nu + nv));
    ids.extend(0..nu);
    ids.extend((0..nv).map(|j| j * stride + nu));
    ids.extend((1..=nu).rev().map(|i| nv * stride + i));
    ids.extend((1..=nv).rev().map(|j| j * stride));
    let n = ids.len();
    for i in 0..n {
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if intersects(
                points[ids[i]],
                points[ids[(i + 1) % n]],
                points[ids[j]],
                points[ids[(j + 1) % n]],
            ) {
                return false;
            }
        }
    }
    true
}

fn optimize(
    points: &mut Vec<Point2>,
    edges: &[Edge],
    triangles: &[Triangle],
    options: ApproximationOptions,
    stop: &dyn Fn() -> bool,
) -> R<(f64, f64, usize, Termination)> {
    let initial = objective(points, edges, triangles, options.area_weight, None)
        .ok_or("初期展開の歪みが無効です。")?;
    let mut current = initial;
    let mut scale = vec![0.; points.len()];
    for e in edges {
        let w = e.weight / e.rest.powi(2);
        scale[e.a] += w;
        scale[e.b] += w;
    }
    if scale.iter().any(|x| !x.is_finite() || *x <= 0.) {
        return Err("近似展開の数値条件が悪すぎます。".into());
    }
    let mut gradient = vec![[0.; 2]; points.len()];
    let mut trial = points.clone();
    let mut count = 0;
    let mut termination = Termination::IterationLimit;
    for _ in 0..options.iterations {
        cancel(stop)?;
        gradient.fill([0.; 2]);
        objective(
            points,
            edges,
            triangles,
            options.area_weight,
            Some(&mut gradient),
        )
        .ok_or("近似展開の歪みが無効です。")?;
        let mut step = 0.5;
        let mut accepted = None;
        for _ in 0..24 {
            cancel(stop)?;
            for (((next, p), g), s) in trial
                .iter_mut()
                .zip(points.iter())
                .zip(&gradient)
                .zip(&scale)
            {
                *next = std::array::from_fn(|k| p[k] - step * g[k] / s);
            }
            if let Some(candidate) = objective(&trial, edges, triangles, options.area_weight, None)
                && candidate < current
                && simple_boundary(&trial, options.divisions[0], options.divisions[1])
            {
                accepted = Some(candidate);
                break;
            }
            step *= 0.5;
        }
        let Some(next) = accepted else {
            termination = if current <= 1e-20 {
                Termination::SmallImprovement
            } else {
                Termination::LineSearchStalled
            };
            break;
        };
        std::mem::swap(points, &mut trial);
        count += 1;
        let improvement = current - next;
        current = next;
        if improvement <= 1e-10 * current.max(1e-12) {
            termination = Termination::SmallImprovement;
            break;
        }
    }
    Ok((initial, current, count, termination))
}

fn report(
    points: &[Point2],
    edges: &[Edge],
    triangles: &[Triangle],
    optimization: (f64, f64, usize, Termination),
) -> R<Distortion> {
    let (initial_energy, final_energy, iterations, termination) = optimization;
    let mut min_edge_strain = f64::INFINITY;
    let mut max_edge_strain = f64::NEG_INFINITY;
    let mut squared = 0.;
    let mut edge_strains = Vec::with_capacity(edges.len());
    let mut max_abs_boundary_strain: f64 = 0.;
    for e in edges {
        let strain = length(sub(points[e.b], points[e.a])) / e.rest - 1.;
        min_edge_strain = min_edge_strain.min(strain);
        max_edge_strain = max_edge_strain.max(strain);
        squared += strain * strain;
        edge_strains.push(EdgeStrain {
            vertices: [e.a, e.b],
            relative_change: strain,
            boundary: e.boundary,
        });
        if e.boundary {
            max_abs_boundary_strain = max_abs_boundary_strain.max(strain.abs());
        }
    }
    let mut source_mesh_area = 0.;
    let mut flat_mesh_area = 0.;
    let mut max_abs_triangle_area_strain: f64 = 0.;
    let mut triangle_area_strains = Vec::with_capacity(triangles.len());
    for t in triangles {
        let [a, b, c] = t.indices.map(|i| points[i]);
        let flat = orient(a, b, c);
        let strain = flat / t.double_area - 1.;
        source_mesh_area += t.double_area / 2.;
        flat_mesh_area += flat / 2.;
        max_abs_triangle_area_strain = max_abs_triangle_area_strain.max(strain.abs());
        triangle_area_strains.push(strain);
    }
    let relative_area_change = flat_mesh_area / source_mesh_area - 1.;
    let rms_edge_strain = (squared / edges.len() as f64).sqrt();
    if ![
        source_mesh_area,
        flat_mesh_area,
        relative_area_change,
        rms_edge_strain,
        min_edge_strain,
        max_edge_strain,
        max_abs_boundary_strain,
        max_abs_triangle_area_strain,
    ]
    .iter()
    .all(|x| x.is_finite())
        || source_mesh_area <= 0.
        || flat_mesh_area <= 0.
    {
        return Err("近似展開の歪みを評価できません。".into());
    }
    Ok(Distortion {
        source_mesh_area,
        flat_mesh_area,
        relative_area_change,
        min_edge_strain,
        max_edge_strain,
        rms_edge_strain,
        max_abs_boundary_strain,
        max_abs_triangle_area_strain,
        edge_strains,
        triangle_area_strains,
        initial_energy,
        final_energy,
        iterations,
        termination,
    })
}

/// Approximate development of a regular rectangular surface patch. Closed
/// surfaces must be cut at seams; patches containing singular poles are
/// rejected. All output lengths are in source model units.
pub fn approximate(
    surface: &Surface,
    patch: Patch,
    options: ApproximationOptions,
    stop: &dyn Fn() -> bool,
) -> R<ApproximateDevelopment> {
    options.validate()?;
    cancel(stop)?;
    let [nu, nv] = options.divisions;
    let stride = nu + 1;
    let mut source = Vec::with_capacity(stride * (nv + 1));
    for j in 0..=nv {
        cancel(stop)?;
        for i in 0..=nu {
            let uv = patch.at([i as f64 / nu as f64, j as f64 / nv as f64]);
            let sample = surface.evaluate(uv[0], uv[1])?;
            sample.normal()?;
            source.push(sample.point);
        }
    }
    let mut edges = Vec::with_capacity(3 * nu * nv + nu + nv);
    let mut triangles = Vec::with_capacity(2 * nu * nv);
    let mut sum_u = 0.;
    let mut sum_v = 0.;
    for j in 0..=nv {
        cancel(stop)?;
        for i in 0..=nu {
            let a = j * stride + i;
            if i < nu {
                let e = edge(&source, a, a + 1, j == 0 || j == nv, options)?;
                sum_u += e.rest;
                edges.push(e);
            }
            if j < nv {
                let e = edge(&source, a, a + stride, i == 0 || i == nu, options)?;
                sum_v += e.rest;
                edges.push(e);
            }
            if i < nu && j < nv {
                let c = a + stride + 1;
                edges.push(edge(&source, a, c, false, options)?);
                triangles.push(triangle(&source, [a, a + 1, c])?);
                triangles.push(triangle(&source, [a, c, a + stride])?);
            }
        }
    }
    let step_u = sum_u / (nu * (nv + 1)) as f64;
    let step_v = sum_v / (nv * (nu + 1)) as f64;
    let mut vertices: Vec<_> = (0..=nv)
        .flat_map(|j| (0..=nu).map(move |i| [i as f64 * step_u, j as f64 * step_v]))
        .collect();
    let optimization = optimize(&mut vertices, &edges, &triangles, options, stop)?;
    cancel(stop)?;
    if !simple_boundary(&vertices, nu, nv) {
        return Err("展開境界が自己交差しています。".into());
    }
    let distortion = report(&vertices, &edges, &triangles, optimization)?;
    Ok(ApproximateDevelopment {
        patch,
        divisions: options.divisions,
        vertices,
        triangles: triangles.iter().map(|t| t.indices).collect(),
        distortion,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface_kernel::PlaneSurface;
    use std::f64::consts::PI;

    fn close(a: f64, b: f64, relative: f64) {
        assert!((a - b).abs() <= relative * b.abs().max(1.), "{a} != {b}");
    }

    #[test]
    fn skew_plane_preserves_distances_and_area() {
        let s = Surface::from_plane(
            PlaneSurface::new([1e8, -2e8, 5.], [3., 4., 0.], [0., 2., 6.]).unwrap(),
        );
        let d = unroll(&s, Patch::full(), &|| false).unwrap();
        close(d.area(), 936_f64.sqrt(), 1e-14);
        let a = d.point([0., 0.]).unwrap();
        let b = d.point([1., 1.]).unwrap();
        close(length(sub(b, a)), 81_f64.sqrt(), 1e-14);
    }

    #[test]
    fn cylinder_has_correct_seam_and_marker() {
        let s = Surface::frustum(3., 3., 7.).unwrap();
        let d = unroll(&s, Patch::full(), &|| false).unwrap();
        close(d.area(), 42. * PI, 1e-14);
        assert_eq!(d.point([0., 0.]).unwrap(), [0., 0.]);
        close(d.point([1., 0.]).unwrap()[0], 6. * PI, 1e-14);
        let p = d.point([0.25, 0.75]).unwrap();
        close(p[0], 1.5 * PI, 1e-14);
        close(p[1], 5.25, 1e-14);
        let boundary = d.boundary(16, &|| false).unwrap();
        assert_eq!(boundary.first(), boundary.last());
    }

    #[test]
    fn cone_sector_and_near_cylinder_preserve_metric() {
        for (r0, r1, h) in [(2., 5., 4.), (5., 2., 4.), (5., 5. + 1e-10, 4.)] {
            let s = Surface::frustum(r0, r1, h).unwrap();
            let d = unroll(&s, Patch::full(), &|| false).unwrap();
            let slant = (r1 - r0).hypot(h);
            close(d.area(), PI * (r0 + r1) * slant, 1e-13);
            close(
                length(sub(
                    d.point([0.3, 1.]).unwrap(),
                    d.point([0.3, 0.]).unwrap(),
                )),
                slant,
                1e-12,
            );
            let uv = [0.4, 0.6];
            let delta = 1e-5;
            let x = sub(
                d.point([uv[0] + delta, uv[1]]).unwrap(),
                d.point([uv[0] - delta, uv[1]]).unwrap(),
            )
            .map(|a| a / (2. * delta));
            let y = sub(
                d.point([uv[0], uv[1] + delta]).unwrap(),
                d.point([uv[0], uv[1] - delta]).unwrap(),
            )
            .map(|a| a / (2. * delta));
            close(length(x), TAU * (r0 + (r1 - r0) * uv[1]), 1e-8);
            close(length(y), slant, 1e-8);
            close(x[0] * y[0] + x[1] * y[1], 0., 1e-7);
        }
    }

    #[test]
    fn sampled_cone_outline_converges_to_independent_analytic_area() {
        let d = unroll_frustum(2., 5., 4., Patch::full(), &|| false).unwrap();
        let expected = PI * 7. * 5.;
        let error = |n| {
            let boundary = d.boundary(n, &|| false).unwrap();
            let signed_area: f64 = boundary
                .windows(2)
                .map(|p| p[0][0] * p[1][1] - p[0][1] * p[1][0])
                .sum::<f64>()
                / 2.;
            assert!(signed_area > 0.);
            (signed_area / expected - 1.).abs()
        };
        let coarse = error(64);
        let fine = error(4096);
        assert!(fine < coarse / 100.);
        assert!(fine < 3e-7);
    }

    #[test]
    fn true_cone_has_one_apex_and_correct_sector_area() {
        for (r0, r1, apex_v) in [(0., 3., 0.), (3., 0., 1.)] {
            let d = unroll_frustum(r0, r1, 4., Patch::full(), &|| false).unwrap();
            close(d.area(), 15. * PI, 1e-14);
            let apex = d.point([0., apex_v]).unwrap();
            assert_eq!(apex, d.point([0.6, apex_v]).unwrap());
            let base = d.point([0.3, 1. - apex_v]).unwrap();
            close(length(sub(base, apex)), 5., 1e-13);
            let outline = d.boundary(32, &|| false).unwrap();
            assert_eq!(outline.first(), outline.last());
            assert!(outline.windows(2).all(|w| w[0] != w[1]));
        }
        assert!(unroll_frustum(0., 0., 4., Patch::full(), &|| false).is_err());
    }

    #[test]
    fn subpatch_preserves_area_and_rejects_outside_marks() {
        let s = Surface::frustum(2., 5., 4.).unwrap();
        let patch = Patch::new([0.25, 0.2], [0.75, 0.8]).unwrap();
        let d = unroll(&s, patch, &|| false).unwrap();
        close(d.area(), TAU * 0.5 * 3.5 * 5. * 0.6, 1e-14);
        assert_eq!(d.point([0.25, 0.2]).unwrap(), [0., 0.]);
        assert!(d.point([0.1, 0.5]).is_err());
    }

    #[test]
    fn plane_mesh_has_negligible_strain() {
        let s = Surface::plane(4., 9.).unwrap();
        let d = approximate(&s, Patch::full(), ApproximationOptions::default(), &|| {
            false
        })
        .unwrap();
        close(d.distortion().source_mesh_area, 36., 1e-12);
        close(d.distortion().flat_mesh_area, 36., 1e-12);
        assert!(d.distortion().rms_edge_strain < 1e-12);
        let mark = d.point([0.25, 0.75]).unwrap();
        close(mark[0], 1., 1e-12);
        close(mark[1], 6.75, 1e-12);
    }

    #[test]
    fn sphere_is_never_strict_and_approximation_reports_strain() {
        let s = Surface::sphere(3.).unwrap();
        let patch = Patch::new([0.1, 0.2], [0.8, 0.8]).unwrap();
        assert!(unroll(&s, patch, &|| false).is_err());
        let options = ApproximationOptions {
            divisions: [12, 12],
            ..Default::default()
        };
        let d = approximate(&s, patch, options, &|| false).unwrap();
        let r = d.distortion();
        assert!(r.rms_edge_strain > 1e-3);
        assert!(r.final_energy < 0.5 * r.initial_energy);
        let continuous_area = TAU * 0.7 * 9. * 2. * (0.3 * PI).sin();
        assert!((r.source_mesh_area / continuous_area - 1.).abs() < 0.03);
        assert!(r.relative_area_change.abs() < 0.15);
        assert_eq!(r.edge_strains.len(), 3 * 12 * 12 + 24);
        assert!(r.triangle_area_strains.iter().all(|x| *x > -1.));
        let b = d.boundary(&|| false).unwrap();
        assert_eq!(b.first(), b.last());
        assert!(simple_boundary(d.vertices(), 12, 12));
        let mark = d.point(patch.at([0.5, 0.5])).unwrap();
        let grid_mark = d.vertices()[6 * 13 + 6];
        close(length(sub(mark, grid_mark)), 0., 1e-12);
        assert!(approximate(&s, Patch::full(), options, &|| false).is_err());
    }

    #[test]
    fn torus_patch_and_nurbs_saddle_are_not_exact() {
        let torus = Surface::torus(5., 2.).unwrap();
        let patch = Patch::new([0.1, 0.1], [0.7, 0.8]).unwrap();
        let options = ApproximationOptions {
            divisions: [12, 12],
            iterations: 30,
            ..Default::default()
        };
        let saddle = Surface::nurbs(
            crate::surface_kernel::NurbsSurface::bilinear(
                [0., 0., 1.],
                [0., 4., -1.],
                [4., 0., -1.],
                [4., 4., 1.],
            )
            .unwrap(),
        );
        for surface in [torus, saddle] {
            assert!(unroll(&surface, patch, &|| false).is_err());
            let d = approximate(&surface, patch, options, &|| false).unwrap();
            let r = d.distortion();
            assert!(r.final_energy <= r.initial_energy);
            assert!(r.rms_edge_strain > 1e-5);
            assert!(r.triangle_area_strains.iter().all(|x| *x > -1.));
            assert!(simple_boundary(d.vertices(), 12, 12));
        }
    }

    #[test]
    fn objective_gradient_matches_independent_finite_differences() {
        let points = [[0., 0.], [2., 0.2], [0.3, 1.5]];
        let edges = [
            Edge {
                a: 0,
                b: 1,
                rest: 1.8,
                weight: 3.,
                boundary: true,
            },
            Edge {
                a: 1,
                b: 2,
                rest: 2.,
                weight: 1.,
                boundary: false,
            },
            Edge {
                a: 2,
                b: 0,
                rest: 1.2,
                weight: 1.,
                boundary: false,
            },
        ];
        let triangles = [Triangle {
            indices: [0, 1, 2],
            double_area: 2.1,
        }];
        let mut gradient = [[0.; 2]; 3];
        objective(&points, &edges, &triangles, 1.3, Some(&mut gradient)).unwrap();
        let h = 1e-6;
        for i in 0..3 {
            for k in 0..2 {
                let mut plus = points;
                let mut minus = points;
                plus[i][k] += h;
                minus[i][k] -= h;
                let a = objective(&plus, &edges, &triangles, 1.3, None).unwrap();
                let b = objective(&minus, &edges, &triangles, 1.3, None).unwrap();
                close(gradient[i][k], (a - b) / (2. * h), 1e-7);
            }
        }
        let inverted = [points[0], points[2], points[1]];
        assert!(objective(&inverted, &edges, &triangles, 0., None).is_none());
    }

    #[test]
    fn invalid_bounds_and_cancellation_are_errors() {
        let s = Surface::plane(3., 4.).unwrap();
        assert!(Patch::new([f64::NAN, 0.], [1., 1.]).is_err());
        assert!(unroll(&s, Patch::full(), &|| true).is_err());
        assert!(approximate(&s, Patch::full(), ApproximationOptions::default(), &|| true).is_err());
        let options = ApproximationOptions {
            divisions: [usize::MAX, 2],
            ..Default::default()
        };
        assert!(approximate(&s, Patch::full(), options, &|| false).is_err());
    }
}
