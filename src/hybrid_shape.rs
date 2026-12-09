//! Hybrid geometry interchange without changing the existing node or saved-value schema.
//! All geometry and absolute tolerances are in millimetres; angles are radians.
//! A display unit is metadata, not a request to scale an existing kernel value.
use crate::kernel_bridge::{self as kb, BrepValue, Stop};
use crate::mesh_fabrication::{self, Audit};
use crate::model::{Curve, Mesh, Value};
use crate::point_cloud::{MAX_POINTS, Point};
use crate::subd::{Cage, MAX_CAGE_VERTICES};
use crate::surface_kernel::{ClosedSolid, SurfaceValue};
use solidcraft_geom::{Vec3, bspline::NurbsSurface, tspline::TSpline};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type R<T> = Result<T, String>;

// Match the existing editable T-spline primitive's 64 × 64 control-net budget.
const MAX_TENSOR_CAGE_POINTS: usize = 64 * 64;

/// Caller-allocated reference in a document/session namespace. Not a face/edge ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShapeRef {
    pub object: u64,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayUnit {
    #[default]
    Millimetre,
    Centimetre,
    Metre,
    Inch,
}

impl DisplayUnit {
    pub fn millimetres_per_unit(self) -> f64 {
        match self {
            Self::Millimetre => 1.,
            Self::Centimetre => 10.,
            Self::Metre => 1000.,
            Self::Inch => 25.4,
        }
    }
}

/// Document-level attributes only. No claim of per-face or per-vertex correspondence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attributes {
    pub name: String,
    pub layer: String,
    pub rgba: Option<[u8; 4]>,
    pub user: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    pub absolute_mm: f64,
    pub angle_rad: f64,
}

