//! Independent reconstruction fixtures; no new node or codec registration.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{History, Project, decode_project, encode_normal_copy};
use nodes::reconstruction::{
    GridRecovery, StrokeFrame, fit_ordered_stroke, fit_organized_grid, prepare_unorganized_scan,
};
use nodes::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::Instant;

fn frame() -> StrokeFrame {
    StrokeFrame {
        origin: [10., 20., 30.],
        x: [0., 1., 0.],
        y: [0., 0., 1.],
        units_per_sample: 2.,
    }
}

#[test]
fn pen_noise_and_calibrated_corners() {
    let points: Vec<_> = (0..=20)
        .map(|i| [i as f64, if i % 2 == 0 { 0. } else { 0.02 }])
        .collect();
    let start = Instant::now();
    let fit = fit_ordered_stroke(&points, frame(), 0.05, false, &|| false).unwrap();
    assert_eq!(fit.retained_indices, [0, 20]);
    assert!((fit.stats.max - 0.04).abs() < 1e-12);
    assert!((fit.stats.rms - 0.04 * (10.0_f64 / 21.).sqrt()).abs() < 1e-12);
    let g = fit.curve.geometry.as_ref().unwrap();
    assert_eq!(
        g.as_nurbs().unwrap().control_points(),
        [[10., 20., 30.], [10., 60., 30.]]
    );
    println!(
        "stroke: {:?}, max={}, rms={}",
        start.elapsed(),
        fit.stats.max,
        fit.stats.rms
    );

    let ring = [
        [0., 0.],
        [1., 0.],
        [2., 0.],
        [2., 1.],
        [2., 2.],
        [1., 2.],
        [0., 2.],
        [0., 1.],
        [0., 0.],
    ];
    let fit = fit_ordered_stroke(&ring, frame(), 0.001, true, &|| false).unwrap();
    assert!(fit.curve.closed);
    assert_eq!(fit.retained_indices, [0, 2, 4, 6, 8]);
    assert_eq!(fit.stats.max, 0.);
    assert!(fit_ordered_stroke(&ring[..8], frame(), 0.1, true, &|| false).is_err());
    assert!(fit_ordered_stroke(&ring, frame(), 100., true, &|| false).is_err());
    assert!(fit_ordered_stroke(&ring, frame(), 0.1, true, &|| true).is_err());
    let mut invalid = frame();
    invalid.units_per_sample = 0.;
    assert!(fit_ordered_stroke(&ring, invalid, 0.1, true, &|| false).is_err());
}

fn grid(n: usize, m: usize, curved: bool) -> Vec<Option<[f64; 3]>> {
    (0..n)
        .flat_map(|i| {
            (0..m).map(move |j| {
                let x = i as f64 / (n - 1) as f64;
                let y = j as f64 / (m - 1) as f64;
                let z = if curved {
                    0.3 * x * x
                        + 0.2 * y * y
                        + 0.1 * x * y
                        + if (i + j) % 2 == 0 { 0.002 } else { -0.002 }
                } else {
                    2. * x - y
                };
                Some([x, y, z])
            })
        })
        .collect()
}

#[test]
fn grid_fit_residuals_and_missing_regions() {
    for (curved, tolerance) in [(false, 1e-10), (true, 0.02)] {
        let samples = grid(41, 33, curved);
        let start = Instant::now();
        let GridRecovery::Candidate {
            surface,
            residuals,
            stats,
            outside_tolerance,
        } = fit_organized_grid(&samples, [41, 33], [6, 5], tolerance, &|| false).unwrap()
        else {
            panic!("expected complete grid");
        };
        assert!(outside_tolerance.is_empty());
        assert_eq!(stats.count, samples.len());
        assert!(stats.max <= tolerance);
        let ExactSurface::Nurbs { nu, nv, pu, pv, .. } = surface.geometry().exact_form().unwrap()
        else {
            panic!("expected editable NURBS");
        };
        assert_eq!([nu, nv, pu, pv], [6, 5, 1, 1]);
        for (i, &p) in samples.iter().enumerate() {
            let p = p.unwrap();
            let q = surface
                .geometry()
                .evaluate((i / 33) as f64 / 40., (i % 33) as f64 / 32.)
                .unwrap()
                .point;
            let d = p
                .iter()
                .zip(q)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
                .sqrt();
            assert!((d - residuals[i]).abs() < 1e-12);
        }
        println!(
            "grid curved={curved}: {:?}, max={}, rms={}, patches=1",
            start.elapsed(),
            stats.max,
            stats.rms
        );
    }
    let mut samples = grid(5, 5, true);
    samples[12] = None;
    let GridRecovery::Missing {
        missing_indices,
        unassigned_indices,
    } = fit_organized_grid(&samples, [5, 5], [3, 3], 0.1, &|| false).unwrap()
    else {
        panic!("must not fill unseen samples");
    };
    assert_eq!(missing_indices, [12]);
    assert_eq!(unassigned_indices.len(), 24);
    assert!(!unassigned_indices.contains(&12));
    assert!(fit_organized_grid(&samples, [5, 5], [3, 3], 0.1, &|| true).is_err());
    assert!(fit_organized_grid(&samples, [usize::MAX, 5], [3, 3], 0.1, &|| false).is_err());

    let GridRecovery::Candidate {
        outside_tolerance, ..
    } = fit_organized_grid(&grid(9, 9, true), [9, 9], [2, 2], 0.001, &|| false).unwrap()
    else {
        panic!("expected flagged approximate candidate");
    };
    assert!(!outside_tolerance.is_empty());
}

