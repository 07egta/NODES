//! Read-only FDM preflight. This is an inspection of the supplied triangle
//! mesh (including a B-rep's existing preview), never a slicing certificate.
use crate::engine::{cancelled, cross, dot, length, num, shape, sub};
use crate::mesh_fabrication::{audit, signed_volume, split_islands};
use crate::mesh_geometry_checks::{nonadjacent_contacts, sampled_thickness};
use crate::model::{DataType, MAX_ITEMS, Mesh, NodeKind, NodeSpec, Value, g, i, n};
use crate::print_info::{fits_in_volume, is_overhang_face};

type P = [f64; 3];
const UNKNOWN: f64 = -1.;
const MAX_BOX_COMPARISONS: usize = 32_768;
const PLATE_TOLERANCE: f64 = 1e-6;
pub const REPORT_FIELDS: [&str; 29] = [
    "status",
    "source",
    "indexed_closed",
    "boundary_edges",
    "nonmanifold_edges",
    "nonmanifold_vertices",
    "orientation_conflicts",
    "duplicate_faces",
    "degenerate_faces",
    "isolated_vertices",
    "duplicate_vertices",
    "nonadjacent_contacts",
    "shells",
    "nonpositive_shells",
    "small_shells",
    "sampled_wall_mm",
    "wall_samples",
    "target_wall_mm",
    "overhang_faces",
    "overhang_area_percent",
    "size_x_mm",
    "size_y_mm",
    "size_z_mm",
    "fits",
    "estimated_volume_mm3",
    "brep_closed",
    "high_layer_ratio",
    "sampled_thin_wall",
    "raised_shells",
];

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub nozzle_mm: f64,
    pub layer_mm: f64,
    /// Zero selects two nozzle diameters as an editable heuristic, not extrusion width.
    pub wall_mm: f64,
    pub bed_mm: [f64; 3],
    pub tilt_deg: f64,
    pub azimuth_deg: f64,
    pub overhang_deg: f64,
    pub samples: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            nozzle_mm: 0.4,
            layer_mm: 0.2,
            wall_mm: 0.,
            bed_mm: [180.; 3],
            tilt_deg: 0.,
            azimuth_deg: 0.,
            overhang_deg: 45.,
            samples: 64,
        }
    }
}

impl Settings {
    fn validate(self) -> Result<(), String> {
        if !(0.01..=10.).contains(&self.nozzle_mm)
            || !(0.001..=10.).contains(&self.layer_mm)
            || !(0.0..=100.).contains(&self.wall_mm)
            || self.bed_mm.iter().any(|x| !(0.01..=10000.).contains(x))
            || !(0.0..=180.).contains(&self.tilt_deg)
            || !(-360.0..=360.).contains(&self.azimuth_deg)
            || !(0.0..=90.).contains(&self.overhang_deg)
            || !(1..=512).contains(&self.samples)
        {
            return Err("造形設定が範囲外です（単位 mm、角度 °）。".into());
        }
        Ok(())
    }

    fn target_wall(self) -> f64 {
        if self.wall_mm == 0. {
            2. * self.nozzle_mm
        } else {
            self.wall_mm
        }
    }
}

/// Fixed field order shared with the numeric node; -1 means unknown/not applicable.
/// Status: 0 = no risk observed by these limited checks, 1 = caution,
/// 2 = detected problem, 3 = incomplete without an already detected problem.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub values: [f64; REPORT_FIELDS.len()],
    pub notes: Vec<String>,
}

impl Report {
    /// Named JSON for consumers of the Rust API (no filesystem side effects).
    /// Unknown numeric fields are null, never a plausible zero or NaN.
    pub fn to_json(&self) -> serde_json::Value {
        let mut fields = serde_json::Map::new();
        for (name, value) in REPORT_FIELDS.into_iter().zip(self.values) {
            fields.insert(
                name.into(),
                if value == UNKNOWN {
                    serde_json::Value::Null
                } else {
                    serde_json::Value::from(value)
                },
            );
        }
        serde_json::json!({"schema_version": 1, "fields": fields, "notes": &self.notes})
    }
}

#[derive(Clone, Copy)]
struct Frame {
    axes: [P; 3],
}

impl Frame {
    fn new(settings: Settings) -> Self {
        let (s, c) = settings.tilt_deg.to_radians().sin_cos();
        let (a, b) = settings.azimuth_deg.to_radians().sin_cos();
        Self {
            axes: [[b * c, a * c, -s], [-a, b, 0.], [b * s, a * s, c]],
        }
    }

    fn project(self, p: P) -> P {
        self.axes.map(|axis| dot(axis, p))
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: P,
    hi: P,
}

impl Bounds {
    fn size(self) -> P {
        sub(self.hi, self.lo)
    }

