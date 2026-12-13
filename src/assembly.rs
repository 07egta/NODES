//! Small rigid-assembly contracts for independent CAD objects (issue #1247).
//! Frames must be resolved by the document's stable-reference adapter. This
//! module neither owns part definitions nor solves a general constraint system.
use serde::{Deserialize, Serialize};
use solidcraft_geom::Vec3;
use solidcraft_kernel::{Body, DistanceShape, body_distance, place_matrix};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};

pub const MAX_PARTS: usize = 64;
const MAX_LENGTH: f64 = 1e8;
const FRAME_EPS: f64 = 1e-10;
const MAX_CONTACT_FACES: usize = 256;
const MAX_CONTACT_TRIANGLES: usize = 100_000;

fn stop(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        return Err("アセンブリ操作を中止しました。".into());
    }
    Ok(())
}

fn bounded(v: Vec3) -> bool {
    v.is_finite() && v.len() <= MAX_LENGTH
}

/// A right-handed, orthonormal mating frame. The Z axis defines the directed
/// joint axis; the X axis defines angular zero. Origins are in model units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    origin: Vec3,
    x: Vec3,
    z: Vec3,
}

impl Frame {
    pub fn new(origin: Vec3, x: Vec3, z: Vec3) -> Result<Self, String> {
        if !bounded(origin)
            || !x.is_finite()
            || !z.is_finite()
            || (x.len() - 1.0).abs() > FRAME_EPS
            || (z.len() - 1.0).abs() > FRAME_EPS
            || x.dot(z).abs() > FRAME_EPS
        {
            return Err("拘束座標系は有限な右手直交単位座標系である必要があります。".into());
        }
        // Remove accepted roundoff, never repair an arbitrary skew/scale.
        let x = x / x.len();
        let z = z - x * x.dot(z);
        let z = z / z.len();
        Ok(Self { origin, x, z })
    }

    pub fn origin(self) -> Vec3 {
        self.origin
    }

    pub fn x(self) -> Vec3 {
        self.x
    }

    pub fn z(self) -> Vec3 {
        self.z
    }

    pub fn y(self) -> Vec3 {
        self.z.cross(self.x)
    }

    /// Transform a local frame through this part's world placement.
    pub fn transform_frame(self, local: Self) -> Result<Self, String> {
        let transform = |v: Vec3| self.x * v.x + self.y() * v.y + self.z * v.z;
        Self::new(
            self.origin + transform(local.origin),
            transform(local.x),
            transform(local.z),
        )
    }

    /// Column-major rigid transform mapping a local mating frame to this
    /// world frame; compatible with the existing kernel place_matrix API.
    pub fn placement_from(self, local: Self) -> Result<[[f64; 4]; 4], String> {
        let rotate = |v: Vec3| {
            self.x * local.x.dot(v) + self.y() * local.y().dot(v) + self.z * local.z.dot(v)
        };
        let translation = self.origin - rotate(local.origin);
        if !bounded(translation) {
            return Err("部品配置の移動量が範囲外です。".into());
        }
        let column = |axis: Vec3, w: f64| [axis.x, axis.y, axis.z, w];
        Ok([
            column(rotate(Vec3::X), 0.0),
            column(rotate(Vec3::Y), 0.0),
            column(rotate(Vec3::Z), 0.0),
            column(translation, 1.0),
        ])
    }

