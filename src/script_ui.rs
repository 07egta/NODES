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

#[derive(Clone, Default)]
struct ScriptNodeEdits {
    revision: u64,
    widgets: std::collections::BTreeMap<NodeId, NodeKind>,
    buffers: std::collections::BTreeMap<NodeId, (String, String)>,
}

fn script_node_edits_key() -> egui::Id {
    egui::Id::new("script_node_edit_document")
}

fn script_node_widget_id(revision: u64, id: NodeId) -> egui::Id {
    egui::Id::new(("script_node_widget", revision, id))
}

/// Clear Script drafts and the TextEdit identity on document replacement. A
/// different project can reuse a node ID and the same last-saved source.
pub(crate) fn script_project_changed(ctx: &egui::Context) {
    let retired = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        let revision = edits.revision;
        let widgets = std::mem::take(&mut edits.widgets);
        edits.revision = edits.revision.wrapping_add(1);
        edits.buffers.clear();
        let retired: Vec<_> = widgets
            .into_keys()
            .map(|id| script_node_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        retired
    });
    release_retired_script_node_focus(ctx, &retired);
}

/// Node IDs whose edited Script draft can survive a history move from
/// `previous` to `graph`: the same node, kind, and saved source must remain.
fn retained_script_edit_ids(
    edits: &ScriptNodeEdits,
    previous: &Graph,
    graph: &Graph,
) -> std::collections::BTreeSet<NodeId> {
    let scripts: std::collections::BTreeMap<_, _> = previous
        .nodes
        .iter()
        .filter_map(|node| {
            edits
                .widgets
                .get(&node.id)
                .is_some_and(|&kind| kind == node.kind)
                .then_some((node.id, (node.kind, node.script.as_str())))
        })
        .collect();
    graph
        .nodes
        .iter()
        .filter_map(|node| {
            (scripts.get(&node.id) == Some(&(node.kind, node.script.as_str()))).then_some(node.id)
        })
        .collect()
}

/// A successful history step can retire one Script node and make its numeric
/// ID reusable. Keep drafts for nodes still present with the same kind and
/// saved source; otherwise an old TextEdit Undo can replay pre-history text.
pub(crate) fn script_graph_restored(ctx: &egui::Context, previous: &Graph, graph: &Graph) {
    let retired = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        let revision = edits.revision;
        if edits.widgets.is_empty() {
            return Vec::new();
        }
        let retained = retained_script_edit_ids(edits, previous, graph);
        let removed: Vec<_> = edits
            .widgets
            .keys()
            .filter(|id| !retained.contains(id))
            .copied()
            .collect();
        for id in &removed {
            edits.widgets.remove(id);
            edits.buffers.remove(id);
        }
        let retired: Vec<_> = removed
            .into_iter()
            .map(|id| script_node_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        retired
    });
    release_retired_script_node_focus(ctx, &retired);
}

/// Count any unapplied Script drafts, valid or oversized.
pub(crate) fn changed_script_draft_count(ctx: &egui::Context) -> usize {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key())
            .buffers
            .len()
    })
}

/// Number of unapplied Script drafts that a history move from `previous` to
/// `graph` would retire.
pub(crate) fn affected_script_draft_count(
    ctx: &egui::Context,
    previous: &Graph,
    graph: &Graph,
) -> usize {
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        if edits.widgets.is_empty() {
            return 0;
        }
        let retained = retained_script_edit_ids(edits, previous, graph);
        edits
            .buffers
            .keys()
            .filter(|id| !retained.contains(id))
            .count()
    })
}

/// Explicitly discard only the Script drafts a history move would retire.
/// Drafts that remain valid for the target graph are left untouched.
pub(crate) fn discard_affected_script_drafts(
    ctx: &egui::Context,
    previous: &Graph,
    graph: &Graph,
) -> bool {
    let retired = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        let revision = edits.revision;
        if edits.widgets.is_empty() {
            return Vec::new();
        }
        let retained = retained_script_edit_ids(edits, previous, graph);
        let ids: Vec<_> = edits
            .buffers
            .keys()
            .filter(|id| !retained.contains(id))
            .copied()
            .collect();
        for id in &ids {
            edits.buffers.remove(id);
        }
        let retired: Vec<_> = ids
            .into_iter()
            .map(|id| script_node_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        retired
    });
    release_retired_script_node_focus(ctx, &retired);
    !retired.is_empty()
}

