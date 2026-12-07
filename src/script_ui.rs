//! egui pieces for the script node editor and for cluster parts (kept out of app.rs).
use crate::theme;
use eframe::egui::{self, RichText};
use nodes::{
    cluster,
    model::{Graph, NodeId, NodeKind},
    script,
};

pub enum PartAction {
    Add(u64),
    /// Places a repetition node (反復ノード) of the definition.
    AddLoop(u64),
    Export(u64),
    Import,
}

const HELP: &str = "入力 a〜d は数値、g はつないだ形状です（複数あるときはリスト）。最後に書いた値が出力になります。\n\
数学: sin cos tan sqrt abs pow min max floor ceil round radians pi() clamp lerp linspace(始め,終わり,個数)\n\
点: point(x,y,z)   メッシュ: mesh_box(幅,奥行,高さ)  mesh_cylinder(半径,高さ,分割)  mesh_move(m,x,y,z)  mesh_rotate(m,度)  mesh_scale(m,倍率)  mesh_merge(m1,m2) または mesh_merge(リスト)\n\
出力できるのは 数値・数値のリスト・点・メッシュ です。ファイルやネットは使えず、実行は 20万回・2秒までです。";

/// Multi-line editor for a Script node. Edits are applied with the button or when the
/// field loses focus, so each keystroke does not create an undo step or a recompute.
pub fn script_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) {
    let Some(node) = graph.node_mut(id) else {
        return;
    };
    ui.add_space(6.);
    ui.label(RichText::new("スクリプト").strong());
    ui.label(theme::small(HELP));
    let key = egui::Id::new(("script_buffer", id));
    let (mut buffer, mut base): (String, String) = ui
        .data_mut(|d| d.get_temp::<(String, String)>(key))
        .unwrap_or_else(|| (node.script.clone(), node.script.clone()));
    if base != node.script {
        // Changed from outside (undo/redo, example button): drop the unsaved buffer.
        buffer = node.script.clone();
        base = node.script.clone();
    }
    let response = ui.add(
        egui::TextEdit::multiline(&mut buffer)
            .code_editor()
            // One extra scalar lets an overlong ASCII paste stay visibly invalid, rather
            // than silently becoming an executable prefix. UTF-8 bytes are checked below.
            .char_limit(script::MAX_SCRIPT_BYTES + 1)
            .desired_rows(12)
            .desired_width(f32::INFINITY)
            .hint_text("例: a * 2"),
    );
    let mut apply = response.lost_focus();
    ui.horizontal(|ui| {
        if ui
            .button("適用")
            .on_hover_text("スクリプトを実行します")
            .clicked()
        {
            apply = true;
        }
        if ui.button("例1: らせん階段").clicked() {
            buffer = script::EXAMPLE_STAIRS.to_string();
            apply = true;
        }
        if ui.button("例2: 波の数列").clicked() {
            buffer = script::EXAMPLE_WAVE.to_string();
            apply = true;
        }
    });
    ui.label(theme::small(format!(
        "{} / {} バイト{}",
        buffer.len(),
        script::MAX_SCRIPT_BYTES,
        if buffer != base {
            "（未適用）"
        } else {
            ""
        }
    )));
    if buffer.len() > script::MAX_SCRIPT_BYTES {
        ui.colored_label(
            theme::error(),
            "長すぎるため適用していません。以前のスクリプトを保持しています。",
        );
    } else if apply && buffer != node.script {
        node.script = buffer.clone();
        base = buffer.clone();
    }
    ui.data_mut(|d| d.insert_temp(key, (buffer, base)));
}