impl Default for Tolerance {
    fn default() -> Self {
        Self {
            absolute_mm: kb::tol::ABS,
            angle_rad: kb::tol::ANGLE,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metadata {
    pub unit: DisplayUnit,
    pub attributes: Attributes,
    /// Requested modelling tolerances, not a certificate of conversion accuracy.
    pub tolerance: Tolerance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Curve,
    Surface,
    Solid,
    Brep,
    Mesh,
    Subd,
    NurbsPatches,
    Sdf,
    Implicit,
    PointCloud,
    Voxel,
}

type FieldFn = dyn Fn([f64; 3]) -> R<f64> + Send + Sync;

/// A runtime-only, deterministic negative-inside scalar evaluator in model coordinates.
/// SDF callers promise distance units in mm; the API does not establish that property.
/// A general implicit field has no distance-unit interpretation.
#[derive(Clone)]
pub struct Field {
    extent_mm: f64,
    evaluate: Arc<FieldFn>,
}

impl Field {
    pub fn new(
        extent_mm: f64,
        evaluate: impl Fn([f64; 3]) -> R<f64> + Send + Sync + 'static,
    ) -> R<Self> {
        if !extent_mm.is_finite() || !(0.1..=1000.).contains(&extent_mm) {
            return Err("陰関数の半幅は 0.1〜1000 mm です。".into());
        }
        Ok(Self {
            extent_mm,
            evaluate: Arc::new(evaluate),
        })
    }

    pub fn extent_mm(&self) -> f64 {
        self.extent_mm
    }

    pub fn sample(&self, point_mm: [f64; 3]) -> R<f64> {
        if point_mm.iter().any(|x| !x.is_finite()) {
            return Err("陰関数の評価点が有限ではありません。".into());
        }
        let value = (self.evaluate)(point_mm)?;
        if !value.is_finite() || value.abs() > 1e100 {
            return Err("陰関数の値が有限の評価範囲を超えています。".into());
        }
        Ok(value)
    }
}

/// Immutable, position-only cloud using the existing point-cloud coordinate contract.
/// Per-point normals, colours and scan IDs are not represented by this adapter.
#[derive(Clone)]
pub struct PointCloud {
    points: Arc<[Point]>,
}

impl PointCloud {
    pub fn new(points: Arc<[Point]>, stop: Stop) -> R<Self> {
        if points.is_empty() || points.len() > MAX_POINTS {
            return Err("点群の点数が無効です。".into());
        }
        for p in points.iter() {
            kb::stopped(stop)?;
            if p.iter().any(|v| !v.is_finite() || v.abs() > 1e9) {
                return Err("点群の座標が不正です。".into());
            }
        }
        Ok(Self { points })
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }

    fn report(&self) -> PointReport {
        PointReport {
            points: self.points.len(),
            payload_bytes: std::mem::size_of_val(self.points()),
        }
    }
}

/// Adapter for an existing immutable voxel backend, not a second voxel engine.
/// Implementations retain their native occupancy and attributes, use mm coordinates,
/// provide a stable count/pitch, and honour cancellation during boundary extraction.
/// Boundary extraction must return an error rather than inventing missing cells.
pub trait VoxelBackend: Send + Sync {
    fn pitch_mm(&self) -> f64;
    fn occupied_cell_count(&self) -> usize;
    fn boundary_mesh(&self, stop: Stop<'_>) -> R<Mesh>;
}

#[derive(Clone)]
pub struct Voxel {
    backend: Arc<dyn VoxelBackend>,
    report: VoxelReport,
}

impl Voxel {
    pub fn new(backend: Arc<dyn VoxelBackend>) -> R<Self> {
        let pitch_mm = backend.pitch_mm();
        let occupied_cells = backend.occupied_cell_count();
        if !pitch_mm.is_finite() || pitch_mm <= 0. || occupied_cells == 0 {
            return Err("ボクセル寸法または占有セル数が無効です。".into());
        }
        Ok(Self {
            backend,
            report: VoxelReport {
                pitch_mm,
                occupied_cells,
            },
        })
    }

    pub fn backend(&self) -> &Arc<dyn VoxelBackend> {
        &self.backend
    }

    pub fn report(&self) -> VoxelReport {
        self.report
    }
}

/// Keep native payloads alive; a preview must never replace a precise source implicitly.
#[derive(Clone)]
pub enum Geometry {
    Curve(Arc<Curve>),
    Surface(Arc<SurfaceValue>),
    Solid(Arc<ClosedSolid>),
    Brep(Arc<BrepValue>),
    Mesh(Arc<Mesh>),
    Subd(Arc<Cage>),
    /// Native spline patches, not a sewn or trimmed B-rep.
    NurbsPatches(Arc<Vec<NurbsSurface>>),
    Sdf(Field),
    Implicit(Field),
    PointCloud(PointCloud),
    Voxel(Voxel),
}

impl Geometry {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Curve(_) => Kind::Curve,
            Self::Surface(_) => Kind::Surface,
            Self::Solid(_) => Kind::Solid,
            Self::Brep(_) => Kind::Brep,
            Self::Mesh(_) => Kind::Mesh,
            Self::Subd(_) => Kind::Subd,
            Self::NurbsPatches(_) => Kind::NurbsPatches,
            Self::Sdf(_) => Kind::Sdf,
            Self::Implicit(_) => Kind::Implicit,
            Self::PointCloud(_) => Kind::PointCloud,
            Self::Voxel(_) => Kind::Voxel,
        }
    }

    fn point_report(&self) -> Option<PointReport> {
        match self {
            Self::PointCloud(cloud) => Some(cloud.report()),
            _ => None,
        }
    }

    fn voxel_report(&self) -> Option<VoxelReport> {
        match self {
            Self::Voxel(voxel) => Some(voxel.report()),
            _ => None,
        }
    }

    fn preview(&self) -> Option<&Arc<Mesh>> {
        match self {
            Self::Surface(s) => Some(s.preview()),
            Self::Solid(s) => Some(s.preview()),
            Self::Brep(b) => Some(b.preview()),
            Self::Mesh(m) => Some(m),
            Self::Subd(c) => Some(c.preview()),
            _ => None,
        }
    }
}

/// Per-operation fidelity, not an assertion that an already approximate source is exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fidelity {
    /// Same immutable representation; metadata and payload are preserved.
    Lossless,
    /// Same mathematical locus by the source representation's definition;
    /// editing semantics, trims or topology IDs are not promised.
    ExactGeometry,
    /// Sampling, fitting or changing the mathematical shape.
    Approximate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Native,
    DerivedExact,
    DerivedApproximate,
}

/// A runtime shape reference. The caller owns identity allocation and persistence.
#[derive(Clone)]
pub struct Shape {
    reference: ShapeRef,
    geometry: Geometry,
    metadata: Metadata,
    origin: Origin,
    derived_from: Option<ShapeRef>,
}

impl Shape {
    pub fn new(reference: ShapeRef, geometry: Geometry, metadata: Metadata) -> R<Self> {
        let t = metadata.tolerance;
        if !t.absolute_mm.is_finite()
            || t.absolute_mm <= 0.
            || !t.angle_rad.is_finite()
            || t.angle_rad <= 0.
            || t.angle_rad > std::f64::consts::PI
        {
            return Err("形状公差が無効です。".into());
        }
        Ok(Self {
            reference,
            geometry,
            metadata,
            origin: Origin::Native,
            derived_from: None,
        })
    }

