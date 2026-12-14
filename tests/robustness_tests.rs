//! Every node must survive hostile parameters and typical upstream data: evaluation never
//! panics, and every result is either an `Err` message or a tree of finite, in-range values.
use nodes::engine::Evaluator;
use nodes::model::{DataType, Graph, Mesh, NodeId, NodeKind, Tree, Value};
use std::time::Instant;

/// Small deterministic xorshift generator (no dependencies).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn finite3(p: &[f64; 3]) -> bool {
    p.iter().all(|v| v.is_finite())
}
fn check_mesh(m: &Mesh, what: &str) {
    assert!(m.vertices.iter().all(finite3), "{what}: non-finite vertex");
    let n = m.vertices.len() as u32;
    assert!(
        m.triangles.iter().all(|t| t.iter().all(|&i| i < n)),
        "{what}: triangle index out of range"
    );
}
fn check_tree(t: &Tree, what: &str) {
    for v in t.branches.values().flatten() {
        match v {
            Value::Number(x) => assert!(x.is_finite(), "{what}: non-finite number {x}"),
            Value::Point(p) => assert!(finite3(p), "{what}: non-finite point"),
            Value::Curve(c) => assert!(c.points.iter().all(finite3), "{what}: non-finite curve"),
            Value::Mesh(m) => check_mesh(m, what),
            Value::Plane(plane) => assert!(
                finite3(&plane.origin) && finite3(&plane.x_axis) && finite3(&plane.y_axis),
                "{what}: non-finite plane"
            ),
            Value::Surface(_)
            | Value::Solid(_)
            | Value::Gcode(_)
            | Value::Path(_)
            | Value::Null
            | Value::Text(_) => {}
            Value::Brep(b) => check_mesh(b.preview(), what),
            Value::Cage(c) => check_mesh(c.preview(), what),
        }
    }
}

fn run(graph: &Graph, what: &str) -> (usize, usize) {
    let start = Instant::now();
    let result = Evaluator::default().evaluate(graph, &|| false);
    assert!(!result.cancelled);
    assert_eq!(
        result.outputs.len(),
        graph.nodes.len(),
        "{what}: missing outputs"
    );
    let mut ok = 0;
    let mut err = 0;
    for node in &graph.nodes {
        let id = node.id;
        let out = &result.outputs[&id];
        if let Ok(t) = out {
            ok += 1;
            check_tree(t, &format!("{what} (node {id})"));
        } else {
            err += 1;
        }
    }
    assert!(
        start.elapsed().as_secs() < 60,
        "{what}: evaluation took {:?}; nodes: {:?}",
        start.elapsed(),
        graph
            .nodes
            .iter()
            .map(|n| (n.id, n.kind, n.params.clone()))
            .collect::<Vec<_>>()
    );
    (ok, err)
}

fn node_with(kind: NodeKind, set: impl Fn(&str, f64, f64, f64) -> f64) -> Graph {
    let mut g = Graph::default();
    let id = g.add(kind, [0., 0.]).unwrap();
    let node = g.node_mut(id).unwrap();
    for s in kind.spec().inputs.iter().filter(|s| s.default.is_some()) {
        let v = set(s.key, s.default.unwrap_or(0.), s.min, s.max);
        node.params.insert(s.key.into(), v);
    }
    g
}

#[test]
fn defaults_and_range_extremes_never_panic() {
    for &kind in NodeKind::all() {
        let name = format!("{kind:?}");
        run(&node_with(kind, |_, d, _, _| d), &format!("{name} default"));
        run(&node_with(kind, |_, _, lo, _| lo), &format!("{name} min"));
        run(&node_with(kind, |_, _, _, hi| hi), &format!("{name} max"));
        run(
            &node_with(kind, |_, _, lo, hi| (lo + hi) / 2.),
            &format!("{name} mid"),
        );
    }
}

#[test]
fn hostile_numbers_never_panic() {
    let hostile = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -1.,
        -1e300,
        1e300,
        1e-300,
        0.,
        -0.,
        0.5,
        1e9,
        f64::MAX,
        f64::MIN_POSITIVE,
        4294967296.,
    ];
    for &kind in NodeKind::all() {
        for (i, &h) in hostile.iter().enumerate() {
            // Whole-node hostile value, and a single hostile slot with the rest at defaults.
            let g = node_with(kind, |_, _, _, _| h);
            run(&g, &format!("{kind:?} all={h}"));
            let slots = kind.spec().inputs.len();
            for slot in 0..slots {
                let mut g = node_with(kind, |_, d, _, _| d);
                let id = g.nodes[0].id;
                let key = kind.spec().inputs[slot].key;
                if kind.spec().inputs[slot].default.is_some() {
                    g.node_mut(id).unwrap().params.insert(key.into(), h);
                }
                run(&g, &format!("{kind:?} {key}={h} (case {i})"));
            }
        }
    }
}

