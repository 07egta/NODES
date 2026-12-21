//! Typed, geometry-independent vertex and triangle attributes.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! The existing graph Mesh remains unchanged. An attributed mesh owns an Arc
//! to immutable geometry and shares individual validated columns when cloned.
//! No renderer, importer, topology editor or spatial-search implementation is
//! involved. All face indices refer to triangles in the original mesh order.

use crate::model::Mesh;
use std::collections::BTreeMap;
use std::sync::Arc;

pub type Normal = [f64; 3];
/// Unit XYZ direction and handedness (+1 or -1).
pub type Tangent = [f64; 4];
pub type Uv = [f64; 2];
/// Linear RGBA, each component in [0, 1].
pub type Color = [f64; 4];

/// Limit user-defined columns independently of the geometry size.
pub const MAX_FACE_SCALARS: usize = 32;
const MAX_NAME_BYTES: usize = 128;
const WEIGHT_TOLERANCE: f64 = 1e-12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttributeError {
    Length {
        column: &'static str,
        expected: usize,
        actual: usize,
    },
    InvalidValue {
        column: &'static str,
        index: usize,
    },
    Index {
        domain: &'static str,
        index: usize,
        count: usize,
    },
    Missing(&'static str),
    MissingFaceScalar(String),
    InvalidName,
    TooManyFaceScalars,
    InvalidWeights,
    IncompatibleTangents,
    UndefinedDirection,
    IsolatedVertex(usize),
    Allocation,
    Cancelled,
}

impl std::fmt::Display for AttributeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Length {
                column,
                expected,
                actual,
            } => write!(f, "{column}: expected {expected} elements, got {actual}"),
            Self::InvalidValue { column, index } => {
                write!(f, "{column}: invalid value at index {index}")
            }
            Self::Index {
                domain,
                index,
                count,
            } => write!(f, "{domain}: index {index} outside 0..{count}"),
            Self::Missing(column) => write!(f, "{column}: attribute is absent"),
            Self::MissingFaceScalar(name) => write!(f, "face scalar {name:?} is absent"),
            Self::InvalidName => write!(f, "invalid face scalar name"),
            Self::TooManyFaceScalars => write!(f, "too many face scalar columns"),
            Self::InvalidWeights => write!(f, "invalid barycentric weights"),
            Self::IncompatibleTangents => write!(f, "cannot interpolate mixed tangent handedness"),
            Self::UndefinedDirection => write!(f, "interpolated direction is zero or invalid"),
            Self::IsolatedVertex(index) => write!(f, "vertex {index} has no incident triangle"),
            Self::Allocation => write!(f, "attribute allocation failed"),
            Self::Cancelled => write!(f, "mesh attribute operation cancelled"),
        }
    }
}

impl std::error::Error for AttributeError {}

pub type AttributeResult<T> = std::result::Result<T, AttributeError>;
type Result<T> = AttributeResult<T>;
type Column<T> = Option<Arc<Vec<T>>>;

fn tick(index: usize, stop: &dyn Fn() -> bool) -> Result<()> {
    if index.is_multiple_of(1024) && stop() {
        return Err(AttributeError::Cancelled);
    }
    Ok(())
}

fn check_length(column: &'static str, expected: usize, actual: usize) -> Result<()> {
    if expected != actual {
        return Err(AttributeError::Length {
            column,
            expected,
            actual,
        });
    }
    Ok(())
}

fn check_index(domain: &'static str, index: usize, count: usize) -> Result<()> {
    if index >= count {
        return Err(AttributeError::Index {
            domain,
            index,
            count,
        });
    }
    Ok(())
}

fn finite<const N: usize>(v: [f64; N]) -> bool {
    v.iter().all(|x| x.is_finite())
}

// Scale first, so a direction of size 1e-300 or 1e300 is not lost by squaring.
fn unit(v: Normal) -> Option<Normal> {
    if !finite(v) {
        return None;
    }
    let scale = v.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    if scale == 0.0 {
        return None;
    }
    let w = v.map(|x| x / scale);
    let length = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    Some(w.map(|x| x / length))
}

fn valid_tangent(v: Tangent) -> Option<Tangent> {
    if v[3] != 1.0 && v[3] != -1.0 {
        return None;
    }
    let [x, y, z] = unit([v[0], v[1], v[2]])?;
    Some([x, y, z, v[3]])
}

fn valid_uv(v: Uv) -> Option<Uv> {
    finite(v).then_some(v)
}

fn valid_color(v: Color) -> Option<Color> {
    v.iter().all(|x| (0.0..=1.0).contains(x)).then_some(v)
}

