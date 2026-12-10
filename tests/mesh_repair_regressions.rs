//! Independent geometric expectations for print preparation. These tests do not
//! treat an edge count or positive volume as proof of a valid printable solid.
use nodes::import::parse_3mf;
use nodes::mesh_fabrication::{audit, signed_volume};
use nodes::model::Mesh;
use nodes::stl_export::{Level, check_bodies, encode_3mf, repair_meshes};

fn cube(side: f64, origin: [f64; 3]) -> Mesh {
    let mut mesh = Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [1., 0., 1.],
            [1., 1., 1.],
            [0., 1., 1.],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
            [1, 2, 6],
            [1, 6, 5],
        ],
    };
    for point in &mut mesh.vertices {
        for axis in 0..3 {
            point[axis] = origin[axis] + side * point[axis];
        }
    }
    mesh
}

fn reverse(mesh: &mut Mesh) {
    for face in &mut mesh.triangles {
        face.swap(1, 2);
    }
}

fn append(mut a: Mesh, b: Mesh) -> Mesh {
    let offset = a.vertices.len() as u32;
    a.vertices.extend(b.vertices);
    a.triangles
        .extend(b.triangles.into_iter().map(|t| t.map(|i| i + offset)));
    a
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1.0e-10,
        "{actual} != {expected}"
    );
}

#[test]
fn repair_preserves_the_inner_shell_of_a_hollow_cube() {
    let mut inner = cube(1., [1.; 3]);
    reverse(&mut inner);
    let hollow = append(cube(3., [0.; 3]), inner);
    // Material occupies the outer cube minus the inner cube: 3³ - 1³ = 26.
    near(signed_volume(&hollow, &|| false).unwrap(), 26.);
    let (repaired, report) = repair_meshes(std::slice::from_ref(&hollow)).unwrap();
    near(signed_volume(&repaired[0], &|| false).unwrap(), 26.);
    assert_eq!(repaired[0], hollow);
    assert_eq!(report.flipped_bodies, 0);
    assert_eq!(report.unresolved_shells, 2);
    assert!(
        report
            .lines()
            .iter()
            .any(|line| line.contains("内外は未判定"))
    );
}

#[test]
fn repair_does_not_fill_a_cavity_stored_as_separate_meshes() {
    let mut inner = cube(1., [1.; 3]);
    reverse(&mut inner);
    let input = [cube(3., [0.; 3]), inner];
    let (repaired, report) = repair_meshes(&input).unwrap();
    assert_eq!(repaired, input);
    near(signed_volume(&repaired[0], &|| false).unwrap(), 27.);
    near(signed_volume(&repaired[1], &|| false).unwrap(), -1.);
    assert_eq!(report.unresolved_shells, 2);
}

#[test]
fn repair_and_orientation_check_are_translation_invariant() {
    // The former world-origin integral evaluates to -66,666,666.666... for
    // this outward unit cube; its analytic volume is still exactly +1.
    let translated = cube(1., [-100_000_000.; 3]);
    let (repaired, report) = repair_meshes(std::slice::from_ref(&translated)).unwrap();
    assert_eq!(repaired[0], translated);
    assert_eq!(report.flipped_bodies, 0);
    near(signed_volume(&repaired[0], &|| false).unwrap(), 1.);
    let (checks, _) = check_bodies(&repaired, 256.).unwrap();
    let winding = checks
        .iter()
        .find(|c| c.title == "面の向きがそろっている")
        .unwrap();
    assert_eq!(winding.level, Level::Ok);
    assert!(!winding.detail.contains("すべて外側"));
}

#[test]
fn repair_can_still_reverse_one_closed_inward_shell() {
    let mut inward = cube(1., [-100_000_000.; 3]);
    reverse(&mut inward);
    let (repaired, report) = repair_meshes(&[inward]).unwrap();
    near(signed_volume(&repaired[0], &|| false).unwrap(), 1.);
    assert_eq!(report.flipped_bodies, 1);
    assert_eq!(report.unresolved_shells, 0);
}

#[test]
fn repair_does_not_infer_global_orientation_from_an_open_surface() {
    let mut open = cube(1., [-100_000_000.; 3]);
    open.triangles.remove(0);
    let (repaired, report) = repair_meshes(&[open]).unwrap();
    assert_eq!(report.filled_holes, 1);
    assert_eq!(report.flipped_bodies, 0);
    assert_eq!(report.unresolved_shells, 1);
    assert!(audit(&repaired[0], &|| false).unwrap().closed_oriented());
    near(signed_volume(&repaired[0], &|| false).unwrap(), 1.);
}

