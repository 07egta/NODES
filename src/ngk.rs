//! NGK v0: opt-in, non-tessellating geometry boundary. Existing graph values are unchanged.
use crate::kernel_bridge::tol;
use crate::model::{self, Value};
use serde::{Deserialize, Serialize};
use solidcraft_geom::Vec3;
use solidcraft_kernel::{self as sk, Body};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub use crate::curve_geometry::CurveGeometry as Curve;
pub use crate::model::Mesh;
pub use crate::surface_kernel::{ClosedSolid as Solid, Surface};
pub type Point = [f64; 3];
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Backend {
    Native,
    SolidCraft,
    Monstertruck,
    Solidcore,
    SmlibReference,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    InvalidInput,
    Unsupported,
    BackendUnavailable,
    PrecisionNotEstablished,
    NumericalFailure,
    Internal,
    Cancelled,
    ResourceLimit,
    UnknownShape,
    InvalidSnapshot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub detail: String,
}
impl Error {
    fn new(kind: ErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.detail)
    }
}
impl std::error::Error for Error {}
impl From<sk::KernelError> for Error {
    fn from(e: sk::KernelError) -> Self {
        let kind = match &e {
            sk::KernelError::Invalid(_) => ErrorKind::InvalidInput,
            sk::KernelError::Failed(_) => ErrorKind::NumericalFailure,
            sk::KernelError::TooLarge(_) => ErrorKind::ResourceLimit,
            sk::KernelError::Internal(_) => ErrorKind::Internal,
        };
        Self::new(kind, e.to_string())
    }
}

/// Existing policy, in mm and radians. No unsupported per-backend override is advertised.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    pub absolute_mm: f64,
    pub angle_rad: f64,
    pub planar_mm: f64,
    pub stitch_mm: f64,
}
impl Default for Tolerance {
    fn default() -> Self {
        Self {
            absolute_mm: tol::ABS,
            angle_rad: tol::ANGLE,
            planar_mm: tol::PLANAR,
            stitch_mm: tol::STITCH,
        }
    }
}

fn stopped(stop: &dyn Fn() -> bool) -> Result<()> {
    if stop() {
        Err(Error::new(ErrorKind::Cancelled, "計算を停止しました。"))
    } else {
        Ok(())
    }
}
fn finite(p: Point) -> bool {
    p.iter().all(|x| x.is_finite())
}
fn bits(p: Point) -> [u64; 3] {
    p.map(f64::to_bits)
}
fn point(p: [u64; 3]) -> Point {
    p.map(f64::from_bits)
}
fn invalid(detail: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidInput, detail)
}
fn unsupported(detail: impl Into<String>) -> Error {
    Error::new(ErrorKind::Unsupported, detail)
}

/// The authoritative B-rep is retained; a mesh-backed Body is expressly rejected.
/// This type may represent an open sheet. It is not a closed-solid certificate.
#[derive(Clone, Debug)]
pub struct Brep(Arc<Body>);
impl Brep {
    pub fn new(body: Body) -> Result<Self> {
        if body.is_mesh() || body.face_count() == 0 {
            return Err(invalid("expected nonempty native B-rep, not triangles"));
        }
        Ok(Self(Arc::new(body)))
    }
    pub fn body(&self) -> &Body {
        &self.0
    }
}

/// A tagged union, never a mesh-only lowest common denominator. Solid currently denotes the
/// existing validated native box; general closed bodies remain B-rep until a solid certificate
/// is defined. No equality based on preview triangulation.
#[derive(Clone, Debug)]
pub enum Geometry {
    Point(Point),
    Curve(Arc<Curve>),
    Surface(Arc<Surface>),
    Brep(Brep),
    Solid(Arc<Solid>),
    Mesh(Arc<Mesh>),
}
impl Geometry {
    pub fn backend(&self) -> Backend {
        match self {
            Self::Brep(_) => Backend::SolidCraft,
            _ => Backend::Native,
        }
    }

