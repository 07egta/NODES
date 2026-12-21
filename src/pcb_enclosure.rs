//! Bounded mechanical PCB interchange (JSON v1); no electrical design.
//! Coordinates are right-handed XYZ, board bottom at Z=0, internal units mm.
//! Geometry is delegated to the existing B-rep bridge.
use crate::curve_geometry::{CurveGeometry, dot, norm, sub};
use crate::kernel_bridge::{self as cad, Bool, BrepValue, Stop};
use crate::model::Curve;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const EPS: f64 = 1e-6;
const LIMIT: f64 = 1e5;
const MAX_BYTES: usize = 256 * 1024;

type R<T> = Result<T, String>;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Unit {
    Mm,
    Inch,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    MinX,
    MaxX,
    MinY,
    MaxY,
}

impl Side {
    fn axis(self) -> usize {
        match self {
            Self::MinX | Self::MaxX => 0,
            Self::MinY | Self::MaxY => 1,
        }
    }

    fn low(self) -> bool {
        matches!(self, Self::MinX | Self::MinY)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Bounds {
    fn valid(self) -> bool {
        self.min.into_iter().chain(self.max).all(coordinate)
            && self.min.into_iter().zip(self.max).all(|(a, b)| b - a > EPS)
    }

    fn scale(&mut self, factor: f64) {
        self.min = self.min.map(|x| x * factor);
        self.max = self.max.map(|x| x * factor);
    }

    fn inside(self, outer: Self, gap: f64) -> bool {
        (0..3).all(|i| self.min[i] - outer.min[i] >= gap && outer.max[i] - self.max[i] >= gap)
    }

    fn overlaps(self, other: Self, gap: f64) -> bool {
        (0..3).all(|i| self.max[i] + gap >= other.min[i] && other.max[i] + gap >= self.min[i])
    }

    fn expanded(self, gap: f64) -> Self {
        Self {
            min: self.min.map(|v| v - gap),
            max: self.max.map(|v| v + gap),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Hole {
    id: String,
    center: [f64; 2],
    diameter: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Component {
    id: String,
    bounds: Bounds,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Connector {
    id: String,
    side: Side,
    bounds: Bounds,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Enclosure {
    cavity: Bounds,
    wall: f64,
    clearance: f64,
    post_wall: f64,
}

/// Validated input is immutable to callers. Use from_json before generating solids.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Input {
    version: u32,
    units: Unit,
    outline: Vec<[f64; 2]>,
    thickness: f64,
    holes: Vec<Hole>,
    components: Vec<Component>,
    connectors: Vec<Connector>,
    keepouts: Vec<Component>,
    enclosure: Enclosure,
}

pub struct Pcb(Input);

/// A wall opening uses the connector's full bounding envelope, expanded by clearance.
#[derive(Clone, Debug, Serialize)]
pub struct Opening {
    pub id: String,
    pub side: Side,
    pub cutter: Bounds,
}

/// Empty issues means only the supported envelope checks passed.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub issues: Vec<String>,
    pub openings: Vec<Opening>,
}

/// Separate editable B-rep parts: board, floor, four walls and mounting posts.
pub struct Parts {
    pub board: BrepValue,
    pub floor: BrepValue,
    pub walls: Vec<BrepValue>,
    pub posts: Vec<BrepValue>,
}

fn coordinate(x: f64) -> bool {
    x.is_finite() && x.abs() <= LIMIT
}

fn positive(x: f64) -> bool {
    coordinate(x) && x > EPS
}

fn checkpoint(stop: Stop<'_>) -> R<()> {
    if stop() {
        Err("計算を停止しました。".into())
    } else {
        Ok(())
    }
}

fn point(p: [f64; 2]) -> [f64; 3] {
    [p[0], p[1], 0.]
}

fn outline_curve(outline: &[[f64; 2]]) -> Curve {
    Curve {
        points: outline.iter().copied().map(point).collect(),
        closed: true,
        geometry: None,
    }
}

// The simple ring is independently validated by polygon_triangulation.
// Return signed nearest edge distance (positive inside, zero at boundary).
fn edge_distance(ring: &[[f64; 2]], p: [f64; 2]) -> f64 {
    let mut inside = false;
    let mut distance = f64::INFINITY;
    for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let ab = sub(point(b), point(a));
        let ap = sub(point(p), point(a));
        let t = (dot(ap, ab) / dot(ab, ab)).clamp(0., 1.);
        distance = distance.min(norm(std::array::from_fn(|i| ap[i] - t * ab[i])));
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1])
        {
            inside = !inside;
        }
    }
    if inside { distance } else { -distance }
}

fn distance2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn solid(bounds: Bounds, stop: Stop<'_>) -> R<BrepValue> {
    let size: [f64; 3] = std::array::from_fn(|i| bounds.max[i] - bounds.min[i]);
    let body = cad::box_solid(size[0], size[1], size[2], stop)?;
    cad::translate(
        &body,
        [
            bounds.min[0] + size[0] / 2.,
            bounds.min[1] + size[1] / 2.,
            bounds.min[2],
        ],
        stop,
    )
}

fn round_curve(center: [f64; 2], radius: f64, z: f64, stop: Stop<'_>) -> R<Curve> {
    cad::curve_value(
        CurveGeometry::circle([center[0], center[1], z], [0., 0., 1.], radius)?,
        stop,
    )
}

impl Pcb {
    /// Only the documented JSON v1 dialect is supported. Never guesses units,
    /// silently ignores fields, or interprets KiCad/STEP as this dialect.
    pub fn from_json(text: &str, stop: Stop<'_>) -> R<Self> {
        checkpoint(stop)?;
        if text.len() > MAX_BYTES {
            return Err("PCB JSON が入力容量上限を超えています。".into());
        }
        let mut input: Input = serde_json::from_str(text)
            .map_err(|e| format!("未対応または不正な PCB JSON v1: {e}"))?;
        if input.version != 1
            || !(3..=256).contains(&input.outline.len())
            || input.holes.len() > 64
            || input.components.len() > 128
            || input.connectors.len() > 16
            || input.keepouts.len() > 128
        {
            return Err("PCB の版または要素数が対応範囲外です。".into());
        }
        let factor = if input.units == Unit::Inch { 25.4 } else { 1. };
        for p in &mut input.outline {
            *p = p.map(|x| x * factor);
        }
        input.thickness *= factor;
        for h in &mut input.holes {
            h.center = h.center.map(|x| x * factor);
            h.diameter *= factor;
        }
        for c in input.components.iter_mut().chain(&mut input.keepouts) {
            c.bounds.scale(factor);
        }
        for c in &mut input.connectors {
            c.bounds.scale(factor);
        }
        let e = &mut input.enclosure;
        e.cavity.scale(factor);
        e.wall *= factor;
        e.clearance *= factor;
        e.post_wall *= factor;
        input.units = Unit::Mm;
        if !input.outline.iter().flatten().copied().all(coordinate)
            || !positive(input.thickness)
            || !e.cavity.valid()
            || !e.cavity.expanded(e.wall).valid()
            || !positive(e.wall)
            || !positive(e.post_wall)
            || !positive(e.clearance)
            || e.cavity.min[2] >= -EPS
        {
            return Err("PCB または筐体の寸法が対応範囲外です。".into());
        }
        let ring = outline_curve(&input.outline);
        crate::polygon_triangulation::triangulate(&ring.points, stop)?;
        let mut ids = BTreeSet::new();
        for id in input
            .holes
            .iter()
            .map(|h| &h.id)
            .chain(input.components.iter().map(|c| &c.id))
            .chain(input.connectors.iter().map(|c| &c.id))
            .chain(input.keepouts.iter().map(|c| &c.id))
        {
            if id.trim().is_empty() || id.len() > 128 || !ids.insert(id) {
                return Err(format!("PCB ID が空・長すぎる・重複しています: {id}"));
            }
        }
        for (i, h) in input.holes.iter().enumerate() {
            checkpoint(stop)?;
            if !h.center.into_iter().all(coordinate)
                || !positive(h.diameter)
                || edge_distance(&input.outline, h.center) <= h.diameter / 2. + EPS
            {
                return Err(format!(
                    "取付穴が基板輪郭の外または境界にあります: {}",
                    h.id
                ));
            }
            for other in &input.holes[..i] {
                if distance2(h.center, other.center) <= (h.diameter + other.diameter) / 2. + EPS {
                    return Err(format!("取付穴が重なっています: {} / {}", h.id, other.id));
                }
            }
        }
        if input
            .components
            .iter()
            .chain(&input.keepouts)
            .any(|c| !c.bounds.valid())
            || input.connectors.iter().any(|c| !c.bounds.valid())
        {
            return Err("部品・コネクタ・keepout の外接箱が不正です。".into());
        }
        Ok(Self(input))
    }

    /// Readable lossless normalized interchange, not a .morph codec change.
    pub fn normalized_json(&self) -> R<String> {
        serde_json::to_string_pretty(&self.0).map_err(|e| e.to_string())
    }

    pub fn report(&self, stop: Stop<'_>) -> R<Report> {
        checkpoint(stop)?;
        let b = &self.0;
        let e = &b.enclosure;
        let c = e.cavity;
        let gap = e.clearance + EPS;
        let mut issues = Vec::new();
        let mut openings: Vec<Opening> = Vec::new();
        if b.outline
            .iter()
            .any(|p| (0..2).any(|i| p[i] - c.min[i] < gap || c.max[i] - p[i] < gap))
            || c.max[2] - b.thickness < gap
            || -c.min[2] < gap
        {
            issues.push("基板と筐体のクリアランス不足".into());
        }
        for component in b.components.iter().chain(&b.keepouts) {
            checkpoint(stop)?;
            if !component.bounds.inside(c, gap) {
                issues.push(format!("筐体とのクリアランス不足: {}", component.id));
            }
        }
        // Bounding envelopes are intentionally conservative. Keepouts are
        // reserved free volumes, so overlaps with occupied envelopes are not
        // silently ignored (keepout/keepout overlap is harmless).
        let occupied: Vec<_> = b
            .components
            .iter()
            .map(|v| (&v.id, v.bounds))
            .chain(b.connectors.iter().map(|v| (&v.id, v.bounds)))
            .collect();
        for (i, &(id, bounds)) in occupied.iter().enumerate() {
            checkpoint(stop)?;
            for &(other_id, other) in &occupied[..i] {
                if bounds.overlaps(other, gap) {
                    issues.push(format!("部品外接箱の干渉候補: {id} / {other_id}"));
                }
            }
            for keepout in &b.keepouts {
                if bounds.overlaps(keepout.bounds, gap) {
                    issues.push(format!("keepout への侵入候補: {id} / {}", keepout.id));
                }
            }
        }
        for (i, h) in b.holes.iter().enumerate() {
            checkpoint(stop)?;
            let radius = h.diameter / 2. + e.post_wall;
            let post = Bounds {
                min: [h.center[0] - radius, h.center[1] - radius, c.min[2]],
                max: [h.center[0] + radius, h.center[1] + radius, 0.],
            };
            if edge_distance(&b.outline, h.center) < radius + gap
                || (0..2).any(|j| post.min[j] - c.min[j] < gap || c.max[j] - post.max[j] < gap)
            {
                issues.push(format!("取付柱の周囲余裕不足: {}", h.id));
            }
            for other in &b.holes[..i] {
                if distance2(h.center, other.center)
                    <= radius + other.diameter / 2. + e.post_wall + gap
                {
                    issues.push(format!("取付柱同士の干渉: {} / {}", h.id, other.id));
                }
            }
            // Conservative box overlap: an unresolved corner overlap is reported.
            for comp in b.components.iter().chain(&b.keepouts) {
                if post.overlaps(comp.bounds, gap) {
                    issues.push(format!("取付柱との干渉候補: {} / {}", h.id, comp.id));
                }
            }
        }
        for connector in &b.connectors {
            checkpoint(stop)?;
            let axis = connector.side.axis();
            let other = 1 - axis;
            let mut cutter = connector.bounds.expanded(gap);
            let crosses = if connector.side.low() {
                connector.bounds.min[axis] <= c.min[axis] - e.wall
                    && connector.bounds.max[axis] >= c.min[axis]
                    && cutter.max[axis] <= c.max[axis] - gap
            } else {
                connector.bounds.max[axis] >= c.max[axis] + e.wall
                    && connector.bounds.min[axis] <= c.max[axis]
                    && cutter.min[axis] >= c.min[axis] + gap
            };
            // Keep a positive web at both ends and above/below the opening.
            if !crosses
                || [other, 2]
                    .into_iter()
                    .any(|i| cutter.min[i] - c.min[i] <= EPS || c.max[i] - cutter.max[i] <= EPS)
            {
                issues.push(format!(
                    "コネクタ開口が壁を横断しないか端部に接触: {}",
                    connector.id
                ));
                continue;
            }
            let wall_face = if connector.side.low() {
                c.min[axis]
            } else {
                c.max[axis]
            };
            cutter.min[axis] = wall_face - e.wall - gap;
            cutter.max[axis] = wall_face + e.wall + gap;
            if !cutter.valid() {
                issues.push(format!("コネクタ開口の座標が上限外: {}", connector.id));
                continue;
            }
            if openings
                .iter()
                .any(|o| o.side == connector.side && o.cutter.overlaps(cutter, EPS))
            {
                issues.push(format!("コネクタ開口が重複: {}", connector.id));
                continue;
            }
            for h in &b.holes {
                let r = h.diameter / 2. + e.post_wall;
                let post = Bounds {
                    min: [h.center[0] - r, h.center[1] - r, c.min[2]],
                    max: [h.center[0] + r, h.center[1] + r, 0.],
                };
                if post.overlaps(connector.bounds, gap) {
                    issues.push(format!(
                        "コネクタと取付柱の干渉候補: {} / {}",
                        connector.id, h.id
                    ));
                }
            }
            openings.push(Opening {
                id: connector.id.clone(),
                side: connector.side,
                cutter,
            });
        }
        Ok(Report { issues, openings })
    }

    /// Build the board and separate enclosure parts only if supported checks pass.
    /// A kernel refusal/cancellation propagates; no partial assembly is returned.
    pub fn build(&self, stop: Stop<'_>) -> R<Parts> {
        let report = self.report(stop)?;
        if !report.issues.is_empty() {
            return Err(report.issues.join("\n"));
        }
        let b = &self.0;
        let e = &b.enclosure;
        let c = e.cavity;
        let w = e.wall;
        let hole_curves = b
            .holes
            .iter()
            .map(|h| round_curve(h.center, h.diameter / 2., 0., stop))
            .collect::<R<Vec<_>>>()?;
        let hole_refs = hole_curves.iter().collect::<Vec<_>>();
        let board = cad::extrude(&outline_curve(&b.outline), &hole_refs, b.thickness, stop)?;
        let floor = solid(
            Bounds {
                min: [c.min[0] - w, c.min[1] - w, c.min[2] - w],
                max: [c.max[0] + w, c.max[1] + w, c.min[2]],
            },
            stop,
        )?;
        let mut walls = Vec::with_capacity(4);
        for side in [Side::MinX, Side::MaxX, Side::MinY, Side::MaxY] {
            checkpoint(stop)?;
            let axis = side.axis();
            let mut bounds = c;
            if axis == 0 {
                bounds.min[1] -= w;
                bounds.max[1] += w;
            }
            if side.low() {
                bounds.max[axis] = c.min[axis];
                bounds.min[axis] = c.min[axis] - w;
            } else {
                bounds.min[axis] = c.max[axis];
                bounds.max[axis] = c.max[axis] + w;
            }
            let mut wall = solid(bounds, stop)?;
            for opening in report.openings.iter().filter(|o| o.side == side) {
                let cutter = solid(opening.cutter, stop)?;
                wall = cad::boolean(&wall, &cutter, Bool::Difference, stop)?;
            }
            walls.push(wall);
        }
        let mut posts = Vec::with_capacity(b.holes.len());
        for h in &b.holes {
            checkpoint(stop)?;
            let radius = h.diameter / 2.;
            let outer = round_curve(h.center, radius + e.post_wall, c.min[2], stop)?;
            let inner = round_curve(h.center, radius, c.min[2], stop)?;
            posts.push(cad::extrude(&outer, &[&inner], -c.min[2], stop)?);
        }
        Ok(Parts {
            board,
            floor,
            walls,
            posts,
        })
    }
}
