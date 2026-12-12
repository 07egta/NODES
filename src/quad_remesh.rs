//! Structured quadrilateral retopology for a four-sided manifold disk, and an
//! explicitly separate, conservative triangle-to-quad partition for other inputs.
//! Independent Rust implementation; no imported remesher or triangle pairing.
//! The chart path changes the mesh resolution and connectivity in parameter space.
use crate::mesh_tools::{Stop, add, cross, dot, edge_map, len, mul, raw_check, sub, tick, unit};
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

type P = [f64; 3];
type Uv = [f64; 2];
type Edge = (u32, u32);
/// Chart UVs, boundary vertex loop and boundary polyline edge lengths.
type BoundaryChart = (Vec<Uv>, Vec<u32>, [f64; 4]);
const WORK_LIMIT: usize = 60_000_000;
const UV_EPS: f64 = 1e-12;

#[derive(Clone, Copy, Debug)]
pub struct ChartOptions {
    /// Four distinct boundary vertices, in the oriented boundary order.
    /// They also prescribe the two grid directions (not principal curvature).
    pub corners: [u32; 4],
    pub target_quads: usize,
    /// Sharp internal edges at or above this dihedral angle are rejected,
    /// rather than silently removed. Range (0, 180] degrees.
    pub feature_angle_degrees: f64,
    /// Maximum allowed sampled corresponding-position deviation, model units.
    pub max_deviation: f64,
    /// Maximum corresponding boundary polyline deviation, model units.
    pub max_boundary_deviation: f64,
}

#[derive(Clone, Debug)]
pub struct QuadReport {
    pub requested_quads: Option<usize>,
    pub quad_count: usize,
    pub quad_fraction: f64,
    pub min_edge_ratio: f64,
    /// Minimum signed sine of a corner relative to the quad's area normal.
    /// One is a right angle; zero is a collapsed corner.
    pub min_corner_sine: f64,
    pub area_coefficient_of_variation: f64,
    pub extraordinary_interior_vertices: usize,
    pub boundary_edges: usize,
    pub feature_edges: usize,
    /// Chart-correspondence samples, not a certified Hausdorff distance.
    /// None for the exact-in-real-arithmetic triangle partition.
    pub sampled_max_deviation: Option<f64>,
    pub max_boundary_deviation: f64,
    pub elapsed: Duration,
}

#[derive(Clone, Debug)]
pub struct QuadMesh {
    vertices: Vec<P>,
    quads: Vec<[u32; 4]>,
    features: BTreeSet<Edge>,
    report: QuadReport,
}

impl QuadMesh {
    pub fn vertices(&self) -> &[P] {
        &self.vertices
    }
    pub fn quads(&self) -> &[[u32; 4]] {
        &self.quads
    }
    pub fn feature_edges(&self) -> &BTreeSet<Edge> {
        &self.features
    }
    pub fn report(&self) -> &QuadReport {
        &self.report
    }

    /// Explicitly lossy conversion to NODES' legacy triangle-only mesh.
    pub fn triangulated(&self) -> Mesh {
        Mesh {
            vertices: self.vertices.clone(),
            triangles: self
                .quads
                .iter()
                .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
                .collect(),
        }
    }

    /// Existing SubD API. This constructs a control cage, not a fitted limit
    /// surface; the report describes the polygon mesh before subdivision.
    pub fn to_cage(&self, stop: Stop) -> Result<crate::subd::Cage, String> {
        crate::subd::Cage::from_stored(
            self.vertices.clone(),
            self.quads.iter().map(|q| q.to_vec()).collect(),
            self.features.clone(),
            BTreeMap::new(),
            stop,
        )
    }
}

