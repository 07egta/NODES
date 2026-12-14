//! Exact right-cylinder B-rep export for Rhino `.3dm`.
//!
//! This path accepts only the two structurally proven right-cylinder shells:
//!
//! - NODES' native cylinder: two rational half-cylinder side faces, two planar caps,
//!   four half-circle rim edges and two seam lines (4 faces / 6 edges / 4 vertices).
//! - A Rhino-imported cylinder: one rational full-cylinder side face, two planar caps,
//!   two closed rim edges and one seam line (3 faces / 3 edges / 2 vertices).
//!
//! The side NURBS control nets are copied unchanged. Rim edges are the exact V-boundary
//! isocurves of those side surfaces, split at the side surface's existing U knots. No
//! fitted or sampled replacement is made. Rim loops are split so every Rhino trim loop has
//! at least three coedges, and every coedge carries an explicit pcurve in its directed
//! sense. Anything else is refused before the export document is touched.

use crate::kernel_bridge::BrepValue;
use cadmpeg_ir::document::CadIr;
use cadmpeg_ir::features::FinitePoint3;
use cadmpeg_ir::geometry::nurbs::{
    NurbsCurve, NurbsPoleGrid, NurbsPoles3, NurbsSurface, NurbsSurfaceAxis, WeightedPole3,
};
use cadmpeg_ir::geometry::pcurve::{
    LinePcurve, Pcurve, PcurveGeometry, PcurveMetadata, PcurveNurbs,
};
use cadmpeg_ir::geometry::{
    Curve, CurveGeometry, SolvedCurveGeometry, SolvedSurfaceGeometry, Surface, SurfaceGeometry,
};
use cadmpeg_ir::ids::{
    BodyId, CoedgeId, CurveId, EdgeId, FaceId, LoopId, PcurveId, PointId, RegionId, ShellId,
    SurfaceId, VertexId,
};
use cadmpeg_ir::math::{Point2, Point3};
use cadmpeg_ir::scalar::NonZeroReal;
use cadmpeg_ir::topology::{
    Body, BodyKind, Coedge, Edge, EdgeCarrier, Face, FaceLoops, Loop, LoopBoundary, LoopRing,
    PcurveUse, Point, Region, Sense, Shell, Vertex,
};
use cadmpeg_ir::units::FinitePoint2;
use solidcraft_geom::brep::{
    Curve as SourceCurve, EdgeUse as SourceEdgeUse, Surface as SourceSurface,
};
use std::collections::{BTreeMap, BTreeSet};

const ROOT: &str = "nodes:brep:cylinder";

const WEIGHT_RELATIVE_TOLERANCE: f64 = 1.0e-10;
const WEIGHT_ROUNDING_ULP_BUDGET: f64 = 32.0;
const WEIGHT_ROUNDING_FACTOR: f64 = 8.0;
const MAX_WEIGHT_ROUNDING_SLACK: f64 = 1.0e-9;
const MAX_ARC_SPATIAL_SLACK: f64 = 1.0e-6;
const MAX_TANGENT_SPATIAL_SLACK: f64 = 1.0e-4;

macro_rules! mint {
    ($ty:ty, $index:expr, $kind:expr, $number:expr) => {
        <$ty>::mint(format!("{ROOT}#b{}.{}.{}", $index, $kind, $number))
            .map_err(|error| format!("円柱の識別子を作れませんでした: {error}"))
    };
}

/// A temporary quadratic Bezier span extracted from a side surface or rim.
///
/// The side surface itself is never rewritten: its original homogeneous rows and knots stay
/// untouched for the exported carrier. These spans exist only for the algebraic proof, rim
/// splitting and the pcurve intervals.
#[derive(Clone)]
struct BezierSpan {
    u0: f64,
    u1: f64,
    /// One three-control row per V column.
    controls: Vec<[[f64; 4]; 3]>,
}

/// One exact side surface of a right cylinder.
struct SideSurface {
    face: usize,
    u_knots: Vec<f64>,
    v_knots: Vec<f64>,
    homogeneous: Vec<Vec<[f64; 4]>>,
    spans: usize,
    bezier: Vec<BezierSpan>,
    v_domain: [f64; 2],
    #[allow(dead_code)]
    cap_for_v: [usize; 2],
}

impl SideSurface {
    fn u0(&self, span: usize) -> f64 {
        self.bezier[span].u0
    }

    fn u1(&self, span: usize) -> f64 {
        self.bezier[span].u1
    }

    fn row_control(&self, span: usize, v: usize) -> [[f64; 4]; 3] {
        self.bezier[span].controls[v]
    }

    fn row_boundary_points(&self, v: usize) -> Result<[[f64; 3]; 2], String> {
        let first = dehomogenize(self.homogeneous[0][v], "側面の境界点")?;
        let last = self
            .homogeneous
            .last()
            .and_then(|row| row.get(v))
            .copied()
            .ok_or_else(|| "側面の制御格子が空です".to_string())?;
        let last = dehomogenize(last, "側面の境界点")?;
        Ok([first, last])
    }
}

/// The proven finite carrier rectangle of a reimported degree-1 cap patch.
/// A native plane has no finite carrier extents and leaves this `None`.
#[derive(Clone, Copy)]
struct CapCarrierExtents {
    origin: [f64; 3],
    u_vector: [f64; 3],
    v_vector: [f64; 3],
}

/// One planar cap carrier and its exact parameter frame.
struct CapSurface {
    face: usize,
    origin: [f64; 3],
    x_axis: [f64; 3],
    y_axis: [f64; 3],
    normal: [f64; 3],
    forward: bool,
    extents: Option<CapCarrierExtents>,
}

/// One algebraically verified circular span of a side surface.
#[derive(Clone, Copy)]
struct ArcProof {
    center: [f64; 3],
    radius: f64,
    normal: [f64; 3],
    sweep: f64,
}

/// The right-cylinder geometry proved before any output entity is minted.
struct CylinderProof {
    axis: [f64; 3],
    height: f64,
    /// Per side surface, one verified arc for V=0 and V=1.
    row_arcs: Vec<[ArcProof; 2]>,
    /// Per side surface, the verified sweep of each U span.
    span_sweeps: Vec<Vec<f64>>,
}

/// A split edge derived from one side-surface isocurve or source seam line.
struct SplitEdge {
    edge: EdgeId,
    control: Vec<[f64; 4]>,
    u0: f64,
    u1: f64,
    v: f64,
    sweep: f64,
}

/// Which side spans one source rim edge covers.
#[derive(Clone, Copy)]
enum RimCoverage {
    /// One unsplit rim edge covering the whole side U domain.
    Whole,
    /// One exporter-produced span edge covering exactly this side span.
    Span { index: usize },
}

/// A source rim edge mapped to the side surface whose V boundary it is.
struct RimMap {
    side: usize,
    v: usize,
    /// `true` when the source edge's natural direction follows increasing side U.
    edge_u_forward: bool,
    coverage: RimCoverage,
    /// Output split edges in increasing side U order.
    subs: Vec<usize>,
}

/// A source seam edge.
struct SeamMap {
    sub: usize,
    source_vertices: [u32; 2],
}

#[derive(Clone, Copy)]
enum FacePlan {
    Side(usize),
    Cap(usize),
}

struct Build<'a> {
    shell: &'a solidcraft_geom::brep::Shell,
    index: usize,
    ir: CadIr,
    vertices: Vec<VertexId>,
    sides: Vec<SideSurface>,
    caps: Vec<CapSurface>,
    faces: Vec<FacePlan>,
    proof: CylinderProof,
    tol: f64,
    rim: BTreeMap<u32, RimMap>,
    seams: BTreeMap<u32, SeamMap>,
    split: Vec<SplitEdge>,
    surfaces: Vec<SurfaceId>,
    face_ids: Vec<FaceId>,
    shell_id: ShellId,
    radial_uses: Vec<Vec<usize>>,
    next_vertex: usize,
    next_edge: usize,
    next_curve: usize,
    next_loop: usize,
    next_coedge: usize,
    next_pcurve: usize,
}

/// Builds a detached document holding one structurally proven right cylinder.
pub(crate) fn cylinder_brep(brep: &BrepValue, index: usize) -> Result<CadIr, String> {
    if brep.body().is_mesh() {
        return Err("メッシュ体は円柱 B-rep ではありません".into());
    }
    if !brep.native_is_closed() || !brep.is_closed() {
        return Err("閉じた単一シェルの円柱ではありません".into());
    }
    let (source, _) = brep
        .body()
        .inspection_topology()
        .map_err(|error| format!("円柱の厳密 B-rep を取得できませんでした: {error}"))?;
    let [shell]: [&solidcraft_geom::brep::Shell; 1] = source
        .shells
        .iter()
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|shells: Vec<_>| {
            format!(
                "円柱は単一シェルだけを書き出せます（{} シェル）",
                shells.len()
            )
        })?;
    let mut build = Build::new(shell, index)?;
    build.prepare()?;
    build.finish()
}

