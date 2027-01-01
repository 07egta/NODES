//! The graph as SolidCraft's `graph` control shows it, and the edits that come back.
use super::*;

/// Cards, wires and what each unwired input holds.
pub fn graph(project: &Project) -> J {
    let values = parameters(project);
    let mut nodes = Vec::new();
    let mut wires = Vec::new();
    for n in &project.graph.nodes {
        let spec = n.kind.spec();
        let mut missing = None;
        let inputs: Vec<J> = spec
            .inputs
            .iter()
            .map(|s| {
                let mut port = json!({"key":s.key,"label":s.label});
                if let Some(source) = n.inputs.get(s.key) {
                    wires.push(
                        json!({"from":[source.to_string(),"out"],"to":[n.id.to_string(),s.key]}),
                    );
                } else if s.default.is_none() && missing.is_none() {
                    missing = Some(s.label);
                }
                if let Some((_, s, value)) = values
                    .iter()
                    .find(|(v, p, _)| v.id == n.id && p.key == s.key)
                {
                    port["value"] = json!(value);
                    port["min"] = json!(s.min);
                    port["max"] = json!(s.max);
                    port["step"] = json!(s.step);
                }
                port
            })
            .collect();
        let (role, note) = match missing {
            _ if n.off => ("dim", "オフ".into()),
            _ if n.baked.is_some() => ("dim", "ベイク済み".into()),
            Some(label) if n.kind != K::SolidcraftCommand => ("warn", format!("未接続 · {label}")),
            _ if spec.inputs.iter().all(|s| !n.inputs.contains_key(s.key)) => {
                ("accent", String::new())
            }
            _ => ("ok", String::new()),
        };
        nodes.push(json!({
            "id":n.id.to_string(),"title":n.name,"x":n.position[0],"y":n.position[1],
            "role":role,"note":note,"inputs":inputs,
            "outputs":[{"key":"out","label":spec.output.label()}],
        }));
    }
    json!({"nodes":nodes,"wires":wires})
}

/// Every node the search box can add.
pub fn palette() -> J {
    K::all()
        .iter()
        .map(|&k| {
            let s = k.spec();
            json!({"id":k,"label":format!("{} · {}", s.label, s.category),"words":s.keywords})
        })
        .collect()
}

/// The entry an edit on the canvas stands for, with its parameters.
pub fn entry(project: &Project, text: &str) -> R<(&'static str, J)> {
    let edit: J = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let (name, p) = edit
        .as_object()
        .and_then(|edit| edit.iter().next())
        .ok_or("操作が不明です。")?;
    Ok(match name.as_str() {
        "add" => ("add", p.clone()),
        "move" => ("move", p.clone()),
        "delete" => ("delete", json!({"node":p})),
        "connect" => (
            "connect",
            json!({"from":p["from"][0],"to":p["to"][0],"input":p["to"][1]}),
        ),
        "disconnect" => ("disconnect", json!({"to":p["to"][0],"input":p["to"][1]})),
        "set" => {
            let node = id(p, "id")?;
            let key = string(p, "key")?;
            let whole = parameters(project)
                .iter()
                .any(|(n, s, _)| n.id == node && s.key == key && s.integer);
            let value = p["value"].as_f64().ok_or("数値を指定してください。")?;
            let value = if whole { value.round() } else { value };
            ("set", json!({"node":node,"input":key,"value":value}))
        }
        _ => return Err("操作が不明です。".into()),
    })
}
