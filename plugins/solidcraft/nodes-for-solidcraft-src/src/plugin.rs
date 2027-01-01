//! Thin WIT adapter. Static UI declarations are read from the very same manifest as the host.
wit_bindgen::generate!({path:"../nodes3d-patterns-src/wit",world:"nodes-workspace"});

use super::*;
use craft::plugin::{
    commands, control, files, folders, log,
    types::{Datum, FieldFailure, PluginError as Error, Value as V},
    ui,
};
use exports::craft::plugin::{dialog_provider, entry, ui_provider};
struct Plugin;

fn problem(reason: impl ToString) -> Error {
    let reason = reason.to_string();
    log::log(log::Level::Error, &reason);
    Error::InvalidInput(FieldFailure {
        field: "graph".into(),
        reason,
    })
}

impl Host for Plugin {
    fn call(&mut self, cmd: &str, args: J) -> R<J> {
        let response =
            commands::run(cmd, &args.to_string()).map_err(|e| format!("{cmd} · {e:?}"))?;
        serde_json::from_str(&response).map_err(|e| e.to_string())
    }
    fn read(&self, path: &str) -> R<Option<Vec<u8>>> {
        let Some(size) = folders::size("sync", path).map_err(|e| format!("{e:?}"))? else {
            return Ok(None);
        };
        if size > 16 * 1024 * 1024 {
            return Err("共有ファイルが 16 MiB を超えています。".into());
        }
        let mut bytes = Vec::new();
        while (bytes.len() as u64) < size {
            let chunk = folders::read("sync", path, bytes.len() as u64, 1024 * 1024)
                .map_err(|e| format!("{e:?}"))?;
            if chunk.is_empty() {
                return Err("読み込み中にファイルが変わりました。".into());
            }
            bytes.extend(chunk);
        }
        Ok(Some(bytes))
    }
    fn write(&mut self, path: &str, data: &[u8]) -> R<()> {
        files::write_file("sync", path, data).map_err(|e| format!("{e:?}"))
    }
    fn cancelled(&self) -> bool {
        control::cancelled()
    }
}
impl entry::Guest for Plugin {
    fn execute(entry: String, params: String) -> Result<String, Error> {
        std::panic::set_hook(Box::new(|info| {
            log::log(log::Level::Error, &info.to_string())
        }));
        let p = serde_json::from_str(&params).map_err(problem)?;
        let mut state = State::load(&mut Plugin).map_err(problem)?;
        let reply = state.apply(&mut Plugin, &entry, &p).map_err(problem)?;
        display(&state)?;
        Ok(reply.to_string())
    }
}
impl dialog_provider::Guest for Plugin {
    fn update_fields(entry: String, values: String) -> Result<String, Error> {
        if entry != "add" {
            return Ok("{}".into());
        }
        let p: J = serde_json::from_str(&values).map_err(problem)?;
        let list = choices(p["query"].as_str().unwrap_or_default());
        Ok(
            json!({"kind":{"choices":list,"hint":"日本語・英語の一部で絞り込みます。"}})
                .to_string(),
        )
    }
}

fn put(out: &mut Vec<Datum>, path: &str, value: V) {
    out.push(Datum {
        path: path.into(),
        value,
    })
}
fn row(out: &mut Vec<Datum>, table: &str, i: usize, id: String, fields: &[(&str, String)]) {
    let key = format!("/{table}/{i}");
    put(out, &format!("{key}/id"), V::Text(id));
    for (k, v) in fields {
        put(out, &format!("{key}/{k}"), V::Text(v.clone()))
    }
}
fn display(state: &State) -> Result<(), Error> {
    let mut graph = Vec::new();
    let mut wires = Vec::new();
    let mut params = Vec::new();
    let mut results = Vec::new();
    let mut i = 0;
    let mut j = 0;
    for n in &state.project.graph.nodes {
        row(
            &mut graph,
            "tree",
            i,
            n.id.to_string(),
            &[
                ("name", format!("#{} {}", n.id, n.name)),
                ("port", format!("{:?}", n.kind.spec().output)),
            ],
        );
        i += 1;
        for s in n.kind.spec().inputs {
            let key = format!("{}/{}", n.id, s.key);
            let source = n.inputs.get(s.key);
            let caption = source.map(|f| format!(" ← #{f}")).unwrap_or_default();
            row(
                &mut graph,
                "tree",
                i,
                key.clone(),
                &[
                    ("name", format!("  └ {}{}", s.label, caption)),
                    ("port", s.key.into()),
                ],
            );
            put(&mut graph, &format!("/tree/{i}/indent"), V::Integer(1));
            i += 1;
            if let Some(source) = source {
                row(
                    &mut wires,
                    "wires",
                    j,
                    key,
                    &[
                        ("from", format!("#{source}")),
                        ("to", format!("#{} {}", n.id, n.name)),
                        ("input", s.key.into()),
                    ],
                );
                j += 1
            }
        }
    }
    for (i, (n, s, value)) in parameters(&state.project).into_iter().enumerate() {
        let label = format!("#{} {} · {}", n.id, n.name, s.label);
        row(
            &mut params,
            "params",
            i,
            format!("{}/{}", n.id, s.key),
            &[("name", label.clone()), ("value", value.to_string())],
        );
        if state
            .selected
            .as_ref()
            .is_some_and(|(node, key)| *node == n.id && key == s.key)
        {
            row(
                &mut params,
                "active",
                0,
                "selected".into(),
                &[
                    ("name", label),
                    ("range", format!("{}〜{} · ±{}", s.min, s.max, s.step)),
                ],
            );
            put(&mut params, "/edit/value", V::Number(value));
            put(&mut params, "/edit/toggle", V::Flag(value == 1.));
            put(
                &mut params,
                "/edit/axis",
                V::Text(
                    ["X", "Y", "Z"]
                        .get(value as usize)
                        .unwrap_or(&"Z")
                        .to_string(),
                ),
            );
            put(&mut params, "/edit/step", V::Text("・".into()));
        }
    }
    put(&mut params, "/edit/auto", V::Flag(state.auto));
    row(
        &mut results,
        "results",
        0,
        "status".into(),
        &[
            ("name", state.project.name.clone()),
            ("status", state.status.clone()),
        ],
    );
    let mut r = 1;
    for n in &state.project.graph.nodes {
        for s in n.kind.spec().inputs {
            if s.default.is_none()
                && !n.inputs.contains_key(s.key)
                && !n.off
                && n.baked.is_none()
                && n.kind != K::SolidcraftCommand
            {
                row(
                    &mut results,
                    "results",
                    r,
                    r.to_string(),
                    &[
                        ("name", format!("#{} {}", n.id, n.name)),
                        ("status", format!("未接続 · {} ({})", s.label, s.key)),
                    ],
                );
                r += 1;
            }
        }
    }
    for (name, values) in [
        ("graph", graph),
        ("parameters", params),
        ("wires", wires),
        ("results", results),
    ] {
        ui::clear_data(name)?;
        if !values.is_empty() {
            ui::set_data(name, &values)?
        }
    }
    Ok(())
}

