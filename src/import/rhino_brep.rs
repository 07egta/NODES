//! Loading exact B-rep solids and sheets from a `.3dm` archive.
//!
//! The Rhino codec decodes trim curves and exact surface carriers. A single-shell body whose
//! faces are planes and whose edges lie on straight lines goes through the kernel's planar
//! builder; every other exact body is mapped to [`solidcraft_geom::brep::Brep`] and handed to
//! [`solidcraft_kernel::from_portable_brep`], which keeps planes, rational NURBS, seams and
//! closed edges. A curved face is never replaced by its display mesh.
//!
//! Rhino 9 stores a curved face as a `RevSurface`; the pinned codec turns that into an exact
//! rational NURBS surface (full turn: degree 2 in u, nine poles, twelve knots). Its caps stay
//! degree-1 planar NURBS. Edges are NURBS carriers with a proxy parameter range; a range that is
//! exactly the curve's own domain is the whole curve, and a proper subrange is only accepted
//! where it can be reparameterized exactly (a straight degree-1 segment or a circle/ellipse arc).
//! Anything else is refused with a Japanese reason, never silently widened to the whole curve.
//!
//! A whole closed revolution (a sphere) has one seam loop through both poles. The kernel's
//! tessellation plan cannot bound a loop that passes through a pole twice, so that one face is
//! split at the opposite meridian into two faces on the same surface. The split is an exact
//! re-expression of the same geometry (area and volume do not change); the source's face and
//! edge counts for such a body are therefore refined.
//!
//! Unsupported surface carriers, several shells and mesh-only files are refused with Japanese
//! messages; a display mesh is never substituted for an exact face.

use super::rhino::{decode_3dm_archive, reject_blocks};
use super::{FileReadError, check_import_size, file_read_message, read_bounded_file};
use crate::engine::cancelled;
use crate::kernel_bridge::BrepValue;
use cadmpeg_ir::document::Model;
use cadmpeg_ir::geometry::{
    CurveGeometry, ProceduralSurfaceDefinition, SolvedCurveGeometry, SolvedSurfaceGeometry,
    Surface, SurfaceGeometry,
    nurbs::{NurbsCurve, NurbsSurface},
};
use cadmpeg_ir::ids::FaceId;
use cadmpeg_ir::topology::{
    Body, BodyKind, Coedge, Edge, EdgeCarrier, Point, Sense, Shell, Vertex,
};
use solidcraft_geom::Vec3;
use solidcraft_geom::brep::{
    Brep, Curve as PortableCurve, Edge as PortableEdge, EdgeUse as PortableEdgeUse,
    Face as PortableFace, Frame as PortableFrame, Shell as PortableShell,
    Surface as PortableSurface,
};
use solidcraft_kernel::{
    PlanarBodyCoedge, PlanarBodyEdge, PlanarBodyFace, PlanarBodyInput, from_portable_brep,
};
use std::collections::HashMap;
use std::f64::consts::TAU;

/// What one B-rep import read and what it could not read.
#[derive(Debug)]
pub struct BrepScene {
    pub breps: Vec<BrepValue>,
    /// Japanese reasons for bodies that were skipped; those bodies are never meshed instead.
    pub warnings: Vec<String>,
}

/// Reads every exact body in `bytes`. A body with several shells, a placement, a wire or a
/// general mix is skipped with a warning; the caller decides whether any body was read.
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
            Err(planar_reason) => {
                cancelled(cancel)?;
                match curved_brep(model, body).and_then(|brep| {
                    from_portable_brep(brep).map_err(|error| format!("形を作れませんでした（{error}）"))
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
                        "3DM: B-rep {} は{reason}。メッシュには変換しません。（平面経路: {planar_reason}）",
                        number + 1
                    )),
                }
            }
        }
    }

    if scene.breps.is_empty() {
        let mut error =
            "3DM に読み込める B-rep がありません。曲面・NURBS の B-rep も試しましたが、未対応の形が含まれています。"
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

/// Reads a `.3dm` file from disk and returns its exact B-rep bodies.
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
    let bytes = read_bounded_file(path, cancel).map_err(|error| {
        // The old path used one `std::fs::read`; keep its "読み込めませんでした" wording when
        // opening fails before any bytes are read.
        if error == FileReadError::Open {
            "3DM ファイルを読み込めませんでした。".to_string()
        } else {
            file_read_message(error, "3DM ファイル")
        }
    })?;
    parse_3dm_breps(&bytes, cancel)
}

/// The one region and face shell of a body this reader accepts, plus its faces in source order.
///
/// Several shells (voids, disjoint solids), a placement and a body that is only a wire or a
/// general mix are refused here for both the planar and the curved path.
fn single_shell<'a>(model: &'a Model, body: &'a Body) -> Result<(&'a Shell, &'a [FaceId]), String> {
    match body.kind {
        BodyKind::Solid | BodyKind::Sheet => {}
        BodyKind::Wire => return Err("線のみのボディは B-rep ではありません".into()),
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
    Ok((shell, face_ids))
}

