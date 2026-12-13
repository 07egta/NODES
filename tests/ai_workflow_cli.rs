//! Real CLI workflow fixtures; no LLM, network, or external CAD required.
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);
const VASE: &str = include_str!("fixtures/ai_workflow/vase.json");
const PART: &str = include_str!("fixtures/ai_workflow/part.json");
const STEP: &str = include_str!("fixtures/ai_workflow/step.json");
const LATTICE: &str = include_str!("fixtures/ai_workflow/lattice.json");

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-ai-workflow-{}-{stamp}-{seq}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn plan(&self, text: &str) {
        fs::write(self.0.join("plan.json"), text).unwrap();
    }

    fn invoke(&self, extra: &[&str]) -> (bool, Value) {
        let out = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
            .arg("workflow")
            .arg(&self.0)
            .arg("plan.json")
            .args(extra)
            .output()
            .unwrap();
        let json: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&out.stderr)));
        assert_eq!(json["ok"], out.status.success());
        (out.status.success(), json["result"].clone())
    }

    fn clean(&self) {
        assert!(!fs::read_dir(&self.0).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".nodes-workflow-")
        }));
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn native_evaluate(path: &Path) {
    for command in ["validate", "evaluate"] {
        let out = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
            .arg(command)
            .arg(path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}

// Independent binary STL geometry oracle: read only the public fixed records,
// calculate bounding spans and signed tetrahedral volume from stored f32 data.
fn stl_oracle(path: &Path) -> (usize, [f64; 3], f64) {
    let bytes = fs::read(path).unwrap();
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(bytes.len(), 84 + 50 * count);
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut volume = 0.0;
    for face in bytes[84..].as_chunks::<50>().0.iter() {
        let mut points = [[0.0f64; 3]; 3];
        for (i, point) in points.iter_mut().enumerate() {
            for (j, coord) in point.iter_mut().enumerate() {
                let offset = 12 + 12 * i + 4 * j;
                *coord = f64::from(f32::from_le_bytes(
                    face[offset..offset + 4].try_into().unwrap(),
                ));
                assert!(coord.is_finite());
                lo[j] = lo[j].min(*coord);
                hi[j] = hi[j].max(*coord);
            }
        }
        let [a, b, c] = points;
        volume += (a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]))
            / 6.0;
    }
    (count, std::array::from_fn(|i| hi[i] - lo[i]), volume)
}

#[test]
fn vase_mock_agent_repairs_evaluation_then_meets_constraints() {
    let ws = Workspace::new();
    ws.plan(VASE);
    let (ok, preview) = ws.invoke(&["--validate"]);
    assert!(ok, "{preview}");
    assert_eq!(preview["status"], "validated");
    assert!(!ws.0.join("花器.morph").exists());
    let (ok, result) = ws.invoke(&[]);
    assert!(ok, "{result}");
    assert_eq!(result["status"], "achieved");
    assert_eq!(result["attempts"][0]["status"], "evaluation_failed");
    assert_eq!(
        result["attempts"][0]["root_failures"][0]["repairable_numeric_inputs"][1]["key"],
        "b"
    );
    assert_eq!(result["attempts"][1]["status"], "goals_unmet");
    assert_eq!(result["attempts"][2]["status"], "goals_met");
    assert_eq!(result["artifacts"][0]["output_re_evaluated"], true);
    let (triangles, size, volume) = stl_oracle(&ws.0.join("花器.stl"));
    assert_eq!(triangles, 11_808);
    assert!((size[2] - 104.0).abs() < 1e-4);
    assert!(volume.is_finite() && volume > 0.0);
    native_evaluate(&ws.0.join("花器.morph"));
    ws.clean();
}

#[test]
fn part_optimizes_then_exports_mesh_formats_without_replacing_any_file() {
    let ws = Workspace::new();
    ws.plan(PART);
    let (ok, result) = ws.invoke(&[]);
    assert!(ok, "{result}");
    assert_eq!(result["attempts"][0]["status"], "invalid_plan");
    assert_eq!(result["attempts"][1]["status"], "goals_unmet");
    assert_eq!(result["attempts"][2]["status"], "goals_met");
    assert_eq!(result["artifacts"].as_array().unwrap().len(), 4);
    let (triangles, size, volume) = stl_oracle(&ws.0.join("part.stl"));
    assert_eq!(triangles, 12);
    assert_eq!(size, [20.0, 10.0, 12.0]);
    assert!((volume - 2400.0).abs() < 1e-8);
    let bytes = fs::read(ws.0.join("part.3mf")).unwrap();
    assert!(bytes.starts_with(b"PK\x03\x04"));
    assert!(
        bytes
            .windows(b"unit=\"millimeter\"".len())
            .any(|w| w == b"unit=\"millimeter\"")
    );
    let obj = fs::read_to_string(ws.0.join("part.obj")).unwrap();
    assert_eq!(
        obj.lines().filter(|line| line.starts_with("f ")).count(),
        12
    );
    native_evaluate(&ws.0.join("part.morph"));
    let before = fs::read(ws.0.join("part.morph")).unwrap();
    assert!(!ws.invoke(&[]).0);
    assert_eq!(fs::read(ws.0.join("part.morph")).unwrap(), before);
    ws.clean();
}