/// One-line formula editor for the 式 node. Applied on Enter, focus loss or the button.
pub fn expression_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) {
    let Some(node) = graph.node_mut(id) else {
        return;
    };
    ui.add_space(6.);
    ui.label(RichText::new("式").strong());
    if node.kind == nodes::model::NodeKind::ImplicitFormula {
        ui.label(theme::small(
            "x・y・z は空間座標（mm）、w は入力の数値です。負の領域が内部、0 が境界です。",
        ));
    } else {
        ui.label(theme::small("x・y・z・w は左の入力です。"));
    }
    ui.label(theme::small(
        "例: sin(x) * 10 + y、(x - 5) ^ 2、max(x, y)。\n\
         関数: sin cos tan asin acos atan atan2 sinh cosh tanh sqrt cbrt abs hypot \
         min max floor ceil round ln log2 log10 log1p exp expm1。定数: pi e。角度はラジアンです。\n\
         clamp(x,lo,hi)・lerp(a,b,t)・smoothstep(x,lo,hi) で形状の変化を制御できます。",
    ));
    let key = egui::Id::new(("expression_buffer", id));
    let (mut buffer, mut base): (String, String) = ui
        .data_mut(|d| d.get_temp::<(String, String)>(key))
        .unwrap_or_else(|| (node.script.clone(), node.script.clone()));
    if base != node.script {
        buffer = node.script.clone();
        base = node.script.clone();
    }
    let mut apply = false;
    ui.horizontal(|ui| {
        let response = ui.add(
            egui::TextEdit::singleline(&mut buffer)
                .code_editor()
                .desired_width(220.)
                .char_limit(nodes::expr::MAX_EXPR_LEN)
                .hint_text(if node.kind == nodes::model::NodeKind::ImplicitFormula {
                    nodes::implicit::DEFAULT_FORMULA
                } else {
                    nodes::expr::DEFAULT_EXPRESSION
                }),
        );
        apply = response.lost_focus();
        if ui.button("適用").clicked() {
            apply = true;
        }
    });
    if let Err(e) = nodes::expr::parse(&buffer) {
        ui.label(RichText::new(e).size(11.).color(theme::ERROR));
    }
    if apply && buffer != node.script {
        node.script = buffer.clone();
        base = buffer.clone();
    }
    ui.data_mut(|d| d.insert_temp(key, (buffer, base)));
}

/// Cluster node details. Returns an action for the app to carry out.
pub fn cluster_panel(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) -> Option<PartAction> {
    let def_id = graph.node(id)?.cluster?;
    if graph.node(id)?.kind == NodeKind::ClusterLoop
        && let Some(node) = graph.node_mut(id)
    {
        ui.add_space(6.);
        let count = node
            .params
            .entry(cluster::LOOP_COUNT_KEY.into())
            .or_insert(cluster::LOOP_DEFAULT_COUNT);
        ui.horizontal(|ui| {
            ui.label("回数");
            ui.add(
                egui::DragValue::new(&mut *count)
                    .range(1.0..=cluster::MAX_LOOP_COUNT as f64)
                    .speed(1.0),
            );
        });
        *count = count.round().clamp(1.0, cluster::MAX_LOOP_COUNT as f64);
    }
    let def = graph.clusters.iter_mut().find(|d| d.id == def_id)?;
    ui.add_space(6.);
    ui.label(RichText::new("部品（まとめノード）").strong());
    ui.horizontal(|ui| {
        ui.label("部品名");
        ui.text_edit_singleline(&mut def.name);
    });
    if def.name.len() > 200 {
        def.name = def.name.chars().take(60).collect();
    }
    ui.label(theme::small(format!(
        "内部ノード {} 個 / 公開する入力 {} 個（最大 {}）",
        def.graph.nodes.len(),
        def.inputs.len(),
        cluster::MAX_CLUSTER_INPUTS
    )));
    ui.collapsing("公開入力の接続先", |ui| {
        for (index, port) in def.inputs.iter().enumerate() {
            ui.label(format!("入力 {}: {}", index + 1, port.label));
            for (target, key) in port.targets() {
                let name = def
                    .graph
                    .node(target)
                    .map_or("不明", |node| node.name.as_str());
                ui.label(theme::small(format!("  {name} (ID {target}) / {key}")));
            }
        }
    });
    let mut action = None;
    if ui
        .button("部品として書き出す（.morphpart）")
        .on_hover_text("ほかの作品でも読み込んで使えます")
        .clicked()
    {
        action = Some(PartAction::Export(def_id));
    }
    action
}