/// Feeds `Number` upstream nodes with hostile values (bypassing nothing: the graph validator
/// rejects non-finite parameters, so extremes here are finite but huge).
#[test]
fn every_input_fed_by_typical_upstream_nodes() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let kinds = NodeKind::all();
    let mut checked = 0usize;
    for &kind in kinds {
        let specs = kind.spec().inputs;
        for spec in specs {
            let wanted: Vec<NodeKind> = kinds
                .iter()
                .copied()
                .filter(|k| {
                    *k != NodeKind::Cluster
                        && *k != NodeKind::Script
                        && *k != NodeKind::ImportMesh
                        && spec.kind.accepts(k.spec().output)
                })
                .collect();
            if wanted.is_empty() {
                continue;
            }
            // A few deterministic picks plus the first of each output type.
            let mut picks: Vec<NodeKind> =
                (0..4).map(|_| wanted[rng.below(wanted.len())]).collect();
            picks.push(wanted[0]);
            picks.push(wanted[wanted.len() - 1]);
            for up in picks {
                let mut g = Graph::default();
                let target = g.add(kind, [0., 0.]).unwrap();
                let source = g.add(up, [1., 1.]).unwrap();
                // Randomise the upstream parameters within and slightly beyond their range.
                for s in up.spec().inputs.iter().filter(|s| s.default.is_some()) {
                    let t = rng.below(5);
                    let v = match t {
                        0 => s.min,
                        1 => s.max,
                        2 => s.default.unwrap_or(0.),
                        3 => (s.min + s.max) / 2.,
                        _ => 0.,
                    };
                    g.node_mut(source).unwrap().params.insert(s.key.into(), v);
                }
                if g.connect(source, target, spec.key).is_err() {
                    continue;
                }
                // Also feed a second upstream into every other connectable input.
                for other in specs.iter().filter(|o| o.key != spec.key) {
                    let compat: Vec<NodeKind> = kinds
                        .iter()
                        .copied()
                        .filter(|k| {
                            matches!(k, NodeKind::Number | NodeKind::Circle | NodeKind::Box)
                                && other.kind.accepts(k.spec().output)
                        })
                        .collect();
                    if compat.is_empty() {
                        continue;
                    }
                    let k = compat[rng.below(compat.len())];
                    if let Ok(id) = g.add(k, [2., 2.]) {
                        let _: NodeId = id;
                        let _ = g.connect(id, target, other.key);
                    }
                }
                run(&g, &format!("{kind:?}.{} <- {up:?}", spec.key));
                checked += 1;
            }
        }
    }
    assert!(checked > 100, "only {checked} combinations were exercised");
    let _ = DataType::Number;
}

fn random_value(rng: &mut Rng, lo: f64, hi: f64, default: f64, integer: bool) -> f64 {
    let unit = (rng.next() >> 11) as f64 / (1u64 << 53) as f64;
    let v = match rng.below(7) {
        0 => lo,
        1 => hi,
        2 => default,
        3 => lo + (hi - lo) * 1e-9,
        4 => hi - (hi - lo) * 1e-9,
        5 if lo <= 0. && hi >= 0. => 0.,
        _ => lo + (hi - lo) * unit,
    };
    let v = if integer { v.round() } else { v };
    v.clamp(lo, hi)
}
fn randomise(g: &mut Graph, id: NodeId, rng: &mut Rng) {
    let kind = g.node(id).map(|n| n.kind).unwrap();
    for s in kind.spec().inputs.iter().filter(|s| s.default.is_some()) {
        let v = random_value(rng, s.min, s.max, s.default.unwrap_or(0.), s.integer);
        g.node_mut(id).unwrap().params.insert(s.key.into(), v);
    }
}

// FNV-1a over the variant name, not its ordinal or RandomState's process seed.
fn stable_mix_seed(kind: NodeKind) -> u64 {
    let hash = format!("{kind:?}")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        });
    (hash ^ 0xD1B5_4A32_D192_ED03).max(1)
}