fn edge(a: u32, b: u32) -> Edge {
    (a.min(b), a.max(b))
}
fn at(v: &[P], i: u32) -> P {
    v[i as usize]
}
fn mid(a: P, b: P) -> P {
    add(a, mul(sub(b, a), 0.5))
}
fn centroid(a: P, b: P, c: P) -> P {
    add(a, mul(add(sub(b, a), sub(c, a)), 1.0 / 3.0))
}
fn orient(a: Uv, b: Uv, c: Uv) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}
fn charge(work: &mut usize, n: usize, stop: Stop) -> Result<(), String> {
    *work = work.saturating_add(n);
    if *work > WORK_LIMIT {
        return Err("四角形再メッシュの計算量上限を超えました。".into());
    }
    if stop() {
        return Err("計算を停止しました。".into());
    }
    Ok(())
}

struct Topology {
    edges: Vec<Edge>,
    neighbors: Vec<Vec<u32>>,
    boundary_next: Vec<Option<u32>>,
    sharp: BTreeSet<Edge>,
    normals: Vec<P>,
}

fn inspect(m: &Mesh, angle: f64, stop: Stop) -> Result<Topology, String> {
    if !angle.is_finite() || angle <= 0.0 || angle > 180.0 {
        return Err("特徴角度は0より大きく180以下で指定してください。".into());
    }
    raw_check(m, stop)?;
    if m.triangles.is_empty() {
        return Err("空のメッシュです。".into());
    }
    let n = m.vertices.len();
    let mut faces = BTreeSet::new();
    let mut normals = Vec::with_capacity(m.triangles.len());
    // Each incident triangle contributes an edge to the vertex link. A manifold
    // vertex has exactly one connected path (boundary) or cycle (interior).
    let mut links = vec![Vec::<Edge>::new(); n];
    for (i, &t) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        let mut sorted = t;
        sorted.sort_unstable();
        if sorted[0] == sorted[1] || sorted[1] == sorted[2] || !faces.insert(sorted) {
            return Err(format!("退化面または重複面: {i}"));
        }
        let [a, b, c] = t.map(|v| at(&m.vertices, v));
        let ab = sub(b, a);
        let ac = sub(c, a);
        let normal = cross(ab, ac);
        let scale = len(ab) * len(ac);
        if !scale.is_finite() || scale <= 0.0 || len(normal) <= scale * 1e-12 {
            return Err(format!("面積がほぼゼロの面: {i}"));
        }
        normals.push(unit(normal).ok_or_else(|| format!("無効な面法線: {i}"))?);
        for k in 0..3 {
            links[t[k] as usize].push(edge(t[(k + 1) % 3], t[(k + 2) % 3]));
        }
    }
    let uses = edge_map(&m.triangles, stop)?;
    let mut neighbors = vec![Vec::new(); n];
    let mut boundary_next = vec![None; n];
    let mut incoming = vec![false; n];
    let mut sharp = BTreeSet::new();
    let cos = angle.to_radians().cos();
    for (i, (&(a, b), u)) in uses.iter().enumerate() {
        tick(i, stop)?;
        neighbors[a as usize].push(b);
        neighbors[b as usize].push(a);
        match u.as_slice() {
            [x] => {
                if boundary_next[x.from as usize].replace(x.to).is_some()
                    || std::mem::replace(&mut incoming[x.to as usize], true)
                {
                    return Err(format!("非多様体境界: {a}-{b}"));
                }
            }
            [x, y] if x.from == y.to && x.to == y.from => {
                if dot(normals[x.face], normals[y.face]).clamp(-1.0, 1.0) <= cos {
                    sharp.insert((a, b));
                }
            }
            _ => return Err(format!("非多様体または面方向不整合: {a}-{b}")),
        }
    }
    for (i, incident) in links.iter().enumerate() {
        tick(i, stop)?;
        let mut link = BTreeMap::<u32, Vec<u32>>::new();
        for &(a, b) in incident {
            link.entry(a).or_default().push(b);
            link.entry(b).or_default().push(a);
        }
        let Some((&first, _)) = link.first_key_value() else {
            return Err(format!("未使用頂点: {i}"));
        };
        let boundary = boundary_next[i].is_some();
        let ends = link.values().filter(|ns| ns.len() == 1).count();
        if boundary != incoming[i]
            || ends != if boundary { 2 } else { 0 }
            || link.values().any(|ns| ns.is_empty() || ns.len() > 2)
        {
            return Err(format!("非多様体頂点: {i}"));
        }
        let mut seen = BTreeSet::new();
        let mut todo = vec![first];
        while let Some(v) = todo.pop() {
            if seen.insert(v) {
                todo.extend(link[&v].iter().copied());
            }
        }
        if seen.len() != link.len() {
            return Err(format!("分離した頂点ファン: {i}"));
        }
    }
    Ok(Topology {
        edges: uses.keys().copied().collect(),
        neighbors,
        boundary_next,
        sharp,
        normals,
    })
}

