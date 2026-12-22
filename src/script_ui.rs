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

/// Names are taken from the parsed tree, not guessed from the source text.
fn expression_variables(expression: &nodes::expr::Expr) -> String {
    use nodes::expr::Expr;

    fn collect(expression: &Expr, used: &mut [bool; 4]) {
        match expression {
            Expr::Num(_) => {}
            Expr::Var(index) => used[*index] = true,
            Expr::Neg(inner) => collect(inner, used),
            Expr::Bin(_, left, right) => {
                collect(left, used);
                collect(right, used);
            }
            Expr::Call(_, args) => {
                for arg in args {
                    collect(arg, used);
                }
            }
        }
    }

    let mut used = [false; 4];
    collect(expression, &mut used);
    let names: Vec<_> = ["x", "y", "z", "w"]
        .into_iter()
        .zip(used)
        .filter_map(|(name, used)| used.then_some(name))
        .collect();
    if names.is_empty() {
        "なし".into()
    } else {
        names.join(", ")
    }
}

/// Edit an Expression draft without changing the graph until explicit confirmation.
/// A changed document revision or externally changed formula invalidates the draft.
pub fn expression_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId, revision: u64) {
    use nodes::{expr, model::NodeKind};

    if graph
        .node(id)
        .is_some_and(|node| node.kind == NodeKind::ImplicitFormula)
    {
        implicit_formula_editor(ui, graph, id);
        return;
    }
    let Some(node) = graph
        .node_mut(id)
        .filter(|node| node.kind == NodeKind::Expression)
    else {
        return;
    };
    ui.add_space(6.);
    ui.label(RichText::new("式").strong());
    ui.label(theme::small(
        "x・y・z・w は左の入力です。値は評価時に決まります。",
    ));
    ui.collapsing("使える構文", |ui| {
        ui.label(theme::small(
            "例: sin(x) * 10 + y、(x - 5) ^ 2、max(x, y)\n\
             演算子: + - * / % ^、かっこ。定数: pi e。角度はラジアンです。\n\
             1引数: sin cos tan asin acos atan sinh cosh tanh sqrt cbrt abs \
             floor ceil round ln log2 log10 log1p exp expm1\n\
             2引数: atan2(y,x) hypot(x,y) min(x,y) max(x,y)\n\
             3引数: clamp(x,lo,hi) lerp(a,b,t) smoothstep(x,lo,hi)\n\
             a,b,t,lo,hi は引数の説明です。式の変数は x,y,z,w のみです。",
        ));
    });
    let key = egui::Id::new(("expression_draft", id));
    let field_id = key.with("field");
    let mut buffer = ui
        .data(|d| d.get_temp::<(u64, String, String)>(key))
        .filter(|(saved_revision, base, _)| *saved_revision == revision && base == &node.script)
        .map(|(_, _, draft)| draft)
        .unwrap_or_else(|| node.script.clone());
    // egui clears focus at the beginning of a frame containing Escape.
    let (focused, previously_focused) = ui.memory(|memory| {
        (
            memory.has_focus(field_id),
            memory.had_focus_last_frame(field_id),
        )
    });
    let (enter, escape) = ui.input(|input| {
        (
            input.key_pressed(egui::Key::Enter),
            input.key_pressed(egui::Key::Escape),
        )
    });
    ui.add(
        egui::TextEdit::singleline(&mut buffer)
            .id(field_id)
            .code_editor()
            .desired_width(ui.available_width())
            // Keep an extra scalar so a paste cannot become a valid truncated prefix.
            .char_limit(expr::MAX_EXPR_LEN + 1)
            .hint_text(expr::DEFAULT_EXPRESSION),
    );
    let mut parsed = expr::parse(&buffer);
    let dirty = buffer != node.script;
    let mut apply = focused && enter;
    let mut cancel = (focused || previously_focused) && escape;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(dirty && parsed.is_ok(), egui::Button::new("適用"))
            .on_hover_text("式を確定します（Enter）")
            .clicked()
        {
            apply = true;
        }
        if ui
            .add_enabled(dirty, egui::Button::new("取消"))
            .on_hover_text("確定済みの式に戻します（Esc）")
            .clicked()
        {
            cancel = true;
        }
    });
    if cancel {
        buffer.clone_from(&node.script);
        parsed = expr::parse(&buffer);
        ui.memory_mut(|memory| memory.surrender_focus(field_id));
    } else if apply && dirty && parsed.is_ok() {
        node.script.clone_from(&buffer);
        ui.memory_mut(|memory| memory.surrender_focus(field_id));
    }
    match parsed {
        Ok(expression) => {
            ui.label(theme::small(format!(
                "使用変数: {}",
                expression_variables(&expression)
            )));
            ui.label(theme::small("構文は正常です（計算結果は評価時に確認）。"));
        }
        Err(error) => {
            ui.label(theme::small("使用変数: 構文エラーのため未確定"));
            ui.colored_label(theme::error(), format!("構文エラー: {error}"));
        }
    }
    ui.label(theme::small(if buffer == node.script {
        "確定済み"
    } else {
        "未確定（適用または Enter で確定、取消または Esc で戻す）"
    }));
    ui.data_mut(|d| d.insert_temp(key, (revision, node.script.clone(), buffer)));
}

