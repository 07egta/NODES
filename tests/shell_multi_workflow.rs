//! End-to-end workflow for `ExactShellMulti`: a box hollowed with its top and bottom faces open,
//! with the face indices picked from the evaluated box, then saved and reloaded.
use nodes::engine::{Evaluation, Evaluator};
use nodes::kernel_bridge::BrepValue;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use nodes::persistence::{self, Project};
use std::sync::Arc;

fn output_brep(evaluation: &Evaluation, id: NodeId) -> Arc<BrepValue> {
    match &evaluation.outputs[&id].as_ref().unwrap().branches[&vec![0]][0] {
        Value::Brep(brep) => Arc::clone(brep),
        other => panic!("expected a B-rep, got {other:?}"),
    }
}

fn cap_faces(brep: &BrepValue) -> (usize, usize) {
    let faces = brep.body().faces(1e-3).unwrap();
    let bottom = faces
        .iter()
        .min_by(|x, y| x.centroid.z.total_cmp(&y.centroid.z))
        .unwrap()
        .index;
    let top = faces
        .iter()
        .max_by(|x, y| x.centroid.z.total_cmp(&y.centroid.z))
        .unwrap()
        .index;
    (bottom, top)
}

fn assert_indexed_box_wall_roles(brep: &BrepValue) {
    use solidcraft_kernel::FaceSource;

    let sources = brep
        .body()
        .face_sources()
        .expect("keep the indexed planar roles");
    let mut roles = Vec::new();
    for source in sources.iter().flatten() {
        if let FaceSource::ShellPlanar { inner, source, .. } = source
            && let FaceSource::Box { axis, high, .. } = source.as_ref()
        {
            roles.push((*axis, *high, *inner));
        }
    }
    for inner in [false, true] {
        for axis in [0, 1] {
            for high in [false, true] {
                assert!(
                    roles.contains(&(axis, high, inner)),
                    "missing wall role {axis}/{high}/{inner}"
                );
            }
        }
    }
    assert!(
        roles.iter().all(|(axis, _, _)| *axis != 2),
        "opened caps must not become wall sources"
    );
}

#[test]
fn indexed_shell_keeps_certified_box_roles_and_excludes_open_caps() {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::box_solid;

    // An ordinary ExactBox graph has no certified producer identity. Supply a
    // genuine producer here instead of asking the shell to invent one.
    let body = box_solid(Vec3::ZERO, Vec3::new(20., 20., 20.))
        .unwrap()
        .with_box_certificate(7)
        .unwrap();
    let input = BrepValue::new(body, &|| false).unwrap();
    let (bottom, top) = cap_faces(&input);
    for order in [[bottom, top], [top, bottom]] {
        let hollow = nodes::kernel_ops::shell_faces(&input, 2., &order, &|| false).unwrap();
        assert!(hollow.native_is_closed());
        assert_indexed_box_wall_roles(&hollow);
    }
}

