//! Read-only presentation of the existing Graph API v1 catalog and CLI help.
//! This window has no project, evaluator, filesystem or command-dispatch handle.
use eframe::egui;
use nodes::graph_api::{self, Catalog, NodeInfo, PortInfo};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Read,
    Edit,
    Export,
    Nodes,
}

impl Tab {
    const ALL: [Self; 4] = [Self::Read, Self::Edit, Self::Export, Self::Nodes];

    fn label(self) -> &'static str {
        match self {
            Self::Read => "読み取り",
            Self::Edit => "作品編集",
            Self::Export => "形状出力",
            Self::Nodes => "ノード・入力",
        }
    }
}

// Presentation-only descriptions of the existing nodes-cli usage, not a new
// capability registry. The fixture checks every signature against CLI help.
const OPERATIONS: &[(Tab, &str, &str)] = &[
    (
        Tab::Read,
        "catalog",
        "入力不要。許可済みノードと入力仕様を取得。",
    ),
    (
        Tab::Read,
        "validate PROJECT.morph",
        "作品ファイルが必要。構造と制限付きAPIの許可を検査（評価なし）。",
    ),
    (
        Tab::Read,
        "evaluate PROJECT.morph",
        "作品ファイルが必要。制限付きグラフを評価。作品の保存なし。",
    ),
    (
        Tab::Read,
        "diagnose PROJECT.morph",
        "作品ファイルが必要。評価結果、失敗候補、処理時間を取得。",
    ),
    (
        Tab::Read,
        "diff BEFORE.morph AFTER.morph",
        "比較前・比較後の作品ファイルが必要。評価なし。",
    ),
    (
        Tab::Read,
        "diff-content BEFORE.morph AFTER.morph",
        "比較前・比較後の作品ファイルが必要。表示・メタデータを除く比較。",
    ),
    (
        Tab::Edit,
        "build REQUEST.json OUTPUT.morph",
        "編集要求JSON・保存先が必要。評価に成功した作品を保存。",
    ),
    (
        Tab::Edit,
        "apply PROJECT.morph REQUEST.json OUTPUT.morph",
        "元作品・編集要求JSON・保存先が必要。同じ作品への保存も可能。",
    ),
    (
        Tab::Export,
        "export-stl PROJECT.morph OUTPUT.stl",
        "作品・保存先が必要。有効で空でない明示的な出力ノードが必要。Meshのみ。",
    ),
];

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
const SCOPE: &str =
    "閲覧専用：Graph API v1 / nodes-cli の既存契約。MCPの登録・接続・実行権限は保証しません。";

#[derive(Default)]
pub(super) struct CapabilityCatalogWindow {
    pub(super) open: bool,
    tab: Tab,
    query: String,
    page: usize,
    catalog: Option<Catalog>,
}

impl CapabilityCatalogWindow {
    pub(super) fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let mut open = self.open;
        egui::Window::new("AI能力カタログ")
            .open(&mut open)
            .default_width(650.)
            .default_height(520.)
            .vscroll(true)
            .show(ctx, |ui| self.contents(ui));
        self.open = open;
    }

    fn contents(&mut self, ui: &mut egui::Ui) {
        ui.label(SCOPE);
        ui.horizontal_wrapped(|ui| {
            for tab in Tab::ALL {
                ui.selectable_value(&mut self.tab, tab, tab.label());
            }
        });
        ui.separator();
        if self.tab == Tab::Nodes {
            self.nodes(ui);
        } else {
            show_operations(ui, self.tab);
        }
    }

    fn nodes(&mut self, ui: &mut egui::Ui) {
        // Generate once, only on first visit, from the same API as nodes-cli.
        let catalog = self.catalog.get_or_insert_with(graph_api::catalog);
        ui.label(format!(
            "API v{} / 許可リスト掲載ノード {} 件",
            catalog.api_version,
            catalog.nodes.len()
        ));
        ui.label("掲載は許可リストの情報です。追加・評価の成功を保証しません。");
        ui.label("既定値なしは必須入力の断定ではありません。");
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("検索: ノード名・ID・分類・説明")
                    .char_limit(160),
            )
            .changed()
        {
            self.page = 0;
        }
        let query = self.query.trim().to_lowercase();
        let matches: Vec<_> = catalog
            .nodes
            .iter()
            .filter_map(|node| {
                let id = node_id(node);
                node_matches(node, &id, &query).then_some((node, id))
            })
            .collect();
        let pages = matches.len().div_ceil(PAGE_SIZE).max(1);
        self.page = self.page.min(pages - 1);
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} 件 / {}/{}",
                matches.len(),
                self.page + 1,
                pages
            ));
            if ui
                .add_enabled(self.page > 0, egui::Button::new("前へ"))
                .clicked()
            {
                self.page -= 1;
            }
            if ui
                .add_enabled(self.page + 1 < pages, egui::Button::new("次へ"))
                .clicked()
            {
                self.page += 1;
            }
        });
        if matches.is_empty() {
            ui.label("一致するノードがありません。");
        }
        for (node, id) in matches.iter().skip(self.page * PAGE_SIZE).take(PAGE_SIZE) {
            ui.push_id(id.as_str(), |ui| {
                ui.collapsing(format!("{} [{}]", node.label, id), |ui| {
                    show_node(ui, node);
                });
            });
        }
    }
}