fn s(v: &J) -> String {
    v.as_str().unwrap().to_string()
}
fn list(v: &J) -> &[J] {
    v.as_array().unwrap()
}
fn strings(v: &J) -> Vec<String> {
    list(v).iter().map(s).collect()
}
fn dock(z: &J) -> ui::DockZone {
    match z.as_str() {
        Some("left") => ui::DockZone::Left,
        Some("right") => ui::DockZone::Right,
        _ => ui::DockZone::Bottom,
    }
}
fn widget(w: &J) -> ui::Widget {
    use ui::*;
    if let Some(items) = w.get("group") {
        return Widget::Group(
            list(items)
                .iter()
                .map(|v| v.as_u64().unwrap() as u32)
                .collect(),
        );
    }
    if let Some(items) = w.get("toolbar") {
        return Widget::Toolbar(
            list(items)
                .iter()
                .map(|item| ButtonSpec {
                    label: s(&item["label"]),
                    icon: None,
                    entry: s(&item["entry"]),
                })
                .collect(),
        );
    }
    if let Some(table) = w.get("table") {
        return Widget::Table(TableSpec {
            bind: s(&table["bind"]),
            row_id: s(&table["row_id"]),
            columns: list(&table["columns"])
                .iter()
                .map(|col| Column {
                    key: s(&col["key"]),
                    label: s(&col["label"]),
                    unit: None,
                })
                .collect(),
            select: if table["select"] == "single" {
                SelectionMode::Single
            } else {
                SelectionMode::None
            },
            on_select: table["on_select"].as_str().map(String::from),
            on_edit: None,
        });
    }
    let form = &w["form"];
    Widget::Form(FormSpec {
        bind: s(&form["bind"]),
        fields: list(&form["fields"])
            .iter()
            .map(|f| Field {
                key: s(&f["key"]),
                label: s(&f["label"]),
                choices: strings(&f["choices"]),
                on_change: Some(s(&f["on_change"])),
                kind: match f["kind"].as_str() {
                    Some("toggle") => FieldKind::Toggle,
                    Some("choice") => FieldKind::Choice,
                    _ => FieldKind::Number,
                },
            })
            .collect(),
    })
}
impl ui_provider::Guest for Plugin {
    fn describe() -> ui::Declarations {
        use ui::*;
        let manifest: J =
            serde_json::from_str(include_str!("../../nodes-for-solidcraft/plugin.json")).unwrap();
        let d = &manifest["runtime"]["ui"];
        let ws = &d["workspaces"][0];
        Declarations {
            ui_version: 1,
            panels: list(&d["panels"])
                .iter()
                .map(|p| PanelSpec {
                    id: s(&p["id"]),
                    title: s(&p["title"]),
                    zones: list(&p["zones"]).iter().map(dock).collect(),
                    layout: Layout {
                        root: 0,
                        nodes: list(&p["layout"]["nodes"])
                            .iter()
                            .map(|v| ui::Node {
                                widget: widget(&v["widget"]),
                            })
                            .collect(),
                    },
                })
                .collect(),
            workspaces: vec![WorkspaceSpec {
                id: s(&ws["id"]),
                name: s(&ws["name"]),
                icon: s(&ws["icon"]),
                applies_to: vec![DesignKind::Part],
                panels: list(&ws["panels"])
                    .iter()
                    .map(|z| (dock(&z[0]), strings(&z[1])))
                    .collect(),
                builtin_panels: strings(&ws["builtin_panels"]),
                on_enter: Some(s(&ws["on_enter"])),
                on_exit: None,
                ribbon: list(&ws["ribbon"])
                    .iter()
                    .map(|tab| RibbonTab {
                        name: s(&tab["name"]),
                        groups: list(&tab["groups"])
                            .iter()
                            .map(|g| RibbonGroup {
                                name: s(&g["name"]),
                                entries: strings(&g["entries"]),
                            })
                            .collect(),
                    })
                    .collect(),
            }],
        }
    }
    // SolidCraft also invokes entry.execute with the same event. Mutate exactly once there.
    fn on_event(_: ui::UiEvent) -> Result<(), Error> {
        Ok(())
    }
    fn on_enter(_: String) -> Result<(), Error> {
        Ok(())
    }
    fn on_exit(_: String) -> Result<(), Error> {
        Ok(())
    }
}
export!(Plugin);
