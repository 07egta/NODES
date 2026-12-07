//! Independent large-document persistence fixture; no codec changes.
use nodes::model::{Graph, NodeKind};
use nodes::multi_port::{PRIMARY_PORT, PortProject, PortRef, Wire, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::{self, MAX_PROJECT_BYTES, Project};
use std::fs;
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const GROUPS: usize = 2_500;
const SAMPLES: usize = 9;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let sequence = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-large-io-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("create exclusive fixture directory");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Four authored nodes per group. No expensive graph edits are timed.
// A subset of tagged groups exercises all three stable secondary ports;
// 10,000 authored + 3,000 transient adapter nodes fits MAX_NODES.
fn fixture(groups: usize, tagged: bool) -> (Project, Vec<Wire>) {
    let mut graph = Graph::default();
    let mut wires = Vec::with_capacity(groups * 3);
    for group in 0..groups {
        let secondary = tagged && group < 1_000;
        let kind = if secondary {
            NodeKind::Point
        } else {
            NodeKind::Number
        };
        let x = (group % 100) as f32 * 300.;
        let y = (group / 100) as f32 * 600.;
        let source = graph.add(kind, [x, y]).unwrap();
        graph.nodes.last_mut().unwrap().name = format!("入力 {group}");
        for (index, axis) in [X_PORT, Y_PORT, Z_PORT].into_iter().enumerate() {
            let to = graph
                .add(NodeKind::Add, [x + 150., y + index as f32 * 120.])
                .unwrap();
            let node = graph.nodes.last_mut().unwrap();
            node.params.insert("b".into(), group as f64 + index as f64 / 8.);
            if tagged {
                wires.push(Wire {
                    from: PortRef {
                        node: source,
                        port: if secondary { axis } else { PRIMARY_PORT },
                    },
                    to,
                    input: "a".into(),
                });
            } else {
                node.inputs.insert("a".into(), source);
            }
        }
    }
    let project = Project::new("大規模保存試験", graph);
    project.validate().unwrap();
    (project, wires)
}

fn tagged_fixture(groups: usize) -> PortProject {
    let (project, wires) = fixture(groups, true);
    let mut document = PortProject::from_legacy(project).unwrap();
    document.wires = wires;
    document.validate().unwrap();
    document
}

// Linux-only process-wide RSS high-water mark, in KiB, including setup,
// allocator retention and prior phases. This is not a per-operation heap peak.
fn memory() -> (Option<u64>, Option<u64>) {
    let Ok(status) = fs::read_to_string("/proc/self/status") else {
        return (None, None);
    };
    let find = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|value| value.split_whitespace().next())
            .and_then(|value| value.parse().ok())
    };
    (find("VmRSS:"), find("VmHWM:"))
}

fn measure<T>(label: &str, mut run: impl FnMut() -> T, mut verify: impl FnMut(&T)) {
    let warmup = run();
    verify(&warmup);
    drop(warmup);
    let before = memory();
    let mut elapsed = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        let result = black_box(run());
        elapsed.push(started.elapsed());
        verify(&result);
        drop(result);
    }
    let after = memory();
    elapsed.sort_unstable();
    println!(
        "{label}: n={SAMPLES}, p50_ms={:.3}, max_ms={:.3}, rss_before_kib={:?}, hwm_before_kib={:?}, rss_after_kib={:?}, hwm_after_kib={:?}",
        elapsed[SAMPLES / 2].as_secs_f64() * 1000.,
        elapsed[SAMPLES - 1].as_secs_f64() * 1000.,
        before.0,
        before.1,
        after.0,
        after.1
    );
}