    /// Materialize a placement using the native kernel, without mutating the
    /// shared definition or baking a new approximation.
    pub fn place(
        self,
        local: Self,
        definition: &Body,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Body, String> {
        stop(cancel)?;
        let matrix = self.placement_from(local)?;
        let body = place_matrix(definition, matrix).map_err(|e| e.to_string())?;
        stop(cancel)?;
        Ok(body)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub min: f64,
    pub max: f64,
}

impl Limits {
    fn validate(self, bound: f64) -> Result<(), String> {
        if !(-bound..=bound).contains(&self.min)
            || !(-bound..=bound).contains(&self.max)
            || self.min > self.max
        {
            return Err("関節の可動範囲が無効です。".into());
        }
        Ok(())
    }

    fn violation(self, value: f64) -> f64 {
        (self.min - value).max(value - self.max).max(0.0)
    }

    fn angular_violation(self, value: f64) -> f64 {
        // +pi and -pi are the same pose. Limits themselves never wrap.
        self.violation(value)
            .min(self.violation(value + TAU))
            .min(self.violation(value - TAU))
    }

    fn dof(self) -> usize {
        usize::from(self.max > self.min)
    }
}

/// Each child has exactly one compound mate. A revolute mate combines a
/// directed coaxial alignment with axial seating (e.g. bolt/plate or hinge).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MateKind {
    Fixed,
    Concentric,
    Plane { offset: f64, opposed: bool },
    Revolute { limits: Limits },
    Prismatic { limits: Limits },
}

/// Coordinates are relative to the parent mating frame. Angles are radians.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Motion {
    Fixed,
    Concentric { slide: f64, radians: f64 },
    Plane { u: f64, v: f64, radians: f64 },
    Revolute { radians: f64 },
    Prismatic { distance: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    pub linear: f64,
    pub angular: f64,
}

impl Tolerance {
    fn validate(self) -> Result<(), String> {
        if !(1e-9..=100.0).contains(&self.linear) || !(1e-12..=0.1).contains(&self.angular) {
            return Err("拘束の長さ・角度公差が範囲外です。".into());
        }
        Ok(())
    }
}

/// Maximum required linear and axis-alignment residuals; coordinate and
/// limit error have the joint's unit (radians for revolute, length for slider).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Residual {
    pub linear: f64,
    pub angular: f64,
    pub coordinate: Option<f64>,
    pub limit_error: Option<f64>,
    pub satisfied: bool,
}

fn angle(a: Vec3, b: Vec3) -> f64 {
    a.cross(b).len().atan2(a.dot(b))
}

impl MateKind {
    fn validate(self) -> Result<(), String> {
        match self {
            Self::Plane { offset, .. } if !(-MAX_LENGTH..=MAX_LENGTH).contains(&offset) => {
                Err("面一致のオフセットが範囲外です。".into())
            }
            Self::Revolute { limits } => limits.validate(PI),
            Self::Prismatic { limits } => limits.validate(MAX_LENGTH),
            _ => Ok(()),
        }
    }

    fn dof(self) -> usize {
        match self {
            Self::Fixed => 0,
            Self::Concentric => 2,
            Self::Plane { .. } => 3,
            Self::Revolute { limits } | Self::Prismatic { limits } => limits.dof(),
        }
    }

    /// Explicit placement for one mate, not an iterative solver. Reject a
    /// mismatched motion or out-of-range coordinate rather than clamp it.
    pub fn target(self, parent: Frame, motion: Motion) -> Result<Frame, String> {
        self.validate()?;
        let (u, v, w, theta, opposed) = match (self, motion) {
            (Self::Fixed, Motion::Fixed) => (0.0, 0.0, 0.0, 0.0, false),
            (Self::Concentric, Motion::Concentric { slide, radians }) => {
                (0.0, 0.0, slide, radians, false)
            }
            (Self::Plane { offset, opposed }, Motion::Plane { u, v, radians }) => {
                (u, v, offset, radians, opposed)
            }
            (Self::Revolute { limits }, Motion::Revolute { radians })
                if (limits.min..=limits.max).contains(&radians) =>
            {
                (0.0, 0.0, 0.0, radians, false)
            }
            (Self::Prismatic { limits }, Motion::Prismatic { distance })
                if (limits.min..=limits.max).contains(&distance) =>
            {
                (0.0, 0.0, distance, 0.0, false)
            }
            _ => return Err("拘束の種類または指定可動域に合わない操作です。".into()),
        };
        if ![u, v, w]
            .iter()
            .all(|value| (-MAX_LENGTH..=MAX_LENGTH).contains(value))
            || !(-PI..=PI).contains(&theta)
        {
            return Err("移動量または角度が範囲外です。".into());
        }
        let (sin, cos) = theta.sin_cos();
        let origin = parent.origin + parent.x * u + parent.y() * v + parent.z * w;
        let x = parent.x * cos + parent.y() * sin;
        let z = if opposed { -parent.z } else { parent.z };
        Frame::new(origin, x, z)
    }