/// One shell of exact planar topology, gathered from the decoded model.
fn planar_input(model: &Model, body: &Body) -> Result<PlanarBodyInput, String> {
    let (_, face_ids) = single_shell(model, body)?;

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

/// One shell of exact curved topology as the kernel's portable B-rep record.
///
/// Planes, NURBS surfaces and NURBS curves keep the producer's own numbers. Face and coedge
/// senses are preserved. A singular trim (a zero-length edge at a pole or a cone apex) carries
/// no curve and is dropped from its loop: Rhino does not count it as an edge either. A loop then
/// remains connected because the singular edge starts and ends at the same vertex.
fn curved_brep(model: &Model, body: &Body) -> Result<Brep, String> {
    let (_, face_ids) = single_shell(model, body)?;

    let mut lookup = Lookup::new(model);
    let mut vertices = Vec::new();
    let mut edges: Vec<PortableEdge> = Vec::new();
    let mut faces = Vec::with_capacity(face_ids.len());
    for face_id in face_ids {
        let face = lookup.face(face_id)?;
        let face_surface = lookup.surface(&face.surface)?;
        let (portable_surface_value, reversed) = portable_surface(&face_surface.geometry)?;
        let mut loops = Vec::with_capacity(face.loops.iter().count());
        for loop_id in face.loops.iter() {
            let loop_ = lookup.loop_(loop_id)?;
            let coedge_ids = loop_.coedges();
            let mut coedges = Vec::with_capacity(coedge_ids.len());
            for coedge_id in coedge_ids {
                let coedge = lookup.coedge(coedge_id)?;
                if coedge.owner_loop != loop_.id {
                    return Err("ループに属さない稜線の使用があります".into());
                }
                if coedge.use_curve.is_some() {
                    return Err("面ごとの別曲線（use curve）付きの稜線は未対応です".into());
                }
                let edge_number = match lookup.edge_index(&coedge.edge) {
                    Some(number) => number,
                    None => {
                        let edge = lookup.edge(&coedge.edge)?;
                        if singular_edge(&lookup, edge) {
                            // A zero-length trim at a pole or apex is not an edge; skip its use.
                            continue;
                        }
                        let curve = portable_edge_curve(model, &lookup, edge)?;
                        let start = lookup.vertex_number(edge.start.clone(), &mut vertices)?;
                        let end = lookup.vertex_number(edge.end.clone(), &mut vertices)?;
                        edges.push(PortableEdge {
                            vertices: [start as u32, end as u32],
                            curve,
                        });
                        lookup.set_edge_index(&coedge.edge, edges.len() - 1);
                        edges.len() - 1
                    }
                };
                coedges.push(PortableEdgeUse {
                    edge: edge_number as u32,
                    forward: coedge.sense == Sense::Forward,
                });
            }
            if coedges.is_empty() {
                return Err("読み込める稜線が 1 本もないループがあります".into());
            }
            loops.push(coedges);
        }
        let forward = (face.sense == Sense::Forward) != reversed;
        // A whole closed surface (a sphere) has one seam loop and no second boundary. The
        // kernel's tessellator cannot mesh a loop that passes through a pole twice, so split
        // that face at the opposite meridian: the same surface, cut at a second exact isocurve.
        // The split changes face/edge counts, never the geometry.
        if let Some((first, second)) =
            split_closed_seam(model, &face_surface.geometry, &loops, &mut edges)?
        {
            faces.push(PortableFace {
                loops: vec![first],
                surface: portable_surface_value.clone(),
                forward,
            });
            faces.push(PortableFace {
                loops: vec![second],
                surface: portable_surface_value,
                forward,
            });
        } else {
            faces.push(PortableFace {
                loops,
                surface: portable_surface_value,
                forward,
            });
        }
    }

    Ok(Brep {
        version: solidcraft_geom::brep::VERSION,
        shells: vec![PortableShell {
            vertices: vertices
                .into_iter()
                .map(|point| [point.x, point.y, point.z])
                .collect(),
            edges,
            faces,
        }],
    })
}

/// The two loops a closed seam is split into.
type SplitSeam = (Vec<PortableEdgeUse>, Vec<PortableEdgeUse>);

/// Split a face whose only boundary is one seam used twice (a whole closed revolution, such as a
/// sphere) into two faces at the opposite meridian.
///
/// The kernel's tessellation plan cannot bound a face whose loop passes through a pole twice:
/// projecting the return seam picks the same parameter line, and the loop encloses no area. The
/// split adds the exactly rotated directrix as a second edge and two rectangular faces that tile
/// the same closed surface, so the body stays closed and its area and volume do not change.
/// `None` means the face is not such a closed seam.
fn split_closed_seam(
    model: &Model,
    geometry: &SurfaceGeometry,
    loops: &[Vec<PortableEdgeUse>],
    edges: &mut Vec<PortableEdge>,
) -> Result<Option<SplitSeam>, String> {
    let [loop_] = loops else {
        return Ok(None);
    };
    let [first, second] = loop_.as_slice() else {
        return Ok(None);
    };
    if first.edge != second.edge || first.forward == second.forward {
        return Ok(None);
    }
    let Some((origin, axis)) = revolution_axis(model, geometry) else {
        // A closed seam on a surface with no source revolution cannot be split exactly; refuse it
        // instead of importing a body the kernel cannot display.
        return Err(
            "球のように閉じた 1 面の曲面を、カーネル用の正確な 2 面へ分割できません".into(),
        );
    };
    let Some(seam) = edges.get(first.edge as usize) else {
        return Err("分割する稜線の参照が壊れています".into());
    };
    let rotated = rotate_curve_pi(&seam.curve, origin, axis)
        .ok_or("閉じた 1 面の曲面の継ぎ目を、正確に 180 度回転できません")?;
    let vertices = seam.vertices;
    edges.push(PortableEdge {
        vertices,
        curve: rotated,
    });
    let added = u32::try_from(edges.len() - 1).map_err(|_| "稜線が多すぎます")?;
    let first_forward = first.forward;
    let other_forward = !first_forward;
    Ok(Some((
        vec![
            PortableEdgeUse {
                edge: first.edge,
                forward: first_forward,
            },
            PortableEdgeUse {
                edge: added,
                forward: other_forward,
            },
        ],
        vec![
            PortableEdgeUse {
                edge: added,
                forward: first_forward,
            },
            PortableEdgeUse {
                edge: first.edge,
                forward: other_forward,
            },
        ],
    )))
}

/// The axis of a source full-turn revolution, when the face carrier is one.
fn revolution_axis(model: &Model, geometry: &SurfaceGeometry) -> Option<(Vec3, Vec3)> {
    let SurfaceGeometry::Procedural { construction, .. } = geometry else {
        return None;
    };
    let procedural = model
        .procedural_surfaces
        .iter()
        .find(|surface| surface.id == *construction)?;
    let ProceduralSurfaceDefinition::Revolution(revolution) = procedural.definition() else {
        return None;
    };
    let [start, end] = revolution.angular_interval().endpoints();
    if (end - start - TAU).abs() > 1e-9 {
        return None;
    }
    let origin = point3(revolution.axis_origin().get())?;
    let axis = unit(*revolution.axis_direction().as_raw());
    Some((origin, axis))
}

/// Rotate a NURBS control net by half a turn about an axis. Half a turn is exact: the axial part
/// stays and the radial part changes sign, so no trigonometric rounding enters the control points.
fn rotate_curve_pi(curve: &PortableCurve, origin: Vec3, axis: Vec3) -> Option<PortableCurve> {
    let rotate = |point: [f64; 3]| -> [f64; 3] {
        let vector = Vec3::new(point[0], point[1], point[2]) - origin;
        let axial = axis * vector.dot(axis);
        let rotated = axial - (vector - axial);
        [
            origin.x + rotated.x,
            origin.y + rotated.y,
            origin.z + rotated.z,
        ]
    };
    match curve {
        PortableCurve::Spline { knots, points } => Some(PortableCurve::Spline {
            knots: knots.clone(),
            points: points.iter().map(|point| rotate(*point)).collect(),
        }),
        PortableCurve::RationalSpline { knots, homogeneous } => {
            Some(PortableCurve::RationalSpline {
                knots: knots.clone(),
                homogeneous: homogeneous
                    .iter()
                    .map(|point| {
                        let rotated = rotate([point[0], point[1], point[2]]);
                        [rotated[0], rotated[1], rotated[2], point[3]]
                    })
                    .collect(),
            })
        }
        _ => None,
    }
}

/// Map one face carrier to the portable record, and report whether its natural normal is the
/// opposite of the IR surface normal (`NurbsSurface::normal_reversed`).
fn portable_surface(geometry: &SurfaceGeometry) -> Result<(PortableSurface, bool), String> {
    match geometry.solved() {
        Some(SolvedSurfaceGeometry::Plane(plane)) => {
            let origin =
                point3(plane.origin().get()).ok_or("面の平面の原点が有限ではありません")?;
            let normal = unit(*plane.frame().axis().as_raw());
            let u_axis = unit(*plane.frame().reference().as_raw());
            let v_axis = normal.cross(u_axis);
            Ok((
                PortableSurface::PlaneThrough {
                    origin: [origin.x, origin.y, origin.z],
                    u_point: add(origin, u_axis),
                    v_point: add(origin, v_axis),
                },
                false,
            ))
        }
        Some(SolvedSurfaceGeometry::Nurbs(nurbs)) => {
            let surface = nurbs_surface(nurbs)?;
            Ok((surface, nurbs.normal_reversed()))
        }
        Some(other) => Err(format!(
            "面のキャリアが未対応です（{}）",
            surface_kind(other)
        )),
        None => Err("面の形状（NURBS キャッシュ）がありません".into()),
    }
}

/// The exact NURBS surface record: polynomial stays polynomial, rational keeps every weight.
fn nurbs_surface(nurbs: &NurbsSurface) -> Result<PortableSurface, String> {
    let u_knots = nurbs.u_knots().as_slice().to_vec();
    let v_knots = nurbs.v_knots().as_slice().to_vec();
    if nurbs.u_count() < 2 || nurbs.v_count() < 2 {
        return Err("NURBS 面の制御点が 2×2 未満です".into());
    }
    if !clamped_domain(&u_knots, nurbs.u_degree() as usize, nurbs.u_count())
        || !clamped_domain(&v_knots, nurbs.v_degree() as usize, nurbs.v_count())
    {
        return Err(
            "クランプされていない NURBS 面は、定義域の外まで評価されるため未対応です".into(),
        );
    }
    let grid = nurbs.control_grid();
    match nurbs.weights() {
        Some(weights) => {
            let mut homogeneous = Vec::with_capacity(grid.len());
            for (row, row_weights) in grid.iter().zip(weights.iter()) {
                let mut out = Vec::with_capacity(row.len());
                for (point, weight) in row.iter().zip(row_weights.iter()) {
                    let weight = weight.get();
                    if !(weight.is_finite() && weight > 0.0) {
                        return Err("NURBS 面の有理重みが正の有限値ではありません".into());
                    }
                    let point = point.get();
                    out.push([point.x * weight, point.y * weight, point.z * weight, weight]);
                }
                homogeneous.push(out);
            }
            Ok(PortableSurface::RationalSpline {
                u_knots,
                v_knots,
                homogeneous,
            })
        }
        None => {
            let points = grid
                .into_iter()
                .map(|row| {
                    row.into_iter()
                        .map(|point| {
                            let point = point.get();
                            [point.x, point.y, point.z]
                        })
                        .collect()
                })
                .collect();
            Ok(PortableSurface::Spline {
                u_knots,
                v_knots,
                points,
            })
        }
    }
}

/// Whether a curve edge carries no length: a trim at a sphere pole or a cone apex.
fn singular_edge(lookup: &Lookup<'_>, edge: &Edge) -> bool {
    if edge.start != edge.end {
        return false;
    }
    match &edge.carrier {
        EdgeCarrier::Free | EdgeCarrier::Endpoints(_) => true,
        EdgeCarrier::Curve(id) | EdgeCarrier::Bounded(id, _) => {
            lookup.curve(id).is_ok_and(|curve| {
                matches!(
                    curve.geometry.solved(),
                    Some(SolvedCurveGeometry::Degenerate(_))
                )
            })
        }
    }
}

/// The exact curve record of one edge.
///
/// A carrier range that is the curve's own domain uses the whole curve unchanged, except a
/// full-domain two-pole degree-1 polynomial line outside the exporter's canonical `[0,0,1,1]`
/// record. A clamped such line is normalized to the exact analytic segment from `edge.start` to
/// `edge.end` only when its poles match those vertices in either order; otherwise the original
/// whole polynomial Spline is kept, so normalization never introduces a rejection. A proper
/// subrange is only represented when that is exact: a straight degree-1 segment becomes the exact
/// segment between the range's evaluated endpoints, and a circle or ellipse range becomes the
/// corresponding arc. Every other trimmed curve is refused; the whole curve is never substituted.
fn portable_edge_curve(
    model: &Model,
    lookup: &Lookup<'_>,
    edge: &Edge,
) -> Result<PortableCurve, String> {
    let (curve_id, range) = match &edge.carrier {
        EdgeCarrier::Curve(id) => (id, None),
        EdgeCarrier::Bounded(id, interval) => (id, Some(interval.endpoints())),
        EdgeCarrier::Free => return Err("曲線のない稜線は未対応です".into()),
        EdgeCarrier::Endpoints(_) => return Err("曲線のない稜線（端点のみ）は未対応です".into()),
    };
    let curve = lookup.curve(curve_id)?;
    let solved = curve
        .geometry
        .solved()
        .ok_or("稜線の曲線形状（NURBS キャッシュ）がありません")?;
    match solved {
        SolvedCurveGeometry::Line(_) => line_between_vertices(model, edge),
        SolvedCurveGeometry::Circle(circle) => circle_arc(circle, range),
        SolvedCurveGeometry::Ellipse(ellipse) => ellipse_arc(ellipse, range),
        SolvedCurveGeometry::Nurbs(nurbs) => {
            if range.is_some_and(|range| !whole_nurbs_domain(nurbs, range)) {
                return trimmed_nurbs_edge(model, edge, nurbs, range.expect("checked"));
            }
            if straight_whole_line_needs_normalizing(nurbs)
                && let Some(line) = whole_line_following_vertices(model, edge, nurbs)
            {
                return Ok(line);
            }
            nurbs_curve(nurbs)
        }
        SolvedCurveGeometry::Degenerate(_) => Err("長さのない退化した稜線は未対応です".into()),
        other => Err(format!(
            "稜線の曲線キャリアが未対応です（{}）",
            curve_kind(other)
        )),
    }
}

/// A clamped full-domain straight NURBS line in a domain other than the exporter's canonical
/// `[0, 0, 1, 1]` record is a candidate for its exact analytic segment. The canonical two-pole
/// record stays a polynomial `Spline` so writer-produced seams reimport unchanged.
fn straight_whole_line_needs_normalizing(nurbs: &NurbsCurve) -> bool {
    let canonical = [0.0_f64, 0.0, 1.0, 1.0];
    let knots = nurbs.knots().as_slice();
    nurbs.degree() == 1
        && nurbs.pole_count() == 2
        && !nurbs.periodic()
        && nurbs.pole_rows().weights().is_none()
        && clamped_domain(knots, nurbs.degree() as usize, nurbs.pole_count())
        && knots != canonical.as_slice()
}

/// The exact analytic segment from `edge.start` to `edge.end` for a clamped, non-canonical
/// full-domain polynomial line. Returns `None` unless the whole active domain is proven to be the
/// non-degenerate straight segment between the two poles and those poles match the edge's vertices
/// in either order; the caller then keeps the original Spline import unchanged.
fn whole_line_following_vertices(
    model: &Model,
    edge: &Edge,
    nurbs: &NurbsCurve,
) -> Option<PortableCurve> {
    let domain = cadmpeg_ir::eval::nurbs_curve_parameter_domain(nurbs)?.endpoints();
    if !(domain[0].is_finite() && domain[1].is_finite() && domain[0] < domain[1]) {
        return None;
    }
    let poles = nurbs.control_points();
    let (Some(first), Some(last)) = (poles.first(), poles.get(1)) else {
        return None;
    };
    let (first, last) = (point3(first.get())?, point3(last.get())?);
    let (start, end) = (
        vertex_position(model, &edge.start)?,
        vertex_position(model, &edge.end)?,
    );
    // A tolerance match would silently move the original carrier to the vertices.
    if first == last {
        return None;
    }
    let forward = first == start && last == end;
    let reversed = first == end && last == start;
    if !forward && !reversed {
        return None;
    }
    Some(PortableCurve::Line {
        start: [start.x, start.y, start.z],
        end: [end.x, end.y, end.z],
    })
}

/// Whitespace-separated warning pieces stay Japanese-first and name the exact unsupported case.
fn trimmed_nurbs_edge(
    model: &Model,
    edge: &Edge,
    nurbs: &NurbsCurve,
    range: [f64; 2],
) -> Result<PortableCurve, String> {
    if nurbs.degree() == 1
        && nurbs.pole_count() == 2
        && !nurbs.periodic()
        && nurbs.pole_rows().weights().is_none()
    {
        return trimmed_line(model, edge, nurbs, range);
    }
    Err(format!(
        "稜線が曲線の一部分（範囲 [{}, {}]）で、厳密な切り詰め表現がないため未対応です。\
         曲線全体で代用しません",
        number(range[0]),
        number(range[1])
    ))
}

/// A straight degree-1 NURBS subrange as the exact segment between the range's two points.
///
/// The interpolation is the polynomial B-spline's own affine parameter, so the two points are
/// exact; the edge's vertices must be those points (in either order) or the source range and its
/// topology disagree, and the range is refused instead of widened to the whole segment.
fn trimmed_line(
    model: &Model,
    edge: &Edge,
    nurbs: &NurbsCurve,
    range: [f64; 2],
) -> Result<PortableCurve, String> {
    let domain = cadmpeg_ir::eval::nurbs_curve_parameter_domain(nurbs)
        .ok_or("直線の NURBS 稜線の定義域が求まりません")?
        .endpoints();
    let poles = nurbs.control_points();
    let (Some(first), Some(last)) = (poles.first(), poles.get(1)) else {
        return Err("直線の NURBS 稜線の制御点が不足しています".into());
    };
    let at = |parameter: f64| -> Option<Vec3> {
        let t = (parameter - domain[0]) / (domain[1] - domain[0]);
        if !t.is_finite() {
            return None;
        }
        let first = point3(first.get())?;
        let last = point3(last.get())?;
        let point = if t == 0.0 {
            first
        } else if t == 1.0 {
            last
        } else {
            first + (last - first) * t
        };
        (point.x.is_finite() && point.y.is_finite() && point.z.is_finite()).then_some(point)
    };
    let (Some(start), Some(end)) = (at(range[0]), at(range[1])) else {
        return Err("直線の NURBS 稜線の範囲を評価できません".into());
    };
    let (Some(edge_start), Some(edge_end)) = (
        vertex_position(model, &edge.start),
        vertex_position(model, &edge.end),
    ) else {
        return Err("稜線の端点の座標が見つかりません".into());
    };
    let tolerance = 1e-9 * (1.0 + start.dist(end));
    let forward = start.dist(edge_start) <= tolerance && end.dist(edge_end) <= tolerance;
    let reversed = start.dist(edge_end) <= tolerance && end.dist(edge_start) <= tolerance;
    if !forward && !reversed {
        return Err(format!(
            "稜線の範囲 [{}, {}] の端点が稜線の頂点と一致しないため未対応です。\
             曲線全体で代用しません",
            number(range[0]),
            number(range[1])
        ));
    }
    Ok(PortableCurve::Line {
        start: [start.x, start.y, start.z],
        end: [end.x, end.y, end.z],
    })
}

fn line_between_vertices(model: &Model, edge: &Edge) -> Result<PortableCurve, String> {
    let start = vertex_position(model, &edge.start).ok_or("稜線の始点の座標が見つかりません")?;
    let end = vertex_position(model, &edge.end).ok_or("稜線の終点の座標が見つかりません")?;
    if start.dist(end) == 0.0 {
        return Err("長さのない直線の稜線は未対応です".into());
    }
    Ok(PortableCurve::Line {
        start: [start.x, start.y, start.z],
        end: [end.x, end.y, end.z],
    })
}

/// Map a circle edge range to its exact arc. The carrier is a circle, so a subrange is the arc
/// between its two angles; the frame is rotated to the range start and the angle span kept.
fn circle_arc(
    circle: &cadmpeg_ir::geometry::analytic::CircleCurve,
    range: Option<[f64; 2]>,
) -> Result<PortableCurve, String> {
    let (start, span) = arc_range(range)?;
    let frame = circle.frame();
    let axis = unit(*frame.axis().as_raw());
    let x_axis = unit(*frame.reference().as_raw());
    let y_axis = axis.cross(x_axis);
    let (sin, cos) = start.sin_cos();
    let rotated_x = x_axis * cos + y_axis * sin;
    let rotated_y = y_axis * cos - x_axis * sin;
    let center = circle.center().get();
    Ok(PortableCurve::CircleArc {
        frame: PortableFrame {
            origin: [center.x, center.y, center.z],
            x_axis: [rotated_x.x, rotated_x.y, rotated_x.z],
            y_axis: [rotated_y.x, rotated_y.y, rotated_y.z],
        },
        radius: circle.radius().get(),
        angle: [0.0, span],
    })
}

fn ellipse_arc(
    ellipse: &cadmpeg_ir::geometry::analytic::EllipseCurve,
    range: Option<[f64; 2]>,
) -> Result<PortableCurve, String> {
    let (start, span) = arc_range(range)?;
    let frame = ellipse.frame();
    let axis = unit(*frame.axis().as_raw());
    let major = unit(*frame.reference().as_raw());
    let minor_axis = axis.cross(major);
    let (sin, cos) = start.sin_cos();
    let rotated_major = major * cos + minor_axis * sin;
    let rotated_minor = minor_axis * cos - major * sin;
    let center = ellipse.center().get();
    Ok(PortableCurve::EllipseArc {
        frame: PortableFrame {
            origin: [center.x, center.y, center.z],
            x_axis: [rotated_major.x, rotated_major.y, rotated_major.z],
            y_axis: [rotated_minor.x, rotated_minor.y, rotated_minor.z],
        },
        radii: [ellipse.major_radius().get(), ellipse.minor_radius().get()],
        angle: [0.0, span],
    })
}

/// One full turn for an unbounded circle/ellipse carrier, otherwise the range's start and span.
fn arc_range(range: Option<[f64; 2]>) -> Result<(f64, f64), String> {
    let (start, span) = match range {
        None => (0.0, TAU),
        Some([start, end]) => (start, end - start),
    };
    if !(span.is_finite() && span > 0.0 && span <= TAU + 1e-12) {
        return Err(format!(
            "円弧の範囲が 1 回転を超えているか空です（範囲 [{}, {}]）",
            number(start),
            number(start + span)
        ));
    }
    Ok((start, span))
}

/// The exact NURBS curve record: polynomial stays polynomial, rational keeps every weight.
fn nurbs_curve(nurbs: &NurbsCurve) -> Result<PortableCurve, String> {
    let knots = nurbs.knots().as_slice().to_vec();
    if nurbs.periodic() {
        return Err("周期的な NURBS 稜線は未対応です".into());
    }
    if !clamped_domain(&knots, nurbs.degree() as usize, nurbs.pole_count()) {
        return Err(
            "クランプされていない NURBS 稜線は、定義域の外まで評価されるため未対応です".into(),
        );
    }
    match nurbs.pole_rows().weights() {
        Some(weights) => {
            let mut homogeneous = Vec::with_capacity(nurbs.pole_count());
            for (point, weight) in nurbs.control_points().iter().zip(weights.iter().copied()) {
                if !(weight.is_finite() && weight > 0.0) {
                    return Err("NURBS 稜線の有理重みが正の有限値ではありません".into());
                }
                let point = point.get();
                homogeneous.push([point.x * weight, point.y * weight, point.z * weight, weight]);
            }
            Ok(PortableCurve::RationalSpline { knots, homogeneous })
        }
        None => Ok(PortableCurve::Spline {
            knots,
            points: nurbs
                .control_points()
                .into_iter()
                .map(|point| {
                    let point = point.get();
                    [point.x, point.y, point.z]
                })
                .collect(),
        }),
    }
}

/// Whether `range` is the clamped curve's own domain (to float rounding).
fn whole_nurbs_domain(nurbs: &NurbsCurve, range: [f64; 2]) -> bool {
    let Some(domain) = cadmpeg_ir::eval::nurbs_curve_parameter_domain(nurbs) else {
        return false;
    };
    let domain = domain.endpoints();
    let scale = domain
        .iter()
        .chain(range.iter())
        .fold(1.0_f64, |scale, value| scale.max(value.abs()));
    (domain[0] - range[0]).abs() <= 1e-12 * scale && (domain[1] - range[1]).abs() <= 1e-12 * scale
}

/// A clamped knot vector, as the kernel adapter evaluates only its full domain.
fn clamped_domain(knots: &[f64], degree: usize, count: usize) -> bool {
    matches!(
        (knots.first(), knots.get(degree), knots.get(count), knots.last()),
        (Some(first), Some(lower), Some(upper), Some(last)) if first == lower && last == upper
    )
}

fn surface_kind(geometry: &SolvedSurfaceGeometry) -> &'static str {
    match geometry {
        SolvedSurfaceGeometry::Plane(_) => "平面",
        SolvedSurfaceGeometry::Cylinder(_) => "円柱面",
        SolvedSurfaceGeometry::Cone(_) => "円錐面",
        SolvedSurfaceGeometry::Sphere(_) => "球面",
        SolvedSurfaceGeometry::Torus(_) => "トーラス面",
        SolvedSurfaceGeometry::Nurbs(_) => "NURBS 面",
        SolvedSurfaceGeometry::Polygonal(_) => "ポリゴン面",
        SolvedSurfaceGeometry::Transformed(_) => "配置付き面",
        SolvedSurfaceGeometry::Unknown { .. } => "未知の面",
    }
}