/// Actual changed Script draft node IDs among the frozen delete targets.
pub(crate) fn changed_script_draft_ids_for_nodes(
    ctx: &egui::Context,
    graph: &Graph,
    targets: &std::collections::BTreeSet<NodeId>,
) -> std::collections::BTreeSet<NodeId> {
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        if edits.buffers.is_empty() {
            return std::collections::BTreeSet::new();
        }
        graph
            .nodes
            .iter()
            .filter_map(|node| {
                (targets.contains(&node.id)
                    && edits.widgets.get(&node.id) == Some(&node.kind)
                    && edits
                        .buffers
                        .get(&node.id)
                        .is_some_and(|(draft, base)| base == &node.script && draft != base))
                .then_some(node.id)
            })
            .collect()
    })
}

/// Retire Script editor state for deleted node IDs only. Call only after the
/// graph deletion succeeded, so a refused delete keeps drafts and focus.
pub(crate) fn retire_script_drafts_for_nodes(
    ctx: &egui::Context,
    targets: &std::collections::BTreeSet<NodeId>,
) -> bool {
    let retired = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        let revision = edits.revision;
        let mut ids = Vec::new();
        for &id in targets {
            let had_widget = edits.widgets.remove(&id).is_some();
            let had_buffer = edits.buffers.remove(&id).is_some();
            if had_widget || had_buffer {
                ids.push(id);
            }
        }
        let retired: Vec<_> = ids
            .into_iter()
            .map(|id| script_node_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        retired
    });
    release_retired_script_node_focus(ctx, &retired);
    !retired.is_empty()
}

fn release_retired_script_node_focus(ctx: &egui::Context, retired: &[egui::Id]) {
    if !retired.is_empty() {
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused()
                && retired.contains(&id)
            {
                memory.surrender_focus(id);
            }
        });
    }
}

/// Apply valid Script drafts to the departing graph. Only a draft whose node
/// still exists with the same kind and whose base is the current saved source
/// is applied. Oversized drafts stay in the editor for the separate oversized
/// departure follow-up; they are never truncated here.
pub(crate) fn apply_valid_script_drafts(ctx: &egui::Context, graph: &mut Graph) -> bool {
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        if edits.buffers.is_empty() {
            return false;
        }
        let mut changed = false;
        for node in &mut graph.nodes {
            if edits.widgets.get(&node.id) != Some(&node.kind) {
                continue;
            }
            let valid = edits.buffers.get(&node.id).is_some_and(|(draft, base)| {
                base == &node.script && draft != base && draft.len() <= script::MAX_SCRIPT_BYTES
            });
            if valid && let Some((draft, _)) = edits.buffers.remove(&node.id) {
                node.script = draft;
                changed = true;
            }
        }
        changed
    })
}

#[cfg(test)]
pub(crate) fn rendered_script_widget_id(ctx: &egui::Context, id: NodeId) -> Option<egui::Id> {
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        edits
            .widgets
            .contains_key(&id)
            .then(|| script_node_widget_id(edits.revision, id))
    })
}

#[cfg(test)]
pub(crate) fn draft_text(ctx: &egui::Context, id: NodeId) -> Option<String> {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key())
            .buffers
            .get(&id)
            .map(|(draft, _)| draft.clone())
    })
}

/// Number of still-relevant Script drafts above the persisted byte limit.
pub(crate) fn oversized_script_draft_count(ctx: &egui::Context, graph: &Graph) -> usize {
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        graph
            .nodes
            .iter()
            .filter(|node| {
                edits.widgets.get(&node.id) == Some(&node.kind)
                    && edits.buffers.get(&node.id).is_some_and(|(draft, base)| {
                        base == &node.script
                            && draft != base
                            && draft.len() > script::MAX_SCRIPT_BYTES
                    })
            })
            .count()
    })
}

/// Explicitly discard only oversized Script drafts. Valid drafts and the saved
/// script text are left alone.
pub(crate) fn discard_oversized_script_drafts(ctx: &egui::Context, graph: &Graph) -> bool {
    let (discarded, retired) = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        let revision = edits.revision;
        let ids: Vec<_> = graph
            .nodes
            .iter()
            .filter(|node| {
                edits.widgets.get(&node.id) == Some(&node.kind)
                    && edits.buffers.get(&node.id).is_some_and(|(draft, base)| {
                        base == &node.script
                            && draft != base
                            && draft.len() > script::MAX_SCRIPT_BYTES
                    })
            })
            .map(|node| node.id)
            .collect();
        for id in &ids {
            edits.buffers.remove(id);
        }
        let retired: Vec<_> = ids
            .iter()
            .map(|&id| script_node_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        (!ids.is_empty(), retired)
    });
    release_retired_script_node_focus(ctx, &retired);
    discarded
}

