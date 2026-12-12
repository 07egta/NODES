//! Planar B-rep conversion for Rhino `.3dm` export.
//!
//! The `.3dm` writer stores one shell per body and needs a separate surface carrier per face, line
//! carrier per edge, and point carrier per vertex. A planar face is written as an exact degree-1
//! affine NURBS patch whose parameter domain is the face's own UV extent, and every coedge carries
//! an explicit UV line pcurve. The pinned Rhino plane-surface writer hard-codes a `[-1, 1]` domain
//! and projects trim curves in model units, so a plane carrier cannot hold a face larger than
//! 2 mm without leaving its own trim domain. The NURBS patch keeps the same exact plane and
//! topology while giving Rhino's native reader a consistent carrier domain.
//!
//! This path accepts only shells whose faces are planar and whose edges are straight. Anything
//! else is refused; it is never replaced by its display mesh.

use cadmpeg_ir::document::CadIr;
use cadmpeg_ir::features::FinitePoint3;
use cadmpeg_ir::geometry::analytic::LineCurve;
use cadmpeg_ir::geometry::nurbs::{NurbsPoleGrid, NurbsSurface, NurbsSurfaceAxis};
use cadmpeg_ir::geometry::pcurve::{LinePcurve, Pcurve, PcurveGeometry, PcurveMetadata};
use cadmpeg_ir::geometry::{
    Curve, CurveGeometry, SolvedCurveGeometry, SolvedSurfaceGeometry, Surface, SurfaceGeometry,
};
use cadmpeg_ir::ids::{
    BodyId, CoedgeId, CurveId, EdgeId, FaceId, LoopId, PcurveId, PointId, RegionId, ShellId,
    SurfaceId, VertexId,
};
use cadmpeg_ir::math::{Point2, Point3, Vector3};
use cadmpeg_ir::topology::{
    Body, BodyKind, Coedge, Edge, EdgeCarrier, Face, FaceLoops, Loop, LoopBoundary, LoopRing,
    PcurveUse, Point, Region, Sense, Shell, Vertex,
};
use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    MAX_PLANAR_EDGES, MAX_PLANAR_FACES, MAX_PLANAR_LOOP, MAX_PLANAR_LOOPS, MAX_PLANAR_VERTICES,
    PlanarFace, PlanarShellExport,
};

use crate::kernel_bridge::BrepValue;

struct PlannedCoedge {
    id: CoedgeId,
    owner_loop: LoopId,
    edge: usize,
    forward: bool,
    pcurve: PcurveId,
}