    fn separated(self, other: Self) -> bool {
        (0..3).any(|k| self.hi[k] < other.lo[k] || other.hi[k] < self.lo[k])
    }
}

fn bounds(mesh: &Mesh, frame: Frame, origin: P, stop: &dyn Fn() -> bool) -> Result<Bounds, String> {
    let mut out = Bounds {
        lo: [f64::INFINITY; 3],
        hi: [f64::NEG_INFINITY; 3],
    };
    for (j, t) in mesh.triangles.iter().enumerate() {
        if j.is_multiple_of(512) {
            cancelled(stop)?;
        }
        for &v in t {
            let p = frame.project(sub(mesh.vertices[v as usize], origin));
            for (k, x) in p.into_iter().enumerate() {
                out.lo[k] = out.lo[k].min(x);
                out.hi[k] = out.hi[k].max(x);
            }
        }
    }
    if out.lo.iter().chain(&out.hi).all(|v| v.is_finite()) {
        Ok(out)
    } else {
        Err("造形寸法を計算できません（空または無効な形状）。".into())
    }
}

fn source(value: &Value) -> Result<(&Mesh, f64, f64), String> {
    match value {
        Value::Mesh(m) => Ok((m, 0., UNKNOWN)),
        Value::Solid(s) => Ok((s.preview(), 1., 1.)),
        Value::Brep(b) => Ok((b.preview(), 2., if b.is_closed() { 1. } else { 0. })),
        _ => Err("メッシュまたは B-rep 立体を接続してください。".into()),
    }
}

fn origin(mesh: &Mesh) -> Result<P, String> {
    mesh.triangles
        .first()
        .and_then(|t| mesh.vertices.get(t[0] as usize))
        .copied()
        .ok_or_else(|| "検査する面がありません。".into())
}

fn recover<T>(
    result: Result<T, String>,
    notes: &mut Vec<String>,
    label: &str,
    stop: &dyn Fn() -> bool,
) -> Result<Option<T>, String> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) => {
            if error == "計算を停止しました。" {
                return Err(error);
            }
            cancelled(stop)?;
            notes.push(format!("{label}: {error}"));
            Ok(None)
        }
    }
}

/// Scan original face IDs; only the optional index node allocates an index list.
/// A face on the actual lowest plane is excluded, not an entire first layer.
fn overhangs(
    mesh: &Mesh,
    frame: Frame,
    origin: P,
    lowest: f64,
    limit: f64,
    stop: &dyn Fn() -> bool,
    mut hit: impl FnMut(usize) -> Result<(), String>,
) -> Result<(usize, f64), String> {
    let mut count = 0;
    let mut total = 0.;
    let mut risk = 0.;
    for (j, t) in mesh.triangles.iter().enumerate() {
        if j.is_multiple_of(512) {
            cancelled(stop)?;
        }
        let [a, b, c] = t.map(|v| sub(mesh.vertices[v as usize], origin));
        let normal = cross(sub(b, a), sub(c, a));
        let magnitude = length(normal);
        if !magnitude.is_finite() {
            return Err("面積が有限ではありません。".into());
        }
        if magnitude < 1e-12 {
            continue;
        }
        let area = magnitude / 2.;
        total += area;
        let on_plate = [a, b, c]
            .iter()
            .all(|p| (dot(*p, frame.axes[2]) - lowest).abs() <= PLATE_TOLERANCE);
        let unit = normal.map(|v| v / magnitude);
        if !on_plate && is_overhang_face(frame.project(unit), limit) {
            count += 1;
            risk += area;
            hit(j)?;
        }
    }
    if !total.is_finite() || !risk.is_finite() || total <= 0. {
        return Err("張り出し面積を計算できません。".into());
    }
    cancelled(stop)?;
    Ok((count, 100. * (risk / total)))
}

