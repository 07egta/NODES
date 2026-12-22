//! Exact single-cylinder `.3dm` export checks.
use cadmpeg_codec_rhino::RhinoCodec;
use cadmpeg_ir::codec::{Codec, DecodeOptions};
use cadmpeg_ir::eval::admission::EvaluationAdmission;
use cadmpeg_ir::eval::decode::{curve_point, nurbs_surface_point, pcurve_uv};
use cadmpeg_ir::geometry::{SolvedCurveGeometry, SolvedSurfaceGeometry, SurfaceGeometry};
use cadmpeg_ir::scalar::FiniteReal;
use cadmpeg_ir::topology::Sense;
use nodes::export_3dm::{encode_scene, write_scene};
use nodes::import::parse_3dm_breps;
use nodes::kernel_bridge::BrepValue;
use nodes::model::Mesh;
use solidcraft_geom::Vec3;
use solidcraft_geom::brep::{Brep, Curve as PortableCurve, Surface as PortableSurface};
use std::f64::consts::PI;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

const RHINO_CYLINDER: &[u8] = include_bytes!("fixtures/rhino/cylinder_r5_h20_a80.3dm");

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let number = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-export-3dm-cylinder-{}-{number}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temporary directory");
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn brep(body: solidcraft_kernel::Body) -> Arc<BrepValue> {
    Arc::new(BrepValue::new(body, &|| false).expect("B-rep"))
}

fn native_cylinder(base: Vec3, axis: Vec3, radius: f64, height: f64) -> Arc<BrepValue> {
    brep(solidcraft_kernel::cylinder(base, axis, radius, height).expect("cylinder"))
}

fn translated_cylinder(base: Vec3, axis: Vec3, radius: f64, height: f64) -> Arc<BrepValue> {
    let local =
        solidcraft_kernel::cylinder(Vec3::ZERO, axis, radius, height).expect("local cylinder");
    let moved = solidcraft_kernel::transform(&local, base, Vec3::ZERO, Vec3::Z, 0.0)
        .expect("translated cylinder");
    brep(moved)
}

fn mutated_cylinder(
    base: Vec3,
    axis: Vec3,
    radius: f64,
    height: f64,
    mutate: impl FnOnce(&mut Brep),
) -> Arc<BrepValue> {
    let source = native_cylinder(base, axis, radius, height);
    let (mut portable, _) = source
        .body()
        .inspection_topology()
        .expect("native topology");
    mutate(&mut portable);
    let body = solidcraft_kernel::from_portable_brep(portable).expect("mutated portable B-rep");
    brep(body)
}

fn first_rational_side_mut(brep: &mut Brep) -> &mut Vec<Vec<[f64; 4]>> {
    brep.shells[0]
        .faces
        .iter_mut()
        .find_map(|face| match &mut face.surface {
            PortableSurface::RationalSpline { homogeneous, .. } => Some(homogeneous),
            _ => None,
        })
        .expect("rational side surface")
}

fn first_rim_curve_mut(brep: &mut Brep) -> &mut PortableCurve {
    brep.shells[0]
        .edges
        .iter_mut()
        .find_map(|edge| {
            if matches!(&edge.curve, PortableCurve::RationalSpline { .. }) {
                Some(&mut edge.curve)
            } else {
                None
            }
        })
        .expect("rational rim curve")
}

fn reverse_first_rim_edge(brep: &mut Brep) {
    let mut first = None;
    for (index, edge) in brep.shells[0].edges.iter_mut().enumerate() {
        if let PortableCurve::RationalSpline { homogeneous, .. } = &mut edge.curve {
            homogeneous.reverse();
            edge.vertices.reverse();
            first = Some(index as u32);
            break;
        }
    }
    let first = first.expect("rational rim edge");
    for face in &mut brep.shells[0].faces {
        for loop_ in &mut face.loops {
            for use_ in loop_ {
                if use_.edge == first {
                    use_.forward = !use_.forward;
                }
            }
        }
    }
}

fn tilt_first_cap(brep: &mut Brep) {
    let mut tilted = false;
    for face in &mut brep.shells[0].faces {
        match &mut face.surface {
            PortableSurface::Plane { u_axis, .. } => {
                u_axis[2] = 0.2;
                tilted = true;
                break;
            }
            PortableSurface::PlaneThrough { u_point, .. } => {
                u_point[2] += 1.0;
                tilted = true;
                break;
            }
            _ => {}
        }
    }
    assert!(tilted, "one planar cap");
}

fn assert_measured(brep: &BrepValue, radius: f64, height: f64) {
    let measured = solidcraft_kernel::measure_mass(brep.body()).expect("cylinder measures");
    let want_volume = PI * radius * radius * height;
    let want_area = 2.0 * PI * radius * height + 2.0 * PI * radius * radius;
    assert!(
        (measured.volume - want_volume).abs() <= want_volume.abs() * 1.0e-3,
        "volume {} against {want_volume}",
        measured.volume
    );
    assert!(
        (measured.area - want_area).abs() <= want_area.abs() * 1.0e-3,
        "area {} against {want_area}",
        measured.area
    );
}

type SideSurfaceRecord = (Vec<f64>, Vec<f64>, Vec<Vec<[f64; 4]>>);

fn source_side_surfaces(brep: &BrepValue) -> Vec<SideSurfaceRecord> {
    let (source, _) = brep.body().inspection_topology().expect("source topology");
    source
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .filter_map(|face| match &face.surface {
            solidcraft_geom::brep::Surface::RationalSpline {
                u_knots,
                v_knots,
                homogeneous,
            } => Some((u_knots.clone(), v_knots.clone(), homogeneous.clone())),
            _ => None,
        })
        .collect()
}

fn output_side_surfaces(model: &cadmpeg_ir::document::Model) -> Vec<SideSurfaceRecord> {
    model
        .surfaces
        .iter()
        .filter_map(|surface| {
            let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) = &surface.geometry
            else {
                return None;
            };
            if nurbs.u_degree() != 2 || nurbs.v_degree() != 1 {
                return None;
            }
            let weights = nurbs.weights()?;
            let grid = nurbs.control_grid();
            let homogeneous = grid
                .iter()
                .zip(weights.iter())
                .map(|(row, weight_row)| {
                    row.iter()
                        .zip(weight_row.iter())
                        .map(|(point, weight)| {
                            let point = point.get();
                            let weight = weight.get();
                            [point.x * weight, point.y * weight, point.z * weight, weight]
                        })
                        .collect()
                })
                .collect();
            Some((
                nurbs.u_knots().as_slice().to_vec(),
                nurbs.v_knots().as_slice().to_vec(),
                homogeneous,
            ))
        })
        .collect()
}

/// The 3DM record stores Cartesian poles and weights separately, so a decoded rational control net
/// differs from the source homogeneous poles only by the floating-point roundoff of
/// dehomogenize -> multiply -> divide. Knots and weights stay bit-exact; pole positions are
/// compared within eight units of roundoff at their own scale.
fn rational_pole_grid_matches(source: &[Vec<[f64; 4]>], output: &[Vec<[f64; 4]>]) -> bool {
    source.len() == output.len()
        && source.iter().zip(output).all(|(source_row, output_row)| {
            source_row.len() == output_row.len()
                && source_row.iter().zip(output_row).all(|(&source, &output)| {
                    source[3].to_bits() == output[3].to_bits()
                        && (0..3).all(|axis| {
                            let expected = source[axis] / source[3];
                            let actual = output[axis] / output[3];
                            let scale = expected.abs().max(actual.abs()).max(1.0);
                            (expected - actual).abs() <= 8.0 * f64::EPSILON * scale
                        })
                })
        })
}