    /// Zero-copy adapter for existing graph values; no new NodeKind or Value variant.
    pub fn from_value(reference: ShapeRef, value: &Value, metadata: Metadata) -> R<Self> {
        let geometry = match value {
            Value::Curve(c) => Geometry::Curve(Arc::clone(c)),
            Value::Surface(s) => Geometry::Surface(Arc::clone(s)),
            Value::Solid(s) => Geometry::Solid(Arc::clone(s)),
            Value::Brep(b) => Geometry::Brep(Arc::clone(b)),
            Value::Mesh(m) => Geometry::Mesh(Arc::clone(m)),
            Value::Cage(c) => Geometry::Subd(Arc::clone(c)),
            _ => return Err("このノード値はハイブリッド形状ではありません。".into()),
        };
        Self::new(reference, geometry, metadata)
    }

    /// This only unwraps existing graph types. It never silently meshes fields/patches.
    /// Metadata and provenance remain on Shape, not on the legacy Value.
    pub fn to_value(&self) -> R<Value> {
        Ok(match &self.geometry {
            Geometry::Curve(c) => Value::Curve(Arc::clone(c)),
            Geometry::Surface(s) => Value::Surface(Arc::clone(s)),
            Geometry::Solid(s) => Value::Solid(Arc::clone(s)),
            Geometry::Brep(b) => Value::Brep(Arc::clone(b)),
            Geometry::Mesh(m) => Value::Mesh(Arc::clone(m)),
            Geometry::Subd(c) => Value::Cage(Arc::clone(c)),
            _ => {
                return Err(
                    "この形状に対応する既存ノード値はありません。明示的に変換してください。".into(),
                );
            }
        })
    }

    pub fn reference(&self) -> ShapeRef {
        self.reference
    }

    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    pub fn derived_from(&self) -> Option<ShapeRef> {
        self.derived_from
    }

    /// Explicitly extract the polygon control mesh, not the limit surface.
    /// Triangle cages only; reject quad faces and crease/grid/T-spline semantics.
    pub fn triangular_control_mesh(&self, stop: Stop) -> R<Mesh> {
        let Geometry::Subd(c) = &self.geometry else {
            return Err("SubD ケージが必要です。".into());
        };
        if c.grid().is_some()
            || c.tspline().is_some()
            || !c.creases().is_empty()
            || !c.semi_sharp_edges().is_empty()
        {
            return Err("このケージを三角形の制御メッシュとして無損失に抽出できません。".into());
        }
        let mut triangles = Vec::with_capacity(c.faces().len());
        for face in c.faces() {
            kb::stopped(stop)?;
            let [a, b, d] = face.as_slice() else {
                return Err("三角形以外の制御面が含まれています。".into());
            };
            triangles.push([*a, *b, *d]);
        }
        let mesh = Mesh {
            vertices: c.vertices().to_vec(),
            triangles,
        };
        mesh_report(&mesh, stop)?;
        Ok(mesh)
    }

