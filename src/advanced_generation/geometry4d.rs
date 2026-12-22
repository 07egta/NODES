//! Four-dimensional wire geometry without changing the native 3D Value type.

use crate::engine::{cancelled, finite_point};
use crate::model::{Curve, MAX_ITEMS};

const LIMIT: f64 = 1e9;
const MIN_EDGE: f64 = 1e-3;
const MAX_EDGE: f64 = 1e6;

/// Ordered coordinate planes: XY, XZ, XW, YZ, YW, ZW.
pub const PLANES: [[usize; 2]; 6] = [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]];

#[derive(Clone, Debug, PartialEq)]
pub struct Wire4 {
    pub vertices: Vec<[f64; 4]>,
    pub edges: Vec<[usize; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    Orthographic,
    /// Eye at W=distance, image plane W=0. All points must be in front
    /// of the eye plane by a relative margin of at least 1e-12.
    Perspective {
        distance: f64,
    },
    /// Radially onto the 3-sphere through the point, then from the pole
    /// (0,0,0,r) to the W=0 space: xyz r/(r-w). The origin and directions
    /// within [`POLE_MARGIN`] of the pole are refused.
    Stereographic,
}

/// Smallest accepted `1 - w/r` of a stereographic projection. It bounds the
/// projected coordinates to about 45 r.
pub const POLE_MARGIN: f64 = 1e-3;

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedWire {
    pub vertices: Vec<[f64; 3]>,
    pub edges: Vec<[usize; 2]>,
    /// Number of edges whose projected endpoints coincide exactly.
    pub collapsed_edges: usize,
}

fn valid4(p: [f64; 4]) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() <= LIMIT)
}

fn validate_angles(angles: [f64; 6]) -> Result<(), String> {
    if angles
        .iter()
        .any(|a| !a.is_finite() || a.abs() > 1000. * std::f64::consts::TAU)
    {
        return Err("4D 回転角は有限なラジアン値（絶対値1000回転以下）です。".into());
    }
    Ok(())
}

fn coefficients(angles: [f64; 6]) -> [(f64, f64); 6] {
    angles.map(f64::sin_cos)
}

fn rotate(mut point: [f64; 4], coefficients: &[(f64, f64); 6]) -> Result<[f64; 4], String> {
    if !valid4(point) {
        return Err("4D 点の座標が無効です。".into());
    }
    for ([i, j], &(s, c)) in PLANES.into_iter().zip(coefficients) {
        let (a, b) = (point[i], point[j]);
        point[i] = c * a - s * b;
        point[j] = s * a + c * b;
    }
    if !valid4(point) {
        return Err("4D 回転結果の座標が範囲外です。".into());
    }
    Ok(point)
}

/// Apply six Givens rotations in the documented order (radians).
pub fn rotate4(point: [f64; 4], angles: [f64; 6]) -> Result<[f64; 4], String> {
    validate_angles(angles)?;
    rotate(point, &coefficients(angles))
}

fn valid_edge(edge: f64) -> Result<(), String> {
    if !(MIN_EDGE..=MAX_EDGE).contains(&edge) {
        return Err("4D 形状の辺長は 0.001～1000000 mm です。".into());
    }
    Ok(())
}

/// Centered tesseract with 16 vertices and 32 undirected edges.
/// Vertex index bits select the signs of X, Y, Z and W.
pub fn tesseract(edge: f64) -> Result<Wire4, String> {
    valid_edge(edge)?;
    let half = 0.5 * edge;
    let vertices = (0..16)
        .map(|id| std::array::from_fn(|axis| if id & (1 << axis) == 0 { -half } else { half }))
        .collect();
    let mut edges = Vec::with_capacity(32);
    for i in 0..16 {
        for axis in 0..4 {
            let j = i ^ (1 << axis);
            if i < j {
                edges.push([i, j]);
            }
        }
    }
    Ok(Wire4 { vertices, edges })
}