fn assert_source_sides_preserved(brep: &BrepValue, model: &cadmpeg_ir::document::Model) {
    let source = source_side_surfaces(brep);
    let output = output_side_surfaces(model);
    assert_eq!(
        source.len(),
        output.len(),
        "one output NURBS side per source side"
    );
    for (u_knots, v_knots, homogeneous) in source {
        assert!(
            output.iter().any(|(u, v, h)| {
                u == &u_knots && v == &v_knots && rational_pole_grid_matches(&homogeneous, h)
            }),
            "a source side NURBS was not copied exactly"
        );
    }
}

fn point_distance(actual: [f64; 3], expected: [f64; 3]) -> f64 {
    let dx = actual[0] - expected[0];
    let dy = actual[1] - expected[1];
    let dz = actual[2] - expected[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn model_vertex_position(
    model: &cadmpeg_ir::document::Model,
    vertex_id: &cadmpeg_ir::ids::VertexId,
) -> [f64; 3] {
    let vertex = model
        .vertices
        .iter()
        .find(|vertex| vertex.id == *vertex_id)
        .expect("vertex");
    let point = model
        .points
        .iter()
        .find(|point| point.id == vertex.point)
        .expect("vertex point");
    let position = point.position().get();
    [position.x, position.y, position.z]
}

fn source_seam_vertices_match_poles(brep: &BrepValue) -> bool {
    let (source, _) = brep
        .body()
        .inspection_topology()
        .expect("source cylinder topology");
    let shell = source.shells.first().expect("one source shell");
    let mut seams = 0usize;
    for edge in &shell.edges {
        let (start, end) = match &edge.curve {
            PortableCurve::Line { start, end } => (*start, *end),
            PortableCurve::Spline { points, .. } if points.len() == 2 => (points[0], points[1]),
            _ => continue,
        };
        seams += 1;
        let vertex_start = shell.vertices[edge.vertices[0] as usize];
        let vertex_end = shell.vertices[edge.vertices[1] as usize];
        if start != vertex_start || end != vertex_end {
            return false;
        }
    }
    seams == 2
}

fn assert_side_nurbs_contract(brep: &BrepValue, model: &cadmpeg_ir::document::Model) {
    let source = source_side_surfaces(brep);
    let output = model
        .surfaces
        .iter()
        .filter_map(|surface| {
            let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) = &surface.geometry
            else {
                return None;
            };
            (nurbs.u_degree() == 2 && nurbs.v_degree() == 1).then_some(nurbs)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        output.len(),
        source.len(),
        "one output rational side per source side"
    );
    for (u_knots, v_knots, homogeneous) in &source {
        assert!(
            output.iter().any(|nurbs| {
                let Some(weights) = nurbs.weights() else {
                    return false;
                };
                nurbs.u_degree() == 2
                    && nurbs.v_degree() == 1
                    && !nurbs.u_periodic()
                    && !nurbs.v_periodic()
                    && !nurbs.normal_reversed()
                    && nurbs.u_knots().as_slice() == u_knots.as_slice()
                    && nurbs.v_knots().as_slice() == v_knots.as_slice()
                    && nurbs.u_count() == homogeneous.len()
                    && nurbs.v_count() == homogeneous.first().map_or(0, Vec::len)
                    && weights.len() == homogeneous.len()
                    && weights.iter().zip(homogeneous).all(|(row, source_row)| {
                        row.len() == source_row.len()
                            && row
                                .iter()
                                .zip(source_row)
                                .all(|(weight, pole)| weight.get().to_bits() == pole[3].to_bits())
                    })
            }),
            "side NURBS must be degree 2x1, non-periodic, non-reversed, with source knots and weights"
        );
    }
}

fn output_cap_centers(model: &cadmpeg_ir::document::Model) -> Vec<[f64; 3]> {
    model
        .surfaces
        .iter()
        .filter_map(|surface| {
            let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) = &surface.geometry
            else {
                return None;
            };
            if nurbs.u_degree() != 1
                || nurbs.v_degree() != 1
                || nurbs.u_count() != 2
                || nurbs.v_count() != 2
            {
                return None;
            }
            let grid = nurbs.control_grid();
            let mut center = [0.0_f64; 3];
            let mut count = 0.0_f64;
            for point in grid.iter().flatten() {
                let point = point.get();
                center[0] += point.x;
                center[1] += point.y;
                center[2] += point.z;
                count += 1.0;
            }
            Some([center[0] / count, center[1] / count, center[2] / count])
        })
        .collect()
}

fn assert_cylinder_ir_geometry(
    model: &cadmpeg_ir::document::Model,
    base: [f64; 3],
    axis: [f64; 3],
    radius: f64,
    height: f64,
    tolerance: f64,
) {
    let top = [
        base[0] + axis[0] * height,
        base[1] + axis[1] * height,
        base[2] + axis[2] * height,
    ];
    let mut centers = output_cap_centers(model);
    assert_eq!(centers.len(), 2, "two planar degree-1 cap patches");
    for expected in [base, top] {
        let Some(index) = centers
            .iter()
            .position(|center| point_distance(*center, expected) <= tolerance)
        else {
            panic!("no cap center within {tolerance} of {expected:?}: {centers:?}");
        };
        centers.remove(index);
    }

    let mut bottom_vertices = 0usize;
    let mut top_vertices = 0usize;
    for vertex in &model.vertices {
        let point = model_vertex_position(model, &vertex.id);
        let delta = [point[0] - base[0], point[1] - base[1], point[2] - base[2]];
        let axial = delta[0] * axis[0] + delta[1] * axis[1] + delta[2] * axis[2];
        let radial_vector = [
            delta[0] - axis[0] * axial,
            delta[1] - axis[1] * axial,
            delta[2] - axis[2] * axial,
        ];
        let radial =
            (radial_vector[0].powi(2) + radial_vector[1].powi(2) + radial_vector[2].powi(2)).sqrt();
        if axial.abs() <= tolerance {
            bottom_vertices += 1;
        } else if (axial - height).abs() <= tolerance {
            top_vertices += 1;
        } else {
            panic!("vertex {point:?} is off both cap planes (axial {axial})");
        }
        assert!(
            (radial - radius).abs() <= tolerance,
            "vertex {point:?} has radius {radial}, expected {radius}"
        );
    }
    assert!(
        bottom_vertices > 0 && top_vertices > 0,
        "both cap boundaries must carry output vertices"
    );
    assert_eq!(bottom_vertices + top_vertices, model.vertices.len());
}

fn assert_rim_nurbs_contract(
    model: &cadmpeg_ir::document::Model,
    expected_rims: usize,
    expected_seams: usize,
) {
    let mut rims = 0usize;
    let mut seams = 0usize;
    for curve in &model.curves {
        let Some(SolvedCurveGeometry::Nurbs(nurbs)) = curve.geometry.solved() else {
            panic!("output cylinder edge curves are NURBS");
        };
        match nurbs.degree() {
            2 => {
                rims += 1;
                assert!(!nurbs.periodic(), "rim curves stay non-periodic");
                assert_eq!(
                    nurbs.knots().as_slice(),
                    &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    "rim span knots"
                );
                assert_eq!(nurbs.pole_count(), 3, "one rational quadratic rim span");
                let weights = nurbs.weights().expect("rim spans are rational");
                assert_eq!(weights.len(), 3);
                assert!(
                    weights
                        .iter()
                        .all(|weight| weight.get().is_finite() && weight.get() > 0.0),
                    "rim weights stay finite and positive"
                );
            }
            1 => {
                seams += 1;
                assert!(!nurbs.periodic(), "seam lines stay non-periodic");
                assert_eq!(
                    nurbs.knots().as_slice(),
                    &[0.0, 0.0, 1.0, 1.0],
                    "native seam knots"
                );
                assert_eq!(nurbs.pole_count(), 2, "seam line has two poles");
                assert!(nurbs.weights().is_none(), "seam line stays polynomial");
            }
            degree => panic!("unexpected cylinder edge curve degree {degree}"),
        }
    }
    assert_eq!(rims, expected_rims, "one rational curve per rim span");
    assert_eq!(seams, expected_seams, "one degree-1 curve per seam");
    assert_eq!(model.curves.len(), model.edges.len());
    assert_eq!(model.edges.len(), expected_rims + expected_seams);
    assert_eq!(model.vertices.len(), expected_rims);
}

fn assert_seams_follow_vertices(model: &cadmpeg_ir::document::Model, exact: bool, tolerance: f64) {
    let mut seams = 0usize;
    for curve in &model.curves {
        let Some(SolvedCurveGeometry::Nurbs(nurbs)) = curve.geometry.solved() else {
            continue;
        };
        if nurbs.degree() != 1 {
            continue;
        }
        seams += 1;
        let edge = model
            .edges
            .iter()
            .find(|edge| edge.carrier.curve() == Some(&curve.id))
            .expect("seam edge");
        let poles = nurbs.pole_rows().raw_points();
        assert_eq!(poles.len(), 2, "seam line has two poles");
        let pole_start = [poles[0].x, poles[0].y, poles[0].z];
        let pole_end = [poles[1].x, poles[1].y, poles[1].z];
        let vertex_start = model_vertex_position(model, &edge.start);
        let vertex_end = model_vertex_position(model, &edge.end);
        if exact {
            assert_eq!(pole_start, vertex_start, "seam start pole equals vertex");
            assert_eq!(pole_end, vertex_end, "seam end pole equals vertex");
        } else {
            assert!(point_distance(pole_start, vertex_start) <= tolerance);
            assert!(point_distance(pole_end, vertex_end) <= tolerance);
        }
    }
    assert_eq!(seams, 2, "two seam lines");
}

fn assert_cylinder_body(
    brep: &BrepValue,
    radius: f64,
    height: f64,
    faces: usize,
    edges: usize,
    vertices: usize,
) {
    assert_eq!(brep.face_count(), faces);
    assert_eq!(brep.edge_count(), edges);
    assert_eq!(brep.body().vertex_count(), vertices);
    assert_measured(brep, radius, height);
    assert!(brep.native_is_closed());
    assert!(brep.is_closed());
    assert!(!brep.body().is_mesh(), "never replaced by a mesh");
}

fn assert_reimported_cylinder_reexports(
    source: &Arc<BrepValue>,
    radius: f64,
    height: f64,
    faces: usize,
    edges: usize,
    vertices: usize,
) -> Arc<BrepValue> {
    let (first_bytes, first_summary) =
        encode_scene(&[], std::slice::from_ref(source)).expect("first cylinder export");
    assert_eq!(first_summary.meshes_written, 0);
    assert_eq!(first_summary.breps_written, 1);
    assert_eq!(first_summary.breps_skipped, 0);
    assert!(
        first_summary.warnings.is_empty(),
        "{:?}",
        first_summary.warnings
    );
    let first_decoded = RhinoCodec
        .decode(&mut Cursor::new(&first_bytes), &DecodeOptions::default())
        .expect("first cylinder archive decodes");
    let first_model = &first_decoded.ir().model;
    assert_eq!(first_model.faces.len(), faces);
    assert_eq!(first_model.edges.len(), edges);
    assert_eq!(first_model.vertices.len(), vertices);
    assert_source_sides_preserved(source, first_model);

    let mut first_import =
        parse_3dm_breps(&first_bytes, &|| false).expect("first cylinder export imports");
    assert_eq!(first_import.len(), 1);
    let first = Arc::new(first_import.remove(0));
    assert_cylinder_body(&first, radius, height, faces, edges, vertices);

    let (second_bytes, second_summary) =
        encode_scene(&[], std::slice::from_ref(&first)).expect("reimported cylinder re-exports");
    assert_eq!(second_summary.meshes_written, 0);
    assert_eq!(second_summary.breps_written, 1);
    assert_eq!(second_summary.breps_skipped, 0);
    assert!(
        second_summary.warnings.is_empty(),
        "{:?}",
        second_summary.warnings
    );
    let second_decoded = RhinoCodec
        .decode(&mut Cursor::new(&second_bytes), &DecodeOptions::default())
        .expect("second cylinder archive decodes");
    let second_model = &second_decoded.ir().model;
    assert_eq!(second_model.faces.len(), faces);
    assert_eq!(second_model.edges.len(), edges);
    assert_eq!(second_model.vertices.len(), vertices);
    assert_eq!(
        second_model.faces.len(),
        first_model.faces.len(),
        "face count stays stable across re-export"
    );
    assert_eq!(
        second_model.edges.len(),
        first_model.edges.len(),
        "edge count stays stable across re-export"
    );
    assert_eq!(
        second_model.vertices.len(),
        first_model.vertices.len(),
        "vertex count stays stable across re-export"
    );
    assert_source_sides_preserved(source, second_model);
    assert_source_sides_preserved(&first, second_model);

    let mut second_import =
        parse_3dm_breps(&second_bytes, &|| false).expect("second cylinder export imports");
    assert_eq!(second_import.len(), 1);
    let second = Arc::new(second_import.remove(0));
    assert_cylinder_body(&second, radius, height, faces, edges, vertices);
    second
}

fn cube_mesh() -> Mesh {
    Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
    }
}