/// Explicitly discard every unapplied Script draft. Used only by the user's
/// explicit "discard and continue" decision on a departing document; drafts
/// that can still be applied are handled by `apply_valid_script_drafts`.
pub(crate) fn discard_changed_script_drafts(ctx: &egui::Context) -> bool {
    let (discarded, retired) = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        let revision = edits.revision;
        let ids: Vec<_> = edits.buffers.keys().copied().collect();
        for id in &ids {
            edits.buffers.remove(id);
        }
        let retired: Vec<_> = ids
            .iter()
            .map(|&id| script_node_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        (!ids.is_empty(), retired)
    });
    release_retired_script_node_focus(ctx, &retired);
    discarded
}

/// Multi-line editor for a Script node. Edits are applied with the button or when the
/// field loses focus, so each keystroke does not create an undo step or a recompute.
pub fn script_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) {
    let Some(node) = graph.node_mut(id) else {
        return;
    };
    ui.add_space(6.);
    ui.label(RichText::new("スクリプト").strong());
    ui.label(theme::small(HELP));
    let (revision, draft) = ui.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
        edits.widgets.insert(id, node.kind);
        (edits.revision, edits.buffers.remove(&id))
    });
    let (mut buffer, mut base) =
        draft.unwrap_or_else(|| (node.script.clone(), node.script.clone()));
    if base != node.script {
        // Changed from outside (undo/redo, example button): drop the unsaved buffer.
        buffer = node.script.clone();
        base = node.script.clone();
    }
    let response = ui.add(
        egui::TextEdit::multiline(&mut buffer)
            .id(script_node_widget_id(revision, id))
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
    if buffer != base {
        ui.data_mut(|data| {
            data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key())
                .buffers
                .insert(id, (buffer, base));
        });
    }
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
    let (mut buffer, mut ime_composing) = ui
        .data(|d| d.get_temp::<(u64, String, String, bool)>(key))
        .filter(|(saved_revision, base, _, _)| *saved_revision == revision && base == &node.script)
        .map(|(_, _, draft, composing)| (draft, composing))
        .unwrap_or_else(|| (node.script.clone(), false));
    // egui clears focus at the beginning of a frame containing Escape.
    let (focused, previously_focused) = ui.memory(|memory| {
        (
            memory.has_focus(field_id),
            memory.had_focus_last_frame(field_id),
        )
    });
    // A Japanese IME candidate can be accepted on the same frame as Enter.
    // That key must neither apply the formula nor end editing in TextEdit.
    ime_composing &= focused;
    let mut ime_owns_enter = ime_composing;
    let (fresh_enter, blocked_enter, escape) = ui.input(|input| {
        if focused {
            for event in &input.events {
                match event {
                    egui::Event::Ime(egui::ImeEvent::Preedit(text)) => {
                        ime_owns_enter = true;
                        ime_composing = !text.is_empty();
                    }
                    egui::Event::Ime(egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled) => {
                        ime_owns_enter = true;
                        ime_composing = false;
                    }
                    _ => {}
                }
            }
        }
        // egui sets repeat from held-key state. An IME-accepting Enter can
        // repeat after Commit, so only a new unmodified key-down may apply.
        let mut fresh_enter = false;
        let mut blocked_enter = false;
        for event in &input.events {
            if let egui::Event::Key {
                key: egui::Key::Enter,
                pressed: true,
                modifiers,
                repeat,
                ..
            } = event
            {
                if !repeat && *modifiers == egui::Modifiers::NONE {
                    fresh_enter = true;
                } else {
                    blocked_enter = true;
                }
            }
        }
        (
            fresh_enter,
            blocked_enter,
            input.key_pressed(egui::Key::Escape),
        )
    });
    ui.add(
        egui::TextEdit::singleline(&mut buffer)
            .id(field_id)
            .code_editor()
            .return_key(
                (!ime_owns_enter && !blocked_enter)
                    .then(|| egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::Enter)),
            )
            .desired_width(ui.available_width())
            // Keep an extra scalar so a paste cannot become a valid truncated prefix.
            .char_limit(expr::MAX_EXPR_LEN + 1)
            .hint_text(expr::DEFAULT_EXPRESSION),
    );
    let mut parsed = expr::parse(&buffer);
    let dirty = buffer != node.script;
    let mut apply = focused && fresh_enter && !ime_owns_enter;
    let mut cancel = (focused || previously_focused) && escape;
    ui.horizontal_wrapped(|ui| {
        let apply_button = ui
            .add_enabled(dirty && parsed.is_ok(), egui::Button::new("適用"))
            .on_hover_text("式を確定します（Enter）");
        if apply_button.clicked_by(egui::PointerButton::Primary)
            || (apply_button.clicked() && !blocked_enter && !ime_owns_enter)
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
    ui.data_mut(|d| d.insert_temp(key, (revision, node.script.clone(), buffer, ime_composing)));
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

    fn release_enter() -> Event {
        Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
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
    fn expression_ime_commit_does_not_apply_until_a_second_enter() {
        use egui::ImeEvent;
        let mut edit = Formula::new(NodeKind::Expression);
        edit.click(OLD);
        edit.paste_into_focused("x+");
        edit.frame(vec![Event::Ime(ImeEvent::Enabled)]);
        edit.frame(vec![Event::Ime(ImeEvent::Preedit("２".into()))]);
        edit.frame(vec![
            Event::Ime(ImeEvent::Commit("２".into())),
            key(Key::Enter, Modifiers::NONE),
        ]);
        assert_eq!(edit.applied(), OLD, "IME Enter only accepts the candidate");
        // egui derives repeat from key-down state, not the supplied repeat bit.
        // No key-up has occurred since the Enter used to confirm the candidate.
        for _ in 0..2 {
            edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
            assert_eq!(edit.applied(), OLD, "a held IME Enter must not apply");
            assert!(
                edit.ctx.memory(|memory| memory
                    .has_focus(egui::Id::new(("expression_draft", edit.id)).with("field"))),
                "held Enter must not defocus the editor"
            );
        }
        edit.frame(vec![release_enter()]);
        edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(
            edit.applied(),
            "x+２",
            "the next Enter applies the full formula"
        );
    }

    #[test]
    fn expression_enter_with_active_ime_preedit_keeps_draft_focused() {
        use egui::ImeEvent;
        let mut edit = Formula::new(NodeKind::Expression);
        edit.click(OLD);
        edit.paste_into_focused("x+");
        edit.frame(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit("２".into())),
        ]);
        edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(edit.applied(), OLD, "preedit text must not reach the graph");
        edit.frame(vec![Event::Ime(ImeEvent::Commit("３".into()))]);
        assert_eq!(edit.applied(), OLD);
        edit.frame(vec![release_enter()]);
        edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(
            edit.applied(),
            "x+３",
            "accepted candidate is still editable"
        );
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

#[cfg(test)]
mod script_draft_policy_tests {
    use super::*;

    #[test]
    fn oversized_draft_is_retained_and_not_applied() {
        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Script, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().script = "old".into();
        let oversized = "a".repeat(script::MAX_SCRIPT_BYTES + 1);
        ctx.data_mut(|data| {
            let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
            edits.widgets.insert(id, NodeKind::Script);
            edits.buffers.insert(id, (oversized.clone(), "old".into()));
        });

        assert!(!apply_valid_script_drafts(&ctx, &mut graph));
        assert_eq!(graph.node(id).unwrap().script, "old");
        assert_eq!(draft_text(&ctx, id), Some(oversized));
    }

    #[test]
    fn valid_draft_requires_a_matching_base_and_current_node() {
        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Script, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().script = "new".into();
        ctx.data_mut(|data| {
            let edits = data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key());
            edits.widgets.insert(id, NodeKind::Script);
            edits.buffers.insert(id, ("draft".into(), "old".into()));
        });

        assert!(!apply_valid_script_drafts(&ctx, &mut graph));
        assert_eq!(graph.node(id).unwrap().script, "new");
        assert_eq!(draft_text(&ctx, id).as_deref(), Some("draft"));

        ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<ScriptNodeEdits>(script_node_edits_key())
                .buffers
                .insert(id, ("draft".into(), "new".into()));
        });
        assert!(apply_valid_script_drafts(&ctx, &mut graph));
        assert_eq!(graph.node(id).unwrap().script, "draft");
        assert!(draft_text(&ctx, id).is_none());
    }
}