#[test]
fn nonmanifold_edges_do_not_receive_a_watertight_success() {
    let mut duplicate = cube(1., [0.; 3]);
    duplicate.triangles.extend(duplicate.triangles.clone());
    let report = audit(&duplicate, &|| false).unwrap();
    assert_eq!(report.boundary_edges, 0);
    assert_eq!(report.non_manifold_edges, 18);
    let (checks, _) = check_bodies(&[duplicate], 256.).unwrap();
    let watertight = checks
        .iter()
        .find(|c| c.title == "閉じている（水密）")
        .unwrap();
    assert_eq!(watertight.level, Level::Error);
}

#[test]
fn transverse_plane_cut_preserves_closed_volume_and_winding() {
    use nodes::mesh_geometry_checks::split_by_plane;
    let no = || false;
    for origin in [[0., 0., 0.], [1e5, -1e5, 1e5]] {
        let m = cube(2., origin);
        let plane = [origin[0], origin[1], origin[2] + 0.5];
        let (positive, negative) = split_by_plane(&m, plane, [0., 0., 5.], true, &no).unwrap();
        for (part, expected) in [(&positive, 6.), (&negative, 2.)] {
            assert!(audit(part, &no).unwrap().closed_oriented());
            near(signed_volume(part, &no).unwrap(), expected);
        }
        assert!(positive.vertices.iter().all(|p| p[2] >= plane[2]));
        assert!(negative.vertices.iter().all(|p| p[2] <= plane[2]));
        let (upper, lower) = split_by_plane(&m, plane, [0., 0., -1.], true, &no).unwrap();
        near(signed_volume(&upper, &no).unwrap(), 2.);
        near(signed_volume(&lower, &no).unwrap(), 6.);
    }
}

#[test]
fn transverse_plane_cut_rejects_ambiguous_and_nested_caps() {
    use nodes::mesh_geometry_checks::split_by_plane;
    let no = || false;
    let mut shell = cube(4., [0.; 3]);
    let mut void = cube(2., [1.; 3]);
    reverse(&mut void);
    shell = append(shell, void);
    let plane = [0., 0., 2.];
    let n = [0., 0., 1.];
    assert!(split_by_plane(&shell, plane, n, true, &no).is_err());
    let (a, b) = split_by_plane(&shell, plane, n, false, &no).unwrap();
    assert!(!a.triangles.is_empty() && !b.triangles.is_empty());
    let mut closed = cube(2., [0.; 3]);
    assert!(split_by_plane(&closed, [0.; 3], n, false, &no).is_err());
    assert!(split_by_plane(&closed, [0., 0., 1.], [0.; 3], false, &no).is_err());
    assert!(split_by_plane(&closed, [0., 0., 1.], n, false, &|| true).is_err());
    closed.triangles.pop();
    assert!(split_by_plane(&closed, [0., 0., 1.], n, true, &no).is_err());
    assert!(split_by_plane(&closed, [0., 0., 1.], n, false, &no).is_ok());
}

#[test]
fn transverse_cut_open_area_and_missed_plane() {
    use nodes::mesh_fabrication::area_center;
    use nodes::mesh_geometry_checks::split_by_plane;
    let no = || false;
    let m = Mesh {
        vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]],
        triangles: vec![[0, 1, 2]],
    };
    let (a, b) = split_by_plane(&m, [0.5, 0., 0.], [1., 0., 0.], false, &no).unwrap();
    near(area_center(&a, &no).unwrap().0, 1.125);
    near(area_center(&b, &no).unwrap().0, 0.875);
    let (a, b) = split_by_plane(&m, [-1., 0., 0.], [1., 0., 0.], false, &no).unwrap();
    near(area_center(&a, &no).unwrap().0, 2.);
    assert!(b.triangles.is_empty());
}