    /// Apply an explicitly chosen evidence gate to the requested absolute tolerance.
    /// A sampled gate never upgrades the result to certified or exact geometry.
    /// The source and the reference namespace are untouched if the gate rejects.
    pub fn convert_checked(
        &self,
        reference: ShapeRef,
        target: Kind,
        options: Options,
        gate: ErrorGate,
        stop: Stop,
    ) -> R<Conversion> {
        let conversion = self.convert(reference, target, options, stop)?;
        conversion
            .report
            .check_error_gate(self.metadata.tolerance.absolute_mm, gate)?;
        kb::stopped(stop)?;
        Ok(conversion)
    }

    /// Conversions are transactional: the source is immutable and the caller supplies a
    /// distinct output reference. No topology IDs are guessed across representations.
    pub fn convert(
        &self,
        reference: ShapeRef,
        target: Kind,
        options: Options,
        stop: Stop,
    ) -> R<Conversion> {
        kb::stopped(stop)?;
        if reference == self.reference {
            return Err("変換先に元の形状と異なる参照を指定してください。".into());
        }
        let source = self.geometry.kind();
        let fidelity = route(&self.geometry, target)
            .ok_or_else(|| format!("未対応の形状変換: {source:?} → {target:?}"))?;
        if fidelity == Fidelity::Approximate && !options.allow_approximate {
            return Err("この変換は近似です。近似を明示的に許可してください。".into());
        }
        let source_mesh = self
            .geometry
            .preview()
            .map(|m| mesh_report(m, stop))
            .transpose()?;
        let source_native_closed = match &self.geometry {
            Geometry::Brep(b) => Some(b.native_is_closed()),
            _ => None,
        };
        let mut field_report = None;
        let geometry = if source == target {
            self.geometry.clone()
        } else {
            match (&self.geometry, target) {
                (Geometry::Sdf(f) | Geometry::Implicit(f), Kind::Mesh) => {
                    let mesh = crate::implicit::mesh_field(
                        f.extent_mm(),
                        options.field_resolution,
                        |p| f.sample(p),
                        stop,
                    )?;
                    let mut max_abs = 0_f64;
                    let mut near_box = 0;
                    for p in &mesh.vertices {
                        kb::stopped(stop)?;
                        max_abs = max_abs.max(f.sample(*p)?.abs());
                        // Only sampled proximity; this cannot prove absence of clipping.
                        if p.iter().any(|x| {
                            (x.abs() - f.extent_mm()).abs() <= self.metadata.tolerance.absolute_mm
                        }) {
                            near_box += 1;
                        }
                    }
                    field_report = Some(FieldReport {
                        resolution: options.field_resolution,
                        cell_size_mm: 2. * f.extent_mm() / options.field_resolution as f64,
                        max_abs_original_field_at_vertices: max_abs,
                        distance_units_declared: source == Kind::Sdf,
                        vertices_near_clip_box: near_box,
                    });
                    Geometry::Mesh(Arc::new(mesh))
                }
                (Geometry::Mesh(m), Kind::PointCloud) => {
                    // A vertex sample discards faces and is not a surface reconstruction.
                    if m.vertices.len() > MAX_POINTS {
                        return Err("点群の点数が上限を超えています。".into());
                    }
                    kb::stopped(stop)?;
                    Geometry::PointCloud(PointCloud::new(Arc::from(m.vertices.as_slice()), stop)?)
                }
                (Geometry::Voxel(voxel), Kind::Mesh) => {
                    Geometry::Mesh(Arc::new(voxel.backend.boundary_mesh(stop)?))
                }
                (_, Kind::Mesh) => Geometry::Mesh(Arc::clone(
                    self.geometry
                        .preview()
                        .ok_or("メッシュ化経路がありません。")?,
                )),
                (Geometry::Mesh(m), Kind::Subd) => {
                    let audit = source_mesh
                        .as_ref()
                        .ok_or("入力メッシュの診断がありません。")?;
                    Geometry::Subd(Arc::new(mesh_to_cage(m, audit, stop)?))
                }
                (Geometry::Subd(c), Kind::NurbsPatches) => {
                    Geometry::NurbsPatches(Arc::new(nurbs_patches(c, stop)?))
                }
                (Geometry::NurbsPatches(patches), Kind::Subd) => {
                    Geometry::Subd(Arc::new(tensor_cage(patches, stop)?))
                }
                (Geometry::Subd(c), Kind::Brep) => {
                    if options.refinement_levels > 3 {
                        return Err("SubD の変換細分は 0〜3 回です。".into());
                    }
                    if options.cap && c.grid().is_none() {
                        return Err("端面を閉じる指定は格子ケージにのみ対応します。".into());
                    }
                    // ACC fitting and sewing are conservatively classified as approximate.
                    let b = c.to_brep_refined(options.cap, options.refinement_levels, stop)?;
                    if b.body().is_mesh() {
                        return Err("精密 B-rep ではなくメッシュが返されました。".into());
                    }
                    Geometry::Brep(Arc::new(b))
                }
                _ => return Err("未対応の形状変換です。".into()),
            }
        };
        let shared_preview = self
            .geometry
            .preview()
            .zip(geometry.preview())
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b));
        let target_mesh = if fidelity == Fidelity::Lossless || shared_preview {
            source_mesh.clone()
        } else {
            geometry
                .preview()
                .map(|m| mesh_report(m, stop))
                .transpose()?
        };
        let sampled_mesh_deviation = if source == Kind::Mesh && target == Kind::Subd {
            if source_mesh
                .as_ref()
                .is_some_and(MeshReport::closed_oriented)
                && !target_mesh
                    .as_ref()
                    .is_some_and(MeshReport::closed_oriented)
            {
                return Err("閉じた入力から開いた SubD プレビューが生成されました。".into());
            }
            let (a, b) = self
                .geometry
                .preview()
                .zip(geometry.preview())
                .ok_or("比較メッシュがありません。")?;
            Some(compare_mesh_samples(a, b, stop)?)
        } else {
            None
        };
        let target_native_closed = match &geometry {
            Geometry::Brep(b) => Some(b.native_is_closed()),
            _ => None,
        };
        if options.require_closed_mesh
            && !target_mesh
                .as_ref()
                .is_some_and(MeshReport::closed_oriented)
        {
            return Err("変換結果のメッシュは閉じた有向多様体ではありません。".into());
        }
        kb::stopped(stop)?;
        let origin = match (self.origin, fidelity) {
            (Origin::DerivedApproximate, _) | (_, Fidelity::Approximate) => {
                Origin::DerivedApproximate
            }
            (_, Fidelity::ExactGeometry) => Origin::DerivedExact,
            (previous, Fidelity::Lossless) => previous,
        };
        let source_points = self.geometry.point_report();
        let target_points = geometry.point_report();
        let source_voxel = self.geometry.voxel_report();
        let target_voxel = geometry.voxel_report();
        Ok(Conversion {
            shape: Shape {
                reference,
                geometry,
                metadata: self.metadata.clone(),
                origin,
                derived_from: Some(self.reference),
            },
            report: Report {
                source,
                target,
                fidelity,
                source_mesh,
                target_mesh,
                source_native_closed,
                target_native_closed,
                source_points,
                target_points,
                source_voxel,
                target_voxel,
                field: field_report,
                sampled_mesh_deviation,
                // No continuous error bound is computed by these existing backends.
                certified_max_deviation_mm: None,
            },
        })
    }
}

