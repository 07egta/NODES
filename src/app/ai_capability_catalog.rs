//! Read-only desktop view of the shipped Graph API v1 and local CLI contract.
//! Discovery does not grant execution permission or run any command.
use eframe::egui;
use nodes::graph_api::{self, Catalog, NodeInfo, PortInfo};

const READ: &[(&str, &str)] = &[
    ("catalog", "登録済みのAI向けノードと入出力を取得。入力なし。"),
    ("validate PROJECT.morph", "作品構造と許可ポリシーを検査。評価なし。"),
    ("evaluate PROJECT.morph", "作品を評価し、結果の概要を取得。"),
    ("diagnose PROJECT.morph", "作品を評価し、エラー原因候補と処理時間を取得。"),
    ("diff BEFORE.morph AFTER.morph", "2つの作品を評価せず比較。"),
    (
        "diff-content BEFORE.morph AFTER.morph",
        "表示設定・メタデータを除いて2つの作品を比較。",
    ),
];
const EDIT: &[(&str, &str)] = &[
    ("build REQUEST.json OUTPUT.morph", "JSONから新規作品を生成。"),
    (
        "apply PROJECT.morph REQUEST.json OUTPUT.morph",
        "既存作品にJSONの編集を適用。",
    ),
];
const OUTPUT: &[(&str, &str)] = &[(
    "export-stl PROJECT.morph OUTPUT.stl",
    "有効な Output ノードに空でないメッシュのみが必要。",
)];
const EDIT_FIELDS: &[(&str, &str)] = &[
    ("add", "alias, kind, position"),
    ("connect", "from, to, input"),
    ("set", "node, input, value"),
    ("disconnect", "to, input"),
    ("reset", "node, input"),
    ("move", "node, position"),
    ("remove", "node"),
];
const PAGE_SIZE: usize = 24;

#[derive(Default)]
pub(super) struct CatalogWindow {
    pub(super) open: bool,
    catalog: Option<Catalog>,
    show_nodes: bool,
    query: String,
    page: usize,
}

fn kind_id(node: &NodeInfo) -> String {
    // NodeKind is a serde unit enum; display its wire ID, not its Rust Debug name.
    serde_json::to_value(node.kind)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "ID取得不能".into())
}

fn matches_query(node: &NodeInfo, query: &str) -> bool {
    query.is_empty()
        || [node.label, node.category, node.description, &kind_id(node)]
            .iter()
            .any(|text| text.to_lowercase().contains(query))
        || node.inputs.iter().any(|port| {
            port.key.to_lowercase().contains(query) || port.label.to_lowercase().contains(query)
        })
}

fn port_summary(port: &PortInfo) -> String {
    let default = match port.default {
        Some(value) => format!(
            "既定値: {value} / 範囲: {}〜{} / {}",
            port.min,
            port.max,
            if port.integer { "整数" } else { "実数" }
        ),
        None => "数値既定値なし（接続要否はノード仕様による）".into(),
    };
    format!(
        "{} ({}) · {} · {} · {}",
        port.label,
        port.key,
        port.kind.label(),
        port.access,
        default
    )
}

fn command_group(ui: &mut egui::Ui, title: &str, commands: &[(&str, &str)]) {
    ui.heading(title);
    for (command, description) in commands {
        ui.label(egui::RichText::new(format!("nodes-cli {command}")).monospace());
        ui.label(*description);
        ui.add_space(4.);
    }
}

fn operation_view(ui: &mut egui::Ui, version: u32) {
    command_group(ui, "読み取り・確認", READ);
    ui.separator();
    command_group(ui, "作品編集", EDIT);
    ui.label(format!("必須JSON項目: api_version = {version}, edits"));
    ui.label("各編集の必須項目（op に次の操作名を指定）");
    for (operation, fields) in EDIT_FIELDS {
        ui.label(format!("{operation}: {fields}"));
    }
    ui.label("kind はノードID、input は入力キー。position は2つの座標。");
    ui.label("編集は評価・検証に成功してから保存。数値設定には範囲制限があります。");
    ui.separator();
    command_group(ui, "形状出力", OUTPUT);
    ui.label("出力形式: STL（Mesh）。ここでは他形式のAI出力を案内しません。");
    ui.separator();
    ui.label("MCP・直接CAD操作・拡張カタログは、この画面では利用可能と判定しません。");
    ui.label("CLIの全機能ではなく、Graph APIに関わる操作の案内です。");
}