/// Read-only preflight of one geometry item in model units assumed to be mm.
pub fn analyze(
    value: &Value,
    settings: Settings,
    stop: &dyn Fn() -> bool,
) -> Result<Report, String> {
    settings.validate()?;
    cancelled(stop)?;
    let (mesh, source_kind, brep_closed) = source(value)?;
    // The existing audit validates all indices and coordinates before any direct indexing.
    let topology = audit(mesh, stop)?;
    let origin = origin(mesh)?;
    let frame = Frame::new(settings);
    let outer = bounds(mesh, frame, origin, stop)?;
    let size = outer.size();
    let fits = fits_in_volume(size, settings.bed_mm);
    let mut notes = Vec::new();
    let mut v = [UNKNOWN; REPORT_FIELDS.len()];
    v[1] = source_kind;
    v[2] = u8::from(topology.closed_oriented()) as f64;
    v[3] = topology.boundary_edges as f64;
    v[4] = topology.non_manifold_edges as f64;
    v[5] = topology.non_manifold_vertices as f64;
    v[6] = topology.orientation_conflicts as f64;
    v[7] = topology.duplicate_faces as f64;
    v[8] = topology.degenerate_faces as f64;
    v[9] = topology.isolated_vertices as f64;
    v[10] = topology.duplicate_vertices as f64;
    v[16] = 0.;
    v[17] = settings.target_wall();
    v[20..23].copy_from_slice(&size);
    v[23] = u8::from(fits) as f64;
    v[25] = brep_closed;
    v[26] = u8::from(settings.layer_mm > 0.8 * settings.nozzle_mm) as f64;

    if let Some(contacts) = recover(
        nonadjacent_contacts(mesh, stop),
        &mut notes,
        "自己接触",
        stop,
    )? {
        v[11] = contacts as f64;
    }
    if let Some((count, area)) = recover(
        overhangs(
            mesh,
            frame,
            origin,
            outer.lo[2],
            settings.overhang_deg,
            stop,
            |_| Ok(()),
        ),
        &mut notes,
        "張り出し",
        stop,
    )? {
        v[18] = count as f64;
        v[19] = area.clamp(0., 100.);
    }

    // Connected indexed shells, not proven distinct physical parts. Nested
    // cavities and overlapping bounding boxes intentionally remain ambiguous.
    let mut eligible = false;
    if let Some(islands) = recover(split_islands(mesh, stop), &mut notes, "分離殻", stop)? {
        v[12] = islands.len() as f64;
        let mut small = 0;
        let mut raised = 0;
        let mut nonpositive = 0;
        let mut volume = 0.;
        let mut volumes_known = topology.closed_oriented() && brep_closed != 0.;
        let mut boxes = Vec::<Bounds>::with_capacity(islands.len());
        let mut disjoint = true;
        let mut comparisons: usize = 0;
        for island in &islands {
            cancelled(stop)?;
            let b = bounds(island, frame, origin, stop)?;
            let [x, y, z] = b.size();
            if x < settings.nozzle_mm || y < settings.nozzle_mm || z < settings.layer_mm {
                small += 1;
            }
            if b.lo[2] - outer.lo[2] > settings.layer_mm {
                raised += 1;
            }
            if disjoint {
                for previous in &boxes {
                    comparisons += 1;
                    if comparisons.is_multiple_of(512) {
                        cancelled(stop)?;
                    }
                    if comparisons > MAX_BOX_COMPARISONS || !b.separated(*previous) {
                        disjoint = false;
                        break;
                    }
                }
            }
            boxes.push(b);
            if volumes_known {
                match recover(signed_volume(island, stop), &mut notes, "殻体積", stop)? {
                    Some(signed) => {
                        if signed <= 0. {
                            nonpositive += 1;
                        }
                        volume += signed;
                    }
                    None => volumes_known = false,
                }
            }
        }
        v[14] = small as f64;
        v[28] = raised as f64;
        if volumes_known {
            v[13] = nonpositive as f64;
        }
        eligible = volumes_known
            && nonpositive == 0
            && disjoint
            && v[11] == 0.
            && volume.is_finite()
            && volume > 0.;
        if eligible {
            v[24] = volume;
        } else {
            notes.push("体積・肉厚: 開殻、反転、接触、入れ子、または判定上限のため未確定。".into());
        }
    }

    if eligible
        && let Some((wall, samples)) = recover(
            sampled_thickness(mesh, settings.samples, stop),
            &mut notes,
            "肉厚サンプル",
            stop,
        )?
    {
        v[15] = wall;
        v[16] = samples as f64;
        v[27] = u8::from(wall < settings.target_wall()) as f64;
    }

    let problem = !topology.closed_oriented()
        || brep_closed == 0.
        || v[11] > 0.
        || (v[12] == 1. && v[13] > 0.)
        || !fits;
    let incomplete = [11, 12, 13, 14, 15, 18, 24, 27, 28]
        .iter()
        .any(|&j| v[j] == UNKNOWN);
    let caution = topology.isolated_vertices > 0
        || topology.duplicate_vertices > 0
        || v[12] > 1.
        || v[13] > 0.
        || v[14] > 0.
        || v[18] > 0.
        || v[26] > 0.
        || v[27] > 0.
        || v[28] > 0.;
    v[0] = if problem {
        2.
    } else if incomplete {
        3.
    } else if caution {
        1.
    } else {
        0.
    };
    if source_kind != 0. {
        notes
            .push("B-rep は既存の表示/STL 三角形近似を検査。解析曲面の保証ではありません。".into());
    }
    notes.push("最小肉厚・微小突起・支持・造形成功を保証する検査ではありません。".into());
    cancelled(stop)?;
    Ok(Report { values: v, notes })
}