fn box_brep() -> Arc<BrepValue> {
    let body = solidcraft_kernel::box_solid(Vec3::ZERO, Vec3::new(10.0, 20.0, 30.0)).expect("box");
    brep(body)
}

fn reimported_cylinder(base: Vec3, axis: Vec3, radius: f64, height: f64) -> Arc<BrepValue> {
    let source = native_cylinder(base, axis, radius, height);
    let (bytes, summary) =
        encode_scene(&[], std::slice::from_ref(&source)).expect("initial cylinder export");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.breps_skipped, 0);
    let mut imported = parse_3dm_breps(&bytes, &|| false).expect("initial cylinder imports");
    assert_eq!(imported.len(), 1);
    Arc::new(imported.remove(0))
}

fn mutated_reimported_cylinder(
    base: Vec3,
    axis: Vec3,
    radius: f64,
    height: f64,
    mutate: impl FnOnce(&mut Brep),
) -> Arc<BrepValue> {
    let source = reimported_cylinder(base, axis, radius, height);
    let (mut portable, _) = source
        .body()
        .inspection_topology()
        .expect("reimported topology");
    mutate(&mut portable);
    let body = solidcraft_kernel::from_portable_brep(portable).expect("mutated reimported B-rep");
    brep(body)
}

fn first_polynomial_cap_mut(brep: &mut Brep) -> &mut Vec<Vec<[f64; 3]>> {
    brep.shells[0]
        .faces
        .iter_mut()
        .find_map(|face| match &mut face.surface {
            PortableSurface::Spline { points, .. }
                if points.len() == 2 && points.iter().all(|row| row.len() == 2) =>
            {
                Some(points)
            }
            _ => None,
        })
        .expect("reimported polynomial cap patch")
}

fn first_polynomial_seam_mut(brep: &mut Brep) -> &mut PortableCurve {
    brep.shells[0]
        .edges
        .iter_mut()
        .find_map(|edge| match &mut edge.curve {
            PortableCurve::Spline { knots, points }
                if knots.len() == 4
                    && knots[0] == 0.0
                    && knots[1] == 0.0
                    && knots[2] == 1.0
                    && knots[3] == 1.0
                    && points.len() == 2 =>
            {
                Some(&mut edge.curve)
            }
            _ => None,
        })
        .expect("reimported polynomial seam line")
}