/// Defaults permit identity and exact mathematical re-expression only.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub allow_approximate: bool,
    /// Check indexed mesh topology (not self-intersection); no mesh is also an error.
    pub require_closed_mesh: bool,
    pub field_resolution: usize,
    pub cap: bool,
    pub refinement_levels: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            allow_approximate: false,
            require_closed_mesh: false,
            field_resolution: 24,
            cap: false,
            refinement_levels: 0,
        }
    }
}

fn route(g: &Geometry, target: Kind) -> Option<Fidelity> {
    if g.kind() == target {
        return Some(Fidelity::Lossless);
    }
    match (g, target) {
        (
            Geometry::Surface(_)
            | Geometry::Solid(_)
            | Geometry::Brep(_)
            | Geometry::Subd(_)
            | Geometry::Sdf(_)
            | Geometry::Implicit(_)
            | Geometry::Voxel(_),
            Kind::Mesh,
        )
        | (Geometry::Mesh(_), Kind::Subd | Kind::PointCloud)
        | (Geometry::Subd(_), Kind::Brep) => Some(Fidelity::Approximate),
        (Geometry::NurbsPatches(_), Kind::Subd) => Some(Fidelity::ExactGeometry),
        (Geometry::Subd(c), Kind::NurbsPatches) => {
            Some(if c.grid().is_some() || c.tspline().is_some() {
                Fidelity::ExactGeometry
            } else {
                Fidelity::Approximate
            })
        }
        _ => None,
    }
}