#[test]
fn reuse_point_cloud_preprocessing() {
    let samples: Vec<_> = grid(12, 12, false).into_iter().flatten().collect();
    let result = prepare_unorganized_scan(&samples, Some(0.08), None, 8, &|| false).unwrap();
    assert_eq!(result.input_count, samples.len());
    assert_eq!(result.points.len(), result.normals.len());
    let expected = [
        -2. / 6.0_f64.sqrt(),
        1. / 6.0_f64.sqrt(),
        1. / 6.0_f64.sqrt(),
    ];
    for normal in result.normals {
        let dot = normal.iter().zip(expected).map(|(a, b)| a * b).sum::<f64>();
        assert!((dot.abs() - 1.).abs() < 1e-10);
    }
    assert!(prepare_unorganized_scan(&samples, Some(0.), None, 8, &|| false).is_err());
}

#[test]
fn native_curve_surface_bake_reload_and_control_edit_undo() {
    let curve = fit_ordered_stroke(&[[0., 0.], [1., 1.], [2., 0.]], frame(), 0., false, &|| {
        false
    })
    .unwrap()
    .curve;
    let GridRecovery::Candidate { surface, .. } =
        fit_organized_grid(&grid(5, 5, true), [5, 5], [3, 3], 0.1, &|| false).unwrap()
    else {
        panic!("expected surface");
    };
    let curve_tree = Tree::single(Value::Curve(Arc::new(curve)));
    let surface_tree = Tree::single(Value::Surface(Arc::new(*surface)));
    let mut graph = Graph::default();
    let curve_id = graph.add(NodeKind::CurvePolyline, [0., 0.]).unwrap();
    let surface_id = graph.add(NodeKind::BilinearSurface, [100., 0.]).unwrap();
    graph.bake_node(curve_id, &curve_tree).unwrap();
    graph.bake_node(surface_id, &surface_tree).unwrap();
    let mut project = Project::new("reconstruction fixture", graph);
    let saved = encode_normal_copy(&project).unwrap();
    project = decode_project(&saved).unwrap();
    let original = Evaluator::default().evaluate(&project.graph, &|| false);
    assert_eq!(original.outputs[&curve_id].as_ref().unwrap(), &curve_tree);
    let original_surface = original.outputs[&surface_id].as_ref().unwrap();
    let Value::Surface(value) = &original_surface.branches[&vec![0]][0] else {
        panic!("expected surface value");
    };
    let mut form = value.geometry().exact_form().unwrap();
    let ExactSurface::Nurbs { points, .. } = &mut form else {
        panic!("expected NURBS controls");
    };
    points[0][2] += 0.1;
    let edited = SurfaceValue::new(Surface::from_exact_form(form).unwrap(), &|| false).unwrap();
    let edited_tree = Tree::single(Value::Surface(Arc::new(edited)));
    let mut history = History::default();
    history.checkpoint(&project);
    project.graph.unbake_node(surface_id).unwrap();
    project.graph.bake_node(surface_id, &edited_tree).unwrap();
    let edited_reload = decode_project(&encode_normal_copy(&project).unwrap()).unwrap();
    assert_eq!(
        Evaluator::default()
            .evaluate(&edited_reload.graph, &|| false)
            .outputs[&surface_id]
            .as_ref()
            .unwrap(),
        &edited_tree
    );
    assert!(history.undo(&mut project));
    assert_eq!(
        Evaluator::default()
            .evaluate(&project.graph, &|| false)
            .outputs[&surface_id]
            .as_ref()
            .unwrap(),
        original_surface
    );
}

fn run_cli(input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nodes-reconstruct"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn standalone_cli_emits_native_project_only_for_reviewable_candidate() {
    let output = run_cli(
        r#"{"kind":"stroke","samples":[[0,0],[1,1],[2,0]],
        "frame":{"origin":[0,0,0],"x":[1,0,0],"y":[0,1,0],"units_per_sample":2},
        "closed":false,"tolerance":0.01}"#,
    );
    assert!(output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(report["status"], "candidate_requires_review");
    let project = decode_project(&output.stdout).unwrap();
    assert_eq!(project.graph.nodes.len(), 1);
    assert!(project.graph.nodes[0].baked.is_some());
    let missing = run_cli(
        r#"{"kind":"grid","samples":[[0,0,0],[0,1,0],null,[1,1,0]],
        "dimensions":[2,2],"controls":[2,2],"tolerance":0.01}"#,
    );
    assert_eq!(missing.status.code(), Some(2));
    assert!(missing.stdout.is_empty());
    let report: serde_json::Value = serde_json::from_slice(&missing.stderr).unwrap();
    assert_eq!(report["status"], "missing_samples");
    assert_eq!(report["missing_indices"], serde_json::json!([2]));
}
