//! Read-only diagnostics of portable B-rep solids, in millimetres.
//!
//! This is a rejection/audit API, not a manufacturing certificate. In particular,
//! finding no defects in the supported checks never certifies arbitrary NURBS
//! intersections or nested shells. It never welds, repairs or tessellates geometry.
use serde::{Deserialize, Serialize};

use super::{Brep, Curve, EdgeUse, MAX_ITEMS, Shell, Surface};
use crate::{Vec2, Vec3};

const MAX_FINDINGS: usize = 1024;
const MAX_PAIR_CHECKS: usize = 5_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ValidationOptions {
    pub linear_tolerance_mm: f64,
    /// Shared budget for segment pairs, face pairs and point-in-loop tests.
    pub max_pair_checks: usize,
}

impl Default for ValidationOptions {
    fn default() -> Self {
        Self { linear_tolerance_mm: crate::LINEAR_TOL, max_pair_checks: 1_000_000 }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationStatus {
    Invalid,
    Incomplete,
    /// No defects in the performed checks. Not a general solid certificate.
    NoDefectsDetected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Defect,
    Unchecked,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    InvalidOptions,
    InvalidStructure,
    UnusedEdge,
    BoundaryEdge,
    NonManifoldEdge,
    EdgeOrientation,
    UnusedVertex,
    NonManifoldVertex,
    DisconnectedShell,
    EdgeEndpointMismatch,
    UnsupportedEdgeCarrier,
    UnsupportedFaceCarrier,
    PrecisionLimit,
    TrimOffSurface,
    TrimIntersection,
    TrimNearContact,
    TrimOrientation,
    TrimContainment,
    ZeroAreaFace,
    AreaUnresolved,
    FaceIntersection,
    CoplanarOverlap,
    InwardShell,
    VolumeUnresolved,
    ShellNestingUnchecked,
    GlobalIntersectionUnchecked,
    WorkLimit,
    Cancelled,
}

/// All indices are zero-based and local to the supplied portable body. No
/// persistent CAD naming is implied. Trim segment indices are edge-use indices.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Location {
    Body,
    Shell { shell: usize },
    Vertex { shell: usize, vertex: usize },
    Edge { shell: usize, edge: usize },
    Face { shell: usize, face: usize },
    Trim { shell: usize, face: usize, loop_index: usize, edge_use: Option<usize> },
    TrimPair { shell: usize, face: usize, first_loop: usize, first_segment: usize, second_loop: usize, second_segment: usize },
    FacePair { shell: usize, face: usize, other_shell: usize, other_face: usize },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub code: Code,
    pub severity: Severity,
    pub location: Location,
    pub detail: String,
    /// Witness point, when available; always in mm in the original coordinates.
    pub point_mm: Option<[f64; 3]>,
    /// Distance in mm, area in mm² or volume in mm³, as described by detail.
    pub measured: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ValidationReport {
    pub status: ValidationStatus,
    pub findings: Vec<Finding>,
    pub defect_count: usize,
    pub unchecked_count: usize,
    pub findings_truncated: bool,
    pub pair_checks: usize,
}

impl ValidationReport {
    fn new() -> Self {
        Self {
            status: ValidationStatus::NoDefectsDetected,
            findings: Vec::new(),
            defect_count: 0,
            unchecked_count: 0,
            findings_truncated: false,
            pair_checks: 0,
        }
    }

    fn add(&mut self, severity: Severity, code: Code, location: Location, detail: impl Into<String>, point: Option<Vec3>, measured: Option<f64>) {
        match severity {
            Severity::Defect => {
                self.defect_count += 1;
                self.status = ValidationStatus::Invalid;
            }
            Severity::Unchecked => {
                self.unchecked_count += 1;
                if self.status != ValidationStatus::Invalid {
                    self.status = ValidationStatus::Incomplete;
                }
            }
        }
        if self.findings.len() < MAX_FINDINGS {
            self.findings.push(Finding {
                code,
                severity,
                location,
                detail: detail.into(),
                point_mm: point.filter(|p| p.is_finite()).map(Into::into),
                measured: measured.filter(|m| m.is_finite()),
            });
        } else {
            self.findings_truncated = true;
        }
    }

    fn defect(&mut self, code: Code, location: Location, detail: &'static str) {
        self.add(Severity::Defect, code, location, detail, None, None);
    }

    fn unchecked(&mut self, code: Code, location: Location, detail: &'static str) {
        self.add(Severity::Unchecked, code, location, detail, None, None);
    }
}

struct Work<'a> {
    remaining: usize,
    stop: &'a dyn Fn() -> bool,
    cancelled: bool,
    exhausted: bool,
}

impl Work<'_> {
    fn active(&mut self) -> bool {
        self.cancelled |= (self.stop)();
        !self.cancelled && !self.exhausted
    }

