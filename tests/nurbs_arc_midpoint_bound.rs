//! Product acceptance: a weighted apparent convergence cannot publish a bad arc.
use serde_json::{Value as Json, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const PROJECT: &[u8] = include_bytes!("fixtures/weighted-quadratic-arc-turn.morph");
const WEIGHT: u64 = 5;
const MEASURE: u64 = 22;
const HALF: u64 = 24;
const AT_HALF: u64 = 25;
const AT_END: u64 = 26;
const MID_CLOCK: u64 = 27;
const TURN_CLOCK: u64 = 28;
// Tiny fixed errors for dimensioned outputs; these do not relax the
// actual product guard or its quadrature. Clock samples are two rational
// evaluations at approximately 8/12 mm, far from overflow/subnormals.
const CLOCK_ABS_MM: f64 = 1e-12;
const CONTROL_ARC_ABS_MM: f64 = 1e-8;
const CERTIFIED_RESULT_ABS_MM: f64 = 1e-7;

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let path = std::env::temp_dir().join(format!(
            "nodes-arc-bound-{}-{}",
            std::process::id(),
            time.as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn save(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn run(command: &str, path: &Path) -> (i32, Json) {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_nodes-cli"));
    cli.arg(command).arg(path);
    if command == "evaluate" {
        cli.args(["--timeout-ms", "10000"]);
    }
    let output = cli.output().unwrap();
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "{command} returned non-JSON: {e}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output.status.code().unwrap(), report)
}
fn preview(report: &Json, id: u64) -> &Json {
    &report["result"]["evaluation"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["node_id"] == id)
        .unwrap()["data"]["preview"][0]
}
fn assert_axis_point(report: &Json, id: u64, x: f64, tolerance: f64) {
    let v = preview(report, id);
    assert_eq!(v["kind"], "point");
    assert_eq!(v["value"][1], 0.0);
    assert_eq!(v["value"][2], 0.0);
    let actual = v["value"][0].as_f64().unwrap();
    assert!(
        (actual - x).abs() <= tolerance,
        "node {id}: {actual} vs {x}"
    );
}

#[test]
fn a_closed_weighted_turn_never_reports_an_unsupported_length() {
    let temp = Scratch::new();
    let template: Json = serde_json::from_slice(PROJECT).unwrap();
    // Strong positive control: an ordinary equal-weight version of exactly
    // the same saved graph remains evaluable, including at its stationary turn.
    let mut ordinary = template.clone();
    ordinary["graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["id"] == WEIGHT)
        .unwrap()["params"]["value"] = json!(1.0);
    let path = temp.save(
        "unit-weights.morph",
        &serde_json::to_vec(&ordinary).unwrap(),
    );
    let (code, unit) = run("evaluate", &path);
    assert_eq!(code, 0, "{unit}");
    assert_eq!(unit["ok"], true);
    assert!(
        (preview(&unit, MEASURE)["value"].as_f64().unwrap() - 12.0).abs() <= CONTROL_ARC_ABS_MM
    );
    assert_axis_point(&unit, AT_HALF, 6.0, CONTROL_ARC_ABS_MM);
    assert_axis_point(&unit, AT_END, 0.0, 0.0);

    // Physical-distance failure must not make the geometric samples fail.
    // Independent complete CLI evaluation of the same saved curve, without
    // the deliberately failing measurement nodes, also checks the real locus.
    let mut samples = template.clone();
    samples["graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .retain(|n| ![MEASURE, HALF, AT_HALF, AT_END].contains(&n["id"].as_u64().unwrap()));
    let path = temp.save(
        "clock-samples.morph",
        &serde_json::to_vec(&samples).unwrap(),
    );
    let (code, clock) = run("evaluate", &path);
    assert_eq!(code, 0, "{clock}");
    assert_eq!(clock["ok"], true);
    let weight = 2.0_f64.powi(-38);
    let turn_x = 12.0 / (1.0 + 2.0_f64.powi(-19));
    // Exact x(.5)=24/(3+w), x(turn)=12/(1+sqrt(w)).
    assert_axis_point(&clock, MID_CLOCK, 24.0 / (3.0 + weight), CLOCK_ABS_MM);
    assert_axis_point(&clock, TURN_CLOCK, turn_x, CLOCK_ABS_MM);

    let path = temp.save("weighted-turn.morph", PROJECT);
    // Evaluate includes the same dependency diagnostics on failure and
    // exposes outputs on success. A platform may truly resolve the arc;
    // do not require an error if both its length and physical inverse are
    // analytically correct. Returning the two-chord lower bound is not enough.
    let (code, report) = run("evaluate", &path);
    if code == 0 {
        assert_eq!(report["ok"], true);
        let length = preview(&report, MEASURE)["value"].as_f64().unwrap();
        assert!(
            (length - 2.0 * turn_x).abs() <= CERTIFIED_RESULT_ABS_MM,
            "successful but invalid weighted arc: {length} vs {}",
            2.0 * turn_x,
        );
        assert_axis_point(&report, AT_HALF, turn_x, CERTIFIED_RESULT_ABS_MM);
        assert_axis_point(&report, AT_END, 0.0, 0.0);
        assert_eq!(fs::read(&path).unwrap(), PROJECT);
        return;
    }
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["ok"], false);
    assert_eq!(report["error"]["code"], "evaluation_failed");
    let diagnostics = &report["error"]["diagnostics"];
    assert_eq!(diagnostics["summary"]["complete"], true);
    assert_eq!(diagnostics["summary"]["cancelled"], false);
    let roots = diagnostics["root_failures"].as_array().unwrap();
    assert_eq!(roots.len(), 1, "{roots:?}");
    assert_eq!(roots[0]["node"]["id"], MEASURE);
    assert_eq!(roots[0]["node"]["kind"], "curve_length");
    assert!(
        roots[0]["message"].as_str().unwrap().contains("途中の点"),
        "expected independently proven intermediate-point contradiction, not generic nonconvergence: {}",
        roots[0]["message"]
    );
    let blocked = diagnostics["blocked_nodes"].as_array().unwrap();
    let ids: BTreeSet<_> = blocked
        .iter()
        .map(|n| n["node"]["id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids, BTreeSet::from([HALF, AT_HALF, AT_END]));
    for b in blocked {
        assert_eq!(b["upstream_roots"], json!([MEASURE]));
    }
    assert_eq!(fs::read(&path).unwrap(), PROJECT);
}

#[test]
fn an_almost_closed_weighted_turn_never_reports_only_the_return_leg() {
    let temp = Scratch::new();
    let mut project: Json = serde_json::from_slice(PROJECT).unwrap();
    let nodes = project["graph"]["nodes"].as_array_mut().unwrap();
    assert_eq!(nodes[2]["kind"], "point");
    nodes[2]["params"]["x"] = json!(0.01);
    let bytes = serde_json::to_vec(&project).unwrap();
    let path = temp.save("almost-closed-weighted-turn.morph", &bytes);
    assert_eq!(run("validate", &path).0, 0);

    let (code, report) = run("evaluate", &path);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    if code == 0 {
        // Independent scalar analytic maximum of the rational quadratic
        // (a,b,c) = (0,12,.01), (w0,w1,w2) = (2^-38,1,1).
        // Use the positive derivative root on v=t/(1-t).
        let a = 0.01 - 12.;
        let b = 2_f64.powi(-38) * 0.01;
        let c = 2_f64.powi(-38) * 12.;
        let v = (-b - (b * b - 4. * a * c).sqrt()) / (2. * a);
        let peak = (24. * v + 0.01 * v * v) / (2_f64.powi(-38) + 2. * v + v * v);
        let length = preview(&report, MEASURE)["value"].as_f64().unwrap();
        assert!(
            (length - (2. * peak - 0.01)).abs() <= CERTIFIED_RESULT_ABS_MM,
            "successful but invalid weighted arc: {length} vs {}",
            2. * peak - 0.01
        );
        assert_axis_point(&report, AT_HALF, peak - 0.005, CERTIFIED_RESULT_ABS_MM);
        assert_axis_point(&report, AT_END, 0.01, CERTIFIED_RESULT_ABS_MM);
        return;
    }
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["error"]["code"], "evaluation_failed");
    let diag = &report["error"]["diagnostics"];
    assert_eq!(diag["summary"]["complete"], true);
    assert_eq!(diag["summary"]["cancelled"], false);
    let roots = diag["root_failures"].as_array().unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0]["node"]["id"], MEASURE);
    assert_eq!(roots[0]["node"]["kind"], "curve_length");
    assert!(roots[0]["message"].as_str().unwrap().contains("途中の点"));
    let blocked = diag["blocked_nodes"].as_array().unwrap();
    assert_eq!(blocked.len(), 3);
    let ids: BTreeSet<_> = blocked
        .iter()
        .map(|r| {
            assert_eq!(r["upstream_roots"], json!([MEASURE]));
            r["node"]["id"].as_u64().unwrap()
        })
        .collect();
    assert_eq!(ids, BTreeSet::from([HALF, AT_HALF, AT_END]));
}
