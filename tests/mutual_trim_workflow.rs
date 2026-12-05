//! End-to-end workflow for `ExactMutualTrim`: an XY sheet and a lofted YZ sheet cut each other,
//! the two open results are saved and reloaded. The YZ sheet ends on the XY sheet, so it is kept
//! whole while the XY sheet is cut in half.
use nodes::engine::Evaluator;
use nodes::kernel_bridge::BrepValue;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use nodes::persistence::{self, Project};
use std::sync::Arc;

fn area(brep: &BrepValue) -> f64 {
    brep.body()
        .faces(1e-3)
        .unwrap()
        .iter()
        .map(|face| face.area)
        .sum()
}

fn point(graph: &mut Graph, x: f64, y: f64, z: f64) -> NodeId {
    let id = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    for (key, value) in [("x", x), ("y", y), ("z", z)] {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn concat(graph: &mut Graph, first: NodeId, second: NodeId, at: [f32; 2]) -> NodeId {
    let id = graph.add(NodeKind::ConcatList, at).unwrap();
    graph.connect(first, id, "a").unwrap();
    graph.connect(second, id, "b").unwrap();
    id
}

fn output_breps(evaluation: &nodes::engine::Evaluation, id: NodeId) -> Vec<Arc<BrepValue>> {
    match &evaluation.outputs[&id].as_ref().unwrap().branches[&vec![0]][..] {
        [Value::Brep(a), Value::Brep(b)] => vec![Arc::clone(a), Arc::clone(b)],
        other => panic!("expected two B-reps, got {other:?}"),
    }
}

#[test]
fn two_crossing_sheets_are_trimmed_and_survive_save_and_reload() {
    let mut graph = Graph::default();

    let rectangle = graph.add(NodeKind::Rectangle, [0., 0.]).unwrap();
    for (key, value) in [("width", 20.), ("depth", 10.)] {
        graph
            .node_mut(rectangle)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    let sheet_a = graph.add(NodeKind::ExactPatch, [200., 0.]).unwrap();
    graph.connect(rectangle, sheet_a, "curve").unwrap();

    // A 10 x 10 sheet in the plane x = 0: a closed rectangle patched from four points.
    let p0 = point(&mut graph, 0., -5., 0.);
    let p1 = point(&mut graph, 0., 5., 0.);
    let p2 = point(&mut graph, 0., 5., 10.);
    let p3 = point(&mut graph, 0., -5., 10.);
    let bottom = concat(&mut graph, p0, p1, [200., 100.]);
    let top = concat(&mut graph, p2, p3, [200., 200.]);
    let both = concat(&mut graph, bottom, top, [300., 150.]);
    let outline = graph.add(NodeKind::CurvePolyline, [400., 150.]).unwrap();
    graph.connect(both, outline, "points").unwrap();
    graph
        .node_mut(outline)
        .unwrap()
        .params
        .insert("closed".into(), 1.);
    let sheet_b = graph.add(NodeKind::ExactPatch, [500., 150.]).unwrap();
    graph.connect(outline, sheet_b, "curve").unwrap();

    let trim = graph.add(NodeKind::ExactMutualTrim, [600., 80.]).unwrap();
    graph.connect(sheet_a, trim, "brep").unwrap();
    graph.connect(sheet_b, trim, "other").unwrap();
    for (key, value) in [
        ("ax", 5.),
        ("ay", 0.),
        ("az", 0.),
        ("bx", 0.),
        ("by", 0.),
        ("bz", 5.),
        ("extend", 0.),
    ] {
        graph
            .node_mut(trim)
            .unwrap()
            .params
            .insert(key.into(), value);
    }

    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    let trimmed = output_breps(&evaluation, trim);
    assert_eq!(trimmed.len(), 2);
    for brep in &trimmed {
        assert!(!brep.is_closed());
        assert_eq!(brep.face_count(), 1);
        assert!((area(brep) - 100.).abs() < 1e-6, "area {}", area(brep));
        assert!(brep.volume().is_none());
    }
    let areas: Vec<f64> = trimmed.iter().map(|brep| area(brep)).collect();

    let project = Project::new("相互トリムの保存", graph);
    let path = std::env::temp_dir().join(format!("nodes-mutual-trim-{}.morph", std::process::id()));
    let _ = std::fs::remove_file(&path);
    persistence::save(&path, &project).unwrap();
    let loaded = persistence::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    let again = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let reloaded = output_breps(&again, trim);
    assert_eq!(reloaded.len(), trimmed.len());
    for (before, after) in trimmed.iter().zip(&reloaded) {
        assert_eq!(after.face_count(), before.face_count());
        assert!(
            (area(after) - area(before)).abs() < 1e-6,
            "area {} != {}",
            area(after),
            area(before)
        );
    }
    assert_eq!(
        areas,
        reloaded.iter().map(|brep| area(brep)).collect::<Vec<_>>()
    );
}

#[test]
fn an_invalid_input_reports_a_japanese_error_after_reload() {
    let mut graph = Graph::default();
    let node = graph.add(NodeKind::ExactMutualTrim, [0., 0.]).unwrap();
    let path = std::env::temp_dir().join(format!(
        "nodes-mutual-trim-invalid-{}.morph",
        std::process::id()
    ));
    let project = Project::new("相互トリムの入力不足", graph);
    let _ = std::fs::remove_file(&path);
    persistence::save(&path, &project).unwrap();
    let loaded = persistence::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    let evaluation = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let error = evaluation.outputs[&node].as_ref().unwrap_err();
    assert!(error.contains("B-rep"), "{error}");
    let spec = NodeKind::ExactMutualTrim.spec();
    assert_eq!(spec.label, "相互トリム");
    assert_eq!(spec.inputs.len(), 9);
    assert_eq!(spec.inputs[0].key, "brep");
    assert_eq!(spec.inputs[1].key, "other");
}

#[test]
fn unresolved_crossing_never_succeeds_as_two_untrimmed_sheets() {
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};

    let patch = |plane: &Plane, u0: f64, u1: f64| {
        let outer = Loop2::polygon(&[
            Vec2::new(u0, 0.),
            Vec2::new(u1, 0.),
            Vec2::new(u1, 7.),
            Vec2::new(u0, 7.),
        ]);
        let body = solidcraft_kernel::patch_region(
            plane,
            &Region2 {
                outer,
                holes: vec![],
            },
        )
        .unwrap();
        BrepValue::new(body, &|| false).unwrap()
    };

    for origin in [Vec3::ZERO, Vec3::new(65_536., -32_768., 16_384.)] {
        let xy = Plane::new(origin, Vec3::X, Vec3::Y).unwrap();
        let a = patch(&xy, -4., 12.);
        let at = origin + Vec3::new(2., 0., 0.);
        let keep_a = [origin.x - 2., origin.y + 3., origin.z];
        for (slope, supported) in [(2_f64.powi(-10), true), (2_f64.powi(-21), false)] {
            let along = Vec3::new((1. - slope * slope).sqrt(), 0., slope);
            let plane = Plane::new(at, along, Vec3::Y).unwrap();
            let b = patch(&plane, -3., 9.);
            let p = at + along * 2. + Vec3::Y * 3.;
            let result = nodes::kernel_ops::mutual_trim_sheets(
                &a,
                &b,
                keep_a,
                [p.x, p.y, p.z],
                false,
                &|| false,
            );
            if supported {
                let (ta, tb) = result.unwrap();
                assert!((area(&ta) - 42.).abs() < 1e-5);
                assert!((area(&tb) - 63.).abs() < 1e-5);
            } else {
                let error = result.unwrap_err();
                assert!(error.contains("交差が浅すぎて"), "{error}");
            }
        }

        let perpendicular = Plane::new(at, Vec3::Z, Vec3::Y).unwrap();
        let b = patch(&perpendicular, 0., 9.);
        let p = [at.x, at.y + 3., at.z + 2.];
        let (ta, tb) =
            nodes::kernel_ops::mutual_trim_sheets(&a, &b, keep_a, p, false, &|| false).unwrap();
        assert!((area(&ta) - 42.).abs() < 1e-6);
        assert!((area(&tb) - 63.).abs() < 1e-6);

        let gap = patch(&perpendicular, 2_f64.powi(-18), 9.);
        let error = nodes::kernel_ops::mutual_trim_sheets(&a, &gap, keep_a, p, false, &|| false)
            .unwrap_err();
        assert!(error.contains("2つの面が交差していません"), "{error}");

        for bad in [[at.x, at.y + 3., at.z - 2.], [at.x, at.y + 3., at.z]] {
            let error =
                nodes::kernel_ops::mutual_trim_sheets(&a, &b, keep_a, bad, false, &|| false)
                    .unwrap_err();
            assert!(
                error.contains("指定した点の側に残る面がありません")
                    || error.contains("残す点が切る面の上にあります"),
                "{error}"
            );
        }
    }
}

#[test]
fn curved_planar_boundary_cannot_hide_a_native_shallow_crossing() {
    use nodes::curve_geometry::CurveGeometry;
    use nodes::model::Curve;
    use solidcraft_geom::Vec3;

    // Use the same rational circle wires as the actual circle node. The Arc
    // sketch constructor is a separate path and can fail to attach a plane.
    let disk = |center, normal| {
        let geometry = CurveGeometry::circle(center, normal, 5.).unwrap();
        let curve = Curve {
            points: geometry.preview(96, &|| false).unwrap(),
            closed: geometry.closed().unwrap(),
            geometry: Some(geometry),
        };
        nodes::kernel_ops::planar_patch(&curve, &|| false).unwrap()
    };
    let slope = 2_f64.powi(-21);
    let along = Vec3::new((1. - slope * slope).sqrt(), 0., slope);
    for origin in [Vec3::ZERO, Vec3::new(65_536., -32_768., 16_384.)] {
        let center = [origin.x, origin.y, origin.z];
        let a = disk(center, [0., 0., 1.]);
        let b = disk(center, [-slope, 0., along.x]);
        let p = origin + Vec3::X * 2.;
        let q = origin + along * 2.;
        let error = nodes::kernel_ops::mutual_trim_sheets(
            &a,
            &b,
            [p.x, p.y, p.z],
            [q.x, q.y, q.z],
            false,
            &|| false,
        )
        .unwrap_err();
        assert!(error.contains("交差が浅すぎて"), "{error}");
    }
}

#[test]
fn circular_patch_workflow_never_reports_a_shallow_crossing_as_unchanged() {
    for (origin, exponent, accepts) in [
        ([0., 0., 0.], -10, true),
        ([0., 0., 0.], -21, false),
        ([65_536., -32_768., 16_384.], -21, false),
    ] {
        let [x, y, z] = origin;
        let s = 2_f64.powi(exponent);
        let c = (1. - s * s).sqrt();
        let mut graph = Graph::default();
        let center = point(&mut graph, x, y, z);
        let normals = [point(&mut graph, 0., 0., 1.), point(&mut graph, -s, 0., c)];
        let mut patches = Vec::new();
        for normal in normals {
            let circle = graph.add(NodeKind::CurveCircleCnr, [0., 0.]).unwrap();
            graph.connect(center, circle, "center").unwrap();
            graph.connect(normal, circle, "normal").unwrap();
            graph
                .node_mut(circle)
                .unwrap()
                .params
                .insert("radius".into(), 5.);
            let patch = graph.add(NodeKind::ExactPatch, [0., 0.]).unwrap();
            graph.connect(circle, patch, "curve").unwrap();
            patches.push(patch);
        }
        let trim = graph.add(NodeKind::ExactMutualTrim, [0., 0.]).unwrap();
        graph.connect(patches[0], trim, "brep").unwrap();
        graph.connect(patches[1], trim, "other").unwrap();
        for (name, value) in [
            ("ax", x + 2.),
            ("ay", y),
            ("az", z),
            ("bx", x + 2. * c),
            ("by", y),
            ("bz", z + 2. * s),
            ("extend", 0.),
        ] {
            graph
                .node_mut(trim)
                .unwrap()
                .params
                .insert(name.into(), value);
        }
        let project = Project::new("円盤のごく浅い相互トリム", graph);
        let path = std::env::temp_dir().join(format!(
            "nodes-mutual-trim-circular-{}-{x}-{exponent}.morph",
            std::process::id()
        ));
        persistence::save(&path, &project).unwrap();
        let loaded = persistence::load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        for graph in [&project.graph, &loaded.graph] {
            let evaluation = Evaluator::default().evaluate(graph, &|| false);
            for id in &patches {
                assert!(
                    evaluation.outputs[id].is_ok(),
                    "disk input: {:?}",
                    evaluation.outputs[id]
                );
            }
            if accepts {
                for sheet in output_breps(&evaluation, trim) {
                    assert!(!sheet.is_closed());
                    assert!((area(&sheet) - 12.5 * std::f64::consts::PI).abs() < 0.02);
                }
            } else {
                let error = evaluation.outputs[&trim].as_ref().unwrap_err();
                assert!(error.contains("交差が浅すぎて"), "{error}");
            }
        }
    }
}
