//! B-rep healing bridge: naked-edge welding (`ExactHeal`).
use nodes::kernel_bridge as kb;
use nodes::kernel_ops as ko;
use nodes::model::{NodeKind as K, Value};
use nodes::nurbs_nodes;
use std::sync::Arc;

fn go() -> bool {
    false
}

#[test]
fn closed_solid_is_returned_unchanged() {
    let b = kb::box_solid(10., 20., 30., &go).unwrap();
    let healed = ko::heal_brep(&b, 1e-4, &go).unwrap();
    assert!(healed.is_closed());
    assert_eq!(healed.face_count(), b.face_count());
    assert_eq!(healed.volume(), b.volume());
}

#[test]
fn nothing_to_weld_explains_why() {
    let b = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &go).unwrap()));
    let open = nurbs_nodes::run(K::ExactRemoveFace, &[&b, &Value::Number(0.)], &go).unwrap();
    let Some(Value::Brep(sheet)) = open.first() else {
        panic!("expected a B-rep sheet");
    };
    assert!(!sheet.is_closed());
    let message = ko::heal_brep(sheet, 1e-4, &go).unwrap_err();
    assert!(message.contains("溶接"), "{message}");
}

#[test]
fn bad_tolerance_and_cancel_are_errors() {
    let b = kb::box_solid(10., 20., 30., &go).unwrap();
    for bad in [f64::NAN, 0., -1., f64::INFINITY] {
        assert!(ko::heal_brep(&b, bad, &go).is_err(), "{bad}");
    }
    assert!(ko::heal_brep(&b, 1e-4, &|| true).is_err());
}

#[test]
fn node_is_registered_and_round_trips_through_serde() {
    assert!(K::all().contains(&K::ExactHeal));
    assert!(nurbs_nodes::is_kind(K::ExactHeal));
    let text = serde_json::to_string(&K::ExactHeal).unwrap();
    assert_eq!(text, "\"exact_heal\"");
    assert_eq!(serde_json::from_str::<K>(&text).unwrap(), K::ExactHeal);
    let b = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &go).unwrap()));
    let out = nurbs_nodes::run(K::ExactHeal, &[&b, &Value::Number(1e-4)], &go).unwrap();
    assert!(matches!(out.as_slice(), [Value::Brep(r)] if r.is_closed()));
}

/// Regression tests moved from stitch_distinct_edges.rs.
mod stitch_distinct_edges {
    // Stitch should not weld edges that coincide only at their ends and midpoint.
    use solidcraft_geom::{Loop2, Plane, Region2, Seg2, Vec2};
    use solidcraft_kernel::{Body, measure, patch_region, stitch};

    const A: Vec2 = Vec2 { x: 0.0, y: 0.0 };
    const B: Vec2 = Vec2 { x: 20.0, y: 0.0 };

    fn sheet(plane: &Plane, bottom: Seg2) -> Body {
        let c = Vec2::new(20.0, 10.0);
        let d = Vec2::new(0.0, 10.0);
        let outer = Loop2 {
            segs: vec![
                bottom,
                Seg2::Line { a: B, b: c },
                Seg2::Line { a: c, b: d },
                Seg2::Line { a: d, b: A },
            ],
        };
        patch_region(
            plane,
            &Region2 {
                outer,
                holes: vec![],
            },
        )
        .unwrap()
    }

    #[test]
    fn stitch_does_not_replace_a_quartic_boundary_with_the_chord() {
        let flat = sheet(&Plane::XY, Seg2::Line { a: A, b: B });
        // The orthogonal sheet's bottom has height z=48t(1−t)(t−0.5)^2; it
        // touches the chord at t=0, 1/2, 1, but is 0.5625 mm away at both quarter points.
        let quartic = solidcraft_geom::bezier(&[
            A,
            Vec2::new(5.0, 3.0),
            Vec2::new(10.0, -4.0),
            Vec2::new(15.0, 3.0),
            B,
        ])
        .unwrap();
        let curved = sheet(&Plane::XZ, quartic);
        for inputs in [[&flat, &curved], [&curved, &flat]] {
            let result = stitch(&inputs, 1e-6).unwrap();
            assert_eq!(
                result.edge_count(),
                8,
                "disjoint boundary curves must not share an edge"
            );
            let area = measure(&result).unwrap().area;
            assert!(
                (area - 392.0).abs() < 0.02,
                "the boundary should not move: {area}"
            );
        }
    }