/// Library section listing the work's parts. Returns what the user asked for.
pub fn library_parts(ui: &mut egui::Ui, graph: &Graph) -> Option<PartAction> {
    let mut action = None;
    ui.add_space(8.);
    ui.label(theme::small("部品（まとめノード）"));
    if graph.clusters.is_empty() {
        ui.label(theme::small("ノードを複数選び「まとめる」で作れます。"));
    }
    for def in &graph.clusters {
        // Long part names must not push Export outside the scrollable sidebar.
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(egui::Button::new(format!("＋ {}", def.name)).truncate())
                .on_hover_text(format!("この部品を置く\n{}", def.name))
                .clicked()
            {
                action = Some(PartAction::Add(def.id));
            }
            if ui
                .small_button("反復")
                .on_hover_text("同じ部品を回数ぶん くり返す反復ノードとして置く")
                .clicked()
            {
                action = Some(PartAction::AddLoop(def.id));
            }
            if ui.small_button("書き出し").clicked() {
                action = Some(PartAction::Export(def.id));
            }
        });
    }
    if ui.small_button("部品を読み込む…").clicked() {
        action = Some(PartAction::Import);
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::NodeKind;

    fn part_library_click(width: f32, name: &str, action_text: &str) {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let part = cluster::group_nodes(&mut graph, &[source], name).unwrap();
        let id = graph.node(part).unwrap().cluster.unwrap();
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        let frame = |events| {
            let mut action = None;
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 450.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::left("parts_test")
                        .exact_width(width)
                        .resizable(false)
                        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(9, 10)))
                        .show(ctx, |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| action = library_parts(ui, &graph));
                        });
                    egui::CentralPanel::default().show(ctx, |_| {});
                },
            );
            (out, action)
        };
        frame(vec![]);
        let (rendered, _) = frame(vec![]);
        fn button_location(shape: &egui::Shape, label: &str) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect()),
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| button_location(s, label)),
                _ => None,
            }
        }
        let side = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 450.));
        let location = rendered
            .shapes
            .iter()
            .find_map(|s| {
                let bounds = button_location(&s.shape, action_text)?;
                let clip = s.clip_rect.intersect(side);
                clip.contains_rect(bounds).then_some(bounds.center())
            })
            .unwrap_or_else(|| panic!("{action_text:?} outside the {width}-point part library"));
        frame(vec![egui::Event::PointerMoved(location)]);
        let button = |pressed| egui::Event::PointerButton {
            pos: location,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![button(true)]);
        let (_, action) = frame(vec![button(false)]);
        match (action_text, action) {
            ("書き出し", Some(PartAction::Export(clicked))) => assert_eq!(clicked, id),
            (_, Some(PartAction::Add(clicked))) if action_text.starts_with("＋ ") => {
                assert_eq!(clicked, id);
            }
            _ => panic!("{action_text:?} did not activate the intended part"),
        }
    }

    #[test]
    fn library_export_stays_visible_at_minimum_sidebar_width() {
        let long = "形状を繰り返す部品".repeat(5);
        part_library_click(140., &long, "書き出し");
    }

    #[test]
    fn library_export_stays_visible_at_default_sidebar_width() {
        let long = "形状を繰り返す部品".repeat(5);
        part_library_click(205., &long, "書き出し");
    }

    #[test]
    fn library_truncated_name_still_places_the_right_part() {
        let long = "形状を繰り返す部品".repeat(5);
        part_library_click(205., &long, &format!("＋ {long}"));
    }

    #[test]
    fn library_add_still_works_for_short_part_names() {
        part_library_click(140., "曲面", "＋ 曲面");
    }
}