#[test]
fn native_and_translated_tilted_cylinders_round_trip_closed_exactly() {
    for (base, axis, radius, height, expected_edges, expected_vertices) in [
        (Vec3::ZERO, Vec3::Z, 5.0, 20.0, 10, 8),
        (
            Vec3::new(3.0, -2.0, 1.0),
            Vec3::new(0.6, 0.8, 0.0),
            2.5,
            7.0,
            18,
            16,
        ),
        (
            Vec3::new(-7.0, 4.0, 2.0),
            Vec3::new(0.0, 0.0, -1.0),
            1.25,
            3.5,
            18,
            16,
        ),
    ] {
        let source = native_cylinder(base, axis, radius, height);
        let (bytes, summary) =
            encode_scene(&[], std::slice::from_ref(&source)).expect("native cylinder encodes");
        assert_eq!(summary.meshes_written, 0);
        assert_eq!(summary.breps_written, 1);
        assert_eq!(summary.breps_skipped, 0);
        assert!(summary.warnings.is_empty(), "{:?}", summary.warnings);

        let decoded = RhinoCodec
            .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
            .expect("cylinder archive decodes");
        let model = &decoded.ir().model;
        assert_eq!(model.bodies.len(), 1);
        assert_eq!(model.tessellations.len(), 0);
        assert_eq!(model.faces.len(), 4, "two source side faces plus two caps");
        assert_eq!(
            model.edges.len(),
            expected_edges,
            "the rim spans follow the source side's Bezier spans"
        );
        assert_eq!(model.vertices.len(), expected_vertices);
        assert_eq!(model.pcurves.len(), model.coedges.len());
        assert_source_sides_preserved(&source, model);

        let imported = parse_3dm_breps(&bytes, &|| false).expect("cylinder reimports");
        assert_eq!(imported.len(), 1);
        let cylinder = &imported[0];
        assert_measured(cylinder, radius, height);
        assert!(cylinder.native_is_closed());
        assert!(cylinder.is_closed());
        assert!(!cylinder.body().is_mesh(), "never replaced by a mesh");
        assert_eq!(cylinder.face_count(), 4);
        assert_eq!(cylinder.edge_count(), expected_edges);
        assert_eq!(cylinder.body().vertex_count(), expected_vertices);
    }
}

#[test]
fn reimported_native_cylinders_reexport_with_stable_topology() {
    for (base, axis, radius, height, expected_edges, expected_vertices) in [
        (Vec3::ZERO, Vec3::Z, 5.0, 20.0, 10, 8),
        (
            Vec3::new(3.0, -2.0, 1.0),
            Vec3::new(0.6, 0.8, 0.0),
            2.5,
            7.0,
            18,
            16,
        ),
        (
            Vec3::new(-7.0, 4.0, 2.0),
            Vec3::new(0.0, 0.0, -1.0),
            1.25,
            3.5,
            18,
            16,
        ),
    ] {
        let source = native_cylinder(base, axis, radius, height);
        assert_reimported_cylinder_reexports(
            &source,
            radius,
            height,
            4,
            expected_edges,
            expected_vertices,
        );
    }
}

#[test]
fn reimported_polynomial_seam_lines_reexport() {
    for (base, axis, radius, height, expected_edges, expected_vertices) in [
        (Vec3::ZERO, Vec3::Z, 5.0, 20.0, 10, 8),
        (
            Vec3::new(3.0, -2.0, 1.0),
            Vec3::new(0.6, 0.8, 0.0),
            2.5,
            7.0,
            18,
            16,
        ),
    ] {
        let source = reimported_cylinder(base, axis, radius, height);
        let (topology, _) = source
            .body()
            .inspection_topology()
            .expect("reimported seam topology");
        let seams = topology.shells[0]
            .edges
            .iter()
            .filter(|edge| {
                matches!(
                    &edge.curve,
                    PortableCurve::Spline { knots, points }
                        if knots.len() == 4
                            && knots[0] == 0.0
                            && knots[1] == 0.0
                            && knots[2] == 1.0
                            && knots[3] == 1.0
                            && points.len() == 2
                )
            })
            .count();
        assert_eq!(
            seams, 2,
            "both reimported seams keep the exact polynomial line record"
        );
        let (bytes, summary) = encode_scene(&[], std::slice::from_ref(&source))
            .expect("reimported polynomial seams export");
        assert_eq!(summary.breps_written, 1);
        assert_eq!(summary.breps_skipped, 0);
        assert!(summary.warnings.is_empty(), "{:?}", summary.warnings);
        let imported = parse_3dm_breps(&bytes, &|| false).expect("seam round-trip imports");
        assert_eq!(imported.len(), 1);
        assert_cylinder_body(
            &imported[0],
            radius,
            height,
            4,
            expected_edges,
            expected_vertices,
        );
    }
}

#[test]
fn reimported_rhino_cylinder_reexports_with_stable_topology() {
    let imported = parse_3dm_breps(RHINO_CYLINDER, &|| false).expect("Rhino cylinder imports");
    let source = Arc::new(imported.into_iter().next().expect("one cylinder"));
    assert_reimported_cylinder_reexports(&source, 5.0, 20.0, 3, 9, 8);
}

#[test]
fn reimported_cylinder_in_mixed_scene_reexports_without_omissions() {
    let mesh = cube_mesh();
    let planar = box_brep();
    let source = native_cylinder(
        Vec3::new(3.0, -2.0, 1.0),
        Vec3::new(0.6, 0.8, 0.0),
        2.5,
        7.0,
    );
    let (initial_bytes, initial_summary) =
        encode_scene(&[], std::slice::from_ref(&source)).expect("initial cylinder export");
    assert_eq!(initial_summary.breps_written, 1);
    let mut initial_import =
        parse_3dm_breps(&initial_bytes, &|| false).expect("initial cylinder imports");
    assert_eq!(initial_import.len(), 1);
    let cylinder = Arc::new(initial_import.remove(0));
    assert_cylinder_body(&cylinder, 2.5, 7.0, 4, 18, 16);

    let first_breps = [Arc::clone(&planar), Arc::clone(&cylinder)];
    let (first_bytes, first_summary) =
        encode_scene(std::slice::from_ref(&mesh), &first_breps).expect("mixed scene encodes");
    assert_eq!(first_summary.meshes_written, 1);
    assert_eq!(first_summary.breps_written, 2);
    assert_eq!(first_summary.breps_skipped, 0);
    assert!(
        first_summary.warnings.is_empty(),
        "{:?}",
        first_summary.warnings
    );
    let first_decoded = RhinoCodec
        .decode(&mut Cursor::new(&first_bytes), &DecodeOptions::default())
        .expect("mixed scene archive decodes");
    let first_model = &first_decoded.ir().model;
    assert_eq!(first_model.bodies.len(), 2);
    assert_eq!(first_model.tessellations.len(), 1);
    assert_eq!(
        first_model.faces.len(),
        10,
        "six box faces plus four cylinder faces"
    );
    assert_eq!(
        first_model.edges.len(),
        30,
        "twelve box edges plus eighteen cylinder edges"
    );
    assert_source_sides_preserved(&source, first_model);

    let mut first_import = parse_3dm_breps(&first_bytes, &|| false).expect("mixed scene imports");
    assert_eq!(first_import.len(), 2);
    let index = first_import
        .iter()
        .position(|body| body.face_count() == 4 && body.edge_count() == 18)
        .expect("reimported cylinder in mixed scene");
    let imported = Arc::new(first_import.remove(index));
    assert_cylinder_body(&imported, 2.5, 7.0, 4, 18, 16);

    let second_breps = [Arc::clone(&planar), Arc::clone(&imported)];
    let (second_bytes, second_summary) =
        encode_scene(std::slice::from_ref(&mesh), &second_breps).expect("mixed scene re-exports");
    assert_eq!(second_summary.meshes_written, 1);
    assert_eq!(second_summary.breps_written, 2);
    assert_eq!(second_summary.breps_skipped, 0);
    assert!(
        second_summary.warnings.is_empty(),
        "{:?}",
        second_summary.warnings
    );
    let second_decoded = RhinoCodec
        .decode(&mut Cursor::new(&second_bytes), &DecodeOptions::default())
        .expect("second mixed scene archive decodes");
    let second_model = &second_decoded.ir().model;
    assert_eq!(second_model.bodies.len(), first_model.bodies.len());
    assert_eq!(
        second_model.tessellations.len(),
        first_model.tessellations.len()
    );
    assert_eq!(second_model.faces.len(), first_model.faces.len());
    assert_eq!(second_model.edges.len(), first_model.edges.len());
    assert_eq!(second_model.vertices.len(), first_model.vertices.len());
    assert_source_sides_preserved(&source, second_model);

    let mut second_import =
        parse_3dm_breps(&second_bytes, &|| false).expect("second mixed scene imports");
    assert_eq!(second_import.len(), 2);
    let index = second_import
        .iter()
        .position(|body| body.face_count() == 4 && body.edge_count() == 18)
        .expect("reimported cylinder in second mixed scene");
    let again = second_import.remove(index);
    assert_cylinder_body(&again, 2.5, 7.0, 4, 18, 16);
}