    fn spend(&mut self) -> bool {
        if !self.active() {
            return false;
        }
        if self.remaining == 0 {
            self.exhausted = true;
            return false;
        }
        self.remaining -= 1;
        true
    }
}

/// Audit without modifying the input. Structural validation is delegated to
/// Brep::validate before indexing any topology. Non-planar carriers and the
/// unproved global intersection/nesting conditions are explicitly incomplete.
pub fn validate_solid(brep: &Brep, options: ValidationOptions) -> ValidationReport {
    validate_solid_with_cancel(brep, options, &|| false)
}

/// Cancellation is polled between audit operations; portable structural
/// validation is bounded by its own item budget and is not interruptible.
pub fn validate_solid_with_cancel(brep: &Brep, options: ValidationOptions, stop: &dyn Fn() -> bool) -> ValidationReport {
    let mut report = ValidationReport::new();
    let tol = options.linear_tolerance_mm;
    if !tol.is_finite() || !(1e-12..=1e3).contains(&tol) || options.max_pair_checks > MAX_PAIR_CHECKS {
        report.defect(Code::InvalidOptions, Location::Body, "invalid tolerance or pair-work budget");
        return report;
    }
    if stop() {
        report.unchecked(Code::Cancelled, Location::Body, "cancelled before structural validation");
        return report;
    }
    if let Err(err) = brep.validate() {
        let location = structural_location(brep, err.0);
        report.add(Severity::Defect, Code::InvalidStructure, location, err.to_string(), None, None);
        return report;
    }

    let mut work = Work { remaining: options.max_pair_checks, stop, cancelled: false, exhausted: false };
    let mut planar = Vec::new();
    for (shell_index, shell) in brep.shells.iter().enumerate() {
        if !work.active() {
            break;
        }
        let defects_before = report.defect_count;
        topology(shell, shell_index, &mut report, &mut work);
        for (edge_index, edge) in shell.edges.iter().enumerate() {
            if !work.active() {
                break;
            }
            let location = Location::Edge { shell: shell_index, edge: edge_index };
            let endpoints = match &edge.curve {
                Curve::Line { start, end } => Some((*start, *end)),
                Curve::Polyline { points } => points.first().zip(points.last()).map(|(a, b)| (*a, *b)),
                _ => None,
            };
            if let Some((a, b)) = endpoints {
                for (vertex, carrier) in edge.vertices.into_iter().zip([a, b]) {
                    let p = Vec3::from(shell.vertices[vertex as usize]);
                    let q = Vec3::from(carrier);
                    let residual = p.dist(q);
                    let floor = roundoff(p).max(roundoff(q));
                    if residual > tol + floor {
                        report.add(Severity::Defect, Code::EdgeEndpointMismatch, location, "edge endpoint residual (mm)", Some(p), Some(residual));
                    } else if residual + floor > tol || floor > tol * 0.25 {
                        report.unchecked(Code::PrecisionLimit, location, "edge endpoint comparison is too close to numerical resolution");
                    }
                }
            } else {
                report.unchecked(Code::UnsupportedEdgeCarrier, location, "curved/procedural edge endpoints are not certified");
            }
        }
        let first = planar.len();
        for (face_index, _) in shell.faces.iter().enumerate() {
            if !work.active() {
                break;
            }
            if let Some(face) = planar_face(shell, shell_index, face_index, tol, &mut report, &mut work) {
                planar.push(face);
            }
        }
        if brep.shells.len() == 1
            && planar.len() - first == shell.faces.len()
            && report.defect_count == defects_before
            && work.active()
        {
            signed_volume(&planar[first..], tol, &mut report, &mut work);
        }
    }
    if work.active() {
        face_pairs(&planar, tol, &mut report, &mut work);
    }
    report.pair_checks = options.max_pair_checks - work.remaining;
    if work.cancelled {
        report.unchecked(Code::Cancelled, Location::Body, "audit cancelled; later checks were not performed");
    }
    if work.exhausted {
        report.unchecked(Code::WorkLimit, Location::Body, "pair-work budget exhausted; later checks were not performed");
    }
    if brep.shells.len() > 1 {
        report.unchecked(Code::ShellNestingUnchecked, Location::Body, "shell containment, cavity orientation and material nesting are not certified");
    }
    // Proper planar boundary/face crossings are tested below, but near contact,
    // coincident regions and arbitrary trimmed curved surfaces are not certified.
    // Never let a clean partial audit become a manufacturing-valid verdict.
    report.unchecked(Code::GlobalIntersectionUnchecked, Location::Body, "global self-intersection absence has not been certified");
    report
}