/// Original zero-based face numbers of downward-facing candidates.
/// The direction is computed from the supplied winding, not repaired normals.
pub fn risk_faces(
    value: &Value,
    settings: Settings,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<usize>, String> {
    settings.validate()?;
    cancelled(stop)?;
    let (mesh, _, _) = source(value)?;
    audit(mesh, stop)?;
    let origin = origin(mesh)?;
    let frame = Frame::new(settings);
    let outer = bounds(mesh, frame, origin, stop)?;
    let mut faces = Vec::new();
    overhangs(
        mesh,
        frame,
        origin,
        outer.lo[2],
        settings.overhang_deg,
        stop,
        |j| {
            if faces.len() >= MAX_ITEMS {
                return Err("張り出し面番号が出力上限を超えました。".into());
            }
            faces.push(j);
            Ok(())
        },
    )?;
    Ok(faces)
}

const SHAPE: crate::model::InputSpec = g("shape", "メッシュ/B-rep", DataType::DisplayGeometry);
const TILT: crate::model::InputSpec = n("tilt", "造形Z傾斜 °", 0., 0., 180., 1.);
const AZIMUTH: crate::model::InputSpec = n("azimuth", "方位 °", 0., -360., 360., 1.);
const ANGLE: crate::model::InputSpec = n("overhang", "張り出し限界 °", 45., 0., 90., 1.);
static PREFLIGHT: NodeSpec = NodeSpec {
    label: "3Dプリント総合診断",
    category: "立体",
    description: "mm前提の29数値。順番: 状態(0未検出/1注意/2問題/3未完了)、入力種別、閉殻、境界辺、非多様体辺・頂点、面向き不一致、重複面、退化面、孤立・重複頂点、自己接触、殻数、非正体積殻、微小殻、肉厚サンプルmm、実サンプル数、目標肉厚、張り出し面数・面積%、XYZ寸法、収まり、推定体積mm³、B-rep閉殻、積層比注意、薄肉注意、浮き殻。-1は未確定。造形成功は保証しません。",
    keywords: "print preflight manufacturing FDM analysis 3d printer 造形 製造 肉厚 自己交差",
    inputs: &[
        SHAPE,
        n("nozzle", "ノズル径 mm", 0.4, 0.01, 10., 0.05),
        n("layer", "積層高さ mm", 0.2, 0.001, 10., 0.01),
        n("wall", "目標肉厚 mm (0=径×2)", 0., 0., 100., 0.05),
        n("bed_x", "造形X mm", 180., 0.01, 10000., 1.),
        n("bed_y", "造形Y mm", 180., 0.01, 10000., 1.),
        n("bed_z", "造形Z mm", 180., 0.01, 10000., 1.),
        TILT,
        AZIMUTH,
        ANGLE,
        i("samples", "肉厚サンプル数", 64., 1., 512.),
    ],
    output: DataType::Number,
};

static RISK_FACES: NodeSpec = NodeSpec {
    label: "造形張り出し面番号",
    category: "立体",
    description: "指定造形方向で張り出す三角形の0始まり番号。最下平面は除外。元の面向きに依存し、支持・ブリッジ・実機適性は未検査。B-repは表示三角形の番号。",
    keywords: "print overhang faces indices orientation 造形 張り出し 面番号",
    inputs: &[SHAPE, TILT, AZIMUTH, ANGLE],
    output: DataType::Number,
};

pub fn spec(kind: NodeKind) -> &'static NodeSpec {
    if kind == NodeKind::PrintRiskFaces {
        &RISK_FACES
    } else {
        &PREFLIGHT
    }
}

pub fn run(kind: NodeKind, a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    let value = shape(a)?;
    match kind {
        NodeKind::PrintPreflight => {
            let samples = num(a, 10)?;
            if samples.fract() != 0. || !(1.0..=512.).contains(&samples) {
                return Err("肉厚サンプル数は1〜512の整数です。".into());
            }
            let settings = Settings {
                nozzle_mm: num(a, 1)?,
                layer_mm: num(a, 2)?,
                wall_mm: num(a, 3)?,
                bed_mm: [num(a, 4)?, num(a, 5)?, num(a, 6)?],
                tilt_deg: num(a, 7)?,
                azimuth_deg: num(a, 8)?,
                overhang_deg: num(a, 9)?,
                samples: samples as usize,
            };
            Ok(analyze(value, settings, stop)?
                .values
                .into_iter()
                .map(Value::Number)
                .collect())
        }
        NodeKind::PrintRiskFaces => {
            let settings = Settings {
                tilt_deg: num(a, 1)?,
                azimuth_deg: num(a, 2)?,
                overhang_deg: num(a, 3)?,
                ..Settings::default()
            };
            Ok(risk_faces(value, settings, stop)?
                .into_iter()
                .map(|id| Value::Number(id as f64))
                .collect())
        }
        _ => Err("造形診断ノードが不明です。".into()),
    }
}
