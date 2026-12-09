//! Offline demonstration of the host adapter contract, not an actual LLM.
use nodes::ai_plan::{self, PlanPolicy, PlanProvider};
use nodes::graph_api;
use nodes::model::Graph;
use nodes::persistence::Project;
use serde_json::json;

struct FixtureModel;

impl PlanProvider for FixtureModel {
    fn generate(&mut self, context_json: &str) -> Result<Vec<u8>, String> {
        let ctx: serde_json::Value =
            serde_json::from_str(context_json).map_err(|e| e.to_string())?;
        if ctx["instruction"] == "ねじれた花器を作って" {
            Ok(include_bytes!("interop/ai-vase.json").to_vec())
        } else {
            Err("this offline fixture only knows the vase prompt".into())
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut project = Project::new("AI vase example", Graph::default());
    let mut model = FixtureModel;
    let preview = ai_plan::propose(
        &project,
        "ねじれた花器を作って",
        &mut model,
        PlanPolicy::default(),
    )?;
    println!(
        "Creation preview:\n{}",
        serde_json::to_string_pretty(preview.diff())?
    );
    let vase = preview.aliases()["vase"];
    let output = preview.aliases()["output"];
    // Demo-only explicit approval, applied to a new in-memory project.
    preview.commit(&mut project)?;

    let patch = serde_json::to_vec(&json!({
        "api_version": 1,
        "edits": [{"op":"set","node":vase.to_string(),"input":"height","value":120}]
    }))?;
    let edit = ai_plan::prepare(&project, &patch, PlanPolicy::default())?;
    println!(
        "Partial edit preview:\n{}",
        serde_json::to_string_pretty(edit.diff())?
    );
    edit.commit(&mut project)?;

    // Evaluation is a separate, explicit host operation, never a model tool.
    let result = graph_api::evaluate(&project.graph, &|| false)?;
    let tree = result
        .outputs
        .get(&output)
        .ok_or("missing output")?
        .as_ref()
        .map_err(|e| e.as_str())?;
    let items: usize = tree.branches.values().map(Vec::len).sum();
    println!("Output items: {items}");
    Ok(())
}