/// Centered regular 4-simplex: five vertices, ten equal edges.
/// The four columns form a Helmert orthonormal basis of sum-zero R^5.
pub fn simplex4(edge: f64) -> Result<Wire4, String> {
    valid_edge(edge)?;
    let scale = edge / 2f64.sqrt();
    let vertices = (0..5)
        .map(|row| {
            std::array::from_fn(|col| {
                let denominator = (((col + 1) * (col + 2)) as f64).sqrt();
                let coefficient = if row <= col {
                    1.
                } else if row == col + 1 {
                    -((col + 1) as f64)
                } else {
                    0.
                };
                scale * coefficient / denominator
            })
        })
        .collect();
    let mut edges = Vec::with_capacity(10);
    for a in 0..5 {
        for b in a + 1..5 {
            edges.push([a, b]);
        }
    }
    Ok(Wire4 { vertices, edges })
}

fn check_projection(projection: Projection) -> Result<(), String> {
    if let Projection::Perspective { distance } = projection
        && !(MIN_EDGE..=LIMIT).contains(&distance)
    {
        return Err("4D 透視投影の視点距離が範囲外です。".into());
    }
    Ok(())
}

fn project(point: [f64; 4], projection: Projection) -> Result<[f64; 3], String> {
    if !valid4(point) {
        return Err("4D 点の座標が無効です。".into());
    }
    let [x, y, z, w] = point;
    let scale = match projection {
        Projection::Orthographic | Projection::Stereographic => 1.,
        Projection::Perspective { distance } => {
            let denominator = distance - w;
            if denominator <= distance.max(1.) * 1e-12 {
                return Err("4D 透視投影の視点面・特異点・背面は投影できません。".into());
            }
            distance / denominator
        }
    };
    let p = [x * scale, y * scale, z * scale];
    if projection == Projection::Stereographic {
        return stereographic(point, x.hypot(y).hypot(z).hypot(w));
    }
    if !finite_point(p) {
        return Err("4D 投影の座標が範囲外です。".into());
    }
    Ok(p)
}

/// Stereographic image of the direction of `point` on the sphere of `radius`.
fn stereographic(point: [f64; 4], radius: f64) -> Result<[f64; 3], String> {
    let length = point[0].hypot(point[1]).hypot(point[2]).hypot(point[3]);
    if !(length.is_finite() && length > 0. && radius.is_finite() && radius > 0.) {
        return Err("原点はステレオ投影できません。".into());
    }
    let [x, y, z, w] = point.map(|v| v / length);
    if 1. - w < POLE_MARGIN {
        return Err(
            "ステレオ投影の投影極 (+W 方向) に近すぎます。4D 回転で頂点や辺を極から離してください。"
                .into(),
        );
    }
    let scale = radius / (1. - w);
    let p = [x * scale, y * scale, z * scale];
    if !finite_point(p) {
        return Err("4D 投影の座標が範囲外です。".into());
    }
    Ok(p)
}

/// The 4x4 rotation of [`rotate4`]: `matrix[row][column]`.
pub fn rotation_matrix(angles: [f64; 6]) -> Result<[[f64; 4]; 4], String> {
    validate_angles(angles)?;
    let coefficients = coefficients(angles);
    let mut matrix = [[0.; 4]; 4];
    for column in 0..4 {
        let mut unit = [0.; 4];
        unit[column] = 1.;
        for (row, value) in rotate(unit, &coefficients)?.into_iter().enumerate() {
            matrix[row][column] = value;
        }
    }
    Ok(matrix)
}

/// The regular convex 4-polytopes offered here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Tesseract,
    Cell5,
    Cell16,
    Cell24,
}

/// A 3D cell (facet): its outward normal and its vertex numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell4 {
    pub normal: [f64; 4],
    pub vertices: Vec<usize>,
}

/// A centred regular 4-polytope. `edges` are in `wire`; all have length `edge`.
#[derive(Clone, Debug, PartialEq)]
pub struct Polytope4 {
    pub wire: Wire4,
    pub faces: Vec<Vec<usize>>,
    pub cells: Vec<Cell4>,
    edge: f64,
}