// Localize the common topology errors rejected by the existing structural gate.
// Geometry payload and resource-budget errors retain a body-level diagnostic.
// Limit even the secondary diagnostic walk on malformed, caller-owned vectors.
fn structural_location(brep: &Brep, reason: &str) -> Location {
    if !matches!(reason, "empty shell" | "edge vertices" | "edge reference" | "face loops" | "empty wire" | "disconnected wire" | "open wire") {
        return Location::Body;
    }
    let mut remaining = MAX_ITEMS;
    for (s, shell) in brep.shells.iter().take(1024).enumerate() {
        if reason == "empty shell" && shell.faces.is_empty() {
            return Location::Shell { shell: s };
        }
        for (e, edge) in shell.edges.iter().enumerate() {
            if remaining == 0 {
                return Location::Body;
            }
            remaining -= 1;
            if reason == "edge vertices" && edge.vertices.iter().any(|&v| v as usize >= shell.vertices.len()) {
                return Location::Edge { shell: s, edge: e };
            }
        }
        for (f, face) in shell.faces.iter().enumerate() {
            if remaining == 0 {
                return Location::Body;
            }
            remaining -= 1;
            if reason == "face loops" && face.loops.is_empty() {
                return Location::Face { shell: s, face: f };
            }
            for (l, wire) in face.loops.iter().enumerate() {
                if remaining == 0 {
                    return Location::Body;
                }
                remaining -= 1;
                let at = |edge_use| Location::Trim { shell: s, face: f, loop_index: l, edge_use };
                if reason == "empty wire" && wire.is_empty() {
                    return at(None);
                }
                let mut first = None;
                let mut last = None;
                for (i, use_) in wire.iter().enumerate() {
                    if remaining == 0 {
                        return Location::Body;
                    }
                    remaining -= 1;
                    let Some(edge) = shell.edges.get(use_.edge as usize) else {
                        if reason == "edge reference" {
                            return at(Some(i));
                        }
                        break;
                    };
                    let [a, b] = oriented_vertices(edge.vertices, use_.forward);
                    if reason == "disconnected wire" && last.is_some_and(|v| v != a) {
                        return at(Some(i));
                    }
                    first.get_or_insert(a);
                    last = Some(b);
                }
                if reason == "open wire" && first != last {
                    return at(None);
                }
            }
        }
    }
    Location::Body
}

fn oriented_vertices([a, b]: [u32; 2], forward: bool) -> [u32; 2] {
    if forward { [a, b] } else { [b, a] }
}