struct ReportInput {
    requested: Option<usize>,
    deviation: Option<f64>,
    boundary_deviation: f64,
}

fn finish(
    vertices: Vec<P>,
    quads: Vec<[u32; 4]>,
    features: BTreeSet<Edge>,
    report_input: ReportInput,
    start: Instant,
    stop: Stop,
) -> Result<QuadMesh, String> {
    if vertices.len() > MAX_VERTICES || quads.is_empty() || quads.len() > MAX_TRIANGLES / 2 {
        return Err("四角形メッシュの上限を超えています。".into());
    }
    let mut uses = BTreeMap::<Edge, (usize, bool)>::new();
    let mut min_ratio: f64 = 1.0;
    let mut min_sine: f64 = 1.0;
    let (mut mean, mut m2) = (0.0, 0.0);
    for (i, &q) in quads.iter().enumerate() {
        tick(i, stop)?;
        let mut unique = q;
        unique.sort_unstable();
        if unique.windows(2).any(|w| w[0] == w[1])
            || q.iter().any(|&v| v as usize >= vertices.len())
        {
            return Err(format!("無効な四角形: {i}"));
        }
        let p = q.map(|v| at(&vertices, v));
        let n0 = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        let n1 = cross(sub(p[2], p[0]), sub(p[3], p[0]));
        let normal = unit(add(n0, n1)).ok_or_else(|| format!("退化四角形: {i}"))?;
        if dot(normal, n0) <= 0.0 || dot(normal, n1) <= 0.0 {
            return Err(format!("反転した四角形: {i}"));
        }
        let mut low = f64::INFINITY;
        let mut high: f64 = 0.0;
        for k in 0..4 {
            let a = q[k];
            let b = q[(k + 1) % 4];
            let direction = a < b;
            let entry = uses.entry(edge(a, b)).or_insert((0, direction));
            if entry.0 >= 2 || (entry.0 == 1 && entry.1 == direction) {
                return Err(format!("出力の辺接続不整合: {a}-{b}"));
            }
            entry.0 += 1;
            let forward = sub(p[(k + 1) % 4], p[k]);
            let backward = sub(p[(k + 3) % 4], p[k]);
            let l = len(forward);
            let s = dot(normal, cross(forward, backward)) / (l * len(backward));
            if !s.is_finite() || s <= 1e-12 {
                return Err(format!("折れた四角形: {i}"));
            }
            min_sine = min_sine.min(s);
            low = low.min(l);
            high = high.max(l);
        }
        min_ratio = min_ratio.min(low / high);
        let area = 0.5 * (len(n0) + len(n1));
        let d = area - mean;
        mean += d / (i + 1) as f64;
        m2 += d * (area - mean);
    }
    let mut valence = vec![0usize; vertices.len()];
    let mut boundary = vec![false; vertices.len()];
    let mut boundary_edges = 0;
    for (i, (&(a, b), &(count, _))) in uses.iter().enumerate() {
        tick(i, stop)?;
        valence[a as usize] += 1;
        valence[b as usize] += 1;
        if count == 1 {
            boundary[a as usize] = true;
            boundary[b as usize] = true;
            boundary_edges += 1;
        }
    }
    if !features.iter().all(|e| uses.contains_key(e)) {
        return Err("出力に存在しない特徴辺があります。".into());
    }
    let report = QuadReport {
        requested_quads: report_input.requested,
        quad_count: quads.len(),
        quad_fraction: 1.0,
        min_edge_ratio: min_ratio,
        min_corner_sine: min_sine,
        area_coefficient_of_variation: (m2 / quads.len() as f64).max(0.0).sqrt() / mean,
        extraordinary_interior_vertices: valence
            .iter()
            .zip(&boundary)
            .filter(|(v, b)| !**b && **v != 4)
            .count(),
        boundary_edges,
        feature_edges: features.len(),
        sampled_max_deviation: report_input.deviation,
        max_boundary_deviation: report_input.boundary_deviation,
        elapsed: start.elapsed(),
    };
    Ok(QuadMesh {
        vertices,
        quads,
        features,
        report,
    })
}