fn dot4(a: [f64; 4], b: [f64; 4]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// All sign choices (±1,±1,±1,±1).
fn sign_vectors() -> impl Iterator<Item = [f64; 4]> {
    (0..16).map(|id| std::array::from_fn(|axis| if id & (1 << axis) == 0 { -1. } else { 1. }))
}

/// Both unit vectors of every axis.
fn axis_vectors() -> impl Iterator<Item = [f64; 4]> {
    (0..8).map(|id| {
        let mut v = [0.; 4];
        v[id / 2] = if id % 2 == 0 { -1. } else { 1. };
        v
    })
}

/// Build a polytope. The vertices of a cell are those furthest along its
/// normal; a face is what two cells share when that is at least a triangle.
pub fn polytope(shape: Shape, edge: f64) -> Result<Polytope4, String> {
    valid_edge(edge)?;
    let a = edge / 2f64.sqrt();
    let (wire, normals): (Wire4, Vec<[f64; 4]>) = match shape {
        Shape::Tesseract => (tesseract(edge)?, axis_vectors().collect()),
        Shape::Cell5 => {
            let wire = simplex4(edge)?;
            let normals = wire.vertices.iter().map(|v| v.map(|x| -x)).collect();
            (wire, normals)
        }
        Shape::Cell16 | Shape::Cell24 => {
            let vertices: Vec<[f64; 4]> = if shape == Shape::Cell16 {
                axis_vectors().map(|v| v.map(|x| x * a)).collect()
            } else {
                let mut vertices = Vec::with_capacity(24);
                for [i, j] in PLANES {
                    for (si, sj) in [(-a, -a), (-a, a), (a, -a), (a, a)] {
                        let mut v = [0.; 4];
                        v[i] = si;
                        v[j] = sj;
                        vertices.push(v);
                    }
                }
                vertices
            };
            // Edges join the closest pairs.
            let mut edges = Vec::with_capacity(96);
            for i in 0..vertices.len() {
                for j in i + 1..vertices.len() {
                    let d: [f64; 4] = std::array::from_fn(|k| vertices[i][k] - vertices[j][k]);
                    if (dot4(d, d) - edge * edge).abs() <= 1e-9 * edge * edge {
                        edges.push([i, j]);
                    }
                }
            }
            let normals = if shape == Shape::Cell16 {
                sign_vectors().collect()
            } else {
                axis_vectors()
                    .chain(sign_vectors().map(|v| v.map(|x| x / 2.)))
                    .collect()
            };
            (Wire4 { vertices, edges }, normals)
        }
    };
    let cells: Vec<Cell4> = normals
        .into_iter()
        .map(|normal| {
            let height = wire
                .vertices
                .iter()
                .map(|&v| dot4(normal, v))
                .fold(f64::NEG_INFINITY, f64::max);
            let slack = 1e-9 * edge * dot4(normal, normal).sqrt();
            let vertices = (0..wire.vertices.len())
                .filter(|&i| dot4(normal, wire.vertices[i]) >= height - slack)
                .collect();
            Cell4 { normal, vertices }
        })
        .collect();
    let mut faces = Vec::new();
    for (i, first) in cells.iter().enumerate() {
        for second in &cells[i + 1..] {
            let shared: Vec<usize> = first
                .vertices
                .iter()
                .copied()
                .filter(|v| second.vertices.contains(v))
                .collect();
            if shared.len() >= 3 {
                faces.push(shared);
            }
        }
    }
    Ok(Polytope4 {
        wire,
        faces,
        cells,
        edge,
    })
}

/// A closed, outward-oriented triangle surface.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit3(a: [f64; 3]) -> Option<[f64; 3]> {
    let length = a[0].hypot(a[1]).hypot(a[2]);
    (length.is_finite() && length > 1e-12).then(|| a.map(|x| x / length))
}

