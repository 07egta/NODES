//! What the panels show, by panel id: nested JSON whose paths are the panels' data paths.
use super::*;

pub fn panels(state: &State) -> J {
    json!({
        "graph":graph(state),
        "parameters":values(state),
        "wires":wires(&state.project),
        "results":results(state),
    })
}

#[cfg(feature = "canvas")]
fn graph(state: &State) -> J {
    json!({"graph":canvas::graph(&state.project).to_string()})
}

#[cfg(not(feature = "canvas"))]
fn graph(state: &State) -> J {
    let mut rows = Vec::new();
    for n in &state.project.graph.nodes {
        let spec = n.kind.spec();
        rows.push(json!({
            "id":n.id.to_string(),
            "name":format!("#{} {}", n.id, n.name),
            "port":format!("{:?}", spec.output),
        }));
        for s in spec.inputs {
            let source = n.inputs.get(s.key);
            let source = source.map(|f| format!(" ← #{f}")).unwrap_or_default();
            rows.push(json!({
                "id":format!("{}/{}", n.id, s.key),
                "name":format!("  └ {}{source}", s.label),
                "port":s.key,
                "indent":1,
            }));
        }
    }
    json!({"tree":rows})
}

fn values(state: &State) -> J {
    let mut rows = Vec::new();
    let mut active = Vec::new();
    let mut edit = json!({"auto":state.auto});
    for (n, s, value) in parameters(&state.project) {
        let label = format!("#{} {} · {}", n.id, n.name, s.label);
        rows.push(json!({
            "id":format!("{}/{}", n.id, s.key),"name":label,"value":value.to_string(),
        }));
        let selected = state.selected.as_ref();
        if selected.is_some_and(|(node, key)| *node == n.id && key == s.key) {
            let range = format!("{}〜{} · ±{}", s.min, s.max, s.step);
            active.push(json!({"id":"selected","name":label,"range":range}));
            let axis = ["X", "Y", "Z"].get(value as usize).unwrap_or(&"Z");
            edit = json!({
                "auto":state.auto,"value":value,"toggle":value == 1.,"axis":axis,"step":"・",
            });
        }
    }
    json!({"params":rows,"active":active,"edit":edit})
}

fn wires(project: &Project) -> J {
    let mut rows = Vec::new();
    for n in &project.graph.nodes {
        for s in n.kind.spec().inputs {
            if let Some(source) = n.inputs.get(s.key) {
                rows.push(json!({
                    "id":format!("{}/{}", n.id, s.key),"from":format!("#{source}"),
                    "to":format!("#{} {}", n.id, n.name),"input":s.key,
                }));
            }
        }
    }
    json!({"wires":rows})
}

fn results(state: &State) -> J {
    let mut rows = vec![json!({
        "id":"status","name":state.project.name,"status":state.status,
    })];
    for n in &state.project.graph.nodes {
        if n.off || n.baked.is_some() || n.kind == K::SolidcraftCommand {
            continue;
        }
        for s in n.kind.spec().inputs {
            if s.default.is_none() && !n.inputs.contains_key(s.key) {
                rows.push(json!({
                    "id":rows.len().to_string(),"name":format!("#{} {}", n.id, n.name),
                    "status":format!("未接続 · {} ({})", s.label, s.key),
                }));
            }
        }
    }
    json!({"results":rows})
}