#[test]
fn far_origin_tilted_small_radius_reexports_without_false_rejection() {
    let base = Vec3::new(999_000.0, -999_000.0, 999_000.0);
    let axis = Vec3::new(0.6, 0.8, 0.0);
    let source = translated_cylinder(base, axis, 1.0, 2.0);
    let center = [base.x, base.y, base.z];
    let direction = [axis.x, axis.y, axis.z];
    let tolerance = 1.0e-6;
    let (first_bytes, first_summary) =
        encode_scene(&[], std::slice::from_ref(&source)).expect("far tilted cylinder encodes");
    assert_eq!(first_summary.breps_written, 1);
    assert_eq!(first_summary.breps_skipped, 0);
    assert!(
        first_summary.warnings.is_empty(),
        "{:?}",
        first_summary.warnings
    );
    let first_decoded = RhinoCodec
        .decode(&mut Cursor::new(&first_bytes), &DecodeOptions::default())
        .expect("first far tilted archive decodes");
    let first_model = &first_decoded.ir().model;
    assert_eq!(first_model.faces.len(), 4);
    assert_source_sides_preserved(&source, first_model);
    assert_side_nurbs_contract(&source, first_model);
    assert_rim_nurbs_contract(first_model, 16, 2);
    assert_cylinder_ir_geometry(first_model, center, direction, 1.0, 2.0, tolerance);
    assert_seams_follow_vertices(
        first_model,
        source_seam_vertices_match_poles(&source),
        tolerance,
    );
    let mut first_import =
        parse_3dm_breps(&first_bytes, &|| false).expect("far tilted cylinder imports");
    assert_eq!(first_import.len(), 1);
    let first = Arc::new(first_import.remove(0));
    assert_measured(&first, 1.0, 2.0);
    assert!(first.native_is_closed());
    assert!(first.is_closed());
    assert_eq!(first.face_count(), 4);
    assert_cylinder_body(&first, 1.0, 2.0, 4, 18, 16);

    let (second_bytes, second_summary) =
        encode_scene(&[], std::slice::from_ref(&first)).expect("far tilted cylinder re-exports");
    assert_eq!(second_summary.breps_written, 1);
    assert_eq!(second_summary.breps_skipped, 0);
    assert!(
        second_summary.warnings.is_empty(),
        "{:?}",
        second_summary.warnings
    );
    let second_decoded = RhinoCodec
        .decode(&mut Cursor::new(&second_bytes), &DecodeOptions::default())
        .expect("second far tilted archive decodes");
    let second_model = &second_decoded.ir().model;
    assert_eq!(second_model.faces.len(), 4);
    assert_source_sides_preserved(&source, second_model);
    assert_source_sides_preserved(&first, second_model);
    assert_side_nurbs_contract(&source, second_model);
    assert_rim_nurbs_contract(second_model, 16, 2);
    assert_cylinder_ir_geometry(second_model, center, direction, 1.0, 2.0, tolerance);
    assert_seams_follow_vertices(
        second_model,
        source_seam_vertices_match_poles(&first),
        tolerance,
    );
    let mut second_import =
        parse_3dm_breps(&second_bytes, &|| false).expect("second far tilted import");
    assert_eq!(second_import.len(), 1);
    let second = second_import.remove(0);
    assert_measured(&second, 1.0, 2.0);
    assert!(second.native_is_closed());
    assert!(second.is_closed());
    assert_eq!(second.face_count(), first.face_count());
    assert_eq!(second.edge_count(), first.edge_count());
    assert_eq!(second.body().vertex_count(), first.body().vertex_count());
    assert_cylinder_body(&second, 1.0, 2.0, 4, 18, 16);
}

fn side_pcurve_us(model: &cadmpeg_ir::document::Model) -> Vec<f64> {
    let mut us = Vec::new();
    for face in &model.faces {
        let Some(surface) = model
            .surfaces
            .iter()
            .find(|surface| surface.id == face.surface)
        else {
            continue;
        };
        let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) = &surface.geometry else {
            continue;
        };
        if nurbs.u_degree() != 2 || nurbs.v_degree() != 1 {
            continue;
        }
        for loop_id in face.loops.iter() {
            let Some(loop_) = model.loops.iter().find(|loop_| loop_.id == *loop_id) else {
                continue;
            };
            for coedge_id in loop_.coedges() {
                let Some(coedge) = model.coedges.iter().find(|coedge| coedge.id == *coedge_id)
                else {
                    continue;
                };
                let [pcurve_use] = coedge.pcurves.as_slice() else {
                    continue;
                };
                let Some(pcurve) = model
                    .pcurves
                    .iter()
                    .find(|pcurve| pcurve.id == pcurve_use.pcurve)
                else {
                    continue;
                };
                let Some(edge) = model.edges.iter().find(|edge| edge.id == coedge.edge) else {
                    continue;
                };
                let Some(range) = edge.carrier.param_range() else {
                    continue;
                };
                let [start, end] = range.finite_components();
                for parameter in [start.get(), end.get()] {
                    let uv = pcurve_uv(EvaluationAdmission::Standard, &pcurve.geometry, parameter)
                        .expect("side pcurve evaluates")
                        .get();
                    us.push(uv.u);
                }
            }
        }
    }
    us.sort_by(f64::total_cmp);
    us.dedup_by(|a, b| (*a - *b).abs() <= 1.0e-9);
    us
}

#[test]
fn tilted_six_pole_native_cylinder_keeps_source_sides_and_actual_intervals() {
    let source = native_cylinder(
        Vec3::new(3.0, -2.0, 1.0),
        Vec3::new(0.6, 0.8, 0.0),
        2.5,
        7.0,
    );
    let sides = source_side_surfaces(&source);
    assert_eq!(sides.len(), 2, "two native side surfaces");
    for (u_knots, v_knots, homogeneous) in &sides {
        assert_eq!(
            homogeneous.len(),
            6,
            "the generic half-circle side is six-pole"
        );
        assert_eq!(u_knots.len(), 9);
        assert_eq!(v_knots.len(), 4);
        assert!(
            u_knots[3] < u_knots[4] && u_knots[4] < u_knots[5],
            "the generic side has simple interior knots: {u_knots:?}"
        );
    }

    let (bytes, summary) =
        encode_scene(&[], std::slice::from_ref(&source)).expect("generic native cylinder encodes");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.breps_skipped, 0);
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("cylinder archive decodes");
    let model = &decoded.ir().model;
    assert_eq!(model.faces.len(), 4);
    assert_eq!(
        model.edges.len(),
        18,
        "sixteen quarter-ish rim spans plus two seams"
    );
    assert_eq!(model.vertices.len(), 16);
    assert_source_sides_preserved(&source, model);

    let us = side_pcurve_us(model);
    for expected in [0.0, 0.25, 0.5, 0.75, 1.0] {
        assert!(
            us.iter().any(|u| (*u - expected).abs() <= 1.0e-9),
            "side pcurves use the original U interval {expected}: {us:?}"
        );
    }

    let imported = parse_3dm_breps(&bytes, &|| false).expect("cylinder reimports");
    assert_measured(&imported[0], 2.5, 7.0);
}