fn node_view(
    ui: &mut egui::Ui,
    catalog: &Catalog,
    query: &mut String,
    page: &mut usize,
) {
    ui.label("日本語名・ID・カテゴリ・入力キーで検索");
    if ui.text_edit_singleline(query).changed() {
        *page = 0;
    }
    let normalized = query.trim().to_lowercase();
    let matches: Vec<_> = catalog
        .nodes
        .iter()
        .filter(|node| matches_query(node, &normalized))
        .collect();
    let pages = matches.len().div_ceil(PAGE_SIZE).max(1);
    *page = (*page).min(pages - 1);
    ui.horizontal_wrapped(|ui| {
        ui.label(format!(
            "{} / {} 件　{}/{} ページ",
            matches.len(),
            catalog.nodes.len(),
            *page + 1,
            pages
        ));
        if ui
            .add_enabled(*page > 0, egui::Button::new("前へ"))
            .clicked()
        {
            *page -= 1;
        }
        if ui
            .add_enabled(*page + 1 < pages, egui::Button::new("次へ"))
            .clicked()
        {
            *page += 1;
        }
    });
    if matches.is_empty() {
        ui.label("該当するノードがありません。");
    }
    for node in matches.iter().skip(*page * PAGE_SIZE).take(PAGE_SIZE) {
        let id = kind_id(node);
        ui.push_id(&id, |ui| {
            ui.collapsing(format!("{} ({})", node.label, id), |ui| {
                ui.label(node.category);
                ui.label(node.description);
                ui.label(format!("出力型: {}", node.output.label()));
                if node.inputs.is_empty() {
                    ui.label("宣言された入力なし");
                }
                for port in &node.inputs {
                    ui.label(port_summary(port))
                        .on_hover_text(port.access_description);
                }
                ui.label(format!("既定の枝照合: {}", node.default_branch_matching));
            });
        });
    }
}