/// Indexed topology and payload size, not a geometric or printability certificate.
#[derive(Clone, Debug)]
pub struct MeshReport {
    pub vertices: usize,
    pub triangles: usize,
    pub payload_bytes: usize,
    pub boundary_edges: usize,
    pub non_manifold_edges: usize,
    pub non_manifold_vertices: usize,
    pub orientation_conflicts: usize,
    pub duplicate_faces: usize,
    pub degenerate_faces: usize,
    pub isolated_vertices: usize,
}

impl MeshReport {
    pub fn closed_oriented(&self) -> bool {
        self.triangles > 0
            && self.boundary_edges == 0
            && self.non_manifold_edges == 0
            && self.non_manifold_vertices == 0
            && self.orientation_conflicts == 0
            && self.duplicate_faces == 0
            && self.degenerate_faces == 0
            && self.isolated_vertices == 0
    }
}

fn mesh_report(mesh: &Mesh, stop: Stop) -> R<MeshReport> {
    if mesh.triangles.is_empty() {
        return Err("空のメッシュは変換できません。".into());
    }
    let Audit {
        boundary_edges,
        non_manifold_edges,
        non_manifold_vertices,
        orientation_conflicts,
        duplicate_faces,
        degenerate_faces,
        isolated_vertices,
        ..
    } = mesh_fabrication::audit(mesh, stop)?;
    Ok(MeshReport {
        vertices: mesh.vertices.len(),
        triangles: mesh.triangles.len(),
        payload_bytes: mesh.vertices.len() * std::mem::size_of::<[f64; 3]>()
            + mesh.triangles.len() * std::mem::size_of::<[u32; 3]>(),
        boundary_edges,
        non_manifold_edges,
        non_manifold_vertices,
        orientation_conflicts,
        duplicate_faces,
        degenerate_faces,
        isolated_vertices,
    })
}

#[derive(Clone, Debug)]
pub struct FieldReport {
    pub resolution: usize,
    pub cell_size_mm: f64,
    /// Samples of the original, unclipped field only; not a Hausdorff bound.
    pub max_abs_original_field_at_vertices: f64,
    pub distance_units_declared: bool,
    pub vertices_near_clip_box: usize,
}

/// Position payload bytes only; no allocator or backend memory claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointReport {
    pub points: usize,
    pub payload_bytes: usize,
}

/// Backend occupancy metadata, not an assertion about extracted topology.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoxelReport {
    pub pitch_mm: f64,
    pub occupied_cells: usize,
}

/// Evidence requirements relative to the immediate source representation.
/// No gate certifies inherited approximation, angular error or global topology.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorGate {
    /// Both directed vertex-to-triangle sample maxima must pass.
    SampledBidirectional,
    /// Only for a declared SDF; one-way residual at generated vertices, no sampled clipping.
    DeclaredSdfResidual,
    /// A certified continuous bound is required (except lossless identity).
    Certified,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub source: Kind,
    pub target: Kind,
    pub fidelity: Fidelity,
    /// Preview reports for curved geometry, not authoritative exact topology.
    pub source_mesh: Option<MeshReport>,
    pub target_mesh: Option<MeshReport>,
    pub source_native_closed: Option<bool>,
    pub target_native_closed: Option<bool>,
    pub source_points: Option<PointReport>,
    pub target_points: Option<PointReport>,
    pub source_voxel: Option<VoxelReport>,
    pub target_voxel: Option<VoxelReport>,
    pub field: Option<FieldReport>,
    pub sampled_mesh_deviation: Option<MeshDeviation>,
    pub certified_max_deviation_mm: Option<f64>,
}

