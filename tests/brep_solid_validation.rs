//! Portable B-rep rejection/audit regressions, independent of display meshes.
use solidcraft_geom::brep::solid_validation::{
    Code, Location, Severity, ValidationOptions, ValidationStatus, validate_solid,
    validate_solid_with_cancel,
};
use solidcraft_geom::brep::{Brep, Curve, Edge, EdgeUse, Face, Frame, Shell, Surface, VERSION};

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn shell(vertices: Vec<[f64; 3]>, polygons: &[&[u32]]) -> Shell {
    let mut edges: Vec<Edge> = Vec::new();
    let faces = polygons
        .iter()
        .map(|polygon| {
            let mut wire = Vec::new();
            for (&a, &b) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
                let ids = [a.min(b), a.max(b)];
                let edge = edges
                    .iter()
                    .position(|e| e.vertices == ids)
                    .unwrap_or_else(|| {
                        let i = edges.len();
                        edges.push(Edge {
                            vertices: ids,
                            curve: Curve::Line {
                                start: vertices[ids[0] as usize],
                                end: vertices[ids[1] as usize],
                            },
                        });
                        i
                    });
                wire.push(EdgeUse {
                    edge: edge as u32,
                    forward: a < b,
                });
            }
            let origin = vertices[polygon[0] as usize];
            Face {
                loops: vec![wire],
                surface: Surface::Plane {
                    origin,
                    u_axis: sub(vertices[polygon[1] as usize], origin),
                    v_axis: sub(vertices[polygon[2] as usize], origin),
                },
                forward: true,
            }
        })
        .collect();
    Shell {
        vertices,
        edges,
        faces,
    }
}

fn tetra(offset: [f64; 3], scale: f64) -> Shell {
    let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]
        .map(|p| std::array::from_fn(|i| offset[i] + p[i] * scale))
        .to_vec();
    shell(vertices, &[&[0, 2, 1], &[0, 1, 3], &[1, 2, 3], &[2, 0, 3]])
}

fn body(shell: Shell) -> Brep {
    Brep {
        version: VERSION,
        shells: vec![shell],
    }
}

fn has(b: &Brep, code: Code) -> bool {
    validate_solid(b, ValidationOptions::default())
        .findings
        .iter()
        .any(|f| f.code == code)
}

fn flip(face: &mut Face) {
    face.forward = !face.forward;
    for wire in &mut face.loops {
        wire.reverse();
        for use_ in wire {
            use_.forward = !use_.forward;
        }
    }
}

#[test]
fn outward_tetra_no_defects_and_no_false_certificate() {
    for (origin, scale) in [([0.; 3], 1.), ([1e5, -2e5, 3e5], 10.), ([0.; 3], 1e-3)] {
        let b = body(tetra(origin, scale));
        let old = b.clone();
        let report = validate_solid(&b, ValidationOptions::default());
        assert_eq!(report.defect_count, 0, "{report:?}");
        assert_eq!(report.status, ValidationStatus::Incomplete);
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.code == Code::GlobalIntersectionUnchecked
                    && f.severity == Severity::Unchecked)
        );
        assert_eq!(old, b);
        let json = serde_json::to_string(&report).expect("serializable diagnostics");
        assert_eq!(
            serde_json::from_str::<solidcraft_geom::brep::solid_validation::ValidationReport>(
                &json
            )
            .expect("report round trip"),
            report
        );
    }
}

#[test]
fn open_nonmanifold_orientation_and_unused_records() {
    let mut b = body(tetra([0.; 3], 1.));
    b.shells[0].faces.pop();
    assert!(has(&b, Code::BoundaryEdge));

    let mut b = body(tetra([0.; 3], 1.));
    let face = b.shells[0].faces[0].clone();
    b.shells[0].faces.push(face);
    assert!(has(&b, Code::NonManifoldEdge));

    let mut b = body(tetra([0.; 3], 1.));
    flip(&mut b.shells[0].faces[0]);
    assert!(has(&b, Code::EdgeOrientation));

    let mut b = body(tetra([0.; 3], 1.));
    b.shells[0].faces[0].forward = false;
    assert!(has(&b, Code::TrimOrientation));

    let mut b = body(tetra([0.; 3], 1.));
    let shell = &mut b.shells[0];
    shell.vertices.push([3., 3., 3.]);
    let edge = shell.edges[0].clone();
    shell.edges.push(edge);
    assert!(has(&b, Code::UnusedEdge));
    assert!(has(&b, Code::UnusedVertex));
}

