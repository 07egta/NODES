//! Loading planar B-rep solids and sheets from a `.3dm` archive.
//!
//! The Rhino codec decodes trim curves and exact surface carriers. This reader accepts only a
//! single-shell body whose faces are planes and whose edges lie on straight lines; the exact
//! topology goes to the kernel's planar body builder. Provably planar degree-1 NURBS carriers
//! are read as planes. Curved bodies, unsupported surface carriers, several shells and mesh-only
//! files are refused with Japanese messages; the reader never substitutes a display mesh.

use super::rhino::{decode_3dm_archive, reject_blocks};
use super::{FileReadError, check_import_size, file_read_message, read_bounded_file};
use crate::engine::cancelled;
use crate::kernel_bridge::BrepValue;
use cadmpeg_ir::document::Model;
use cadmpeg_ir::geometry::{
    CurveGeometry, SolvedCurveGeometry, SolvedSurfaceGeometry, Surface, SurfaceGeometry,
    nurbs::NurbsSurface,
};
use cadmpeg_ir::topology::{Body, BodyKind, Coedge, Edge, EdgeCarrier, Point, Sense, Vertex};
use solidcraft_geom::Vec3;
use solidcraft_kernel::{PlanarBodyCoedge, PlanarBodyEdge, PlanarBodyFace, PlanarBodyInput};
use std::collections::HashMap;

/// What one B-rep import read and what it could not read.
#[derive(Debug)]
pub struct BrepScene {
    pub breps: Vec<BrepValue>,
    /// Japanese reasons for bodies that were skipped; those bodies are never meshed instead.
    pub warnings: Vec<String>,
}

/// Reads every planar body in `bytes`. A body that is curved, has several shells, is a wire or
/// carries a placement is skipped with a warning; the caller decides whether any body was read.
pub fn parse_3dm_brep_scene(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<BrepScene, String> {
    check_import_size(bytes.len())?;
    cancelled(cancel)?;
    let ir = decode_3dm_archive(bytes)?;
    cancelled(cancel)?;
    reject_blocks(&ir.model)?;
    if ir.model.bodies.is_empty() {
        return Err(if ir.model.tessellations.is_empty() {
            "3DM に B-rep がありません。平面 B-rep を含む 3DM を選んでください。".into()
        } else {
            "3DM に B-rep がありません。このファイルはメッシュのみです。B-rep 付きで保存し直すか、\
             「ファイルを読み込む」でメッシュとして読み込んでください。"
                .into()
        });
    }

    let model = &ir.model;
    let mut scene = BrepScene {
        breps: Vec::new(),
        warnings: Vec::new(),
    };
    for (number, body) in model.bodies.iter().enumerate() {
        cancelled(cancel)?;
        match planar_input(model, body).and_then(|input| {
            input
                .into_body()
                .map_err(|error| format!("形を作れませんでした（{error}）"))
        }) {
            Ok(body) => {
                cancelled(cancel)?;
                match BrepValue::new(body, cancel) {
                    Ok(brep) => scene.breps.push(brep),
                    Err(error) => scene
                        .warnings
                        .push(format!("3DM: B-rep {} は{error}。", number + 1)),
                }
            }
            Err(reason) => scene.warnings.push(format!(
                "3DM: B-rep {} は{reason}。メッシュには変換しません。",
                number + 1
            )),
        }
    }

    if scene.breps.is_empty() {
        let mut error =
            "3DM に読み込める平面 B-rep がありません。曲面や曲線で囲まれた面、複数シェルは未対応です。"
                .to_string();
        if !scene.warnings.is_empty() {
            error.push(' ');
            error.push_str(&scene.warnings.join(" "));
        }
        return Err(error);
    }
    Ok(scene)
}

/// [`parse_3dm_brep_scene`] when only the accepted bodies are needed.
pub fn parse_3dm_breps(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<Vec<BrepValue>, String> {
    parse_3dm_brep_scene(bytes, cancel).map(|scene| scene.breps)
}

/// Reads a `.3dm` file from disk and returns its planar B-rep bodies.
pub fn read_brep_file(path: &str, cancel: &dyn Fn() -> bool) -> Result<Vec<BrepValue>, String> {
    read_brep_scene_file(path, cancel).map(|scene| scene.breps)
}

/// Same bounded read and decoder, retaining the existing skipped-body notices.
pub(crate) fn read_brep_scene_file(
    path: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<BrepScene, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("「ファイルを選ぶ」から .3dm ファイルを指定してください。".into());
    }
    let path = std::path::Path::new(path);
    if !path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("3dm"))
    {
        return Err("拡張子が .3dm のファイルを指定してください。".into());
    }
    let bytes = read_bounded_file(path, cancel).map_err(|error| {
        // The old path used one `std::fs::read`; keep its "読み込めませんでした" wording when
        // opening fails before any bytes are read.
        if error == FileReadError::Open {
            "3DM ファイルを読み込めませんでした。".to_string()
        } else {
            file_read_message(error, "3DM ファイル")
        }
    })?;
    parse_3dm_brep_scene(&bytes, cancel)
}