#[test]
fn box_open_at_top_and_bottom_survives_save_and_reload() {
    let mut graph = Graph::default();
    let box_node = graph.add(NodeKind::ExactBox, [0., 0.]).unwrap();
    for (key, value) in [("width", 20.), ("depth", 20.), ("height", 20.)] {
        graph
            .node_mut(box_node)
            .unwrap()
            .params
            .insert(key.into(), value);
    }

    // The face list is driven by a series so the saved graph carries plain values.
    let faces_node = graph.add(NodeKind::Series, [0., 160.]).unwrap();
    graph
        .node_mut(faces_node)
        .unwrap()
        .params
        .insert("count".into(), 2.);

    let shell = graph.add(NodeKind::ExactShellMulti, [260., 80.]).unwrap();
    graph.connect(box_node, shell, "brep").unwrap();
    graph.connect(faces_node, shell, "faces").unwrap();
    graph
        .node_mut(shell)
        .unwrap()
        .params
        .insert("thickness".into(), 2.);

    // Pick the opening faces from the evaluated box so the test does not depend on face order.
    let first = Evaluator::default().evaluate(&graph, &|| false);
    let box_brep = output_brep(&first, box_node);
    let (bottom, top) = cap_faces(&box_brep);
    {
        let node = graph.node_mut(faces_node).unwrap();
        node.params.insert("start".into(), bottom as f64);
        node.params
            .insert("step".into(), (top as f64) - (bottom as f64));
    }

    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    let hollow = output_brep(&evaluation, shell);
    assert!(hollow.is_closed());
    assert!(hollow.native_is_closed());
    let volume = hollow.volume().unwrap();
    // 20 x 20 x 20 outside minus a 16 x 16 x 20 through cavity.
    assert!((volume - 2880.).abs() < 1e-5, "volume {volume}");

    let project = Project::new("複数面シェルの保存", graph);
    let path = std::env::temp_dir().join(format!("nodes-shell-multi-{}.morph", std::process::id()));
    let _ = std::fs::remove_file(&path);
    persistence::save(&path, &project).unwrap();
    let loaded = persistence::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    let again = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let reloaded = output_brep(&again, shell);
    assert!(reloaded.is_closed());
    assert!(reloaded.native_is_closed());
    assert_eq!(reloaded.face_count(), hollow.face_count());
    let reloaded_volume = reloaded.volume().unwrap();
    assert!(
        (reloaded_volume - volume).abs() < 1e-5,
        "volume {reloaded_volume} != {volume}"
    );
}

#[test]
fn indexed_opening_does_not_remove_both_neighbours_of_a_tiny_bevel() {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{HalfSpace, convex_polyhedron};
    let mut planes = vec![
        HalfSpace {
            n: Vec3::X,
            d: 500.,
        },
        HalfSpace {
            n: -Vec3::X,
            d: 500.,
        },
        HalfSpace {
            n: Vec3::Y,
            d: 500.,
        },
        HalfSpace {
            n: -Vec3::Y,
            d: 500.,
        },
        HalfSpace { n: Vec3::Z, d: 50. },
        HalfSpace { n: -Vec3::Z, d: 0. },
    ];
    let q = std::f64::consts::FRAC_1_SQRT_2;
    for [x, y] in [[1., 1.], [-1., 1.], [1., -1.], [-1., -1.]] {
        planes.push(HalfSpace {
            n: Vec3::new(x * q, y * q, 0.),
            d: 999.9 * q,
        });
    }
    let solid = convex_polyhedron(&planes).unwrap();
    let faces = solid.faces(1e-3).unwrap();
    let top = faces
        .iter()
        .find(|f| (f.centroid.z - 50.).abs() < 1e-8)
        .unwrap()
        .index;
    let bevel = faces
        .iter()
        .find(|f| {
            (0. < f.centroid.z && f.centroid.z < 50.)
                && f.centroid.x > 499.9
                && f.centroid.y > 499.9
        })
        .unwrap()
        .index;
    let original = BrepValue::new(solid, &|| false).unwrap();
    let rejected = nodes::kernel_ops::shell_faces(&original, 2., &[bevel, top], &|| false)
        .expect_err("a 2 mm inset cannot reach the 0.1 mm bevel");
    assert!(
        rejected.contains("指定した面に開口が残りません"),
        "{rejected}"
    );
    let result =
        nodes::kernel_ops::shell_faces(&original, 0.025, &[bevel, top], &|| false).unwrap();
    assert!(result.native_is_closed() && result.is_closed());
    let measured = result.volume().unwrap();
    assert!(
        (measured - 29_996.983_673_080_802).abs() < 0.05,
        "{measured}"
    );
    assert_eq!(original.face_count(), 10);

    let after = result.body().faces(1e-3).unwrap();
    for axis in [Vec3::X, Vec3::Y] {
        let on_outer_wall = |face: &solidcraft_kernel::FaceInfo| {
            (axis.dot(face.centroid) - 500.).abs() < 1e-7
                && face.plane_normal.is_some_and(|n| n.dot(axis) > 1. - 1e-10)
        };
        let before_area: f64 = faces
            .iter()
            .filter(|f| on_outer_wall(f))
            .map(|f| f.area)
            .sum();
        let after_area: f64 = after
            .iter()
            .filter(|f| on_outer_wall(f))
            .map(|f| f.area)
            .sum();
        assert!(before_area > 49_980., "{before_area}");
        assert!(
            (before_area - after_area).abs() < 0.02,
            "{before_area} != {after_area}"
        );
    }
}

