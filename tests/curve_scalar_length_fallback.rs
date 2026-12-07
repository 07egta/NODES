//! The scalar node may certify an arc that is still unsuitable for inverse lookup.
use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        Self::create_under(&std::env::temp_dir(), time.as_nanos(), &NEXT).unwrap()
    }

    fn create_under(parent: &Path, tick: u128, sequence: &AtomicU64) -> io::Result<Self> {
        // Parallel tests in the same process can share a clock tick on Windows.
        // A counter separates them; exclusive create also protects stale dirs.
        for _ in 0..64 {
            let nonce = sequence.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(
                "nodes-scalar-curve-{}-{tick}-{nonce}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not reserve a unique scalar curve test directory",
        ))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn identical_scratch_ticks_do_not_reuse_existing_directories() {
    let parent = Scratch::new();
    let tick = 0;
    let occupied = Scratch::create_under(&parent.0, tick, &AtomicU64::new(0)).unwrap();
    let sentinel = occupied.0.join("owner.txt");
    fs::write(&sentinel, b"existing scratch").unwrap();

    let sequence = AtomicU64::new(0);
    let (a, b) = std::thread::scope(|scope| {
        let first = scope.spawn(|| Scratch::create_under(&parent.0, tick, &sequence).unwrap());
        let second = scope.spawn(|| Scratch::create_under(&parent.0, tick, &sequence).unwrap());
        (first.join().unwrap(), second.join().unwrap())
    });

    assert_ne!(a.0, b.0);
    assert_ne!(a.0, occupied.0);
    assert_ne!(b.0, occupied.0);
    assert!(a.0.is_dir());
    assert!(b.0.is_dir());
    drop((a, b));
    assert_eq!(fs::read(sentinel).unwrap(), b"existing scratch");
}

fn cli(command: &str, paths: &[&Path], expected_status: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .env("RAYON_NUM_THREADS", "1")
        .arg(command)
        .args(paths)
        .args(["--timeout-ms", "30000"])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(expected_status),
        "{command}: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["ok"], expected_status == 0, "{result}");
    result
}

fn lengths(report: &Value) -> [f64; 2] {
    [27, 28].map(|id| {
        let nodes = report["result"]["evaluation"]["nodes"].as_array().unwrap();
        let node = nodes.iter().find(|n| n["node_id"] == id).unwrap();
        node["data"]["preview"][0]["value"].as_f64().unwrap()
    })
}

fn replace_project_value(project: &mut Value, id: u64, value: f64) {
    let nodes = project["graph"]["nodes"].as_array_mut().unwrap();
    let node = nodes.iter_mut().find(|n| n["id"] == id).unwrap();
    node["params"]["value"] = Value::from(value);
}

#[test]
fn strong_weight_scalar_length_round_trips_without_accepting_arc_inverse() {
    let dir = Scratch::new();
    let input = dir.0.join("retained-quadratic.morph");
    let request = dir.0.join("no-op.json");
    let saved = dir.0.join("retained-saved.morph");
    let inverse = dir.0.join("inverse-still-refused.morph");
    let short = dir.0.join("unresolved-knot-clock.morph");
    let bytes = include_bytes!("fixtures/curve-scalar-length-weak.morph");
    fs::write(&input, bytes).unwrap();
    fs::write(&request, br#"{"api_version":1,"edits":[]}"#).unwrap();
    let [fwd, rev] = lengths(&cli("evaluate", &[&input], 0));
    // Independent high-precision integration of the exact rational derivative.
    let oracle = 117.880_495_781_235_21;
    assert!((fwd - oracle).abs() <= 5.1e-10, "{fwd}");
    assert_eq!(rev.to_bits(), fwd.to_bits());
    cli("apply", &[&input, &request, &saved], 0);
    let prior = fs::read(&saved).unwrap();
    assert_eq!(
        lengths(&cli("evaluate", &[&saved], 0)).map(f64::to_bits),
        [fwd, rev].map(f64::to_bits)
    );
    assert_eq!(fs::read(&input).unwrap(), bytes);

    let mut with_inverse: Value = serde_json::from_slice(bytes).unwrap();
    with_inverse["graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": 29, "kind": "curve_middle", "name": "弧長の中点",
            "position": [1000, 450], "params": {}, "inputs": {"curve": 21}, "preview": false
        }));
    with_inverse["graph"]["next_id"] = Value::from(30);
    fs::write(&inverse, serde_json::to_vec(&with_inverse).unwrap()).unwrap();
    let result = cli("apply", &[&inverse, &request, &saved], 1);
    let errors = result["error"]["nodes"].as_array().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["node_id"], 29);
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("収束しません")
    );
    assert_eq!(fs::read(&saved).unwrap(), prior);

    let mut tiny_clock: Value = serde_json::from_slice(bytes).unwrap();
    for id in [10, 11, 12] {
        replace_project_value(&mut tiny_clock, id, 1.0);
    }
    for id in [13, 14, 15] {
        replace_project_value(&mut tiny_clock, id, f64::from_bits(1.0_f64.to_bits() + 16));
    }
    fs::write(&short, serde_json::to_vec(&tiny_clock).unwrap()).unwrap();
    let report = cli("evaluate", &[&short], 1);
    let errors = report["error"]["nodes"].as_array().unwrap();
    assert_eq!(errors.len(), 2);
    assert!(
        errors
            .iter()
            .all(|e| e["message"].as_str().unwrap().contains("ノット区間"))
    );
}

#[test]
fn far_from_origin_3d_scalar_length_round_trips_with_nondyadic_weights() {
    let dir = Scratch::new();
    let input = dir.0.join("translated-curve.morph");
    let request = dir.0.join("no-op.json");
    let saved = dir.0.join("translated-saved.morph");
    let mut project: Value =
        serde_json::from_slice(include_bytes!("fixtures/curve-scalar-length-weak.morph")).unwrap();
    let points = [
        [
            65_562.666_666_666_67,
            -65_509.333_333_333_336,
            32_754.666_666_666_668,
        ],
        [
            65_569.333_333_333_33,
            -65_552.666_666_666_67,
            32_801.333_333_333_336,
        ],
        [
            65_522.666_666_666_664,
            -65_549.333_333_333_33,
            32_774.666_666_666_664,
        ],
    ];
    for (node, [x, y, z]) in project["graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .take(3)
        .zip(points)
    {
        assert_eq!(node["kind"], "point");
        node["params"] = serde_json::json!({"x":x,"y":y,"z":z});
    }
    replace_project_value(&mut project, 5, 1.5e-10);
    let bytes = serde_json::to_vec(&project).unwrap();
    fs::write(&input, &bytes).unwrap();
    fs::write(&request, br#"{"api_version":1,"edits":[]}"#).unwrap();
    // Independent high-precision integral of the exact stored homogeneous data.
    let oracle = 117.881_929_388_722_96;
    let measured = lengths(&cli("evaluate", &[&input], 0));
    assert!(measured.iter().all(|x| (x - oracle).abs() <= 5.1e-10));
    cli("apply", &[&input, &request, &saved], 0);
    assert_eq!(
        lengths(&cli("evaluate", &[&saved], 0)).map(f64::to_bits),
        measured.map(f64::to_bits)
    );
    assert_eq!(fs::read(&input).unwrap(), bytes);
    eprintln!("translated non-dyadic lengths: {measured:?}");
}