fn valid_scalar(v: f64) -> Option<f64> {
    v.is_finite().then_some(v)
}

fn validated<T: Copy>(
    mut values: Vec<T>,
    expected: usize,
    column: &'static str,
    validate: fn(T) -> Option<T>,
    stop: &dyn Fn() -> bool,
) -> Result<Arc<Vec<T>>> {
    tick(0, stop)?;
    check_length(column, expected, values.len())?;
    for (index, value) in values.iter_mut().enumerate() {
        tick(index, stop)?;
        *value = validate(*value).ok_or(AttributeError::InvalidValue { column, index })?;
    }
    tick(0, stop)?;
    Ok(Arc::new(values))
}

fn build<T>(
    count: usize,
    stop: &dyn Fn() -> bool,
    mut f: impl FnMut(usize) -> Result<T>,
) -> Result<Vec<T>> {
    tick(0, stop)?;
    let mut out = Vec::new();
    out.try_reserve_exact(count)
        .map_err(|_| AttributeError::Allocation)?;
    for i in 0..count {
        tick(i, stop)?;
        out.push(f(i)?);
    }
    tick(0, stop)?;
    Ok(out)
}

/// Weights in triangle corner order. Negative, non-finite and extrapolating
/// weights are rejected. Sum must be within 1e-12 of one, then is normalized.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Barycentric([f64; 3]);

impl Barycentric {
    pub fn new(weights: [f64; 3]) -> Result<Self> {
        if !weights.iter().all(|w| (0.0..=1.0).contains(w)) {
            return Err(AttributeError::InvalidWeights);
        }
        let sum = weights.iter().sum::<f64>();
        if (sum - 1.0).abs() > WEIGHT_TOLERANCE {
            return Err(AttributeError::InvalidWeights);
        }
        Ok(Self(weights.map(|w| w / sum)))
    }

    pub fn weights(self) -> [f64; 3] {
        self.0
    }
}

/// Explicit correspondence; triangle sources interpolate vertex columns,
/// never face columns. Correspondence construction (nearest/projected/etc.)
/// belongs to the caller, not to this attribute layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VertexSource {
    Vertex(usize),
    Triangle { face: usize, weights: Barycentric },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VertexSample {
    pub normal: Option<Normal>,
    pub tangent: Option<Tangent>,
    pub uv: Option<Uv>,
    pub color: Option<Color>,
}

/// An immutable geometry handle plus independently replaceable attribute columns.
/// Absent columns are None, including on an empty mesh; an explicitly present
/// empty column is Some(&[]). No automatic defaults or topology mutation.
/// Cloning shares both geometry and existing column allocations.
#[derive(Clone, Debug)]
pub struct AttributedMesh {
    mesh: Arc<Mesh>,
    vertex_normals: Column<Normal>,
    face_normals: Column<Normal>,
    tangents: Column<Tangent>,
    uvs: Column<Uv>,
    colors: Column<Color>,
    face_scalars: BTreeMap<String, Arc<Vec<f64>>>,
}

// All setters validate before replacing a column, so errors/cancellation never
// change the previous value. A moved Vec is normalized in place, not copied.
macro_rules! column_methods {
    ($get:ident, $set:ident, $clear:ident, $field:ident, $ty:ty, $count:ident, $validate:ident $(,)?) => {
        pub fn $get(&self) -> Option<&[$ty]> {
            self.$field.as_deref().map(Vec::as_slice)
        }

        pub fn $set(&mut self, values: Vec<$ty>, stop: &dyn Fn() -> bool) -> Result<()> {
            let next = validated(values, self.$count(), stringify!($field), $validate, stop)?;
            self.$field = Some(next);
            Ok(())
        }

        pub fn $clear(&mut self) -> bool {
            self.$field.take().is_some()
        }
    };
}

impl AttributedMesh {
    pub fn new(mesh: Arc<Mesh>, stop: &dyn Fn() -> bool) -> Result<Self> {
        tick(0, stop)?;
        for (index, point) in mesh.vertices.iter().enumerate() {
            tick(index, stop)?;
            if !finite(*point) {
                return Err(AttributeError::InvalidValue {
                    column: "vertices",
                    index,
                });
            }
        }
        for (i, triangle) in mesh.triangles.iter().enumerate() {
            tick(i, stop)?;
            for &v in triangle {
                check_index("vertex", v as usize, mesh.vertices.len())?;
            }
        }
        tick(0, stop)?;
        Ok(Self {
            mesh,
            vertex_normals: None,
            face_normals: None,
            tangents: None,
            uvs: None,
            colors: None,
            face_scalars: BTreeMap::new(),
        })
    }