impl CatalogWindow {
    pub(super) fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let catalog = self.catalog.get_or_insert_with(graph_api::catalog);
        let bounds = ctx.content_rect();
        let modal = egui::Modal::new(egui::Id::new("ai_capability_catalog")).show(ctx, |ui| {
            ui.set_width((bounds.width() - 64.).clamp(180., 680.));
            ui.heading("AI 能力カタログ");
            ui.label(format!("Graph API v{} · 閲覧専用", catalog.api_version));
            ui.label("登録・許可の情報であり、実行成功や外部AIの接続を保証しません。");
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.show_nodes, false, "操作と必要入力");
                ui.selectable_value(&mut self.show_nodes, true, "ノードと入出力");
            });
            egui::ScrollArea::vertical()
                .id_salt(self.show_nodes)
                .max_height((bounds.height() - 230.).clamp(90., 520.))
                .show(ui, |ui| {
                    if self.show_nodes {
                        node_view(ui, catalog, &mut self.query, &mut self.page);
                    } else {
                        operation_view(ui, catalog.api_version);
                    }
                });
            ui.separator();
            ui.button("閉じる").clicked()
        });
        let escape = modal.is_top_modal
            && !modal.any_popup_open
            && ctx.input_mut(|input| {
                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
            });
        if modal.inner || escape {
            self.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::NodeKind;
    use serde_json::json;

    #[test]
    fn displayed_commands_are_in_the_shipped_cli_help() {
        let cli = include_str!("../bin/nodes-cli.rs");
        for (usage, _) in READ.iter().chain(EDIT).chain(OUTPUT) {
            assert!(cli.contains(&format!("  nodes-cli {usage}\n")), "{usage}");
        }
        assert_eq!(OUTPUT.len(), 1);
        assert_eq!(OUTPUT[0].0, "export-stl PROJECT.morph OUTPUT.stl");
    }

    #[test]
    fn displayed_edit_fields_match_required_v1_request_fields() {
        let examples = [
            json!({"op":"add","alias":"p","kind":"point","position":[0,0]}),
            json!({"op":"connect","from":"a","to":"b","input":"x"}),
            json!({"op":"set","node":"p","input":"x","value":1}),
            json!({"op":"disconnect","to":"p","input":"x"}),
            json!({"op":"reset","node":"p","input":"x"}),
            json!({"op":"move","node":"p","position":[1,2]}),
            json!({"op":"remove","node":"p"}),
        ];
        assert_eq!(EDIT_FIELDS.len(), examples.len());
        for ((op, fields), example) in EDIT_FIELDS.iter().zip(examples) {
            assert_eq!(example["op"].as_str(), Some(*op));
            let parse = |edit| {
                let request = json!({"api_version":1,"edits":[edit]});
                graph_api::parse_request(request.to_string().as_bytes())
            };
            assert!(parse(example.clone()).is_ok(), "{op}");
            assert_eq!(example.as_object().unwrap().len(), fields.split(", ").count() + 1);
            for field in fields.split(", ") {
                let mut missing = example.clone();
                assert!(missing.as_object_mut().unwrap().remove(field).is_some());
                assert!(parse(missing).is_err(), "{op}: {field}");
            }
        }
    }

    #[test]
    fn actual_catalog_and_port_text_are_used_without_widening_policy() {
        let catalog = graph_api::catalog();
        let point = catalog
            .nodes
            .iter()
            .find(|node| node.kind == NodeKind::Point)
            .unwrap();
        assert_eq!(kind_id(point), "point");
        assert!(matches_query(point, "point"));
        assert!(matches_query(point, &point.label.to_lowercase()));
        assert!(!matches_query(point, "存在しない検索語"));
        assert!(catalog.nodes.iter().all(|node| graph_api::permitted(node.kind)));
        assert!(!catalog.nodes.iter().any(|node| node.kind == NodeKind::Script));
        let x = point.inputs.iter().find(|port| port.key == "x").unwrap();
        let summary = port_summary(x);
        assert!(summary.contains("(x)"));
        assert!(summary.contains("数値"));
        assert!(summary.contains("既定値: 0"));
        assert!(summary.contains(x.access));
    }

    fn contains_text(shape: &egui::Shape, expected: &str) -> bool {
        match shape {
            egui::Shape::Text(text) => text.galley.text().contains(expected),
            egui::Shape::Vec(shapes) => {
                shapes.iter().any(|shape| contains_text(shape, expected))
            }
            _ => false,
        }
    }

    #[test]
    fn headless_display_fixture_opens_searches_and_closes() {
        let ctx = egui::Context::default();
        let mut window = CatalogWindow::default();
        let input = |events| egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000., 800.),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input(vec![]), |ctx| window.show(ctx));
        assert!(window.catalog.is_none());
        window.open = true;
        let _ = ctx.run(input(vec![]), |ctx| window.show(ctx));
        let output = ctx.run(input(vec![]), |ctx| window.show(ctx));
        let has = |expected| {
            output
                .shapes
                .iter()
                .any(|shape| contains_text(&shape.shape, expected))
        };
        assert!(has("AI 能力カタログ"));
        assert!(has("読み取り・確認"));
        assert!(has("nodes-cli catalog"));
        window.show_nodes = true;
        window.query = "存在しない検索語".into();
        window.page = usize::MAX;
        let output = ctx.run(input(vec![]), |ctx| window.show(ctx));
        assert_eq!(window.page, 0);
        assert!(output.shapes.iter().any(|shape| {
            contains_text(&shape.shape, "該当するノードがありません")
        }));
        let _ = ctx.run(
            input(vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]),
            |ctx| window.show(ctx),
        );
        assert!(!window.open);
    }
}