#[test]
fn transverse_cut_multiple_parts_and_thin_input() {
    use nodes::mesh_geometry_checks::split_by_plane;
    let no = || false;
    let a = cube(2., [0.; 3]);
    let b = cube(2., [10., 0., 0.]);
    let multiple = append(a, b);
    let plane = [0., 0., 0.5];
    let normal = [0., 0., 1.];
    assert!(split_by_plane(&multiple, plane, normal, true, &no).is_err());
    let (a, b) = split_by_plane(&multiple, plane, normal, false, &no).unwrap();
    assert!(!a.triangles.is_empty() && !b.triangles.is_empty());
    let mut thin = cube(2., [0.; 3]);
    for p in &mut thin.vertices {
        p[2] *= 1e-4;
    }
    let (a, b) = split_by_plane(&thin, [0., 0., 1e-4], normal, true, &no).unwrap();
    near(signed_volume(&a, &no).unwrap(), 4e-4);
    near(signed_volume(&b, &no).unwrap(), 4e-4);
}

#[test]
fn orthogonal_boolean_overlap_identical_and_face_contact() {
    use nodes::mesh_geometry_checks::{OrthogonalOp::*, orthogonal_boolean};
    let no = || false;
    let a = cube(2., [0.; 3]);
    let b = cube(2., [1.; 3]);
    for (op, expected) in [(Union, 15.), (Difference, 7.), (Intersection, 1.)] {
        let mesh = orthogonal_boolean(&a, &b, op, &no).unwrap();
        assert!(audit(&mesh, &no).unwrap().closed_oriented());
        near(signed_volume(&mesh, &no).unwrap(), expected);
    }
    let same = orthogonal_boolean(&a, &a, Union, &no).unwrap();
    near(signed_volume(&same, &no).unwrap(), 8.);
    assert!(
        orthogonal_boolean(&a, &a, Difference, &no)
            .unwrap()
            .triangles
            .is_empty()
    );
    let b = cube(2., [2., 0., 0.]);
    let joined = orthogonal_boolean(&a, &b, Union, &no).unwrap();
    near(signed_volume(&joined, &no).unwrap(), 16.);
    assert!(
        orthogonal_boolean(&a, &b, Intersection, &no)
            .unwrap()
            .triangles
            .is_empty()
    );
    let b = cube(2., [2., 2., 0.]);
    assert!(orthogonal_boolean(&a, &b, Union, &no).is_err());
    let b = cube(2., [2., 2., 2.]);
    assert!(orthogonal_boolean(&a, &b, Union, &no).is_err());
}

#[test]
fn orthogonal_boolean_cavity_reuse_and_disjoint_components() {
    use nodes::mesh_geometry_checks::{OrthogonalOp::*, orthogonal_boolean};
    let no = || false;
    let outer = cube(4., [0.; 3]);
    let inner = cube(2., [1.; 3]);
    let shell = orthogonal_boolean(&outer, &inner, Difference, &no).unwrap();
    near(signed_volume(&shell, &no).unwrap(), 56.);
    assert!(
        orthogonal_boolean(&shell, &inner, Intersection, &no)
            .unwrap()
            .triangles
            .is_empty()
    );
    let restored = orthogonal_boolean(&shell, &inner, Union, &no).unwrap();
    near(signed_volume(&restored, &no).unwrap(), 64.);
    let b = cube(2., [10., 0., 0.]);
    let multi = orthogonal_boolean(&outer, &b, Union, &no).unwrap();
    near(signed_volume(&multi, &no).unwrap(), 72.);
    let left = orthogonal_boolean(&multi, &b, Difference, &no).unwrap();
    near(signed_volume(&left, &no).unwrap(), 64.);
    let mut thin = cube(2., [0.; 3]);
    for p in &mut thin.vertices {
        p[2] *= 1e-4;
    }
    let mut shifted = thin.clone();
    for p in &mut shifted.vertices {
        p[2] += 1e-4;
    }
    let overlap = orthogonal_boolean(&thin, &shifted, Intersection, &no).unwrap();
    near(signed_volume(&overlap, &no).unwrap(), 4e-4);
}

#[test]
fn orthogonal_boolean_rejects_unsupported_inputs() {
    use nodes::mesh_geometry_checks::{OrthogonalOp::*, orthogonal_boolean};
    let no = || false;
    let a = cube(2., [0.; 3]);
    let mut b = a.clone();
    b.vertices[0][0] += 0.5;
    assert!(orthogonal_boolean(&a, &b, Union, &no).is_err());
    let mut b = a.clone();
    b.triangles.pop();
    assert!(orthogonal_boolean(&a, &b, Union, &no).is_err());
    let mut b = a.clone();
    reverse(&mut b);
    assert!(orthogonal_boolean(&a, &b, Union, &no).is_err());
    let bad_nesting = append(cube(4., [0.; 3]), cube(2., [1.; 3]));
    assert!(orthogonal_boolean(&a, &bad_nesting, Union, &no).is_err());
    let b = cube(2., [1e-10, 0., 0.]);
    assert!(orthogonal_boolean(&a, &b, Union, &no).is_err());
    assert!(orthogonal_boolean(&a, &a, Union, &|| true).is_err());
}