#[test]
fn vertex_link_and_disconnected_shell() {
    let mut a = tetra([0.; 3], 1.);
    let b = tetra([0.; 3], -1.);
    let offset = a.edges.len() as u32;
    // Two otherwise closed tetrahedra share only vertex zero: a pinched link.
    a.vertices.extend_from_slice(&b.vertices[1..]);
    a.edges.extend(b.edges.into_iter().map(|mut e| {
        e.vertices = e.vertices.map(|v| if v == 0 { 0 } else { v + 3 });
        e
    }));
    a.faces.extend(b.faces.into_iter().map(|mut f| {
        for use_ in f.loops.iter_mut().flatten() {
            use_.edge += offset;
        }
        f
    }));
    let b = body(a);
    let report = validate_solid(&b, ValidationOptions::default());
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.code == Code::NonManifoldVertex
                && f.location
                    == Location::Vertex {
                        shell: 0,
                        vertex: 0
                    })
    );
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.code == Code::DisconnectedShell)
    );
}

#[test]
fn reversed_closed_shell_is_inward() {
    let mut b = body(tetra([0.; 3], 1.));
    for face in &mut b.shells[0].faces {
        flip(face);
    }
    assert!(has(&b, Code::InwardShell));
    assert!(!has(&b, Code::EdgeOrientation));
}

#[test]
fn endpoint_mismatch_and_off_surface_trim() {
    let mut b = body(tetra([0.; 3], 1.));
    if let Curve::Line { start, .. } = &mut b.shells[0].edges[0].curve {
        start[2] += 0.1;
    }
    let report = validate_solid(&b, ValidationOptions::default());
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.code == Code::EdgeEndpointMismatch
                && f.location == Location::Edge { shell: 0, edge: 0 }
                && f.measured.is_some_and(|d| (d - 0.1).abs() < 1e-12))
    );
    assert!(has(&b, Code::TrimOffSurface));
}

#[test]
fn bow_tie_and_collinear_trim() {
    let mut b = body(shell(
        vec![[0., 0., 0.], [2., 2., 0.], [0., 2., 0.], [2., 0., 0.]],
        &[&[0, 1, 2, 3]],
    ));
    b.shells[0].faces[0].surface = Surface::Plane {
        origin: [0.; 3],
        u_axis: [1., 0., 0.],
        v_axis: [0., 1., 0.],
    };
    assert!(has(&b, Code::TrimIntersection));
    assert!(has(&b, Code::ZeroAreaFace));

    let mut s = shell(
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        &[&[0, 1, 2]],
    );
    s.vertices[2] = [2., 0., 0.];
    for e in &mut s.edges {
        e.curve = Curve::Line {
            start: s.vertices[e.vertices[0] as usize],
            end: s.vertices[e.vertices[1] as usize],
        };
    }
    assert!(has(&body(s), Code::ZeroAreaFace));
}

#[test]
fn planar_face_crossing_detected_between_shells() {
    let b = Brep {
        version: VERSION,
        shells: vec![tetra([0.; 3], 2.), tetra([0.25, 0.25, -0.5], 1.)],
    };
    let report = validate_solid(&b, ValidationOptions::default());
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.code == Code::FaceIntersection && f.point_mm.is_some())
    );
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.code == Code::ShellNestingUnchecked)
    );
}

#[test]
fn invalid_references_and_unsupported_carriers_do_not_panic_or_pass() {
    let mut b = body(tetra([0.; 3], 1.));
    b.shells[0].faces[0].loops[0][0].edge = u32::MAX;
    let r = validate_solid(&b, ValidationOptions::default());
    assert_eq!(r.status, ValidationStatus::Invalid);
    assert_eq!(
        r.findings[0].location,
        Location::Trim {
            shell: 0,
            face: 0,
            loop_index: 0,
            edge_use: Some(0)
        }
    );

    let mut b = body(tetra([0.; 3], 1.));
    b.shells[0].faces[0].surface = Surface::Spline {
        u_knots: vec![0., 0., 1., 1.],
        v_knots: vec![0., 0., 1., 1.],
        points: vec![
            vec![[0., 0., 0.], [0., 1., 0.]],
            vec![[1., 0., 0.], [1., 1., 0.]],
        ],
    };
    assert!(has(&b, Code::UnsupportedFaceCarrier));
    assert_eq!(
        validate_solid(&b, ValidationOptions::default()).status,
        ValidationStatus::Incomplete
    );
}