#[test]
fn far_neighbour_vertices_do_not_count_as_an_opened_shallow_bevel() {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{
        HalfSpace, convex_polyhedron, shell_convex_by_face_indices, transform,
    };

    let shallow = Vec3::new(1., 1e-4, 0.).normalized().unwrap();
    let planes = [
        HalfSpace {
            n: Vec3::X,
            d: 100.,
        },
        HalfSpace { n: -Vec3::X, d: 0. },
        HalfSpace {
            n: Vec3::Y,
            d: 100.,
        },
        HalfSpace { n: -Vec3::Y, d: 0. },
        HalfSpace { n: Vec3::Z, d: 20. },
        HalfSpace { n: -Vec3::Z, d: 0. },
        HalfSpace {
            n: shallow,
            d: 100.005 * shallow.x,
        },
    ];
    let local = convex_polyhedron(&planes).unwrap();
    let far = transform(&local, Vec3::new(800_000., 0., 0.), Vec3::ZERO, Vec3::Z, 0.).unwrap();
    let faces = far.faces(1e-3).unwrap();
    let bevel = faces
        .iter()
        .find(|f| f.plane_normal.is_some_and(|n| n.x > 0.99 && n.y > 5e-5))
        .expect("live shallow bevel")
        .index;
    let top = faces
        .iter()
        .find(|f| f.plane_normal.is_some_and(|n| n.z > 0.99))
        .expect("top face")
        .index;
    let err = shell_convex_by_face_indices(&far, &[bevel, top], 0.06).unwrap_err();
    assert!(
        err.to_string().contains("selected opening is too narrow"),
        "{err}"
    );
}