impl Report {
    /// Fail closed when the selected kind of evidence is absent or exceeds tolerance.
    pub fn check_error_gate(&self, tolerance_mm: f64, gate: ErrorGate) -> R<()> {
        if !tolerance_mm.is_finite() || tolerance_mm <= 0. {
            return Err("変換誤差の許容値が無効です。".into());
        }
        if self.fidelity == Fidelity::Lossless && gate != ErrorGate::DeclaredSdfResidual {
            return Ok(());
        }
        let measured = match gate {
            ErrorGate::SampledBidirectional => {
                let d = self
                    .sampled_mesh_deviation
                    .as_ref()
                    .ok_or("双方向メッシュ標本誤差が未測定です。")?;
                if d.source_samples == 0
                    || d.target_samples == 0
                    || !d.max_source_to_target_mm.is_finite()
                    || !d.max_target_to_source_mm.is_finite()
                    || d.max_source_to_target_mm < 0.
                    || d.max_target_to_source_mm < 0.
                {
                    return Err("双方向メッシュ標本誤差が無効です。".into());
                }
                d.max_source_to_target_mm.max(d.max_target_to_source_mm)
            }
            ErrorGate::DeclaredSdfResidual => {
                let f = self.field.as_ref().ok_or("SDF 残差が未測定です。")?;
                if !f.distance_units_declared || f.vertices_near_clip_box != 0 {
                    return Err("SDF の距離単位またはクリップ境界が不適合です。".into());
                }
                f.max_abs_original_field_at_vertices
            }
            ErrorGate::Certified => self
                .certified_max_deviation_mm
                .ok_or("連続形状の保証付き誤差上限がありません。")?,
        };
        if !measured.is_finite() || measured < 0. || measured > tolerance_mm {
            return Err(format!(
                "変換誤差の受入条件を満たしません: {measured} mm / {tolerance_mm} mm"
            ));
        }
        Ok(())
    }
}

pub struct Conversion {
    pub shape: Shape,
    pub report: Report,
}

fn mesh_to_cage(mesh: &Mesh, a: &MeshReport, stop: Stop) -> R<Cage> {
    if mesh.vertices.len() > MAX_CAGE_VERTICES {
        return Err("SubD の制御点数が上限を超えています。".into());
    }
    if a.non_manifold_edges != 0
        || a.non_manifold_vertices != 0
        || a.orientation_conflicts != 0
        || a.duplicate_faces != 0
        || a.degenerate_faces != 0
        || a.isolated_vertices != 0
    {
        return Err("SubD の入力メッシュの位相が無効です。修復してから変換してください。".into());
    }
    // Preserve triangle indices as control faces. This is NOT quad retopology.
    let mut faces = Vec::with_capacity(mesh.triangles.len());
    for t in &mesh.triangles {
        kb::stopped(stop)?;
        faces.push(t.to_vec());
    }
    Cage::from_stored(
        mesh.vertices.clone(),
        faces,
        BTreeSet::new(),
        BTreeMap::new(),
        stop,
    )
}

/// Deterministic sampled vertex-to-triangle distances between two meshes.
#[derive(Clone, Debug)]
pub struct MeshDeviation {
    pub source_samples: usize,
    pub target_samples: usize,
    pub max_source_to_target_mm: f64,
    pub max_target_to_source_mm: f64,
}