/// Keep the pre-existing implicit formula editor behavior separate.
fn implicit_formula_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) {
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
                // Keep one over-limit character so a long paste cannot become
                // a different, silently applied, syntactically valid formula.
                .char_limit(nodes::expr::MAX_EXPR_LEN + 1)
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
    let oversized = buffer.chars().count() > nodes::expr::MAX_EXPR_LEN;
    if let Err(e) = nodes::expr::parse(&buffer) {
        ui.label(RichText::new(e).size(11.).color(theme::ERROR));
    }
    if apply && !oversized && buffer != node.script {
        node.script = buffer.clone();
        base = buffer.clone();
    }
    ui.data_mut(|d| d.insert_temp(key, (buffer, base)));
}

const PART_NAME_TOO_LONG: &str = "部品名は512バイト以内です。変更前の名前を保持しました。";
const PART_NAME_NUL: &str =
    "部品名に使用できない文字が含まれています。変更前の名前を保持しました。";

fn part_name_error(name: &str) -> Option<&'static str> {
    if !cluster::valid_def_name(name) {
        if name.contains('\0') {
            Some(PART_NAME_NUL)
        } else {
            Some(PART_NAME_TOO_LONG)
        }
    } else {
        None
    }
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
    let field = ui.make_persistent_id(("part_definition_name", id, def_id));
    let name_error = field.with("invalid");
    ui.horizontal(|ui| {
        ui.label("部品名");
        // Separate native preedit state by the inspected Part, not the row
        // position or its (possibly identical) committed name.
        let (response, committed) = crate::app::edit_part_name(ui, field, &def.name);
        if let Some(text) = committed {
            // Validate before storing so an invalid name never reaches export or
            // persistence; the committed old name stays visible.
            if let Some(message) = part_name_error(&text) {
                ui.data_mut(|data| data.insert_temp(name_error, message.to_owned()));
            } else {
                def.name = text;
                ui.data_mut(|data| data.remove::<String>(name_error));
            }
        } else if !response.has_focus() {
            ui.data_mut(|data| data.remove::<String>(name_error));
        }
        #[cfg(test)]
        ui.data_mut(|data| {
            data.insert_temp(
                egui::Id::new("part-name-ime-test-response"),
                (def_id, response.id, response.interact_rect),
            );
        });
    });
    if let Some(message) = ui.data(|data| data.get_temp::<String>(name_error)) {
        ui.colored_label(theme::error(), message);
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

    #[test]
    fn part_name_preedit_is_not_exported_or_inherited_by_same_name_definition() {
        use egui::{Event, ImeEvent, Key, Modifiers, PointerButton, Shape};

        fn visible_text(frame: &egui::FullOutput, bounds: egui::Rect, needle: &str) -> bool {
            fn paint(shape: &Shape, clip: egui::Rect, bounds: egui::Rect, needle: &str) -> bool {
                match shape {
                    Shape::Text(text) => {
                        text.galley.text().contains(needle)
                            && bounds
                                .intersect(clip)
                                .intersect(text.visual_bounding_rect())
                                .is_positive()
                    }
                    Shape::Vec(shapes) => shapes.iter().any(|s| paint(s, clip, bounds, needle)),
                    _ => false,
                }
            }
            frame
                .shapes
                .iter()
                .any(|s| paint(&s.shape, s.clip_rect, bounds, needle))
        }
        fn actual_export_name(graph: &Graph, def: u64) -> String {
            let bytes = cluster::export_part(graph, def).expect("actual .morphpart exporter");
            let file = cluster::parse_part(bytes.as_bytes()).expect("actual .morphpart reader");
            assert_eq!(file.root, def);
            file.clusters
                .into_iter()
                .find(|part| part.id == def)
                .expect("root definition in real export")
                .name
        }
        let name = "部品原稿";
        let abandoned = "みかくてい";
        let mut graph = Graph::default();
        let a_seed = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let a = cluster::group_nodes(&mut graph, &[a_seed], name).unwrap();
        let b_seed = graph.add(NodeKind::Number, [420., 0.]).unwrap();
        let b = cluster::group_nodes(&mut graph, &[b_seed], name).unwrap();
        let a_def = graph.node(a).unwrap().cluster.unwrap();
        let b_def = graph.node(b).unwrap().cluster.unwrap();
        assert_ne!(a, b);
        assert_ne!(a_def, b_def);
        let before = graph.clone();
        assert_eq!(actual_export_name(&graph, a_def), name);
        assert_eq!(actual_export_name(&graph, b_def), name);

        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        let frame = |graph: &mut Graph, active: &mut NodeId, events| {
            let mut b_button = None;
            let out = ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 450.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            if ui.button("A を選択").clicked() {
                                *active = a;
                            }
                            let choose_b = ui.button("B を選択");
                            b_button = Some((choose_b.rect, choose_b.interact_rect));
                            if choose_b.clicked() {
                                *active = b;
                            }
                        });
                        assert!(cluster_panel(ui, graph, *active).is_none());
                    });
                },
            );
            (out, b_button.expect("test harness Part selector rendered"))
        };
        let field = || {
            ctx.data(|d| {
                d.get_temp::<(u64, egui::Id, egui::Rect)>(egui::Id::new(
                    "part-name-ime-test-response",
                ))
            })
            .expect("actual Part name response")
        };
        let key = |key, pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let focus_real_title = |graph: &mut Graph, active: &mut NodeId, def| {
            let (seen, id, clip) = field();
            assert_eq!(seen, def);
            assert!(clip.is_positive());
            for _ in 0..20 {
                if ctx.memory(|m| m.has_focus(id)) {
                    break;
                }
                frame(graph, active, vec![key(Key::Tab, true)]);
                frame(graph, active, vec![key(Key::Tab, false)]);
            }
            assert!(
                ctx.memory(|m| m.has_focus(id)),
                "unqualified fixture: physical Tab did not focus the real Part name"
            );
            frame(graph, active, vec![key(Key::End, true)]);
            frame(graph, active, vec![key(Key::End, false)]);
            id
        };

        let mut active = a;
        frame(&mut graph, &mut active, vec![]);
        let (ready, _) = frame(&mut graph, &mut active, vec![]);
        assert!(visible_text(&ready, egui::Rect::EVERYTHING, "部品名"));
        let a_id = focus_real_title(&mut graph, &mut active, a_def);
        let (draft, (b_rect, b_clip)) = frame(
            &mut graph,
            &mut active,
            vec![
                Event::Ime(ImeEvent::Enabled),
                Event::Ime(ImeEvent::Preedit(abandoned.into())),
            ],
        );
        let (draft_def, draft_id, draft_clip) = field();
        assert_eq!((draft_def, draft_id), (a_def, a_id));
        assert!(ctx.memory(|m| m.has_focus(a_id)));
        assert!(
            visible_text(&draft, draft_clip, abandoned),
            "unqualified fixture: actual Part name field did not paint short Japanese preedit"
        );
        let exported = actual_export_name(&graph, a_def);
        assert_eq!(
            exported, name,
            "unconfirmed Japanese preedit reached exported Part definition name"
        );
        assert_eq!(graph, before);
        assert_eq!(actual_export_name(&graph, b_def), name);

        // Physically switch to a distinct definition whose committed name is identical.
        // No synthetic Disabled/Commit is sent for A.
        let select_b_at = b_rect.center();
        assert!(b_clip.contains(select_b_at));
        frame(
            &mut graph,
            &mut active,
            vec![Event::PointerMoved(select_b_at)],
        );
        for pressed in [true, false] {
            frame(
                &mut graph,
                &mut active,
                vec![Event::PointerButton {
                    pos: select_b_at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        let (switched, _) = frame(&mut graph, &mut active, vec![]);
        assert_eq!(
            active, b,
            "unqualified fixture: actual B selector did not switch"
        );
        let (selected_def, _, selected_clip) = field();
        assert_eq!(selected_def, b_def);
        assert!(!visible_text(&switched, selected_clip, abandoned));
        assert_eq!(graph, before);
        assert_eq!(actual_export_name(&graph, a_def), name);

        let b_id = focus_real_title(&mut graph, &mut active, b_def);
        let (b_draft, _) = frame(
            &mut graph,
            &mut active,
            vec![
                Event::Ime(ImeEvent::Enabled),
                Event::Ime(ImeEvent::Preedit("かくてい".into())),
            ],
        );
        let (new_def, new_id, new_clip) = field();
        assert_eq!((new_def, new_id), (b_def, b_id));
        assert!(ctx.memory(|m| m.has_focus(b_id)));
        assert!(visible_text(&b_draft, new_clip, "かくてい"));
        assert!(!visible_text(&b_draft, new_clip, abandoned));
        assert_eq!(actual_export_name(&graph, b_def), name);
        frame(
            &mut graph,
            &mut active,
            vec![Event::Ime(ImeEvent::Commit("確定".into()))],
        );
        frame(
            &mut graph,
            &mut active,
            vec![Event::Ime(ImeEvent::Disabled)],
        );
        let mut expected = before;
        expected
            .clusters
            .iter_mut()
            .find(|p| p.id == b_def)
            .unwrap()
            .name = "部品原稿確定".into();
        assert_eq!(graph, expected);
        assert_eq!(actual_export_name(&graph, a_def), name);
        assert_eq!(actual_export_name(&graph, b_def), "部品原稿確定");
    }

    fn key_event(key: egui::Key, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn painted_text(frame: &egui::FullOutput, needle: &str) -> bool {
        fn visit(shape: &egui::Shape, needle: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => text.galley.text().contains(needle),
                egui::Shape::Vec(shapes) => shapes.iter().any(|shape| visit(shape, needle)),
                _ => false,
            }
        }
        frame.shapes.iter().any(|shape| visit(&shape.shape, needle))
    }

    fn exported_part_name(graph: &Graph, def: u64) -> String {
        let bytes = cluster::export_part(graph, def).expect("actual .morphpart exporter");
        let file = cluster::parse_part(bytes.as_bytes()).expect("actual .morphpart reader");
        assert_eq!(file.root, def);
        file.clusters
            .into_iter()
            .find(|part| part.id == def)
            .expect("root definition in real export")
            .name
    }

    struct PartNameEditor {
        ctx: egui::Context,
        graph: Graph,
        active: NodeId,
        def_id: u64,
    }

    impl PartNameEditor {
        fn new(name: &str) -> Self {
            let mut graph = Graph::default();
            let seed = graph.add(NodeKind::Number, [0., 0.]).unwrap();
            let active = cluster::group_nodes(&mut graph, &[seed], "部品").unwrap();
            let def_id = graph.node(active).unwrap().cluster.unwrap();
            graph
                .clusters
                .iter_mut()
                .find(|def| def.id == def_id)
                .unwrap()
                .name = name.to_owned();
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            Self {
                ctx,
                graph,
                active,
                def_id,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let Self {
                ctx, graph, active, ..
            } = self;
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 450.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(cluster_panel(ui, graph, *active).is_none());
                    });
                },
            )
        }

        fn response(&self) -> (u64, egui::Id, egui::Rect) {
            self.ctx
                .data(|data| {
                    data.get_temp::<(u64, egui::Id, egui::Rect)>(egui::Id::new(
                        "part-name-ime-test-response",
                    ))
                })
                .expect("actual Part name response")
        }

        fn focus(&mut self) -> egui::Id {
            self.frame(vec![]);
            self.frame(vec![]);
            let (seen, id, clip) = self.response();
            assert_eq!(seen, self.def_id);
            assert!(clip.is_positive());
            for _ in 0..20 {
                if self.ctx.memory(|memory| memory.has_focus(id)) {
                    self.frame(vec![key_event(egui::Key::End, true)]);
                    self.frame(vec![key_event(egui::Key::End, false)]);
                    return id;
                }
                self.frame(vec![key_event(egui::Key::Tab, true)]);
                self.frame(vec![key_event(egui::Key::Tab, false)]);
            }
            panic!("physical Tab did not focus the real Part name");
        }

        fn replace(&mut self, text: &str) -> egui::FullOutput {
            self.frame(vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: Some(egui::Key::A),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Paste(text.into()),
            ])
        }

        fn name(&self) -> &str {
            self.graph
                .clusters
                .iter()
                .find(|def| def.id == self.def_id)
                .expect("Part definition")
                .name
                .as_str()
        }

        fn export_name(&self) -> String {
            exported_part_name(&self.graph, self.def_id)
        }
    }

    #[test]
    fn existing_long_part_name_is_not_truncated_when_panel_renders() {
        let name = format!("{}ab", "部".repeat(70)); // 212 bytes, 72 chars.
        assert!(name.len() > 200);
        assert!(name.chars().count() > 60);
        let mut editor = PartNameEditor::new(&name);
        editor.frame(vec![]);
        editor.frame(vec![]);
        assert_eq!(editor.name(), name);
        assert_eq!(editor.export_name(), name);
        assert!(editor.graph.validate().is_ok());
    }

    #[test]
    fn valid_long_part_names_are_preserved_fully_through_512_byte_boundary() {
        let old = "元の部品";
        let mut editor = PartNameEditor::new(old);
        editor.focus();

        let ascii_201 = "A".repeat(201);
        editor.replace(&ascii_201);
        assert_eq!(editor.name(), ascii_201);
        assert_eq!(editor.export_name(), ascii_201);
        assert!(editor.graph.validate().is_ok());

        // Multi-byte Japanese name at 201 UTF-8 bytes and >60 characters.
        let japanese_201 = "部".repeat(67);
        assert_eq!(japanese_201.len(), 201);
        assert!(japanese_201.chars().count() > 60);
        editor.replace(&japanese_201);
        assert_eq!(editor.name(), japanese_201);
        assert_eq!(editor.export_name(), japanese_201);
        assert!(editor.graph.validate().is_ok());

        // Exact 512-byte mixed multi-byte boundary.
        let boundary = format!("{}ab", "部".repeat(170));
        assert_eq!(boundary.len(), cluster::MAX_DEF_NAME_BYTES);
        editor.replace(&boundary);
        assert_eq!(editor.name(), boundary);
        assert_eq!(editor.export_name(), boundary);
        assert!(editor.graph.validate().is_ok());
    }

    #[test]
    fn invalid_part_names_keep_the_old_name_and_show_an_error() {
        let old = "元の部品";
        let mut editor = PartNameEditor::new(old);
        editor.focus();

        let japanese_513 = "部".repeat(171);
        assert_eq!(japanese_513.len(), 513);
        let out = editor.replace(&japanese_513);
        assert_eq!(editor.name(), old);
        assert_eq!(editor.export_name(), old);
        assert!(editor.graph.validate().is_ok());
        assert!(painted_text(&out, PART_NAME_TOO_LONG));
        assert!(painted_text(&editor.frame(vec![]), PART_NAME_TOO_LONG));
        assert_eq!(editor.name(), old);

        // The sentinel char_limit must preserve a 513-byte ASCII paste for rejection.
        let ascii_513 = "x".repeat(513);
        let out = editor.replace(&ascii_513);
        assert_eq!(editor.name(), old);
        assert_eq!(editor.export_name(), old);
        assert!(editor.graph.validate().is_ok());
        assert!(painted_text(&out, PART_NAME_TOO_LONG));

        let nul_name = "旧\0新";
        let out = editor.replace(nul_name);
        assert_eq!(editor.name(), old);
        assert_eq!(editor.export_name(), old);
        assert!(editor.graph.validate().is_ok());
        assert!(painted_text(&out, PART_NAME_NUL));
        assert!(!painted_text(&out, PART_NAME_TOO_LONG));
        assert!(painted_text(&editor.frame(vec![]), PART_NAME_NUL));

        editor.replace("確定した部品");
        assert_eq!(editor.name(), "確定した部品");
        assert_eq!(editor.export_name(), "確定した部品");
        let cleanup = editor.frame(vec![]);
        assert!(!painted_text(&cleanup, PART_NAME_TOO_LONG));
        assert!(!painted_text(&cleanup, PART_NAME_NUL));
    }

    #[test]
    fn part_name_ime_preedit_enter_and_escape_stay_out_of_export() {
        use egui::{Event, ImeEvent, Key};

        let old = "部品";
        let mut editor = PartNameEditor::new(old);
        let field_id = editor.focus();
        let preedit = "みかくてい";
        let out = editor.frame(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit(preedit.into())),
        ]);
        assert!(painted_text(&out, preedit));
        assert_eq!(editor.name(), old);
        assert_eq!(editor.export_name(), old);

        // Enter during composition is consumed by the IME guard: preedit is not
        // committed and focus stays in the Part name field.
        let out = editor.frame(vec![key_event(Key::Enter, true)]);
        assert!(editor.ctx.memory(|memory| memory.has_focus(field_id)));
        assert!(painted_text(&out, preedit));
        assert_eq!(editor.name(), old);
        assert_eq!(editor.export_name(), old);

        // The real IME commit (with the confirmation Enter) stores only the
        // committed text and never the preedit.
        editor.frame(vec![key_event(Key::Enter, false)]);
        editor.frame(vec![
            key_event(Key::Enter, true),
            Event::Ime(ImeEvent::Commit("確定".into())),
            Event::Ime(ImeEvent::Disabled),
        ]);
        assert!(editor.ctx.memory(|memory| memory.has_focus(field_id)));
        assert_eq!(editor.name(), "部品確定");
        assert_eq!(editor.export_name(), "部品確定");
        let committed = editor.frame(vec![]);
        assert!(!painted_text(&committed, preedit));
        assert!(painted_text(&committed, "部品確定"));

        // A second preedit canceled by Escape keeps the committed name and focus.
        editor.frame(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit("とりけし".into())),
        ]);
        assert_eq!(editor.name(), "部品確定");
        assert_eq!(editor.export_name(), "部品確定");
        editor.frame(vec![
            key_event(Key::Escape, true),
            Event::Ime(ImeEvent::Preedit(String::new())),
            Event::Ime(ImeEvent::Disabled),
        ]);
        assert!(editor.ctx.memory(|memory| memory.has_focus(field_id)));
        assert_eq!(editor.name(), "部品確定");
        assert_eq!(editor.export_name(), "部品確定");
        let canceled = editor.frame(vec![]);
        assert!(!painted_text(&canceled, "とりけし"));

        // Release the cancellation key; an ordinary Escape then leaves the field
        // without changing the name.
        editor.frame(vec![key_event(Key::Escape, false)]);
        editor.frame(vec![key_event(Key::Escape, true)]);
        assert!(!editor.ctx.memory(|memory| memory.has_focus(field_id)));
        assert_eq!(editor.name(), "部品確定");
        assert_eq!(editor.export_name(), "部品確定");
    }

    fn part_library_click(width: f32, name: &str, action_text: &str) {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let part = cluster::group_nodes(&mut graph, &[source], name).unwrap();
        let id = graph.node(part).unwrap().cluster.unwrap();
        graph
            .clusters
            .iter_mut()
            .find(|def| def.id == id)
            .unwrap()
            .name = name.to_owned();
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
        assert_eq!(
            graph.clusters[0].name, name,
            "placing or exporting a long Part must not truncate its stored name"
        );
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
        // 72 characters / 216 UTF-8 bytes: longer than the old 200-byte / 60-char
        // truncation limit, and preserved in full in the stored definition.
        let long = "形状を繰り返す部品".repeat(8);
        assert!(long.len() > 200 && long.chars().count() > 60);
        part_library_click(205., &long, &format!("＋ {long}"));
    }

    #[test]
    fn library_add_still_works_for_short_part_names() {
        part_library_click(140., "曲面", "＋ 曲面");
    }
}

