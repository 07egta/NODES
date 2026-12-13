//! CPU-only approximate ShrinkWrap using a bounded voxel distance field.
//! The existing marching-tetrahedra kernel is unchanged.
use crate::engine::{cancelled, cross, finite_point, length, sub};
use crate::mesh_fabrication::audit;
use crate::mesh_tools::{closest_on_triangle, raw_check};
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use solidcraft_geom::{Aabb3, Bvh, Vec3};
use std::cell::Cell;

type P = [f64; 3];
const MAX_INPUT: usize = 500_000;
const MAX_WORK: usize = 120_000_000;
const SAMPLE_LIMIT: usize = 2_048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cavities {
    /// Fill all air regions disconnected from the exterior.
    Fill,
    /// Keep cavities inferred by parity of each closed input mesh. No point
    /// clouds or open/non-manifold meshes are admitted in this mode.
    Preserve,
}

#[derive(Clone, Copy, Debug)]
pub struct WrapOptions {
    /// Number of cells along the padded cube (16..=64).
    pub resolution: usize,
    /// Approximate morphological closing radius, in model units.
    pub closing_radius: f64,
    /// Signed offset, positive outward, after closing.
    pub offset: f64,
    /// Additional support radius around every point-cloud sample.
    pub point_radius: f64,
    pub cavities: Cavities,
    /// Reject when either directed *sampled* deviation exceeds this limit.
    /// This is not a certified Hausdorff-distance bound.
    pub max_sample_deviation: Option<f64>,
}

impl Default for WrapOptions {
    fn default() -> Self {
        Self {
            resolution: 48,
            closing_radius: 0.,
            offset: 0.,
            point_radius: 0.,
            cavities: Cavities::Fill,
            max_sample_deviation: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SampleDeviation {
    pub count: usize,
    pub rms: f64,
    pub max: f64,
}

#[derive(Debug)]
pub struct WrapResult {
    pub mesh: Mesh,
    /// Actual voxel spacing in model units, including padding.
    pub voxel_size: f64,
    pub skipped_degenerate_triangles: usize,
    pub filled_air_regions: usize,
    pub preserved_air_regions: usize,
    pub source_to_wrap: SampleDeviation,
    pub wrap_to_source: SampleDeviation,
}

#[derive(Clone, Copy)]
enum Primitive {
    Triangle([P; 3]),
    Point(P),
}

impl Primitive {
    fn bounds(self) -> Aabb3 {
        match self {
            Self::Triangle(t) => t.into_iter().map(Vec3::from).collect(),
            Self::Point(p) => {
                let p = Vec3::from(p);
                Aabb3 { min: p, max: p }
            }
        }
    }

    fn distance2(self, p: P) -> f64 {
        let q = match self {
            Self::Triangle([a, b, c]) => closest_on_triangle(p, a, b, c),
            Self::Point(q) => q,
        };
        sub(p, q).into_iter().map(|d| d * d).sum()
    }

    fn samples(self) -> ([P; 4], usize) {
        match self {
            Self::Triangle([a, b, c]) => (
                [a, b, c, std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.)],
                4,
            ),
            Self::Point(p) => ([p; 4], 1),
        }
    }
}

struct Work<'a> {
    used: Cell<usize>,
    stopped: Cell<bool>,
    stop: &'a dyn Fn() -> bool,
}

impl Work<'_> {
    fn charge(&self, count: usize) -> bool {
        let old = self.used.get();
        let next = old.saturating_add(count);
        self.used.set(next);
        if next > MAX_WORK || (old / 1024 != next / 1024 && (self.stop)()) {
            self.stopped.set(true);
        }
        !self.stopped.get()
    }

    fn check(&self) -> Result<(), String> {
        cancelled(self.stop)?;
        if self.stopped.get() {
            return Err(
                "ShrinkWrap の距離評価上限を超えました。入力を減らすか分解能を下げてください。"
                    .into(),
            );
        }
        Ok(())
    }
}

struct Source {
    primitives: Vec<Primitive>,
    index: Bvh,
}

impl Source {
    fn new(primitives: Vec<Primitive>, work: &Work<'_>) -> Result<Self, String> {
        work.check()?;
        let boxes: Vec<_> = primitives.iter().map(|p| p.bounds()).collect();
        let index = Bvh::new(&boxes);
        work.check()?;
        Ok(Self { primitives, index })
    }