#[test]
fn source_cylinder_topologies_are_structural_and_stable() {
    let native = native_cylinder(Vec3::ZERO, Vec3::Z, 5.0, 20.0);
    let (native_source, _) = native
        .body()
        .inspection_topology()
        .expect("native topology");
    assert_eq!(native_source.shells.len(), 1);
    let native_shell = &native_source.shells[0];
    assert_eq!(native_shell.faces.len(), 4);
    assert_eq!(native_shell.edges.len(), 6);
    assert_eq!(native_shell.vertices.len(), 4);
    assert_eq!(
        native_shell
            .faces
            .iter()
            .filter(|face| matches!(
                &face.surface,
                solidcraft_geom::brep::Surface::RationalSpline { .. }
            ))
            .count(),
        2,
        "two half-cylinder side surfaces"
    );
    assert_eq!(
        native_shell
            .edges
            .iter()
            .filter(|edge| matches!(&edge.curve, solidcraft_geom::brep::Curve::Line { .. }))
            .count(),
        2,
        "two seam lines"
    );

    let rhino = parse_3dm_breps(RHINO_CYLINDER, &|| false).expect("Rhino cylinder imports");
    let (rhino_source, _) = rhino[0]
        .body()
        .inspection_topology()
        .expect("Rhino cylinder topology");
    assert_eq!(rhino_source.shells.len(), 1);
    let rhino_shell = &rhino_source.shells[0];
    assert_eq!(rhino_shell.faces.len(), 3);
    assert_eq!(rhino_shell.edges.len(), 3);
    assert_eq!(rhino_shell.vertices.len(), 2);
    assert_eq!(
        rhino_shell
            .faces
            .iter()
            .filter(|face| matches!(
                &face.surface,
                solidcraft_geom::brep::Surface::RationalSpline { .. }
            ))
            .count(),
        1,
        "one full-cylinder side surface"
    );
    assert_eq!(
        rhino_shell
            .edges
            .iter()
            .filter(|edge| {
                matches!(&edge.curve, PortableCurve::Spline { knots, points }
                    if knots.as_slice() == [0.0, 0.0, 20.0, 20.0]
                        && points.as_slice() == [[5.0, 0.0, 0.0], [5.0, 0.0, 20.0]])
            })
            .count(),
        1,
        "the seam keeps its original poles and knots despite the slightly offset vertex"
    );
}

#[test]
fn every_cylinder_pcurve_tracks_its_directed_trim() {
    let source = native_cylinder(Vec3::ZERO, Vec3::Z, 5.0, 20.0);
    let (bytes, _) = encode_scene(&[], std::slice::from_ref(&source)).expect("cylinder encodes");
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("cylinder archive decodes");
    let model = &decoded.ir().model;
    let mut checked = 0usize;
    for face in &model.faces {
        let surface = model
            .surfaces
            .iter()
            .find(|surface| surface.id == face.surface)
            .expect("face surface");
        let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) = &surface.geometry else {
            panic!("cylinder side and caps are NURBS carriers");
        };
        let u_count = nurbs.u_count();
        let v_count = nurbs.v_count();
        let u_domain = [
            nurbs.u_knots()[nurbs.u_degree() as usize],
            nurbs.u_knots()[u_count],
        ];
        let v_domain = [
            nurbs.v_knots()[nurbs.v_degree() as usize],
            nurbs.v_knots()[v_count],
        ];
        for loop_id in face.loops.iter() {
            let loop_ = model
                .loops
                .iter()
                .find(|loop_| loop_.id == *loop_id)
                .expect("face loop");
            for coedge_id in loop_.coedges() {
                let coedge = model
                    .coedges
                    .iter()
                    .find(|coedge| coedge.id == *coedge_id)
                    .expect("loop coedge");
                let [pcurve_use] = coedge.pcurves.as_slice() else {
                    panic!("every coedge carries one pcurve");
                };
                let pcurve = model
                    .pcurves
                    .iter()
                    .find(|pcurve| pcurve.id == pcurve_use.pcurve)
                    .expect("pcurve");
                let edge = model
                    .edges
                    .iter()
                    .find(|edge| edge.id == coedge.edge)
                    .expect("coedge edge");
                let curve_id = edge.carrier.curve().expect("edge curve");
                let curve = model
                    .curves
                    .iter()
                    .find(|curve| curve.id == *curve_id)
                    .expect("curve");
                let [start, end] = edge
                    .carrier
                    .param_range()
                    .expect("bounded edge")
                    .finite_components();
                let (start, end) = (start.get(), end.get());
                for parameter in [start, (start + end) / 2.0, end] {
                    let uv = pcurve_uv(EvaluationAdmission::Standard, &pcurve.geometry, parameter)
                        .expect("pcurve evaluates")
                        .get();
                    assert!(
                        u_domain[0] <= uv.u && uv.u <= u_domain[1],
                        "U {} leaves {:?}",
                        uv.u,
                        u_domain
                    );
                    assert!(
                        v_domain[0] <= uv.v && uv.v <= v_domain[1],
                        "V {} leaves {:?}",
                        uv.v,
                        v_domain
                    );
                    let mapped =
                        nurbs_surface_point(EvaluationAdmission::Standard, nurbs, uv.u, uv.v)
                            .expect("surface evaluates")
                            .get();
                    let curve_parameter = if coedge.sense == Sense::Forward {
                        parameter
                    } else {
                        cadmpeg_ir::math::reflect_parameter(
                            FiniteReal::new(parameter).expect("finite"),
                            FiniteReal::new(start).expect("finite"),
                            FiniteReal::new(end).expect("finite"),
                        )
                        .expect("reversed edge parameter")
                        .get()
                    };
                    let on_edge = curve_point(
                        EvaluationAdmission::Standard,
                        &curve.geometry,
                        curve_parameter,
                    )
                    .expect("edge curve evaluates")
                    .get();
                    let distance = cadmpeg_ir::math::Point3::distance(mapped, on_edge);
                    assert!(distance <= 1.0e-9, "pcurve misses its edge by {distance}");
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, model.coedges.len());
}

#[test]
fn rhino_fixture_cylinder_round_trips_through_native_export() {
    let mut imported = parse_3dm_breps(RHINO_CYLINDER, &|| false).expect("Rhino cylinder imports");
    assert_eq!(imported.len(), 1);
    let source = Arc::new(imported.remove(0));
    assert_eq!(source.face_count(), 3);
    assert_eq!(source.edge_count(), 3);
    let (bytes, summary) =
        encode_scene(&[], std::slice::from_ref(&source)).expect("Rhino-sourced cylinder encodes");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.breps_skipped, 0);
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("Rhino cylinder archive decodes");
    let model = &decoded.ir().model;
    assert_eq!(model.faces.len(), 3, "one full side plus two caps");
    assert_eq!(model.edges.len(), 9, "eight quarter rims plus one seam");
    assert_eq!(model.vertices.len(), 8);
    let seam = model
        .curves
        .iter()
        .find_map(|curve| match curve.geometry.solved()? {
            SolvedCurveGeometry::Nurbs(nurbs) if nurbs.degree() == 1 => Some(nurbs),
            _ => None,
        })
        .expect("the output seam");
    assert_eq!(seam.knots().as_slice(), &[0.0, 0.0, 20.0, 20.0]);
    assert_eq!(
        seam.pole_rows().raw_points(),
        [
            cadmpeg_ir::math::Point3::new(5.0, 0.0, 0.0),
            cadmpeg_ir::math::Point3::new(5.0, 0.0, 20.0),
        ]
    );

    let again = parse_3dm_breps(&bytes, &|| false).expect("exported Rhino cylinder reimports");
    assert_eq!(again.len(), 1);
    assert_measured(&again[0], 5.0, 20.0);
    assert!(again[0].native_is_closed());
    assert!(again[0].is_closed());
    assert!(!again[0].body().is_mesh());
}

#[test]
fn a_non_cylinder_curved_brep_is_still_refused_without_a_mesh() {
    let sphere = brep(solidcraft_kernel::sphere(Vec3::ZERO, 5.0).expect("sphere"));
    let error = encode_scene(&[], std::slice::from_ref(&sphere))
        .expect_err("sphere is not a structurally proven cylinder");
    assert!(error.contains("曲面"), "{error}");
    let directory = TempDir::new();
    let path = directory.file("sphere.3dm");
    let error =
        write_scene(&path, &[], std::slice::from_ref(&sphere)).expect_err("sphere is refused");
    assert!(error.contains("曲面"), "{error}");
    assert!(!path.exists(), "a refused curved body leaves no file");
}

#[test]
fn cylinder_export_is_byte_identical_across_calls() {
    let cylinder = native_cylinder(
        Vec3::new(3.0, -2.0, 1.0),
        Vec3::new(0.6, 0.8, 0.0),
        2.5,
        7.0,
    );
    let first = encode_scene(&[], std::slice::from_ref(&cylinder)).expect("first encode");
    for _ in 0..5 {
        let again = encode_scene(&[], std::slice::from_ref(&cylinder)).expect("repeat encode");
        assert_eq!(first.0, again.0, "IDs and bytes stay deterministic");
    }
}

#[test]
fn rhino_cylinder_export_is_byte_identical_across_calls() {
    let imported = parse_3dm_breps(RHINO_CYLINDER, &|| false).expect("Rhino cylinder imports");
    let source = Arc::new(imported.into_iter().next().expect("one cylinder"));
    let first = encode_scene(&[], std::slice::from_ref(&source)).expect("first encode");
    for _ in 0..5 {
        let again = encode_scene(&[], std::slice::from_ref(&source)).expect("repeat encode");
        assert_eq!(first.0, again.0, "Rhino-sourced IDs stay deterministic");
    }
}

#[test]
fn far_origin_cylinder_round_trips_with_local_tolerance() {
    let base = Vec3::new(999_000.0, -999_000.0, 999_000.0);
    let axis = Vec3::Z;
    let source = native_cylinder(base, axis, 2.5, 7.0);
    let center = [base.x, base.y, base.z];
    let direction = [axis.x, axis.y, axis.z];
    let tolerance = 1.0e-6;
    let (bytes, summary) =
        encode_scene(&[], std::slice::from_ref(&source)).expect("far-origin cylinder encodes");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.breps_skipped, 0);
    assert!(summary.warnings.is_empty(), "{:?}", summary.warnings);
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("far-origin archive decodes");
    let model = &decoded.ir().model;
    assert_eq!(model.faces.len(), 4);
    assert_source_sides_preserved(&source, model);
    assert_side_nurbs_contract(&source, model);
    assert_rim_nurbs_contract(model, 8, 2);
    assert_cylinder_ir_geometry(model, center, direction, 2.5, 7.0, tolerance);
    assert_seams_follow_vertices(model, source_seam_vertices_match_poles(&source), tolerance);
    let mut imported = parse_3dm_breps(&bytes, &|| false).expect("far-origin cylinder reimports");
    assert_eq!(imported.len(), 1);
    assert_measured(&imported[0], 2.5, 7.0);
    assert!(imported[0].native_is_closed());
    assert_cylinder_body(&imported[0], 2.5, 7.0, 4, 10, 8);

    let first = Arc::new(imported.remove(0));
    let (second_bytes, second_summary) =
        encode_scene(&[], std::slice::from_ref(&first)).expect("far-origin re-export");
    assert_eq!(second_summary.breps_written, 1);
    assert_eq!(second_summary.breps_skipped, 0);
    assert!(
        second_summary.warnings.is_empty(),
        "{:?}",
        second_summary.warnings
    );
    let second_decoded = RhinoCodec
        .decode(&mut Cursor::new(&second_bytes), &DecodeOptions::default())
        .expect("second far-origin archive decodes");
    let second_model = &second_decoded.ir().model;
    assert_eq!(second_model.faces.len(), 4);
    assert_source_sides_preserved(&source, second_model);
    assert_source_sides_preserved(&imported[0], second_model);
    assert_side_nurbs_contract(&source, second_model);
    assert_rim_nurbs_contract(second_model, 8, 2);
    assert_cylinder_ir_geometry(second_model, center, direction, 2.5, 7.0, tolerance);
    assert_seams_follow_vertices(
        second_model,
        source_seam_vertices_match_poles(&imported[0]),
        tolerance,
    );
    let mut second_import =
        parse_3dm_breps(&second_bytes, &|| false).expect("second far-origin import");
    assert_eq!(second_import.len(), 1);
    assert_measured(&second_import[0], 2.5, 7.0);
    assert!(second_import[0].native_is_closed());
    assert_cylinder_body(&second_import[0], 2.5, 7.0, 4, 10, 8);
}