    /// Diagnose the current resolved world frames independently of placement.
    pub fn residual(
        self,
        parent: Frame,
        child: Frame,
        tolerance: Tolerance,
    ) -> Result<Residual, String> {
        self.validate()?;
        tolerance.validate()?;
        let delta = child.origin - parent.origin;
        let axial = delta.dot(parent.z);
        let radial = (delta - parent.z * axial).len();
        let axis_error = angle(parent.z, child.z);
        let orientation = axis_error.max(angle(parent.x, child.x));
        let (linear, angular, coordinate, limit_error, limit_tol) = match self {
            Self::Fixed => (delta.len(), orientation, None, None, 0.0),
            Self::Concentric => (radial, axis_error, None, None, 0.0),
            Self::Plane { offset, opposed } => {
                let target_z = if opposed { -parent.z } else { parent.z };
                (
                    (axial - offset).abs(),
                    angle(target_z, child.z),
                    None,
                    None,
                    0.0,
                )
            }
            Self::Revolute { limits } => {
                let coordinate = (axis_error <= tolerance.angular)
                    .then(|| parent.y().dot(child.x).atan2(parent.x.dot(child.x)));
                (
                    delta.len(),
                    axis_error,
                    coordinate,
                    coordinate.map(|q| limits.angular_violation(q)),
                    tolerance.angular,
                )
            }
            Self::Prismatic { limits } => (
                radial,
                orientation,
                Some(axial),
                Some(limits.violation(axial)),
                tolerance.linear,
            ),
        };
        let satisfied = linear <= tolerance.linear
            && angular <= tolerance.angular
            && limit_error.is_none_or(|error| error <= limit_tol);
        Ok(Residual {
            linear,
            angular,
            coordinate,
            limit_error,
            satisfied,
        })
    }
}

/// Use the existing scene's non-reused object IDs, not a second allocator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub object: u64,
    pub grounded: bool,
}