#[cfg(test)]
mod formula_overflow_tests {
    use super::*;
    use egui::{Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
    use nodes::{expr, model::NodeKind};

    const OLD: &str = "x*2";

    fn limit_formula() -> String {
        let mut formula = format!("x{}", " + sin(y)".repeat(28));
        formula.push_str(&" ".repeat(expr::MAX_EXPR_LEN - formula.len()));
        assert_eq!(formula.chars().count(), expr::MAX_EXPR_LEN);
        assert!(
            expr::parse(&formula).is_ok(),
            "the stock truncated prefix is valid"
        );
        formula
    }

    struct Formula {
        ctx: egui::Context,
        graph: Graph,
        id: NodeId,
        revision: u64,
    }

    impl Formula {
        fn new(kind: NodeKind) -> Self {
            let mut graph = Graph::default();
            let id = graph.add(kind, [0., 0.]).unwrap();
            graph.node_mut(id).unwrap().script = OLD.into();
            Self {
                ctx: egui::Context::default(),
                graph,
                id,
                revision: 0,
            }
        }
        fn frame(&mut self, events: Vec<Event>) -> FullOutput {
            self.ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 400.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        expression_editor(ui, &mut self.graph, self.id, self.revision);
                    });
                },
            )
        }
        fn locate(&mut self, caption: &str) -> Pos2 {
            self.frame(vec![]);
            let frame = self.frame(vec![]);
            painted(&frame, caption).unwrap_or_else(|| panic!("{caption:?} not painted"))
        }
        fn click(&mut self, caption: &str) {
            let pos = self.locate(caption);
            self.frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }
        fn paste_into_focused(&mut self, text: &str) -> FullOutput {
            self.frame(vec![
                key(Key::A, Modifiers::COMMAND | Modifiers::CTRL),
                Event::Paste(text.into()),
            ])
        }
        fn applied(&self) -> &str {
            &self.graph.node(self.id).unwrap().script
        }
    }

    fn painted(frame: &FullOutput, caption: &str) -> Option<Pos2> {
        fn visit(shape: &egui::Shape, clip: Rect, caption: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text().contains(caption) => {
                    let pos = t.visual_bounding_rect().center();
                    clip.contains(pos).then_some(pos)
                }
                egui::Shape::Vec(children) => children.iter().find_map(|s| visit(s, clip, caption)),
                _ => None,
            }
        }
        frame
            .shapes
            .iter()
            .find_map(|s| visit(&s.shape, s.clip_rect, caption))
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn oversized_expression_does_not_apply_a_valid_but_different_prefix() {
        let mut edit = Formula::new(NodeKind::Expression);
        let text = format!("{}+ 30", limit_formula());
        edit.click(OLD);
        let draft = edit.paste_into_focused(&text);
        edit.click("適用");
        assert_eq!(
            edit.applied(),
            OLD,
            "oversized paste must not silently apply a different formula"
        );
        assert!(painted(&draft, "式が長すぎます。").is_some());
    }

    #[test]
    fn oversized_full_width_formula_enter_keeps_the_previous_formula() {
        let mut edit = Formula::new(NodeKind::ImplicitFormula);
        let prefix: String = limit_formula()
            .chars()
            .map(|c| {
                if c == ' ' {
                    '　'
                } else {
                    char::from_u32(c as u32 + 0xfee0).unwrap()
                }
            })
            .collect();
        assert!(expr::parse(&prefix).is_ok());
        let text = format!("{prefix}＋３０");
        edit.click(OLD);
        let draft = edit.paste_into_focused(&text);
        edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(
            edit.applied(),
            OLD,
            "Enter must not accept an overlong Japanese-IME-style draft"
        );
        assert!(painted(&draft, "式が長すぎます。").is_some());
    }

    #[test]
    fn correcting_a_draft_to_the_exact_limit_still_applies() {
        let mut edit = Formula::new(NodeKind::Expression);
        let prefix = limit_formula();
        edit.click(OLD);
        edit.paste_into_focused(&format!("{prefix}+ 10"));
        edit.paste_into_focused(&prefix);
        edit.click("適用");
        assert_eq!(edit.applied(), prefix);
    }

    #[test]
    fn expression_draft_reports_variables_without_mutating_graph_until_apply() {
        let mut edit = Formula::new(NodeKind::Expression);
        let original = edit.graph.clone();
        edit.click(OLD);
        let draft = edit.paste_into_focused("max(y, x) + y");
        assert!(painted(&draft, "使用変数: x, y").is_some());
        assert!(painted(&draft, "未確定（").is_some());
        assert_eq!(edit.graph, original);
        edit.click("使える構文");
        assert_eq!(edit.graph, original, "focus loss is not a commit");
        edit.click("適用");
        assert_eq!(edit.applied(), "max(y, x) + y");
        let mut expected = original;
        expected.node_mut(edit.id).unwrap().script = "max(y, x) + y".into();
        assert_eq!(edit.graph, expected, "only the formula may change");
    }

    #[test]
    fn expression_rejects_syntax_errors_and_cancel_restores_committed_formula() {
        let mut edit = Formula::new(NodeKind::Expression);
        let original = edit.graph.clone();
        for invalid in ["x +", "q + 2", "unsupported(x)", ""] {
            edit.click(OLD);
            let draft = if invalid.is_empty() {
                edit.frame(vec![
                    key(Key::A, Modifiers::COMMAND | Modifiers::CTRL),
                    key(Key::Backspace, Modifiers::NONE),
                ])
            } else {
                edit.paste_into_focused(invalid)
            };
            let error = expr::parse(invalid).unwrap_err();
            assert!(painted(&draft, &error).is_some());
            assert!(painted(&draft, "使用変数: 構文エラー").is_some());
            edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
            assert_eq!(edit.graph, original);
            edit.click("適用");
            assert_eq!(edit.graph, original);
            edit.click("取消");
            assert_eq!(edit.graph, original);
            let restored = edit.frame(vec![]);
            assert!(painted(&restored, "使用変数: x").is_some());
            assert!(painted(&restored, "確定済み").is_some());
        }
    }

    #[test]
    fn expression_keyboard_cancel_and_confirm_are_transactional() {
        let mut edit = Formula::new(NodeKind::Expression);
        edit.click(OLD);
        edit.paste_into_focused("z + w");
        edit.frame(vec![key(Key::Escape, Modifiers::NONE)]);
        assert_eq!(edit.applied(), OLD);
        let restored = edit.frame(vec![]);
        assert!(painted(&restored, "使用変数: x").is_some());
        edit.click(OLD);
        let draft = edit.paste_into_focused("Ｚ＋ｗ");
        assert!(painted(&draft, "使用変数: z, w").is_some());
        assert_eq!(edit.applied(), OLD);
        edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(edit.applied(), "Ｚ＋ｗ");
        let committed = edit.graph.clone();
        edit.click("Ｚ＋ｗ");
        edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(edit.graph, committed, "unchanged confirmation is a no-op");
    }

    #[test]
    fn expression_external_revision_discards_draft_even_if_node_id_and_formula_match() {
        let mut edit = Formula::new(NodeKind::Expression);
        edit.click(OLD);
        edit.paste_into_focused("z + 10");
        edit.revision += 1;
        let restored = edit.frame(vec![]);
        assert!(painted(&restored, "使用変数: x").is_some());
        assert_eq!(edit.applied(), OLD);
        edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(edit.applied(), OLD);

        edit.click(OLD);
        edit.paste_into_focused("z + 10");
        edit.graph.node_mut(edit.id).unwrap().script = "w + 1".into();
        let restored = edit.frame(vec![]);
        assert!(painted(&restored, "使用変数: w").is_some());
        assert_eq!(edit.applied(), "w + 1");
    }

    #[test]
    fn expression_variables_come_from_supported_ast_not_function_names() {
        for (formula, expected) in [
            ("pi + e + exp(1)", "なし"),
            ("max(w, x) + sin(Y) + x", "x, y, w"),
            ("-Ｚ ^ 2 + sqrt(abs(w))", "z, w"),
            ("clamp(x, y, z) + lerp(w, x, y)", "x, y, z, w"),
        ] {
            let parsed = expr::parse(formula).unwrap();
            assert_eq!(expression_variables(&parsed), expected);
        }
    }

    #[test]
    fn expression_syntax_validation_does_not_attempt_runtime_evaluation() {
        let mut edit = Formula::new(NodeKind::Expression);
        edit.click(OLD);
        let draft = edit.paste_into_focused("1 / 0");
        assert!(painted(&draft, "構文は正常です").is_some());
        assert!(painted(&draft, "使用変数: なし").is_some());
        edit.click("適用");
        assert_eq!(edit.applied(), "1 / 0");
    }
}