#[test]
fn same_topology_non_circular_side_is_refused() {
    let source = mutated_cylinder(Vec3::ZERO, Vec3::Z, 5.0, 20.0, |brep| {
        let side = first_rational_side_mut(brep);
        for row in side {
            let weight = row[1][3];
            row[1][0] += weight * 0.1;
        }
    });
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("a same-count ellipse is not a circular arc");
    assert!(error.contains("円柱") || error.contains("円弧"), "{error}");
}

#[test]
fn same_topology_tapered_side_is_refused() {
    let source = mutated_cylinder(Vec3::ZERO, Vec3::Z, 5.0, 20.0, |brep| {
        let side = first_rational_side_mut(brep);
        for row in side {
            row[1][0] *= 0.5;
            row[1][1] *= 0.5;
        }
    });
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("different bottom and top radii are not a cylinder");
    assert!(error.contains("円柱") || error.contains("半径"), "{error}");
}

#[test]
fn same_topology_skew_cap_is_refused() {
    let source = mutated_cylinder(Vec3::ZERO, Vec3::Z, 5.0, 20.0, tilt_first_cap);
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("a cap not perpendicular to the axis is not a cylinder");
    assert!(
        error.contains("円柱") || error.contains("キャップ"),
        "{error}"
    );
}

#[test]
fn same_topology_bulging_rim_is_refused() {
    let source = mutated_cylinder(Vec3::ZERO, Vec3::Z, 5.0, 20.0, |brep| {
        let curve = first_rim_curve_mut(brep);
        let PortableCurve::RationalSpline { homogeneous, .. } = curve else {
            panic!("rational rim");
        };
        let weight = homogeneous[1][3];
        homogeneous[1][0] += weight * 0.05;
    });
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("a rim with the same endpoints but a different control is refused");
    assert!(
        error.contains("円柱") || error.contains("リム") || error.contains("境界"),
        "{error}"
    );
}

#[test]
fn rim_knot_spacing_mismatch_is_refused() {
    let source = mutated_cylinder(Vec3::ZERO, Vec3::Z, 5.0, 20.0, |brep| {
        let curve = first_rim_curve_mut(brep);
        let PortableCurve::RationalSpline { knots, .. } = curve else {
            panic!("rational rim");
        };
        assert_eq!(knots.len(), 8, "canonical half-circle knots");
        knots[3] = 0.4;
        knots[4] = 0.4;
    });
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("a different rim knot spacing changes the source rim");
    assert!(
        error.contains("円柱") || error.contains("ノット") || error.contains("リム"),
        "{error}"
    );
}

#[test]
fn normalized_rim_knots_are_accepted() {
    let source = mutated_cylinder(Vec3::ZERO, Vec3::Z, 5.0, 20.0, |brep| {
        let curve = first_rim_curve_mut(brep);
        let PortableCurve::RationalSpline { knots, .. } = curve else {
            panic!("rational rim");
        };
        for knot in knots.iter_mut() {
            *knot *= 2.0;
        }
    });
    let (_, summary) = encode_scene(&[], std::slice::from_ref(&source))
        .expect("an affine-scaled rim parameter must be accepted");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.breps_skipped, 0);
}