impl Polytope4 {
    /// Cut the rotated polytope by the hyperplane W = `w` and return the XYZ
    /// surface of the solid section. Vertices within 1e-6 edge lengths of the
    /// hyperplane are taken to lie on it, so no sliver thinner than that
    /// reaches the mesh. A miss, or contact in only a point, edge or face, is
    /// an empty section.
    pub fn section(
        &self,
        angles: [f64; 6],
        w: f64,
        stop: &dyn Fn() -> bool,
    ) -> Result<Section, String> {
        cancelled(stop)?;
        validate_angles(angles)?;
        if !(w.is_finite() && w.abs() <= LIMIT) {
            return Err("断面の W 位置が無効です。".into());
        }
        let coefficients = coefficients(angles);
        let mut rotated = Vec::with_capacity(self.wire.vertices.len());
        for &v in &self.wire.vertices {
            rotated.push(rotate(v, &coefficients)?);
        }
        let tolerance = 1e-6 * self.edge;
        let side: Vec<i8> = rotated
            .iter()
            .map(|p| {
                let d = p[3] - w;
                if d > tolerance {
                    1
                } else if d < -tolerance {
                    -1
                } else {
                    0
                }
            })
            .collect();
        let mut points: Vec<[f64; 3]> = Vec::new();
        let mut on_vertex = vec![None; rotated.len()];
        for (i, p) in rotated.iter().enumerate() {
            if side[i] == 0 {
                on_vertex[i] = Some(points.len());
                points.push([p[0], p[1], p[2]]);
            }
        }
        let mut crossings = Vec::new();
        for &[a, b] in &self.wire.edges {
            if side[a] * side[b] < 0 {
                let (p, q) = (rotated[a], rotated[b]);
                let t = (p[3] - w) / (p[3] - q[3]);
                crossings.push(([a, b], points.len()));
                points.push(std::array::from_fn(|i| p[i] + (q[i] - p[i]) * t));
            }
        }
        let mut polygons = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for cell in &self.cells {
            cancelled(stop)?;
            // A cell lying in the hyperplane is the section itself; its faces
            // come from the neighbouring cells.
            if cell.vertices.iter().all(|&v| side[v] == 0) {
                continue;
            }
            let inside = |v: &usize| cell.vertices.contains(v);
            let mut ids: Vec<usize> = cell.vertices.iter().filter_map(|&v| on_vertex[v]).collect();
            ids.extend(
                crossings
                    .iter()
                    .filter(|([a, b], _)| inside(a) && inside(b))
                    .map(|&(_, id)| id),
            );
            if ids.len() < 3 {
                continue;
            }
            let mut key = ids.clone();
            key.sort_unstable();
            if !seen.insert(key) {
                continue;
            }
            // Counter-clockwise about the outward normal of the cell.
            let normal = rotate(cell.normal, &coefficients)?;
            let centre: [f64; 3] = std::array::from_fn(|i| {
                ids.iter().map(|&id| points[id][i]).sum::<f64>() / ids.len() as f64
            });
            let (Some(n), Some(u)) = (
                unit3([normal[0], normal[1], normal[2]]),
                unit3(sub3(points[ids[0]], centre)),
            ) else {
                return Err("4D 断面の面の向きを決められません。".into());
            };
            let v = cross3(n, u);
            let angle = |id: usize| {
                let d = sub3(points[id], centre);
                dot3(d, v).atan2(dot3(d, u))
            };
            ids.sort_by(|&a, &b| angle(a).total_cmp(&angle(b)));
            polygons.push(ids);
        }
        // Fewer than four faces cannot enclose a volume.
        if polygons.len() < 4 {
            return Ok(Section::default());
        }
        let mut remap = vec![None; points.len()];
        let mut section = Section::default();
        let mut half_edges = std::collections::BTreeSet::new();
        for polygon in polygons {
            let mut ids = Vec::with_capacity(polygon.len());
            for id in polygon {
                let new = *remap[id].get_or_insert_with(|| {
                    section.vertices.push(points[id]);
                    (section.vertices.len() - 1) as u32
                });
                ids.push(new);
            }
            for i in 1..ids.len() - 1 {
                let t = [ids[0], ids[i], ids[i + 1]];
                for k in 0..3 {
                    if !half_edges.insert((t[k], t[(k + 1) % 3])) {
                        return Err(
                            "4D 断面が閉じた面になりません。W 位置を少しずらしてください。".into(),
                        );
                    }
                }
                section.triangles.push(t);
            }
        }
        if half_edges
            .iter()
            .any(|&(a, b)| !half_edges.contains(&(b, a)))
        {
            return Err("4D 断面が閉じた面になりません。W 位置を少しずらしてください。".into());
        }
        Ok(section)
    }
}

/// Projection can distort length. Orthographic projection may collapse W edges.
pub fn project4(point: [f64; 4], projection: Projection) -> Result<[f64; 3], String> {
    check_projection(projection)?;
    project(point, projection)
}