#[test]
fn translated_indexed_shell_keeps_a_small_unopened_cavity_bevel() {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::history::FaceOrigin;
    use solidcraft_kernel::{FaceInfo, HalfSpace, convex_polyhedron, transform};

    let q = std::f64::consts::FRAC_1_SQRT_2;
    let mut planes = vec![
        HalfSpace {
            n: Vec3::X,
            d: 500.,
        },
        HalfSpace {
            n: -Vec3::X,
            d: 500.,
        },
        HalfSpace {
            n: Vec3::Y,
            d: 500.,
        },
        HalfSpace {
            n: -Vec3::Y,
            d: 500.,
        },
        HalfSpace { n: Vec3::Z, d: 50. },
        HalfSpace { n: -Vec3::Z, d: 0. },
    ];
    for [x, y, leg] in [
        [1., 1., 0.1],
        [-1., 1., 0.02],
        [1., -1., 0.1],
        [-1., -1., 0.1],
    ] {
        planes.push(HalfSpace {
            n: Vec3::new(x * q, y * q, 0.),
            d: (1000. - leg) * q,
        });
    }
    let local = convex_polyhedron(&planes).unwrap();
    let shift = Vec3::new(65_536., 65_536., 16_384.);
    let far = transform(&local, shift, Vec3::ZERO, Vec3::Z, 0.).unwrap();
    let expected = 29_997.042_342_439_3;
    let mut volumes = Vec::new();

    for (body, offset) in [(local, Vec3::ZERO), (far, shift)] {
        let faces = body.faces(1e-3).unwrap();
        let top = faces
            .iter()
            .find(|f| f.plane_normal.is_some_and(|n| n.z > 0.99))
            .unwrap()
            .index;
        let north_east = faces
            .iter()
            .find(|f| f.plane_normal.is_some_and(|n| n.x > 0.70 && n.y > 0.70))
            .unwrap()
            .index;
        let northwest = Vec3::new(-q, q, 0.);
        let source_nw = faces
            .iter()
            .find(|f| {
                f.plane_normal
                    .is_some_and(|n| n.dot(northwest) > 1. - 1e-10)
            })
            .unwrap()
            .index;
        let original = BrepValue::new(body, &|| false).unwrap();
        assert!(original.native_is_closed());
        assert_eq!(original.face_count(), 10);
        let blocked = nodes::kernel_ops::shell_faces(&original, 2., &[north_east, top], &|| false)
            .unwrap_err();
        assert!(
            blocked.contains("指定した面に開口が残りません"),
            "{blocked}"
        );

        for selected in [[north_east, top], [top, north_east]] {
            // Check the indexed planar path directly; no curved fallback can
            // accidentally satisfy this test.
            let native =
                solidcraft_kernel::shell_convex_by_face_indices(original.body(), &selected, 0.025)
                    .unwrap_or_else(|e| panic!("shift {offset:?}, faces {selected:?}: {e}"));
            let result = BrepValue::new(native, &|| false).unwrap();
            assert!(result.native_is_closed() && result.is_closed());
            let volume = result.volume().unwrap();
            assert!(
                (volume - expected).abs() < 0.05,
                "shift {offset:?}: {volume}"
            );
            let after = result.body().faces(1e-3).unwrap();
            for axis in [Vec3::X, Vec3::Y, -Vec3::X] {
                let wall = |face: &&FaceInfo| {
                    (axis.dot(face.centroid - offset) - 500.).abs() < 1e-7
                        && face.plane_normal.is_some_and(|n| n.dot(axis) > 1. - 1e-10)
                };
                let before: f64 = faces.iter().filter(wall).map(|f| f.area).sum();
                let after: f64 = after.iter().filter(wall).map(|f| f.area).sum();
                assert!(before > 49_980. && (before - after).abs() < 0.02);
            }
            // Volume alone misses the tiny retained NW inner face (~0.00072 mm³).
            let support = (1000. - 0.02) * q - 0.025;
            let history = result.body().history().expect("indexed shell history");
            assert_eq!(history.operands, 1);
            let cavity_bevel_area: f64 = after
                .iter()
                .filter(|face| {
                    result.body().planar_face(face.index).is_some_and(|plane| {
                        (northwest.dot(plane.origin - offset) - support).abs() < 2e-7
                            && plane.normal().dot(-northwest) > 1. - 1e-10
                    })
                })
                .map(|face| {
                    assert!(
                        history.faces[face.index]
                            .origins
                            .contains(&FaceOrigin::Offset {
                                operand: 0,
                                face: source_nw,
                            }),
                        "incorrect source for the retained NW inner facet"
                    );
                    face.area
                })
                .sum();
            assert!(
                (cavity_bevel_area - 0.378_490_316_612_137).abs() < 1e-4,
                "shift {offset:?}, faces {selected:?}: cavity NW area {cavity_bevel_area}"
            );
            volumes.push(volume);
        }
    }
    assert!(
        volumes.iter().all(|v| (v - volumes[0]).abs() < 0.05),
        "{volumes:?}"
    );
}

/// `ExactShell` documents "開ける面 = -2" as hollowing without an opening, but
/// the kernel refused every request without an opening ("select at least one
/// face to remove"). A convex box must hollow into a sealed inner void.
#[test]
fn exact_shell_without_opening_leaves_a_sealed_void() {
    let mut graph = Graph::default();
    let solid = graph.add(NodeKind::ExactBox, [0., 0.]).unwrap();
    let shell = graph.add(NodeKind::ExactShell, [260., 0.]).unwrap();
    graph.connect(solid, shell, "brep").unwrap();
    let params = &mut graph.node_mut(shell).unwrap().params;
    params.insert("thickness".into(), 2.);
    params.insert("open".into(), -2.);
    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    if let Err(error) = &evaluation.outputs[&shell] {
        panic!("closed shell failed: {error}");
    }
    let hollow = output_brep(&evaluation, shell);
    assert!(hollow.is_closed() && hollow.native_is_closed());
    // ExactBox defaults to 40 x 40 x 30; the void is inset by 2 on every side.
    let expected = 40. * 40. * 30. - 36. * 36. * 26.;
    let volume = hollow.volume().expect("closed hollow has a volume");
    assert!(
        (volume - expected).abs() < 1e-6 * expected,
        "{volume} != {expected}"
    );
    // Outer box and inner void: twelve planar faces, none removed.
    assert_eq!(hollow.face_count(), 12);
}
