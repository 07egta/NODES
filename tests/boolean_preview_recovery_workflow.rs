//! Regression for a valid native Boolean that previously hit the display budget.
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let p = std::env::temp_dir().join(format!(
            "nodes-boolean-preview-{}-{}",
            std::process::id(),
            t.as_nanos()
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(verb: &str, paths: &[&Path]) -> Value {
    let mut call = Command::new(env!("CARGO_BIN_EXE_nodes-cli"));
    call.env("RAYON_NUM_THREADS", "1").arg(verb).args(paths);
    if verb == "evaluate" {
        call.args(["--timeout-ms", "30000"]);
    }
    let result = call.output().unwrap();
    assert!(
        result.status.success(),
        "{verb}: {}",
        String::from_utf8_lossy(&result.stdout)
    );
    let value: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(value["ok"], true);
    value
}

fn node(id: u64, kind: &str, params: Value, inputs: Value) -> Value {
    json!({"id":id,"name":kind,"kind":kind,"position":[id*240,0],"params":params,"inputs":inputs,"preview":false})
}

fn results(cli_value: &Value) -> (u64, f64) {
    let nodes = cli_value["result"]["evaluation"]["nodes"]
        .as_array()
        .unwrap();
    let preview = |id| &nodes.iter().find(|n| n["node_id"] == id).unwrap()["data"]["preview"][0];
    assert_eq!(preview(4)["kind"], "brep");
    assert_eq!(preview(4)["closed"], true);
    assert_eq!(preview(4)["faces"], 6);
    let triangles = preview(4)["triangle_count"].as_u64().unwrap();
    assert!((2_000..=24_576).contains(&triangles));
    let volume = preview(5)["value"].as_f64().unwrap();
    let analytic = std::f64::consts::PI * 4. / 3. * (25.0_f64 - 4.875 * 4.875).powf(1.5);
    assert!((volume - analytic).abs() < 0.004);
    (triangles, volume)
}

// Validate the actual binary STL after quantization, independent of graph metadata.
fn check_binary_stl(stl: &[u8], expected_triangles: u64, native_volume: f64) {
    let count = u32::from_le_bytes(stl[80..84].try_into().unwrap());
    assert_eq!(u64::from(count), expected_triangles);
    assert_eq!(stl.len(), 84 + 50 * count as usize);
    let mut edges = HashMap::<([u32; 3], [u32; 3]), u32>::new();
    let mut volume = 0.;
    let (records, remainder) = stl[84..].as_chunks::<50>();
    assert!(remainder.is_empty());
    for triangle in records {
        let p: [[u32; 3]; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                let offset = 12 + 12 * i + 4 * j;
                let bits = u32::from_le_bytes(triangle[offset..offset + 4].try_into().unwrap());
                assert!(f32::from_bits(bits).is_finite());
                if bits & 0x7fff_ffff == 0 { 0 } else { bits }
            })
        });
        for i in 0..3 {
            let (a, b) = (p[i], p[(i + 1) % 3]);
            assert_ne!(a, b, "an edge collapsed when encoded as float32");
            *edges.entry((a, b)).or_default() += 1;
        }
        let [a, b, c] = p.map(|r| r.map(|v| f64::from(f32::from_bits(v))));
        volume += (a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]))
            / 6.;
    }
    assert!(
        edges
            .iter()
            .all(|(&(a, b), &n)| n == 1 && edges.get(&(b, a)) == Some(&1))
    );
    assert!(volume > 0. && (volume - native_volume).abs() < native_volume * 0.01);
}

#[test]
fn narrow_sphere_bore_has_closed_preview_and_keeps_native_volume_after_save() {
    let work = Scratch::new();
    let no_op = work.0.join("no-op.json");
    fs::write(&no_op, br#"{"api_version":1,"edits":[]}"#).unwrap();
    let mut reference: Option<f64> = None;
    for offset in [0., 65_536., -65_536.] {
        let p = work.0.join("bore.morph");
        let saved = work.0.join("bore-saved.morph");
        if saved.exists() {
            fs::remove_file(&saved).unwrap();
        }
        let nodes = vec![
            node(0, "exact_sphere", json!({"radius":5.}), json!({})),
            node(
                1,
                "exact_cylinder",
                json!({"radius":4.875,"height":20.}),
                json!({}),
            ),
            node(2, "exact_move", json!({"x":offset}), json!({"brep":0})),
            node(
                3,
                "exact_move",
                json!({"x":offset,"z":-10.}),
                json!({"brep":1}),
            ),
            node(
                4,
                "exact_difference",
                json!({}),
                json!({"brep":2,"other":3}),
            ),
            node(5, "exact_volume", json!({}), json!({"brep":4})),
            node(6, "exact_brep_mesh", json!({}), json!({"brep":4})),
            node(7, "output", json!({}), json!({"geometry":6})),
        ];
        let bytes = serde_json::to_vec(&json!({
            "schema_version":1,"name":"球と円柱の微小な肉厚",
            "graph":{"nodes":nodes,"next_id":8},"pan":[0,0],"zoom":1.
        }))
        .unwrap();
        fs::write(&p, &bytes).unwrap();
        cli("validate", &[&p]);
        let before = results(&cli("evaluate", &[&p]));
        let old = *reference.get_or_insert(before.1);
        assert!((old - before.1).abs() < 2e-6);
        cli("apply", &[&p, &no_op, &saved]);
        let after = results(&cli("evaluate", &[&saved]));
        assert_eq!(before, after);
        assert_eq!(fs::read(&p).unwrap(), bytes);
        if offset == 0. {
            let stl = work.0.join("bore.stl");
            cli("export-stl", &[&saved, &stl]);
            check_binary_stl(&fs::read(stl).unwrap(), before.0, before.1);
        }
    }
}