/// One shell of exact planar topology, gathered from the decoded model.
fn planar_input(model: &Model, body: &Body) -> Result<PlanarBodyInput, String> {
    match body.kind {
        BodyKind::Solid | BodyKind::Sheet => {}
        BodyKind::Wire => return Err("線のみのボディは平面 B-rep ではありません".into()),
        BodyKind::General => return Err("線と面が混在するボディは未対応です".into()),
    }
    if body.transform.is_some() {
        return Err("配置（インスタンス）付きの B-rep は未対応です".into());
    }
    let [region_id] = body.regions.as_slice() else {
        return Err("シェルが複数ある B-rep は未対応です".into());
    };
    let region = model
        .regions
        .iter()
        .find(|region| region.id == *region_id)
        .ok_or("ボディの領域が見つかりません")?;
    let [shell_id] = region.shells.as_slice() else {
        return Err("シェルが複数ある B-rep は未対応です".into());
    };
    let shell = model
        .shells
        .iter()
        .find(|shell| shell.id == *shell_id)
        .ok_or("ボディのシェルが見つかりません")?;
    let face_ids = shell.faces();
    if face_ids.is_empty() {
        return Err("面のないシェルです".into());
    }
    if !shell.wire_edges().is_empty() || !shell.free_vertices().is_empty() {
        return Err("面のほかに線または点を含むシェルは未対応です".into());
    }

    let mut lookup = Lookup::new(model);
    let mut vertices = Vec::new();
    let mut edges = Vec::new();
    let mut faces = Vec::with_capacity(face_ids.len());
    for face_id in face_ids {
        let face = lookup.face(face_id)?;
        let surface = lookup.surface(&face.surface)?;
        let plane =
            planar_plane(&surface.geometry).ok_or("平面でない面（曲面・NURBS）を含みます")?;
        let normal = if face.sense == Sense::Reversed {
            -plane.normal
        } else {
            plane.normal
        };
        let mut loops = Vec::with_capacity(face.loops.iter().count());
        for loop_id in face.loops.iter() {
            let loop_ = lookup.loop_(loop_id)?;
            let coedge_ids = loop_.coedges();
            if coedge_ids.len() < 3 {
                return Err("3本未満の稜線で囲まれたループがあります".into());
            }
            let mut coedges = Vec::with_capacity(coedge_ids.len());
            for coedge_id in coedge_ids {
                let coedge = lookup.coedge(coedge_id)?;
                if coedge.owner_loop != loop_.id {
                    return Err("ループに属さない稜線の使用があります".into());
                }
                let edge_number = match lookup.edge_index(&coedge.edge) {
                    Some(number) => number,
                    None => {
                        let edge = lookup.edge(&coedge.edge)?;
                        if !straight_line(model, edge) {
                            return Err("直線でない稜線（曲線・NURBS）を含みます".into());
                        }
                        let start = lookup.vertex_number(edge.start.clone(), &mut vertices)?;
                        let end = lookup.vertex_number(edge.end.clone(), &mut vertices)?;
                        edges.push(PlanarBodyEdge { start, end });
                        lookup.set_edge_index(&coedge.edge, edges.len() - 1);
                        edges.len() - 1
                    }
                };
                coedges.push(PlanarBodyCoedge {
                    edge: edge_number,
                    forward: coedge.sense == Sense::Forward,
                });
            }
            loops.push(coedges);
        }
        let origin = plane.origin;
        faces.push(PlanarBodyFace {
            origin,
            normal,
            loops,
        });
    }

    Ok(PlanarBodyInput {
        vertices,
        edges,
        faces,
        closed: body.kind == BodyKind::Solid,
    })
}