impl Wire4 {
    /// Rotate and project a bounded wire while retaining every edge index.
    /// No vertex welding or hidden clipping is performed.
    pub fn project(
        &self,
        angles: [f64; 6],
        projection: Projection,
        stop: &dyn Fn() -> bool,
    ) -> Result<ProjectedWire, String> {
        cancelled(stop)?;
        validate_angles(angles)?;
        check_projection(projection)?;
        if self.vertices.is_empty()
            || self.vertices.len() > MAX_ITEMS
            || self.edges.len() > MAX_ITEMS
            || self
                .edges
                .iter()
                .any(|&[a, b]| a == b || a >= self.vertices.len() || b >= self.vertices.len())
        {
            return Err("4D ワイヤの頂点・辺番号または容量が無効です。".into());
        }
        let coefficients = coefficients(angles);
        let mut vertices = Vec::with_capacity(self.vertices.len());
        for &point in &self.vertices {
            cancelled(stop)?;
            vertices.push(project(rotate(point, &coefficients)?, projection)?);
        }
        let mut collapsed_edges = 0;
        for &[a, b] in &self.edges {
            cancelled(stop)?;
            if vertices[a] == vertices[b] {
                collapsed_edges += 1;
            }
        }
        Ok(ProjectedWire {
            vertices,
            edges: self.edges.clone(),
            collapsed_edges,
        })
    }
}

impl ProjectedWire {
    /// Convert non-collapsed edges to ordinary native open curves.
    /// Collapsed edge count is reported separately; no deduplication.
    pub fn curves(&self, stop: &dyn Fn() -> bool) -> Result<Vec<Curve>, String> {
        cancelled(stop)?;
        if self.vertices.len() > MAX_ITEMS || self.edges.len() > MAX_ITEMS {
            return Err("投影ワイヤが容量上限を超えます。".into());
        }
        let mut curves = Vec::with_capacity(self.edges.len());
        for &[a, b] in &self.edges {
            cancelled(stop)?;
            let p = *self.vertices.get(a).ok_or("辺の頂点番号が無効です。")?;
            let q = *self.vertices.get(b).ok_or("辺の頂点番号が無効です。")?;
            if !finite_point(p) || !finite_point(q) {
                return Err("投影ワイヤの座標が無効です。".into());
            }
            if p != q {
                curves.push(Curve {
                    points: vec![p, q],
                    closed: false,
                    geometry: None,
                });
            }
        }
        Ok(curves)
    }
}

/// Graph nodes of this module. One wire node and one section node.
pub mod nodes {
    use super::*;
    use crate::engine::num;
    use crate::model::{DataType, InputSpec, Mesh, NodeKind, NodeSpec, Value, i, n};
    use std::collections::BTreeSet;
    use std::sync::Arc;

    /// Segments per edge of a stereographic image, whose edges are arcs.
    const ARC_SEGMENTS: usize = 24;

    const SHAPE: InputSpec = i(
        "shape",
        "形 (0:超立方体 1:5胞体 2:16胞体 3:24胞体)",
        0.,
        0.,
        3.,
    );
    const EDGE: InputSpec = n("edge", "辺の長さ (mm)", 30., MIN_EDGE, MAX_EDGE, 1.);
    const fn angle(key: &'static str, label: &'static str) -> InputSpec {
        n(key, label, 0., -360000., 360000., 1.)
    }
    const XY: InputSpec = angle("xy", "XY回転 (度)");
    const XZ: InputSpec = angle("xz", "XZ回転 (度)");
    const XW: InputSpec = angle("xw", "XW回転 (度)");
    const YZ: InputSpec = angle("yz", "YZ回転 (度)");
    const YW: InputSpec = angle("yw", "YW回転 (度)");
    const ZW: InputSpec = angle("zw", "ZW回転 (度)");