/// R is the caller's persistent selection type. The resolver must verify
/// ownership, revision/lineage and unique resolution before returning a frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor<R> {
    pub object: u64,
    pub reference: R,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mate<R> {
    pub parent: Anchor<R>,
    pub child: Anchor<R>,
    pub kind: MateKind,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MateReport {
    pub parent: u64,
    pub child: u64,
    pub residual: Option<Residual>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AssemblyReport {
    /// Structural mobility for the supported forest; not a solved Jacobian.
    /// Limits of zero width remove the corresponding nominal freedom.
    pub nominal_dof: usize,
    pub floating_roots: Vec<u64>,
    pub current_satisfied: bool,
    pub mates: Vec<MateReport>,
}

struct Forest {
    roots: Vec<u64>,
    floating_roots: Vec<u64>,
    nominal_dof: usize,
    order: Vec<usize>,
}

fn forest<R>(
    parts: &[Part],
    mates: &[Mate<R>],
    cancel: &dyn Fn() -> bool,
) -> Result<Forest, String> {
    stop(cancel)?;
    if parts.is_empty() || parts.len() > MAX_PARTS || mates.len() >= MAX_PARTS {
        return Err("アセンブリの部品・拘束数が範囲外です。".into());
    }
    let mut objects = BTreeMap::new();
    for part in parts {
        if part.object == 0 || objects.insert(part.object, part.grounded).is_some() {
            return Err("部品IDが無効または重複しています。".into());
        }
    }
    let mut parents = BTreeMap::new();
    let mut nominal_dof = 0;
    for mate in mates {
        stop(cancel)?;
        mate.kind.validate()?;
        let (a, b) = (mate.parent.object, mate.child.object);
        if !objects.contains_key(&a) || !objects.contains_key(&b) {
            return Err(format!("拘束 {a} → {b} の参照先部品がありません。"));
        }
        if a == b || objects[&b] || parents.insert(b, a).is_some() {
            return Err(format!(
                "拘束 {a} → {b}: 自己拘束・固定済み子・複数親は未対応です。"
            ));
        }
        nominal_dof += mate.kind.dof();
    }
    let roots: Vec<_> = objects
        .keys()
        .filter(|id| !parents.contains_key(*id))
        .copied()
        .collect();
    let floating_roots: Vec<_> = roots.iter().copied().filter(|id| !objects[id]).collect();
    nominal_dof += 6 * floating_roots.len();
    let mut reached: BTreeSet<_> = roots.iter().copied().collect();
    let mut order = Vec::with_capacity(mates.len());
    while order.len() < mates.len() {
        stop(cancel)?;
        let before = order.len();
        for (index, mate) in mates.iter().enumerate() {
            if reached.contains(&mate.parent.object) && reached.insert(mate.child.object) {
                order.push(index);
            }
        }
        if before == order.len() {
            return Err("閉ループ拘束は未対応です。".into());
        }
    }
    Ok(Forest {
        roots,
        floating_roots,
        nominal_dof,
        order,
    })
}

/// Compute an all-or-nothing rigid placement plan for a directed forest.
/// Root poses (including ungrounded roots) stay unchanged. Local frames must
/// be uniquely resolved by the caller. Motions are keyed by child object ID.
/// This function changes no scene, part definition, or saved document.
pub fn plan_placements<R>(
    parts: &[Part],
    mates: &[Mate<R>],
    roots: &BTreeMap<u64, Frame>,
    motions: &BTreeMap<u64, Motion>,
    resolve_local: impl Fn(&Anchor<R>) -> Result<Frame, String>,
    cancel: &dyn Fn() -> bool,
) -> Result<BTreeMap<u64, Frame>, String> {
    let forest = forest(parts, mates, cancel)?;
    if roots.len() != forest.roots.len() || forest.roots.iter().any(|id| !roots.contains_key(id)) {
        return Err("根部品の配置が欠落または余分です。".into());
    }
    if motions.len() != mates.len()
        || mates
            .iter()
            .any(|mate| !motions.contains_key(&mate.child.object))
    {
        return Err("拘束の指定座標が欠落または余分です。".into());
    }
    let mut plan = roots.clone();
    for index in forest.order {
        stop(cancel)?;
        let mate = &mates[index];
        let parent = plan[&mate.parent.object].transform_frame(resolve_local(&mate.parent)?)?;
        stop(cancel)?;
        let local_child = resolve_local(&mate.child)?;
        stop(cancel)?;
        let target = mate.kind.target(parent, motions[&mate.child.object])?;
        let matrix = target.placement_from(local_child)?;
        let placed = Frame::new(
            Vec3::new(matrix[3][0], matrix[3][1], matrix[3][2]),
            Vec3::new(matrix[0][0], matrix[0][1], matrix[0][2]),
            Vec3::new(matrix[2][0], matrix[2][1], matrix[2][2]),
        )?;
        plan.insert(mate.child.object, placed);
    }
    stop(cancel)?;
    Ok(plan)
}

/// Count independent freedoms of a directed forest. Cycles, multiple mates
/// per child and a grounded child are outside this contract, not evidence
/// of a specific mathematical rank or overconstraint. Reject explicitly.
pub fn analyze<R>(
    parts: &[Part],
    mates: &[Mate<R>],
    tolerance: Tolerance,
    resolve: impl Fn(&Anchor<R>) -> Result<Frame, String>,
    cancel: &dyn Fn() -> bool,
) -> Result<AssemblyReport, String> {
    tolerance.validate()?;
    let forest = forest(parts, mates, cancel)?;
    let mut reports = Vec::with_capacity(mates.len());
    for mate in mates {
        stop(cancel)?;
        let result = resolve(&mate.parent).and_then(|parent| {
            resolve(&mate.child).and_then(|child| mate.kind.residual(parent, child, tolerance))
        });
        stop(cancel)?;
        let (residual, error) = match result {
            Ok(residual) => (Some(residual), None),
            Err(error) => (None, Some(error)),
        };
        reports.push(MateReport {
            parent: mate.parent.object,
            child: mate.child.object,
            residual,
            error,
        });
    }
    let current_satisfied = reports
        .iter()
        .all(|report| report.residual.is_some_and(|r| r.satisfied));
    Ok(AssemblyReport {
        nominal_dof: forest.nominal_dof,
        floating_roots: forest.floating_roots,
        current_satisfied,
        mates: reports,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactStatus {
    /// Touching, near-touching or overlapping; not a penetration-depth result.
    ContactOrOverlap,
    /// No contact reported at the kernel's fine tessellation tolerance.
    NoContactReported,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SurfaceClearance {
    pub distance: f64,
    /// The kernel refined this estimate on native features, not a global proof.
    pub native_features: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ContactReport {
    pub status: ContactStatus,
    pub contact_gap: f64,
    pub clearance: Option<SurfaceClearance>,
}

/// Static pair diagnostic for already placed, valid single-shell native bodies.
/// Use the existing contact and body-distance kernels; no new collision engine.
/// Cancellation is cooperative between calls (not inside a native kernel).
pub fn contact(a: &Body, b: &Body, cancel: &dyn Fn() -> bool) -> Result<ContactReport, String> {
    stop(cancel)?;
    for body in [a, b] {
        if body.is_mesh() || body.shell_count() != 1 || body.face_count() > MAX_CONTACT_FACES {
            return Err("干渉診断は小規模な単一閉シェルB-repのみ対応します。".into());
        }
        let valid = solidcraft_kernel::guard("assembly validation", || {
            Ok(
                solidcraft_kernel::boolean_checked::has_closed_native_shells(body)
                    && body.validity().is_empty(),
            )
        })
        .map_err(|e| e.to_string())?;
        stop(cancel)?;
        if !valid {
            return Err("干渉診断の部品が妥当な閉ソリッドではありません。".into());
        }
    }
    let chord = (a.size().max(b.size()) * 1e-4).max(1e-6);
    if !chord.is_finite() || chord > MAX_LENGTH {
        return Err("干渉診断の寸法が範囲外です。".into());
    }
    let am = a.tessellate(chord).map_err(|e| e.to_string())?;
    stop(cancel)?;
    let bm = b.tessellate(chord).map_err(|e| e.to_string())?;
    stop(cancel)?;
    for mesh in [&am, &bm] {
        if mesh.triangles.is_empty() || mesh.triangles.len() > MAX_CONTACT_TRIANGLES {
            return Err("干渉診断の三角形数が範囲外です。".into());
        }
    }
    let meets =
        solidcraft_kernel::guard("assembly contact", || a.meets(b)).map_err(|e| e.to_string())?;
    stop(cancel)?;
    if meets {
        return Ok(ContactReport {
            status: ContactStatus::ContactOrOverlap,
            contact_gap: 2.0 * chord,
            clearance: None,
        });
    }
    let sa = DistanceShape::new(a, &am, chord);
    let sb = DistanceShape::new(b, &bm, chord);
    let distance = solidcraft_kernel::guard("assembly clearance", || {
        body_distance(&sa, &sb, f64::INFINITY)
    })
    .map_err(|e| e.to_string())?;
    stop(cancel)?;
    let distance = distance.ok_or("クリアランスを評価できませんでした。")?;
    if !distance.distance.is_finite() || distance.distance <= 2.0 * chord {
        return Err("接触判定と距離の結果が一致しません。干渉は未確定です。".into());
    }
    Ok(ContactReport {
        status: ContactStatus::NoContactReported,
        contact_gap: 2.0 * chord,
        clearance: Some(SurfaceClearance {
            distance: distance.distance,
            native_features: distance.exact,
        }),
    })
}