// A validation-local disjoint set; never alters the portable or snapshot
// topology. Use distinct endpoint incidences for closed/seam edges.
struct Components {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl Components {
    fn new(n: usize) -> Self {
        Self { parent: (0..n).collect(), rank: vec![0; n] }
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (mut a, mut b) = (self.root(a), self.root(b));
        if a == b {
            return;
        }
        if self.rank[a] < self.rank[b] {
            std::mem::swap(&mut a, &mut b);
        }
        self.parent[b] = a;
        if self.rank[a] == self.rank[b] {
            self.rank[a] += 1;
        }
    }
}

fn start_incidence(use_: EdgeUse) -> usize {
    2 * use_.edge as usize + (!use_.forward) as usize
}

fn end_incidence(use_: EdgeUse) -> usize {
    2 * use_.edge as usize + use_.forward as usize
}

fn topology(shell: &Shell, s: usize, report: &mut ValidationReport, work: &mut Work<'_>) {
    let mut uses = vec![(0usize, 0usize, None); shell.edges.len()];
    let mut faces = Components::new(shell.faces.len());
    let mut links = Components::new(2 * shell.edges.len());
    let mut degree = vec![0usize; 2 * shell.edges.len()];
    for (f, face) in shell.faces.iter().enumerate() {
        for wire in &face.loops {
            for (i, &use_) in wire.iter().enumerate() {
                if !work.active() {
                    return;
                }
                let (count, forward, first) = &mut uses[use_.edge as usize];
                *count += 1;
                *forward += use_.forward as usize;
                if let Some(previous_face) = *first {
                    faces.join(previous_face, f);
                } else {
                    *first = Some(f);
                }
                let previous = wire[if i == 0 { wire.len() - 1 } else { i - 1 }];
                let incoming = end_incidence(previous);
                let outgoing = start_incidence(use_);
                degree[incoming] += 1;
                degree[outgoing] += 1;
                links.join(incoming, outgoing);
            }
        }
    }
    for (e, &(count, forward, _)) in uses.iter().enumerate() {
        if !work.active() {
            return;
        }
        let location = Location::Edge { shell: s, edge: e };
        match count {
            0 => report.defect(Code::UnusedEdge, location, "edge has no face use"),
            1 => report.defect(Code::BoundaryEdge, location, "closed shell requires two oriented edge uses; found one"),
            2 if forward != 1 => report.defect(Code::EdgeOrientation, location, "two edge uses have the same traversal direction"),
            2 => {}
            _ => report.add(Severity::Defect, Code::NonManifoldEdge, location, format!("edge has {count} face uses"), None, None),
        }
    }
    let first = faces.root(0);
    for f in 1..shell.faces.len() {
        if !work.active() {
            return;
        }
        if faces.root(f) != first {
            report.defect(Code::DisconnectedShell, Location::Face { shell: s, face: f }, "face is not edge-connected to the first face of its shell");
        }
    }

    // The link of a closed manifold vertex is a single cycle. Each endpoint
    // incidence has degree two and belongs to one common component at its vertex.
    let mut roots = vec![None; shell.vertices.len()];
    let mut bad = vec![false; shell.vertices.len()];
    for (e, edge) in shell.edges.iter().enumerate() {
        if !work.active() {
            return;
        }
        for (end, &v) in edge.vertices.iter().enumerate() {
            let v = v as usize;
            let incidence = 2 * e + end;
            let root = links.root(incidence);
            bad[v] |= degree[incidence] != 2 || roots[v].is_some_and(|old| old != root);
            roots[v].get_or_insert(root);
        }
    }
    for (v, root) in roots.into_iter().enumerate() {
        if !work.active() {
            return;
        }
        let location = Location::Vertex { shell: s, vertex: v };
        if root.is_none() {
            report.defect(Code::UnusedVertex, location, "vertex has no incident edge");
        } else if bad[v] {
            report.defect(Code::NonManifoldVertex, location, "vertex link is not one closed cycle");
        }
    }
}

fn roundoff(p: Vec3) -> f64 {
    64.0 * f64::EPSILON * p.x.abs().max(p.y.abs()).max(p.z.abs())
}

struct PlanarFace {
    shell: usize,
    face: usize,
    origin: Vec3,
    normal: Vec3,
    x: Vec3,
    y: Vec3,
    loops: Vec<Vec<Vec2>>,
    points: Vec<Vec<Vec3>>,
    outer: usize,
    min: Vec3,
    max: Vec3,
    area: f64,
    margin: f64,
}

impl PlanarFace {
    fn project(&self, p: Vec3) -> Vec2 {
        let d = p - self.origin;
        Vec2::new(d.dot(self.x), d.dot(self.y))
    }