impl<'a> Build<'a> {
    fn new(shell: &'a solidcraft_geom::brep::Shell, index: usize) -> Result<Self, String> {
        if !(shell.faces.len() == 3 || shell.faces.len() == 4) {
            return Err(format!(
                "円柱として証明できる面構成ではありません（{} 面）",
                shell.faces.len()
            ));
        }
        let (sides, caps) = classify_surfaces(shell)?;
        if !(sides.len() == 1 || sides.len() == 2) || caps.len() != 2 {
            return Err(format!(
                "円柱の側面/キャップ構成が未対応です（側面 {}、キャップ {}）",
                sides.len(),
                caps.len()
            ));
        }
        if sides.len() == 1 && shell.faces.len() != 3 {
            return Err("1 側面の円柱は 3 面だけを受理します".into());
        }
        if sides.len() == 2 && shell.faces.len() != 4 {
            return Err("2 側面の円柱は 4 面だけを受理します".into());
        }
        if sides
            .iter()
            .any(|side| side.u_knots != sides[0].u_knots || side.v_knots != sides[0].v_knots)
        {
            return Err("複数側面の円柱は同じ NURBS ノット構成だけを受理します".into());
        }
        if (sides.len() == 1 && sides[0].spans != 4)
            || (sides.len() == 2 && sides.iter().any(|side| !matches!(side.spans, 2 | 4)))
        {
            return Err("円柱の側面 U スパン数が由来ごとの構造と一致しません".into());
        }
        let mut ir = CadIr::empty();
        let mut vertices = Vec::with_capacity(shell.vertices.len());
        for (number, position) in shell.vertices.iter().enumerate() {
            let point = Point3::new(position[0], position[1], position[2]);
            let point = FinitePoint3::new(point)
                .ok_or_else(|| format!("円柱の頂点 {number} が有限ではありません"))?;
            let point_id = mint!(PointId, index, "point", format!("source.{number}"))?;
            let vertex_id = mint!(VertexId, index, "vertex", format!("source.{number}"))?;
            ir.model
                .points
                .push(Point::new(point_id.clone(), point, None));
            ir.model.vertices.push(Vertex {
                id: vertex_id.clone(),
                point: point_id,
                tolerance: None,
            });
            vertices.push(vertex_id);
        }
        let faces = (0..shell.faces.len())
            .map(|face| {
                if let Some(side) = sides.iter().position(|side| side.face == face) {
                    Ok(FacePlan::Side(side))
                } else {
                    Ok(FacePlan::Cap(
                        caps.iter().position(|cap| cap.face == face).expect("cap"),
                    ))
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        let face_ids = (0..shell.faces.len())
            .map(|face| mint!(FaceId, index, "face", face))
            .collect::<Result<Vec<_>, String>>()?;
        let local_origin = shell.vertices.first().copied().unwrap_or([0.0; 3]);
        let tol = tolerance(shell, &sides, local_origin);
        let proof = prove_cylinder(&sides, &caps, tol)?;
        Ok(Self {
            shell,
            index,
            ir,
            vertices,
            sides,
            caps,
            faces,
            proof,
            tol,
            rim: BTreeMap::new(),
            seams: BTreeMap::new(),
            split: Vec::new(),
            surfaces: Vec::new(),
            face_ids,
            shell_id: mint!(ShellId, index, "shell", 0)?,
            radial_uses: Vec::new(),
            next_vertex: shell.vertices.len(),
            next_edge: 0,
            next_curve: 0,
            next_loop: 0,
            next_coedge: 0,
            next_pcurve: 0,
        })
    }

    fn prepare(&mut self) -> Result<(), String> {
        self.map_caps_to_side_rows()?;
        self.map_rims()?;
        self.map_seams()?;
        self.make_split_edges()?;
        self.make_side_surfaces()?;
        self.make_cap_surfaces()?;
        self.make_loops()?;
        Ok(())
    }

    fn finish(self) -> Result<CadIr, String> {
        let body_id = mint!(BodyId, self.index, "body", 0)?;
        let region_id = mint!(RegionId, self.index, "region", 0)?;
        let mut ir = self.ir;
        ir.model.shells.push(
            Shell::with_faces(
                self.shell_id.clone(),
                region_id.clone(),
                self.face_ids.clone(),
            )
            .map_err(|_| "円柱のシェルを作れませんでした".to_string())?,
        );
        ir.model.regions.push(Region {
            id: region_id.clone(),
            body: body_id.clone(),
            shells: vec![self.shell_id],
        });
        ir.model.bodies.push(Body {
            id: body_id,
            kind: BodyKind::Solid,
            regions: vec![region_id],
            transform: None,
            name: None,
            color: None,
            visible: None,
        });
        Ok(ir)
    }

    fn map_caps_to_side_rows(&mut self) -> Result<(), String> {
        let tol = self.tol;
        let mut mapping: Option<[usize; 2]> = None;
        let mut assignments = Vec::new();
        for side_number in 0..self.sides.len() {
            let side = &self.sides[side_number];
            let mut row_caps = [usize::MAX; 2];
            for v in 0..2 {
                let mut matches = Vec::new();
                for (cap_number, cap) in self.caps.iter().enumerate() {
                    let all_controls_on_plane = side
                        .homogeneous
                        .iter()
                        .map(|row| dehomogenize(row[v], "キャップ境界の制御点"))
                        .collect::<Result<Vec<_>, _>>()?
                        .into_iter()
                        .all(|point| dot(sub(point, cap.origin), cap.normal).abs() <= tol);
                    let center = self.proof.row_arcs[side_number][v].center;
                    if all_controls_on_plane
                        && dot(sub(center, cap.origin), cap.normal).abs() <= tol
                    {
                        matches.push(cap_number);
                    }
                }
                let [cap] = matches.as_slice() else {
                    return Err(format!(
                        "側面 {} の V={v} 境界が 1 枚の平面キャップ上にありません",
                        side.face + 1
                    ));
                };
                row_caps[v] = *cap;
            }
            if row_caps[0] == row_caps[1] {
                return Err(format!("側面 {} の上下キャップが同じです", side.face + 1));
            }
            match mapping {
                Some(first) if first != row_caps => {
                    return Err("円柱の側面ごとにキャップの割り当てが違います".into());
                }
                Some(_) => {}
                None => mapping = Some(row_caps),
            }
            assignments.push((side_number, row_caps));
        }
        for (side_number, row_caps) in assignments {
            self.sides[side_number].cap_for_v = row_caps;
        }
        Ok(())
    }

    fn map_rims(&mut self) -> Result<(), String> {
        let tol = self.tol;
        let mut seen = BTreeSet::new();
        let mut maps: BTreeMap<u32, RimMap> = BTreeMap::new();
        let mut split_mode: Option<bool> = None;
        for side_number in 0..self.sides.len() {
            let side_face = self.sides[side_number].face;
            let loop_source = {
                let face = self
                    .shell
                    .faces
                    .get(side_face)
                    .ok_or_else(|| "円柱の側面が見つかりません".to_string())?;
                let [loop_] = face.loops.as_slice() else {
                    return Err(format!("側面 {} に複数のループがあります", side_face + 1));
                };
                loop_.clone()
            };
            let mut seam_uses = 0usize;
            let mut by_v: [Vec<(u32, RimCoverage, bool)>; 2] = [Vec::new(), Vec::new()];
            for use_ in &loop_source {
                let edge = self
                    .shell
                    .edges
                    .get(use_.edge as usize)
                    .ok_or_else(|| "側面が存在しない稜線を参照しています".to_string())?
                    .clone();
                if seam_line_endpoints(&edge.curve)?.is_some() {
                    seam_uses += 1;
                    continue;
                }
                let Some((v, coverage, edge_u_forward)) =
                    self.rim_orientation(side_number, use_.edge, &self.shell.vertices, &edge, tol)?
                else {
                    return Err(format!(
                        "円柱の側面 {} のリム稜線 {} が側面の V 境界と一致しません",
                        side_face + 1,
                        use_.edge
                    ));
                };
                if !seen.insert(use_.edge) {
                    return Err(format!(
                        "円柱のリム稜線 {} が複数回対応付けられました",
                        use_.edge
                    ));
                }
                by_v[v].push((use_.edge, coverage, edge_u_forward));
            }
            if seam_uses != 2 {
                return Err(format!(
                    "側面 {} の境界構成が未対応です（シーム {} 本）",
                    side_face + 1,
                    seam_uses
                ));
            }
            let spans = self.sides[side_number].spans;
            for (v, entries) in by_v.iter().enumerate() {
                let (is_split, ordered): (bool, Vec<(u32, RimCoverage, bool)>) = if entries.len()
                    == 1
                {
                    let RimCoverage::Whole = entries[0].1 else {
                        return Err(format!(
                            "側面 {} の V={v} 境界が部分スパンだけです",
                            side_face + 1
                        ));
                    };
                    (false, vec![entries[0]])
                } else if entries.len() == spans {
                    let mut indexed: Vec<Option<(u32, RimCoverage, bool)>> = vec![None; spans];
                    for &(edge_number, coverage, edge_u_forward) in entries {
                        let RimCoverage::Span { index } = coverage else {
                            return Err(format!(
                                "側面 {} の V={v} 境界で全周リムと分割リムが混在しています",
                                side_face + 1
                            ));
                        };
                        let slot = indexed.get_mut(index).ok_or_else(|| {
                            format!(
                                "側面 {} の V={v} 分割リムのスパンが範囲外です",
                                side_face + 1
                            )
                        })?;
                        if slot
                            .replace((edge_number, coverage, edge_u_forward))
                            .is_some()
                        {
                            return Err(format!(
                                "側面 {} の V={v} 分割リムのスパンが重複しています",
                                side_face + 1
                            ));
                        }
                    }
                    let ordered =
                        indexed
                            .into_iter()
                            .collect::<Option<Vec<_>>>()
                            .ok_or_else(|| {
                                format!(
                                    "側面 {} の V={v} 分割リムが全 U スパンを覆っていません",
                                    side_face + 1
                                )
                            })?;
                    (true, ordered)
                } else {
                    return Err(format!(
                        "側面 {} の V={v} 境界が側面の U スパン数を覆っていません（{} 本 / {} スパン）",
                        side_face + 1,
                        entries.len(),
                        spans
                    ));
                };
                if let Some(previous) = split_mode {
                    if previous != is_split {
                        return Err("円柱のリムで全周稜線と分割稜線が混在しています".into());
                    }
                } else {
                    split_mode = Some(is_split);
                }
                if is_split {
                    let mut first_start = None;
                    let mut previous_end = None;
                    for &(edge_number, coverage, edge_u_forward) in &ordered {
                        let RimCoverage::Span { .. } = coverage else {
                            return Err(format!(
                                "側面 {} の V={v} 分割リムの被覆が不正です",
                                side_face + 1
                            ));
                        };
                        let edge = self
                            .shell
                            .edges
                            .get(edge_number as usize)
                            .ok_or_else(|| "円柱のリム稜線が見つかりません".to_string())?;
                        let (start, end) = if edge_u_forward {
                            (edge.vertices[0], edge.vertices[1])
                        } else {
                            (edge.vertices[1], edge.vertices[0])
                        };
                        if first_start.is_none() {
                            first_start = Some(start);
                        }
                        if let Some(expected) = previous_end
                            && expected != start
                        {
                            return Err(format!(
                                "側面 {} の V={v} 分割リムが頂点で連続していません",
                                side_face + 1
                            ));
                        }
                        previous_end = Some(end);
                    }
                    let [first, last] = self.sides[side_number].row_boundary_points(v)?;
                    if near(first, last, tol) && first_start != previous_end {
                        return Err(format!(
                            "側面 {} の V={v} 閉リムが一周していません",
                            side_face + 1
                        ));
                    }
                }
                for &(edge_number, coverage, edge_u_forward) in entries {
                    maps.insert(
                        edge_number,
                        RimMap {
                            side: side_number,
                            v,
                            edge_u_forward,
                            coverage,
                            subs: Vec::new(),
                        },
                    );
                }
            }
        }
        let mut rim_edges = 0usize;
        for edge in &self.shell.edges {
            if seam_line_endpoints(&edge.curve)?.is_none() {
                rim_edges += 1;
            }
        }
        if maps.len() != rim_edges {
            return Err("円柱の全リム稜線を構造的に確認できませんでした".into());
        }
        let sides = self.sides.len();
        let spans = self.sides[0].spans;
        let split = split_mode.ok_or_else(|| "円柱のリム境界が見つかりません".to_string())?;
        let rim_per_boundary = if split { spans } else { 1 };
        let expected_rim_edges = sides * 2 * rim_per_boundary;
        if maps.len() != expected_rim_edges {
            return Err(format!(
                "円柱のリム稜線数が構成と一致しません（{} 本 / {} 本）",
                maps.len(),
                expected_rim_edges
            ));
        }
        let seam_edges = self
            .shell
            .edges
            .len()
            .checked_sub(rim_edges)
            .ok_or_else(|| "円柱の稜線数を数えられません".to_string())?;
        if seam_edges != sides {
            return Err(format!(
                "円柱のシーム稜線数が未対応です（{} 本）",
                seam_edges
            ));
        }
        if self.shell.vertices.len() != expected_rim_edges {
            return Err(format!(
                "円柱の頂点数がリム構成と一致しません（{} 頂点）",
                self.shell.vertices.len()
            ));
        }
        self.rim = maps;
        for (&source_edge, info) in &self.rim {
            let edge = self
                .shell
                .edges
                .get(source_edge as usize)
                .ok_or_else(|| "円柱のリム稜線が見つかりません".to_string())?;
            let cap_number = self.sides[info.side].cap_for_v[info.v];
            let cap = &self.caps[cap_number];
            if !curve_lies_on_plane(&edge.curve, cap.origin, cap.normal, tol)? {
                return Err(format!(
                    "リム稜線 {source_edge} の制御点がキャップ平面上にありません"
                ));
            }
            if !cap_carrier_covers_curve(cap, &edge.curve, tol)? {
                return Err(format!(
                    "リム稜線 {source_edge} がキャップ面のキャリア範囲を超えています"
                ));
            }
        }
        Ok(())
    }

    fn rim_orientation(
        &self,
        side_number: usize,
        edge_number: u32,
        vertices: &[[f64; 3]],
        edge: &solidcraft_geom::brep::Edge,
        tol: f64,
    ) -> Result<Option<(usize, RimCoverage, bool)>, String> {
        let side = &self.sides[side_number];
        let a = vertices
            .get(edge.vertices[0] as usize)
            .ok_or_else(|| "リム稜線の始点がありません".to_string())?;
        let b = vertices
            .get(edge.vertices[1] as usize)
            .ok_or_else(|| "リム稜線の終点がありません".to_string())?;
        let Some(endpoints) = rim_curve_endpoints(&edge.curve)? else {
            return Ok(None);
        };
        if !near(endpoints.start, *a, tol) || !near(endpoints.end, *b, tol) {
            return Err(format!(
                "リム稜線 {edge_number} の端点が曲線の始点・終点と一致しません"
            ));
        }
        for v in 0..2 {
            let [first, last] = side.row_boundary_points(v)?;
            if !(near(first, *a, tol) && near(last, *b, tol))
                && !(near(first, *b, tol) && near(last, *a, tol))
            {
                continue;
            }
            if let Some(forward) =
                rim_curve_matches_row(side, v, &edge.curve, &self.proof, side_number, tol)?
            {
                return Ok(Some((v, RimCoverage::Whole, forward)));
            }
        }
        for v in 0..2 {
            if let Some((index, forward)) = rim_span_matches_row(side, v, &edge.curve, tol)? {
                return Ok(Some((v, RimCoverage::Span { index }, forward)));
            }
        }
        Ok(None)
    }

    fn map_seams(&mut self) -> Result<(), String> {
        let tol = self.tol;
        for number in 0..self.shell.edges.len() {
            let edge = self.shell.edges[number].clone();
            let Some(endpoints) = validated_seam_line(
                number,
                &edge.curve,
                edge.vertices,
                &self.shell.vertices,
                self.proof.axis,
                self.proof.height,
                tol,
            )?
            else {
                continue;
            };
            let (a, b) = (endpoints.start, endpoints.end);
            let control = [[a[0], a[1], a[2], 1.0], [b[0], b[1], b[2], 1.0]];
            let start_vertex = self.vertices[edge.vertices[0] as usize].clone();
            let end_vertex = self.vertices[edge.vertices[1] as usize].clone();
            let (_, edge_id) = self.make_nurbs_line(control, [start_vertex, end_vertex])?;
            let sub = self.split.len();
            self.split.push(SplitEdge {
                edge: edge_id,
                control: control.to_vec(),
                u0: 0.0,
                u1: 0.0,
                v: 0.0,
                sweep: 0.0,
            });
            self.seams.insert(
                number as u32,
                SeamMap {
                    sub,
                    source_vertices: edge.vertices,
                },
            );
        }
        if self.seams.len() != if self.sides.len() == 1 { 1 } else { 2 } {
            return Err("円柱のシーム数が未対応です".into());
        }
        Ok(())
    }

    fn make_split_edges(&mut self) -> Result<(), String> {
        let rim_edges: Vec<u32> = self.rim.keys().copied().collect();
        let tol = self.tol;
        for source_edge in rim_edges {
            let (side_number, v, coverage, edge_u_forward) = {
                let info = self.rim.get(&source_edge).expect("rim");
                (info.side, info.v, info.coverage, info.edge_u_forward)
            };
            let source_edge_value = self
                .shell
                .edges
                .get(source_edge as usize)
                .ok_or_else(|| "円柱のリム稜線が見つかりません".to_string())?
                .clone();
            match coverage {
                RimCoverage::Whole => {
                    let (u_start, u_end) = {
                        let side = &self.sides[side_number];
                        let a = self.shell.vertices[source_edge_value.vertices[0] as usize];
                        let b = self.shell.vertices[source_edge_value.vertices[1] as usize];
                        let [first, last] = side.row_boundary_points(v)?;
                        let (start, end, forward) = if near(first, a, tol) && near(last, b, tol) {
                            (
                                source_edge_value.vertices[0],
                                source_edge_value.vertices[1],
                                true,
                            )
                        } else if near(first, b, tol) && near(last, a, tol) {
                            (
                                source_edge_value.vertices[1],
                                source_edge_value.vertices[0],
                                false,
                            )
                        } else {
                            return Err(format!(
                                "リム稜線 {source_edge} の端点が側面境界と一致しません"
                            ));
                        };
                        if forward != edge_u_forward {
                            return Err(format!(
                                "リム稜線 {source_edge} の向きが側面境界と一致しません"
                            ));
                        }
                        (start, end)
                    };
                    let spans = self.sides[side_number].spans;
                    let mut split_vertices = Vec::with_capacity(spans + 1);
                    split_vertices.push(self.vertices[u_start as usize].clone());
                    for span in 0..spans {
                        if span + 1 < spans {
                            let control = self.sides[side_number].row_control(span, v);
                            let point = dehomogenize(control[2], "リム分割点")?;
                            let vertex = self.add_vertex(point)?;
                            split_vertices.push(vertex);
                        }
                    }
                    split_vertices.push(self.vertices[u_end as usize].clone());
                    let mut subs = Vec::with_capacity(spans);
                    for span in 0..spans {
                        let control = self.sides[side_number].row_control(span, v);
                        let (_, edge_id) = self.make_rational_edge(
                            &control,
                            [
                                split_vertices[span].clone(),
                                split_vertices[span + 1].clone(),
                            ],
                        )?;
                        let sub = self.split.len();
                        let u0 = self.sides[side_number].u0(span);
                        let u1 = self.sides[side_number].u1(span);
                        let v_coordinate = self.sides[side_number].v_domain[v];
                        let sweep = self.proof.span_sweeps[side_number][span];
                        self.split.push(SplitEdge {
                            edge: edge_id,
                            control: control.to_vec(),
                            u0,
                            u1,
                            v: v_coordinate,
                            sweep,
                        });
                        subs.push(sub);
                    }
                    self.rim.get_mut(&source_edge).expect("rim").subs = subs;
                }
                RimCoverage::Span { index } => {
                    let (control, u0, u1, v_coordinate, sweep) = {
                        let side = &self.sides[side_number];
                        if index >= side.spans {
                            return Err(format!(
                                "リム稜線 {source_edge} のスパンが側面の範囲外です"
                            ));
                        }
                        (
                            side.row_control(index, v),
                            side.u0(index),
                            side.u1(index),
                            side.v_domain[v],
                            self.proof.span_sweeps[side_number][index],
                        )
                    };
                    let (u_start, u_end) = if edge_u_forward {
                        (source_edge_value.vertices[0], source_edge_value.vertices[1])
                    } else {
                        (source_edge_value.vertices[1], source_edge_value.vertices[0])
                    };
                    let start_point = dehomogenize(control[0], "リム分割点")?;
                    let end_point = dehomogenize(control[2], "リム分割点")?;
                    let a = self
                        .shell
                        .vertices
                        .get(u_start as usize)
                        .copied()
                        .ok_or_else(|| "リム稜線の分割始点がありません".to_string())?;
                    let b = self
                        .shell
                        .vertices
                        .get(u_end as usize)
                        .copied()
                        .ok_or_else(|| "リム稜線の分割終点がありません".to_string())?;
                    if !near(start_point, a, tol) || !near(end_point, b, tol) {
                        return Err(format!(
                            "リム稜線 {source_edge} の端点が側面スパンと一致しません"
                        ));
                    }
                    let start_vertex = self
                        .vertices
                        .get(u_start as usize)
                        .cloned()
                        .ok_or_else(|| "リム稜線の分割始点がありません".to_string())?;
                    let end_vertex = self
                        .vertices
                        .get(u_end as usize)
                        .cloned()
                        .ok_or_else(|| "リム稜線の分割終点がありません".to_string())?;
                    let (_, edge_id) =
                        self.make_rational_edge(&control, [start_vertex, end_vertex])?;
                    let sub = self.split.len();
                    self.split.push(SplitEdge {
                        edge: edge_id,
                        control: control.to_vec(),
                        u0,
                        u1,
                        v: v_coordinate,
                        sweep,
                    });
                    self.rim.get_mut(&source_edge).expect("rim").subs = vec![sub];
                }
            }
        }
        Ok(())
    }

    fn make_side_surfaces(&mut self) -> Result<(), String> {
        for side_number in 0..self.sides.len() {
            let surface = {
                let side = &self.sides[side_number];
                rational_surface(&side.u_knots, &side.v_knots, &side.homogeneous)
            }
            .map_err(|error| format!("側面 {side_number} の NURBS を保持できません: {error}"))?;
            let surface_id = mint!(
                SurfaceId,
                self.index,
                "surface",
                format!("side.{side_number}")
            )?;
            self.ir.model.surfaces.push(Surface {
                id: surface_id.clone(),
                geometry: SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(surface)),
                source_object: None,
            });
            self.surfaces.push(surface_id);
        }
        Ok(())
    }

    fn make_cap_surfaces(&mut self) -> Result<(), String> {
        for cap_number in 0..self.caps.len() {
            let controls = self.cap_controls(cap_number)?;
            let (origin, x_axis, y_axis) = {
                let cap = &self.caps[cap_number];
                (cap.origin, cap.x_axis, cap.y_axis)
            };
            let mut u = [f64::INFINITY, f64::NEG_INFINITY];
            let mut v = [f64::INFINITY, f64::NEG_INFINITY];
            for control in controls {
                let point = dehomogenize(control, "キャップの制御点")?;
                let d = sub(point, origin);
                let u0 = dot(d, x_axis);
                let v0 = dot(d, y_axis);
                u[0] = u[0].min(u0);
                u[1] = u[1].max(u0);
                v[0] = v[0].min(v0);
                v[1] = v[1].max(v0);
            }
            if !(u[0].is_finite()
                && u[1].is_finite()
                && v[0].is_finite()
                && v[1].is_finite()
                && u[0] < u[1]
                && v[0] < v[1])
            {
                return Err(format!(
                    "キャップ {cap_number} の平面パラメータ範囲が不正です"
                ));
            }
            let at = |u: f64, v: f64| add(origin, add(mul(x_axis, u), mul(y_axis, v)));
            let corner = |u: f64, v: f64| {
                let point = at(u, v);
                FinitePoint3::new(Point3::new(point[0], point[1], point[2])).ok_or_else(|| {
                    format!("キャップ {cap_number} のパッチ座標が有限ではありません")
                })
            };
            let poles = NurbsPoleGrid::Polynomial {
                rows: vec![
                    vec![corner(u[0], v[0])?, corner(u[0], v[1])?],
                    vec![corner(u[1], v[0])?, corner(u[1], v[1])?],
                ],
            };
            let surface = NurbsSurface::new(
                NurbsSurfaceAxis::new(1, vec![u[0], u[0], u[1], u[1]], false),
                NurbsSurfaceAxis::new(1, vec![v[0], v[0], v[1], v[1]], false),
                poles,
                false,
            )
            .map_err(|error| {
                format!("キャップ {cap_number} の平面パッチを作れませんでした: {error}")
            })?;
            let surface_id = mint!(
                SurfaceId,
                self.index,
                "surface",
                format!("cap.{cap_number}")
            )?;
            self.ir.model.surfaces.push(Surface {
                id: surface_id.clone(),
                geometry: SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(surface)),
                source_object: None,
            });
            self.surfaces.push(surface_id);
        }
        Ok(())
    }

    fn cap_controls(&self, cap_number: usize) -> Result<Vec<[f64; 4]>, String> {
        let cap_face = self.caps[cap_number].face;
        let face = self
            .shell
            .faces
            .get(cap_face)
            .ok_or_else(|| "キャップ面が見つかりません".to_string())?;
        let [loop_] = face.loops.as_slice() else {
            return Err(format!(
                "キャップ面 {} に複数のループがあります",
                cap_face + 1
            ));
        };
        let mut controls = Vec::new();
        for use_ in loop_ {
            let info = self
                .rim
                .get(&use_.edge)
                .ok_or_else(|| format!("キャップ面 {} のリムが未対応です", cap_face + 1))?;
            for sub in &info.subs {
                controls.extend(self.split[*sub].control.iter().copied());
            }
        }
        Ok(controls)
    }

    fn make_loops(&mut self) -> Result<(), String> {
        let mut planned: Vec<PlannedCoedge> = Vec::new();
        let mut loops = Vec::new();
        let mut face_loops = vec![Vec::new(); self.shell.faces.len()];
        for face_number in 0..self.shell.faces.len() {
            let face_loops_source = self.shell.faces[face_number].loops.clone();
            let [loop_source] = face_loops_source.as_slice() else {
                return Err(format!("面 {} に複数のループがあります", face_number + 1));
            };
            self.validate_loop_rim_chains(face_number, loop_source)?;
            let expanded = self.expand_loop(face_number, loop_source)?;
            if expanded.len() < 3 {
                return Err(format!("面 {} のループが 3 稜線未満です", face_number + 1));
            }
            if let Some(FacePlan::Cap(cap_number)) = self.faces.get(face_number).copied() {
                self.check_cap_loop(face_number, cap_number, loop_source, &expanded)?;
            }
            let seam_u = if self.side_label(face_number).is_some() {
                Some(self.seam_us(face_number, &expanded)?)
            } else {
                None
            };
            let loop_id = mint!(LoopId, self.index, "loop", self.next_loop)?;
            self.next_loop += 1;
            let mut coedge_ids = Vec::with_capacity(expanded.len());
            for (use_number, use_) in expanded.iter().enumerate() {
                let coedge_id = mint!(CoedgeId, self.index, "coedge", self.next_coedge)?;
                self.next_coedge += 1;
                let pcurve_id = mint!(PcurveId, self.index, "pcurve", self.next_pcurve)?;
                self.next_pcurve += 1;
                let pcurve = self.make_pcurve(
                    face_number,
                    use_,
                    seam_u
                        .as_ref()
                        .and_then(|values| values.get(use_number).copied().flatten()),
                )?;
                self.ir.model.pcurves.push(Pcurve {
                    id: pcurve_id.clone(),
                    geometry: pcurve,
                    metadata: PcurveMetadata::default(),
                });
                coedge_ids.push(coedge_id.clone());
                planned.push(PlannedCoedge {
                    id: coedge_id,
                    loop_id: loop_id.clone(),
                    edge: use_.sub,
                    forward: use_.forward,
                    pcurve: pcurve_id,
                });
            }
            let ring = LoopRing::new(coedge_ids, Vec::new()).map_err(|error| {
                format!("面 {} のループを作れませんでした: {error}", face_number + 1)
            })?;
            loops.push(Loop {
                id: loop_id.clone(),
                face: self.face_ids[face_number].clone(),
                boundary: LoopBoundary::Ring(ring),
            });
            face_loops[face_number].push(loop_id);
        }
        self.attach_radial(&planned)?;
        for (number, coedge) in planned.iter().enumerate() {
            let radial_next = self.radial_next(number, &planned)?;
            let edge = self.split[coedge.edge].edge.clone();
            self.ir.model.coedges.push(Coedge {
                id: coedge.id.clone(),
                owner_loop: coedge.loop_id.clone(),
                edge,
                radial_next,
                sense: if coedge.forward {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                pcurves: vec![PcurveUse {
                    pcurve: coedge.pcurve.clone(),
                    isoparametric: None,
                    parameter_range: None,
                }],
                use_curve: None,
            });
        }
        self.ir.model.loops.extend(loops);
        let face_forwards: Vec<bool> = self.shell.faces.iter().map(|face| face.forward).collect();
        for (number, face_forward) in face_forwards.into_iter().enumerate() {
            let (surface, sense) = match self.faces[number] {
                FacePlan::Side(side) => (
                    self.surfaces[side].clone(),
                    if face_forward {
                        Sense::Forward
                    } else {
                        Sense::Reversed
                    },
                ),
                FacePlan::Cap(cap) => (
                    self.surfaces[self.sides.len() + cap].clone(),
                    if face_forward {
                        Sense::Forward
                    } else {
                        Sense::Reversed
                    },
                ),
            };
            let face_id = self.face_ids[number].clone();
            let shell_id = self.shell_id.clone();
            let loops = FaceLoops::unspecified(face_loops[number].clone());
            self.ir.model.faces.push(Face {
                id: face_id,
                shell: shell_id,
                surface,
                sense,
                loops,
                name: None,
                color: None,
                tolerance: None,
            });
        }
        Ok(())
    }

    fn validate_loop_rim_chains(&self, face: usize, loop_: &[SourceEdgeUse]) -> Result<(), String> {
        let split = self
            .rim
            .values()
            .any(|info| matches!(info.coverage, RimCoverage::Span { .. }));
        if !split {
            return Ok(());
        }
        let spans = self.sides[0].spans;
        let mut chains: BTreeMap<RimBoundaryKey, Vec<LoopRimSpan>> = BTreeMap::new();
        for (position, use_) in loop_.iter().enumerate() {
            let Some(info) = self.rim.get(&use_.edge) else {
                continue;
            };
            let RimCoverage::Span { index } = info.coverage else {
                return Err(format!(
                    "面 {} の分割リムに全周稜線が混在しています",
                    face + 1
                ));
            };
            chains
                .entry(RimBoundaryKey {
                    side: info.side,
                    v: info.v,
                })
                .or_default()
                .push(LoopRimSpan {
                    position,
                    span: index,
                    forward: use_.forward == info.edge_u_forward,
                });
        }
        let length = loop_.len();
        for (RimBoundaryKey { side, v }, occurrences) in chains {
            if occurrences.len() != spans {
                return Err(format!(
                    "面 {} の側面 {} V={v} 分割リムが全スパンを覆っていません",
                    face + 1,
                    side + 1
                ));
            }
            let full_cycle = occurrences.len() == length;
            let start = if full_cycle {
                0
            } else {
                let positions: BTreeSet<usize> = occurrences
                    .iter()
                    .map(|occurrence| occurrence.position)
                    .collect();
                let starts: Vec<usize> = (0..occurrences.len())
                    .filter(|&index| {
                        let previous = (occurrences[index].position + length - 1) % length;
                        !positions.contains(&previous)
                    })
                    .collect();
                let [start] = starts.as_slice() else {
                    return Err(format!(
                        "面 {} の側面 {} V={v} 分割リムが連続していません",
                        face + 1,
                        side + 1
                    ));
                };
                let first_position = occurrences[*start].position;
                let contiguous = occurrences
                    .iter()
                    .cycle()
                    .skip(*start)
                    .take(occurrences.len())
                    .enumerate()
                    .all(|(offset, occurrence)| {
                        occurrence.position == (first_position + offset) % length
                    });
                if !contiguous {
                    return Err(format!(
                        "面 {} の側面 {} V={v} 分割リムが連続していません",
                        face + 1,
                        side + 1
                    ));
                }
                *start
            };
            let ordered: Vec<(usize, bool)> = occurrences
                .iter()
                .cycle()
                .skip(start)
                .take(occurrences.len())
                .map(|occurrence| (occurrence.span, occurrence.forward))
                .collect();
            let forward = ordered[0].1;
            if ordered.iter().any(|(_, direction)| *direction != forward) {
                return Err(format!(
                    "面 {} の側面 {} V={v} 分割リムの向きが揃っていません",
                    face + 1,
                    side + 1
                ));
            }
            if full_cycle {
                for (index, (span, _)) in ordered.iter().enumerate() {
                    let next = ordered[(index + 1) % ordered.len()].0;
                    let expected = if forward {
                        (*span + 1) % spans
                    } else {
                        (*span + spans - 1) % spans
                    };
                    if next != expected {
                        return Err(format!(
                            "面 {} の側面 {} V={v} 分割リムのスパン順が不正です",
                            face + 1,
                            side + 1
                        ));
                    }
                }
            } else {
                for (index, (span, _)) in ordered.iter().enumerate() {
                    let expected = if forward { index } else { spans - 1 - index };
                    if *span != expected {
                        return Err(format!(
                            "面 {} の側面 {} V={v} 分割リムのスパン順が不正です",
                            face + 1,
                            side + 1
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn check_cap_loop(
        &self,
        face: usize,
        cap_number: usize,
        loop_: &[SourceEdgeUse],
        expanded: &[ExpandedUse],
    ) -> Result<(), String> {
        let expected: BTreeSet<u32> = self
            .rim
            .iter()
            .filter(|(_, info)| self.sides[info.side].cap_for_v[info.v] == cap_number)
            .map(|(&edge, _)| edge)
            .collect();
        let split = self
            .rim
            .values()
            .any(|info| matches!(info.coverage, RimCoverage::Span { .. }));
        let per_boundary = if split { self.sides[0].spans } else { 1 };
        let expected_count = if self.sides.len() == 1 {
            per_boundary
        } else {
            2 * per_boundary
        };
        if expected.len() != expected_count {
            return Err(format!("キャップ {} のリム数が未対応です", cap_number + 1));
        }
        let mut seen = BTreeSet::new();
        for use_ in loop_ {
            let Some(info) = self.rim.get(&use_.edge) else {
                return Err(format!(
                    "キャップ面 {} の境界がリム稜線ではありません",
                    face + 1
                ));
            };
            if self.sides[info.side].cap_for_v[info.v] != cap_number {
                return Err(format!(
                    "キャップ面 {} が別のキャップのリムを使っています",
                    face + 1
                ));
            }
            if !seen.insert(use_.edge) {
                return Err(format!(
                    "キャップ面 {} が同じリム稜線を複数回使っています",
                    face + 1
                ));
            }
        }
        if seen != expected {
            return Err(format!(
                "キャップ面 {} が全てのリム稜線を覆っていません",
                face + 1
            ));
        }
        let mut sweep = 0.0;
        let mut subs = BTreeSet::new();
        for use_ in expanded {
            let split = self
                .split
                .get(use_.sub)
                .ok_or_else(|| "キャップの分割稜線が見つかりません".to_string())?;
            if split.sweep <= 0.0 || !subs.insert(use_.sub) {
                return Err(format!(
                    "キャップ面 {} のトリムが円弧全体を重複なく覆っていません",
                    face + 1
                ));
            }
            sweep += split.sweep;
        }
        let angular = angular_tolerance(self.proof.row_arcs[0][0].radius, self.tol)?;
        if (sweep - std::f64::consts::TAU).abs() > angular {
            return Err(format!(
                "キャップ面 {} のトリム角度が 1 周ではありません（{sweep}）",
                face + 1
            ));
        }
        Ok(())
    }

    fn expand_loop(
        &self,
        face: usize,
        loop_: &[SourceEdgeUse],
    ) -> Result<Vec<ExpandedUse>, String> {
        let mut out = Vec::new();
        for use_ in loop_ {
            if let Some(info) = self.rim.get(&use_.edge) {
                let forward_u = use_.forward == info.edge_u_forward;
                if forward_u {
                    out.extend(
                        info.subs
                            .iter()
                            .copied()
                            .map(|sub| ExpandedUse { sub, forward: true }),
                    );
                } else {
                    out.extend(info.subs.iter().rev().copied().map(|sub| ExpandedUse {
                        sub,
                        forward: false,
                    }));
                }
            } else if let Some(info) = self.seams.get(&use_.edge) {
                out.push(ExpandedUse {
                    sub: info.sub,
                    forward: use_.forward,
                });
            } else {
                return Err(format!(
                    "面 {} の稜線 {} が構造的円柱の境界ではありません",
                    face + 1,
                    use_.edge
                ));
            }
        }
        Ok(out)
    }

    fn side_label(&self, face: usize) -> Option<usize> {
        match self.faces.get(face) {
            Some(FacePlan::Side(side)) => Some(*side),
            _ => None,
        }
    }

    fn seam_us(&self, face: usize, expanded: &[ExpandedUse]) -> Result<Vec<Option<f64>>, String> {
        let mut out = vec![None; expanded.len()];
        for number in 0..expanded.len() {
            let is_seam = self
                .seams
                .values()
                .any(|seam| seam.sub == expanded[number].sub);
            if !is_seam {
                continue;
            }
            let prev = &expanded[(number + expanded.len() - 1) % expanded.len()];
            let next = &expanded[(number + 1) % expanded.len()];
            let prev_u = self.split.get(prev.sub).and_then(|split| {
                (split.control.len() == 3).then_some(if prev.forward { split.u1 } else { split.u0 })
            });
            let next_u = self.split.get(next.sub).and_then(|split| {
                (split.control.len() == 3).then_some(if next.forward { split.u0 } else { split.u1 })
            });
            let u = match (prev_u, next_u) {
                (Some(a), Some(b)) if (a - b).abs() <= 1e-12 => a,
                (Some(a), None) | (None, Some(a)) => a,
                _ => return Err(format!("面 {} のシーム位置を決められません", face + 1)),
            };
            out[number] = Some(u);
        }
        Ok(out)
    }

    fn make_pcurve(
        &self,
        face: usize,
        use_: &ExpandedUse,
        seam_u: Option<f64>,
    ) -> Result<PcurveGeometry, String> {
        let split = self
            .split
            .get(use_.sub)
            .ok_or_else(|| "分割稜線が見つかりません".to_string())?;
        match self.faces.get(face) {
            Some(FacePlan::Side(_)) => {
                let is_seam = self.seams.values().any(|seam| seam.sub == use_.sub);
                if is_seam {
                    let u = seam_u.ok_or_else(|| "シームの U 位置がありません".to_string())?;
                    let (start_v, end_v) = self
                        .seam_v(face, use_, split)
                        .ok_or_else(|| "シームの V 位置がありません".to_string())?;
                    let origin = Point2::new(u, start_v);
                    let direction = Point2::new(0.0, end_v - start_v);
                    LinePcurve::try_new(origin, direction)
                        .map(PcurveGeometry::Line)
                        .map_err(|error| format!("シームの UV 曲線を作れませんでした: {error}"))
                } else {
                    let origin = if use_.forward {
                        Point2::new(split.u0, split.v)
                    } else {
                        Point2::new(split.u1, split.v)
                    };
                    let direction = if use_.forward {
                        Point2::new(split.u1 - split.u0, 0.0)
                    } else {
                        Point2::new(split.u0 - split.u1, 0.0)
                    };
                    LinePcurve::try_new(origin, direction)
                        .map(PcurveGeometry::Line)
                        .map_err(|error| format!("リムの UV 曲線を作れませんでした: {error}"))
                }
            }
            Some(FacePlan::Cap(cap_number)) => {
                let cap = &self.caps[*cap_number];
                let mut points = Vec::with_capacity(split.control.len());
                let mut weights = Vec::with_capacity(split.control.len());
                for control in &split.control {
                    let point = dehomogenize(*control, "キャップの UV 制御点")?;
                    let d = sub(point, cap.origin);
                    let u = dot(d, cap.x_axis);
                    let v = dot(d, cap.y_axis);
                    points.push(
                        FinitePoint2::new(Point2::new(u, v)).ok_or_else(|| {
                            "キャップの UV 制御点が有限ではありません".to_string()
                        })?,
                    );
                    weights.push(control[3]);
                }
                if !use_.forward {
                    points.reverse();
                    weights.reverse();
                }
                let pcurve = PcurveNurbs::from_lanes(
                    2,
                    vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    points,
                    Some(weights),
                    false,
                )
                .map_err(|error| format!("キャップの UV 曲線を作れませんでした: {error}"))?;
                Ok(PcurveGeometry::Nurbs { nurbs: pcurve })
            }
            None => Err("面の種類がありません".into()),
        }
    }

    fn seam_v(&self, face: usize, use_: &ExpandedUse, split: &SplitEdge) -> Option<(f64, f64)> {
        let side_number = self.side_label(face)?;
        let side = &self.sides[side_number];
        let seam = self.seams.values().find(|seam| seam.sub == use_.sub)?;
        let _ = split;
        let mut vertex_v = Vec::new();
        for (&source_edge, info) in &self.rim {
            if info.side != side_number {
                continue;
            }
            let edge = self.shell.edges.get(source_edge as usize)?;
            vertex_v.push((edge.vertices[0], info.v));
            vertex_v.push((edge.vertices[1], info.v));
        }
        let (start, end) = if use_.forward {
            (seam.source_vertices[0], seam.source_vertices[1])
        } else {
            (seam.source_vertices[1], seam.source_vertices[0])
        };
        let start_v = vertex_v
            .iter()
            .find(|(vertex, _)| *vertex == start)
            .map(|(_, v)| side.v_domain[*v])?;
        let end_v = vertex_v
            .iter()
            .find(|(vertex, _)| *vertex == end)
            .map(|(_, v)| side.v_domain[*v])?;
        Some((start_v, end_v))
    }

    fn add_vertex(&mut self, point: [f64; 3]) -> Result<VertexId, String> {
        let position = FinitePoint3::new(Point3::new(point[0], point[1], point[2]))
            .ok_or_else(|| "分割頂点が有限ではありません".to_string())?;
        let point_id = mint!(PointId, self.index, "point", self.next_vertex)?;
        let vertex_id = mint!(VertexId, self.index, "vertex", self.next_vertex)?;
        self.next_vertex += 1;
        self.ir
            .model
            .points
            .push(Point::new(point_id.clone(), position, None));
        self.ir.model.vertices.push(Vertex {
            id: vertex_id.clone(),
            point: point_id,
            tolerance: None,
        });
        Ok(vertex_id)
    }

    fn make_rational_edge(
        &mut self,
        control: &[[f64; 4]; 3],
        vertices: [VertexId; 2],
    ) -> Result<(CurveId, EdgeId), String> {
        let mut poles = Vec::with_capacity(3);
        for value in control {
            let weight = NonZeroReal::new(value[3])
                .ok_or_else(|| "円柱の有理重みが 0 または非有限です".to_string())?;
            let point = dehomogenize(*value, "円柱の制御点")?;
            let point = FinitePoint3::new(Point3::new(point[0], point[1], point[2]))
                .ok_or_else(|| "円柱の制御点が有限ではありません".to_string())?;
            poles.push(WeightedPole3 { point, weight });
        }
        let nurbs = NurbsCurve::new(
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            NurbsPoles3::Rational { points: poles },
            false,
        )
        .map_err(|error| format!("円柱の稜線 NURBS を作れませんでした: {error}"))?;
        let curve_id = mint!(CurveId, self.index, "curve", self.next_curve)?;
        self.next_curve += 1;
        self.ir.model.curves.push(Curve {
            id: curve_id.clone(),
            geometry: CurveGeometry::Solved(SolvedCurveGeometry::Nurbs(nurbs)),
            parameter_range: None,
            source_object: None,
        });
        let edge_id = mint!(EdgeId, self.index, "edge", self.next_edge)?;
        self.next_edge += 1;
        let carrier = EdgeCarrier::new(Some(curve_id.clone()), Some([0.0, 1.0]))
            .map_err(|error| format!("円柱の稜線範囲を作れませんでした: {error}"))?;
        self.ir.model.edges.push(Edge {
            id: edge_id.clone(),
            carrier,
            start: vertices[0].clone(),
            end: vertices[1].clone(),
            tolerance: None,
        });
        Ok((curve_id, edge_id))
    }

    fn make_nurbs_line(
        &mut self,
        control: [[f64; 4]; 2],
        vertices: [VertexId; 2],
    ) -> Result<(CurveId, EdgeId), String> {
        let mut points = Vec::with_capacity(2);
        for value in control {
            let point = dehomogenize(value, "シームの制御点")?;
            points.push(
                FinitePoint3::new(Point3::new(point[0], point[1], point[2]))
                    .ok_or_else(|| "シームの制御点が有限ではありません".to_string())?,
            );
        }
        let nurbs = NurbsCurve::new(
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            NurbsPoles3::Polynomial { points },
            false,
        )
        .map_err(|error| format!("シーム NURBS を作れませんでした: {error}"))?;
        let curve_id = mint!(CurveId, self.index, "curve", self.next_curve)?;
        self.next_curve += 1;
        self.ir.model.curves.push(Curve {
            id: curve_id.clone(),
            geometry: CurveGeometry::Solved(SolvedCurveGeometry::Nurbs(nurbs)),
            parameter_range: None,
            source_object: None,
        });
        let edge_id = mint!(EdgeId, self.index, "edge", self.next_edge)?;
        self.next_edge += 1;
        let carrier = EdgeCarrier::new(Some(curve_id.clone()), Some([0.0, 1.0]))
            .map_err(|error| format!("シームの稜線範囲を作れませんでした: {error}"))?;
        self.ir.model.edges.push(Edge {
            id: edge_id.clone(),
            carrier,
            start: vertices[0].clone(),
            end: vertices[1].clone(),
            tolerance: None,
        });
        Ok((curve_id, edge_id))
    }

    fn attach_radial(&mut self, planned: &[PlannedCoedge]) -> Result<(), String> {
        let mut uses: Vec<Vec<usize>> = vec![Vec::new(); self.split.len()];
        for (number, coedge) in planned.iter().enumerate() {
            uses.get_mut(coedge.edge)
                .ok_or_else(|| "円柱の分割稜線参照が壊れています".to_string())?
                .push(number);
        }
        for (edge, list) in uses.iter().enumerate() {
            if list.len() != 2 {
                return Err(format!(
                    "円柱の分割稜線 {edge} の使用回数が {} 回です",
                    list.len()
                ));
            }
            if planned[list[0]].forward == planned[list[1]].forward {
                return Err(format!("円柱の分割稜線 {edge} の向きが同じです"));
            }
        }
        self.radial_uses = uses;
        Ok(())
    }

    fn radial_next(&self, number: usize, planned: &[PlannedCoedge]) -> Result<CoedgeId, String> {
        let coedge = &planned[number];
        let list = self
            .radial_uses
            .get(coedge.edge)
            .ok_or_else(|| "円柱の放射接続がありません".to_string())?;
        let other = if list[0] == number { list[1] } else { list[0] };
        Ok(planned[other].id.clone())
    }
}

struct ExpandedUse {
    sub: usize,
    forward: bool,
}

#[derive(Clone, Copy)]
struct CurveEndpoints {
    start: [f64; 3],
    end: [f64; 3],
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct RimBoundaryKey {
    side: usize,
    v: usize,
}

struct LoopRimSpan {
    position: usize,
    span: usize,
    forward: bool,
}

struct PlannedCoedge {
    id: CoedgeId,
    loop_id: LoopId,
    edge: usize,
    forward: bool,
    pcurve: PcurveId,
}

fn classify_surfaces(
    shell: &solidcraft_geom::brep::Shell,
) -> Result<(Vec<SideSurface>, Vec<CapSurface>), String> {
    let mut sides = Vec::new();
    let mut caps = Vec::new();
    for (face_number, face) in shell.faces.iter().enumerate() {
        match &face.surface {
            SourceSurface::RationalSpline {
                u_knots,
                v_knots,
                homogeneous,
            } => {
                let v_count = homogeneous.first().map_or(0, Vec::len);
                match surface_degrees(u_knots, v_knots, homogeneous.len(), v_count) {
                    Some((2, 1)) => {
                        sides.push(side_surface(face_number, u_knots, v_knots, homogeneous)?)
                    }
                    Some((1, 1)) => caps.push(rational_cap_surface(
                        face_number,
                        u_knots,
                        v_knots,
                        homogeneous,
                        face.forward,
                    )?),
                    _ => return Err(format!("円柱の面 {face_number} のキャリアが未対応です")),
                }
            }
            SourceSurface::Spline {
                u_knots,
                v_knots,
                points,
            } => {
                let v_count = points.first().map_or(0, Vec::len);
                match surface_degrees(u_knots, v_knots, points.len(), v_count) {
                    Some((1, 1)) => caps.push(polynomial_cap_surface(
                        face_number,
                        u_knots,
                        v_knots,
                        points,
                        face.forward,
                    )?),
                    _ => return Err(format!("円柱の面 {face_number} のキャリアが未対応です")),
                }
            }
            SourceSurface::PlaneThrough {
                origin,
                u_point,
                v_point,
            } => {
                let u_axis = sub(*u_point, *origin);
                let v_axis = sub(*v_point, *origin);
                caps.push(cap_surface(
                    face_number,
                    *origin,
                    u_axis,
                    v_axis,
                    face.forward,
                    None,
                )?);
            }
            SourceSurface::Plane {
                origin,
                u_axis,
                v_axis,
            } => caps.push(cap_surface(
                face_number,
                *origin,
                *u_axis,
                *v_axis,
                face.forward,
                None,
            )?),
            _ => return Err(format!("円柱の面 {face_number} のキャリアが未対応です")),
        }
    }
    Ok((sides, caps))
}

fn surface_degrees(
    u_knots: &[f64],
    v_knots: &[f64],
    u_count: usize,
    v_count: usize,
) -> Option<(usize, usize)> {
    if u_count == 0 || v_count == 0 {
        return None;
    }
    Some((
        u_knots.len().checked_sub(u_count + 1)?,
        v_knots.len().checked_sub(v_count + 1)?,
    ))
}

fn degree_one_knots(knots: &[f64], count: usize) -> bool {
    if knots.len() != count + 2
        || knots.iter().any(|knot| !knot.is_finite())
        || knots.windows(2).any(|pair| pair[0] > pair[1])
    {
        return false;
    }
    knots[0] == knots[1] && knots[count] == knots[count + 1] && knots[1] < knots[count]
}

fn cap_patch_surface(
    face: usize,
    u_knots: &[f64],
    v_knots: &[f64],
    grid: &[Vec<[f64; 3]>],
    forward: bool,
) -> Result<CapSurface, String> {
    let u_count = grid.len();
    let v_count = grid.first().map_or(0, Vec::len);
    if u_count != 2 || v_count != 2 || grid.iter().any(|row| row.len() != v_count) {
        return Err(format!(
            "円柱のキャップ面 {face} の次数 1 パッチが 2×2 の制御格子ではありません"
        ));
    }
    if surface_degrees(u_knots, v_knots, u_count, v_count) != Some((1, 1))
        || !degree_one_knots(u_knots, u_count)
        || !degree_one_knots(v_knots, v_count)
    {
        return Err(format!(
            "円柱のキャップ面 {face} のノットが次数 1 パッチと一致しません"
        ));
    }
    if grid
        .iter()
        .flatten()
        .any(|point| !point.iter().all(|value| value.is_finite()))
    {
        return Err(format!(
            "円柱のキャップ面 {face} の制御点が有限ではありません"
        ));
    }
    let origin = grid[0][0];
    let u_vector = sub(grid[1][0], origin);
    let v_vector = sub(grid[0][1], origin);
    let normal = unit(cross(u_vector, v_vector))
        .ok_or_else(|| format!("円柱のキャップ面 {face} の次数 1 パッチが退化しています"))?;
    let mut extent = 0.0_f64;
    let mut magnitude = 0.0_f64;
    for point in grid.iter().flatten() {
        extent = extent.max(length(sub(*point, origin)));
        magnitude = magnitude.max(
            point
                .iter()
                .fold(0.0_f64, |value, component| value.max(component.abs())),
        );
    }
    if !(extent.is_finite() && magnitude.is_finite()) {
        return Err(format!(
            "円柱のキャップ面 {face} の範囲が有限ではありません"
        ));
    }
    let local_tol =
        1.0e-9 * extent.max(f64::MIN_POSITIVE) + 64.0 * f64::EPSILON * magnitude.max(extent);
    if length(u_vector) <= local_tol || length(v_vector) <= local_tol {
        return Err(format!(
            "円柱のキャップ面 {face} の次数 1 パッチが退化しています"
        ));
    }
    let closure = sub(sub(grid[1][1], grid[1][0]), sub(grid[0][1], grid[0][0]));
    if length(closure) > local_tol {
        return Err(format!(
            "円柱のキャップ面 {face} の次数 1 パッチが折れた平面アフィン矩形ではありません"
        ));
    }
    if grid
        .iter()
        .flatten()
        .any(|point| dot(sub(*point, origin), normal).abs() > local_tol)
    {
        return Err(format!(
            "円柱のキャップ面 {face} の次数 1 パッチが平面上にありません"
        ));
    }
    cap_surface(
        face,
        origin,
        u_vector,
        v_vector,
        forward,
        Some(CapCarrierExtents {
            origin,
            u_vector,
            v_vector,
        }),
    )
}

fn rational_cap_surface(
    face: usize,
    u_knots: &[f64],
    v_knots: &[f64],
    homogeneous: &[Vec<[f64; 4]>],
    forward: bool,
) -> Result<CapSurface, String> {
    let u_count = homogeneous.len();
    let v_count = homogeneous.first().map_or(0, Vec::len);
    if u_count != 2 || v_count != 2 || homogeneous.iter().any(|row| row.len() != v_count) {
        return Err(format!(
            "円柱のキャップ面 {face} の次数 1 有理パッチが 2×2 の制御格子ではありません"
        ));
    }
    let mut grid = Vec::with_capacity(u_count);
    let mut common_weight = None;
    for row in homogeneous {
        let mut points = Vec::with_capacity(v_count);
        for value in row {
            if !value.iter().all(|component| component.is_finite()) {
                return Err(format!(
                    "円柱のキャップ面 {face} の有理制御点が有限ではありません"
                ));
            }
            let weight = value[3];
            if !(weight.is_finite() && weight > 0.0) {
                return Err(format!(
                    "円柱のキャップ面 {face} の有理重みが正の有限値ではありません"
                ));
            }
            if let Some(expected) = common_weight {
                if weight != expected {
                    return Err(format!(
                        "円柱のキャップ面 {face} の有理パッチの重みが均一ではありません"
                    ));
                }
            } else {
                common_weight = Some(weight);
            }
            points.push(dehomogenize(*value, "キャップの制御点")?);
        }
        grid.push(points);
    }
    cap_patch_surface(face, u_knots, v_knots, &grid, forward)
}

fn polynomial_cap_surface(
    face: usize,
    u_knots: &[f64],
    v_knots: &[f64],
    points: &[Vec<[f64; 3]>],
    forward: bool,
) -> Result<CapSurface, String> {
    let u_count = points.len();
    let v_count = points.first().map_or(0, Vec::len);
    if u_count != 2 || v_count != 2 || points.iter().any(|row| row.len() != v_count) {
        return Err(format!(
            "円柱のキャップ面 {face} の次数 1 パッチが 2×2 の制御格子ではありません"
        ));
    }
    cap_patch_surface(face, u_knots, v_knots, points, forward)
}

fn side_surface(
    face: usize,
    u_knots: &[f64],
    v_knots: &[f64],
    homogeneous: &[Vec<[f64; 4]>],
) -> Result<SideSurface, String> {
    if homogeneous.len() < 5 || homogeneous.iter().any(|row| row.len() != 2) {
        return Err(format!("側面 {face} の制御格子が未対応です"));
    }
    let degree = u_knots
        .len()
        .checked_sub(homogeneous.len() + 1)
        .ok_or_else(|| format!("側面 {face} の U 次数が求まりません"))?;
    if degree != 2 {
        return Err(format!("側面 {face} の U 次数が未対応です（{degree}）"));
    }
    if v_knots.len() != 4 {
        return Err(format!("側面 {face} の V ノット数が未対応です"));
    }
    if !(v_knots[0] == v_knots[1] && v_knots[2] == v_knots[3] && v_knots[1] < v_knots[2]) {
        return Err(format!("側面 {face} の V ノットが未対応です"));
    }
    for row in homogeneous {
        for value in row {
            if !(value.iter().all(|value| value.is_finite()) && value[3] > 0.0) {
                return Err(format!("側面 {face} の有理制御点が不正です"));
            }
        }
    }
    let bezier = bezier_spans(u_knots, homogeneous)
        .map_err(|error| format!("側面 {face} の U ノットを分割できません: {error}"))?;
    if !matches!(bezier.len(), 2 | 4) {
        return Err(format!(
            "側面 {face} の U スパン数が未対応です（{}）",
            bezier.len()
        ));
    }
    Ok(SideSurface {
        face,
        u_knots: u_knots.to_vec(),
        v_knots: v_knots.to_vec(),
        homogeneous: homogeneous.to_vec(),
        spans: bezier.len(),
        bezier,
        v_domain: [v_knots[1], v_knots[2]],
        cap_for_v: [usize::MAX; 2],
    })
}

/// Extract the Bezier spans of a degree-2 homogeneous B-spline row.
///
/// Every existing simple interior knot is raised once (degree - multiplicity) so that each
/// span becomes a quadratic Bezier segment. The caller keeps the original control net and knot
/// vector for the exported surface; the returned spans are temporary and carry the actual U
/// interval of each span.
fn bezier_spans(knots: &[f64], homogeneous: &[Vec<[f64; 4]>]) -> Result<Vec<BezierSpan>, String> {
    let poles = homogeneous.len();
    if poles < 3 {
        return Err("制御点が少なすぎます".into());
    }
    let degree = knots
        .len()
        .checked_sub(poles + 1)
        .ok_or_else(|| "次数が求まりません".to_string())?;
    if degree != 2 {
        return Err(format!("次数 {degree} は未対応です"));
    }
    let v_count = homogeneous.first().map_or(0, Vec::len);
    if v_count == 0 || homogeneous.iter().any(|row| row.len() != v_count) {
        return Err("制御格子の列数が揃っていません".into());
    }
    if knots.iter().any(|k| !k.is_finite()) || knots.windows(2).any(|pair| pair[0] > pair[1]) {
        return Err("ノットが有限の非減少列ではありません".into());
    }
    let p = 2usize;
    let start = knots[p];
    let end = knots[poles];
    if start >= end {
        return Err("定義域が不正です".into());
    }
    if knots[..=p].iter().any(|k| *k != start) || knots[poles..].iter().any(|k| *k != end) {
        return Err("クランプされていません".into());
    }

    let mut interior = Vec::new();
    let mut i = p + 1;
    while i < poles {
        let knot = knots[i];
        if knot <= start || knot >= end {
            return Err("定義域内に不正な内部ノットがあります".into());
        }
        let mut next = i + 1;
        while next < poles && knots[next] == knot {
            next += 1;
        }
        let multiplicity = next - i;
        if multiplicity > 2 {
            return Err("内部ノットの重複が多すぎます".into());
        }
        interior.push((knot, multiplicity));
        i = next;
    }

    let mut knots = knots.to_vec();
    let mut rows = homogeneous.to_vec();
    for (knot, multiplicity) in interior {
        if multiplicity == 1 {
            insert_homogeneous_knot(&mut knots, &mut rows, knot)?;
        }
    }

    let mut bounds = Vec::new();
    bounds.push(start);
    let mut i = p + 1;
    while i < rows.len() {
        let knot = knots[i];
        if knot > *bounds.last().expect("start") && knot < end {
            bounds.push(knot);
        }
        i += 1;
    }
    bounds.push(end);
    if rows.len() != 2 * (bounds.len() - 1) + 1 {
        return Err("分割後の制御点数が不一致です".into());
    }

    let mut spans = Vec::with_capacity(bounds.len() - 1);
    for span in 0..bounds.len() - 1 {
        let mut controls = Vec::with_capacity(v_count);
        for v in 0..v_count {
            let base = 2 * span;
            let c0 = rows
                .get(base)
                .and_then(|row| row.get(v))
                .copied()
                .ok_or_else(|| "分割制御点がありません".to_string())?;
            let c1 = rows
                .get(base + 1)
                .and_then(|row| row.get(v))
                .copied()
                .ok_or_else(|| "分割制御点がありません".to_string())?;
            let c2 = rows
                .get(base + 2)
                .and_then(|row| row.get(v))
                .copied()
                .ok_or_else(|| "分割制御点がありません".to_string())?;
            controls.push([c0, c1, c2]);
        }
        spans.push(BezierSpan {
            u0: bounds[span],
            u1: bounds[span + 1],
            controls,
        });
    }
    Ok(spans)
}

/// Insert one copy of an existing simple interior knot into every V row.
fn insert_homogeneous_knot(
    knots: &mut Vec<f64>,
    rows: &mut Vec<Vec<[f64; 4]>>,
    knot: f64,
) -> Result<(), String> {
    let poles = rows.len();
    if poles < 3 || knots.len() != poles + 3 {
        return Err("ノット挿入の次数が不正です".into());
    }
    let mut k = None;
    for (index, value) in knots.iter().enumerate() {
        if *value <= knot {
            k = Some(index);
        }
    }
    let k = k.ok_or_else(|| "挿入位置がありません".to_string())?;
    let s = knots.iter().filter(|value| **value == knot).count();
    if s != 1 {
        return Err("挿入対象の内部ノットが単純ではありません".into());
    }
    if k < 2 || (k - 1 + 2) >= knots.len() {
        return Err("挿入位置が範囲外です".into());
    }
    let v_count = rows.first().map_or(0, Vec::len);
    let mut inserted = Vec::with_capacity(poles + 1);
    for row in rows.iter().take(k - 1) {
        inserted.push(row.clone());
    }
    let mix = k - 1;
    let denominator = knots[mix + 2] - knots[mix];
    if denominator <= 0.0 {
        return Err("ノット挿入の分母が正ではありません".into());
    }
    let weight = (knot - knots[mix]) / denominator;
    let mut row = Vec::with_capacity(v_count);
    for v in 0..v_count {
        row.push(lerp_homogeneous(rows[mix][v], rows[mix - 1][v], weight));
    }
    inserted.push(row);
    for row in rows.iter().skip(mix) {
        inserted.push(row.clone());
    }
    if inserted.len() != poles + 1 {
        return Err("ノット挿入後の制御点数が不正です".into());
    }
    let position = knots
        .iter()
        .position(|value| *value > knot)
        .unwrap_or(knots.len());
    knots.insert(position, knot);
    *rows = inserted;
    Ok(())
}

fn lerp_homogeneous(a: [f64; 4], b: [f64; 4], t: f64) -> [f64; 4] {
    let s = 1.0 - t;
    [
        a[0] * t + b[0] * s,
        a[1] * t + b[1] * s,
        a[2] * t + b[2] * s,
        a[3] * t + b[3] * s,
    ]
}

fn cap_surface(
    face: usize,
    origin: [f64; 3],
    u_axis: [f64; 3],
    v_axis: [f64; 3],
    forward: bool,
    extents: Option<CapCarrierExtents>,
) -> Result<CapSurface, String> {
    let normal = cross(u_axis, v_axis);
    let normal = unit(normal).ok_or_else(|| format!("キャップ {face} の法線がありません"))?;
    let x_axis = unit(u_axis).ok_or_else(|| format!("キャップ {face} の U 軸がありません"))?;
    let y_axis = cross(normal, x_axis);
    let y_axis = unit(y_axis).ok_or_else(|| format!("キャップ {face} の V 軸がありません"))?;
    Ok(CapSurface {
        face,
        origin,
        x_axis,
        y_axis,
        normal,
        forward,
        extents,
    })
}

fn prove_cylinder(
    sides: &[SideSurface],
    caps: &[CapSurface],
    tol: f64,
) -> Result<CylinderProof, String> {
    if sides.is_empty() || caps.len() != 2 {
        return Err("円柱の側面またはキャップ数が未対応です".into());
    }
    let first_side = &sides[0];
    let mut axis = None;
    let mut height = 0.0;
    for column in &first_side.homogeneous {
        let p0 = dehomogenize(column[0], "側面の制御点")?;
        let p1 = dehomogenize(column[1], "側面の制御点")?;
        let rail = sub(p1, p0);
        let rail_length = length(rail);
        if rail_length > tol {
            height = rail_length;
            axis = unit(rail);
            break;
        }
    }
    let axis = axis.ok_or_else(|| "円柱の軸方向を決められません".to_string())?;
    for side in sides {
        for column in &side.homogeneous {
            let p0 = dehomogenize(column[0], "側面の制御点")?;
            let p1 = dehomogenize(column[1], "側面の制御点")?;
            let rail = sub(p1, p0);
            if (length(rail) - height).abs() > tol || length(sub(rail, mul(axis, height))) > tol {
                return Err(format!(
                    "側面 {} の V 方向が共通軸の直線ではありません",
                    side.face + 1
                ));
            }
        }
    }

    let mut row_arcs: Vec<[ArcProof; 2]> = Vec::with_capacity(sides.len());
    let mut span_sweeps = Vec::with_capacity(sides.len());
    let mut common_radius: Option<f64> = None;
    for side in sides {
        let mut rows = Vec::with_capacity(2);
        let mut sweeps = Vec::with_capacity(side.spans);
        for v in 0..2 {
            let mut arcs = Vec::with_capacity(side.spans);
            for span in 0..side.spans {
                let control = side.row_control(span, v);
                let arc = circular_span(&control, tol).map_err(|error| {
                    format!(
                        "側面 {} の V={v} スパン {span} が円弧ではありません: {error}",
                        side.face + 1
                    )
                })?;
                arcs.push(arc);
            }
            let first = arcs[0];
            let angular = angular_tolerance(first.radius, tol)?;
            for (span, arc) in arcs.iter().enumerate().skip(1) {
                if (arc.radius - first.radius).abs() > tol
                    || length(sub(arc.center, first.center)) > tol
                    || dot(arc.normal, first.normal) <= 0.0
                    || length(cross(arc.normal, first.normal)) > angular
                {
                    return Err(format!(
                        "側面 {} の V={v} スパン {span} が同じ円弧ではありません",
                        side.face + 1
                    ));
                }
            }
            if let Some(radius) = common_radius {
                if (first.radius - radius).abs() > tol {
                    return Err("円柱の側面で半径が一致しません".into());
                }
            } else {
                common_radius = Some(first.radius);
            }
            if v == 0 {
                sweeps = arcs.iter().map(|arc| arc.sweep).collect();
            } else {
                for (span, arc) in arcs.iter().enumerate() {
                    if (arc.sweep - sweeps[span]).abs() > angular {
                        return Err(format!(
                            "側面 {} の V 方向でスパン角度が一致しません",
                            side.face + 1
                        ));
                    }
                }
            }
            rows.push(first);
        }
        let expected_total = if sides.len() == 1 {
            std::f64::consts::TAU
        } else {
            std::f64::consts::PI
        };
        let [bottom, top] = [rows[0], rows[1]];
        let total: f64 = sweeps.iter().sum();
        let angular = angular_tolerance(bottom.radius, tol)?;
        if (total - expected_total).abs() > angular {
            return Err(format!(
                "側面 {} の U スパン角度の合計が円柱の側面と一致しません",
                side.face + 1
            ));
        }
        if length(sub(sub(top.center, bottom.center), mul(axis, height))) > tol {
            return Err(format!(
                "側面 {} の上下円弧が共通軸の高さと一致しません",
                side.face + 1
            ));
        }
        span_sweeps.push(sweeps);
        row_arcs.push([bottom, top]);
    }
    let radius = common_radius.ok_or_else(|| "円柱の半径を決められません".to_string())?;
    let angular = angular_tolerance(radius, tol)?;
    let axis_origin = row_arcs[0][0].center;
    for rows in &row_arcs {
        for arc in rows {
            let delta = sub(arc.center, axis_origin);
            let axial = dot(delta, axis);
            if length(sub(delta, mul(axis, axial))) > tol
                || length(cross(arc.normal, axis)) > angular
            {
                return Err("円柱の側面円弧が共通軸上にありません".into());
            }
        }
    }

    let mut offsets = Vec::with_capacity(caps.len());
    let mut effective_normals = Vec::with_capacity(caps.len());
    for cap in caps {
        let effective = if cap.forward {
            cap.normal
        } else {
            mul(cap.normal, -1.0)
        };
        if length(cross(effective, axis)) > angular {
            return Err(format!(
                "円柱のキャップ面 {} の有効な法線が円柱軸に平行ではありません",
                cap.face + 1
            ));
        }
        let offset = dot(sub(cap.origin, axis_origin), axis);
        // Opposite normals alone also admit two inward-facing caps.
        let axial = dot(effective, axis);
        if !((offset.abs() <= tol && axial < 0.0)
            || ((offset - height).abs() <= tol && axial > 0.0))
        {
            return Err(format!(
                "円柱のキャップ面 {} が外向きではありません",
                cap.face + 1
            ));
        }
        effective_normals.push(effective);
        offsets.push(offset);
    }
    if dot(effective_normals[0], effective_normals[1]) >= 0.0
        || length(cross(effective_normals[0], effective_normals[1])) > angular
    {
        return Err("円柱の 2 枚のキャップの有効な向きが逆ではありません".into());
    }
    offsets.sort_by(|a, b| a.total_cmp(b));
    if offsets.len() != 2
        || offsets[0].abs() > tol
        || (offsets[1] - height).abs() > tol
        || offsets[1] - offsets[0] <= tol
    {
        return Err("円柱の 2 枚のキャップが平行で異なる位置にありません".into());
    }

    Ok(CylinderProof {
        axis,
        height,
        row_arcs,
        span_sweeps,
    })
}

fn circular_span(control: &[[f64; 4]; 3], tol: f64) -> Result<ArcProof, String> {
    if !(tol.is_finite() && tol >= 0.0) {
        return Err("円弧の許容差が有限ではありません".into());
    }
    let a = dehomogenize(control[0], "円弧の制御点")?;
    let b = dehomogenize(control[1], "円弧の制御点")?;
    let c = dehomogenize(control[2], "円弧の制御点")?;
    let (alpha, beta, gamma) = (control[0][3], control[1][3], control[2][3]);
    let ba = sub(a, b);
    let bc = sub(c, b);
    if !is_finite_vec(ba) || !is_finite_vec(bc) {
        return Err("円弧の制御点の差が有限ではありません".into());
    }
    let la = length(ba);
    let lc = length(bc);
    if !(la.is_finite() && lc.is_finite()) {
        return Err("円弧の接線長が有限ではありません".into());
    }
    if la <= tol || lc <= tol || (la - lc).abs() > tol {
        return Err("接線長が等しい円弧ではありません".into());
    }
    let ua = mul(ba, 1.0 / la);
    let uc = mul(bc, 1.0 / lc);
    if !is_finite_vec(ua) || !is_finite_vec(uc) {
        return Err("円弧の接線方向が有限ではありません".into());
    }
    // `cos_angle` is the angle at the tangent intersection B; the arc angle is
    // pi minus that angle, so cos(theta/2) = sqrt((1 - cos_angle) / 2).
    let cos_angle = dot(ua, uc).clamp(-1.0, 1.0);
    if !cos_angle.is_finite() {
        return Err("円弧の角度が有限ではありません".into());
    }
    if 1.0 - cos_angle <= 1.0e-12 {
        return Err("180 度以上の円弧は未対応です".into());
    }
    let cos_half = ((1.0 - cos_angle) * 0.5).sqrt();
    let sin_half = ((1.0 + cos_angle) * 0.5).sqrt();
    if !(cos_half.is_finite() && sin_half.is_finite() && cos_half > 0.0 && sin_half > 0.0) {
        return Err("円弧の角度が退化しています".into());
    }
    let t = (la + lc) * 0.5;
    if !(t.is_finite() && t > 0.0) {
        return Err("円弧の接線長が有限ではありません".into());
    }
    let radius = t * cos_half / sin_half;
    if !(radius.is_finite() && radius > tol) {
        return Err("円弧の半径が制御点と一致しません".into());
    }
    let spatial_slack = tol / radius;
    let tangent_spatial = tol / la.min(lc);
    if !(spatial_slack.is_finite()
        && spatial_slack >= 0.0
        && spatial_slack <= MAX_ARC_SPATIAL_SLACK
        && tangent_spatial.is_finite()
        && tangent_spatial >= 0.0
        && tangent_spatial <= MAX_TANGENT_SPATIAL_SLACK)
    {
        return Err("円弧の角度判定に必要な精度がありません".into());
    }
    let max_weight = alpha.max(beta).max(gamma);
    if !(max_weight.is_finite() && max_weight > 0.0) {
        return Err("有理重みの円弧条件が有限ではありません".into());
    }
    let alpha_normalized = alpha / max_weight;
    let beta_normalized = beta / max_weight;
    let gamma_normalized = gamma / max_weight;
    let lhs = beta_normalized * beta_normalized;
    let rhs = alpha_normalized * gamma_normalized * cos_half * cos_half;
    if !(lhs.is_finite() && rhs.is_finite() && lhs > 0.0 && rhs > 0.0) {
        return Err("有理重みの円弧条件が未確定またはアンダーフローしました".into());
    }
    let scale = lhs.abs().max(rhs.abs()).max(f64::MIN_POSITIVE);
    let coordinate_scale = a
        .iter()
        .chain(b.iter())
        .chain(c.iter())
        .fold(0.0_f64, |value, component| value.max(component.abs()));
    let coordinate_rounding = WEIGHT_ROUNDING_ULP_BUDGET * f64::EPSILON * coordinate_scale;
    let relative_rounding = coordinate_rounding * (1.0 / la + 1.0 / lc);
    let rounding_slack = WEIGHT_ROUNDING_FACTOR * relative_rounding;
    let weight_slack = WEIGHT_RELATIVE_TOLERANCE
        + rounding_slack
            .min(spatial_slack)
            .min(MAX_WEIGHT_ROUNDING_SLACK);
    if !(coordinate_scale.is_finite()
        && coordinate_rounding.is_finite()
        && coordinate_rounding >= 0.0
        && relative_rounding.is_finite()
        && relative_rounding >= 0.0
        && rounding_slack.is_finite()
        && weight_slack.is_finite()
        && weight_slack >= WEIGHT_RELATIVE_TOLERANCE)
    {
        return Err("有理重みの許容差を計算できません".into());
    }
    if (lhs - rhs).abs() > weight_slack * scale {
        return Err("有理重みが円弧の条件を満たしません".into());
    }
    let bisector = unit(add(ua, uc)).ok_or_else(|| "円弧の中心方向がありません".to_string())?;
    let center_distance = radius / cos_half;
    if !center_distance.is_finite() {
        return Err("円弧の中心距離が有限ではありません".into());
    }
    let center = add(b, mul(bisector, center_distance));
    if !is_finite_vec(center) {
        return Err("円弧の中心が有限ではありません".into());
    }
    let normal = unit(cross(ba, bc)).ok_or_else(|| "円弧の平面がありません".to_string())?;
    let oa = sub(a, center);
    let oc = sub(c, center);
    if !is_finite_vec(oa) || !is_finite_vec(oc) {
        return Err("円弧の端点と中心の差が有限ではありません".into());
    }
    let oa_length = length(oa);
    let oc_length = length(oc);
    let cross_length = length(cross(oa, oc));
    let dot_value = dot(oa, oc);
    if !(oa_length.is_finite()
        && oc_length.is_finite()
        && cross_length.is_finite()
        && dot_value.is_finite())
    {
        return Err("円弧の角度が有限ではありません".into());
    }
    let sweep = cross_length.atan2(dot_value);
    if !(sweep.is_finite() && sweep > 0.0) {
        return Err("円弧の角度が退化しています".into());
    }
    if (oa_length - radius).abs() > tol || (oc_length - radius).abs() > tol {
        return Err("円弧の半径が制御点と一致しません".into());
    }
    Ok(ArcProof {
        center,
        radius,
        normal,
        sweep,
    })
}

fn rim_curve_matches_row(
    side: &SideSurface,
    v: usize,
    curve: &SourceCurve,
    proof: &CylinderProof,
    side_number: usize,
    tol: f64,
) -> Result<Option<bool>, String> {
    match curve {
        SourceCurve::RationalSpline { knots, homogeneous } => {
            let degree = knots
                .len()
                .checked_sub(homogeneous.len() + 1)
                .ok_or_else(|| "リム曲線の次数が求まりません".to_string())?;
            if degree != 2 {
                return Err("リム曲線が側面境界と同じ有理二次曲線ではありません".into());
            }
            let source_spans = curve_spans(knots, homogeneous)
                .map_err(|error| format!("リム曲線のノットを分割できません: {error}"))?;
            if source_spans.len() != side.spans {
                return Ok(None);
            }
            let source_breaks = normalized_breaks(knots, homogeneous.len())?;
            let side_breaks = normalized_breaks(&side.u_knots, side.homogeneous.len())?;
            for reversed in [false, true] {
                if !break_layout_matches(&source_breaks, &side_breaks, reversed) {
                    continue;
                }
                let mut matches = true;
                for (span, source_span) in source_spans.iter().enumerate() {
                    let side_span = if reversed {
                        side.spans - 1 - span
                    } else {
                        span
                    };
                    let mut control = side.row_control(side_span, v);
                    if reversed {
                        control.reverse();
                    }
                    if !same_rational_triple(&source_span.controls[0], &control, tol)? {
                        matches = false;
                        break;
                    }
                }
                if matches {
                    return Ok(Some(!reversed));
                }
            }
            Err("リム曲線のノット構成が側面境界と一致しません".into())
        }
        SourceCurve::CircleArc {
            frame,
            radius,
            angle,
        } => {
            let arc = proof.row_arcs[side_number][v];
            if (*radius - arc.radius).abs() > tol || !near(frame.origin, arc.center, tol) {
                return Ok(None);
            }
            let frame_normal = unit(cross(frame.x_axis, frame.y_axis))
                .ok_or_else(|| "リム円弧の平面がありません".to_string())?;
            let unit_axes = (dot(frame.x_axis, frame.x_axis) - 1.0).abs() <= tol
                && (dot(frame.y_axis, frame.y_axis) - 1.0).abs() <= tol
                && dot(frame.x_axis, frame.y_axis).abs() <= tol;
            let total: f64 = proof.span_sweeps[side_number].iter().sum();
            let angular = angular_tolerance(arc.radius, tol)?;
            if !unit_axes
                || length(cross(frame_normal, arc.normal)) > angular
                || length(cross(frame_normal, proof.axis)) > angular
                || ((angle[1] - angle[0]).abs() - total).abs() > angular
            {
                return Ok(None);
            }
            let start = add(
                frame.origin,
                add(
                    mul(frame.x_axis, *radius * angle[0].cos()),
                    mul(frame.y_axis, *radius * angle[0].sin()),
                ),
            );
            let end = add(
                frame.origin,
                add(
                    mul(frame.x_axis, *radius * angle[1].cos()),
                    mul(frame.y_axis, *radius * angle[1].sin()),
                ),
            );
            let [first, last] = side.row_boundary_points(v)?;
            if near(start, first, tol) && near(end, last, tol) {
                Ok(Some(true))
            } else if near(start, last, tol) && near(end, first, tol) {
                Ok(Some(false))
            } else {
                Ok(None)
            }
        }
        _ => Err("リム曲線の種類が構造的円柱の境界として未対応です".into()),
    }
}

/// Exact seam carrier: an analytic line, or the writer's full-domain degree-1
/// two-pole polynomial record `[0, 0, 1, 1]`. Any other polynomial spline is a
/// malformed seam candidate, while non-seam carriers return `None`.
fn seam_line_endpoints(curve: &SourceCurve) -> Result<Option<CurveEndpoints>, String> {
    match curve {
        SourceCurve::Line { start, end } => {
            if !is_finite_vec(*start) || !is_finite_vec(*end) {
                return Err("シーム直線の端点が有限ではありません".into());
            }
            Ok(Some(CurveEndpoints {
                start: *start,
                end: *end,
            }))
        }
        SourceCurve::Spline { knots, points } => {
            let full_domain = [0.0_f64, 0.0, 1.0, 1.0];
            if points.len() != 2
                || knots.as_slice() != full_domain.as_slice()
                || !points.iter().all(|point| is_finite_vec(*point))
            {
                return Err(
                    "シームの多項式 B-spline が 2 制御点・次数 1・フルドメイン [0,1] の直線ではありません"
                        .into(),
                );
            }
            Ok(Some(CurveEndpoints {
                start: points[0],
                end: points[1],
            }))
        }
        _ => Ok(None),
    }
}

fn validated_seam_line(
    number: usize,
    curve: &SourceCurve,
    edge_vertices: [u32; 2],
    vertices: &[[f64; 3]],
    axis: [f64; 3],
    height: f64,
    tol: f64,
) -> Result<Option<CurveEndpoints>, String> {
    let Some(endpoints) = seam_line_endpoints(curve)? else {
        return Ok(None);
    };
    let a = *vertices
        .get(edge_vertices[0] as usize)
        .ok_or_else(|| "円柱のシーム始点が見つかりません".to_string())?;
    let b = *vertices
        .get(edge_vertices[1] as usize)
        .ok_or_else(|| "円柱のシーム終点が見つかりません".to_string())?;
    if !near(endpoints.start, a, tol) || !near(endpoints.end, b, tol) {
        return Err(format!(
            "シーム稜線 {number} の端点が頂点と向きを一致させていません"
        ));
    }
    let rail = sub(b, a);
    if length(rail) <= tol
        || (length(sub(rail, mul(axis, height))) > tol
            && length(add(rail, mul(axis, height))) > tol)
    {
        return Err(format!(
            "シーム稜線 {number} が円柱の軸方向の直線ではありません"
        ));
    }
    Ok(Some(CurveEndpoints { start: a, end: b }))
}

fn rim_curve_endpoints(curve: &SourceCurve) -> Result<Option<CurveEndpoints>, String> {
    match curve {
        SourceCurve::RationalSpline { homogeneous, .. } => {
            let first = homogeneous
                .first()
                .ok_or_else(|| "リム曲線の制御点がありません".to_string())?;
            let last = homogeneous
                .last()
                .ok_or_else(|| "リム曲線の制御点がありません".to_string())?;
            Ok(Some(CurveEndpoints {
                start: dehomogenize(*first, "リム曲線の制御点")?,
                end: dehomogenize(*last, "リム曲線の制御点")?,
            }))
        }
        SourceCurve::Spline { points, .. } => {
            let first = points
                .first()
                .ok_or_else(|| "リム曲線の制御点がありません".to_string())?;
            let last = points
                .last()
                .ok_or_else(|| "リム曲線の制御点がありません".to_string())?;
            Ok(Some(CurveEndpoints {
                start: *first,
                end: *last,
            }))
        }
        SourceCurve::CircleArc {
            frame,
            radius,
            angle,
        } => {
            let start = add(
                frame.origin,
                add(
                    mul(frame.x_axis, *radius * angle[0].cos()),
                    mul(frame.y_axis, *radius * angle[0].sin()),
                ),
            );
            let end = add(
                frame.origin,
                add(
                    mul(frame.x_axis, *radius * angle[1].cos()),
                    mul(frame.y_axis, *radius * angle[1].sin()),
                ),
            );
            Ok(Some(CurveEndpoints { start, end }))
        }
        _ => Ok(None),
    }
}

fn curve_spans(knots: &[f64], homogeneous: &[[f64; 4]]) -> Result<Vec<BezierSpan>, String> {
    let grid: Vec<Vec<[f64; 4]>> = homogeneous.iter().map(|pole| vec![*pole]).collect();
    bezier_spans(knots, &grid)
}

/// Whether one clamped quadratic Bezier span matches any side span row.
fn rim_span_matches_row(
    side: &SideSurface,
    v: usize,
    curve: &SourceCurve,
    tol: f64,
) -> Result<Option<(usize, bool)>, String> {
    let SourceCurve::RationalSpline { knots, homogeneous } = curve else {
        return Ok(None);
    };
    if homogeneous.len() != 3 {
        return Ok(None);
    }
    let source = curve_spans(knots, homogeneous)
        .map_err(|error| format!("リム曲線のノットを分割できません: {error}"))?;
    let [source_span] = source.as_slice() else {
        return Ok(None);
    };
    let source_control = &source_span.controls[0];
    let mut found = None;
    let mut matches = 0usize;
    for index in 0..side.spans {
        let control = side.row_control(index, v);
        if same_rational_triple(source_control, &control, tol)? {
            found = Some((index, true));
            matches += 1;
        }
        let mut reversed = control;
        reversed.reverse();
        if same_rational_triple(source_control, &reversed, tol)? {
            found = Some((index, false));
            matches += 1;
        }
    }
    if matches > 1 {
        return Err("リム曲線が複数の側面スパンと一致します".into());
    }
    Ok(found)
}

fn same_rational_triple(
    source: &[[f64; 4]],
    side: &[[f64; 4]; 3],
    tol: f64,
) -> Result<bool, String> {
    if source.len() != 3 {
        return Ok(false);
    }
    let mut ratios = Vec::with_capacity(3);
    for (source_value, side_value) in source.iter().zip(side) {
        let source_point = dehomogenize(*source_value, "リムの制御点")?;
        let side_point = dehomogenize(*side_value, "側面の制御点")?;
        if !near(source_point, side_point, tol) {
            return Ok(false);
        }
        let ratio = source_value[3] / side_value[3];
        if !(ratio.is_finite() && ratio > 0.0) {
            return Ok(false);
        }
        ratios.push(ratio);
    }
    let min = ratios.iter().copied().fold(f64::INFINITY, f64::min);
    let max = ratios.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Ok((max - min).abs() <= 1.0e-9 * max.max(1.0))
}

fn normalized_breaks(knots: &[f64], poles: usize) -> Result<Vec<(f64, usize)>, String> {
    let degree = knots
        .len()
        .checked_sub(poles + 1)
        .ok_or_else(|| "次数が求まりません".to_string())?;
    if degree != 2 || poles < 3 {
        return Err("有理二次曲線ではありません".into());
    }
    let p = 2usize;
    if knots.iter().any(|k| !k.is_finite()) || knots.windows(2).any(|pair| pair[0] > pair[1]) {
        return Err("ノットが有限の非減少列ではありません".into());
    }
    let start = knots[p];
    let end = knots[poles];
    if start >= end {
        return Err("定義域が不正です".into());
    }
    if knots[..=p].iter().any(|k| *k != start) || knots[poles..].iter().any(|k| *k != end) {
        return Err("クランプされていません".into());
    }
    let mut breaks = Vec::new();
    let mut i = p + 1;
    while i < poles {
        let knot = knots[i];
        if knot <= start || knot >= end {
            return Err("定義域内に不正な内部ノットがあります".into());
        }
        let mut next = i + 1;
        while next < poles && knots[next] == knot {
            next += 1;
        }
        let multiplicity = next - i;
        if multiplicity > 2 {
            return Err("内部ノットの重複が多すぎます".into());
        }
        breaks.push(((knot - start) / (end - start), multiplicity));
        i = next;
    }
    Ok(breaks)
}

fn break_layout_matches(source: &[(f64, usize)], side: &[(f64, usize)], reversed: bool) -> bool {
    source.len() == side.len()
        && source
            .iter()
            .enumerate()
            .all(|(index, (break_, multiplicity))| {
                let side_index = if reversed {
                    side.len() - 1 - index
                } else {
                    index
                };
                let expected = if reversed {
                    1.0 - side[side_index].0
                } else {
                    side[side_index].0
                };
                (*break_ - expected).abs() <= 1.0e-9 && *multiplicity == side[side_index].1
            })
}

fn curve_lies_on_plane(
    curve: &SourceCurve,
    origin: [f64; 3],
    normal: [f64; 3],
    tol: f64,
) -> Result<bool, String> {
    match curve {
        SourceCurve::RationalSpline { homogeneous, .. } => {
            for value in homogeneous {
                let point = dehomogenize(*value, "リムの制御点")?;
                if dot(sub(point, origin), normal).abs() > tol {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        SourceCurve::Spline { points, .. } => Ok(points
            .iter()
            .all(|point| dot(sub(*point, origin), normal).abs() <= tol)),
        SourceCurve::CircleArc { frame, .. } => Ok(dot(sub(frame.origin, origin), normal).abs()
            <= tol
            && dot(frame.x_axis, normal).abs() <= tol
            && dot(frame.y_axis, normal).abs() <= tol),
        _ => Err("リム曲線の種類がキャップ平面の確認に未対応です".into()),
    }
}

fn cap_carrier_covers_curve(
    cap: &CapSurface,
    curve: &SourceCurve,
    tol: f64,
) -> Result<bool, String> {
    let Some(extents) = cap.extents else {
        return Ok(true);
    };
    match curve {
        SourceCurve::RationalSpline { homogeneous, .. } => {
            for value in homogeneous {
                let point = dehomogenize(*value, "キャップ範囲確認のリム制御点")?;
                if !cap_carrier_covers_point(&extents, point, tol)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        SourceCurve::Spline { points, .. } => {
            for point in points {
                if !is_finite_vec(*point) {
                    return Err("キャップ範囲確認のリム制御点が有限ではありません".into());
                }
                if !cap_carrier_covers_point(&extents, *point, tol)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        _ => Err("有限キャリアのキャップに対するリム曲線の種類が未対応です".into()),
    }
}

fn cap_carrier_covers_point(
    extents: &CapCarrierExtents,
    point: [f64; 3],
    tol: f64,
) -> Result<bool, String> {
    let u_vector = extents.u_vector;
    let v_vector = extents.v_vector;
    let uu = dot(u_vector, u_vector);
    let vv = dot(v_vector, v_vector);
    let uv = dot(u_vector, v_vector);
    let denominator = uu * vv - uv * uv;
    let u_length = length(u_vector);
    let v_length = length(v_vector);
    if !(uu.is_finite()
        && vv.is_finite()
        && uv.is_finite()
        && denominator.is_finite()
        && denominator > 0.0
        && u_length.is_finite()
        && v_length.is_finite()
        && u_length > tol
        && v_length > tol)
    {
        return Err("キャップ面のキャリア矩形が退化しています".into());
    }
    let delta = sub(point, extents.origin);
    let along_u = dot(delta, u_vector);
    let along_v = dot(delta, v_vector);
    let s = (along_u * vv - along_v * uv) / denominator;
    let t = (along_v * uu - along_u * uv) / denominator;
    if !(s.is_finite() && t.is_finite()) {
        return Err("キャップ面のキャリア座標が有限ではありません".into());
    }
    let margin_u = tol / u_length;
    let margin_v = tol / v_length;
    Ok(s >= -margin_u && s <= 1.0 + margin_u && t >= -margin_v && t <= 1.0 + margin_v)
}

fn rational_surface(
    u_knots: &[f64],
    v_knots: &[f64],
    homogeneous: &[Vec<[f64; 4]>],
) -> Result<NurbsSurface, String> {
    let u_degree = u_knots
        .len()
        .checked_sub(homogeneous.len() + 1)
        .ok_or_else(|| "側面の U 次数が求まりません".to_string())?;
    let v_count = homogeneous.first().map_or(0, Vec::len);
    let v_degree = v_knots
        .len()
        .checked_sub(v_count + 1)
        .ok_or_else(|| "側面の V 次数が求まりません".to_string())?;
    if u_degree != 2 || v_degree != 1 {
        return Err(format!("側面の次数が未対応です（{u_degree} × {v_degree}）"));
    }
    let rows = homogeneous
        .iter()
        .map(|row| {
            row.iter()
                .map(|value| {
                    let weight = NonZeroReal::new(value[3])
                        .ok_or_else(|| "側面の有理重みが 0 または非有限です".to_string())?;
                    let point = dehomogenize(*value, "側面の制御点")?;
                    let point = FinitePoint3::new(Point3::new(point[0], point[1], point[2]))
                        .ok_or_else(|| "側面の制御点が有限ではありません".to_string())?;
                    Ok(WeightedPole3 { point, weight })
                })
                .collect::<Result<Vec<_>, String>>()
        })
        .collect::<Result<Vec<_>, String>>()?;
    NurbsSurface::new(
        NurbsSurfaceAxis::new(2, u_knots.to_vec(), false),
        NurbsSurfaceAxis::new(1, v_knots.to_vec(), false),
        NurbsPoleGrid::Rational { rows },
        false,
    )
    .map_err(|error| format!("側面の NURBS を作れませんでした: {error}"))
}

fn dehomogenize(value: [f64; 4], label: &str) -> Result<[f64; 3], String> {
    let w = value[3];
    if !(w.is_finite() && w > 0.0) {
        return Err(format!("{label} の重みが正の有限値ではありません"));
    }
    let point = [value[0] / w, value[1] / w, value[2] / w];
    if !point.iter().all(|value| value.is_finite()) {
        return Err(format!("{label} が有限ではありません"));
    }
    Ok(point)
}

fn angular_tolerance(radius: f64, tol: f64) -> Result<f64, String> {
    if !(radius.is_finite() && radius > 0.0 && tol.is_finite() && tol >= 0.0) {
        return Err("円弧の角度許容差を計算できません".into());
    }
    let angular = tol / radius;
    if !(angular.is_finite() && angular <= 1.0e-6) {
        return Err("円弧の角度判定に必要な精度がありません".into());
    }
    Ok(angular.max(1.0e-9))
}

fn near(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
    dist2(a, b).sqrt() <= tol
}

fn is_finite_vec(value: [f64; 3]) -> bool {
    value.iter().all(|component| component.is_finite())
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    dot(sub(a, b), sub(a, b))
}

fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn tolerance(
    shell: &solidcraft_geom::brep::Shell,
    sides: &[SideSurface],
    local_origin: [f64; 3],
) -> f64 {
    let mut extent = 0.0_f64;
    let mut magnitude = 0.0_f64;
    let mut visit = |point: [f64; 3]| {
        extent = extent.max(length(sub(point, local_origin)));
        magnitude = magnitude.max(
            point
                .iter()
                .fold(0.0_f64, |value, component| value.max(component.abs())),
        );
    };
    for point in &shell.vertices {
        visit(*point);
    }
    for side in sides {
        for row in &side.homogeneous {
            for value in row {
                if let Ok(point) = dehomogenize(*value, "側面の制御点") {
                    visit(point);
                }
            }
        }
    }
    let extent = extent.max(f64::MIN_POSITIVE);
    let roundoff = 32.0 * f64::EPSILON * magnitude.max(extent);
    1.0e-9 * extent + roundoff
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn mul(a: [f64; 3], k: f64) -> [f64; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let length = dot(a, a).sqrt();
    (length.is_finite() && length > 1.0e-12).then(|| mul(a, 1.0 / length))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weighted(point: [f64; 3], weight: f64) -> [f64; 4] {
        [
            point[0] * weight,
            point[1] * weight,
            point[2] * weight,
            weight,
        ]
    }

    fn with_scaled_weight(control: [f64; 4], factor: f64) -> [f64; 4] {
        let point = dehomogenize(control, "テスト制御点").expect("test control weight");
        let weight = control[3] * factor;
        [
            point[0] * weight,
            point[1] * weight,
            point[2] * weight,
            weight,
        ]
    }

    fn assert_arc(proof: ArcProof, radius: f64, expected_sweep: f64) {
        assert!((proof.radius - radius).abs() <= 1.0e-12, "{}", proof.radius);
        assert!(length(proof.center) <= 1.0e-12, "{:?}", proof.center);
        assert!(
            (proof.sweep - expected_sweep).abs() <= 1.0e-12,
            "{} degrees",
            proof.sweep.to_degrees()
        );
        assert!(
            (proof.sweep.to_degrees() - 36.86989764584402).abs() <= 1.0e-12,
            "{} degrees",
            proof.sweep.to_degrees()
        );
    }

    #[test]
    fn non_quarter_unequal_weight_arc_uses_true_center_and_sweep() {
        let radius = 2.5;
        let a = [radius, 0.0, 0.0];
        let b = [radius, radius / 3.0, 0.0];
        let c = [0.8 * radius, 0.6 * radius, 0.0];
        let expected_sweep = 0.6_f64.atan2(0.8_f64);
        let control = [weighted(a, 1.0), weighted(b, 0.75), weighted(c, 0.625)];
        let proof = circular_span(&control, 1.0e-12).expect("non-quarter arc");
        assert_arc(proof, radius, expected_sweep);

        let reversed = [weighted(c, 0.625), weighted(b, 0.75), weighted(a, 1.0)];
        let opposite = circular_span(&reversed, 1.0e-12).expect("reversed arc");
        assert_arc(opposite, radius, expected_sweep);
        assert!(dot(proof.normal, opposite.normal) < -0.999_999);

        let scaled_weights = [weighted(a, 2.0), weighted(b, 1.5), weighted(c, 1.25)];
        let scaled = circular_span(&scaled_weights, 1.0e-12).expect("scaled-weight arc");
        assert_arc(scaled, radius, expected_sweep);
    }

    #[test]
    fn circular_span_rejects_nonfinite_and_degenerate_controls() {
        let radius = 2.5;
        let a = [radius, 0.0, 0.0];
        let b = [radius, radius / 3.0, 0.0];
        let c = [0.8 * radius, 0.6 * radius, 0.0];
        let valid = [weighted(a, 1.0), weighted(b, 0.75), weighted(c, 0.625)];

        let mut nonfinite_weight = valid;
        nonfinite_weight[1][3] = f64::NAN;
        assert!(circular_span(&nonfinite_weight, 1.0e-12).is_err());

        let mut zero_weight = valid;
        zero_weight[1][3] = 0.0;
        assert!(circular_span(&zero_weight, 1.0e-12).is_err());

        let mut nonfinite_point = valid;
        nonfinite_point[1][0] = f64::INFINITY;
        assert!(circular_span(&nonfinite_point, 1.0e-12).is_err());

        let coincident = [weighted(a, 1.0), weighted(a, 1.0), weighted(c, 0.625)];
        assert!(circular_span(&coincident, 1.0e-12).is_err());

        let closed_zero_arc = [weighted(a, 1.0), weighted(b, 0.75), weighted(a, 1.0)];
        assert!(circular_span(&closed_zero_arc, 1.0e-12).is_err());

        let nonfinite_tolerance = circular_span(&valid, f64::NAN);
        assert!(nonfinite_tolerance.is_err());

        assert!(circular_span(&valid, 1.0e-5).is_err());
    }

    #[test]
    fn translated_unequal_weight_arc_and_reverse_use_bounded_rounding_slack() {
        // Direct regression for the far-origin tilted constructor triple: the
        // calibrated dimensionless residual is ~2.18e-10 (cos_angle ~= -0.8000000003836236).
        let translated = [
            [
                999_999.345_705_445_5,
                -999_999.509_279_084_2,
                1_000_000.575_405_612_2,
                1.0,
            ],
            [
                749_999.624_340_637_6,
                -749_999.718_250_586,
                750_000.636_001_688_4,
                0.749_999_999_980_431,
            ],
            [
                624_999.845_445_052_8,
                -624_999.884_076_451_2,
                625_000.594_374_025,
                0.624_999_999_970_646_4,
            ],
        ];
        let tol = 1.0e-8;
        let proof = circular_span(&translated, tol).expect("translated unequal-weight arc");
        assert!((proof.radius - 1.0).abs() <= 1.0e-6);

        let reversed = [translated[2], translated[1], translated[0]];
        let opposite =
            circular_span(&reversed, tol).expect("reversed translated unequal-weight arc");
        assert!(dot(proof.normal, opposite.normal) < -0.999_999);
    }

    #[test]
    fn invalid_weight_perturbation_preserving_positions_is_rejected() {
        let translated = [
            [
                999_999.345_705_445_5,
                -999_999.509_279_084_2,
                1_000_000.575_405_612_2,
                1.0,
            ],
            [
                749_999.624_340_637_6,
                -749_999.718_250_586,
                750_000.636_001_688_4,
                0.749_999_999_980_431,
            ],
            [
                624_999.845_445_052_8,
                -624_999.884_076_451_2,
                625_000.594_374_025,
                0.624_999_999_970_646_4,
            ],
        ];
        let invalid = [
            translated[0],
            with_scaled_weight(translated[1], 1.0 + 1.0e-8),
            translated[2],
        ];
        assert!(circular_span(&invalid, 1.0e-8).is_err());

        let radius = 2.5;
        let origin_valid = [
            weighted([radius, 0.0, 0.0], 1.0),
            weighted([radius, radius / 3.0, 0.0], 0.75),
            weighted([0.8 * radius, 0.6 * radius, 0.0], 0.625),
        ];
        assert!(circular_span(&origin_valid, 1.0e-12).is_ok());
        let origin_invalid = [
            origin_valid[0],
            with_scaled_weight(origin_valid[1], 1.0 + 1.0e-9),
            origin_valid[2],
        ];
        assert!(circular_span(&origin_invalid, 1.0e-12).is_err());
    }

    #[test]
    fn huge_weights_are_normalized_before_the_circularity_condition() {
        let a = [1.0, 0.0, 0.0];
        let b = [1.0, 1.0, 0.0];
        let c = [0.0, 1.0, 0.0];
        let huge = 1.0e155;
        let invalid = [
            weighted(a, huge),
            weighted(b, huge / 2.0),
            weighted(c, huge),
        ];
        assert!(circular_span(&invalid, 1.0e-12).is_err());

        let valid = [
            weighted(a, huge),
            weighted(b, huge / 2.0_f64.sqrt()),
            weighted(c, huge),
        ];
        let proof = circular_span(&valid, 1.0e-12).expect("common-scale huge weights");
        assert!((proof.radius - 1.0).abs() <= 1.0e-12, "{}", proof.radius);
        assert!(length(proof.center) <= 1.0e-12, "{:?}", proof.center);
        assert!(
            (proof.sweep - std::f64::consts::FRAC_PI_2).abs() <= 1.0e-12,
            "{}",
            proof.sweep
        );

        let indeterminate = [weighted(a, huge), weighted(b, 1.0e-300), weighted(c, huge)];
        assert!(circular_span(&indeterminate, 1.0e-12).is_err());
    }

    #[test]
    fn angular_tolerance_is_dimensionless_and_bounded() {
        let floor = angular_tolerance(2.0, 1.0e-9).expect("bounded floor");
        assert!((floor - 1.0e-9).abs() <= 1.0e-18, "{floor}");
        let scaled = angular_tolerance(2.0, 4.0e-9).expect("dimensionless ratio");
        assert!((scaled - 2.0e-9).abs() <= 1.0e-18, "{scaled}");
        assert!(angular_tolerance(1.0, 1.0e-3).is_err());
        assert!(angular_tolerance(0.0, 1.0e-9).is_err());
        assert!(angular_tolerance(1.0, f64::NAN).is_err());
    }

    #[test]
    fn seam_classifier_accepts_only_exact_line_records() {
        let a = [0.0, 0.0, 0.0];
        let b = [0.0, 0.0, 2.0];
        let line = SourceCurve::Line { start: a, end: b };
        assert!(matches!(
            seam_line_endpoints(&line),
            Ok(Some(endpoints)) if endpoints.start == a && endpoints.end == b
        ));
        let polynomial = SourceCurve::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![a, b],
        };
        assert!(matches!(
            seam_line_endpoints(&polynomial),
            Ok(Some(endpoints)) if endpoints.start == a && endpoints.end == b
        ));

        let malformed = [
            SourceCurve::Spline {
                knots: vec![0.0, 0.0, 2.0, 2.0],
                points: vec![a, b],
            },
            SourceCurve::Spline {
                knots: vec![0.0, 1.0, 2.0, 3.0],
                points: vec![a, b],
            },
            SourceCurve::Spline {
                knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                points: vec![a, [1.0, 0.0, 1.0], b],
            },
            SourceCurve::Spline {
                knots: vec![0.0, 0.0, 1.0, 1.0],
                points: vec![a, [f64::NAN, 0.0, 1.0]],
            },
        ];
        for curve in &malformed {
            assert!(seam_line_endpoints(curve).is_err());
        }
        let rational = SourceCurve::RationalSpline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            homogeneous: vec![[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 2.0, 1.0]],
        };
        assert!(matches!(seam_line_endpoints(&rational), Ok(None)));
    }

    #[test]
    fn cap_patch_validation_requires_affine_rectangle_and_extent_coverage() {
        let knots = [0.0_f64, 0.0, 1.0, 1.0];
        let rectangle = vec![
            vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
        ];
        let cap = cap_patch_surface(0, &knots, &knots, &rectangle, true)
            .expect("affine rectangle cap patch");
        assert!(cap.extents.is_some());
        let inside = SourceCurve::RationalSpline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            homogeneous: vec![[0.2, 0.2, 0.0, 1.0], [0.8, 0.8, 0.0, 1.0]],
        };
        assert!(cap_carrier_covers_curve(&cap, &inside, 1.0e-9).expect("coverage"));
        let outside = SourceCurve::RationalSpline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            homogeneous: vec![[1.2, 0.5, 0.0, 1.0], [0.8, 0.8, 0.0, 1.0]],
        };
        assert!(!cap_carrier_covers_curve(&cap, &outside, 1.0e-9).expect("coverage"));
        let unbounded = cap_surface(
            0,
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            true,
            None,
        )
        .expect("unbounded plane");
        assert!(cap_carrier_covers_curve(&unbounded, &outside, 1.0e-9).expect("unbounded"));

        let folded = vec![
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            vec![[1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
        ];
        assert!(cap_patch_surface(0, &knots, &knots, &folded, true).is_err());
        let partial = vec![
            vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 2.0, 0.0]],
            vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 2.0, 0.0]],
        ];
        assert!(cap_patch_surface(0, &knots, &knots, &partial, true).is_err());

        let equal_weights = vec![
            vec![[0.0, 0.0, 0.0, 2.0], [0.0, 2.0, 0.0, 2.0]],
            vec![[2.0, 0.0, 0.0, 2.0], [2.0, 2.0, 0.0, 2.0]],
        ];
        assert!(rational_cap_surface(0, &knots, &knots, &equal_weights, true).is_ok());
        let mut unequal_weights = equal_weights;
        unequal_weights[1][1][3] = 3.0;
        assert!(rational_cap_surface(0, &knots, &knots, &unequal_weights, true).is_err());
    }

    #[test]
    fn seam_validation_checks_endpoint_orientation_and_axis() {
        let a = [0.0, 0.0, 0.0];
        let b = [0.0, 0.0, 2.0];
        let vertices = [a, b];
        let axis = [0.0, 0.0, 1.0];
        let tolerance = 1.0e-9;
        let line = SourceCurve::Line { start: a, end: b };
        assert!(matches!(
            validated_seam_line(0, &line, [0, 1], &vertices, axis, 2.0, tolerance),
            Ok(Some(endpoints)) if endpoints.start == a && endpoints.end == b
        ));
        let reversed = SourceCurve::Line { start: b, end: a };
        assert!(
            validated_seam_line(0, &reversed, [0, 1], &vertices, axis, 2.0, tolerance).is_err()
        );
        let shifted = SourceCurve::Line {
            start: [0.1, 0.0, 0.0],
            end: b,
        };
        assert!(validated_seam_line(0, &shifted, [0, 1], &vertices, axis, 2.0, tolerance).is_err());
        let skew_vertices = [[0.0, 0.0, 0.0], [2.0, 0.0, 2.0]];
        let skew = SourceCurve::Line {
            start: skew_vertices[0],
            end: skew_vertices[1],
        };
        assert!(
            validated_seam_line(0, &skew, [0, 1], &skew_vertices, axis, 2.0, tolerance).is_err()
        );
        let downward_vertices = [b, a];
        let downward = SourceCurve::Line { start: b, end: a };
        assert!(matches!(
            validated_seam_line(
                0,
                &downward,
                [0, 1],
                &downward_vertices,
                axis,
                2.0,
                tolerance
            ),
            Ok(Some(_))
        ));
    }
}