    pub fn mesh(&self) -> &Arc<Mesh> {
        &self.mesh
    }

    pub fn vertex_count(&self) -> usize {
        self.mesh.vertices.len()
    }

    pub fn face_count(&self) -> usize {
        self.mesh.triangles.len()
    }

    column_methods!(
        vertex_normals,
        set_vertex_normals,
        clear_vertex_normals,
        vertex_normals,
        Normal,
        vertex_count,
        unit,
    );
    column_methods!(
        face_normals,
        set_face_normals,
        clear_face_normals,
        face_normals,
        Normal,
        face_count,
        unit,
    );
    column_methods!(
        tangents,
        set_tangents,
        clear_tangents,
        tangents,
        Tangent,
        vertex_count,
        valid_tangent,
    );
    column_methods!(uvs, set_uvs, clear_uvs, uvs, Uv, vertex_count, valid_uv,);
    column_methods!(
        colors,
        set_colors,
        clear_colors,
        colors,
        Color,
        vertex_count,
        valid_color,
    );

    pub fn face_scalar(&self, name: &str) -> Option<&[f64]> {
        self.face_scalars.get(name).map(|values| values.as_slice())
    }

    pub fn face_scalar_names(&self) -> impl Iterator<Item = &str> {
        self.face_scalars.keys().map(String::as_str)
    }

    pub fn set_face_scalar(
        &mut self,
        name: &str,
        values: Vec<f64>,
        stop: &dyn Fn() -> bool,
    ) -> Result<()> {
        if name.is_empty()
            || name.len() > MAX_NAME_BYTES
            || name.trim() != name
            || name.chars().any(char::is_control)
        {
            return Err(AttributeError::InvalidName);
        }
        if !self.face_scalars.contains_key(name) && self.face_scalars.len() >= MAX_FACE_SCALARS {
            return Err(AttributeError::TooManyFaceScalars);
        }
        let next = validated(values, self.face_count(), "face_scalar", valid_scalar, stop)?;
        self.face_scalars.insert(name.to_owned(), next);
        Ok(())
    }

    pub fn clear_face_scalar(&mut self, name: &str) -> bool {
        self.face_scalars.remove(name).is_some()
    }

    pub fn vertex_at(&self, vertex: usize) -> Result<VertexSample> {
        check_index("vertex", vertex, self.vertex_count())?;
        Ok(VertexSample {
            normal: self.vertex_normals().map(|x| x[vertex]),
            tangent: self.tangents().map(|x| x[vertex]),
            uv: self.uvs().map(|x| x[vertex]),
            color: self.colors().map(|x| x[vertex]),
        })
    }

    pub fn face_normal_at(&self, face: usize) -> Result<Normal> {
        check_index("face", face, self.face_count())?;
        Ok(self
            .face_normals()
            .ok_or(AttributeError::Missing("face_normals"))?[face])
    }

    /// Piecewise constant triangle attribute, not a vertex interpolation.
    pub fn face_scalar_at(&self, name: &str, face: usize) -> Result<f64> {
        check_index("face", face, self.face_count())?;
        Ok(self
            .face_scalar(name)
            .ok_or_else(|| AttributeError::MissingFaceScalar(name.to_owned()))?[face])
    }

    /// Barycentric interpolation on one triangle. Missing columns stay None.
    /// Direction columns are renormalized; mixed tangent handedness with
    /// nonzero weight is rejected rather than creating a bogus tangent.
    pub fn interpolate_vertex(&self, face: usize, weights: Barycentric) -> Result<VertexSample> {
        check_index("face", face, self.face_count())?;
        let source = VertexSource::Triangle { face, weights };
        Ok(VertexSample {
            normal: self
                .vertex_normals()
                .map(|x| self.sample(x, source, blend_normal))
                .transpose()?,
            tangent: self
                .tangents()
                .map(|x| self.sample(x, source, blend_tangent))
                .transpose()?,
            uv: self
                .uvs()
                .map(|x| self.sample(x, source, blend_array))
                .transpose()?,
            color: self
                .colors()
                .map(|x| self.sample(x, source, blend_color))
                .transpose()?,
        })
    }

    /// Sample a single present vertex column without being affected by
    /// undefined directions or seams in another column.
    pub fn interpolate_normal(&self, face: usize, weights: Barycentric) -> Result<Normal> {
        self.sample_attribute(
            face,
            weights,
            self.vertex_normals(),
            "vertex_normals",
            blend_normal,
        )
    }

    pub fn interpolate_tangent(&self, face: usize, weights: Barycentric) -> Result<Tangent> {
        self.sample_attribute(face, weights, self.tangents(), "tangents", blend_tangent)
    }