#[test]
#[ignore = "Opt-in exhaustive 1029 box cases and timing; run in release mode"]
fn orthogonal_boolean_box_oracle_stress() {
    use nodes::mesh_geometry_checks::{OrthogonalOp::*, orthogonal_boolean};
    let no = || false;
    let a = cube(2., [0.; 3]);
    let start = std::time::Instant::now();
    let mut rejected = 0;
    let mut count = 0;
    for x in -3_i32..=3 {
        for y in -3_i32..=3 {
            for z in -3_i32..=3 {
                let offset = [x, y, z];
                let b = cube(2., offset.map(f64::from));
                let overlap =
                    f64::from(offset.map(|q| (2 - q.abs()).max(0)).iter().product::<i32>());
                let touches = offset.iter().filter(|q| q.abs() == 2).count();
                let separated = offset.iter().any(|q| q.abs() > 2);
                for (op, expected, reject) in [
                    (Union, 16. - overlap, !separated && touches >= 2),
                    (Difference, 8. - overlap, false),
                    (Intersection, overlap, false),
                ] {
                    count += 1;
                    let result = orthogonal_boolean(&a, &b, op, &no);
                    if reject {
                        assert!(result.is_err());
                        rejected += 1;
                    } else {
                        let mesh = result.unwrap();
                        if expected == 0. {
                            assert!(mesh.triangles.is_empty());
                        } else {
                            assert!(audit(&mesh, &no).unwrap().closed_oriented());
                            near(signed_volume(&mesh, &no).unwrap(), expected);
                        }
                    }
                }
            }
        }
    }
    assert_eq!(count, 1029);
    assert_eq!(rejected, 44);
    eprintln!(
        "orthogonal Boolean: {count} cases, {rejected} expected nonmanifold rejections, {:?}",
        start.elapsed()
    );
}