    static WIRE: NodeSpec = NodeSpec {
        label: "4D形状の辺",
        category: "曲線",
        keywords: "4d tesseract hypercube 5-cell 16-cell 24-cell polytope projection stereographic 4次元 超立方体 正多胞体 投影 ステレオ 透視 回転",
        description: "4次元の正多胞体を6つの座標平面で回転し（XY, XZ, XW, YZ, YW, ZW の順）、辺を3次元の曲線にします。投影は 0:正投影 1:透視（視点は W=視点距離） 2:ステレオ（球面に置き +W の極から投影。辺は弧になります）。重なる辺は1本にまとめます。パイプにつなぐと印刷用の骨組みになります（交差部はブーリアン結合しません）。",
        inputs: &[
            SHAPE,
            EDGE,
            XY,
            XZ,
            XW,
            YZ,
            YW,
            ZW,
            i("projection", "投影 (0:正 1:透視 2:ステレオ)", 1., 0., 2.),
            n("distance", "透視の視点距離 (mm)", 60., MIN_EDGE, LIMIT, 1.),
        ],
        output: DataType::Curve,
    };
    static SECTION: NodeSpec = NodeSpec {
        label: "4D超平面断面",
        category: "立体",
        keywords: "4d cross section slice hyperplane tesseract 4次元 超立方体 断面 切断 超平面",
        description: "回転した4次元正多胞体を超平面 W=指定値 で切り、断面の閉じたメッシュを作ります。超平面が外れるか、点・辺・面で触れるだけなら出力は空です。超平面から辺の100万分の1以内の頂点は、超平面上とみなします。",
        inputs: &[
            SHAPE,
            EDGE,
            XY,
            XZ,
            XW,
            YZ,
            YW,
            ZW,
            n("w", "切る位置 W (mm)", 0., -LIMIT, LIMIT, 0.5),
        ],
        output: DataType::Mesh,
    };

    pub fn is_kind(kind: NodeKind) -> bool {
        matches!(kind, NodeKind::Geometry4dWire | NodeKind::Geometry4dSection)
    }

    pub fn spec(kind: NodeKind) -> &'static NodeSpec {
        if kind == NodeKind::Geometry4dSection {
            &SECTION
        } else {
            &WIRE
        }
    }

    fn choice(a: &[&Value], at: usize, count: usize) -> Result<usize, String> {
        let x = num(a, at)?;
        if !(x.fract() == 0. && x >= 0. && x < count as f64) {
            return Err("形と投影は一覧の番号（整数）で指定してください。".into());
        }
        Ok(x as usize)
    }

    pub fn run_item(
        kind: NodeKind,
        a: &[&Value],
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Value>, String> {
        cancelled(stop)?;
        let shape =
            [Shape::Tesseract, Shape::Cell5, Shape::Cell16, Shape::Cell24][choice(a, 0, 4)?];
        let solid = polytope(shape, num(a, 1)?)?;
        let mut angles = [0.; 6];
        for (k, value) in angles.iter_mut().enumerate() {
            *value = num(a, 2 + k)?.to_radians();
        }
        if kind == NodeKind::Geometry4dSection {
            let section = solid.section(angles, num(a, 8)?, stop)?;
            if section.triangles.is_empty() {
                return Ok(Vec::new());
            }
            return Ok(vec![Value::Mesh(Arc::new(Mesh {
                vertices: section.vertices,
                triangles: section.triangles,
            }))]);
        }
        let projection = match choice(a, 8, 3)? {
            0 => Projection::Orthographic,
            1 => Projection::Perspective {
                distance: num(a, 9)?,
            },
            _ => Projection::Stereographic,
        };
        edge_curves(&solid.wire, angles, projection, stop)
    }

    fn edge_curves(
        wire: &Wire4,
        angles: [f64; 6],
        projection: Projection,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Value>, String> {
        validate_angles(angles)?;
        check_projection(projection)?;
        let coefficients = coefficients(angles);
        // Coincident images (orthographic overlaps) would give stacked pipes.
        let mut seen = BTreeSet::new();
        let key = |p: [f64; 3]| p.map(|x| (x * 1e6).round() as i64);
        let mut curves = Vec::with_capacity(wire.edges.len());
        for &[from, to] in &wire.edges {
            cancelled(stop)?;
            let p = rotate(wire.vertices[from], &coefficients)?;
            let q = rotate(wire.vertices[to], &coefficients)?;
            let points = if projection == Projection::Stereographic {
                let radius = dot4(p, p).sqrt();
                (0..=ARC_SEGMENTS)
                    .map(|k| {
                        let t = k as f64 / ARC_SEGMENTS as f64;
                        stereographic(std::array::from_fn(|i| p[i] + (q[i] - p[i]) * t), radius)
                    })
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                vec![project(p, projection)?, project(q, projection)?]
            };
            let (first, last) = (key(points[0]), key(points[points.len() - 1]));
            let middle = key(points[points.len() / 2]);
            let collapsed = first == last && first == middle;
            if !collapsed && seen.insert((first.min(last), middle, first.max(last))) {
                curves.push(Value::Curve(Arc::new(Curve {
                    points,
                    closed: false,
                    geometry: None,
                })));
            }
        }
        Ok(curves)
    }
}