    /// Exact nearest distance within the supplied bound, or the bound if no
    /// closer primitive exists. The common BVH is read-only and unmodified.
    fn distance2(&self, p: P, bound: f64, work: &Work<'_>) -> Result<f64, String> {
        let best = Cell::new(bound);
        self.index.visit(
            |b| {
                if !work.charge(1) {
                    return false;
                }
                let lo = [b.min.x, b.min.y, b.min.z];
                let hi = [b.max.x, b.max.y, b.max.z];
                let d: f64 = (0..3)
                    .map(|i| {
                        let x = (lo[i] - p[i]).max(p[i] - hi[i]).max(0.);
                        x * x
                    })
                    .sum();
                d < best.get()
            },
            |i| {
                if work.charge(1) {
                    best.set(best.get().min(self.primitives[i as usize].distance2(p)));
                }
            },
        );
        work.check()?;
        Ok(best.get())
    }
}

struct Grid {
    side: usize,
    pitch: f64,
}

impl Grid {
    fn len(&self) -> usize {
        self.side.pow(3)
    }

    fn coord(&self, i: usize) -> [usize; 3] {
        [
            i % self.side,
            i / self.side % self.side,
            i / self.side.pow(2),
        ]
    }

    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        (z * self.side + y) * self.side + x
    }

    fn point(&self, i: usize) -> P {
        self.coord(i).map(|v| -1. + (v as f64 - 0.5) * self.pitch)
    }

    fn boundary(&self, i: usize) -> bool {
        self.coord(i)
            .into_iter()
            .any(|v| v == 0 || v + 1 == self.side)
    }

    fn neighbours(&self, i: usize) -> [Option<usize>; 6] {
        let [x, y, z] = self.coord(i);
        let n = self.side;
        [
            (x > 0).then(|| i - 1),
            (x + 1 < n).then(|| i + 1),
            (y > 0).then(|| i - n),
            (y + 1 < n).then(|| i + n),
            (z > 0).then(|| i - n * n),
            (z + 1 < n).then(|| i + n * n),
        ]
    }

    /// Six-connected empty region. Mark before enqueueing; each voxel visits
    /// at most six neighbours, even with diagonal contacts and narrow cracks.
    fn flood(&self, state: &mut [u8], seed: usize, work: &Work<'_>) -> Result<Vec<usize>, String> {
        let mut region = vec![seed];
        state[seed] = 2;
        let mut head = 0;
        while head < region.len() {
            if head % 1024 == 0 {
                work.check()?;
            }
            for j in self.neighbours(region[head]).into_iter().flatten() {
                if state[j] == 0 {
                    state[j] = 2;
                    region.push(j);
                }
            }
            head += 1;
        }
        Ok(region)
    }

    /// Exact squared Euclidean distance in voxel units to the nearest sample
    /// with the selected occupancy. A separable lower envelope of parabolas
    /// makes this O(N) for N grid samples, rather than a radius-cubed stencil.
    fn squared_distances(
        &self,
        occupied: &[bool],
        target: bool,
        work: &Work<'_>,
    ) -> Result<Vec<f64>, String> {
        let n = self.side;
        let mut values: Vec<_> = occupied
            .iter()
            .map(|&v| if v == target { 0. } else { f64::INFINITY })
            .collect();
        let mut next = vec![f64::INFINITY; values.len()];
        let mut sites = vec![0usize; n];
        let mut breaks = vec![0.; n];
        for stride in [1, n, n * n] {
            for base in 0..values.len() {
                if base % 1024 == 0 {
                    work.check()?;
                }
                if base / stride % n != 0 {
                    continue;
                }
                let mut count = 0;
                for q in 0..n {
                    let f = values[base + q * stride];
                    if !f.is_finite() {
                        continue;
                    }
                    let mut s = f64::NEG_INFINITY;
                    while count > 0 {
                        let v = sites[count - 1];
                        let delta = (q - v) as f64;
                        s = (f - values[base + v * stride]) / (2. * delta) + (q + v) as f64 * 0.5;
                        if s > breaks[count - 1] {
                            break;
                        }
                        count -= 1;
                    }
                    sites[count] = q;
                    breaks[count] = if count == 0 { f64::NEG_INFINITY } else { s };
                    count += 1;
                }
                let mut k = 0;
                for q in 0..n {
                    let dst = base + q * stride;
                    if count == 0 {
                        next[dst] = f64::INFINITY;
                    } else {
                        while k + 1 < count && breaks[k + 1] < q as f64 {
                            k += 1;
                        }
                        let v = sites[k];
                        next[dst] = values[base + v * stride] + (q as f64 - v as f64).powi(2);
                    }
                }
            }
            std::mem::swap(&mut values, &mut next);
        }
        Ok(values)
    }
}