/// The exact plane of one face carrier: a point on it and its oriented normal.
struct PlanarPlane {
    origin: Vec3,
    normal: Vec3,
}

/// Resolve a face carrier to its exact plane.
///
/// An explicit `Plane` is used as written. Rhino stores a planar face as a degree-1 NURBS sheet
/// whose control net is coplanar; a degree-1, non-periodic, non-degenerate surface with a
/// coplanar, positive-weight control net is exactly that same plane, because the whole surface
/// stays inside its control net's convex hull. Anything else returns `None` and the caller
/// refuses the body instead of approximating it.
fn planar_plane(geometry: &SurfaceGeometry) -> Option<PlanarPlane> {
    match geometry {
        SurfaceGeometry::Solved(SolvedSurfaceGeometry::Plane(plane)) => {
            let origin = point3(plane.origin().get())?;
            let axis = *plane.frame().axis().as_raw();
            Some(PlanarPlane {
                origin,
                normal: Vec3::new(axis.x, axis.y, axis.z),
            })
        }
        SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) => planar_nurbs_plane(nurbs),
        _ => None,
    }
}

/// The exact plane of a genuinely planar degree-1 NURBS sheet, or `None`.
fn planar_nurbs_plane(nurbs: &NurbsSurface) -> Option<PlanarPlane> {
    if nurbs.u_degree() != 1 || nurbs.v_degree() != 1 {
        return None;
    }
    if nurbs.u_periodic() || nurbs.v_periodic() {
        return None;
    }
    let (u_count, v_count) = (nurbs.u_count(), nurbs.v_count());
    if u_count < 2 || v_count < 2 {
        return None;
    }
    // A positive weight keeps every rational surface point inside the control net's hull. A
    // non-positive weight has no such bound, so that carrier is not proven planar here.
    if nurbs
        .weights()
        .is_some_and(|weights| weights.iter().flatten().any(|weight| weight.get() <= 0.0))
    {
        return None;
    }
    let grid: Vec<Vec<Vec3>> = nurbs
        .control_grid()
        .into_iter()
        .map(|row| -> Option<Vec<Vec3>> {
            row.into_iter().map(|point| point3(point.get())).collect()
        })
        .collect::<Option<Vec<_>>>()?;
    let origin = *grid.first()?.first()?;
    let normal = parametric_normal(&grid, u_count, v_count)?;
    let unit = normal.normalized()?;
    // The control net is exact source data, so a genuinely planar sheet is coplanar to rounding
    // noise. A relative threshold this tight still rejects a visibly bowed or warped near-plane.
    let scale = grid
        .iter()
        .flatten()
        .map(|point| origin.dist(*point))
        .fold(1.0_f64, f64::max);
    let tolerance = 1e-9 * scale;
    if grid
        .iter()
        .flatten()
        .any(|point| (origin - *point).dot(unit).abs() > tolerance)
    {
        return None;
    }
    let normal = if nurbs.normal_reversed() { -unit } else { unit };
    Some(PlanarPlane { origin, normal })
}

/// The surface's natural normal `Pu x Pv`, taken at the first corner where the two tangents are
/// independent. Returning the parametric direction (not an arbitrary plane normal) keeps the
/// sign meaningful for open sheets.
fn parametric_normal(grid: &[Vec<Vec3>], u_count: usize, v_count: usize) -> Option<Vec3> {
    for (u, v) in [
        (0, 0),
        (0, v_count - 1),
        (u_count - 1, 0),
        (u_count - 1, v_count - 1),
    ] {
        let du = if u + 1 < u_count {
            grid[u + 1][v] - grid[u][v]
        } else {
            grid[u][v] - grid[u - 1][v]
        };
        let dv = if v + 1 < v_count {
            grid[u][v + 1] - grid[u][v]
        } else {
            grid[u][v] - grid[u][v - 1]
        };
        let normal = du.cross(dv);
        let tangent = du.len().max(dv.len());
        if normal.len() > 1e-12 * tangent * tangent {
            return Some(normal);
        }
    }
    None
}