/// SplitMix64 finaliser: spreads a salt/candidate combination over all 64 bits.
fn mix64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Picks one candidate by rendezvous (highest-random-weight) hashing on the variant name.
/// Unlike `candidates[rng.below(len)]`, adding a new node kind to the catalogue changes the
/// pick only when the new kind itself wins, so the fixed random cases stay the same graphs
/// instead of being reshuffled into unrelated (and possibly much heavier) ones (#424).
fn stable_pick(candidates: &[NodeKind], rng: &mut Rng) -> Option<NodeKind> {
    let salt = rng.next();
    candidates
        .iter()
        .copied()
        .max_by_key(|&kind| (mix64(salt ^ stable_mix_seed(kind)), format!("{kind:?}")))
}

#[test]
fn stable_pick_survives_catalogue_additions() {
    let base: Vec<NodeKind> = NodeKind::all()
        .iter()
        .copied()
        .filter(|k| *k != NodeKind::Circle)
        .collect();
    let mut grown = base.clone();
    grown.push(NodeKind::Circle);
    let mut reversed = grown.clone();
    reversed.reverse();
    let mut changed = 0;
    for seed in 1..=2000u64 {
        let before = stable_pick(&base, &mut Rng(seed)).unwrap();
        let after = stable_pick(&grown, &mut Rng(seed)).unwrap();
        assert_eq!(
            after,
            stable_pick(&reversed, &mut Rng(seed)).unwrap(),
            "catalogue order must not matter"
        );
        if after != before {
            assert_eq!(
                after,
                NodeKind::Circle,
                "only the added kind may take a pick"
            );
            changed += 1;
        }
    }
    // The added kind should win roughly 1/len of the picks, never a large share.
    assert!(
        changed * 10 < 2000,
        "added kind took {changed} of 2000 picks"
    );
    assert_eq!(stable_pick(&[], &mut Rng(1)), None);
}

#[test]
fn random_mix_seed_is_target_specific_and_reproducible() {
    let a = stable_mix_seed(NodeKind::Number);
    let b = stable_mix_seed(NodeKind::Circle);
    assert_ne!(a, b);
    assert_eq!(a, stable_mix_seed(NodeKind::Number));
    let mut left = Rng(a);
    let mut right = Rng(a);
    for _ in 0..100 {
        assert_eq!(left.next(), right.next());
    }
}

/// Random in-range parameter mixes (range checks reject out-of-range values early, so the
/// interesting failures are combinations of legal extremes), alone and behind a chain of
/// two random upstream nodes feeding each input.
#[test]
fn random_in_range_mixes_never_panic() {
    let mut kinds: Vec<NodeKind> = NodeKind::all()
        .iter()
        .copied()
        .filter(|k| {
            // These need a definition, script text or file that `randomise` cannot supply;
            // they are covered by tests/core_integration.rs and the hostile-text test below.
            // Remote parameters are included: without a sender name they report an error.
            !matches!(
                k,
                NodeKind::Cluster | NodeKind::Script | NodeKind::ImportMesh
            )
        })
        .collect();
    kinds.sort_by_cached_key(|kind| format!("{kind:?}"));
    let mut ok = 0;
    let mut err = 0;
    for &kind in &kinds {
        // Each target has its own stable stream, independent of target order.
        let mut rng = Rng(stable_mix_seed(kind));
        for round in 0..60 {
            let mut g = Graph::default();
            let target = g.add(kind, [0., 0.]).unwrap();
            randomise(&mut g, target, &mut rng);
            if round >= 20 {
                for spec in kind.spec().inputs {
                    let wanted: Vec<NodeKind> = kinds
                        .iter()
                        .copied()
                        .filter(|k| spec.kind.accepts(k.spec().output))
                        .collect();
                    if wanted.is_empty() || rng.below(3) == 0 {
                        continue;
                    }
                    let Some(up) = stable_pick(&wanted, &mut rng) else {
                        continue;
                    };
                    let a = g.add(up, [1., 1.]).unwrap();
                    randomise(&mut g, a, &mut rng);
                    // Second hop: feed one input of `a` from another random node.
                    if let Some(s2) = up
                        .spec()
                        .inputs
                        .get(rng.below(up.spec().inputs.len().max(1)))
                    {
                        let w2: Vec<NodeKind> = kinds
                            .iter()
                            .copied()
                            .filter(|k| s2.kind.accepts(k.spec().output))
                            .collect();
                        if let Some(down) = stable_pick(&w2, &mut rng) {
                            let b = g.add(down, [2., 2.]).unwrap();
                            randomise(&mut g, b, &mut rng);
                            let _ = g.connect(b, a, s2.key);
                        }
                    }
                    let _ = g.connect(a, target, spec.key);
                }
            }
            let (case_ok, case_err) = run(&g, &format!("{kind:?} random round {round}"));
            ok += case_ok;
            err += case_err;
        }
    }
    // Counted per test: random wiring makes most nodes fail on purpose (measured on CI: about 18% ok),
    // so the bar only checks that a real share of evaluations succeed.
    println!("random mix node results: {ok} ok, {err} err");
    assert!(
        ok > err / 10,
        "too few successful evaluations ({ok} ok / {err} err)"
    );
}