    /// A lossless, read-only adapter for existing graph values. No preview promotion.
    pub fn from_value(value: &Value) -> Result<Self> {
        match value {
            Value::Point(p) if finite(*p) => Ok(Self::Point(*p)),
            Value::Curve(c) => c.geometry.as_ref().map_or_else(
                || Err(unsupported("legacy sampled curve has no exact geometry")),
                |g| Ok(Self::Curve(Arc::new(g.clone()))),
            ),
            Value::Surface(s) => Ok(Self::Surface(Arc::new(s.geometry().clone()))),
            Value::Brep(b) => Ok(Self::Brep(Brep::new(b.body().clone())?)),
            Value::Solid(s) => Ok(Self::Solid(s.clone())),
            Value::Mesh(m) => {
                crate::engine::validate_mesh(m, &|| false).map_err(invalid)?;
                Ok(Self::Mesh(m.clone()))
            }
            _ => Err(invalid("value is not a supported geometric representation")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boolean {
    Union,
    Difference,
    Intersection,
}

/// Explicit backend selection. Unimplemented backends fail, never silently route elsewhere.
#[derive(Clone, Copy, Debug)]
pub struct Kernel {
    backend: Backend,
}
impl Kernel {
    pub fn new(backend: Backend) -> Result<Self> {
        match backend {
            Backend::Native | Backend::SolidCraft => Ok(Self { backend }),
            _ => Err(Error::new(
                ErrorKind::BackendUnavailable,
                "backend adapter is not implemented or qualified",
            )),
        }
    }

    pub fn backend(self) -> Backend {
        self.backend
    }

    pub fn tolerance(self) -> Tolerance {
        Tolerance::default()
    }

    pub fn curve_point(self, curve: &Curve, t: f64, stop: &dyn Fn() -> bool) -> Result<Point> {
        stopped(stop)?;
        if self.backend != Backend::Native {
            return Err(unsupported("curve evaluation requires the native adapter"));
        }
        if !(0.0..=1.0).contains(&t) {
            return Err(invalid("normalized curve parameter outside [0, 1]"));
        }
        let p = curve
            .point(t)
            .map_err(|e| Error::new(ErrorKind::NumericalFailure, e))?;
        stopped(stop)?;
        Ok(p)
    }

    pub fn surface_point(
        self,
        surface: &Surface,
        u: f64,
        v: f64,
        stop: &dyn Fn() -> bool,
    ) -> Result<Point> {
        stopped(stop)?;
        if self.backend != Backend::Native {
            return Err(unsupported(
                "surface evaluation requires the native adapter",
            ));
        }
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return Err(invalid("normalized surface parameters outside [0, 1]"));
        }
        let s = surface
            .evaluate(u, v)
            .map_err(|e| Error::new(ErrorKind::NumericalFailure, e))?;
        stopped(stop)?;
        Ok(s.point)
    }

    /// A checked native candidate, not a proof of exactness. Approximate, ambiguous and
    /// unresolved outcomes are rejected; the result remains a B-rep.
    pub fn boolean_candidate(
        self,
        a: &Brep,
        b: &Brep,
        op: Boolean,
        stop: &dyn Fn() -> bool,
    ) -> Result<Brep> {
        use sk::boolean_checked::BooleanStatus;
        stopped(stop)?;
        if self.backend != Backend::SolidCraft {
            return Err(unsupported("B-rep Boolean requires the SolidCraft adapter"));
        }
        let op = match op {
            Boolean::Union => sk::BoolOp::Union,
            Boolean::Difference => sk::BoolOp::Cut,
            Boolean::Intersection => sk::BoolOp::Intersect,
        };
        let result = sk::boolean_checked::boolean_checked(a.body(), b.body(), op, stop);
        stopped(stop)?;
        let kind = match result.status {
            BooleanStatus::Success => {
                return Brep::new(result.body.ok_or_else(|| {
                    Error::new(ErrorKind::Internal, "checked Boolean lost its body")
                })?);
            }
            BooleanStatus::Approximate
            | BooleanStatus::AmbiguousIntersection
            | BooleanStatus::UnresolvedTopology => ErrorKind::PrecisionNotEstablished,
            BooleanStatus::InvalidInput => ErrorKind::InvalidInput,
            BooleanStatus::NumericalFailure => ErrorKind::NumericalFailure,
            BooleanStatus::Cancelled => ErrorKind::Cancelled,
        };
        Err(Error::new(kind, result.detail))
    }

    /// Same-backend transfer shares immutable data. The only cross-backend transfer currently
    /// implemented reconstructs an analytic axis-aligned box from authoritative vertices.
    /// It does not preserve subshape identifiers; other conversions fail explicitly.
    pub fn convert(self, g: &Geometry, stop: &dyn Fn() -> bool) -> Result<Geometry> {
        stopped(stop)?;
        if self.backend == g.backend() {
            return Ok(g.clone());
        }
        if let (Backend::SolidCraft, Geometry::Solid(solid)) = (self.backend, g) {
            let (lo, hi) = box_bounds(solid)?;
            let body = sk::guard("NGK analytic box transfer", || {
                sk::box_solid(
                    Vec3::new(lo[0], lo[1], lo[2]),
                    Vec3::new(hi[0], hi[1], hi[2]),
                )
            })?;
            stopped(stop)?;
            if (body.vertex_count(), body.edge_count(), body.face_count()) != (8, 12, 6) {
                return Err(Error::new(
                    ErrorKind::PrecisionNotEstablished,
                    "box topology changed",
                ));
            }
            return Ok(Geometry::Brep(Brep::new(body)?));
        }
        Err(unsupported(
            "no qualified lossless conversion between these representations",
        ))
    }
}

fn box_bounds(s: &Solid) -> Result<(Point, Point)> {
    let vertices = s.brep().vertices();
    let first = vertices
        .first()
        .ok_or_else(|| invalid("box has no vertices"))?
        .position;
    let mut lo = first;
    let mut hi = first;
    for v in vertices {
        for i in 0..3 {
            lo[i] = lo[i].min(v.position[i]);
            hi[i] = hi[i].max(v.position[i]);
        }
    }
    Ok((lo, hi))
}

/// Runtime IDs are globally unique until process restart. They are not persistent topology IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShapeId(u64);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
const MAX_SHAPES: usize = 4096;
const MAX_SAMPLES: usize = 8192;

/// Immutable shapes and a bounded, point-only memo. Deleting a shape drops its cached samples.
/// No cache key relies on a display mesh or a pointer address.
#[derive(Default)]
pub struct ShapeStore {
    shapes: HashMap<ShapeId, Geometry>,
    samples: HashMap<(ShapeId, u64, Option<u64>), Point>,
}
impl ShapeStore {
    pub fn insert(&mut self, geometry: Geometry) -> Result<ShapeId> {
        if self.shapes.len() >= MAX_SHAPES {
            return Err(Error::new(ErrorKind::ResourceLimit, "shape store full"));
        }
        let mut current = NEXT_ID.load(Ordering::Relaxed);
        let id = loop {
            let next = current
                .checked_add(1)
                .ok_or_else(|| Error::new(ErrorKind::ResourceLimit, "shape ID exhausted"))?;
            match NEXT_ID.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => break ShapeId(current),
                Err(actual) => current = actual,
            }
        };
        self.shapes.insert(id, geometry);
        Ok(id)
    }

    pub fn get(&self, id: ShapeId) -> Option<&Geometry> {
        self.shapes.get(&id)
    }

    pub fn remove(&mut self, id: ShapeId) -> Option<Geometry> {
        self.samples.retain(|(shape, _, _), _| *shape != id);
        self.shapes.remove(&id)
    }

    pub fn sample(
        &mut self,
        id: ShapeId,
        u: f64,
        v: Option<f64>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Point> {
        stopped(stop)?;
        let key = (id, u.to_bits(), v.map(f64::to_bits));
        if let Some(p) = self.samples.get(&key) {
            return Ok(*p);
        }
        let kernel = Kernel::new(Backend::Native)?;
        let geometry = self
            .get(id)
            .ok_or_else(|| Error::new(ErrorKind::UnknownShape, "unknown shape"))?;
        let p = match (geometry, v) {
            (Geometry::Curve(c), None) => kernel.curve_point(c, u, stop)?,
            (Geometry::Surface(s), Some(v)) => kernel.surface_point(s, u, v, stop)?,
            _ => return Err(invalid("shape or parameter arity does not match")),
        };
        stopped(stop)?;
        if self.samples.len() < MAX_SAMPLES {
            self.samples.insert(key, p);
        }
        Ok(p)
    }
}

// A versioned envelope with representation tags. IEEE bits keep scalar roundtrips exact.
// Native B-rep uses SolidCraft's native binary, never STEP or a sampled approximation.
const MAGIC: &[u8] = b"NGK01";
const MAX_SNAPSHOT_BYTES: usize = (64 << 20) + 6;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Snapshot {
    Point([u64; 3]),
    Box {
        lo: [u64; 3],
        hi: [u64; 3],
    },
    Mesh {
        vertices: Vec<[u64; 3]>,
        triangles: Vec<[u32; 3]>,
    },
}

impl Geometry {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let (tag, payload) = match self {
            Self::Brep(b) => (1, sk::encode_native_body(b.body())?),
            Self::Curve(_) | Self::Surface(_) => {
                return Err(unsupported(
                    "exact curve/surface snapshot schema not implemented",
                ));
            }
            other => {
                let snap = match other {
                    Self::Point(p) if finite(*p) => Snapshot::Point(bits(*p)),
                    Self::Solid(s) => {
                        let (lo, hi) = box_bounds(s)?;
                        Snapshot::Box {
                            lo: bits(lo),
                            hi: bits(hi),
                        }
                    }
                    Self::Mesh(m) => {
                        crate::engine::validate_mesh(m, &|| false).map_err(invalid)?;
                        Snapshot::Mesh {
                            vertices: m.vertices.iter().copied().map(bits).collect(),
                            triangles: m.triangles.clone(),
                        }
                    }
                    _ => return Err(invalid("invalid snapshot geometry")),
                };
                (
                    0,
                    serde_json::to_vec(&snap).map_err(|e| invalid(e.to_string()))?,
                )
            }
        };
        if payload.len() > MAX_SNAPSHOT_BYTES - MAGIC.len() - 1 {
            return Err(Error::new(
                ErrorKind::ResourceLimit,
                "snapshot exceeds NGK budget",
            ));
        }
        let mut out = MAGIC.to_vec();
        out.push(tag);
        out.extend(payload);
        Ok(out)
    }

    /// Only decode trusted producer snapshots, not externally supplied CAD files. This
    /// validates the envelope and bounded payload but is not a general geometry proof.
    pub fn decode_trusted(bytes: &[u8]) -> Result<Self> {
        let bad = |detail: &str| Error::new(ErrorKind::InvalidSnapshot, detail);
        if bytes.len() > MAX_SNAPSHOT_BYTES || !bytes.starts_with(MAGIC) {
            return Err(bad("snapshot version or size"));
        }
        let (&tag, payload) = bytes[MAGIC.len()..]
            .split_first()
            .ok_or_else(|| bad("missing tag"))?;
        match tag {
            1 => Ok(Self::Brep(Brep::new(sk::decode_native_body(payload)?)?)),
            0 => {
                let snap: Snapshot = serde_json::from_slice(payload)
                    .map_err(|e| Error::new(ErrorKind::InvalidSnapshot, e.to_string()))?;
                match snap {
                    Snapshot::Point(p) if finite(point(p)) => Ok(Self::Point(point(p))),
                    Snapshot::Box { lo, hi } => Ok(Self::Solid(Arc::new(
                        Solid::box_bounds(point(lo), point(hi)).map_err(invalid)?,
                    ))),
                    Snapshot::Mesh {
                        vertices,
                        triangles,
                    } => {
                        if vertices.len() > model::MAX_VERTICES
                            || triangles.len() > model::MAX_TRIANGLES
                        {
                            return Err(bad("mesh exceeds budget"));
                        }
                        let mesh = Mesh {
                            vertices: vertices.into_iter().map(point).collect(),
                            triangles,
                        };
                        crate::engine::validate_mesh(&mesh, &|| false).map_err(invalid)?;
                        Ok(Self::Mesh(Arc::new(mesh)))
                    }
                    _ => Err(bad("invalid point")),
                }
            }
            _ => Err(bad("unknown representation tag")),
        }
    }
}