/// Straight, non-degenerate edge carriers only. The builder makes each edge from its endpoints,
/// so a spline or circle carrier would silently become a different curve and is refused here.
///
/// Rhino writes a line as a degree-1 NURBS segment whose two poles are the edge's endpoints,
/// which is the same exact line; only that form is accepted beside an analytic `Line`.
fn straight_line(model: &Model, edge: &Edge) -> bool {
    let curve = match &edge.carrier {
        EdgeCarrier::Curve(curve) | EdgeCarrier::Bounded(curve, _) => curve,
        EdgeCarrier::Free | EdgeCarrier::Endpoints(_) => return false,
    };
    let Some(value) = model.curves.iter().find(|value| value.id == *curve) else {
        return false;
    };
    match &value.geometry {
        CurveGeometry::Solved(SolvedCurveGeometry::Line(_)) => true,
        CurveGeometry::Solved(SolvedCurveGeometry::Nurbs(nurbs)) => {
            straight_nurbs_segment(model, edge, nurbs)
        }
        _ => false,
    }
}

/// Whether a NURBS carrier is exactly the segment between its edge's own vertices.
fn straight_nurbs_segment(
    model: &Model,
    edge: &Edge,
    nurbs: &cadmpeg_ir::geometry::nurbs::NurbsCurve,
) -> bool {
    if nurbs.degree() != 1 || nurbs.periodic() || nurbs.pole_count() != 2 {
        return false;
    }
    let poles = nurbs.control_points();
    let (Some(first), Some(last)) = (poles.first(), poles.get(1)) else {
        return false;
    };
    let (Some(start), Some(end)) = (
        vertex_position(model, &edge.start),
        vertex_position(model, &edge.end),
    ) else {
        return false;
    };
    let (Some(first), Some(last)) = (point3(first.get()), point3(last.get())) else {
        return false;
    };
    let tolerance = 1e-9 * (1.0 + start.dist(end));
    (first.dist(start) <= tolerance && last.dist(end) <= tolerance)
        || (first.dist(end) <= tolerance && last.dist(start) <= tolerance)
}

fn vertex_position(model: &Model, id: &cadmpeg_ir::ids::VertexId) -> Option<Vec3> {
    let vertex = model.vertices.iter().find(|vertex| vertex.id == *id)?;
    let point = model.points.iter().find(|point| point.id == vertex.point)?;
    point3(point.position().get())
}

fn point3(point: cadmpeg_ir::math::Point3) -> Option<Vec3> {
    let position = Vec3::new(point.x, point.y, point.z);
    (position.x.is_finite() && position.y.is_finite() && position.z.is_finite()).then_some(position)
}

/// Index maps over one decoded model, so a body with many faces is read in time linear in its
/// size instead of searching every arena for every reference.
struct Lookup<'a> {
    vertices_by_id: HashMap<&'a str, &'a Vertex>,
    points_by_id: HashMap<&'a str, &'a Point>,
    edges_by_id: HashMap<&'a str, &'a Edge>,
    loops_by_id: HashMap<&'a str, &'a cadmpeg_ir::topology::Loop>,
    coedges_by_id: HashMap<&'a str, &'a Coedge>,
    surfaces_by_id: HashMap<&'a str, &'a Surface>,
    faces_by_id: HashMap<&'a str, &'a cadmpeg_ir::topology::Face>,
    vertex_index: HashMap<&'a str, usize>,
    edge_index: HashMap<&'a str, usize>,
}

impl<'a> Lookup<'a> {
    fn new(model: &'a Model) -> Self {
        let mut vertices_by_id = HashMap::new();
        for vertex in &model.vertices {
            vertices_by_id.insert(vertex.id.as_str(), vertex);
        }
        let mut points_by_id = HashMap::new();
        for point in &model.points {
            points_by_id.insert(point.id.as_str(), point);
        }
        let mut edges_by_id = HashMap::new();
        for edge in &model.edges {
            edges_by_id.insert(edge.id.as_str(), edge);
        }
        let mut loops_by_id = HashMap::new();
        for loop_ in &model.loops {
            loops_by_id.insert(loop_.id.as_str(), loop_);
        }
        let mut coedges_by_id = HashMap::new();
        for coedge in &model.coedges {
            coedges_by_id.insert(coedge.id.as_str(), coedge);
        }
        let mut surfaces_by_id = HashMap::new();
        for surface in &model.surfaces {
            surfaces_by_id.insert(surface.id.as_str(), surface);
        }
        let mut faces_by_id = HashMap::new();
        for face in &model.faces {
            faces_by_id.insert(face.id.as_str(), face);
        }
        Self {
            vertices_by_id,
            points_by_id,
            edges_by_id,
            loops_by_id,
            coedges_by_id,
            surfaces_by_id,
            faces_by_id,
            vertex_index: HashMap::new(),
            edge_index: HashMap::new(),
        }
    }

