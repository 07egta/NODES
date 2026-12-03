use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
const SAVED: &[u8] = include_bytes!("fixtures/short-knot-span-overestimate.morph");
const BAKED: &[u8] = include_bytes!("fixtures/short-knot-span-baked.morph");

struct Work(PathBuf);
impl Work {
    fn new() -> Self {
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("nodes-short-knot-{}-{n}", std::process::id()));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn run(cmd: &str, files: &[&Path]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(cmd)
        .args(files)
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        serde_json::from_slice(&out.stdout).unwrap(),
    )
}
fn refuse(result: (i32, Value), kinds: &[u64]) {
    let (code, v) = result;
    assert_eq!(code, 1, "{v}");
    assert_eq!(v["error"]["code"], "evaluation_failed");
    let roots = v["error"]["diagnostics"]["root_failures"]
        .as_array()
        .unwrap();
    assert_eq!(
        roots
            .iter()
            .map(|x| x["node"]["id"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        kinds
    );
    for error in roots {
        assert_eq!(error["node"]["kind"], "curve_length");
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("ノット区間が狭すぎて")
        );
    }
}

#[test]
fn short_native_clock_does_not_report_massive_forward_or_reverse_lengths() {
    let w = Work::new();
    let file = w.0.join("short-span.morph");
    for ticks in [1, 2, 16, 32] {
        let mut project: Value = serde_json::from_slice(SAVED).unwrap();
        let b = f64::from_bits(1_f64.to_bits() + ticks);
        for n in project["graph"]["nodes"].as_array_mut().unwrap() {
            if matches!(n["id"].as_u64(), Some(13..=15)) {
                n["params"]["value"] = b.into();
            }
        }
        let bytes = serde_json::to_vec(&project).unwrap();
        fs::write(&file, &bytes).unwrap();
        assert_eq!(run("validate", &[&file]).0, 0);
        refuse(run("evaluate", &[&file]), &[22, 27]);
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }

    // A comfortably resolvable non-unit knot span and ordinary unit
    // weights have the same geometric length and must still evaluate.
    let mut ordinary: Value = serde_json::from_slice(SAVED).unwrap();
    for n in ordinary["graph"]["nodes"].as_array_mut().unwrap() {
        match n["id"].as_u64() {
            Some(13..=15) => n["params"]["value"] = 2.0.into(),
            Some(5) => n["params"]["value"] = 1.0.into(),
            _ => {}
        }
    }
    fs::write(&file, serde_json::to_vec(&ordinary).unwrap()).unwrap();
    let (code, ok) = run("evaluate", &[&file]);
    assert_eq!(code, 0, "{ok}");
    let lengths = [22, 27].map(|id| {
        let n = ok["result"]["evaluation"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["node_id"] == id)
            .unwrap();
        n["data"]["preview"][0]["value"].as_f64().unwrap()
    });
    assert!(lengths[0] > 120. && lengths[0] < 120.03);
    assert!((lengths[0] - lengths[1]).abs() < 1e-8);
}

#[test]
fn short_baked_clock_failure_never_overwrites_the_existing_destination() {
    let w = Work::new();
    let input = w.0.join("baked-short.morph");
    let output = w.0.join("existing.morph");
    let request = w.0.join("unchanged.json");
    let mut value: Value = serde_json::from_slice(BAKED).unwrap();
    let hi = 1.0_f64.next_up();
    let basis = &mut value["graph"]["nodes"][0]["baked"]["data"]["branches"][0]["items"][0]["curve"]
        ["nurbs"];
    basis["knots"] = json!([1., 1., 1., hi, hi, hi]);
    basis["interval"] = json!([1., hi]);
    let bytes = serde_json::to_vec(&value).unwrap();
    fs::write(&input, &bytes).unwrap();
    fs::write(&output, SAVED).unwrap();
    fs::write(&request, br#"{"api_version":1,"edits":[]}"#).unwrap();
    assert_eq!(run("validate", &[&input]).0, 0);
    refuse(run("evaluate", &[&input]), &[1]);
    refuse(run("apply", &[&input, &request, &output]), &[1]);
    assert_eq!(fs::read(&input).unwrap(), bytes);
    assert_eq!(fs::read(&output).unwrap(), SAVED);
}

#[test]
fn span_wider_than_the_preflight_can_still_fail_an_independent_upper_bound() {
    let work = Work::new();
    let f = work.0.join("reverse-64.morph");
    let mut doc: Value = serde_json::from_slice(SAVED).unwrap();
    let hi = f64::from_bits(1.0_f64.to_bits() + 64);
    let nodes = doc["graph"]["nodes"].as_array_mut().unwrap();
    for n in nodes.iter_mut() {
        if matches!(n["id"].as_u64(), Some(13..=15)) {
            n["params"]["value"] = hi.into();
        }
    }
    // The forward legacy evaluator refuses for another reason; requesting
    // the reverse as the only measured direction exposes its false success.
    nodes.retain(|n| n["id"] != 22);
    let bytes = serde_json::to_vec(&doc).unwrap();
    fs::write(&f, &bytes).unwrap();
    assert_eq!(run("validate", &[&f]).0, 0);
    let (code, j) = run("evaluate", &[&f]);
    assert_eq!(code, 1, "{j}");
    let roots = j["error"]["diagnostics"]["root_failures"]
        .as_array()
        .unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0]["node"]["id"], 27);
    assert!(
        roots[0]["message"]
            .as_str()
            .unwrap()
            .contains("制御点を結ぶ距離より長く")
    );
    assert_eq!(fs::read(&f).unwrap(), bytes);
}