/// Conservative all-quad subdivision of each triangle into three planar quads.
/// Every original edge is represented by two edges; no triangle is merely paired.
/// Does not reduce face count, optimize edge flow or claim high-quality retopology.
/// Supports closed and open orientable manifolds, including multiple components.
pub fn partition_triangles(
    m: &Mesh,
    feature_angle_degrees: f64,
    stop: Stop,
) -> Result<QuadMesh, String> {
    let start = Instant::now();
    let t = inspect(m, feature_angle_degrees, stop)?;
    let count = m.triangles.len().saturating_mul(3);
    let points = m
        .vertices
        .len()
        .saturating_add(t.edges.len())
        .saturating_add(m.triangles.len());
    if points > MAX_VERTICES || count > MAX_TRIANGLES / 2 {
        return Err("四角形分割の出力が上限を超えます。".into());
    }
    let mut vertices = m.vertices.clone();
    vertices.reserve(points - vertices.len());
    let mut mids = BTreeMap::new();
    let mut features = BTreeSet::new();
    for (i, &(a, b)) in t.edges.iter().enumerate() {
        tick(i, stop)?;
        let v = vertices.len() as u32;
        vertices.push(mid(at(&m.vertices, a), at(&m.vertices, b)));
        mids.insert((a, b), v);
        if t.sharp.contains(&(a, b)) {
            features.insert(edge(a, v));
            features.insert(edge(v, b));
        }
    }
    let mut quads = Vec::with_capacity(count);
    for (i, &[a, b, c]) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        let center = vertices.len() as u32;
        vertices.push(centroid(
            at(&m.vertices, a),
            at(&m.vertices, b),
            at(&m.vertices, c),
        ));
        let ab = mids[&edge(a, b)];
        let bc = mids[&edge(b, c)];
        let ca = mids[&edge(c, a)];
        quads.extend([
            [a, ab, center, ca],
            [b, bc, center, ab],
            [c, ca, center, bc],
        ]);
    }
    finish(
        vertices,
        quads,
        features,
        ReportInput {
            requested: None,
            deviation: None,
            boundary_deviation: 0.0,
        },
        start,
        stop,
    )
}