    #[test]
    fn stitch_still_joins_coincident_edges_with_different_parameter_speeds() {
        let flat = sheet(&Plane::XY, Seg2::Line { a: A, b: B });
        let same = sheet(
            &Plane::XZ,
            Seg2::Cubic {
                p0: A,
                p1: Vec2::new(2.0, 0.0),
                p2: Vec2::new(18.0, 0.0),
                p3: B,
            },
        );
        for inputs in [[&flat, &same], [&same, &flat]] {
            let result = stitch(&inputs, 1e-6).unwrap();
            assert_eq!(result.edge_count(), 7);
            assert!((measure(&result).unwrap().area - 400.0).abs() < 1e-6);
        }
    }

    #[test]
    fn native_arc_boundaries_still_stitch() {
        let outer = Loop2::polygon(&[A, B, Vec2::new(20.0, 20.0), Vec2::new(0.0, 20.0)]);
        let ring = Loop2::circle(Vec2::new(10.0, 10.0), 3.0);
        let plate = patch_region(
            &Plane::XY,
            &Region2 {
                outer,
                holes: vec![ring.reversed()],
            },
        )
        .unwrap();
        let disk = patch_region(
            &Plane::XY,
            &Region2 {
                outer: ring,
                holes: vec![],
            },
        )
        .unwrap();
        let result = stitch(&[&plate, &disk], 1e-6).unwrap();
        assert_eq!(result.edge_count(), 6);
        assert!((measure(&result).unwrap().area - 400.0).abs() < 0.03);
    }
}

#[test]
fn report_noop_preserves_original_and_exposes_native_counts() {
    let body = kb::box_solid(10., 20., 30., &go).unwrap();
    let (candidate, report) = ko::preview_brep_heal(&body, 1e-4, &go).unwrap();
    assert!(Arc::ptr_eq(body.preview(), candidate.preview()));
    assert_eq!(report.before, report.after);
    assert_eq!(report.before.faces, 6);
    assert_eq!(report.before.edges, 12);
    assert_eq!(report.before.vertices, 8);
    assert_eq!(report.before.boundary, 0);
    assert!(report.changed_faces.is_empty());
    assert_eq!(report.numbers().len(), 19);
    assert!(K::all().contains(&K::ExactHealReport));
    assert!(nurbs_nodes::is_kind(K::ExactHealReport));
    let saved = serde_json::to_string(&K::ExactHealReport).unwrap();
    assert_eq!(saved, "\"exact_heal_report\"");
    let input = Value::Brep(Arc::new(body));
    let output =
        nurbs_nodes::run(K::ExactHealReport, &[&input, &Value::Number(1e-4)], &go).unwrap();
    assert_eq!(
        output
            .iter()
            .map(|v| v.number().unwrap())
            .collect::<Vec<_>>(),
        report.numbers(),
    );
}

#[test]
fn report_missing_face_refuses_instead_of_claiming_closed_and_preserves_input() {
    let body = kb::box_solid(10., 20., 30., &go).unwrap();
    let sheet = kb::BrepValue::new(
        solidcraft_kernel::remove_faces(body.body(), &[0]).unwrap(),
        &go,
    )
    .unwrap();
    let original = sheet.body().inspection_topology().unwrap().0;
    let error = ko::preview_brep_heal(&sheet, 1e-4, &go).unwrap_err();
    assert!(error.contains("修復前"), "{error}");
    assert!(error.contains("元の形状"), "{error}");
    assert_eq!(sheet.body().inspection_topology().unwrap().0, original);
    assert!(!sheet.native_is_closed());
}

type Quad = ([[f64; 3]; 4], [f64; 3]);

fn independent_planar_quads(quads: &[Quad]) -> kb::BrepValue {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{PlanarBodyCoedge, PlanarBodyEdge, PlanarBodyFace, PlanarBodyInput};

    let v3 = |p: [f64; 3]| Vec3::new(p[0], p[1], p[2]);
    let vertices: Vec<_> = quads
        .iter()
        .flat_map(|(points, _)| points.iter().copied().map(v3))
        .collect();
    let edges = (0..vertices.len())
        .map(|i| PlanarBodyEdge {
            start: i,
            end: i / 4 * 4 + (i + 1) % 4,
        })
        .collect();
    let faces = quads
        .iter()
        .enumerate()
        .map(|(i, (_, normal))| PlanarBodyFace {
            origin: vertices[i * 4],
            normal: v3(*normal),
            loops: vec![
                (i * 4..i * 4 + 4)
                    .map(|edge| PlanarBodyCoedge {
                        edge,
                        forward: true,
                    })
                    .collect(),
            ],
        })
        .collect();
    let body = PlanarBodyInput {
        vertices,
        edges,
        faces,
        closed: false,
    }
    .into_body()
    .unwrap();
    kb::BrepValue::new(body, &go).unwrap()
}

