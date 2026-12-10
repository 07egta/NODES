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
}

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
        Projection::Orthographic => 1.,
        Projection::Perspective { distance } => {
            let denominator = distance - w;
            if denominator <= distance.max(1.) * 1e-12 {
                return Err("4D 透視投影の視点面・特異点・背面は投影できません。".into());
            }
            distance / denominator
        }
    };
    let p = [x * scale, y * scale, z * scale];
    if !finite_point(p) {
        return Err("4D 投影の座標が範囲外です。".into());
    }
    Ok(p)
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