    fn face(&self, id: &cadmpeg_ir::ids::FaceId) -> Result<&'a cadmpeg_ir::topology::Face, String> {
        self.faces_by_id
            .get(id.as_str())
            .copied()
            .ok_or_else(|| "面の参照が壊れています".into())
    }

    fn surface(&self, id: &cadmpeg_ir::ids::SurfaceId) -> Result<&'a Surface, String> {
        self.surfaces_by_id
            .get(id.as_str())
            .copied()
            .ok_or_else(|| "面の曲面参照が壊れています".into())
    }

    fn loop_(
        &self,
        id: &cadmpeg_ir::ids::LoopId,
    ) -> Result<&'a cadmpeg_ir::topology::Loop, String> {
        self.loops_by_id
            .get(id.as_str())
            .copied()
            .ok_or_else(|| "面のループ参照が壊れています".into())
    }

    fn coedge(&self, id: &cadmpeg_ir::ids::CoedgeId) -> Result<&'a Coedge, String> {
        self.coedges_by_id
            .get(id.as_str())
            .copied()
            .ok_or_else(|| "ループの稜線参照が壊れています".into())
    }

    fn edge_index(&self, id: &cadmpeg_ir::ids::EdgeId) -> Option<usize> {
        self.edge_index.get(id.as_str()).copied()
    }

    fn set_edge_index(&mut self, id: &cadmpeg_ir::ids::EdgeId, number: usize) {
        if let Some((key, _)) = self.edges_by_id.get_key_value(id.as_str()) {
            self.edge_index.insert(*key, number);
        }
    }

    fn edge(&self, id: &cadmpeg_ir::ids::EdgeId) -> Result<&'a Edge, String> {
        self.edges_by_id
            .get(id.as_str())
            .copied()
            .ok_or_else(|| "稜線の参照が壊れています".into())
    }

    fn vertex_number(
        &mut self,
        id: cadmpeg_ir::ids::VertexId,
        positions: &mut Vec<Vec3>,
    ) -> Result<usize, String> {
        if let Some(number) = self.vertex_index.get(id.as_str()).copied()
            && number < positions.len()
        {
            return Ok(number);
        }
        let vertex = self
            .vertices_by_id
            .get(id.as_str())
            .copied()
            .ok_or("稜線の端点が見つかりません")?;
        let point = self
            .points_by_id
            .get(vertex.point.as_str())
            .copied()
            .ok_or("頂点の座標が見つかりません")?;
        let position = point.position().get();
        let position = Vec3::new(position.x, position.y, position.z);
        if !position.x.is_finite() || !position.y.is_finite() || !position.z.is_finite() {
            return Err("頂点の座標が有限ではありません".into());
        }
        let number = positions.len();
        positions.push(position);
        self.vertex_index.insert(vertex.id.as_str(), number);
        Ok(number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadmpeg_ir::document::CadIr;
    use cadmpeg_ir::features::FinitePoint3;
    use cadmpeg_ir::geometry::analytic::CylinderSurface;
    use cadmpeg_ir::geometry::nurbs::{NurbsPoleGrid, NurbsSurfaceAxis, WeightedPole3};
    use cadmpeg_ir::ids::{BodyId, FaceId, RegionId, ShellId, SurfaceId};
    use cadmpeg_ir::math::{Point3, Vector3};
    use cadmpeg_ir::scalar::NonZeroReal;
    use cadmpeg_ir::topology::{Body, Face, FaceLoops, Region, Shell};

    /// Rhino stores a cylinder lateral face as a NURBS or analytic carrier, never as a plane.
    /// The reader must refuse it before any face or edge is built.
    #[test]
    fn a_cylinder_face_is_refused_without_building_a_mesh() {
        let mut ir = CadIr::empty();
        let body_id = BodyId::mint("nodes:test:body#0").expect("body id");
        let region_id = RegionId::mint("nodes:test:region#0").expect("region id");
        let shell_id = ShellId::mint("nodes:test:shell#0").expect("shell id");
        let face_id = FaceId::mint("nodes:test:face#0").expect("face id");
        let surface_id = SurfaceId::mint("nodes:test:surface#0").expect("surface id");
        let cylinder = CylinderSurface::try_new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("cylinder");
        ir.model.surfaces.push(Surface {
            id: surface_id.clone(),
            geometry: SurfaceGeometry::Solved(SolvedSurfaceGeometry::Cylinder(cylinder)),
            source_object: None,
        });
        ir.model.faces.push(Face {
            id: face_id.clone(),
            shell: shell_id.clone(),
            surface: surface_id,
            sense: Sense::Forward,
            loops: FaceLoops::unspecified(Vec::new()),
            name: None,
            color: None,
            tolerance: None,
        });
        ir.model.shells.push(
            Shell::with_faces(shell_id.clone(), region_id.clone(), vec![face_id]).expect("shell"),
        );
        ir.model.regions.push(Region {
            id: region_id.clone(),
            body: body_id.clone(),
            shells: vec![shell_id],
        });
        ir.model.bodies.push(Body {
            id: body_id,
            kind: BodyKind::Sheet,
            regions: vec![region_id],
            transform: None,
            name: None,
            color: None,
            visible: None,
        });

        let reason = planar_input(&ir.model, &ir.model.bodies[0])
            .expect_err("a cylinder face is not planar");
        assert!(reason.contains("平面でない面"), "{reason}");
    }

    fn finite_point(point: [f64; 3]) -> FinitePoint3 {
        FinitePoint3::new(Point3::new(point[0], point[1], point[2])).expect("finite point")
    }

    /// A 2x2 degree-1 patch in the given pole order (u-major rows).
    fn degree_one_sheet(poles: [[f64; 3]; 4], normal_reversed: bool) -> NurbsSurface {
        NurbsSurface::new(
            NurbsSurfaceAxis::new(1, vec![0.0, 0.0, 1.0, 1.0], false),
            NurbsSurfaceAxis::new(1, vec![0.0, 0.0, 1.0, 1.0], false),
            NurbsPoleGrid::Polynomial {
                rows: vec![
                    vec![finite_point(poles[0]), finite_point(poles[1])],
                    vec![finite_point(poles[2]), finite_point(poles[3])],
                ],
            },
            normal_reversed,
        )
        .expect("degree-1 sheet")
    }

    fn flat_sheet() -> [[f64; 3]; 4] {
        [
            [0.0, 0.0, 0.0],
            [0.0, 15.0, 0.0],
            [20.0, 0.0, 0.0],
            [20.0, 15.0, 0.0],
        ]
    }

    /// Rhino writes a planar face as a degree-1 NURBS sheet. A flat control net is that exact
    /// plane and must be read, not refused.
    #[test]
    fn a_flat_degree_one_nurbs_sheet_is_recognized_as_its_plane() {
        let nurbs = degree_one_sheet(flat_sheet(), false);
        let plane = planar_nurbs_plane(&nurbs).expect("a flat degree-1 sheet is planar");
        assert!((plane.normal - Vec3::Z).len() < 1e-12, "{:?}", plane.normal);
        assert!(plane.origin.dist(Vec3::ZERO) < 1e-12);

        let reversed = planar_nurbs_plane(&degree_one_sheet(flat_sheet(), true))
            .expect("reversal keeps the plane");
        assert!(
            (reversed.normal + Vec3::Z).len() < 1e-12,
            "{:?}",
            reversed.normal
        );
    }

    /// A control point lifted just off the plane bows the surface. It is near the plane but not
    /// planar, so the reader must refuse it instead of flattening it.
    #[test]
    fn a_near_plane_bowed_degree_one_nurbs_sheet_is_refused() {
        let mut bowed = flat_sheet();
        bowed[3][2] = 0.01;
        assert!(planar_nurbs_plane(&degree_one_sheet(bowed, false)).is_none());
    }

    /// Only degree-1 carriers are the Rhino planar form. A higher-degree sheet is left to the
    /// surface reader even when its control net happens to be flat.
    #[test]
    fn a_higher_degree_flat_nurbs_sheet_is_refused() {
        let rows = vec![
            vec![
                finite_point([0.0, 0.0, 0.0]),
                finite_point([0.0, 15.0, 0.0]),
            ],
            vec![
                finite_point([10.0, 0.0, 0.0]),
                finite_point([10.0, 15.0, 0.0]),
            ],
            vec![
                finite_point([20.0, 0.0, 0.0]),
                finite_point([20.0, 15.0, 0.0]),
            ],
        ];
        let quadratic = NurbsSurface::new(
            NurbsSurfaceAxis::new(2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], false),
            NurbsSurfaceAxis::new(1, vec![0.0, 0.0, 1.0, 1.0], false),
            NurbsPoleGrid::Polynomial { rows },
            false,
        )
        .expect("quadratic sheet");
        assert!(planar_nurbs_plane(&quadratic).is_none());
    }

    #[test]
    fn a_periodic_degree_one_nurbs_sheet_is_refused() {
        let periodic = NurbsSurface::new(
            NurbsSurfaceAxis::new(1, vec![0.0, 1.0, 2.0, 3.0], true),
            NurbsSurfaceAxis::new(1, vec![0.0, 0.0, 1.0, 1.0], false),
            NurbsPoleGrid::Polynomial {
                rows: vec![
                    vec![finite_point(flat_sheet()[0]), finite_point(flat_sheet()[1])],
                    vec![finite_point(flat_sheet()[2]), finite_point(flat_sheet()[3])],
                ],
            },
            false,
        )
        .expect("periodic sheet");
        assert!(planar_nurbs_plane(&periodic).is_none());
    }

    /// A negative rational weight has no convex-hull bound, so a flat control net no longer
    /// proves the surface is flat.
    #[test]
    fn a_degree_one_nurbs_sheet_with_a_nonpositive_weight_is_refused() {
        let point = |x: f64, y: f64| WeightedPole3 {
            point: finite_point([x, y, 0.0]),
            weight: NonZeroReal::new(-1.0).expect("nonzero weight"),
        };
        let rational = NurbsSurface::new(
            NurbsSurfaceAxis::new(1, vec![0.0, 0.0, 1.0, 1.0], false),
            NurbsSurfaceAxis::new(1, vec![0.0, 0.0, 1.0, 1.0], false),
            NurbsPoleGrid::Rational {
                rows: vec![
                    vec![point(0.0, 0.0), point(0.0, 15.0)],
                    vec![point(20.0, 0.0), point(20.0, 15.0)],
                ],
            },
            false,
        )
        .expect("rational sheet");
        assert!(planar_nurbs_plane(&rational).is_none());
    }

    /// End-to-end refusal: take the native Rhino box fixture, bow one pole of one NURBS face by
    /// 0.01 mm along the face normal, and confirm the whole body is refused instead of flattened.
    #[test]
    fn a_rhino_box_with_one_bowed_nurbs_face_is_refused() {
        let bytes = include_bytes!("../../tests/fixtures/rhino/box_rhino8_a80.3dm");
        let ir = decode_3dm_archive(bytes).expect("native fixture decodes");
        let mut model = ir.model;
        let index = model
            .surfaces
            .iter()
            .position(|surface| {
                matches!(
                    surface.geometry,
                    SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(_))
                )
            })
            .expect("Rhino stores the box faces as NURBS");
        let normal = match &model.surfaces[index].geometry {
            SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) => {
                planar_nurbs_plane(nurbs)
                    .expect("the source face is planar")
                    .normal
            }
            _ => unreachable!("just selected a NURBS surface"),
        };
        let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) =
            &mut model.surfaces[index].geometry
        else {
            unreachable!("just selected a NURBS surface");
        };
        let offset = normal * 0.01;
        nurbs
            .try_map_control_points(|index, point| {
                if index != 3 {
                    return Ok(point);
                }
                let raw = point.get();
                Ok::<_, std::convert::Infallible>(finite_point([
                    raw.x + offset.x,
                    raw.y + offset.y,
                    raw.z + offset.z,
                ]))
            })
            .expect("perturb one pole");

        let reason =
            planar_input(&model, &model.bodies[0]).expect_err("a bowed face is not flattenable");
        assert!(reason.contains("平面でない面"), "{reason}");
    }
}
