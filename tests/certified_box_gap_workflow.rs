use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        let ticks = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let ticks = format!(
            "{ticks}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let home =
            std::env::temp_dir().join(format!("nodes-box-gap-{}-{ticks}", std::process::id()));
        fs::create_dir(&home).unwrap();
        Self(home)
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(cmd: &str, paths: &[&Path]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(cmd)
        .args(paths)
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(out.status.success() && v["ok"] == true, "{cmd}: {v}");
    v["result"].clone()
}

fn project(offsets: &[f64]) -> (Value, usize) {
    let mut nodes = vec![];
    let mut add = |kind: &str, params: Value, inputs: Value| {
        let id = nodes.len();
        nodes.push(
            json!({"id": id, "kind": kind, "name": kind, "position": [0., 0.],
            "params": params, "inputs": inputs, "preview": false}),
        );
        id
    };
    let size = json!({"width":10.0,"depth":10.0,"height":10.0});
    let mut target = add("exact_box", size.clone(), json!({}));
    let tool = add("exact_box", size, json!({}));
    for x in offsets {
        let moved = add("exact_move", json!({"x":x}), json!({"brep":tool}));
        target = add(
            "exact_difference",
            json!({}),
            json!({"brep":target,"other":moved}),
        );
    }
    let volume = add("exact_volume", json!({}), json!({"brep":target}));
    let mesh = add("exact_brep_mesh", json!({}), json!({"brep":target}));
    add("output", json!({}), json!({"geometry":mesh}));
    (
        json!({"schema_version":1,"name":"箱の差分","graph":{"next_id":nodes.len(),"nodes":nodes},
        "pan":[0.0,0.0],"zoom":1.0}),
        volume,
    )
}

fn inspect_stl(raw: &[u8], expected: f64) {
    let count = u32::from_le_bytes(raw[80..84].try_into().unwrap()) as usize;
    assert_eq!(raw.len(), 84 + 50 * count);
    assert_eq!(count, 12);
    let mut edges = BTreeMap::new();
    let mut volume = 0.0;
    for tri in raw[84..].as_chunks::<50>().0 {
        let mut vertices = [[0u32; 3]; 3];
        for (n, bytes) in tri[12..48].as_chunks::<4>().0.iter().enumerate() {
            let value = f32::from_le_bytes(*bytes);
            assert!(value.is_finite());
            vertices[n / 3][n % 3] = if value == 0. { 0 } else { value.to_bits() };
        }
        let [a, b, c] = vertices.map(|v| v.map(|w| f64::from(f32::from_bits(w))));
        volume += (a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]))
            / 6.0;
        for i in 0..3 {
            let (a, b) = (vertices[i], vertices[(i + 1) % 3]);
            assert_ne!(a, b);
            let (x, y, dir) = if a < b { (a, b, 1) } else { (b, a, -1) };
            let stat = edges.entry((x, y)).or_insert((0, 0));
            stat.0 += 1;
            stat.1 += dir;
        }
    }
    assert!(
        edges
            .values()
            .all(|&(count, direction)| count == 2 && direction == 0)
    );
    assert!((volume - expected).abs() < 1e-6, "{volume} != {expected}");
}

#[test]
fn separated_and_contact_box_cuts_save_reload_and_export_closed_stl() {
    let w = Workspace::new();
    let apply = w.0.join("noop.json");
    fs::write(&apply, br#"{"api_version":1,"edits":[]}"#).unwrap();
    for (label, offsets, volume) in [
        (
            "batch",
            &[12., 14., 16., 18., 20., 22., 24., 26., 28., 30., 32., 34.][..],
            1000.,
        ),
        ("touch", &[10.][..], 1000.),
        ("tiny", &[10.000001][..], 1000.),
        ("overlap", &[9.][..], 900.),
    ] {
        let before = w.0.join(format!("{label}.morph"));
        let saved = w.0.join(format!("{label}.saved.morph"));
        let stl = w.0.join(format!("{label}.stl"));
        let (graph, volume_id) = project(offsets);
        let original = serde_json::to_vec(&graph).unwrap();
        fs::write(&before, &original).unwrap();
        cli("apply", &[&before, &apply, &saved]);
        for p in [&before, &saved] {
            let e = cli("evaluate", &[p]);
            let rows = e["evaluation"]["nodes"].as_array().unwrap();
            let row = rows.iter().find(|n| n["node_id"] == volume_id).unwrap();
            let v = row["data"]["preview"][0]["value"].as_f64().unwrap();
            assert!((v - volume).abs() < 1e-7, "{label}: {v}");
        }
        cli("export-stl", &[&saved, &stl]);
        inspect_stl(&fs::read(&stl).unwrap(), volume);
        assert_eq!(fs::read(&before).unwrap(), original);
    }
}