fn node_id(node: &NodeInfo) -> String {
    match serde_json::to_value(node.kind) {
        Ok(serde_json::Value::String(id)) => id,
        _ => format!("{:?}", node.kind),
    }
}

fn node_matches(node: &NodeInfo, id: &str, query: &str) -> bool {
    [node.label, node.category, node.description, id]
        .iter()
        .any(|text| text.to_lowercase().contains(query))
}

fn show_operations(ui: &mut egui::Ui, tab: Tab) {
    ui.heading(tab.label());
    for (_, usage, description) in OPERATIONS.iter().filter(|row| row.0 == tab) {
        ui.monospace(format!("nodes-cli {usage}"));
        ui.label(*description);
        ui.separator();
    }
    match tab {
        Tab::Read => {
            ui.label("evaluate / diagnose: 任意の --timeout-ms MILLISECONDS");
        }
        Tab::Edit => {
            ui.label("build / apply: 任意の --timeout-ms MILLISECONDS");
            ui.label(format!(
                "要求JSON: api_version = {}, edits = 配列",
                graph_api::API_VERSION
            ));
            ui.label("各編集の op と必要キー（位置は [x, y]、値は数値）:");
            for (op, fields) in EDIT_FIELDS {
                ui.monospace(format!("{op}: {fields}"));
            }
            ui.label("許可対象・接続型・値域などは実行時に検証されます。");
        }
        Tab::Export => {
            ui.label("任意の --timeout-ms MILLISECONDS（評価のみ）");
            ui.label("このAI/CLI出力契約はSTLのみ。GUIの別形式や未統合CAD操作は対象外。");
        }
        Tab::Nodes => {}
    }
}

fn input_text(port: &PortInfo) -> String {
    let value = match port.default {
        Some(default) => format!(
            "既定値: {default} / 範囲: {} ～ {} / {}",
            port.min,
            port.max,
            if port.integer { "整数" } else { "数値" }
        ),
        None => "既定値なし".to_owned(),
    };
    format!(
        "{} [{}] / 型: {} / アクセス: {} / {}",
        port.label,
        port.key,
        port.kind.label(),
        port.access,
        value
    )
}