    pub fn interpolate_uv(&self, face: usize, weights: Barycentric) -> Result<Uv> {
        self.sample_attribute(face, weights, self.uvs(), "uvs", blend_array)
    }

    pub fn interpolate_color(&self, face: usize, weights: Barycentric) -> Result<Color> {
        self.sample_attribute(face, weights, self.colors(), "colors", blend_color)
    }

    fn sample_attribute<T: Copy>(
        &self,
        face: usize,
        weights: Barycentric,
        column: Option<&[T]>,
        name: &'static str,
        blend: fn([T; 3], [f64; 3]) -> Result<T>,
    ) -> Result<T> {
        check_index("face", face, self.face_count())?;
        self.sample(
            column.ok_or(AttributeError::Missing(name))?,
            VertexSource::Triangle { face, weights },
            blend,
        )
    }

    fn sample<T: Copy>(
        &self,
        column: &[T],
        source: VertexSource,
        blend: fn([T; 3], [f64; 3]) -> Result<T>,
    ) -> Result<T> {
        match source {
            VertexSource::Vertex(index) => Ok(column[index]),
            VertexSource::Triangle { face, weights } => {
                let corners = self.mesh.triangles[face].map(|v| column[v as usize]);
                let w = weights.weights();
                // Preserve exact authored values at corners, including signed zero.
                if let Some(i) =
                    (0..3).find(|&i| w[i] == 1.0 && w[(i + 1) % 3] == 0.0 && w[(i + 2) % 3] == 0.0)
                {
                    return Ok(corners[i]);
                }
                blend(corners, w)
            }
        }
    }

