//! Reusable parts follow the same bounded regular-file contract as projects.
use nodes::cluster;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);
struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("nodes-part-io-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn existing_graph() -> Graph {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [12., 34.]).unwrap();
    graph
}

#[test]
fn part_directories_are_rejected_before_reading_and_leave_the_graph_unchanged() {
    let temp = TempDir::new();
    let mut graph = existing_graph();
    let before = graph.clone();
    let error = cluster::load_part(&temp.0, &mut graph).unwrap_err();
    assert!(error.contains("通常のファイル"), "{error}");
    assert_eq!(graph, before);
}

#[test]
fn regular_parts_still_load_evaluate_and_keep_bounded_failure_atomic() {
    let temp = TempDir::new();
    let path = temp.0.join("reusable.morphpart");
    let mut source = Graph::default();
    let node = source.add(NodeKind::Number, [0., 0.]).unwrap();
    source
        .node_mut(node)
        .unwrap()
        .params
        .insert("value".into(), 42.);
    let instance = cluster::group_nodes(&mut source, &[node], "Answer").unwrap();
    let definition = source.node(instance).unwrap().cluster.unwrap();
    cluster::save_part(&path, &source, definition).unwrap();

    let mut target = existing_graph();
    let imported = cluster::load_part(&path, &mut target).unwrap();
    let node = cluster::instantiate(&mut target, imported, [200., 0.]).unwrap();
    let result = Evaluator::default().evaluate(&target, &|| false);
    let values: Vec<_> = result.outputs[&node]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .cloned()
        .collect();
    assert_eq!(values, vec![Value::Number(42.)]);

    let before = target.clone();
    fs::File::create(&path)
        .unwrap()
        .set_len((cluster::MAX_PART_BYTES + 1) as u64)
        .unwrap();
    assert!(cluster::load_part(&path, &mut target).is_err());
    assert_eq!(target, before);
    fs::write(&path, b"{invalid").unwrap();
    assert!(cluster::load_part(&path, &mut target).is_err());
    assert_eq!(target, before);
}