#[test]
fn native_step_round_trip_uses_existing_codec() {
    let ws = Workspace::new();
    ws.plan(STEP);
    let (ok, result) = ws.invoke(&[]);
    assert!(ok, "{result}");
    assert_eq!(
        result["attempts"][0]["metrics"]["basis"],
        "brep_display_mesh_approximation"
    );
    let text = fs::read_to_string(ws.0.join("native.step")).unwrap();
    assert!(text.starts_with("ISO-10303-21;"));
    let imported = nodes::kernel_bridge::step_import(&text, &|| false).unwrap();
    assert_eq!(imported.len(), 1);
    assert!(imported[0].native_is_closed());
    assert!((imported[0].volume().unwrap() - 2400.0).abs() < 1e-5);
    native_evaluate(&ws.0.join("native.morph"));
    ws.clean();
}

#[test]
fn adaptive_mock_repairs_lattice_using_read_only_feedback_then_publishes() {
    let ws = Workspace::new();
    let mut plan: Value = serde_json::from_str(LATTICE).unwrap();
    let first = plan["candidates"][0].clone();
    plan["candidates"] = json!([first]);
    ws.plan(&plan.to_string());
    let (ok, failed) = ws.invoke(&["--evaluate-only"]);
    assert!(!ok, "{failed}");
    assert_eq!(failed["status"], "not_achieved");
    assert_eq!(failed["attempts"][0]["status"], "evaluation_failed");
    let root = &failed["attempts"][0]["root_failures"][0];
    assert_eq!(root["alias"], "lattice");
    assert_eq!(root["node_kind"], "implicit_lattice");
    let repair = root["repairable_numeric_inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|input| input["key"] == "strut_radius")
        .unwrap();
    assert_eq!(repair["value"], 12.0);
    // Deterministic mock: the existing diagnostic identified the input;
    // the caller chooses a different allowed value, not an internal solver.
    let edits = plan["candidates"][0]["edits"].as_array_mut().unwrap();
    let edit = edits
        .iter_mut()
        .find(|edit| edit["node"] == root["alias"] && edit["input"] == repair["key"])
        .unwrap();
    edit["value"] = json!(3.0);
    ws.plan(&plan.to_string());
    let (ok, preview) = ws.invoke(&["--evaluate-only"]);
    assert!(ok, "{preview}");
    assert_eq!(preview["status"], "goals_met");
    assert_eq!(preview["artifacts"], json!([]));
    assert!(!ws.0.join("lattice.morph").exists());
    assert!(!ws.0.join("lattice.stl").exists());
    ws.clean();

    let (ok, result) = ws.invoke(&[]);
    assert!(ok, "{result}");
    assert_eq!(result["status"], "achieved");
    assert_eq!(
        preview["attempts"][0]["metrics"],
        result["attempts"][0]["metrics"]
    );
    let (triangles, size, volume) = stl_oracle(&ws.0.join("lattice.stl"));
    assert!(triangles > 12);
    assert!(size.iter().all(|span| (60.0..=65.0).contains(span)));
    assert!(volume > 1.0 && volume < 262_144.0);
    native_evaluate(&ws.0.join("lattice.morph"));
    ws.clean();
}

#[test]
fn incompatible_export_candidate_is_reported_and_next_candidate_can_succeed() {
    let ws = Workspace::new();
    let mut plan: Value = serde_json::from_str(STEP).unwrap();
    let part: Value = serde_json::from_str(PART).unwrap();
    let native = plan["candidates"][0].clone();
    plan["candidates"] = json!([part["candidates"][2], native]);
    ws.plan(&plan.to_string());
    let (ok, result) = ws.invoke(&["--evaluate-only"]);
    assert!(ok, "{result}");
    assert_eq!(result["status"], "goals_met");
    assert_eq!(result["attempts"][0]["status"], "export_incompatible");
    assert_eq!(result["attempts"][1]["status"], "goals_met");
    assert_eq!(result["artifacts"], json!([]));
    assert!(!ws.0.join("native.step").exists());
    assert!(!ws.0.join("native.morph").exists());
    ws.clean();
}

#[test]
fn evaluation_only_enforces_preflight_and_usage() {
    let ws = Workspace::new();
    let mut plan: Value = serde_json::from_str(PART).unwrap();
    plan["save"] = json!("../outside.morph");
    ws.plan(&plan.to_string());
    let (ok, report) = ws.invoke(&["--evaluate-only"]);
    assert!(!ok);
    assert_eq!(report["status"], "preflight_failed");
    assert_eq!(report["artifacts"], json!([]));
    let (ok, report) = ws.invoke(&["--validate", "--evaluate-only"]);
    assert!(!ok);
    assert_eq!(report["status"], "usage");
    ws.clean();
}

#[test]
fn existing_source_is_immutable_and_a_new_candidate_is_reloaded() {
    let ws = Workspace::new();
    ws.plan(PART);
    assert!(ws.invoke(&[]).0);
    let original = fs::read(ws.0.join("part.morph")).unwrap();
    let mut plan: Value = serde_json::from_str(PART).unwrap();
    plan["source"] = json!("part.morph");
    plan["save"] = json!("resized.morph");
    plan["exports"] = json!([]);
    plan["goals"] = json!([{"kind":"range","metric":"width_mm","min":24.999,"max":25.001}]);
    plan["candidates"] =
        json!([{"api_version":1,"edits":[{"op":"set","node":"0","input":"width","value":25}]}]);
    ws.plan(&plan.to_string());
    let (ok, result) = ws.invoke(&[]);
    assert!(ok, "{result}");
    assert_eq!(fs::read(ws.0.join("part.morph")).unwrap(), original);
    native_evaluate(&ws.0.join("resized.morph"));
    ws.clean();
}

#[test]
fn rejected_paths_overwrite_and_staging_failure_do_not_publish() {
    let ws = Workspace::new();
    let mut plan: Value = serde_json::from_str(PART).unwrap();
    for invalid in [
        "../outside.morph",
        "C:\\outside.morph",
        "NUL.morph",
        "part.morph:stream",
    ] {
        plan["save"] = json!(invalid);
        ws.plan(&plan.to_string());
        assert!(!ws.invoke(&[]).0, "{invalid}");
    }
    plan["save"] = json!("part.morph");
    fs::write(ws.0.join("part.3mf"), b"existing user data").unwrap();
    ws.plan(&plan.to_string());
    assert!(!ws.invoke(&[]).0);
    assert_eq!(
        fs::read(ws.0.join("part.3mf")).unwrap(),
        b"existing user data"
    );
    assert!(!ws.0.join("part.morph").exists());
    fs::remove_file(ws.0.join("part.3mf")).unwrap();
    plan["limits"]["max_output_bytes"] = json!(1);
    ws.plan(&plan.to_string());
    let (ok, result) = ws.invoke(&[]);
    assert!(!ok);
    assert_eq!(result["status"], "save_failed");
    assert_eq!(result["artifacts"], json!([]));
    assert!(!ws.0.join("part.morph").exists());
    assert!(!ws.0.join("part.stl").exists());
    ws.clean();
}

#[test]
fn exhausted_cancelled_and_weight_limited_runs_do_not_publish() {
    let ws = Workspace::new();
    let mut plan: Value = serde_json::from_str(PART).unwrap();
    plan["limits"]["iterations"] = json!(2);
    ws.plan(&plan.to_string());
    let (ok, result) = ws.invoke(&[]);
    assert!(!ok);
    assert_eq!(result["status"], "not_achieved");
    assert_eq!(result["message"], "iteration_limit");
    plan["cancel_file"] = json!("cancel.flag");
    fs::write(ws.0.join("cancel.flag"), b"").unwrap();
    ws.plan(&plan.to_string());
    let (ok, result) = ws.invoke(&[]);
    assert!(!ok);
    assert_eq!(result["status"], "stopped");
    fs::remove_file(ws.0.join("cancel.flag")).unwrap();
    plan["limits"]["iterations"] = json!(3);
    plan["limits"]["max_weight"] = json!(1);
    ws.plan(&plan.to_string());
    let (ok, result) = ws.invoke(&[]);
    assert!(!ok);
    assert_eq!(result["attempts"][2]["status"], "weight_limit");
    assert!(!ws.0.join("part.morph").exists());
    ws.clean();
}

#[cfg(unix)]
#[test]
fn symbolic_link_input_and_destination_are_rejected() {
    use std::os::unix::fs::symlink;
    let ws = Workspace::new();
    let outside = Workspace::new();
    outside.plan(PART);
    symlink(outside.0.join("plan.json"), ws.0.join("plan.json")).unwrap();
    assert!(!ws.invoke(&[]).0);
    fs::remove_file(ws.0.join("plan.json")).unwrap();
    ws.plan(PART);
    symlink(outside.0.join("missing"), ws.0.join("part.morph")).unwrap();
    assert!(!ws.invoke(&[]).0);
    assert!(!outside.0.join("missing").exists());
    ws.clean();
}