fn boundary_chart(
    m: &Mesh,
    t: &Topology,
    corners: [u32; 4],
    stop: Stop,
) -> Result<BoundaryChart, String> {
    let n = m.vertices.len();
    if corners
        .iter()
        .any(|&v| v as usize >= n || t.boundary_next[v as usize].is_none())
        || corners.iter().copied().collect::<BTreeSet<_>>().len() != 4
    {
        return Err("境界上の異なる4頂点を指定してください。".into());
    }
    if n as i64 - t.edges.len() as i64 + m.triangles.len() as i64 != 1 {
        return Err("四辺チャートは穴のない単一ディスク専用です。".into());
    }
    let mut loop_vertices = Vec::new();
    let mut v = corners[0];
    loop {
        tick(loop_vertices.len(), stop)?;
        if loop_vertices.len() >= n {
            return Err("境界ループが閉じていません。".into());
        }
        loop_vertices.push(v);
        v = t.boundary_next[v as usize].ok_or("境界が途切れています。")?;
        if v == corners[0] {
            break;
        }
    }
    if loop_vertices.len() != t.boundary_next.iter().filter(|v| v.is_some()).count() {
        return Err("複数の境界ループには対応していません。".into());
    }
    let mut marks = [0usize; 5];
    marks[4] = loop_vertices.len();
    for k in 1..4 {
        marks[k] = loop_vertices
            .iter()
            .position(|&v| v == corners[k])
            .ok_or("指定頂点が境界にありません。")?;
        if marks[k] <= marks[k - 1] {
            return Err("4隅は面の向きに沿った境界順に指定してください。".into());
        }
    }
    let mut reached = vec![false; n];
    let mut stack = vec![corners[0]];
    reached[corners[0] as usize] = true;
    let mut visits = 0;
    while let Some(v) = stack.pop() {
        tick(visits, stop)?;
        visits += 1;
        for &w in &t.neighbors[v as usize] {
            if !std::mem::replace(&mut reached[w as usize], true) {
                stack.push(w);
            }
        }
    }
    if visits != n {
        return Err("単一の連結成分が必要です。".into());
    }
    let mut uv = vec![[0.5, 0.5]; n];
    let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let mut lengths = [0.0; 4];
    for k in 0..4 {
        let lo = marks[k];
        let hi = marks[k + 1];
        let mut cumulative = Vec::with_capacity(hi - lo + 1);
        cumulative.push(0.0);
        let mut total = 0.0;
        for j in lo..hi {
            tick(j, stop)?;
            total += len(sub(
                at(&m.vertices, loop_vertices[j]),
                at(&m.vertices, loop_vertices[(j + 1) % loop_vertices.len()]),
            ));
            cumulative.push(total);
        }
        if !total.is_finite() || total <= 0.0 {
            return Err("境界辺長が無効です。".into());
        }
        lengths[k] = total;
        let a = square[k];
        let b = square[(k + 1) % 4];
        for j in lo..hi {
            let s = cumulative[j - lo] / total;
            uv[loop_vertices[j] as usize] = [a[0] + s * (b[0] - a[0]), a[1] + s * (b[1] - a[1])];
        }
    }
    Ok((uv, loop_vertices, lengths))
}

fn harmonic(uv: &mut [Uv], t: &Topology, work: &mut usize, stop: Stop) -> Result<(), String> {
    let interior: Vec<_> = t
        .boundary_next
        .iter()
        .enumerate()
        .filter_map(|(i, v)| v.is_none().then_some(i))
        .collect();
    let per_sweep = interior
        .iter()
        .map(|&i| t.neighbors[i].len())
        .sum::<usize>()
        .max(1);
    for _ in 0..20_000 {
        charge(work, per_sweep, stop)?;
        let mut delta: f64 = 0.0;
        for &i in &interior {
            tick(i, stop)?;
            let mut p = [0.0, 0.0];
            for &v in &t.neighbors[i] {
                p[0] += uv[v as usize][0];
                p[1] += uv[v as usize][1];
            }
            let n = t.neighbors[i].len() as f64;
            p = [p[0] / n, p[1] / n];
            delta = delta
                .max((uv[i][0] - p[0]).abs())
                .max((uv[i][1] - p[1]).abs());
            uv[i] = p;
        }
        if delta < 1e-10 {
            return Ok(());
        }
    }
    Err("UVパラメータ化が収束しませんでした。".into())
}

fn lift(m: &Mesh, uv: &[Uv], p: Uv, work: &mut usize, stop: Stop) -> Result<(P, usize), String> {
    // Deliberately bounded brute-force reference locator, no changes to BVH.
    charge(work, m.triangles.len(), stop)?;
    for (i, &[a, b, c]) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        let [x, y, z] = [uv[a as usize], uv[b as usize], uv[c as usize]];
        let area = orient(x, y, z);
        let wb = orient(z, x, p) / area;
        let wc = orient(x, y, p) / area;
        let wa = 1.0 - wb - wc;
        if wa >= -UV_EPS && wb >= -UV_EPS && wc >= -UV_EPS {
            let pa = at(&m.vertices, a);
            return Ok((
                add(
                    pa,
                    add(
                        mul(sub(at(&m.vertices, b), pa), wb),
                        mul(sub(at(&m.vertices, c), pa), wc),
                    ),
                ),
                i,
            ));
        }
    }
    Err("UV上の点を入力曲面に対応付けられません。".into())
}