    fn signed_distance(&self, p: Vec3) -> f64 {
        (p - self.origin).dot(self.normal)
    }
}

fn plane(surface: &Surface) -> Option<(Vec3, Vec3, Vec3, Vec3)> {
    let (origin, u, v) = match surface {
        Surface::Plane { origin, u_axis, v_axis } => (Vec3::from(*origin), Vec3::from(*u_axis), Vec3::from(*v_axis)),
        Surface::PlaneThrough { origin, u_point, v_point } => {
            let o = Vec3::from(*origin);
            (o, Vec3::from(*u_point) - o, Vec3::from(*v_point) - o)
        }
        _ => return None,
    };
    let cross = u.cross(v);
    let length = cross.len();
    if length <= 1e-12 * u.len() * v.len() || !length.is_finite() {
        return None;
    }
    let normal = cross / length;
    let x = u / u.len();
    Some((origin, normal, x, normal.cross(x)))
}

fn planar_face(shell: &Shell, s: usize, f: usize, tol: f64, report: &mut ValidationReport, work: &mut Work<'_>) -> Option<PlanarFace> {
    let face = &shell.faces[f];
    let at = Location::Face { shell: s, face: f };
    let Some((carrier_origin, normal, x, y)) = plane(&face.surface) else {
        report.unchecked(Code::UnsupportedFaceCarrier, at, "non-planar or numerically ill-conditioned surface");
        return None;
    };
    let mut points = Vec::with_capacity(face.loops.len());
    let mut origin = None;
    let mut margin = roundoff(carrier_origin);
    let mut bad = false;
    for (l, wire) in face.loops.iter().enumerate() {
        let mut ring = Vec::with_capacity(wire.len());
        for (i, use_) in wire.iter().enumerate() {
            if !work.active() {
                return None;
            }
            let edge = &shell.edges[use_.edge as usize];
            let loc = Location::Trim { shell: s, face: f, loop_index: l, edge_use: Some(i) };
            let Curve::Line { start, end } = &edge.curve else {
                report.unchecked(Code::UnsupportedFaceCarrier, loc, "planar trim audit requires straight carriers; curved trim is unchecked");
                return None;
            };
            let [a, b] = edge.vertices.map(|v| Vec3::from(shell.vertices[v as usize]));
            // Check the actual carrier AND topological endpoints, not a sample
            // on a tessellation. A straight carrier lies in a plane iff both
            // endpoints do (up to the stated tolerance).
            let endpoints = [a, b, Vec3::from(*start), Vec3::from(*end)];
            for p in endpoints {
                margin = margin.max(roundoff(p));
                let distance = (p - carrier_origin).dot(normal).abs();
                let floor = roundoff(p).max(roundoff(carrier_origin));
                if distance > tol + floor {
                    report.add(Severity::Defect, Code::TrimOffSurface, loc, "trim endpoint distance from plane (mm)", Some(p), Some(distance));
                    bad = true;
                } else if distance + floor > tol {
                    report.unchecked(Code::PrecisionLimit, loc, "trim/plane distance is too close to the tolerance");
                    bad = true;
                }
            }
            // Do not analyze a polygon made from unrelated vertices when the
            // edge itself has an inconsistent carrier.
            if a.dist(Vec3::from(*start)) > tol + margin || b.dist(Vec3::from(*end)) > tol + margin {
                bad = true;
            }
            let p = if use_.forward { a } else { b };
            origin.get_or_insert(p);
            ring.push(p);
        }
        if ring.len() < 3 {
            report.defect(Code::ZeroAreaFace, Location::Trim { shell: s, face: f, loop_index: l, edge_use: None }, "straight trim has fewer than three edges");
            bad = true;
        }
        points.push(ring);
    }
    if bad {
        return None;
    }
    if margin > tol * 0.25 {
        report.unchecked(Code::PrecisionLimit, at, "coordinates do not leave sufficient numerical headroom for trim predicates");
        return None;
    }
    let origin = origin?;
    let mut min = origin;
    let mut max = origin;
    let mut loops = Vec::with_capacity(points.len());
    for ring in &points {
        let mut projected = Vec::with_capacity(ring.len());
        for &p in ring {
            min = min.min(p);
            max = max.max(p);
            let d = p - origin;
            projected.push(Vec2::new(d.dot(x), d.dot(y)));
        }
        loops.push(projected);
    }
    let guard = tol + margin;
    let mut areas = Vec::with_capacity(loops.len());
    let mut valid = true;
    for (l, ring) in loops.iter().enumerate() {
        let mut twice_area = 0.0;
        let mut perimeter = 0.0;
        for (a, b) in segments(ring) {
            twice_area += a.cross(b);
            perimeter += a.dist(b);
        }
        let area = twice_area * 0.5;
        areas.push(area);
        let loc = Location::Trim { shell: s, face: f, loop_index: l, edge_use: None };
        if area == 0.0 {
            report.add(Severity::Defect, Code::ZeroAreaFace, loc, "zero signed trim area (mm²)", None, Some(area));
            valid = false;
        } else if area.abs() <= guard * perimeter {
            report.add(Severity::Unchecked, Code::AreaUnresolved, loc, "trim area too small relative to tolerance (mm²)", None, Some(area.abs()));
            valid = false;
        }
    }
    // Test every pair of non-neighboring segments, including between holes.
    // A shared endpoint of successive segments is allowed, backtracking is not.
    for (l, a) in loops.iter().enumerate() {
        for (k, b) in loops.iter().enumerate().skip(l) {
            for (i, (p, q)) in segments(a).enumerate() {
                for (j, (r, t)) in segments(b).enumerate().skip(if l == k { i + 1 } else { 0 }) {
                    if !work.spend() {
                        return None;
                    }
                    let loc = Location::TrimPair { shell: s, face: f, first_loop: l, first_segment: i, second_loop: k, second_segment: j };
                    let adjacent = l == k && (j == i + 1 || (i == 0 && j + 1 == a.len()));
                    let contact = if adjacent {
                        let (u, v) = if j == i + 1 { (p - q, t - q) } else { (q - p, r - p) };
                        if u.cross(v) == 0.0 && u.dot(v) > 0.0 {
                            Contact::Proper
                        } else {
                            Contact::None
                        }
                    } else {
                        segment_contact(p, q, r, t, guard)
                    };
                    match contact {
                        Contact::Proper | Contact::ExactTouch => {
                            report.defect(Code::TrimIntersection, loc, "trim segments cross, overlap or touch outside their allowed consecutive endpoint");
                            valid = false;
                        }
                        Contact::Near => {
                            report.unchecked(Code::TrimNearContact, loc, "non-adjacent trim segments are within tolerance");
                            valid = false;
                        }
                        Contact::None => {}
                    }
                }
            }
        }
    }
    if !valid {
        return None;
    }

    // Do not depend on loop ordering. The largest absolute-area loop must
    // contain every other loop, holes must be disjoint and oppositely wound.
    let outer = areas.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))?.0;
    let mut net = areas[outer].abs();
    for (l, ring) in loops.iter().enumerate() {
        let loc = Location::Trim { shell: s, face: f, loop_index: l, edge_use: None };
        let expected_positive = if l == outer { face.forward } else { !face.forward };
        if (areas[l] > 0.0) != expected_positive {
            report.defect(Code::TrimOrientation, loc, "trim traversal disagrees with oriented carrier/outer-hole winding");
            valid = false;
        }
        if l == outer {
            continue;
        }
        net -= areas[l].abs();
        if point_in_loop(ring[0], &loops[outer], guard, work)? != PointSide::Inside {
            report.defect(Code::TrimContainment, loc, "inner loop is not strictly inside the outer loop");
            valid = false;
        }
        for (k, other) in loops.iter().enumerate() {
            if k != outer && k != l && point_in_loop(ring[0], other, guard, work)? != PointSide::Outside {
                report.defect(Code::TrimContainment, loc, "inner loops are nested or overlapping");
                valid = false;
            }
        }
    }
    if net <= 0.0 {
        report.add(Severity::Defect, Code::ZeroAreaFace, at, "non-positive net trim area (mm²)", None, Some(net));
        valid = false;
    } else if net <= guard * guard {
        report.add(Severity::Unchecked, Code::AreaUnresolved, at, "net trim area is below tolerance resolution (mm²)", None, Some(net));
        valid = false;
    }
    valid.then_some(PlanarFace { shell: s, face: f, origin, normal, x, y, loops, points, outer, min, max, area: net, margin })
}