    fn transfer_vertex_column<T: Copy>(
        &self,
        column: Option<&[T]>,
        sources: &[VertexSource],
        blend: fn([T; 3], [f64; 3]) -> Result<T>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Column<T>> {
        column
            .map(|values| {
                build(sources.len(), stop, |i| {
                    self.sample(values, sources[i], blend)
                })
                .map(Arc::new)
            })
            .transpose()
    }

    /// Transfer every present column onto a target mesh. Each destination
    /// vertex has one explicit source vertex or triangle sample; each
    /// destination face has one source face. No geometry/attribute guessing,
    /// silent padding, face-number averaging or change of topology.
    /// O(V + F) validation plus O(V * vertex_columns + F * face_columns)
    /// copying, no pairwise search, no geometry copies or per-element heap allocations.
    pub fn transfer(
        &self,
        target: Arc<Mesh>,
        vertex_sources: &[VertexSource],
        face_sources: &[usize],
        stop: &dyn Fn() -> bool,
    ) -> Result<Self> {
        tick(0, stop)?;
        check_length(
            "vertex_sources",
            target.vertices.len(),
            vertex_sources.len(),
        )?;
        check_length("face_sources", target.triangles.len(), face_sources.len())?;
        let mut out = Self::new(target, stop)?;
        for (i, source) in vertex_sources.iter().enumerate() {
            tick(i, stop)?;
            match *source {
                VertexSource::Vertex(v) => check_index("source vertex", v, self.vertex_count())?,
                VertexSource::Triangle { face, .. } => {
                    check_index("source face", face, self.face_count())?
                }
            }
        }
        for (i, &face) in face_sources.iter().enumerate() {
            tick(i, stop)?;
            check_index("source face", face, self.face_count())?;
        }
        out.vertex_normals =
            self.transfer_vertex_column(self.vertex_normals(), vertex_sources, blend_normal, stop)?;
        out.tangents =
            self.transfer_vertex_column(self.tangents(), vertex_sources, blend_tangent, stop)?;
        out.uvs = self.transfer_vertex_column(self.uvs(), vertex_sources, blend_array, stop)?;
        out.colors =
            self.transfer_vertex_column(self.colors(), vertex_sources, blend_color, stop)?;
        if let Some(normals) = self.face_normals() {
            out.face_normals = Some(Arc::new(build(face_sources.len(), stop, |i| {
                Ok(normals[face_sources[i]])
            })?));
        }
        for (name, values) in &self.face_scalars {
            let mapped = build(face_sources.len(), stop, |i| Ok(values[face_sources[i]]))?;
            out.face_scalars.insert(name.clone(), Arc::new(mapped));
        }
        tick(0, stop)?;
        Ok(out)
    }

    /// Equal incident-face-weight average, in triangle order. A repeated index
    /// within one triangle is counted only once. Isolated vertices are errors.
    /// The online mean avoids accumulating an overflowing raw sum.
    pub fn face_scalar_to_vertices(&self, name: &str, stop: &dyn Fn() -> bool) -> Result<Vec<f64>> {
        let values = self
            .face_scalar(name)
            .ok_or_else(|| AttributeError::MissingFaceScalar(name.to_owned()))?;
        let mut means = build(self.vertex_count(), stop, |_| Ok(0.0_f64))?;
        let mut counts = build(self.vertex_count(), stop, |_| Ok(0_usize))?;
        for (face, triangle) in self.mesh.triangles.iter().enumerate() {
            tick(face, stop)?;
            for (corner, &vertex) in triangle.iter().enumerate() {
                if triangle[..corner].contains(&vertex) {
                    continue;
                }
                let v = vertex as usize;
                counts[v] += 1;
                let n = counts[v] as f64;
                means[v] = if counts[v] == 1 {
                    values[face]
                } else {
                    means[v] * ((n - 1.0) / n) + values[face] / n
                };
                if !means[v].is_finite() {
                    return Err(AttributeError::InvalidValue {
                        column: "face_scalar_mean",
                        index: v,
                    });
                }
            }
        }
        for (v, &n) in counts.iter().enumerate() {
            tick(v, stop)?;
            if n == 0 {
                return Err(AttributeError::IsolatedVertex(v));
            }
        }
        tick(0, stop)?;
        Ok(means)
    }

    /// Derive oriented triangle normals from geometry. Fails on undefined
    /// directions (degenerate triangles, or unrepresentable coordinate differences)
    /// instead of manufacturing normals. Existing normals remain on error.
    pub fn compute_face_normals(&mut self, stop: &dyn Fn() -> bool) -> Result<()> {
        let normals = build(self.face_count(), stop, |i| {
            let [a, b, c] = self.mesh.triangles[i].map(|v| self.mesh.vertices[v as usize]);
            let u = unit(std::array::from_fn(|j| b[j] - a[j]));
            let v = unit(std::array::from_fn(|j| c[j] - a[j]));
            let error = AttributeError::InvalidValue {
                column: "face_normal_geometry",
                index: i,
            };
            let [x, y, z] = u.ok_or_else(|| error.clone())?;
            let [p, q, r] = v.ok_or_else(|| error.clone())?;
            unit([y * r - z * q, z * p - x * r, x * q - y * p]).ok_or(error)
        })?;
        self.face_normals = Some(Arc::new(normals));
        Ok(())
    }
}

fn blend_array<const N: usize>(v: [[f64; N]; 3], w: [f64; 3]) -> Result<[f64; N]> {
    let out = std::array::from_fn(|j| v[0][j] * w[0] + v[1][j] * w[1] + v[2][j] * w[2]);
    if !finite(out) {
        return Err(AttributeError::InvalidValue {
            column: "interpolation",
            index: 0,
        });
    }
    Ok(out)
}

fn blend_normal(v: [Normal; 3], w: [f64; 3]) -> Result<Normal> {
    unit(blend_array(v, w)?).ok_or(AttributeError::UndefinedDirection)
}

fn blend_color(v: [Color; 3], w: [f64; 3]) -> Result<Color> {
    // Inputs and weights are validated; clamp only floating-point roundoff.
    Ok(blend_array(v, w)?.map(|x| x.clamp(0.0, 1.0)))
}

fn blend_tangent(v: [Tangent; 3], w: [f64; 3]) -> Result<Tangent> {
    let sign = v[w
        .iter()
        .position(|x| *x > 0.0)
        .ok_or(AttributeError::InvalidWeights)?][3];
    if (0..3).any(|i| w[i] > 0.0 && v[i][3] != sign) {
        return Err(AttributeError::IncompatibleTangents);
    }
    let xyz = v.map(|[x, y, z, _]| [x, y, z]);
    let [x, y, z] = blend_normal(xyz, w)?;
    Ok([x, y, z, sign])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn square() -> Arc<Mesh> {
        Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        })
    }

    fn populated() -> AttributedMesh {
        let mut m = AttributedMesh::new(square(), &|| false).unwrap();
        m.set_vertex_normals(vec![[0., 0., 2.]; 4], &|| false)
            .unwrap();
        m.compute_face_normals(&|| false).unwrap();
        m.set_tangents(vec![[2., 0., 0., 1.]; 4], &|| false)
            .unwrap();
        m.set_uvs(vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]], &|| false)
            .unwrap();
        m.set_colors(
            vec![
                [1., 0., 0., 1.],
                [0., 1., 0., 1.],
                [0., 0., 1., 1.],
                [1., 1., 1., 1.],
            ],
            &|| false,
        )
        .unwrap();
        m.set_face_scalar("thickness", vec![2., 6.], &|| false)
            .unwrap();
        m.set_face_scalar("temperature", vec![10., 20.], &|| false)
            .unwrap();
        m
    }

    #[test]
    fn missing_columns_and_invalid_geometry() {
        let m = AttributedMesh::new(square(), &|| false).unwrap();
        assert_eq!(m.vertex_at(0).unwrap(), VertexSample::default());
        assert_eq!(
            m.face_normal_at(0),
            Err(AttributeError::Missing("face_normals"))
        );
        assert!(matches!(
            m.face_scalar_at("unknown", 0),
            Err(AttributeError::MissingFaceScalar(_))
        ));
        assert!(matches!(m.vertex_at(4), Err(AttributeError::Index { .. })));
        let broken = Arc::new(Mesh {
            vertices: vec![[0.; 3]],
            triangles: vec![[0, 0, 1]],
        });
        assert!(matches!(
            AttributedMesh::new(broken, &|| false),
            Err(AttributeError::Index { .. })
        ));
        let invalid = Arc::new(Mesh {
            vertices: vec![[f64::NAN, 0., 0.]],
            triangles: vec![],
        });
        assert!(matches!(
            AttributedMesh::new(invalid, &|| false),
            Err(AttributeError::InvalidValue { .. })
        ));
        let mut empty = AttributedMesh::new(Arc::new(Mesh::default()), &|| false).unwrap();
        assert!(empty.uvs().is_none());
        empty.set_uvs(vec![], &|| false).unwrap();
        assert_eq!(empty.uvs(), Some(&[][..]));
    }

    #[test]
    fn setters_are_atomic_and_clones_share_geometry_and_columns() {
        let mut m = populated();
        let old = m.clone();
        assert!(Arc::ptr_eq(m.mesh(), old.mesh()));
        assert!(std::ptr::eq(m.uvs().unwrap(), old.uvs().unwrap()));
        assert!(matches!(
            m.set_uvs(vec![[0.; 2]; 3], &|| false),
            Err(AttributeError::Length { .. })
        ));
        assert!(m.set_uvs(vec![[f64::INFINITY, 0.]; 4], &|| false).is_err());
        assert!(m.set_colors(vec![[0., 0., 2., 1.]; 4], &|| false).is_err());
        assert!(m.set_vertex_normals(vec![[0.; 3]; 4], &|| false).is_err());
        assert!(
            m.set_tangents(vec![[1., 0., 0., 0.]; 4], &|| false)
                .is_err()
        );
        assert!(
            m.set_face_normals(vec![[0., 0., 1.]; 4], &|| false)
                .is_err()
        );
        assert!(
            m.set_face_scalar("thickness", vec![1., f64::NAN], &|| false)
                .is_err()
        );
        assert!(m.set_face_scalar("", vec![1., 2.], &|| false).is_err());
        assert_eq!(
            m.set_uvs(vec![[2.; 2]; 4], &|| true),
            Err(AttributeError::Cancelled)
        );
        assert_eq!(m.uvs(), old.uvs());
        assert_eq!(m.colors(), old.colors());
        assert_eq!(m.face_scalar("thickness"), old.face_scalar("thickness"));
        m.set_uvs(vec![[2.; 2]; 4], &|| false).unwrap();
        assert_ne!(m.uvs(), old.uvs());
        assert!(m.clear_uvs());
        assert!(!m.clear_uvs());
        assert!(m.clear_face_scalar("temperature"));
        assert!(old.face_scalar("temperature").is_some());
    }

    #[test]
    fn weighted_samples_and_face_values() {
        let m = populated();
        let s = m
            .interpolate_vertex(0, Barycentric::new([0.25, 0.25, 0.5]).unwrap())
            .unwrap();
        assert_eq!(s.normal, Some([0., 0., 1.]));
        assert_eq!(s.tangent, Some([1., 0., 0., 1.]));
        assert_eq!(s.uv, Some([0.75, 0.5]));
        assert_eq!(s.color, Some([0.25, 0.25, 0.5, 1.]));
        assert_eq!(m.face_normal_at(1).unwrap(), [0., 0., 1.]);
        assert_eq!(m.face_scalar_at("thickness", 1).unwrap(), 6.);
        assert_eq!(
            m.face_scalar_to_vertices("thickness", &|| false).unwrap(),
            vec![4., 2., 4., 6.]
        );
        for bad in [
            [-0.1, 0.5, 0.6],
            [0.1, 0.2, 0.3],
            [f64::NAN, 0., 1.],
            [0.; 3],
        ] {
            assert_eq!(Barycentric::new(bad), Err(AttributeError::InvalidWeights));
        }
        assert!(
            m.interpolate_vertex(2, Barycentric::new([1., 0., 0.]).unwrap())
                .is_err()
        );
    }

    #[test]
    fn opposite_directions_and_tangent_seams_are_not_invented() {
        let mut m = populated();
        m.set_vertex_normals(
            vec![
                [1e300, 0., 0.],
                [-1e-300, 0., 0.],
                [0., 0., 1.],
                [0., 0., 1.],
            ],
            &|| false,
        )
        .unwrap();
        let w = Barycentric::new([0.5, 0.5, 0.]).unwrap();
        assert_eq!(
            m.interpolate_vertex(0, w),
            Err(AttributeError::UndefinedDirection)
        );
        m.clear_vertex_normals();
        m.set_tangents(
            vec![
                [1., 0., 0., 1.],
                [1., 0., 0., -1.],
                [1., 0., 0., 1.],
                [1., 0., 0., 1.],
            ],
            &|| false,
        )
        .unwrap();
        assert_eq!(
            m.interpolate_vertex(0, w),
            Err(AttributeError::IncompatibleTangents)
        );
        assert_eq!(m.interpolate_uv(0, w).unwrap(), [0.5, 0.]);
        assert_eq!(
            m.interpolate_normal(0, w),
            Err(AttributeError::Missing("vertex_normals"))
        );
        assert_eq!(
            m.interpolate_vertex(0, Barycentric::new([0., 1., 0.]).unwrap())
                .unwrap()
                .tangent,
            Some([1., 0., 0., -1.])
        );
    }

    #[test]
    fn transfer_reorders_and_interpolates_without_geometry_mutation() {
        let m = populated();
        let target = Arc::new(Mesh {
            vertices: vec![[1., 1., 0.], [0.5, 0.5, 0.], [0., 0., 0.]],
            triangles: vec![[0, 1, 2]],
        });
        let map = [
            VertexSource::Vertex(2),
            VertexSource::Triangle {
                face: 1,
                weights: Barycentric::new([0.5, 0.5, 0.]).unwrap(),
            },
            VertexSource::Vertex(0),
        ];
        let out = m.transfer(target.clone(), &map, &[1], &|| false).unwrap();
        assert!(Arc::ptr_eq(out.mesh(), &target));
        assert_eq!(out.uvs().unwrap(), &[[1., 1.], [0.5, 0.5], [0., 0.]]);
        assert_eq!(out.colors().unwrap()[1], [0.5, 0., 0.5, 1.]);
        assert_eq!(out.vertex_normals().unwrap(), &[[0., 0., 1.]; 3]);
        assert_eq!(out.face_normals().unwrap(), &[[0., 0., 1.]]);
        assert_eq!(out.face_scalar("thickness").unwrap(), &[6.]);
        assert_eq!(out.face_scalar("temperature").unwrap(), &[20.]);
        assert!(
            m.transfer(target.clone(), &map[..2], &[1], &|| false)
                .is_err()
        );
        assert!(m.transfer(target.clone(), &map, &[2], &|| false).is_err());
        let mut invalid = map;
        invalid[0] = VertexSource::Vertex(99);
        assert!(
            m.transfer(target.clone(), &invalid, &[1], &|| false)
                .is_err()
        );
        assert!(matches!(
            m.transfer(target, &map, &[1], &|| true),
            Err(AttributeError::Cancelled)
        ));
        assert_eq!(m.face_count(), 2);
    }

    #[test]
    fn degenerate_and_isolated_cases() {
        let mesh = Arc::new(Mesh {
            vertices: vec![[0.; 3], [1., 0., 0.], [2., 0., 0.], [3., 0., 0.]],
            triangles: vec![[0, 1, 2]],
        });
        let mut m = AttributedMesh::new(mesh, &|| false).unwrap();
        m.set_face_normals(vec![[0., 0., 1.]], &|| false).unwrap();
        assert!(m.compute_face_normals(&|| false).is_err());
        assert_eq!(m.face_normal_at(0).unwrap(), [0., 0., 1.]);
        m.set_face_scalar("x", vec![7.], &|| false).unwrap();
        assert_eq!(
            m.face_scalar_to_vertices("x", &|| false),
            Err(AttributeError::IsolatedVertex(3))
        );
        for size in [1e-200, 1e200] {
            let mesh = Arc::new(Mesh {
                vertices: vec![[0.; 3], [size, 0., 0.], [0., size, 0.]],
                triangles: vec![[0, 1, 2]],
            });
            let mut m = AttributedMesh::new(mesh, &|| false).unwrap();
            m.compute_face_normals(&|| false).unwrap();
            assert_eq!(m.face_normal_at(0).unwrap(), [0., 0., 1.]);
        }
    }

    #[test]
    fn channel_limits_and_missing_transfer() {
        let mut m = AttributedMesh::new(square(), &|| false).unwrap();
        let map: Vec<_> = (0..4).map(VertexSource::Vertex).collect();
        let empty = m.transfer(square(), &map, &[0, 1], &|| false).unwrap();
        assert!(empty.uvs().is_none());
        assert_eq!(empty.face_scalar_names().count(), 0);
        for i in 0..MAX_FACE_SCALARS {
            m.set_face_scalar(&format!("channel_{i}"), vec![0., 1.], &|| false)
                .unwrap();
        }
        assert_eq!(
            m.set_face_scalar("overflow", vec![0., 1.], &|| false),
            Err(AttributeError::TooManyFaceScalars)
        );
        m.set_face_scalar("channel_0", vec![2., 3.], &|| false)
            .unwrap();
        assert_eq!(m.face_scalar_at("channel_0", 1).unwrap(), 3.);
    }

    /// Opt-in fixed large case, excluding graph limits and geometry construction
    /// from attribute timings. Run in release mode, with --nocapture.
    #[test]
    #[ignore = "large explicit release benchmark"]
    fn million_vertex_transfer() {
        const W: usize = 1000;
        let vertices: Vec<_> = (0..W * W)
            .map(|i| [(i % W) as f64, (i / W) as f64, 0.])
            .collect();
        let mut triangles = Vec::with_capacity(2 * (W - 1) * (W - 1));
        for y in 0..W - 1 {
            for x in 0..W - 1 {
                let p = (y * W + x) as u32;
                triangles.push([p, p + 1, p + W as u32 + 1]);
                triangles.push([p, p + W as u32 + 1, p + W as u32]);
            }
        }
        let mesh = Arc::new(Mesh {
            vertices,
            triangles,
        });
        let mut m = AttributedMesh::new(mesh.clone(), &|| false).unwrap();
        let normals = vec![[0., 0., 1.]; W * W];
        let tangents = vec![[1., 0., 0., 1.]; W * W];
        let uv: Vec<_> = mesh.vertices.iter().map(|p| [p[0], p[1]]).collect();
        let color = vec![[0.1, 0.2, 0.3, 1.]; W * W];
        let scalar = vec![42.; m.face_count()];
        let start = Instant::now();
        m.set_vertex_normals(normals, &|| false).unwrap();
        m.set_tangents(tangents, &|| false).unwrap();
        m.set_uvs(uv, &|| false).unwrap();
        m.set_colors(color, &|| false).unwrap();
        m.set_face_scalar("test", scalar, &|| false).unwrap();
        m.compute_face_normals(&|| false).unwrap();
        let set_time = start.elapsed();
        let vmap: Vec<_> = (0..W * W).map(VertexSource::Vertex).collect();
        let fmap: Vec<_> = (0..m.face_count()).collect();
        let start = Instant::now();
        let transferred = m.transfer(mesh.clone(), &vmap, &fmap, &|| false).unwrap();
        let transfer_time = start.elapsed();
        assert_eq!(transferred.uvs(), m.uvs());
        assert_eq!(transferred.vertex_normals(), m.vertex_normals());
        assert_eq!(transferred.face_scalar("test"), m.face_scalar("test"));
        assert!(Arc::ptr_eq(transferred.mesh(), &mesh));
        drop(transferred);
        let centers: Vec<_> = (0..(W - 1) * (W - 1))
            .map(|i| [(i % (W - 1)) as f64 + 0.5, (i / (W - 1)) as f64 + 0.5, 0.])
            .collect();
        let center_mesh = Arc::new(Mesh {
            vertices: centers,
            triangles: vec![],
        });
        let weights = Barycentric::new([0.5, 0., 0.5]).unwrap();
        let center_map: Vec<_> = (0..center_mesh.vertices.len())
            .map(|i| VertexSource::Triangle {
                face: 2 * i,
                weights,
            })
            .collect();
        let start = Instant::now();
        let sampled = m
            .transfer(center_mesh, &center_map, &[], &|| false)
            .unwrap();
        let sample_time = start.elapsed();
        assert_eq!(sampled.uvs().unwrap()[0], [0.5, 0.5]);
        assert_eq!(sampled.uvs().unwrap().last(), Some(&[998.5, 998.5]));
        assert_eq!(
            sampled.vertex_normals().unwrap().last(),
            Some(&[0., 0., 1.])
        );
        eprintln!(
            "vertices={} triangles={} set+derive={set_time:?} direct_transfer={transfer_time:?} barycentric_transfer={sample_time:?}",
            m.vertex_count(),
            m.face_count()
        );
    }
}