/// Hostile formula text and file paths must be reported as errors, never panic.
#[test]
fn expression_and_import_nodes_survive_hostile_text() {
    let texts = [
        "",
        "(",
        ")))",
        "1/0",
        "0/0",
        "0^-1",
        "(-8)^0.5",
        "1e308*1e308",
        "x",
        "sin(",
        "abs()",
        "9999999999999999999999",
        "((((((((((((((((((((((((((((((((((((1))))))))))))))))))))))))))))))))))))",
        "--------1",
        "a+b+c+d+e+f",
        "\u{0}\u{1}\u{2}",
        "日本語",
        "min(1,2,3,4,5,6,7,8,9)",
        "1 % 0",
        "2^1024",
        "-2^0.5",
    ];
    let long = "1+".repeat(2000) + "1";
    for kind in [NodeKind::Expression, NodeKind::ImportMesh] {
        for text in texts.iter().copied().chain([
            long.as_str(),
            "/nonexistent/x.stl",
            "../../etc/passwd",
            "con:",
            "\0",
        ]) {
            let mut g = Graph::default();
            let id = g.add(kind, [0., 0.]).unwrap();
            g.node_mut(id).unwrap().script = text.into();
            run(&g, &format!("{kind:?} script {text:?}"));
        }
    }
}

#[test]
fn shipped_examples_load_and_evaluate_finite() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut count = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("morph") {
            continue;
        }
        let project = nodes::persistence::load(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        let result = Evaluator::default().evaluate(&project.graph, &|| false);
        assert!(!result.cancelled, "{path:?}: cancelled");
        assert_eq!(
            result.outputs.len(),
            project.graph.nodes.len(),
            "{path:?}: missing outputs"
        );
        for node in &project.graph.nodes {
            let id = node.id;
            let out = &result.outputs[&id];
            let t = out
                .as_ref()
                .unwrap_or_else(|e| panic!("{path:?} node {id}: {e}"));
            check_tree(t, &format!("{path:?} node {id}"));
        }
        count += 1;
    }
    assert!(count >= 10);
}

/// Benchmark: `cargo test --release --test robustness_tests -- --ignored --nocapture`.
#[test]
#[ignore]
fn bench_examples_evaluation_time() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("morph"))
        .collect();
    files.sort();
    for path in files {
        let project = nodes::persistence::load(&path).unwrap();
        let cold = (0..5)
            .map(|_| {
                let t = Instant::now();
                let r = Evaluator::default().evaluate(&project.graph, &|| false);
                std::hint::black_box(&r);
                t.elapsed().as_secs_f64() * 1000.
            })
            .fold(f64::MAX, f64::min);
        let mut ev = Evaluator::default();
        ev.evaluate(&project.graph, &|| false);
        let t = Instant::now();
        let r = ev.evaluate(&project.graph, &|| false);
        let warm = t.elapsed().as_secs_f64() * 1000.;
        println!(
            "{:?}: nodes {} cold(min of 5) {cold:.2} ms, cached {warm:.3} ms (cached nodes {})",
            path.file_name().unwrap(),
            project.graph.nodes.len(),
            r.cached
        );
    }
    // Synthetic wide graph: many independent heavy nodes on one level.
    let mut g = Graph::default();
    for i in 0..32 {
        let id = g.add(NodeKind::Sphere, [i as f32, 0.]).unwrap();
        for sp in NodeKind::Sphere.spec().inputs {
            if sp.key == "segments" || sp.key == "layers" {
                g.node_mut(id)
                    .unwrap()
                    .params
                    .insert(sp.key.into(), sp.max.min(160.));
            }
        }
    }
    let cold = (0..5)
        .map(|_| {
            let t = Instant::now();
            let r = Evaluator::default().evaluate(&g, &|| false);
            std::hint::black_box(&r);
            t.elapsed().as_secs_f64() * 1000.
        })
        .fold(f64::MAX, f64::min);
    let sequential = (0..5)
        .map(|_| {
            let mut ev = Evaluator::default();
            ev.set_max_threads(1);
            let t = Instant::now();
            let r = ev.evaluate(&g, &|| false);
            std::hint::black_box(&r);
            t.elapsed().as_secs_f64() * 1000.
        })
        .fold(f64::MAX, f64::min);
    println!(
        "wide: 32 independent spheres cold(min of 5): parallel {cold:.2} ms, 1 thread {sequential:.2} ms"
    );
}