fn show_node(ui: &mut egui::Ui, node: &NodeInfo) {
    ui.label(node.description);
    ui.label(format!("分類: {}", node.category));
    ui.label(format!("出力型: {}", node.output.label()));
    ui.label(format!("入力 {} 件", node.inputs.len()));
    for port in &node.inputs {
        ui.label(input_text(port));
        if !port.access_description.is_empty() {
            ui.label(port.access_description);
        }
    }
    ui.label(format!("枝照合: {}", node.default_branch_matching));
    ui.label(if node.item_matching_configurable {
        "項目照合の設定可"
    } else {
        "項目照合の設定不可"
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::NodeKind;

    fn rendered(draw: impl FnMut(&mut egui::Ui)) -> Vec<String> {
        fn collect(shape: &egui::Shape, texts: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => texts.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, texts);
                    }
                }
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        let mut draw = draw;
        let frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400., 1200.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| draw(ui));
            },
        );
        let mut texts = Vec::new();
        for shape in frame.shapes {
            collect(&shape.shape, &mut texts);
        }
        texts
    }

    #[test]
    fn operation_display_fixture_matches_cli_help() {
        let cli = include_str!("../bin/nodes-cli.rs");
        for tab in [Tab::Read, Tab::Edit, Tab::Export] {
            let mut window = CapabilityCatalogWindow {
                tab,
                ..Default::default()
            };
            let texts = rendered(|ui| window.contents(ui));
            assert!(texts.iter().any(|text| text == SCOPE));
            assert!(window.catalog.is_none());
            for (_, usage, description) in OPERATIONS.iter().filter(|row| row.0 == tab) {
                let signature = format!("nodes-cli {usage}");
                assert!(cli.lines().any(|line| line.trim() == signature.as_str()));
                assert!(texts.contains(&signature));
                assert!(texts.iter().any(|text| text.as_str() == *description));
            }
            for (_, usage, _) in OPERATIONS.iter().filter(|row| row.0 != tab) {
                assert!(!texts.contains(&format!("nodes-cli {usage}")));
            }
            if tab == Tab::Export {
                let commands: Vec<_> = texts
                    .iter()
                    .filter(|text| text.starts_with("nodes-cli "))
                    .map(String::as_str)
                    .collect();
                assert_eq!(commands, ["nodes-cli export-stl PROJECT.morph OUTPUT.stl"]);
            }
        }
    }

    #[test]
    fn edit_fields_fixture_matches_existing_request_parser() {
        let edits = [
            serde_json::json!({"op":"add","alias":"n","kind":NodeKind::Number,"position":[0,0]}),
            serde_json::json!({"op":"connect","from":"n","to":"m","input":"a"}),
            serde_json::json!({"op":"set","node":"n","input":"value","value":1}),
            serde_json::json!({"op":"disconnect","to":"m","input":"a"}),
            serde_json::json!({"op":"reset","node":"n","input":"value"}),
            serde_json::json!({"op":"move","node":"n","position":[1,2]}),
            serde_json::json!({"op":"remove","node":"n"}),
        ];
        let texts = rendered(|ui| show_operations(ui, Tab::Edit));
        assert_eq!(edits.len(), EDIT_FIELDS.len());
        for (edit, (op, fields)) in edits.iter().zip(EDIT_FIELDS) {
            let request = serde_json::json!({
                "api_version":graph_api::API_VERSION,
                "edits":[edit]
            });
            assert!(graph_api::parse_request(&serde_json::to_vec(&request).unwrap()).is_ok());
            assert_eq!(edit["op"].as_str(), Some(*op));
            let actual = edit.as_object().unwrap();
            assert_eq!(actual.len(), fields.split(", ").count() + 1);
            for field in fields.split(", ") {
                assert!(actual.contains_key(field));
            }
            assert!(texts.contains(&format!("{op}: {fields}")));
        }
    }

    #[test]
    fn node_display_uses_real_catalog_and_search() {
        let catalog = graph_api::catalog();
        assert_eq!(catalog.api_version, graph_api::API_VERSION);
        assert!(
            catalog
                .nodes
                .iter()
                .all(|node| graph_api::permitted(node.kind))
        );
        let node = catalog
            .nodes
            .iter()
            .find(|node| node.kind == NodeKind::Point)
            .unwrap();
        let id = node_id(node);
        assert!(node_matches(node, &id, &id.to_lowercase()));
        assert!(node_matches(node, &id, &node.label.to_lowercase()));
        assert!(!node_matches(node, &id, "never-matches-123456"));
        assert!(!node.inputs.is_empty());
        let texts = rendered(|ui| show_node(ui, node));
        for input in &node.inputs {
            assert!(texts.contains(&input_text(input)));
        }
        assert!(texts.contains(&format!("出力型: {}", node.output.label())));
    }

    #[test]
    fn window_is_lazy_and_empty_search_is_visible() {
        let mut window = CapabilityCatalogWindow::default();
        window.show(&egui::Context::default());
        assert!(window.catalog.is_none());
        window.tab = Tab::Nodes;
        window.query = "no-such-node-123456".to_owned();
        window.page = usize::MAX;
        let texts = rendered(|ui| window.contents(ui));
        assert!(texts.iter().any(|text| text == SCOPE));
        assert!(
            texts
                .iter()
                .any(|text| text == "一致するノードがありません。")
        );
        assert_eq!(window.page, 0);
        assert!(window.catalog.is_some());
    }
}