fn curve_kind(geometry: &SolvedCurveGeometry) -> &'static str {
    match geometry {
        SolvedCurveGeometry::Line(_) => "直線",
        SolvedCurveGeometry::Circle(_) => "円",
        SolvedCurveGeometry::Ellipse(_) => "楕円",
        SolvedCurveGeometry::Parabola(_) => "放物線",
        SolvedCurveGeometry::Hyperbola(_) => "双曲線",
        SolvedCurveGeometry::Degenerate(_) => "退化曲線",
        SolvedCurveGeometry::Composite { .. } => "複合曲線",
        SolvedCurveGeometry::Nurbs(_) => "NURBS 曲線",
        SolvedCurveGeometry::Polyline(_) => "ポリライン",
        SolvedCurveGeometry::Transformed(_) => "配置付き曲線",
        SolvedCurveGeometry::Unknown { .. } => "未知の曲線",
    }
}

fn unit(vector: cadmpeg_ir::math::Vector3) -> Vec3 {
    Vec3::new(vector.x, vector.y, vector.z)
}

fn add(point: Vec3, direction: Vec3) -> [f64; 3] {
    [
        point.x + direction.x,
        point.y + direction.y,
        point.z + direction.z,
    ]
}

/// A number for a Japanese diagnostic without exposing the whole float debug form.
fn number(value: f64) -> String {
    format!("{value:.6}")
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
    curves_by_id: HashMap<&'a str, &'a cadmpeg_ir::geometry::Curve>,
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
        let mut curves_by_id = HashMap::new();
        for curve in &model.curves {
            curves_by_id.insert(curve.id.as_str(), curve);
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
            curves_by_id,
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

    fn curve(
        &self,
        id: &cadmpeg_ir::ids::CurveId,
    ) -> Result<&'a cadmpeg_ir::geometry::Curve, String> {
        self.curves_by_id
            .get(id.as_str())
            .copied()
            .ok_or_else(|| "稜線の曲線参照が壊れています".into())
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
    use cadmpeg_ir::geometry::analytic::{CylinderSurface, PlaneSurface};
    use cadmpeg_ir::geometry::nurbs::{NurbsPoleGrid, NurbsSurfaceAxis, WeightedPole3};
    use cadmpeg_ir::ids::{BodyId, FaceId, RegionId, ShellId, SurfaceId};
    use cadmpeg_ir::math::{Point3, Vector3};
    use cadmpeg_ir::scalar::NonZeroReal;
    use cadmpeg_ir::topology::{Body, Face, FaceLoops, ParameterInterval, Region, Shell};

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

    /// The first curved edge carrier (a Rhino circle is a degree-2 rational NURBS).
    fn first_curved_bounded_edge(model: &Model) -> Option<(usize, cadmpeg_ir::ids::CurveId)> {
        model.edges.iter().enumerate().find_map(|(index, edge)| {
            let EdgeCarrier::Bounded(id, _) = &edge.carrier else {
                return None;
            };
            let curve = model.curves.iter().find(|curve| curve.id == *id)?;
            match curve.geometry.solved()? {
                SolvedCurveGeometry::Nurbs(nurbs) if nurbs.degree() == 2 => {
                    Some((index, id.clone()))
                }
                _ => None,
            }
        })
    }

    /// A proper subrange of a curved NURBS carrier has no exact portable curve record, so the
    /// body is refused with a Japanese reason; the full curve is never substituted.
    #[test]
    fn a_bounded_curved_nurbs_edge_range_is_refused_not_widened() {
        let bytes = include_bytes!("../../tests/fixtures/rhino/cylinder_r5_h20_a80.3dm");
        let ir = decode_3dm_archive(bytes).expect("the Rhino cylinder decodes");
        let mut model = ir.model;
        let (index, id) =
            first_curved_bounded_edge(&model).expect("the cylinder has a circular NURBS edge");
        model.edges[index].carrier = EdgeCarrier::Bounded(
            id,
            ParameterInterval::new([0.25, 1.25]).expect("a finite increasing range"),
        );

        let reason = curved_brep(&model, &model.bodies[0])
            .expect_err("a partial curved edge has no exact representation");
        assert!(reason.contains("一部分"), "{reason}");
        assert!(reason.contains("曲線全体で代用しません"), "{reason}");
    }

    fn bounded_line_edge(model: &Model) -> Option<(usize, cadmpeg_ir::ids::CurveId)> {
        model.edges.iter().enumerate().find_map(|(index, edge)| {
            let EdgeCarrier::Bounded(id, _) = &edge.carrier else {
                return None;
            };
            let curve = model.curves.iter().find(|curve| curve.id == *id)?;
            match curve.geometry.solved()? {
                SolvedCurveGeometry::Nurbs(nurbs)
                    if nurbs.degree() == 1 && nurbs.pole_count() == 2 =>
                {
                    Some((index, id.clone()))
                }
                _ => None,
            }
        })
    }

    /// A full-domain line whose parameter direction is reversed against its edge vertices still
    /// becomes a Line oriented from `edge.start` to `edge.end`, never a Line pointing backwards.
    #[test]
    fn a_reversed_whole_line_is_oriented_from_edge_vertices() {
        let bytes = include_bytes!("../../tests/fixtures/rhino/cylinder_r5_h20_a80.3dm");
        let ir = decode_3dm_archive(bytes).expect("Rhino cylinder decodes");
        let mut model = ir.model;
        let (index, id) = bounded_line_edge(&model).expect("the cylinder has a straight seam");
        let edge = model.edges[index].clone();
        let expected_start = vertex_position(&model, &edge.start).expect("seam start");
        let expected_end = vertex_position(&model, &edge.end).expect("seam end");
        let (reversed_domain, reversed_start, reversed_end) = {
            let curve = model
                .curves
                .iter_mut()
                .find(|curve| curve.id == id)
                .expect("seam curve");
            let CurveGeometry::Solved(SolvedCurveGeometry::Nurbs(nurbs)) = &mut curve.geometry
            else {
                panic!("the seam is a NURBS curve");
            };
            assert_ne!(
                nurbs.knots().as_slice(),
                [0.0, 0.0, 1.0, 1.0].as_slice(),
                "the Rhino seam uses its own non-canonical domain"
            );
            // The archive's upper vertex is slightly off the original seam pole. Construct
            // an exact match here to exercise orientation independently of that discrepancy.
            *nurbs = NurbsCurve::from_lanes(
                1,
                nurbs.knots().as_slice().to_vec(),
                vec![
                    Point3::new(expected_start.x, expected_start.y, expected_start.z),
                    Point3::new(expected_end.x, expected_end.y, expected_end.z),
                ],
                None,
                false,
            )
            .expect("a seam with poles exactly at the vertices");
            nurbs.reverse_parameterization();
            let domain = cadmpeg_ir::eval::nurbs_curve_parameter_domain(nurbs)
                .expect("the reversed seam has a full domain")
                .endpoints();
            let poles = nurbs.control_points();
            let pole = |index: usize| point3(poles[index].get()).expect("finite reversed pole");
            (domain, pole(0), pole(1))
        };
        assert_eq!(
            (reversed_start, reversed_end),
            (expected_end, expected_start)
        );
        model.edges[index].carrier = EdgeCarrier::Bounded(
            id,
            ParameterInterval::new(reversed_domain).expect("reversed full domain"),
        );
        let brep = curved_brep(&model, &model.bodies[0]).expect("a reversed seam still maps");
        let shell = &brep.shells[0];
        let lines = shell
            .edges
            .iter()
            .filter(|edge| matches!(&edge.curve, PortableCurve::Line { .. }))
            .collect::<Vec<_>>();
        let [line] = lines.as_slice() else {
            panic!("one reversed seam normalizes to one Line");
        };
        let PortableCurve::Line { start, end } = &line.curve else {
            unreachable!("just selected a Line");
        };
        assert_eq!(
            *start,
            [expected_start.x, expected_start.y, expected_start.z],
            "line start follows edge.start"
        );
        assert_eq!(
            *end,
            [expected_end.x, expected_end.y, expected_end.z],
            "line end follows edge.end"
        );
        assert_eq!(
            (*start, *end),
            (
                shell.vertices[line.vertices[0] as usize],
                shell.vertices[line.vertices[1] as usize],
            ),
            "line follows the edge vertex order"
        );
    }

    /// The whole-line normalization must not introduce a rejection for a line whose vertices no
    /// longer match its poles: the previous polynomial Spline import is kept unchanged.
    #[test]
    fn a_whole_line_with_vertices_off_its_poles_keeps_the_spline() {
        for offset in [1.0e-3, 1.0e-10] {
            assert_seam_poles_preserved(offset);
        }
    }

    fn assert_seam_poles_preserved(offset: f64) {
        let bytes = include_bytes!("../../tests/fixtures/rhino/cylinder_r5_h20_a80.3dm");
        let ir = decode_3dm_archive(bytes).expect("Rhino cylinder decodes");
        let mut model = ir.model;
        let (index, id) = bounded_line_edge(&model).expect("the cylinder has a straight seam");
        let edge = model.edges[index].clone();
        let curve = model
            .curves
            .iter()
            .find(|curve| curve.id == id)
            .expect("seam curve");
        let CurveGeometry::Solved(SolvedCurveGeometry::Nurbs(nurbs)) = &curve.geometry else {
            panic!("the seam is a NURBS curve");
        };
        let knots = nurbs.knots().as_slice().to_vec();
        let points = nurbs
            .control_points()
            .into_iter()
            .map(|point| {
                let point = point.get();
                [point.x, point.y, point.z]
            })
            .collect::<Vec<_>>();
        assert_ne!(
            knots.as_slice(),
            [0.0, 0.0, 1.0, 1.0].as_slice(),
            "the Rhino seam uses its own non-canonical domain"
        );
        let point_id = model
            .vertices
            .iter()
            .find(|vertex| vertex.id == edge.start)
            .expect("seam start vertex")
            .point
            .clone();
        let point = model
            .points
            .iter_mut()
            .find(|point| point.id == point_id)
            .expect("seam start point");
        let position = point.position().get();
        assert_ne!(position.x + offset, position.x);
        point.set_position(finite_point([position.x + offset, position.y, position.z]));
        let brep = curved_brep(&model, &model.bodies[0])
            .expect("a mismatched vertex keeps the original Spline import");
        let shell = &brep.shells[0];
        assert!(
            shell
                .edges
                .iter()
                .all(|edge| !matches!(&edge.curve, PortableCurve::Line { .. })),
            "a line whose vertices disagree with its poles is not normalized"
        );
        let spline = shell
            .edges
            .iter()
            .find_map(|edge| match &edge.curve {
                PortableCurve::Spline {
                    knots: output_knots,
                    points: output_points,
                } => Some((output_knots, output_points)),
                _ => None,
            })
            .expect("the original polynomial Spline seam is kept");
        assert_eq!(spline.0.as_slice(), knots.as_slice(), "source knots stay");
        assert_eq!(spline.1.as_slice(), points.as_slice(), "source poles stay");
    }

    /// A proper subrange of a straight degree-1 NURBS is exact only when its evaluated endpoints
    /// are the edge's own vertices. A range that disagrees with the vertices is refused.
    #[test]
    fn a_bounded_line_range_that_disagrees_with_its_vertices_is_refused() {
        let bytes = include_bytes!("../../tests/fixtures/rhino/cylinder_r5_h20_a80.3dm");
        let ir = decode_3dm_archive(bytes).expect("the Rhino cylinder decodes");
        let mut model = ir.model;
        let (index, id) = model
            .edges
            .iter()
            .enumerate()
            .find_map(|(index, edge)| {
                let EdgeCarrier::Bounded(id, _) = &edge.carrier else {
                    return None;
                };
                let curve = model.curves.iter().find(|curve| curve.id == *id)?;
                match curve.geometry.solved()? {
                    SolvedCurveGeometry::Nurbs(nurbs)
                        if nurbs.degree() == 1 && nurbs.pole_count() == 2 =>
                    {
                        Some((index, id.clone()))
                    }
                    _ => None,
                }
            })
            .expect("the cylinder has a straight seam");
        model.edges[index].carrier = EdgeCarrier::Bounded(
            id,
            ParameterInterval::new([2.0, 6.0]).expect("a finite increasing range"),
        );

        let reason = curved_brep(&model, &model.bodies[0])
            .expect_err("a range that leaves its vertices is not the same edge");
        assert!(reason.contains("頂点と一致しない"), "{reason}");
        assert!(reason.contains("曲線全体で代用しません"), "{reason}");
    }

    /// Rhino's cylinder lateral face keeps the codec's exact rational revolution NURBS:
    /// 12 u knots, 9 u poles and the half-angle weights `1, cos(π/4), 1, ...`.
    #[test]
    fn a_rhino_cylinder_keeps_the_exact_revolution_nurbs() {
        let bytes = include_bytes!("../../tests/fixtures/rhino/cylinder_r5_h20_a80.3dm");
        let ir = decode_3dm_archive(bytes).expect("the Rhino cylinder decodes");
        let brep = curved_brep(&ir.model, &ir.model.bodies[0]).expect("the cylinder maps");
        let lateral = brep.shells[0]
            .faces
            .iter()
            .find_map(|face| match &face.surface {
                PortableSurface::RationalSpline {
                    u_knots,
                    v_knots,
                    homogeneous,
                } => Some((u_knots, v_knots, homogeneous)),
                _ => None,
            })
            .expect("the lateral face is a rational NURBS surface");
        let (u_knots, v_knots, homogeneous) = lateral;
        assert_eq!(u_knots.len(), 12, "a full turn is four quarter spans");
        assert_eq!(homogeneous.len(), 9, "degree 2 with four spans");
        assert_eq!(v_knots.len(), 4, "the profile is a degree-1 segment");
        assert!(homogeneous.iter().all(|row| row.len() == 2));
        let half_angle = std::f64::consts::FRAC_1_SQRT_2;
        assert_eq!(homogeneous[0][0][3], 1.0);
        assert!((homogeneous[1][0][3] - half_angle).abs() < 1e-15);
        assert_eq!(homogeneous[2][0][3], 1.0);
    }

    /// A plane carrier becomes the three exact points `PlaneThrough` keeps: the origin, one step
    /// along the reference axis, and one step along `normal × reference`.
    #[test]
    fn a_plane_carrier_maps_to_plane_through_points() {
        let plane = PlaneSurface::try_new(
            Point3::new(1.0, 2.0, 3.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        )
        .expect("an orthonormal plane frame");
        let geometry = SurfaceGeometry::Solved(SolvedSurfaceGeometry::Plane(plane));
        let (surface, reversed) = portable_surface(&geometry).expect("the plane maps");
        assert!(!reversed);
        let PortableSurface::PlaneThrough {
            origin,
            u_point,
            v_point,
        } = surface
        else {
            panic!("a plane must map to PlaneThrough");
        };
        assert_eq!(origin, [1.0, 2.0, 3.0]);
        assert_eq!(u_point, [2.0, 2.0, 3.0], "the reference axis is +x");
        assert_eq!(v_point, [1.0, 3.0, 3.0], "normal × reference is +y");
    }

    /// The exact endpoint branches still reject an overflowing intermediate evaluation
    /// instead of letting a non-finite point pass the vertex tolerance check.
    #[test]
    fn trimmed_nurbs_line_rejects_overflowing_range_evaluation() {
        use cadmpeg_ir::geometry::nurbs::NurbsPoles3;
        use cadmpeg_ir::ids::{EdgeId, PointId, VertexId};

        let mut ir = CadIr::empty();
        let point_id = PointId::mint("nodes:test:point#0").expect("point id");
        let vertex_id = VertexId::mint("nodes:test:vertex#0").expect("vertex id");
        ir.model.points.push(Point::new(
            point_id.clone(),
            finite_point([0.0, 0.0, 0.0]),
            None,
        ));
        ir.model.vertices.push(Vertex {
            id: vertex_id.clone(),
            point: point_id,
            tolerance: None,
        });
        let line = NurbsCurve::new(
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            NurbsPoles3::Polynomial {
                points: vec![
                    finite_point([0.0, 0.0, 0.0]),
                    finite_point([10.0, 0.0, 0.0]),
                ],
            },
            false,
        )
        .expect("degree-1 line");
        let edge = Edge {
            id: EdgeId::mint("nodes:test:edge#0").expect("edge id"),
            carrier: EdgeCarrier::Free,
            start: vertex_id.clone(),
            end: vertex_id,
            tolerance: None,
        };
        let error = trimmed_line(&ir.model, &edge, &line, [0.0, 1.0e308])
            .expect_err("an overflowing trimmed line must be refused");
        assert!(error.contains("評価できません"), "{error}");
    }

    /// A closed sphere face (one seam used twice) is split at the opposite meridian into two
    /// exact faces so the kernel can mesh it; the surface itself is unchanged.
    #[test]
    fn a_closed_sphere_face_is_split_into_two_exact_faces() {
        let bytes = include_bytes!("../../tests/fixtures/rhino/sphere_r5_a80.3dm");
        let ir = decode_3dm_archive(bytes).expect("the Rhino sphere decodes");
        let brep = curved_brep(&ir.model, &ir.model.bodies[0]).expect("the sphere maps");
        assert_eq!(brep.shells.len(), 1);
        assert_eq!(brep.shells[0].faces.len(), 2);
        assert_eq!(brep.shells[0].edges.len(), 2);
        assert_eq!(brep.shells[0].vertices.len(), 2);
        assert!(
            brep.shells[0]
                .faces
                .iter()
                .all(|face| matches!(face.surface, PortableSurface::RationalSpline { .. })),
            "both halves keep the same exact rational NURBS surface"
        );
        brep.validate()
            .expect("the split is a valid portable record");
    }
}