/// Small deterministic generator, so a failure can be replayed from its seed and round.
struct Xorshift(u64);
impl Xorshift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Byte-level damage typical of broken files: flips, cuts, inserted runs, repeated chunks.
fn mutate(seed: &[u8], rng: &mut Xorshift) -> Vec<u8> {
    let mut bytes = seed.to_vec();
    for _ in 0..=rng.below(4) {
        match rng.below(5) {
            0 if !bytes.is_empty() => {
                let at = rng.below(bytes.len());
                bytes[at] ^= 1 << rng.below(8);
            }
            1 if !bytes.is_empty() => bytes.truncate(rng.below(bytes.len())),
            2 => {
                let at = rng.below(bytes.len() + 1);
                let run = [
                    b"9" as &[u8],
                    b"-",
                    b"e",
                    b"NaN",
                    b"inf",
                    b"\n",
                    b"0",
                    b"1e999",
                ][rng.below(8)];
                for (i, b) in run.iter().enumerate() {
                    bytes.insert(at + i, *b);
                }
            }
            3 if bytes.len() > 4 => {
                let from = rng.below(bytes.len() - 1);
                let to = (from + 1 + rng.below(64)).min(bytes.len());
                let chunk = bytes[from..to].to_vec();
                let at = rng.below(bytes.len() + 1);
                for (i, b) in chunk.iter().enumerate() {
                    bytes.insert(at + i, *b);
                }
            }
            _ if !bytes.is_empty() => {
                let at = rng.below(bytes.len());
                bytes[at] = rng.next() as u8;
            }
            _ => {}
        }
    }
    bytes
}

#[test]
fn file_parsers_survive_seeded_byte_mutations() {
    let ascii_stl = b"solid cube\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nfacet normal 0 0 1\nouter loop\nvertex 1 0 0\nvertex 1 1 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid cube\n".to_vec();
    let mut binary_stl = vec![0u8; 80];
    binary_stl.extend(2u32.to_le_bytes());
    // Non-collinear corners, so both triangles are valid (not degenerate) and survive import.
    let corners = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    for tri in 0..2u32 {
        binary_stl.extend([0u8; 12]);
        for corner in corners {
            for value in corner {
                binary_stl.extend((value + tri as f32).to_le_bytes());
            }
        }
        binary_stl.extend([0u8; 2]);
    }
    let obj = b"# square\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\nf -4 -3 -2\n".to_vec();
    let xyz = b"# scan\n0 0 0\n1.5 2 3\n-4 5e-3 6\n".to_vec();
    let expression = b"sin(x) * 2 + max(a, b) ^ 3 - (4 / y)".to_vec();
    let project = nodes::templates::create(0);
    let morph = serde_json::to_vec(&project).unwrap();
    let dir = std::env::temp_dir().join(format!("nodes-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("mutated.morph");
    let stop = || false;
    let start = Instant::now();
    // The unmutated seeds must parse, so the mutations start from valid input.
    assert!(nodes::import::parse_stl(&ascii_stl, &stop).is_ok());
    assert!(nodes::import::parse_stl(&binary_stl, &stop).is_ok());
    assert!(nodes::import::parse_obj(&obj, &stop).is_ok());
    assert!(nodes::point_cloud::parse_xyz(&xyz, &stop).is_ok());
    for seed in 1..=4u64 {
        let mut rng = Xorshift(0x9E37_79B9_7F4A_7C15 ^ seed);
        for round in 0..250 {
            let case = format!("seed {seed} round {round}");
            let _ = nodes::import::parse_stl(&mutate(&ascii_stl, &mut rng), &stop);
            let _ = nodes::import::parse_stl(&mutate(&binary_stl, &mut rng), &stop);
            let _ = nodes::import::parse_obj(&mutate(&obj, &mut rng), &stop);
            let _ = nodes::point_cloud::parse_xyz(&mutate(&xyz, &mut rng), &stop);
            let text = String::from_utf8_lossy(&mutate(&expression, &mut rng)).into_owned();
            let _ = nodes::expr::parse(&text);
            if round % 10 == 0 {
                std::fs::write(&path, mutate(&morph, &mut rng)).unwrap();
                // A mutated project either fails with a message or validates; it never panics.
                if let Ok(loaded) = nodes::persistence::load(&path) {
                    loaded
                        .validate()
                        .unwrap_or_else(|e| panic!("{case}: loaded but invalid: {e}"));
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        start.elapsed().as_secs() < 120,
        "took {:?}",
        start.elapsed()
    );
}