fn separated_planar_sheets(gap: f64) -> kb::BrepValue {
    independent_planar_quads(&[
        (
            [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            [0., 0., 1.],
        ),
        (
            [
                [1. + gap, 0., 0.],
                [2. + gap, 0., 0.],
                [2. + gap, 1., 0.],
                [1. + gap, 1., 0.],
            ],
            [0., 0., 1.],
        ),
    ])
}

#[test]
fn native_micro_gap_repair_is_partial_and_does_not_modify_input() {
    let source = separated_planar_sheets(5e-5);
    let original = source.body().inspection_topology().unwrap().0;
    let (candidate, report) = ko::preview_brep_heal(&source, 1e-4, &go).unwrap();
    assert_eq!(report.before.boundary, 8);
    assert_eq!(report.after.boundary, 6);
    assert_eq!(report.before.vertices, 8);
    assert_eq!(report.after.vertices, 6);
    assert_eq!(report.changed_faces, vec![0, 1]);
    assert!(report.max_boundary_displacement <= 1e-4);
    assert!(!candidate.native_is_closed());
    assert_eq!(candidate.face_count(), 2);
    assert_eq!(source.body().inspection_topology().unwrap().0, original);
}

#[test]
fn native_gap_outside_tolerance_is_not_healed() {
    let source = separated_planar_sheets(5e-4);
    let original = source.body().inspection_topology().unwrap().0;
    assert!(ko::preview_brep_heal(&source, 1e-4, &go).is_err());
    assert_eq!(source.body().inspection_topology().unwrap().0, original);
}

#[test]
fn duplicate_box_boundary_vertices_repair_to_native_euler_two_and_unit_volume() {
    let source = independent_planar_quads(&[
        (
            [[0., 0., 0.], [0., 1., 0.], [1., 1., 0.], [1., 0., 0.]],
            [0., 0., -1.],
        ),
        (
            [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]],
            [0., 0., 1.],
        ),
        (
            [[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]],
            [0., -1., 0.],
        ),
        (
            [[0., 1., 0.], [0., 1., 1.], [1., 1., 1.], [1., 1., 0.]],
            [0., 1., 0.],
        ),
        (
            [[0., 0., 0.], [0., 0., 1.], [0., 1., 1.], [0., 1., 0.]],
            [-1., 0., 0.],
        ),
        (
            [[1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]],
            [1., 0., 0.],
        ),
    ]);
    let original = source.body().inspection_topology().unwrap().0;
    assert!(!source.native_is_closed());
    let (candidate, report) = ko::preview_brep_heal(&source, 1e-4, &go).unwrap();
    assert_eq!(report.before.boundary, 24);
    assert_eq!(report.after.boundary, 0);
    assert_eq!(report.after.vertices, 8);
    assert_eq!(report.after.edges, 12);
    assert_eq!(report.after.faces, 6);
    assert_eq!(
        report.after.vertices + report.after.faces - report.after.edges,
        2
    );
    assert!(candidate.native_is_closed());
    assert!(candidate.mesh_is_watertight());
    assert!((solidcraft_kernel::measure_volume(candidate.body()).unwrap() - 1.).abs() < 1e-8);
    assert_eq!(report.max_boundary_displacement, 0.);
    assert_eq!(report.changed_faces, vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(source.body().inspection_topology().unwrap().0, original);
}

#[test]
fn zero_volume_closed_double_sheet_is_not_a_successful_heal_noop() {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{PlanarBodyCoedge, PlanarBodyEdge, PlanarBodyFace, PlanarBodyInput};

    // Two opposite, coincident square faces share every edge. Their native
    // edge incidence is closed but there is no enclosed material.
    let body = PlanarBodyInput {
        vertices: vec![Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y, Vec3::Y],
        edges: (0..4)
            .map(|i| PlanarBodyEdge {
                start: i,
                end: (i + 1) % 4,
            })
            .collect(),
        faces: vec![
            PlanarBodyFace {
                origin: Vec3::ZERO,
                normal: Vec3::Z,
                loops: vec![
                    (0..4)
                        .map(|edge| PlanarBodyCoedge {
                            edge,
                            forward: true,
                        })
                        .collect(),
                ],
            },
            PlanarBodyFace {
                origin: Vec3::ZERO,
                normal: -Vec3::Z,
                loops: vec![
                    (0..4)
                        .rev()
                        .map(|edge| PlanarBodyCoedge {
                            edge,
                            forward: false,
                        })
                        .collect(),
                ],
            },
        ],
        closed: true,
    }
    .into_body()
    .unwrap();
    assert!(!body.validity().is_empty());
    let source = kb::BrepValue::new(body, &go).unwrap();
    assert!(source.native_is_closed());
    let original = source.body().inspection_topology().unwrap().0;
    let error = ko::preview_brep_heal(&source, 1e-4, &go).unwrap_err();
    assert!(error.contains("閉殻の既存カーネル検証で異常"), "{error}");
    assert_eq!(source.body().inspection_topology().unwrap().0, original);
}