#[cfg(unix)]
#[test]
fn fifo_parts_are_rejected_without_waiting_for_a_writer() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    const CHILD_PATH: &str = "NODES_PART_IO_TEST_FIFO";

    // Re-execute only this test in a child so a regression cannot leave a
    // permanently blocked reader thread in the test process.
    if let Some(path) = std::env::var_os(CHILD_PATH) {
        let mut graph = existing_graph();
        let before = graph.clone();
        let error = cluster::load_part(std::path::Path::new(&path), &mut graph).unwrap_err();
        assert!(error.contains("通常のファイル"), "{error}");
        assert_eq!(graph, before);
        return;
    }

    let temp = TempDir::new();
    let fifo = temp.0.join("named-pipe.morphpart");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "fifo_parts_are_rejected_without_waiting_for_a_writer",
            "--nocapture",
        ])
        .env(CHILD_PATH, &fifo)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("could not poll part loader: {error}");
            }
        }
        if Instant::now() >= deadline {
            let killed = child.kill();
            let waited = child.wait();
            panic!("part loader waited for a FIFO writer: kill={killed:?}, wait={waited:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

// Regression: a restricted IGES Type 128 domain is honoured for natural bilinear boundaries.
mod iges_authored_surface_domain {
    use solidcraft_kernel::{iges_import, measure};

    fn rel(a: f64, b: f64) -> f64 {
        (a - b).abs() / b.abs().max(1e-9)
    }

    fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
    }

    fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }

    fn mul(a: [f64; 3], k: f64) -> [f64; 3] {
        [a[0] * k, a[1] * k, a[2] * k]
    }

    /// An IGES file from (type, form, parameters) entities, in order (pointers are 2k + 1).
    fn iges_file(ents: &[(i64, i64, String)]) -> String {
        let placed: Vec<(i64, i64, String, i64)> = ents
            .iter()
            .map(|(t, f, p)| (*t, *f, p.clone(), 0))
            .collect();
        iges_file_placed(&placed)
    }

    /// Like [`iges_file`], with each entity's transformation matrix pointer (0 for none).
    fn iges_file_placed(ents: &[(i64, i64, String, i64)]) -> String {
        let mut out = vec![
            format!("{:<72}S{:>7}", "test", 1),
            format!("{:<72}G{:>7}", "1H,,1H;,,,,,,,,,,,1.,2,2HMM,,,,1.E-6;", 1),
        ];
        let mut p_lines: Vec<(usize, String)> = Vec::new();
        let mut starts = Vec::new();
        for (k, (t, _, p, _)) in ents.iter().enumerate() {
            starts.push(p_lines.len() + 1);
            let text = format!("{t},{p};");
            let chars: Vec<char> = text.chars().collect();
            for c in chars.chunks(64) {
                p_lines.push((2 * k + 1, c.iter().collect()));
            }
        }
        for (k, (t, form, _, xf)) in ents.iter().enumerate() {
            let count = p_lines.iter().filter(|(d, _)| *d == 2 * k + 1).count();
            out.push(format!(
                "{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}",
                t,
                starts[k],
                0,
                0,
                0,
                0,
                xf,
                0,
                "00000000",
                2 * k + 1
            ));
            out.push(format!(
                "{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}",
                t,
                0,
                0,
                count,
                form,
                0,
                0,
                "",
                0,
                2 * k + 2
            ));
        }
        for (i, (d, l)) in p_lines.iter().enumerate() {
            out.push(format!("{l:<64}{d:>8}P{:>7}", i + 1));
        }
        out.push(format!("{:<72}T{:>7}", "", 1));
        out.join("\n")
    }

    fn type128_domain_patch(
        corners: [[f64; 3]; 4],
        weights: [f64; 4],
        domain: [f64; 4],
    ) -> (i64, i64, String) {
        let numbers = |xs: &[f64]| {
            xs.iter()
                .map(|v| format!("{v:?}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        let polynomial = u8::from(weights.iter().all(|w| *w == weights[0]));
        (
            128,
            1,
            format!(
                "1,1,1,1,0,0,{polynomial},0,0,0.,0.,1.,1.,0.,0.,1.,1.,{},{},{}",
                numbers(&weights),
                numbers(&corners.concat()),
                numbers(&domain)
            ),
        )
    }

    #[test]
    fn type_128_natural_boundary_obeys_the_authored_parameter_rectangle() {
        let corners = [[0., 0., 0.], [20., 0., 0.], [0., 10., 0.], [20., 10., 0.]];
        let authored = [0.25, 0.75, 0.2, 0.8];
        for (domain, expected_area) in [([0.0, 1.0, 0.0, 1.0], 200.0), (authored, 60.0)] {
            for wrap in [false, true] {
                // A standalone point reserves DE 1; the patch is DE 3.
                let mut ents = vec![
                    (116, 0, "0.,0.,0.,0".into()),
                    type128_domain_patch(corners, [1.0; 4], domain),
                ];
                if wrap {
                    ents.push((144, 0, "3,0,0,0".into()));
                }
                let doc = iges_import(&iges_file(&ents)).unwrap();
                let [body] = doc.bodies.as_slice() else {
                    panic!("expected a single patch")
                };
                assert!(!body.closed && body.file_faces == 1);
                let area = measure(&body.body).unwrap().area;
                assert!(
                    rel(area, expected_area) < 1e-7,
                    "{area} vs {expected_area}, wrapped={wrap}"
                );
            }
        }
    }

    #[test]
    fn type_128_restricted_carriers_sew_using_their_authored_edges() {
        let c = |i: usize| {
            [
                if i & 1 == 0 { 0.0 } else { 10.0 },
                if i & 2 == 0 { 0.0 } else { 20.0 },
                if i & 4 == 0 { 0.0 } else { 30.0 },
            ]
        };
        let mut ents = vec![(116, 0, "0.,0.,0.,0".into())];
        for [a, b, d, e] in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            let a = c(a);
            let u = sub(c(b), a);
            let v = sub(c(e), a);
            assert_eq!(add(add(a, u), v), c(d));
            let at = |s, t| add(add(a, mul(u, s)), mul(v, t));
            ents.push(type128_domain_patch(
                [at(-1., -1.), at(2., -1.), at(-1., 2.), at(2., 2.)],
                [1.; 4],
                [1. / 3., 2. / 3., 1. / 3., 2. / 3.],
            ));
        }
        let doc = iges_import(&iges_file(&ents)).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let [body] = doc.bodies.as_slice() else {
            panic!("expected a single box")
        };
        assert!(body.closed && body.file_faces == 6);
        let m = measure(&body.body).unwrap();
        assert!(rel(m.volume, 6000.0) < 1e-6 && rel(m.area, 2200.0) < 1e-6);
    }

    #[test]
    fn type_128_does_not_guess_reversed_natural_boundaries() {
        let corners = [[0., 0., 0.], [20., 0., 0.], [0., 10., 0.], [20., 10., 0.]];
        let ents = [
            (116, 0, "0.,0.,0.,0".into()),
            type128_domain_patch(corners, [1.0; 4], [0.75, 0.25, 0.2, 0.8]),
        ];
        let error = iges_import(&iges_file(&ents)).unwrap_err().to_string();
        assert!(
            error.contains("invalid B-spline surface parameter rectangle"),
            "{error}"
        );
    }

    #[test]
    fn type_128_homogeneous_subrectangle_retains_unequal_weights() {
        let corners = [[0., 0., 0.], [20., 0., 0.], [0., 10., 0.], [20., 10., 0.]];
        let weights = [1.0, 2.0, 3.0, 4.0];
        let domain = [0.25, 0.75, 0.2, 0.8];
        let sample = |u, v| -> [f64; 3] {
            let f = [(1.0 - u) * (1.0 - v), u * (1.0 - v), (1.0 - u) * v, u * v];
            let q: [f64; 4] = std::array::from_fn(|i| f[i] * weights[i]);
            let sum: f64 = q.iter().sum();
            std::array::from_fn(|axis| (0..4).map(|i| q[i] * corners[i][axis]).sum::<f64>() / sum)
        };
        let [u0, u1, v0, v1] = domain;
        let p = [
            sample(u0, v0),
            sample(u1, v0),
            sample(u1, v1),
            sample(u0, v1),
        ];
        let expected_area = 0.5
            * (0..4)
                .map(|i| p[i][0] * p[(i + 1) % 4][1] - p[i][1] * p[(i + 1) % 4][0])
                .sum::<f64>()
                .abs();
        let ents = [
            (116, 0, "0.,0.,0.,0".into()),
            type128_domain_patch(corners, weights, domain),
        ];
        let doc = iges_import(&iges_file(&ents)).unwrap();
        let [body] = doc.bodies.as_slice() else {
            panic!("expected one rational patch")
        };
        let area = measure(&body.body).unwrap().area;
        assert!(rel(area, expected_area) < 2e-4, "{area} vs {expected_area}");
    }

    #[test]
    fn type_128_does_not_substitute_the_support_for_a_restricted_quadratic_surface() {
        let p = |end| {
            (
                128,
                1,
                format!(
                    "2,1,2,1,0,0,1,0,0,0.,0.,0.,1.,1.,1.,0.,0.,1.,1.,1.,1.,1.,1.,1.,1.,0.,0.,0.,10.,0.,0.,20.,0.,0.,0.,10.,0.,10.,10.,0.,20.,10.,0.,0.,{end:?},0.,1."
                ),
            )
        };
        let point = (116, 0, "0.,0.,0.,0".into());
        assert!(iges_import(&iges_file(&[point.clone(), p(1.0)])).is_ok());
        let error = iges_import(&iges_file(&[point, p(0.75)]))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("restricted natural boundary supported only for bilinear"),
            "{error}"
        );
    }
}