fn compare_mesh_samples(a: &Mesh, b: &Mesh, stop: Stop) -> R<MeshDeviation> {
    // Bound repeated closest-point validation and triangle traversal, independently
    // for each direction. The result is not a Hausdorff or limit-surface bound.
    fn direction(a: &Mesh, b: &Mesh, stop: Stop) -> R<(usize, f64)> {
        let work = b.vertices.len().saturating_add(b.triangles.len()).max(1);
        let count = a.vertices.len().min((1_000_000 / work).clamp(1, 64));
        if count == 0 {
            return Err("比較メッシュに頂点がありません。".into());
        }
        let mut maximum = 0_f64;
        for i in 0..count {
            kb::stopped(stop)?;
            let p = a.vertices[i * a.vertices.len() / count];
            let q = mesh_fabrication::closest_point(b, p, stop)?;
            let distance = (p[0] - q[0]).hypot(p[1] - q[1]).hypot(p[2] - q[2]);
            if !distance.is_finite() {
                return Err("メッシュの比較距離が有限ではありません。".into());
            }
            maximum = maximum.max(distance);
        }
        Ok((count, maximum))
    }
    let (source_samples, max_source_to_target_mm) = direction(a, b, stop)?;
    let (target_samples, max_target_to_source_mm) = direction(b, a, stop)?;
    Ok(MeshDeviation {
        source_samples,
        target_samples,
        max_source_to_target_mm,
        max_target_to_source_mm,
    })
}

fn nurbs_patches(cage: &Cage, stop: Stop) -> R<Vec<NurbsSurface>> {
    kb::stopped(stop)?;
    if cage.grid().is_some() {
        return Ok(vec![cage.grid_surface()?]);
    }
    if let Some(ts) = cage.tspline() {
        // Retain one native tensor surface for regular T-meshes, including rational
        // weights and multiple knot spans. Extract elements only for T-junctions.
        if ts.mesh().is_regular() {
            return Ok(vec![ts.to_nurbs().map_err(|e| e.to_string())?]);
        }
        let mut patches = Vec::new();
        for p in ts.bezier_elements().map_err(|e| e.to_string())? {
            kb::stopped(stop)?;
            let knots = |range: [f64; 2], degree: usize| {
                let mut out = vec![range[0]; degree + 1];
                out.extend(vec![range[1]; degree + 1]);
                out
            };
            patches.push(
                NurbsSurface::from_homogeneous(
                    p.degree,
                    [knots(p.s, p.degree[0]), knots(p.t, p.degree[1])],
                    p.ctrl,
                )
                .map_err(|e| e.to_string())?,
            );
        }
        return Ok(patches);
    }
    let knots = vec![0., 0., 0., 0., 1., 1., 1., 1.];
    let mut patches = Vec::new();
    for patch in cage.acc_patches(stop)? {
        kb::stopped(stop)?;
        let mut points = Vec::with_capacity(16);
        // Match the established Cage::acc_brep control-net ordering (u fastest).
        for j in 0..4 {
            for row in &patch {
                let p = row[j];
                points.push(Vec3::new(p[0], p[1], p[2]));
            }
        }
        patches.push(
            NurbsSurface::new([3, 3], [knots.clone(), knots.clone()], &points, &[1.; 16])
                .map_err(|e| e.to_string())?,
        );
    }
    Ok(patches)
}

fn tensor_cage(patches: &[NurbsSurface], stop: Stop) -> R<Cage> {
    kb::stopped(stop)?;
    let [surface] = patches else {
        return Err("単一 NURBS 曲面のみ T-spline ケージに変換できます。".into());
    };
    if surface.homogeneous().len() > MAX_TENSOR_CAGE_POINTS {
        return Err("NURBS 制御点数がケージ変換の上限を超えています。".into());
    }
    // The existing conversion preserves the rational tensor-product locus and
    // rejects unsupported degrees. It may clamp knots; it does not infer trims,
    // weld disconnected patch arrays, or produce a Catmull-Clark cage.
    let ts = TSpline::from_nurbs(surface).map_err(|e| e.to_string())?;
    kb::stopped(stop)?;
    if ts.mesh().vertices().len() > MAX_TENSOR_CAGE_POINTS {
        return Err("T-spline 制御点数がケージ変換の上限を超えています。".into());
    }
    Cage::from_tspline(ts, stop)
}
