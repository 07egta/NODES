//! Loading planar B-rep solids and sheets from a `.3dm` archive.
//!
//! The Rhino codec decodes trim curves and exact surface carriers. This reader accepts only a
//! single-shell body whose faces are planes and whose edges lie on straight lines; the exact
//! topology is handed to the kernel's planar body builder. Curved or NURBS bodies, several
//! shells and bodies made only of meshes are refused with Japanese messages. A curved body is
//! never replaced by its display mesh.

use super::rhino::{decode_3dm_archive, reject_blocks};
use super::{MAX_IMPORT_BYTES, TOO_MANY_BYTES, check_import_size};
use crate::engine::cancelled;
use crate::kernel_bridge::BrepValue;
use cadmpeg_ir::document::Model;
use cadmpeg_ir::geometry::{
    CurveGeometry, SolvedCurveGeometry, SolvedSurfaceGeometry, Surface, SurfaceGeometry,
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
            "3DM に読み込める平面 B-rep がありません。曲面・NURBS の B-rep と複数シェルは未対応です。"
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
    let meta = std::fs::metadata(path).map_err(|_| {
        "3DM ファイルを開けませんでした。移動・削除されていないか確認してください。".to_string()
    })?;
    if !meta.is_file() {
        return Err("フォルダーではなくファイルを選んでください。".into());
    }
    if meta.len() > MAX_IMPORT_BYTES {
        return Err(TOO_MANY_BYTES.into());
    }
    let bytes =
        std::fs::read(path).map_err(|_| "3DM ファイルを読み込めませんでした。".to_string())?;
    check_import_size(bytes.len())?;
    parse_3dm_breps(&bytes, cancel)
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
        let plane = match &surface.geometry {
            SurfaceGeometry::Solved(SolvedSurfaceGeometry::Plane(plane)) => plane,
            _ => return Err("平面でない面（曲面・NURBS）を含みます".into()),
        };
        let axis = *plane.frame().axis().as_raw();
        let normal = if face.sense == Sense::Reversed {
            cadmpeg_ir::math::Vector3::new(-axis.x, -axis.y, -axis.z)
        } else {
            axis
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
        let origin = plane.origin().get();
        faces.push(PlanarBodyFace {
            origin: Vec3::new(origin.x, origin.y, origin.z),
            normal: Vec3::new(normal.x, normal.y, normal.z),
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
    use cadmpeg_ir::geometry::analytic::CylinderSurface;
    use cadmpeg_ir::ids::{BodyId, FaceId, RegionId, ShellId, SurfaceId};
    use cadmpeg_ir::math::{Point3, Vector3};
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
}