fn segments(ring: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    ring.iter().copied().zip(ring.iter().copied().cycle().skip(1))
}

fn distance_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let len2 = ab.len2();
    if len2 == 0.0 {
        p.dist(a)
    } else {
        p.dist(a + ab * ((p - a).dot(ab) / len2).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Contact {
    None,
    Near,
    ExactTouch,
    Proper,
}

fn opposite(a: f64, b: f64, tol: f64) -> bool {
    (a > tol && b < -tol) || (a < -tol && b > tol)
}

fn segment_contact(a: Vec2, b: Vec2, c: Vec2, d: Vec2, tol: f64) -> Contact {
    let (ab, cd) = (b - a, d - c);
    let (l1, l2) = (ab.len(), cd.len());
    if l1 > 0.0 && l2 > 0.0 {
        let ac = ab.cross(c - a) / l1;
        let ad = ab.cross(d - a) / l1;
        let ca = cd.cross(a - c) / l2;
        let cb = cd.cross(b - c) / l2;
        if opposite(ac, ad, tol) && opposite(ca, cb, tol) {
            return Contact::Proper;
        }
        if opposite(ac, ad, 0.0) && opposite(ca, cb, 0.0) {
            return Contact::Near;
        }
    }
    let distance = distance_to_segment(a, c, d)
        .min(distance_to_segment(b, c, d))
        .min(distance_to_segment(c, a, b))
        .min(distance_to_segment(d, a, b));
    if distance == 0.0 {
        Contact::ExactTouch
    } else if distance <= tol {
        Contact::Near
    } else {
        Contact::None
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum PointSide {
    Outside,
    Boundary,
    Inside,
}

fn point_in_loop(p: Vec2, ring: &[Vec2], tol: f64, work: &mut Work<'_>) -> Option<PointSide> {
    let mut inside = false;
    for (a, b) in segments(ring) {
        if !work.spend() {
            return None;
        }
        if distance_to_segment(p, a, b) <= tol {
            return Some(PointSide::Boundary);
        }
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y) {
            inside = !inside;
        }
    }
    Some(if inside { PointSide::Inside } else { PointSide::Outside })
}

fn point_in_face(p: Vec3, face: &PlanarFace, tol: f64, work: &mut Work<'_>) -> Option<PointSide> {
    let p = face.project(p);
    let side = point_in_loop(p, &face.loops[face.outer], tol, work)?;
    if side != PointSide::Inside {
        return Some(side);
    }
    for (i, ring) in face.loops.iter().enumerate() {
        if i != face.outer {
            match point_in_loop(p, ring, tol, work)? {
                PointSide::Outside => {}
                PointSide::Inside => return Some(PointSide::Outside),
                PointSide::Boundary => return Some(PointSide::Boundary),
            }
        }
    }
    Some(PointSide::Inside)
}

fn signed_volume(faces: &[PlanarFace], tol: f64, report: &mut ValidationReport, work: &mut Work<'_>) {
    let Some(first) = faces.first() else { return };
    let origin = first.origin;
    let mut sum = 0.0;
    let mut correction = 0.0;
    let mut absolute = 0.0;
    let mut area = 0.0;
    for face in faces {
        area += face.area;
        for ring in &face.points {
            for w in ring[1..].windows(2) {
                if !work.active() {
                    return;
                }
                let value = (ring[0] - origin).dot((w[0] - origin).cross(w[1] - origin)) / 6.0;
                absolute += value.abs();
                let adjusted = value - correction;
                let next = sum + adjusted;
                correction = (next - sum) - adjusted;
                sum = next;
            }
        }
    }
    let guard = area * tol + 64.0 * f64::EPSILON * absolute;
    let loc = Location::Shell { shell: first.shell };
    if sum < -guard {
        report.add(Severity::Defect, Code::InwardShell, loc, "single planar shell has negative signed volume (mm³)", None, Some(sum));
    } else if sum <= guard {
        report.add(Severity::Unchecked, Code::VolumeUnresolved, loc, "signed volume is not resolvably positive (mm³)", None, Some(sum));
    }
}

fn disjoint(a: &PlanarFace, b: &PlanarFace, tol: f64) -> bool {
    a.max.x + tol < b.min.x
        || b.max.x + tol < a.min.x
        || a.max.y + tol < b.min.y
        || b.max.y + tol < a.min.y
        || a.max.z + tol < b.min.z
        || b.max.z + tol < a.min.z
}

/// A strict transverse crossing of a straight trim through the interior of a
/// second planar face is an intersection witness. Endpoint contact and an
/// ordinary shared edge do not satisfy the strict-side test.
fn crossing(a: &PlanarFace, b: &PlanarFace, tol: f64, work: &mut Work<'_>) -> Option<Vec3> {
    for ring in &a.points {
        for (p, q) in ring.iter().copied().zip(ring.iter().copied().cycle().skip(1)) {
            if !work.spend() {
                return None;
            }
            let (dp, dq) = (b.signed_distance(p), b.signed_distance(q));
            if opposite(dp, dq, tol) {
                let hit = p.lerp(q, dp / (dp - dq));
                if point_in_face(hit, b, tol, work)? == PointSide::Inside {
                    return Some(hit);
                }
            }
        }
    }
    None
}

/// Conservative coplanar overlap witness: a vertex or verified interior
/// representative in the strict interior of the other face. Shared boundary
/// alone is not a defect. This does not certify absence of overlap.
fn coplanar_overlap(a: &PlanarFace, b: &PlanarFace, tol: f64, work: &mut Work<'_>) -> Option<Vec3> {
    for ring in &a.points {
        for &p in ring {
            if !work.spend() {
                return None;
            }
            if point_in_face(p, b, tol, work)? == PointSide::Inside {
                return Some(p);
            }
        }
    }
    let ring = &a.points[a.outer];
    let center = a.origin + ring.iter().fold(Vec3::ZERO, |sum, p| sum + (*p - a.origin)) / ring.len() as f64;
    if point_in_face(center, a, tol, work)? == PointSide::Inside && point_in_face(center, b, tol, work)? == PointSide::Inside {
        return Some(center);
    }
    None
}

fn face_pairs(faces: &[PlanarFace], tol: f64, report: &mut ValidationReport, work: &mut Work<'_>) {
    for (i, a) in faces.iter().enumerate() {
        for b in &faces[i + 1..] {
            if !work.spend() {
                return;
            }
            let guard = tol + a.margin.max(b.margin);
            if disjoint(a, b, guard) {
                continue;
            }
            let loc = Location::FacePair { shell: a.shell, face: a.face, other_shell: b.shell, other_face: b.face };
            if let Some(p) = crossing(a, b, guard, work).or_else(|| crossing(b, a, guard, work)) {
                report.add(Severity::Defect, Code::FaceIntersection, loc, "straight trim crosses the interior of a planar face", Some(p), None);
            } else if a.normal.cross(b.normal).len() == 0.0
                && a.signed_distance(b.origin) == 0.0
                && let Some(p) = coplanar_overlap(a, b, guard, work).or_else(|| coplanar_overlap(b, a, guard, work))
            {
                report.add(Severity::Defect, Code::CoplanarOverlap, loc, "coplanar faces overlap at a strict interior witness", Some(p), None);
            }
        }
    }
}