/// Builds a detached document holding one planar B-rep body. `index` is its position among the
/// scene's B-rep values and only names the identifiers, keeping the result deterministic.
///
/// Returns a Japanese reason when the value is not a single planar shell. Multiple shells,
/// curved faces and curved edges are outside this first B-rep export. The caller merges the
/// returned arenas only after this succeeds, so a refusal leaves the export document untouched.
pub(crate) fn planar_brep(brep: &BrepValue, index: usize) -> Result<CadIr, String> {
    let mut ir = CadIr::empty();
    let shells = brep.body().export_planar_shells().map_err(|error| {
        format!("曲面または直線でない稜線を含むため平面 B-rep として読み取れません（{error}）")
    })?;
    let [shell]: [PlanarShellExport; 1] =
        shells
            .try_into()
            .map_err(|shells: Vec<PlanarShellExport>| {
                format!(
                    "シェルが {} 個あり、複数シェルの B-rep は未対応です",
                    shells.len()
                )
            })?;
    if shell.vertices.is_empty() || shell.edges.is_empty() || shell.faces.is_empty() {
        return Err("頂点・稜線・面のない B-rep です".into());
    }
    if shell.vertices.len() > MAX_PLANAR_VERTICES
        || shell.edges.len() > MAX_PLANAR_EDGES
        || shell.faces.len() > MAX_PLANAR_FACES
    {
        return Err("B-rep の頂点・稜線・面の数が書き出し上限を超えています".into());
    }
    for (number, face) in shell.faces.iter().enumerate() {
        if face.loops.len() > MAX_PLANAR_LOOPS
            || face
                .loops
                .iter()
                .any(|loop_| loop_.coedges.len() > MAX_PLANAR_LOOP)
        {
            return Err(format!(
                "面 {number} のループまたは稜線の数が書き出し上限を超えています"
            ));
        }
    }

    macro_rules! mint {
        ($ty:ty, $kind:expr, $number:expr) => {
            <$ty>::mint(format!("nodes:brep:body#b{index}.{}.{}", $kind, $number))
                .map_err(|error| format!("B-rep の識別子を作れませんでした（{error}）"))
        };
    }

    let body_id = mint!(BodyId, "body", 0)?;
    let region_id = mint!(RegionId, "region", 0)?;
    let shell_id = mint!(ShellId, "shell", 0)?;
    let kind = if shell.closed {
        BodyKind::Solid
    } else {
        BodyKind::Sheet
    };

    let point_ids = (0..shell.vertices.len())
        .map(|number| mint!(PointId, "point", number))
        .collect::<Result<Vec<_>, String>>()?;
    let vertex_ids = (0..shell.vertices.len())
        .map(|number| mint!(VertexId, "vertex", number))
        .collect::<Result<Vec<_>, String>>()?;
    let curve_ids = (0..shell.edges.len())
        .map(|number| mint!(CurveId, "curve", number))
        .collect::<Result<Vec<_>, String>>()?;
    let edge_ids = (0..shell.edges.len())
        .map(|number| mint!(EdgeId, "edge", number))
        .collect::<Result<Vec<_>, String>>()?;
    let surface_ids = (0..shell.faces.len())
        .map(|number| mint!(SurfaceId, "surface", number))
        .collect::<Result<Vec<_>, String>>()?;
    let face_ids = (0..shell.faces.len())
        .map(|number| mint!(FaceId, "face", number))
        .collect::<Result<Vec<_>, String>>()?;

    for (number, vertex) in shell.vertices.iter().enumerate() {
        let position = Point3::new(vertex.position.x, vertex.position.y, vertex.position.z);
        let position = FinitePoint3::new(position)
            .ok_or_else(|| format!("頂点 {number} の座標が有限ではありません"))?;
        ir.model
            .points
            .push(Point::new(point_ids[number].clone(), position, None));
        ir.model.vertices.push(Vertex {
            id: vertex_ids[number].clone(),
            point: point_ids[number].clone(),
            tolerance: None,
        });
    }

    for (number, edge) in shell.edges.iter().enumerate() {
        let origin = Point3::new(edge.line.origin.x, edge.line.origin.y, edge.line.origin.z);
        let direction = Vector3::new(
            edge.line.direction.x,
            edge.line.direction.y,
            edge.line.direction.z,
        );
        let line = LineCurve::try_new(origin, direction)
            .map_err(|error| format!("稜線 {number} の直線を作れませんでした（{error}）"))?;
        ir.model.curves.push(Curve {
            id: curve_ids[number].clone(),
            geometry: CurveGeometry::Solved(SolvedCurveGeometry::Line(line)),
            parameter_range: None,
            source_object: None,
        });
        let carrier = EdgeCarrier::new(
            Some(curve_ids[number].clone()),
            Some([0.0, edge.line.length]),
        )
        .map_err(|error| format!("稜線 {number} の範囲を設定できませんでした（{error}）"))?;
        ir.model.edges.push(Edge {
            id: edge_ids[number].clone(),
            carrier,
            start: vertex_ids[edge.start].clone(),
            end: vertex_ids[edge.end].clone(),
            tolerance: None,
        });
    }

    for (number, face) in shell.faces.iter().enumerate() {
        let [[u_min, u_max], [v_min, v_max]] = face_uv_extents(&shell, face, number)?;
        let plane = face.plane;
        let at = |u: f64, v: f64| {
            Point3::new(
                plane.origin.x + u * plane.u_axis.x + v * plane.v_axis.x,
                plane.origin.y + u * plane.u_axis.y + v * plane.v_axis.y,
                plane.origin.z + u * plane.u_axis.z + v * plane.v_axis.z,
            )
        };
        let corner = |u: f64, v: f64| {
            FinitePoint3::new(at(u, v))
                .ok_or_else(|| format!("面 {number} の平面パッチの座標が有限ではありません"))
        };
        let poles = NurbsPoleGrid::Polynomial {
            rows: vec![
                vec![corner(u_min, v_min)?, corner(u_min, v_max)?],
                vec![corner(u_max, v_min)?, corner(u_max, v_max)?],
            ],
        };
        let surface = NurbsSurface::new(
            NurbsSurfaceAxis::new(1, vec![u_min, u_min, u_max, u_max], false),
            NurbsSurfaceAxis::new(1, vec![v_min, v_min, v_max, v_max], false),
            poles,
            false,
        )
        .map_err(|error| format!("面 {number} の平面パッチを作れませんでした（{error}）"))?;
        ir.model.surfaces.push(Surface {
            id: surface_ids[number].clone(),
            geometry: SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(surface)),
            source_object: None,
        });
    }

    let mut loop_records = Vec::new();
    let mut face_loops: Vec<Vec<LoopId>> = vec![Vec::new(); shell.faces.len()];
    let mut planned = Vec::new();
    for (face_number, face) in shell.faces.iter().enumerate() {
        for (loop_number, loop_) in face.loops.iter().enumerate() {
            if loop_.coedges.len() < 3 {
                return Err(format!(
                    "面 {face_number} のループ {loop_number} の稜線が3本未満です"
                ));
            }
            let loop_id = mint!(LoopId, "loop", format!("{face_number}.{loop_number}"))?;
            let mut coedge_ids = Vec::with_capacity(loop_.coedges.len());
            for coedge in &loop_.coedges {
                let id = mint!(CoedgeId, "coedge", planned.len())?;
                let pcurve_id = mint!(PcurveId, "pcurve", planned.len())?;
                let edge = shell.edges.get(coedge.edge).ok_or_else(|| {
                    format!(
                        "面 {face_number} のループ {loop_number} が存在しない稜線 {} を参照しています",
                        coedge.edge
                    )
                })?;
                let (from_vertex, to_vertex) = if coedge.forward {
                    (edge.start, edge.end)
                } else {
                    (edge.end, edge.start)
                };
                let plane = face.plane;
                let from = plane_uv(
                    shell
                        .vertices
                        .get(from_vertex)
                        .ok_or_else(|| "稜線の始点が見つかりません".to_string())?
                        .position,
                    plane.origin,
                    plane.u_axis,
                    plane.v_axis,
                );
                let to = plane_uv(
                    shell
                        .vertices
                        .get(to_vertex)
                        .ok_or_else(|| "稜線の終点が見つかりません".to_string())?
                        .position,
                    plane.origin,
                    plane.u_axis,
                    plane.v_axis,
                );
                if !edge.line.length.is_finite() || edge.line.length <= 0.0 {
                    return Err(format!(
                        "稜線 {} の長さが正の有限値ではありません",
                        coedge.edge
                    ));
                }
                let direction = Point2::new(
                    (to[0] - from[0]) / edge.line.length,
                    (to[1] - from[1]) / edge.line.length,
                );
                let line = LinePcurve::try_new(Point2::new(from[0], from[1]), direction).map_err(
                    |error| format!("面 {face_number} の UV 曲線を作れませんでした（{error}）"),
                )?;
                ir.model.pcurves.push(Pcurve {
                    id: pcurve_id.clone(),
                    geometry: PcurveGeometry::Line(line),
                    metadata: PcurveMetadata::default(),
                });
                coedge_ids.push(id.clone());
                planned.push(PlannedCoedge {
                    id,
                    owner_loop: loop_id.clone(),
                    edge: coedge.edge,
                    forward: coedge.forward,
                    pcurve: pcurve_id,
                });
            }
            let ring = LoopRing::new(coedge_ids, Vec::new()).map_err(|error| {
                format!("面 {face_number} のループを作れませんでした（{error}）")
            })?;
            loop_records.push(Loop {
                id: loop_id.clone(),
                face: face_ids[face_number].clone(),
                boundary: LoopBoundary::Ring(ring),
            });
            face_loops[face_number].push(loop_id);
        }
    }

    let mut uses: Vec<Vec<usize>> = vec![Vec::new(); shell.edges.len()];
    for (number, coedge) in planned.iter().enumerate() {
        let Some(slot) = uses.get_mut(coedge.edge) else {
            return Err(format!(
                "面のループが存在しない稜線 {} を参照しています",
                coedge.edge
            ));
        };
        slot.push(number);
    }
    for (edge_number, edge_uses) in uses.iter().enumerate() {
        if edge_uses.is_empty() || edge_uses.len() > 2 || (shell.closed && edge_uses.len() != 2) {
            return Err(format!(
                "稜線 {edge_number} の使用回数が {} 回です",
                edge_uses.len()
            ));
        }
        if let [first, second] = edge_uses.as_slice()
            && planned[*first].forward == planned[*second].forward
        {
            return Err(format!("共有稜線 {edge_number} の向きが同じです"));
        }
    }
    let mut radial_next = Vec::with_capacity(planned.len());
    for (number, coedge) in planned.iter().enumerate() {
        let edge_uses = &uses[coedge.edge];
        let radial = match edge_uses.as_slice() {
            [only] if *only == number => coedge.id.clone(),
            [first, second] if *first == number => planned[*second].id.clone(),
            [first, second] if *second == number => planned[*first].id.clone(),
            _ => {
                return Err(format!(
                    "稜線 {} の放射状の接続を作れませんでした",
                    coedge.edge
                ));
            }
        };
        radial_next.push(radial);
    }
    for (number, coedge) in planned.iter().enumerate() {
        ir.model.coedges.push(Coedge {
            id: coedge.id.clone(),
            owner_loop: coedge.owner_loop.clone(),
            edge: edge_ids[coedge.edge].clone(),
            radial_next: radial_next[number].clone(),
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
    ir.model.loops.extend(loop_records);

    ir.model.shells.push(
        Shell::with_faces(shell_id.clone(), region_id.clone(), face_ids.clone())
            .map_err(|_| "B-rep のシェルを作れませんでした".to_string())?,
    );
    for number in 0..shell.faces.len() {
        ir.model.faces.push(Face {
            id: face_ids[number].clone(),
            shell: shell_id.clone(),
            surface: surface_ids[number].clone(),
            sense: Sense::Forward,
            loops: FaceLoops::unspecified(face_loops[number].clone()),
            name: None,
            color: None,
            tolerance: None,
        });
    }
    ir.model.regions.push(Region {
        id: region_id.clone(),
        body: body_id.clone(),
        shells: vec![shell_id],
    });
    ir.model.bodies.push(Body {
        id: body_id,
        kind,
        regions: vec![region_id],
        transform: None,
        name: None,
        color: None,
        visible: None,
    });
    Ok(ir)
}

/// The face's own UV extent on its plane, in the plane's `u_axis`/`v_axis` frame.
///
/// The extent is taken from the face's boundary vertices, so every directed trim pcurve lies
/// inside the degree-1 surface patch instead of leaving a hard-coded parameter domain.
fn face_uv_extents(
    shell: &PlanarShellExport,
    face: &PlanarFace,
    number: usize,
) -> Result<[[f64; 2]; 2], String> {
    let plane = face.plane;
    let mut limits = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    let mut edge_uses = 0usize;
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let edge = shell.edges.get(coedge.edge).ok_or_else(|| {
                format!(
                    "面 {number} が存在しない稜線 {} を参照しています",
                    coedge.edge
                )
            })?;
            for vertex in [edge.start, edge.end] {
                let position = shell
                    .vertices
                    .get(vertex)
                    .ok_or_else(|| format!("面 {number} の稜線の頂点が見つかりません"))?
                    .position;
                let uv = plane_uv(position, plane.origin, plane.u_axis, plane.v_axis);
                limits[0][0] = limits[0][0].min(uv[0]);
                limits[0][1] = limits[0][1].max(uv[0]);
                limits[1][0] = limits[1][0].min(uv[1]);
                limits[1][1] = limits[1][1].max(uv[1]);
            }
            edge_uses += 1;
        }
    }
    let [[u_min, u_max], [v_min, v_max]] = limits;
    if edge_uses == 0 {
        return Err(format!("面 {number} に境界がありません"));
    }
    if !(u_min.is_finite()
        && u_max.is_finite()
        && v_min.is_finite()
        && v_max.is_finite()
        && u_max > u_min
        && v_max > v_min)
    {
        return Err(format!(
            "面 {number} の平面パラメータ範囲が正の有限値ではありません"
        ));
    }
    Ok([[u_min, u_max], [v_min, v_max]])
}

/// Parameter-space coordinates of `point` on a plane with the given frame.
fn plane_uv(point: Vec3, origin: Vec3, u_axis: Vec3, v_axis: Vec3) -> [f64; 2] {
    let delta = [point.x - origin.x, point.y - origin.y, point.z - origin.z];
    [
        delta[0] * u_axis.x + delta[1] * u_axis.y + delta[2] * u_axis.z,
        delta[0] * v_axis.x + delta[1] * v_axis.y + delta[2] * v_axis.z,
    ]
}