#[test]
fn reversed_rim_control_order_is_accepted() {
    let source = mutated_cylinder(Vec3::ZERO, Vec3::Z, 5.0, 20.0, reverse_first_rim_edge);
    let (_, summary) = encode_scene(&[], std::slice::from_ref(&source))
        .expect("a reversed rim control order must still match the same side boundary");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.breps_skipped, 0);
}

#[test]
fn split_rim_control_mismatch_is_refused() {
    let source =
        mutated_reimported_cylinder(Vec3::ZERO, Vec3::new(0.6, 0.8, 0.0), 2.5, 7.0, |brep| {
            let curve = first_rim_curve_mut(brep);
            let PortableCurve::RationalSpline { homogeneous, .. } = curve else {
                panic!("rational split rim");
            };
            let weight = homogeneous[1][3];
            homogeneous[1][0] += weight * 0.05;
        });
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("a split rim that differs from its side span must be refused");
    assert!(error.contains("円柱") || error.contains("リム"), "{error}");
}

#[test]
fn split_cap_patch_off_plane_is_refused() {
    let source =
        mutated_reimported_cylinder(Vec3::ZERO, Vec3::new(0.6, 0.8, 0.0), 2.5, 7.0, |brep| {
            let mut bowed = false;
            for face in &mut brep.shells[0].faces {
                let PortableSurface::Spline {
                    u_knots,
                    v_knots,
                    points,
                } = &mut face.surface
                else {
                    continue;
                };
                if u_knots.len() == 4
                    && v_knots.len() == 4
                    && points.len() == 2
                    && points.iter().all(|row| row.len() == 2)
                {
                    points[1][1][2] += 0.01;
                    bowed = true;
                    break;
                }
            }
            assert!(bowed, "one degree-1 cap patch");
        });
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("a non-planar reimported cap patch must be refused");
    assert!(
        error.contains("円柱") || error.contains("キャップ") || error.contains("平面"),
        "{error}"
    );
}

#[test]
fn malformed_polynomial_seam_is_refused() {
    let non_linear =
        mutated_reimported_cylinder(Vec3::ZERO, Vec3::new(0.6, 0.8, 0.0), 2.5, 7.0, |brep| {
            let curve = first_polynomial_seam_mut(brep);
            let (a, b) = match &*curve {
                PortableCurve::Spline { points, .. } => (points[0], points[1]),
                _ => panic!("polynomial seam"),
            };
            let middle = [
                (a[0] + b[0]) * 0.5 + 0.05,
                (a[1] + b[1]) * 0.5,
                (a[2] + b[2]) * 0.5,
            ];
            *curve = PortableCurve::Spline {
                knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                points: vec![a, middle, b],
            };
        });
    let error = encode_scene(&[], std::slice::from_ref(&non_linear))
        .expect_err("a curved polynomial seam must be refused");
    assert!(
        error.contains("シーム") || error.contains("円柱"),
        "{error}"
    );

    let piecewise_linear =
        mutated_reimported_cylinder(Vec3::ZERO, Vec3::new(0.6, 0.8, 0.0), 2.5, 7.0, |brep| {
            let curve = first_polynomial_seam_mut(brep);
            let PortableCurve::Spline { knots, points } = curve else {
                panic!("polynomial seam");
            };
            let (a, b) = (points[0], points[1]);
            let middle = std::array::from_fn(|axis| a[axis] + (b[axis] - a[axis]) * 0.25);
            *knots = vec![0.0, 0.0, 0.5, 1.0, 1.0];
            points.insert(1, middle);
        });
    let error = encode_scene(&[], std::slice::from_ref(&piecewise_linear))
        .expect_err("a seam with piecewise-linear parameterization must be refused");
    assert!(
        error.contains("シーム") || error.contains("円柱"),
        "{error}"
    );

    let reversed_endpoints =
        mutated_reimported_cylinder(Vec3::ZERO, Vec3::new(0.6, 0.8, 0.0), 2.5, 7.0, |brep| {
            let curve = first_polynomial_seam_mut(brep);
            let PortableCurve::Spline { points, .. } = curve else {
                panic!("polynomial seam");
            };
            points.reverse();
        });
    let error = encode_scene(&[], std::slice::from_ref(&reversed_endpoints))
        .expect_err("a seam curve reversed against its edge vertices must be refused");
    assert!(
        error.contains("シーム") || error.contains("円柱"),
        "{error}"
    );
}

#[test]
fn folded_planar_cap_patch_is_refused() {
    let source =
        mutated_reimported_cylinder(Vec3::ZERO, Vec3::new(0.6, 0.8, 0.0), 2.5, 7.0, |brep| {
            let points = first_polynomial_cap_mut(brep);
            let p00 = points[0][0];
            let p01 = points[0][1];
            let p10 = points[1][0];
            let p11 = points[1][1];
            points[0][1] = p10;
            points[1][0] = p11;
            points[1][1] = p01;
            points[0][0] = p00;
        });
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("a folded planar cap patch must be refused");
    assert!(
        error.contains("キャップ") || error.contains("円柱") || error.contains("矩形"),
        "{error}"
    );
}

#[test]
fn undersized_cap_patch_extents_are_refused() {
    let source =
        mutated_reimported_cylinder(Vec3::ZERO, Vec3::new(0.6, 0.8, 0.0), 2.5, 7.0, |brep| {
            let points = first_polynomial_cap_mut(brep);
            let mut center = [0.0_f64; 3];
            for point in points.iter().flatten() {
                for (sum, value) in center.iter_mut().zip(point) {
                    *sum += *value * 0.25;
                }
            }
            for point in points.iter_mut().flatten() {
                for (coordinate, middle) in point.iter_mut().zip(center) {
                    *coordinate = middle + (*coordinate - middle) * 0.5;
                }
            }
        });
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("a cap patch that does not cover the full disk must be refused");
    assert!(
        error.contains("キャップ") || error.contains("円柱") || error.contains("範囲"),
        "{error}"
    );
}

#[test]
fn cap_patch_effective_normal_sign_mismatch_is_refused() {
    let source =
        mutated_reimported_cylinder(Vec3::ZERO, Vec3::new(0.6, 0.8, 0.0), 2.5, 7.0, |brep| {
            let mut flipped = false;
            for face in &mut brep.shells[0].faces {
                if matches!(&face.surface, PortableSurface::Spline { .. }) {
                    face.forward = !face.forward;
                    flipped = true;
                    break;
                }
            }
            assert!(flipped, "one reimported cap patch");
        });
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("opposite effective cap normals are required");
    assert!(
        error.contains("キャップ") || error.contains("円柱") || error.contains("向き"),
        "{error}"
    );
}

#[test]
fn both_inward_cap_patches_are_refused() {
    let source = mutated_reimported_cylinder(Vec3::ZERO, Vec3::Z, 2.5, 7.0, |brep| {
        let mut flipped = 0;
        for face in &mut brep.shells[0].faces {
            face.forward = !face.forward;
            for wire in &mut face.loops {
                wire.reverse();
                for use_ in wire {
                    use_.forward = !use_.forward;
                }
            }
            flipped += 1;
        }
        assert_eq!(flipped, 4, "the whole oriented shell turns inward");
    });
    assert!(source.native_is_closed());
    assert!(source.is_closed());
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("mutually opposite inward normals must not pass");
    assert!(error.contains("外向き"), "{error}");
}

#[test]
fn sub_millimetre_error_at_a_far_origin_is_not_tolerated() {
    let source = mutated_cylinder(
        Vec3::new(999_000.0, -999_000.0, 999_000.0),
        Vec3::Z,
        2.5,
        7.0,
        |brep| {
            let side = first_rational_side_mut(brep);
            for row in side {
                let weight = row[1][3];
                row[1][0] += weight * 1.0e-4;
            }
        },
    );
    let error = encode_scene(&[], std::slice::from_ref(&source))
        .expect_err("1e-4 mm cannot hide behind a 1 mm world-coordinate tolerance");
    assert!(error.contains("円柱") || error.contains("円弧"), "{error}");
}