fn grid_point(v: &[P], nx: usize, ny: usize, p: Uv) -> P {
    let x = p[0].clamp(0.0, 1.0) * nx as f64;
    let y = p[1].clamp(0.0, 1.0) * ny as f64;
    let i = (x.floor() as usize).min(nx - 1);
    let j = (y.floor() as usize).min(ny - 1);
    let (s, t) = (x - i as f64, y - j as f64);
    let a = v[j * (nx + 1) + i];
    let b = v[j * (nx + 1) + i + 1];
    let c = v[(j + 1) * (nx + 1) + i + 1];
    let d = v[(j + 1) * (nx + 1) + i];
    if t <= s {
        add(a, add(mul(sub(b, a), s - t), mul(sub(c, a), t)))
    } else {
        add(a, add(mul(sub(c, a), s), mul(sub(d, a), t - s)))
    }
}

/// Re-sample a manifold, oriented four-sided disk using a harmonic square
/// parameterization and a fresh tensor grid. Can coarsen as well as refine.
/// Interior creases, holes, closed charts, folded UVs and excessive error are
/// rejected; callers may explicitly choose partition_triangles instead.
pub fn remesh_disk(m: &Mesh, options: ChartOptions, stop: Stop) -> Result<QuadMesh, String> {
    let start = Instant::now();
    if options.target_quads == 0
        || options.target_quads > MAX_TRIANGLES / 2
        || !options.max_deviation.is_finite()
        || options.max_deviation < 0.0
        || !options.max_boundary_deviation.is_finite()
        || options.max_boundary_deviation < 0.0
    {
        return Err("目標面数または許容偏差が無効です。".into());
    }
    let topology = inspect(m, options.feature_angle_degrees, stop)?;
    if !topology.sharp.is_empty() {
        return Err("内部特徴辺があります。特徴辺でチャートを分割してください。".into());
    }
    let (mut uv, boundary, lengths) = boundary_chart(m, &topology, options.corners, stop)?;
    let mut work = 0;
    harmonic(&mut uv, &topology, &mut work, stop)?;
    for (i, &[a, b, c]) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        if orient(uv[a as usize], uv[b as usize], uv[c as usize]) <= UV_EPS {
            return Err(format!("UV面が反転または退化しています: {i}"));
        }
    }
    let aspect = (lengths[0] + lengths[2]) / (lengths[1] + lengths[3]);
    let target = options.target_quads;
    let nx = ((target as f64 * aspect).sqrt().round() as usize).clamp(1, target);
    let ny = ((target as f64 / nx as f64).round() as usize).max(1);
    let nv = (nx + 1).saturating_mul(ny + 1);
    let nq = nx.saturating_mul(ny);
    if nv > MAX_VERTICES || nq > MAX_TRIANGLES / 2 {
        return Err("構造化グリッドの出力が上限を超えます。".into());
    }
    // Preflight all locator calls (vertices plus two triangle centroids per quad).
    let queries = nv.saturating_add(nq.saturating_mul(2));
    if work.saturating_add(queries.saturating_mul(m.triangles.len())) > WORK_LIMIT {
        return Err("構造化チャートの計算量上限を超えます。".into());
    }
    let mut vertices = Vec::with_capacity(nv);
    for j in 0..=ny {
        for i in 0..=nx {
            let p = [i as f64 / nx as f64, j as f64 / ny as f64];
            vertices.push(lift(m, &uv, p, &mut work, stop)?.0);
        }
    }
    let mut quads = Vec::with_capacity(nq);
    let mut deviation: f64 = 0.0;
    let mut boundary_deviation: f64 = 0.0;
    for (i, &p) in m.vertices.iter().enumerate() {
        tick(i, stop)?;
        deviation = deviation.max(len(sub(p, grid_point(&vertices, nx, ny, uv[i]))));
    }
    for &i in &boundary {
        tick(i as usize, stop)?;
        boundary_deviation = boundary_deviation.max(len(sub(
            at(&m.vertices, i),
            grid_point(&vertices, nx, ny, uv[i as usize]),
        )));
    }
    if boundary_deviation > options.max_boundary_deviation {
        return Err(format!(
            "境界偏差 {boundary_deviation} が許容値を超えます。"
        ));
    }
    for (i, &[a, b, c]) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        let [x, y, z] = [uv[a as usize], uv[b as usize], uv[c as usize]];
        let p = [(x[0] + y[0] + z[0]) / 3.0, (x[1] + y[1] + z[1]) / 3.0];
        let original = centroid(at(&m.vertices, a), at(&m.vertices, b), at(&m.vertices, c));
        deviation = deviation.max(len(sub(original, grid_point(&vertices, nx, ny, p))));
    }
    for j in 0..ny {
        for i in 0..nx {
            let a = (j * (nx + 1) + i) as u32;
            let b = a + 1;
            let d = a + (nx + 1) as u32;
            let c = d + 1;
            quads.push([a, b, c, d]);
            for ([v0, v1, v2], offset) in [
                ([a, b, c], [2.0 / 3.0, 1.0 / 3.0]),
                ([a, c, d], [1.0 / 3.0, 2.0 / 3.0]),
            ] {
                let p = [
                    (i as f64 + offset[0]) / nx as f64,
                    (j as f64 + offset[1]) / ny as f64,
                ];
                let (original, face) = lift(m, &uv, p, &mut work, stop)?;
                let [x, y, z] = [at(&vertices, v0), at(&vertices, v1), at(&vertices, v2)];
                let normal = cross(sub(y, x), sub(z, x));
                if dot(normal, topology.normals[face]) <= 0.0 {
                    return Err("再サンプリング面が入力曲面に対して反転しています。".into());
                }
                deviation = deviation.max(len(sub(original, centroid(x, y, z))));
            }
        }
    }
    if deviation > options.max_deviation {
        return Err(format!("サンプル形状偏差 {deviation} が許容値を超えます。"));
    }
    finish(
        vertices,
        quads,
        BTreeSet::new(),
        ReportInput {
            requested: Some(target),
            deviation: Some(deviation),
            boundary_deviation,
        },
        start,
        stop,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const GO: Stop = &|| false;
    fn patch(n: usize, curved: bool) -> Mesh {
        let mut m = Mesh::default();
        for j in 0..=n {
            for i in 0..=n {
                let (x, y) = (i as f64 / n as f64, j as f64 / n as f64);
                m.vertices.push([
                    x,
                    y,
                    if curved {
                        0.2 * x * x + 0.1 * y * y
                    } else {
                        0.0
                    },
                ]);
            }
        }
        for j in 0..n {
            for i in 0..n {
                let a = (j * (n + 1) + i) as u32;
                let d = a + (n + 1) as u32;
                m.triangles.extend([[a, a + 1, d + 1], [a, d + 1, d]]);
            }
        }
        m
    }
    fn options(n: usize, target: usize) -> ChartOptions {
        ChartOptions {
            corners: [
                0,
                n as u32,
                ((n + 1) * (n + 1) - 1) as u32,
                (n * (n + 1)) as u32,
            ],
            target_quads: target,
            feature_angle_degrees: 45.0,
            max_deviation: 1e-8,
            max_boundary_deviation: 1e-8,
        }
    }
    #[test]
    fn quad_chart_coarsens_and_refines_plane() {
        let m = patch(4, false);
        for target in [4, 64] {
            let q = remesh_disk(&m, options(4, target), GO).unwrap();
            assert_eq!(q.quads().len(), target);
            assert_eq!(q.report().quad_fraction, 1.0);
            assert!(q.report().sampled_max_deviation.unwrap() < 1e-8);
            assert!(q.report().min_corner_sine > 0.999);
            assert!(q.report().area_coefficient_of_variation < 1e-8);
            assert_eq!(q.report().extraordinary_interior_vertices, 0);
            assert_eq!(q.triangulated().triangles.len(), 2 * target);
        }
    }
    #[test]
    fn curved_chart_reports_deviation_and_enforces_boundary() {
        let m = patch(6, true);
        let mut opt = options(6, 16);
        assert!(remesh_disk(&m, opt, GO).is_err());
        opt.max_deviation = 0.1;
        opt.max_boundary_deviation = 0.1;
        let q = remesh_disk(&m, opt, GO).unwrap();
        assert_eq!(q.report().quad_count, 16);
        assert!(q.report().sampled_max_deviation.unwrap() > 0.0);
        assert!(q.report().max_boundary_deviation > 0.0);
        assert!(q.report().min_corner_sine > 0.8);
        assert_eq!(q.quads(), remesh_disk(&m, opt, GO).unwrap().quads());
    }
    #[test]
    fn partition_preserves_closed_topology_and_sharp_edges() {
        let m = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
        };
        let q = partition_triangles(&m, 30., GO).unwrap();
        assert_eq!(q.quads().len(), 12);
        assert_eq!(q.vertices().len(), 14);
        assert_eq!(q.report().boundary_edges, 0);
        assert_eq!(q.report().feature_edges, 12);
        assert_eq!(q.report().extraordinary_interior_vertices, 8);
        assert!(q.report().sampled_max_deviation.is_none());
        assert!(
            edge_map(&q.triangulated().triangles, GO)
                .unwrap()
                .values()
                .all(|u| u.len() == 2 && u[0].from == u[1].to)
        );
    }
    #[test]
    fn folded_chart_is_not_silently_smoothed() {
        let m = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 0., 1.]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        };
        let mut opt = options(1, 4);
        opt.corners = [0, 1, 2, 3];
        opt.feature_angle_degrees = 30.0;
        assert!(remesh_disk(&m, opt, GO).is_err());
        let q = partition_triangles(&m, 30., GO).unwrap();
        assert_eq!(q.report().feature_edges, 2);
        assert_eq!(q.report().boundary_edges, 8);
    }
    #[test]
    fn nonmanifold_and_bad_winding_are_rejected() {
        let mut m = patch(1, false);
        m.triangles.push(m.triangles[0]);
        assert!(partition_triangles(&m, 30., GO).is_err());
        let mut m = patch(1, false);
        m.triangles[1].swap(1, 2);
        assert!(partition_triangles(&m, 30., GO).is_err());
        let m = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                [-1., 0., 0.],
                [0., -1., 0.],
            ],
            triangles: vec![[0, 1, 2], [0, 3, 4]],
        };
        assert!(partition_triangles(&m, 30., GO).is_err());
    }
    #[test]
    fn chart_rejects_bad_corner_order_and_cancellation() {
        let m = patch(2, false);
        let mut opt = options(2, 4);
        opt.corners.swap(1, 2);
        assert!(remesh_disk(&m, opt, GO).is_err());
        assert!(remesh_disk(&m, options(2, 4), &|| true).is_err());
        assert!(partition_triangles(&m, 45., &|| true).is_err());
    }
    #[test]
    #[ignore = "manual release measurement"]
    fn quad_remesh_benchmark() {
        for n in [8, 16, 24] {
            let m = patch(n, true);
            let mut opt = options(n, n * n);
            opt.max_deviation = 0.05;
            opt.max_boundary_deviation = 0.05;
            let q = remesh_disk(&m, opt, GO).unwrap();
            eprintln!(
                "chart input_triangles={} report={:?}",
                m.triangles.len(),
                q.report()
            );
            let q = partition_triangles(&m, 30., GO).unwrap();
            eprintln!(
                "partition input_triangles={} report={:?}",
                m.triangles.len(),
                q.report()
            );
        }
    }
}
