//! Thin WIT adapter. Static UI declarations are read from the very same manifest as the host.
wit_bindgen::generate!({path:"../nodes3d-patterns-src/wit",world:"panel-dialog-plugin"});

use super::*;
use craft::plugin::{
    commands, control, files, log,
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
        // The folder approved at installation. `folders` only opens a folder picked in a dialog.
        match files::read_file("sync", path) {
            Ok(bytes) if bytes.len() > 16 * 1024 * 1024 => {
                Err("共有ファイルが 16 MiB を超えています。".into())
            }
            Ok(bytes) => Ok(Some(bytes)),
            Err(Error::InvalidInput(missing)) if missing.field == "path" => Ok(None),
            Err(error) => Err(format!("{error:?}")),
        }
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
        let text = |key: &str| p[key].as_str().unwrap_or_default();
        let list = choices(text("query"), text("kind"));
        Ok(
            json!({"kind":{"choices":list,"hint":"日本語・英語の一部で絞り込みます。"}})
                .to_string(),
        )
    }
}

/// Every value in `value` under its path, as the host flattens what a design stores.
fn flatten(path: String, value: J, out: &mut Vec<Datum>) {
    let value = match value {
        J::Object(fields) => {
            return fields
                .into_iter()
                .for_each(|(key, value)| flatten(format!("{path}/{key}"), value, out));
        }
        J::Array(items) => {
            return items
                .into_iter()
                .enumerate()
                .for_each(|(i, value)| flatten(format!("{path}/{i}"), value, out));
        }
        J::Null => return,
        J::Bool(flag) => V::Flag(flag),
        J::Number(number) => match number.as_i64() {
            Some(whole) => V::Integer(whole),
            None => V::Number(number.as_f64().unwrap_or_default()),
        },
        J::String(text) => V::Text(text),
    };
    out.push(Datum { path, value });
}
fn display(state: &State) -> Result<(), Error> {
    let J::Object(panels) = view::panels(state) else {
        return Ok(());
    };
    for (name, value) in panels {
        let mut values = Vec::new();
        flatten(String::new(), value, &mut values);
        // The same in every design, so it isn't stored with the rest.
        #[cfg(feature = "canvas")]
        if name == "graph" {
            let palette = canvas::palette().to_string();
            flatten("/palette".into(), palette.into(), &mut values);
        }
        ui::clear_data(&name)?;
        if !values.is_empty() {
            ui::set_data(&name, &values)?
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
    // The interface has no case for controls: the host puts the manifest's tree here.
    if w.get("controls").is_some() {
        return Widget::EmptyState("ノード図".into());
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
        #[cfg_attr(not(feature = "canvas"), expect(unused_mut))]
        let mut manifest: J =
            serde_json::from_str(include_str!("../../nodes-for-solidcraft/plugin.json")).unwrap();
        // The packer makes the same changes to the manifest it ships.
        #[cfg(feature = "canvas")]
        {
            let canvas: J = serde_json::from_str(include_str!("../canvas.json")).unwrap();
            let ui = &mut manifest["runtime"]["ui"];
            ui["ui_version"] = canvas["ui_version"].clone();
            ui["panels"][0] = canvas["panel"].clone();
            ui["workspaces"][0]["panels"] = canvas["workspace_panels"].clone();
        }
        let d = &manifest["runtime"]["ui"];
        let ws = &d["workspaces"][0];
        Declarations {
            ui_version: d["ui_version"].as_u64().unwrap() as u32,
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
                // SolidCraft allows this entry 1,000,000 fuel; showing the smallest graph takes 15,000,000.
                on_enter: None,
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