fn legacy_roundtrip(groups: usize, benchmark: bool) {
    let temp = TempDir::new();
    let path = temp.0.join("legacy.morph");
    let (project, _) = fixture(groups, false);
    assert_eq!(project.graph.nodes.len(), groups * 4);
    assert_eq!(
        project
            .graph
            .nodes
            .iter()
            .map(|n| n.inputs.len())
            .sum::<usize>(),
        groups * 3
    );
    persistence::save(&path, &project).unwrap();
    let bytes = fs::read(&path).unwrap();
    assert!(bytes.len() <= MAX_PROJECT_BYTES);
    assert_eq!(persistence::load(&path).unwrap(), project);
    let mut changed = project.clone();
    changed.name.push_str(" 更新");
    if benchmark {
        println!(
            "v1: nodes={}, wires={}, bytes={}",
            groups * 4,
            groups * 3,
            bytes.len()
        );
        measure(
            "v1.atomic_replace",
            || persistence::save(&path, &project).unwrap(),
            |()| {},
        );
        measure(
            "v1.load",
            || persistence::load(&path).unwrap(),
            |loaded| assert_eq!(loaded, &project),
        );
        measure(
            "v1.decode",
            || persistence::decode_project(&bytes).unwrap(),
            |loaded| assert_eq!(loaded, &project),
        );
        measure(
            "v1.manual_save_with_backup",
            || persistence::save_with_backup(&path, &project).unwrap(),
            |()| {},
        );
    }
    persistence::save_with_backup(&path, &changed).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), changed);
    let backup = temp.0.join(".nodes-backups/legacy.morph/previous.morph");
    assert_eq!(fs::read(backup).unwrap(), bytes);
    let last_good = fs::read(&path).unwrap();
    let mut invalid = changed;
    invalid.zoom = f32::NAN;
    assert!(persistence::save_with_backup(&path, &invalid).is_err());
    assert_eq!(fs::read(&path).unwrap(), last_good);
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 2);
}

fn tagged_roundtrip(groups: usize, benchmark: bool) {
    let temp = TempDir::new();
    let path = temp.0.join("tagged.morph");
    let document = tagged_fixture(groups);
    assert_eq!(document.project.graph.nodes.len(), groups * 4);
    assert_eq!(document.wires.len(), groups * 3);
    let bytes = document.encode().unwrap();
    assert!(bytes.len() <= MAX_PROJECT_BYTES);
    persistence::save_bytes_atomic(&path, &bytes).unwrap();
    assert_eq!(PortProject::load_tagged(&path).unwrap(), document);
    assert_eq!(PortProject::decode(&bytes).unwrap(), document);
    assert!(document.to_legacy().is_err());
    if benchmark {
        println!(
            "v2: nodes={}, wires={}, secondary_wires={}, bytes={}",
            groups * 4,
            document.wires.len(),
            document
                .wires
                .iter()
                .filter(|wire| wire.from.port != PRIMARY_PORT)
                .count(),
            bytes.len()
        );
        measure(
            "v2.encode",
            || document.encode().unwrap(),
            |encoded| assert_eq!(encoded, &bytes),
        );
        measure(
            "v2.encode_and_atomic_bytes",
            || persistence::save_bytes_atomic(&path, &document.encode().unwrap()).unwrap(),
            |()| {},
        );
        measure(
            "v2.decode",
            || PortProject::decode(&bytes).unwrap(),
            |loaded| assert_eq!(loaded, &document),
        );
        measure(
            "v2.load_tagged",
            || PortProject::load_tagged(&path).unwrap(),
            |loaded| assert_eq!(loaded, &document),
        );
    }
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(PortProject::load_tagged(&path).unwrap(), document);
    assert!(persistence::load(&path).is_err());
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
}

#[test]
fn small_legacy_and_tagged_roundtrip() {
    legacy_roundtrip(25, false);
    tagged_roundtrip(25, false);
}

#[test]
#[ignore = "opt-in 10,000-node persistence benchmark"]
fn benchmark_legacy_10000() {
    legacy_roundtrip(GROUPS, true);
}

#[test]
#[ignore = "opt-in 10,000-node persistence benchmark"]
fn benchmark_tagged_10000() {
    tagged_roundtrip(GROUPS, true);
}