fn check_options(o: WrapOptions) -> Result<(), String> {
    if !(16..=64).contains(&o.resolution)
        || !o.offset.is_finite()
        || !o.closing_radius.is_finite()
        || o.closing_radius < 0.
        || !o.point_radius.is_finite()
        || o.point_radius < 0.
        || o.max_sample_deviation
            .is_some_and(|v| !v.is_finite() || v < 0.)
    {
        return Err(
            "ShrinkWrap の分解能（16〜64）、半径、オフセットまたは偏差上限が無効です。".into(),
        );
    }
    Ok(())
}

fn inside_closed(p: P, meshes: &[solidcraft_geom::Mesh], work: &Work<'_>) -> Result<bool, String> {
    let p = Vec3::from(p);
    for mesh in meshes {
        // Existing three-skew-ray majority parity, used only for closed shells.
        if !work.charge(mesh.triangles.len().saturating_mul(3)) {
            work.check()?;
        }
        if mesh.contains(p) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn deviations(
    samples: &[Primitive],
    targets: &[&Source],
    scale: f64,
    work: &Work<'_>,
) -> Result<SampleDeviation, String> {
    let mut result = SampleDeviation::default();
    let mut sum2 = 0.;
    for primitive in samples
        .iter()
        .step_by(samples.len().div_ceil(SAMPLE_LIMIT).max(1))
    {
        let (points, count) = primitive.samples();
        for p in points.into_iter().take(count) {
            let mut best = f64::INFINITY;
            for target in targets {
                best = target.distance2(p, best, work)?;
            }
            if !best.is_finite() {
                return Err("ShrinkWrap の偏差を評価できません。".into());
            }
            let distance = best.sqrt() * scale;
            result.count += 1;
            result.max = result.max.max(distance);
            sum2 += distance * distance;
        }
    }
    if result.count > 0 {
        result.rms = (sum2 / result.count as f64).sqrt();
    }
    Ok(result)
}

fn combine(a: SampleDeviation, b: SampleDeviation) -> SampleDeviation {
    let count = a.count + b.count;
    SampleDeviation {
        count,
        max: a.max.max(b.max),
        rms: if count == 0 {
            0.
        } else {
            ((a.rms * a.rms * a.count as f64 + b.rms * b.rms * b.count as f64) / count as f64)
                .sqrt()
        },
    }
}

/// Wrap damaged meshes, separate parts and/or unorganized point samples.
/// Inputs remain unchanged. The output can have multiple disjoint closed
/// components. Sub-voxel features can be lost. Preserve mode requires closed,
/// oriented, nonintersecting mesh shells, and uses even/odd nesting per mesh.
/// Point samples have no reliable inside/outside semantics.
pub fn shrink_wrap(
    meshes: &[&Mesh],
    points: &[P],
    options: WrapOptions,
    stop: &dyn Fn() -> bool,
) -> Result<WrapResult, String> {
    check_options(options)?;
    cancelled(stop)?;
    if options.cavities == Cavities::Preserve && !points.is_empty() {
        return Err("空洞保持には閉じたメッシュが必要です。点群から空洞を推定できません。".into());
    }
    let work = Work {
        used: Cell::new(0),
        stopped: Cell::new(false),
        stop,
    };
    let mut input_count = points.len();
    let mut vertex_count = points.len();
    if input_count > MAX_INPUT || meshes.len() > 1024 {
        return Err("ShrinkWrap の入力数が上限を超えています。".into());
    }
    let mut bounds = Aabb3::EMPTY;
    for (i, &p) in points.iter().enumerate() {
        if i % 512 == 0 {
            work.check()?;
        }
        if !finite_point(p) {
            return Err("ShrinkWrap に無効な点座標があります。".into());
        }
        bounds.add(Vec3::from(p));
    }
    for mesh in meshes {
        input_count = input_count.saturating_add(mesh.triangles.len());
        vertex_count = vertex_count.saturating_add(mesh.vertices.len());
        if input_count > MAX_INPUT || vertex_count > MAX_INPUT {
            return Err("ShrinkWrap の入力数が上限を超えています。".into());
        }
        raw_check(mesh, stop)?;
        if mesh.triangles.is_empty() || mesh.vertices.iter().any(|&p| !finite_point(p)) {
            return Err("ShrinkWrap に空のメッシュまたは無効な座標があります。".into());
        }
        for t in &mesh.triangles {
            for &id in t {
                bounds.add(Vec3::from(mesh.vertices[id as usize]));
            }
        }
    }
    if bounds.is_empty() {
        return Err("ShrinkWrap に入力形状がありません。".into());
    }
    let centre = bounds.center();
    let centre = [centre.x, centre.y, centre.z];
    let size = bounds.size();
    let half = size.x.max(size.y).max(size.z) * 0.5;
    let point_radius = if points.is_empty() {
        0.
    } else {
        options.point_radius
    };
    // At least four cells of margin on every side, including the support band.
    let extent = (half + options.closing_radius + point_radius + options.offset.abs())
        / (1. - 8. / options.resolution as f64);
    if !extent.is_finite() || extent <= 0. || extent > 1e10 {
        return Err("ShrinkWrap の範囲が無効です。単一点には正の半径を指定してください。".into());
    }
    let local = |p: P| std::array::from_fn(|i| (p[i] - centre[i]) / extent);
    let world = |p: P| std::array::from_fn(|i| centre[i] + p[i] * extent);
    let grid = Grid {
        side: options.resolution + 2,
        pitch: 2. / options.resolution as f64,
    };
    let closing = options.closing_radius / extent;
    let offset = options.offset / extent;
    let coverage = 0.875 * grid.pitch;
    let band = closing + coverage;
    let cloud_band = band + point_radius / extent;

    let mut triangles = Vec::new();
    let mut skipped = 0;
    let mut closed = Vec::new();
    for input in meshes {
        let vertices: Vec<P> = input.vertices.iter().copied().map(local).collect();
        if options.cavities == Cavities::Preserve {
            let mesh = Mesh {
                vertices: vertices.clone(),
                triangles: input.triangles.clone(),
            };
            let report = audit(&mesh, stop)?;
            if !report.closed_oriented() || report.duplicate_vertices > 0 {
                return Err("空洞保持には重複のない閉じた多様体メッシュが必要です。".into());
            }
            if crate::mesh_geometry_checks::nonadjacent_contacts(&mesh, stop)? > 0 {
                return Err("空洞保持の入力に自己接触があります。".into());
            }
            closed.push(solidcraft_geom::Mesh {
                positions: vertices.iter().copied().map(Vec3::from).collect(),
                triangles: input.triangles.clone(),
                ..Default::default()
            });
        }
        for (i, t) in input.triangles.iter().enumerate() {
            if i % 512 == 0 {
                work.check()?;
            }
            let [a, b, c] = t.map(|id| vertices[id as usize]);
            if length(cross(sub(b, a), sub(c, a))) <= 1e-14 {
                skipped += 1;
            } else {
                triangles.push(Primitive::Triangle([a, b, c]));
            }
        }
    }
    let triangles = Source::new(triangles, &work)?;
    let cloud = Source::new(
        points
            .iter()
            .copied()
            .map(local)
            .map(Primitive::Point)
            .collect(),
        &work,
    )?;
    if triangles.primitives.is_empty() && cloud.primitives.is_empty() {
        return Err("ShrinkWrap に有効な面または点がありません。".into());
    }

    // 0: unvisited air, 1: support band/solid, 2: visited air.
    // Sampling distance to full triangles avoids holes between mesh vertices.
    let mut state = vec![0u8; grid.len()];
    for (i, s) in state.iter_mut().enumerate() {
        if i % 512 == 0 {
            work.check()?;
        }
        let p = grid.point(i);
        if (!triangles.primitives.is_empty()
            && triangles.distance2(p, band * band, &work)? < band * band)
            || (!cloud.primitives.is_empty()
                && cloud.distance2(p, cloud_band * cloud_band, &work)? < cloud_band * cloud_band)
        {
            if grid.boundary(i) {
                return Err("ShrinkWrap の境界余白が不足しています。".into());
            }
            *s = 1;
        }
    }
    if !state.contains(&1) {
        return Err("ShrinkWrap の形状をサンプリングできません。分解能を上げてください。".into());
    }
    grid.flood(&mut state, 0, &work)?;
    let mut filled = 0;
    let mut preserved = 0;
    for i in 0..state.len() {
        if state[i] != 0 {
            continue;
        }
        let region = grid.flood(&mut state, i, &work)?;
        let fill = if options.cavities == Cavities::Fill {
            true
        } else {
            // The support band separates parity regions; check several samples
            // rather than silently trusting one potentially ambiguous ray.
            let a = inside_closed(grid.point(region[0]), &closed, &work)?;
            let b = inside_closed(grid.point(region[region.len() / 2]), &closed, &work)?;
            let c = inside_closed(grid.point(region[region.len() - 1]), &closed, &work)?;
            if a != b || a != c {
                return Err("空洞の内外判定が一致しません。分解能を上げてください。".into());
            }
            a
        };
        if fill {
            filled += 1;
            for j in region {
                state[j] = 1;
            }
        } else {
            preserved += 1;
        }
    }

    let occupied: Vec<bool> = state.iter().map(|&s| s == 1).collect();
    let to_air = grid.squared_distances(&occupied, false, &work)?;
    let to_solid = grid.squared_distances(&occupied, true, &work)?;
    let field: Vec<f64> = occupied
        .iter()
        .enumerate()
        .map(|(i, &solid)| {
            let d = if solid {
                -(to_air[i].sqrt() - 0.5) * grid.pitch
            } else {
                (to_solid[i].sqrt() - 0.5) * grid.pitch
            };
            // Undo the closing-radius dilation, not the discretization support
            // band. Move the final interface by the requested signed offset.
            let d = d + closing - offset;
            // Avoid nearly coincident edge intersections at lattice vertices.
            let eps = grid.pitch / 128.;
            if d < 0. { d.min(-eps) } else { d.max(eps) }
        })
        .collect();
    for (i, &v) in field.iter().enumerate() {
        if !v.is_finite() || (grid.boundary(i) && v <= 0.) {
            return Err("ShrinkWrap の距離場または外部余白が無効です。".into());
        }
    }

    let mut mesh = super::mesh_field(
        1.,
        options.resolution,
        |p| {
            let coord = p.map(|v| ((v + 1.) / grid.pitch + 0.5).round() as usize);
            if coord.iter().any(|&v| v >= grid.side) {
                return Err("ShrinkWrap の格子座標が無効です。".into());
            }
            Ok(field[grid.index(coord)])
        },
        stop,
    )?;
    if mesh.vertices.len() > MAX_VERTICES || mesh.triangles.len() > MAX_TRIANGLES {
        return Err("ShrinkWrap の結果がメッシュ上限を超えました。".into());
    }
    let output = Source::new(
        mesh.triangles
            .iter()
            .map(|t| Primitive::Triangle(t.map(|id| mesh.vertices[id as usize])))
            .collect(),
        &work,
    )?;
    let source_to_wrap = combine(
        deviations(&triangles.primitives, &[&output], extent, &work)?,
        deviations(&cloud.primitives, &[&output], extent, &work)?,
    );
    let wrap_to_source = deviations(&output.primitives, &[&triangles, &cloud], extent, &work)?;
    if options
        .max_sample_deviation
        .is_some_and(|limit| source_to_wrap.max.max(wrap_to_source.max) > limit)
    {
        return Err(format!(
            "ShrinkWrap の標本偏差が上限を超えました（入力→外殻 {:.6}、外殻→入力 {:.6}）。",
            source_to_wrap.max, wrap_to_source.max
        ));
    }
    for p in &mut mesh.vertices {
        *p = world(*p);
    }
    let report = audit(&mesh, stop)?;
    if !report.closed_oriented() || report.duplicate_vertices > 0 || report.isolated_vertices > 0 {
        return Err("ShrinkWrap の結果が閉じた向き付き多様体ではありません。".into());
    }
    Ok(WrapResult {
        mesh,
        voxel_size: grid.pitch * extent,
        skipped_degenerate_triangles: skipped,
        filled_air_regions: filled,
        preserved_air_regions: preserved,
        source_to_wrap,
        wrap_to_source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_fabrication::signed_volume;

    fn cube(half: f64, center: P) -> Mesh {
        let vertices = [
            [-1., -1., -1.],
            [1., -1., -1.],
            [1., 1., -1.],
            [-1., 1., -1.],
            [-1., -1., 1.],
            [1., -1., 1.],
            [1., 1., 1.],
            [-1., 1., 1.],
        ]
        .map(|p| std::array::from_fn(|i| center[i] + half * p[i]))
        .to_vec();
        Mesh {
            vertices,
            triangles: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        }
    }

    fn volume(result: &WrapResult) -> f64 {
        signed_volume(&result.mesh, &|| false).unwrap()
    }

    fn options() -> WrapOptions {
        WrapOptions {
            resolution: 32,
            ..Default::default()
        }
    }

    #[test]
    fn distance_transform_matches_brute_force() {
        let grid = Grid {
            side: 5,
            pitch: 0.4,
        };
        let work = Work {
            used: Cell::new(0),
            stopped: Cell::new(false),
            stop: &|| false,
        };
        let mut occupied = vec![false; grid.len()];
        let seeds = [
            grid.index([0, 1, 2]),
            grid.index([3, 2, 4]),
            grid.index([4, 4, 0]),
        ];
        for &s in &seeds {
            occupied[s] = true;
        }
        let result = grid.squared_distances(&occupied, true, &work).unwrap();
        for (i, &actual) in result.iter().enumerate() {
            let p = grid.coord(i);
            let expected = seeds
                .iter()
                .map(|&j| {
                    let q = grid.coord(j);
                    (0..3)
                        .map(|k| (p[k] as f64 - q[k] as f64).powi(2))
                        .sum::<f64>()
                })
                .fold(f64::INFINITY, f64::min);
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn cube_is_closed_with_bounded_sample_error_and_signed_offset() {
        let input = cube(1., [20., -10., 5.]);
        let base = shrink_wrap(&[&input], &[], options(), &|| false).unwrap();
        let expanded = shrink_wrap(
            &[&input],
            &[],
            WrapOptions {
                offset: 0.2,
                ..options()
            },
            &|| false,
        )
        .unwrap();
        let inset = shrink_wrap(
            &[&input],
            &[],
            WrapOptions {
                offset: -0.2,
                ..options()
            },
            &|| false,
        )
        .unwrap();
        assert!(audit(&base.mesh, &|| false).unwrap().closed_oriented());
        assert!(base.source_to_wrap.max < 2.5 * base.voxel_size);
        assert!(base.wrap_to_source.max < 2.5 * base.voxel_size);
        assert!(volume(&inset) < volume(&base) && volume(&base) < volume(&expanded));
        assert!(
            shrink_wrap(
                &[&input],
                &[],
                WrapOptions {
                    max_sample_deviation: Some(0.),
                    ..options()
                },
                &|| false,
            )
            .is_err()
        );
    }

    // Separate each face by a margin, so no original edge topology is shared.
    fn cropped_panels(gap: f64) -> Mesh {
        let original = cube(1., [0.; 3]);
        let mut damaged = Mesh::default();
        for pair in original.triangles.as_chunks::<2>().0 {
            let mut ids: Vec<_> = pair.iter().flatten().copied().collect();
            ids.sort_unstable();
            ids.dedup();
            let center: P = std::array::from_fn(|axis| {
                ids.iter()
                    .map(|&i| original.vertices[i as usize][axis])
                    .sum::<f64>()
                    / 4.
            });
            let start = damaged.vertices.len() as u32;
            damaged.vertices.extend(ids.iter().map(|&i| {
                let p = original.vertices[i as usize];
                std::array::from_fn(|axis| center[axis] + (1. - gap) * (p[axis] - center[axis]))
            }));
            damaged
                .triangles
                .extend(pair.iter().map(|t| {
                    t.map(|id| start + ids.iter().position(|&v| v == id).unwrap() as u32)
                }));
        }
        damaged
    }

    #[test]
    fn closes_a_narrow_slit_between_disconnected_cube_panels() {
        let damaged = cropped_panels(0.03);
        assert!(!audit(&damaged, &|| false).unwrap().closed_oriented());
        let r = shrink_wrap(&[&damaged], &[], options(), &|| false).unwrap();
        assert!(r.filled_air_regions > 0);
        assert!(volume(&r) > 6.);
        assert!(r.wrap_to_source.max < 3. * r.voxel_size);
    }

    #[test]
    fn closing_radius_seals_a_larger_gap_without_changing_input() {
        let input = cropped_panels(0.18);
        let snapshot = input.clone();
        let open = shrink_wrap(&[&input], &[], options(), &|| false).unwrap();
        let closed = shrink_wrap(
            &[&input],
            &[],
            WrapOptions {
                closing_radius: 0.1,
                ..options()
            },
            &|| false,
        )
        .unwrap();
        assert_eq!(open.filled_air_regions, 0);
        assert!(closed.filled_air_regions > 0);
        assert!(volume(&closed) > volume(&open) + 3.);
        assert_eq!(input, snapshot);
    }

    #[test]
    fn isolated_cloud_point_has_a_closed_envelope_and_actual_pitch() {
        let p = [30., -25., 17.];
        let r = shrink_wrap(
            &[],
            &[p],
            WrapOptions {
                point_radius: 1.,
                ..options()
            },
            &|| false,
        )
        .unwrap();
        assert!(audit(&r.mesh, &|| false).unwrap().closed_oriented());
        assert!(volume(&r) > 3. && volume(&r) < 8.);
        assert!((r.voxel_size - 1. / 12.).abs() < 1e-12);
        assert_eq!(r.source_to_wrap.count, 1);
        assert!((r.source_to_wrap.max - 1.).abs() < 2. * r.voxel_size);
    }

    #[test]
    fn nested_shell_cavity_can_be_retained_or_filled() {
        let mut outer = cube(2., [0.; 3]);
        let inner = cube(0.9, [0.; 3]);
        let start = outer.vertices.len() as u32;
        outer.vertices.extend(inner.vertices);
        outer.triangles.extend(
            inner
                .triangles
                .into_iter()
                .map(|[a, b, c]| [a + start, c + start, b + start]),
        );
        let keep = shrink_wrap(
            &[&outer],
            &[],
            WrapOptions {
                cavities: Cavities::Preserve,
                ..options()
            },
            &|| false,
        )
        .unwrap();
        let fill = shrink_wrap(&[&outer], &[], options(), &|| false).unwrap();
        assert!(keep.preserved_air_regions > 0);
        assert!(volume(&fill) > volume(&keep) + 1.);
    }

    #[test]
    fn mixed_parts_and_points_are_deterministic_and_closed() {
        let a = cube(0.7, [-1.5, 0., 0.]);
        let b = cube(0.7, [1.5, 0., 0.]);
        let points = [[0., 2., 0.], [0., 2.1, 0.], [0.1, 2., 0.]];
        let o = WrapOptions {
            point_radius: 0.25,
            ..options()
        };
        let r = shrink_wrap(&[&a, &b], &points, o, &|| false).unwrap();
        let again = shrink_wrap(&[&a, &b], &points, o, &|| false).unwrap();
        assert_eq!(r.mesh, again.mesh);
        assert_eq!(r.source_to_wrap, again.source_to_wrap);
        assert!(audit(&r.mesh, &|| false).unwrap().closed_oriented());
        assert!(r.source_to_wrap.count > points.len());
        assert!(volume(&r) > 2.);
    }

    #[test]
    fn degenerate_faces_invalid_indices_and_cancellation() {
        let mut m = cube(1., [0.; 3]);
        m.triangles.push([0, 0, 0]);
        let result = shrink_wrap(&[&m], &[], options(), &|| false).unwrap();
        assert_eq!(result.skipped_degenerate_triangles, 1);
        assert!(shrink_wrap(&[&m], &[], options(), &|| true).is_err());
        m.triangles.push([0, 1, 999]);
        assert!(shrink_wrap(&[&m], &[], options(), &|| false).is_err());
        assert!(shrink_wrap(&[], &[[f64::NAN, 0., 0.]], options(), &|| false).is_err());
        assert!(shrink_wrap(&[], &[], options(), &|| false).is_err());
        assert!(
            shrink_wrap(
                &[],
                &[[0.; 3]],
                WrapOptions {
                    point_radius: 1.,
                    cavities: Cavities::Preserve,
                    ..options()
                },
                &|| false
            )
            .is_err()
        );
    }
}