#[test]
fn work_budget_cancellation_and_invalid_tolerance() {
    let b = body(tetra([0.; 3], 1.));
    let r = validate_solid(
        &b,
        ValidationOptions {
            max_pair_checks: 0,
            ..ValidationOptions::default()
        },
    );
    assert_eq!(r.status, ValidationStatus::Incomplete);
    assert!(r.findings.iter().any(|f| f.code == Code::WorkLimit));
    assert_eq!(r.pair_checks, 0);

    let r = validate_solid_with_cancel(&b, ValidationOptions::default(), &|| true);
    assert_eq!(r.status, ValidationStatus::Incomplete);
    assert_eq!(r.findings[0].code, Code::Cancelled);
    let r = validate_solid(
        &b,
        ValidationOptions {
            linear_tolerance_mm: f64::NAN,
            ..ValidationOptions::default()
        },
    );
    assert_eq!(r.status, ValidationStatus::Invalid);
    assert_eq!(r.findings[0].code, Code::InvalidOptions);
}

fn holed_face(x: f64, reversed: bool) -> Brep {
    let vertices = vec![
        [0., 0., 0.],
        [4., 0., 0.],
        [4., 4., 0.],
        [0., 4., 0.],
        [x, 1., 0.],
        [x + 1., 1., 0.],
        [x + 1., 2., 0.],
        [x, 2., 0.],
    ];
    let hole: &[u32] = if reversed {
        &[4, 5, 6, 7]
    } else {
        &[4, 7, 6, 5]
    };
    let mut s = shell(vertices, &[&[0, 1, 2, 3], hole]);
    let inner = s.faces.remove(1).loops.remove(0);
    // Loop order is intentionally reversed: the outer loop is not first.
    s.faces[0].loops.insert(0, inner);
    body(s)
}

#[test]
fn planar_trim_holes_containment_and_winding() {
    let b = holed_face(1., false);
    assert!(!has(&b, Code::TrimContainment));
    assert!(!has(&b, Code::TrimOrientation));
    assert!(!has(&b, Code::ZeroAreaFace));
    assert!(has(&holed_face(5., false), Code::TrimContainment));
    assert!(has(&holed_face(1., true), Code::TrimOrientation));
}

#[test]
fn coplanar_overlap_witness_without_mesh() {
    let a = shell(
        vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
        &[&[0, 1, 2, 3]],
    );
    let b = shell(
        vec![[1., 1., 0.], [3., 1., 0.], [3., 3., 0.], [1., 3., 0.]],
        &[&[0, 1, 2, 3]],
    );
    let r = validate_solid(
        &Brep {
            version: VERSION,
            shells: vec![a, b],
        },
        ValidationOptions::default(),
    );
    assert!(
        r.findings
            .iter()
            .any(|f| f.code == Code::CoplanarOverlap && f.point_mm.is_some())
    );
}

#[test]
fn periodic_seam_uses_are_not_mistaken_for_a_nonmanifold_edge() {
    let frame = Frame {
        origin: [0.; 3],
        x_axis: [1., 0., 0.],
        y_axis: [0., 1., 0.],
    };
    let meridian = Frame {
        origin: [3., 0., 0.],
        x_axis: [1., 0., 0.],
        y_axis: [0., 0., 1.],
    };
    let tau = std::f64::consts::TAU;
    let b = body(Shell {
        vertices: vec![[4., 0., 0.]],
        edges: vec![
            Edge {
                vertices: [0, 0],
                curve: Curve::CircleArc {
                    frame: frame.clone(),
                    radius: 4.,
                    angle: [0., tau],
                },
            },
            Edge {
                vertices: [0, 0],
                curve: Curve::CircleArc {
                    frame: meridian,
                    radius: 1.,
                    angle: [0., tau],
                },
            },
        ],
        faces: vec![Face {
            loops: vec![vec![
                EdgeUse {
                    edge: 0,
                    forward: true,
                },
                EdgeUse {
                    edge: 1,
                    forward: true,
                },
                EdgeUse {
                    edge: 0,
                    forward: false,
                },
                EdgeUse {
                    edge: 1,
                    forward: false,
                },
            ]],
            surface: Surface::Torus {
                frame,
                major_radius: 3.,
                minor_radius: 1.,
                longitude: [0., tau],
                meridian: [0., tau],
            },
            forward: true,
        }],
    });
    let report = validate_solid(&b, ValidationOptions::default());
    assert_eq!(report.defect_count, 0, "{report:?}");
    assert_eq!(report.status, ValidationStatus::Incomplete);
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.code == Code::UnsupportedFaceCarrier)
    );
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.code == Code::UnsupportedEdgeCarrier)
    );
}

#[test]
fn distant_geometry_with_sub_resolution_tolerance_is_unchecked() {
    let b = body(tetra([1e10, 0., 0.], 1.));
    let report = validate_solid(&b, ValidationOptions::default());
    assert_eq!(report.defect_count, 0, "{report:?}");
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.code == Code::PrecisionLimit)
    );
    assert_eq!(report.status, ValidationStatus::Incomplete);
}