// Volume of a shell must not depend on which vertex is listed first, or on
// the shared world origin, and 3MF round trips must keep it.
const TRIANGLES: [[u32; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
const DISTANT_ORIGIN: [f64; 3] = [1_000_000., 1_000_001., 1_000_002.];
// Three edge vectors in exact multiples of 1/128 mm. The orientation and
// volume are not affected by storing these points at the translated position.
const DISTANT_EDGES: [[i32; 3]; 3] = [[-39, -1, -12], [19, 42, -23], [-20, -7, -41]];
const DISTANT_VOLUME: f64 = 63_714. / (6. * 128. * 128. * 128.);

fn no() -> bool {
    false
}

fn tetra(vertices: [[f64; 3]; 4]) -> Mesh {
    Mesh {
        vertices: vertices.into(),
        triangles: TRIANGLES.into(),
    }
}

fn distant_tetra() -> Mesh {
    let [a, b, c] = DISTANT_EDGES
        .map(|v| std::array::from_fn(|axis| DISTANT_ORIGIN[axis] + f64::from(v[axis]) / 128.));
    tetra([DISTANT_ORIGIN, a, b, c])
}

fn assert_volume_and_roundtrip(mesh: &Mesh, expected_mm3: f64) {
    assert!(audit(mesh, &no).unwrap().closed_oriented());
    let measured = signed_volume(mesh, &no).unwrap();
    assert!(
        (measured - expected_mm3).abs() < 1e-12,
        "expected {expected_mm3}, got {measured}"
    );
    let bytes = encode_3mf(std::slice::from_ref(mesh)).unwrap();
    let reopened = parse_3mf(&bytes, &no).unwrap();
    assert_eq!(&reopened, mesh);
    assert!((signed_volume(&reopened, &no).unwrap() - expected_mm3).abs() < 1e-12);
}

#[test]
fn distant_tetra_does_not_depend_on_unused_first_vertex() {
    let mut mesh = distant_tetra();
    assert_volume_and_roundtrip(&mesh, DISTANT_VOLUME);
    mesh.vertices.insert(0, [0.; 3]);
    for t in &mut mesh.triangles {
        *t = t.map(|i| i + 1);
    }
    assert_eq!(audit(&mesh, &no).unwrap().isolated_vertices, 1);
    assert_volume_and_roundtrip(&mesh, DISTANT_VOLUME);
}

#[test]
fn disconnected_shells_keep_their_volume_after_translation() {
    let first = tetra([[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
    let second = distant_tetra();
    let mut mesh = Mesh {
        vertices: first.vertices.into_iter().chain(second.vertices).collect(),
        triangles: first
            .triangles
            .into_iter()
            .chain(second.triangles.into_iter().map(|t| t.map(|i| i + 4)))
            .collect(),
    };
    assert_volume_and_roundtrip(&mesh, 1. / 6. + DISTANT_VOLUME);
    mesh.triangles.rotate_left(4);
    assert_volume_and_roundtrip(&mesh, 1. / 6. + DISTANT_VOLUME);
    assert!(signed_volume(&mesh, &|| true).is_err());
}

#[test]
fn a_reversed_inner_shell_still_subtracts_volume() {
    let mut outer = tetra([[0.; 3], [4., 0., 0.], [0., 4., 0.], [0., 0., 4.]]);
    let inner = tetra([[0.5; 3], [1.5, 0.5, 0.5], [0.5, 1.5, 0.5], [0.5, 0.5, 1.5]]);
    outer.vertices.extend(inner.vertices);
    outer.triangles.extend(inner.triangles.into_iter().map(|t| {
        let [a, b, c] = t.map(|i| i + 4);
        [a, c, b]
    }));
    assert_volume_and_roundtrip(&outer, (64. - 1.) / 6.);
}

#[test]
fn remesh_rejects_a_target_edge_longer_than_the_input_quickly() {
    // A 1 mm cube remeshed to 100 m edges used to collapse into hub vertices and take minutes.
    let small = cube(1., [0., 0., 0.]);
    let started = std::time::Instant::now();
    let error = nodes::mesh_tools::remesh(&small, 1e5, 5, &|| false).unwrap_err();
    assert!(error.contains("形状の大きさ"), "{error}");
    assert!(
        started.elapsed().as_secs() < 5,
        "took {:?}",
        started.elapsed()
    );
    // A normal target on the same cube still remeshes.
    assert!(nodes::mesh_tools::remesh(&small, 0.5, 2, &|| false).is_ok());
}

/// Regression tests moved from mesh_closest_distance_ranking.rs.
mod mesh_closest_distance_ranking {
    use nodes::engine::Evaluator;
    use nodes::model::{NodeKind as K, Value};
    use nodes::persistence::decode_project;

    #[test]
    fn saved_mesh_nearest_distinguishes_gap_edges_regardless_of_face_order() {
        let p =
            decode_project(include_bytes!("fixtures/mesh_closest_normal_offset.morph")).unwrap();
        let saved = serde_json::to_vec(&p).unwrap();
        let reopened = decode_project(&saved).unwrap();
        let r = Evaluator::default().evaluate(&reopened.graph, &|| false);
        for (id, expected) in [
            (13, [0.001, 0., 0.]), // Far, left triangle enumerated first
            (14, [0.001, 0., 0.]), // Far, right triangle enumerated first
            (16, [0.001, 0., 0.]), // Near control
            (18, [0., 0., 0.]),    // True tie selects the first triangle
            (19, [0.001, 0., 0.]), // True tie in the opposite order
        ] {
            assert_eq!(p.graph.node(id).unwrap().kind, K::MeshClosest);
            let v = &r.outputs[&id].as_ref().unwrap().branches[&vec![0]];
            assert!(
                matches!(v.as_slice(), [Value::Point(point)] if *point == expected),
                "{id}: {v:?}"
            );
        }
    }
}

/// Regression tests moved from mesh_angle_fan.rs.
mod mesh_angle_fan {
    use nodes::engine::Evaluator;
    use nodes::model::{Graph, NodeId, NodeKind as K};
    use nodes::persistence::{Project, decode_project};
    use std::f64::consts::PI;

    fn node(g: &mut Graph, kind: K) -> NodeId {
        g.add(kind, [0.; 2]).unwrap()
    }

    fn tri(g: &mut Graph, points: [[f64; 3]; 3]) -> NodeId {
        let face = node(g, K::MeshTriangleFrom3);
        for (xyz, key) in points.into_iter().zip(["a", "b", "c"]) {
            let pt = node(g, K::Point);
            for (axis, v) in ["x", "y", "z"].into_iter().zip(xyz) {
                g.node_mut(pt).unwrap().params.insert(axis.into(), v);
            }
            g.connect(pt, face, key).unwrap();
        }
        face
    }

    #[test]
    fn saved_bow_tie_vertex_is_not_assigned_a_curvature() {
        let mut g = Graph::default();
        let a = tri(&mut g, [[0., 0., 0.], [10., 0., 0.], [10., 10., 0.]]);
        let b = tri(&mut g, [[0., 0., 0.], [-10., 0., 0.], [-10., -10., 0.]]);
        let list = node(&mut g, K::MergeTree);
        g.connect(a, list, "a").unwrap();
        g.connect(b, list, "b").unwrap();
        let merged = node(&mut g, K::Merge);
        g.connect(list, merged, "geometry").unwrap();
        let weld = node(&mut g, K::MeshWeldExact);
        g.connect(merged, weld, "mesh").unwrap();
        let audit = node(&mut g, K::MeshAudit);
        g.connect(weld, audit, "mesh").unwrap();
        let pinched_defect = node(&mut g, K::MeshAngleDefect);
        g.connect(weld, pinched_defect, "mesh").unwrap();
        let separate_defect = node(&mut g, K::MeshAngleDefect);
        g.connect(merged, separate_defect, "mesh").unwrap();

        let data = serde_json::to_vec(&Project::new("Pinched angle-fan QA", g)).unwrap();
        let graph = decode_project(&data).unwrap().graph;
        let result = Evaluator::default().evaluate(&graph, &|| false);
        let audit = &result.outputs[&audit].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(audit[1].number().unwrap(), 0.); // All edges are manifold.
        assert_eq!(audit[3].number().unwrap(), 1.); // The welded vertex is not.
        assert!(
            result.outputs[&pinched_defect]
                .as_ref()
                .unwrap_err()
                .contains("多様体")
        );
        let regular = &result.outputs[&separate_defect].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(regular.len(), 6);
        assert!(
            (regular
                .iter()
                .map(|value| value.number().unwrap())
                .sum::<f64>()
                - 4. * PI)
                .abs()
                < 1e-12
        );
    }

    #[test]
    fn ordinary_closed_box_keeps_eight_angle_defects_and_4pi_total() {
        let mut g = Graph::default();
        let cube = node(&mut g, K::Box);
        let defect = node(&mut g, K::MeshAngleDefect);
        g.connect(cube, defect, "mesh").unwrap();
        let r = Evaluator::default().evaluate(&g, &|| false);
        let out = &r.outputs[&defect].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(out.len(), 8);
        assert!(
            out.iter()
                .all(|v| (v.number().unwrap() - PI * 0.5).abs() < 1e-12)
        );
    }
}

/// Regression tests moved from mesh_face_slope_precision.rs.
mod mesh_face_slope_precision {
    use nodes::engine::Evaluator;
    use nodes::gh_params_mesh::run_item;
    use nodes::model::{Graph, Mesh, NodeKind as K, Value};
    use nodes::persistence::{Project, decode_project};
    use std::sync::Arc;

    #[test]
    fn saved_shallow_triangles_keep_their_nonzero_slope() {
        let mut g = Graph::default();
        let mut cases = Vec::new();
        for height in [1e-7_f64, 1e-8_f64] {
            for reverse in [false, true] {
                let triangle = g.add(K::MeshTriangleFrom3, [0.; 2]).unwrap();
                let mut coords = [[0., 0., 0.], [10., 0., height], [0., 10., 0.]];
                if reverse {
                    coords.swap(1, 2);
                }
                for (xyz, port) in coords.into_iter().zip(["a", "b", "c"]) {
                    let point = g.add(K::Point, [0.; 2]).unwrap();
                    for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
                        g.node_mut(point).unwrap().params.insert(key.into(), value);
                    }
                    g.connect(point, triangle, port).unwrap();
                }
                let slope = g.add(K::MeshFaceSlope, [0.; 2]).unwrap();
                g.connect(triangle, slope, "mesh").unwrap();
                let angle = (height / 10.).atan().to_degrees();
                cases.push((slope, if reverse { 180. - angle } else { angle }));
            }
        }
        let saved = serde_json::to_vec(&Project::new("Face slope precision", g)).unwrap();
        let graph = decode_project(&saved).unwrap().graph;
        let result = Evaluator::default().evaluate(&graph, &|| false);
        for (slope, expected) in cases {
            let measured = result.outputs[&slope].as_ref().unwrap().branches[&vec![0]][0]
                .number()
                .unwrap();
            assert!(
                (measured - expected).abs() < 1e-12,
                "{measured} != {expected}"
            );
        }
    }

    #[test]
    fn ordinary_and_undefined_face_angles_keep_existing_behavior() {
        for (points, order, angle) in [
            ([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]], [0, 1, 2], 0.),
            ([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]], [0, 2, 1], 180.),
            ([[0., 0., 0.], [0., 1., 0.], [0., 0., 1.]], [0, 1, 2], 90.),
            ([[0., 0., 0.], [1., 0., 1.], [0., 1., 0.]], [0, 1, 2], 45.),
            ([[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]], [0, 1, 2], 90.),
        ] {
            let mesh = Value::Mesh(Arc::new(Mesh {
                vertices: points.to_vec(),
                triangles: vec![order],
            }));
            let measured = run_item(K::MeshFaceSlope, &[&mesh], &|| false).unwrap()[0]
                .number()
                .unwrap();
            assert!((measured - angle).abs() < 1e-12);
        }
    }
}

/// Regression tests moved from mesh_volume_centroid_topology.rs.
mod mesh_volume_centroid_topology {
    use nodes::engine::Evaluator;
    use nodes::model::{Graph, NodeId, NodeKind as K, Value};
    use nodes::persistence::{Project, decode_project};

    fn node(g: &mut Graph, kind: K) -> NodeId {
        g.add(kind, [0.; 2]).unwrap()
    }

    fn analysis(g: &mut Graph, source: NodeId, kind: K) -> NodeId {
        let out = node(g, kind);
        g.connect(source, out, "mesh").unwrap();
        out
    }

    fn make_box(g: &mut Graph) -> NodeId {
        let cube = node(g, K::Box);
        for key in ["width", "depth", "height"] {
            g.node_mut(cube).unwrap().params.insert(key.into(), 10.);
        }
        cube
    }

    fn reopened(g: Graph) -> Graph {
        let data = serde_json::to_vec(&Project::new("Mesh volume centroid QA", g)).unwrap();
        decode_project(&data).unwrap().graph
    }

    #[test]
    fn saved_box_with_open_face_has_no_volume_centroid() {
        let mut g = Graph::default();
        let cube = make_box(&mut g);
        let open = analysis(&mut g, cube, K::MeshDeleteFace);
        g.node_mut(open).unwrap().params.insert("index".into(), 6.);
        let audit = analysis(&mut g, open, K::MeshAudit);
        let volume = analysis(&mut g, open, K::MeshVolume);
        let centroid = analysis(&mut g, open, K::MeshVolumeCentroid);

        let graph = reopened(g);
        let r = Evaluator::default().evaluate(&graph, &|| false);
        let payload = &r.outputs[&audit].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(payload[0].number().unwrap(), 3.);
        assert_eq!(payload[1].number().unwrap(), 0.);
        assert!(r.outputs[&volume].as_ref().unwrap_err().contains("閉じた"));
        assert!(
            r.outputs[&centroid]
                .as_ref()
                .unwrap_err()
                .contains("閉じた")
        );
    }

    #[test]
    fn closed_box_centroid_is_unchanged_by_global_winding_reversal() {
        let mut g = Graph::default();
        let cube = make_box(&mut g);
        let flip = analysis(&mut g, cube, K::MeshFlip);
        let centroid = analysis(&mut g, cube, K::MeshVolumeCentroid);
        let reversed = analysis(&mut g, flip, K::MeshVolumeCentroid);

        let graph = reopened(g);
        let r = Evaluator::default().evaluate(&graph, &|| false);
        for id in [centroid, reversed] {
            let values = &r.outputs[&id].as_ref().unwrap().branches[&vec![0]];
            assert_eq!(values.len(), 1);
            assert!(matches!(values[0], Value::Point(p) if p == [0., 0., 5.]));
        }
    }
}
