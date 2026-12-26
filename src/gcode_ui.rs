//! Settings window for 「その他の書き出し → G-code（花瓶モード）」.
//! The geometry and file work lives in nodes::gcode.

use crate::theme;
use eframe::egui::{self, RichText};
use nodes::gcode::{self, GcodeReport, GcodeSettings, Preset};
use nodes::model::Tree;
use nodes::printer_presets::{self as table, PrinterSpec};

/// Most matches shown at once in the picker. Narrow the search for more.
const PICKER_LIMIT: usize = 60;

#[derive(Default)]
pub struct GcodeDialog {
    open: bool,
    settings: GcodeSettings,
    estimate: Option<Result<GcodeReport, String>>,
    printer_query: String,
}

/// Select a machine from the table: its bed, its temperature and speed limits.
fn apply_printer(settings: &mut GcodeSettings, spec: &'static PrinterSpec) {
    settings.printer = spec;
    settings.preset = Preset::for_spec(spec);
    settings.bed_mm = spec.bed_mm;
    if spec.nozzle_c_max > 0.0 {
        settings.nozzle_c = settings.nozzle_c.min(spec.nozzle_c_max);
    }
    settings.bed_c = settings.bed_c.min(spec.bed_c_max);
    if spec.max_speed_mm_s > 0.0 {
        settings.speed_mm_s = settings.speed_mm_s.min(spec.max_speed_mm_s);
        settings.travel_mm_s = settings.travel_mm_s.min(spec.max_speed_mm_s);
    }
}

/// Searchable machine list, grouped by brand. Shows bed size and origin for each match.
fn printer_picker(ui: &mut egui::Ui, settings: &mut GcodeSettings, query: &mut String) {
    ui.add(
        egui::TextEdit::singleline(query)
            .hint_text("メーカー名・機種名で検索（例: bambu a1）")
            .desired_width(280.0),
    );
    let hits: Vec<usize> = table::search(query)
        .into_iter()
        .filter(|&i| !table::PRINTERS[i].clay)
        .take(PICKER_LIMIT)
        .collect();
    // The list stays folded until the user searches or opens it, so the
    // dialog keeps the compact height of a closed picker and the window's own
    // scroll still reaches the estimate and save buttons on short screens.
    egui::CollapsingHeader::new(theme::small("機種の一覧"))
        .id_salt("gcode_printer_list_header")
        .default_open(false)
        .open((!query.is_empty()).then_some(true))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("gcode_printer_list")
                .max_height(220.0)
                .show(ui, |ui| {
                    if hits.is_empty() {
                        ui.label(theme::small("一致する機種がありません。"));
                    }
                    let mut last_brand = "";
                    for index in hits {
                        let Some(spec) = table::PRINTERS.get(index) else {
                            continue;
                        };
                        if spec.brand != last_brand {
                            ui.label(RichText::new(spec.brand).strong());
                            last_brand = spec.brand;
                        }
                        let [bx, by, bz] = spec.bed_mm;
                        let origin = match spec.origin {
                            table::Origin::Corner => "原点: 角",
                            table::Origin::Center => "原点: 中心",
                        };
                        let selected = settings.printer.id == spec.id;
                        let label =
                            format!("{}  （{bx:.0}×{by:.0}×{bz:.0} mm・{origin}）", spec.name_ja);
                        if ui.selectable_label(selected, label).clicked() {
                            apply_printer(settings, spec);
                        }
                    }
                });
        });
}

impl GcodeDialog {
    pub fn open(&mut self) {
        self.open = true;
        self.estimate = None;
    }

    /// Discard an estimate belonging to the outgoing document, but retain
    /// the user's machine and print settings.
    pub(crate) fn project_changed(&mut self) {
        self.open = false;
        self.estimate = None;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn settings(&self) -> &GcodeSettings {
        &self.settings
    }

    /// Returns true when the user chose the save button with a valid estimate.
    /// The dialog then closes; the caller opens the file picker.
    pub fn show(&mut self, ctx: &egui::Context, trees: &Result<Vec<Tree>, String>) -> bool {
        if !self.open {
            return false;
        }
        let mut open = true;
        let mut save = false;
        // Reserve the frame/title, then give overflowing contents a wheel/scrollbar.
        // Setting both bounds lets egui's stored size follow later viewport resizing.
        let body_height = (ctx.content_rect().height() - 48.).max(1.);
        egui::Window::new("G-code を書き出す（花瓶モード）")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(440.0)
            .min_height(body_height)
            .max_height(body_height)
            .vscroll(true)
            .drag_to_scroll(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("螺旋で壁を1枚、連続して印刷します（花瓶モード）。");
                ui.label(theme::small(
                    "警告: 未検証の機能です。初回は必ず印刷を見守ってください。",
                ));
                ui.add_space(8.0);
                let previous_settings = self.settings.clone();
                egui::Grid::new("gcode_settings")
                    .num_columns(2)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("機種");
                        ui.vertical(|ui| {
                            ui.label(theme::small(format!(
                                "選択中: {}",
                                self.settings.printer.name_ja
                            )));
                            printer_picker(ui, &mut self.settings, &mut self.printer_query);
                        });
                        ui.end_row();

                        ui.label("ベッドの大きさ (mm)");
                        ui.horizontal(|ui| {
                            let [bx, by, bz] = &mut self.settings.bed_mm;
                            ui.label("X");
                            ui.add(egui::DragValue::new(bx).range(20.0..=500.0).speed(1.0));
                            ui.label("Y");
                            ui.add(egui::DragValue::new(by).range(20.0..=500.0).speed(1.0));
                            ui.label("Z");
                            ui.add(egui::DragValue::new(bz).range(20.0..=500.0).speed(1.0));
                        });
                        ui.end_row();

                        let max_nozzle_c = self.settings.max_nozzle_c();
                        let max_bed_c = self.settings.max_bed_c();
                        let max_print = self.settings.max_print_mm_s();
                        let max_travel = self.settings.max_travel_mm_s();
                        ui.label("ノズル温度");
                        ui.add(
                            egui::DragValue::new(&mut self.settings.nozzle_c)
                                .range(150.0..=max_nozzle_c)
                                .speed(1.0)
                                .suffix(" ℃"),
                        );
                        ui.end_row();

                        ui.label("ベッド温度");
                        ui.add(
                            egui::DragValue::new(&mut self.settings.bed_c)
                                .range(0.0..=max_bed_c)
                                .speed(1.0)
                                .suffix(" ℃"),
                        );
                        ui.end_row();

                        ui.label("層の高さ");
                        ui.add(
                            egui::DragValue::new(&mut self.settings.layer_height_mm)
                                .range(0.05..=0.6)
                                .speed(0.01)
                                .fixed_decimals(2)
                                .suffix(" mm"),
                        );
                        ui.end_row();

                        ui.label("線幅");
                        ui.add(
                            egui::DragValue::new(&mut self.settings.line_width_mm)
                                .range(0.2..=1.2)
                                .speed(0.01)
                                .fixed_decimals(2)
                                .suffix(" mm"),
                        );
                        ui.end_row();

                        ui.label("押し出し速度");
                        ui.add(
                            egui::DragValue::new(&mut self.settings.speed_mm_s)
                                .range(5.0..=max_print)
                                .speed(1.0)
                                .suffix(" mm/s"),
                        );
                        ui.end_row();

                        ui.label("移動速度");
                        ui.add(
                            egui::DragValue::new(&mut self.settings.travel_mm_s)
                                .range(10.0..=max_travel)
                                .speed(1.0)
                                .suffix(" mm/s"),
                        );
                        ui.end_row();

                        ui.label("ファン");
                        ui.add(
                            egui::DragValue::new(&mut self.settings.fan_percent)
                                .range(0.0..=100.0)
                                .speed(1.0)
                                .suffix(" %"),
                        );
                        ui.end_row();

                        ui.label("底の塗りつぶし層数");
                        ui.add(
                            egui::DragValue::new(&mut self.settings.bottom_layers)
                                .range(0..=50u32)
                                .speed(0.2),
                        );
                        ui.end_row();

                        ui.label("フィラメント直径");
                        ui.add(
                            egui::DragValue::new(&mut self.settings.filament_mm)
                                .range(1.0..=3.5)
                                .speed(0.01)
                                .fixed_decimals(2)
                                .suffix(" mm"),
                        );
                        ui.end_row();
                    });
                // Do not offer Save on estimates computed with different settings,
                // including a value committed by losing focus on the Save click.
                if self.settings != previous_settings {
                    self.estimate = None;
                }
                ui.add_space(8.0);
                ui.label(theme::small(
                    "開始・終了の G-code は一般的な例です。機種の説明書と照らしてください。Bambu Lab は Bambu Studio の .gcode.3mf が公式の方法です。",
                ));
                ui.add_space(8.0);

                if ui
                    .button("見積もりを計算")
                    .on_hover_text("層数・印刷時間・フィラメント量を計算します（ファイルは書きません）")
                    .clicked()
                {
                    self.estimate = Some(match trees {
                        Ok(trees) => {
                            gcode::generate(trees, &self.settings).map(|(_, report)| report)
                        }
                        Err(error) => Err(error.clone()),
                    });
                }

                match &self.estimate {
                    Some(Ok(report)) => {
                        egui::Grid::new("gcode_estimate")
                            .num_columns(2)
                            .spacing([24.0, 6.0])
                            .show(ui, |ui| {
                                ui.label("層数");
                                ui.label(format!(
                                    "{}（底 {} 層 + 螺旋 {} 層）",
                                    report.layers, report.flat_layers, report.spiral_layers
                                ));
                                ui.end_row();
                                ui.label("印刷時間の目安");
                                ui.label(format!(
                                    "約 {} 分",
                                    (report.print_seconds / 60.0).ceil() as u64
                                ));
                                ui.end_row();
                                ui.label("フィラメント長");
                                ui.label(format!("{:.2} m", report.filament_mm / 1000.0));
                                ui.end_row();
                                ui.label("重さの目安");
                                ui.label(format!(
                                    "約 {:.1} g（PLA 1.24 g/cm³）",
                                    report.filament_grams
                                ));
                                ui.end_row();
                                ui.label("大きさ (mm)");
                                let s = report.size_mm;
                                ui.label(format!("{:.1} × {:.1} × {:.1}", s[0], s[1], s[2]));
                                ui.end_row();
                            });
                        ui.label(theme::small(
                            "加減速・加熱待ち・一時停止は含みません。",
                        ));
                    }
                    Some(Err(error)) => {
                        ui.colored_label(theme::ERROR, format!("エラー: {error}"));
                    }
                    None => {
                        ui.label(theme::small(
                            "「見積もりを計算」で印刷時間とフィラメント量を確認できます。",
                        ));
                    }
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ready = matches!(self.estimate, Some(Ok(_)));
                    if ui
                        .add_enabled(
                            ready,
                            egui::Button::new(
                                RichText::new("G-code として保存…")
                                    .strong()
                                    .color(theme::TEAL),
                            ),
                        )
                        .clicked()
                    {
                        save = true;
                    }
                    ui.label(theme::small(if ready {
                        "設定を変えたら見積もりを計算し直してください。"
                    } else {
                        "保存不可: 有効な見積もりが必要です。"
                    }));
                });
            });
        self.open = open && !save;
        save
    }
}

#[derive(Clone, Default)]
struct ScriptEditDocument {
    revision: u64,
    widgets: std::collections::BTreeMap<nodes::model::NodeId, nodes::model::NodeKind>,
    buffers: std::collections::BTreeMap<nodes::model::NodeId, (String, String)>,
}

fn script_edits_key() -> egui::Id {
    egui::Id::new("gcode_script_edit_document")
}

/// Clear drafts and the TextEdit identity on document replacement. A different
/// project can have the same numeric NodeId and the same last-saved text.
pub(crate) fn script_project_changed(ctx: &egui::Context) {
    let retired = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
        let revision = edits.revision;
        let widgets = std::mem::take(&mut edits.widgets);
        edits.revision = edits.revision.wrapping_add(1);
        edits.buffers.clear();
        let retired: Vec<_> = widgets
            .into_keys()
            .map(|id| script_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        retired
    });
    release_retired_script_focus(ctx, &retired);
}

fn script_widget_id(revision: u64, id: nodes::model::NodeId) -> egui::Id {
    egui::Id::new(("gcode_script_widget", revision, id))
}

#[cfg(test)]
pub(crate) fn rendered_script_widget_id(
    ctx: &egui::Context,
    id: nodes::model::NodeId,
) -> Option<egui::Id> {
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
        edits
            .widgets
            .contains_key(&id)
            .then(|| script_widget_id(edits.revision, id))
    })
}

#[cfg(test)]
pub(crate) fn draft_text(ctx: &egui::Context, id: nodes::model::NodeId) -> Option<String> {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key())
            .buffers
            .get(&id)
            .map(|(draft, _)| draft.clone())
    })
}

/// Number of still-relevant G-code drafts above the persisted byte limit.
pub(crate) fn oversized_script_draft_count(
    ctx: &egui::Context,
    graph: &nodes::model::Graph,
) -> usize {
    let max = nodes::gcode_job::MAX_SCRIPT_BYTES.min(nodes::script::MAX_SCRIPT_BYTES);
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
        graph
            .nodes
            .iter()
            .filter(|node| {
                edits.widgets.get(&node.id) == Some(&node.kind)
                    && edits.buffers.get(&node.id).is_some_and(|(draft, base)| {
                        base == &node.script && draft != base && draft.len() > max
                    })
            })
            .count()
    })
}

/// Explicitly discard only oversized G-code drafts. Valid drafts and the saved
/// script text are left alone.
pub(crate) fn discard_oversized_script_drafts(
    ctx: &egui::Context,
    graph: &nodes::model::Graph,
) -> bool {
    let max = nodes::gcode_job::MAX_SCRIPT_BYTES.min(nodes::script::MAX_SCRIPT_BYTES);
    let (discarded, retired) = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
        let revision = edits.revision;
        let ids: Vec<_> = graph
            .nodes
            .iter()
            .filter(|node| {
                edits.widgets.get(&node.id) == Some(&node.kind)
                    && edits.buffers.get(&node.id).is_some_and(|(draft, base)| {
                        base == &node.script && draft != base && draft.len() > max
                    })
            })
            .map(|node| node.id)
            .collect();
        for id in &ids {
            edits.buffers.remove(id);
        }
        let retired: Vec<_> = ids
            .iter()
            .map(|&id| script_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        (!ids.is_empty(), retired)
    });
    release_retired_script_focus(ctx, &retired);
    discarded
}

/// Explicitly discard every unapplied G-code draft. Used only by the user's
/// explicit "discard and continue" decision on a departing document; drafts
/// that can still be applied are handled by `apply_valid_script_drafts`.
pub(crate) fn discard_changed_script_drafts(ctx: &egui::Context) -> bool {
    let (discarded, retired) = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
        let revision = edits.revision;
        let ids: Vec<_> = edits.buffers.keys().copied().collect();
        for id in &ids {
            edits.buffers.remove(id);
        }
        let retired: Vec<_> = ids
            .iter()
            .map(|&id| script_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        (!ids.is_empty(), retired)
    });
    release_retired_script_focus(ctx, &retired);
    discarded
}

/// Node IDs whose edited G-code draft can survive a history move from
/// `previous` to `graph`: the same node, kind, and saved source must remain.
fn retained_script_edit_ids(
    edits: &ScriptEditDocument,
    previous: &nodes::model::Graph,
    graph: &nodes::model::Graph,
) -> std::collections::BTreeSet<nodes::model::NodeId> {
    // Both history snapshots already exist. Compare saved scripts by borrowed
    // text, and retire a same-kind widget if its base changed: otherwise the
    // old local TextEdit Undo can replay pre-history text.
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

/// A successful history step can retire one node and make its numeric ID
/// reusable. Keep drafts for editor nodes still present with the same kind.
pub(crate) fn script_graph_restored(
    ctx: &egui::Context,
    previous: &nodes::model::Graph,
    graph: &nodes::model::Graph,
) {
    let retired = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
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
            .map(|id| script_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        retired
    });
    release_retired_script_focus(ctx, &retired);
}

/// Count any unapplied G-code drafts, valid or oversized.
pub(crate) fn changed_script_draft_count(ctx: &egui::Context) -> usize {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key())
            .buffers
            .len()
    })
}

/// Number of unapplied G-code drafts that a history move from `previous` to
/// `graph` would retire.
pub(crate) fn affected_script_draft_count(
    ctx: &egui::Context,
    previous: &nodes::model::Graph,
    graph: &nodes::model::Graph,
) -> usize {
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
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

/// Explicitly discard only the G-code drafts a history move would retire.
/// Drafts that remain valid for the target graph are left untouched.
pub(crate) fn discard_affected_script_drafts(
    ctx: &egui::Context,
    previous: &nodes::model::Graph,
    graph: &nodes::model::Graph,
) -> bool {
    let retired = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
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
            .map(|id| script_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        retired
    });
    release_retired_script_focus(ctx, &retired);
    !retired.is_empty()
}

/// Actual changed G-code draft node IDs among the frozen delete targets.
pub(crate) fn changed_script_draft_ids_for_nodes(
    ctx: &egui::Context,
    graph: &nodes::model::Graph,
    targets: &std::collections::BTreeSet<nodes::model::NodeId>,
) -> std::collections::BTreeSet<nodes::model::NodeId> {
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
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

/// Retire G-code editor state for deleted node IDs only. Call only after the
/// graph deletion succeeded, so a refused delete keeps drafts and focus.
pub(crate) fn retire_script_drafts_for_nodes(
    ctx: &egui::Context,
    targets: &std::collections::BTreeSet<nodes::model::NodeId>,
) -> bool {
    let retired = ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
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
            .map(|id| script_widget_id(revision, id))
            .collect();
        for &id in &retired {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
        retired
    });
    release_retired_script_focus(ctx, &retired);
    !retired.is_empty()
}

fn release_retired_script_focus(ctx: &egui::Context, retired: &[egui::Id]) {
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

/// The project switch may run before the currently focused edit renders its
/// blur. Apply valid drafts to the departing graph so the usual dirty
/// confirmation can save them. Never transfer a draft or commit stale text.
pub(crate) fn apply_valid_script_drafts(
    ctx: &egui::Context,
    graph: &mut nodes::model::Graph,
) -> bool {
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
        if edits.buffers.is_empty() {
            return false;
        }
        let max = nodes::gcode_job::MAX_SCRIPT_BYTES.min(nodes::script::MAX_SCRIPT_BYTES);
        let mut changed = false;
        for node in &mut graph.nodes {
            if edits.widgets.get(&node.id) != Some(&node.kind) {
                continue;
            }
            let valid = edits.buffers.get(&node.id).is_some_and(|(draft, base)| {
                base == &node.script && draft != base && draft.len() <= max
            });
            if valid && let Some((draft, _)) = edits.buffers.remove(&node.id) {
                node.script = draft;
                changed = true;
            }
        }
        changed
    })
}

/// Count changed G-code drafts on `targets` that cannot be applied safely:
/// oversized text, a stale base, or a missing or different-kind node.
pub(crate) fn blocking_script_draft_count_for_nodes(
    ctx: &egui::Context,
    graph: &nodes::model::Graph,
    targets: &std::collections::BTreeSet<nodes::model::NodeId>,
) -> usize {
    let max = nodes::gcode_job::MAX_SCRIPT_BYTES.min(nodes::script::MAX_SCRIPT_BYTES);
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
        if edits.buffers.is_empty() {
            return 0;
        }
        targets
            .iter()
            .copied()
            .filter(|&id| {
                edits.buffers.get(&id).is_some_and(|(draft, base)| {
                    draft != base
                        && graph.node(id).is_none_or(|node| {
                            edits.widgets.get(&id) != Some(&node.kind)
                                || base != &node.script
                                || draft.len() > max
                        })
                })
            })
            .count()
    })
}

/// Stage valid G-code drafts for `targets` into `graph` without consuming the
/// editor buffers. Grouping commits this graph only after it succeeds, then
/// retires the selected editor state and leaves unrelated buffers alone.
pub(crate) fn stage_valid_script_drafts_for_nodes(
    ctx: &egui::Context,
    graph: &mut nodes::model::Graph,
    targets: &std::collections::BTreeSet<nodes::model::NodeId>,
) -> bool {
    let max = nodes::gcode_job::MAX_SCRIPT_BYTES.min(nodes::script::MAX_SCRIPT_BYTES);
    ctx.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
        if edits.buffers.is_empty() {
            return false;
        }
        let mut changed = false;
        for node in &mut graph.nodes {
            if !targets.contains(&node.id) || edits.widgets.get(&node.id) != Some(&node.kind) {
                continue;
            }
            if let Some((draft, base)) = edits.buffers.get(&node.id)
                && base == &node.script
                && draft != base
                && draft.len() <= max
            {
                node.script = draft.clone();
                changed = true;
            }
        }
        changed
    })
}

/// Text box for the 開始Gコード / 終了Gコード nodes. The text is applied when the box
/// loses focus or the button is pressed, so each key press does not re-run the graph.
pub fn script_editor(ui: &mut egui::Ui, graph: &mut nodes::model::Graph, id: nodes::model::NodeId) {
    let Some(node) = graph.node_mut(id) else {
        return;
    };
    ui.add_space(6.);
    ui.label(RichText::new("G-code の文章").strong());
    ui.label(theme::small(
        "1 行に 1 つ。モードが「標準＋文章」「文章のみ」のときだけ使われます。M82 / M83 と G92 E0 は、あとから必ず出力されます。",
    ));
    let (revision, draft) = ui.data_mut(|data| {
        let edits = data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key());
        edits.widgets.insert(id, node.kind);
        (edits.revision, edits.buffers.remove(&id))
    });
    let (mut buffer, mut base) =
        draft.unwrap_or_else(|| (node.script.clone(), node.script.clone()));
    if base != node.script {
        buffer = node.script.clone();
        base = node.script.clone();
    }
    // A project must also satisfy Graph::validate's persisted node script cap.
    let max_bytes = nodes::gcode_job::MAX_SCRIPT_BYTES.min(nodes::script::MAX_SCRIPT_BYTES);
    let response = ui.add(
        egui::TextEdit::multiline(&mut buffer)
            .id(script_widget_id(revision, id))
            .code_editor()
            .desired_rows(5)
            .desired_width(f32::INFINITY)
            // Keep one extra character so an oversized ASCII paste cannot be
            // silently committed as a valid but incomplete script.
            .char_limit(max_bytes + 1),
    );
    let mut apply = response.lost_focus();
    if ui.button("適用").clicked() {
        apply = true;
    }
    if buffer.len() > max_bytes {
        ui.colored_label(
            theme::error(),
            format!("Gコードの文章は {max_bytes} バイトまでです。以前の文章を保持しています。"),
        );
    } else if apply && buffer != node.script {
        node.script = buffer.clone();
        base = buffer.clone();
    }
    if buffer != base {
        ui.data_mut(|data| {
            data.get_temp_mut_or_default::<ScriptEditDocument>(script_edits_key())
                .buffers
                .insert(id, (buffer, base));
        });
    }
}

/// What the Gコード書き出し node shows in the inspector. Returns true when the
/// 書き出す button was pressed.
pub fn write_panel(ui: &mut egui::Ui, job: Option<&nodes::gcode_job::GcodeJob>) -> bool {
    ui.add_space(6.);
    ui.label(RichText::new("書き出し").strong());
    let Some(job) = job else {
        ui.label(theme::small(
            "Gコードがまだありません。上流のノードのエラーを確認してください。",
        ));
        return false;
    };
    ui.label(theme::small(job.summary()));
    ui.label(theme::small(
        "安全チェックでエラーがあると書き出せません。実機では未検証です。初回は必ず印刷を見守ってください。Bambu の .gcode.3mf は未対応（TODO）です。",
    ));
    ui.button(
        RichText::new(".gcode を書き出す…")
            .strong()
            .color(theme::TEAL),
    )
    .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, FullOutput, Modifiers, Pos2, RawInput, Rect, vec2};
    use nodes::model::{Mesh, Value};
    use std::sync::Arc;

    fn printable_box() -> Tree {
        Tree::single(Value::Mesh(Arc::new(Mesh {
            vertices: vec![
                [0., 0., 0.],
                [10., 0., 0.],
                [10., 10., 0.],
                [0., 10., 0.],
                [0., 0., 10.],
                [10., 0., 10.],
                [10., 10., 10.],
                [0., 10., 10.],
            ],
            triangles: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        })))
    }

    struct Dialog {
        ctx: egui::Context,
        dialog: GcodeDialog,
        trees: Result<Vec<Tree>, String>,
        screen: Rect,
    }

    impl Dialog {
        fn new(height: f32) -> Self {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            let mut dialog = GcodeDialog::default();
            dialog.open();
            Self {
                ctx,
                dialog,
                trees: Ok(vec![printable_box()]),
                screen: Rect::from_min_size(Pos2::ZERO, vec2(853., height)),
            }
        }

        fn frame(&mut self, events: Vec<Event>) -> (FullOutput, bool) {
            let mut save = false;
            let output = self.ctx.run(
                RawInput {
                    screen_rect: Some(self.screen),
                    events,
                    ..Default::default()
                },
                |ctx| save = self.dialog.show(ctx, &self.trees),
            );
            (output, save)
        }

        fn visible(&self, output: &FullOutput, label: &str) -> Option<Pos2> {
            fn text(shape: &egui::Shape, label: &str) -> Option<Rect> {
                match shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        Some(t.visual_bounding_rect())
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text(s, label)),
                    _ => None,
                }
            }
            output.shapes.iter().find_map(|shape| {
                let bounds = text(&shape.shape, label)?;
                self.screen
                    .intersect(shape.clip_rect)
                    .contains_rect(bounds)
                    .then_some(bounds.center())
            })
        }

        fn click(&mut self, pos: Pos2) -> bool {
            self.frame(vec![Event::PointerMoved(pos)]);
            let button = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]).1
        }

        fn reach(&mut self, label: &str) -> Pos2 {
            self.frame(vec![]);
            let frame = self.frame(vec![]).0;
            if let Some(pos) = self.visible(&frame, label) {
                return pos;
            }
            let pointer = self.screen.center() + vec2(90., 45.);
            self.frame(vec![Event::PointerMoved(pointer)]);
            self.frame(vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., -750.),
                modifiers: Modifiers::NONE,
            }]);
            for _ in 0..40 {
                self.frame(vec![]);
            }
            let frame = self.frame(vec![]).0;
            self.visible(&frame, label).unwrap_or_else(|| {
                panic!(
                    "{label:?} unreachable by scrolling at {} points high",
                    self.screen.height()
                )
            })
        }
    }

    fn estimate_and_save(height: f32) {
        let mut fixture = Dialog::new(height);
        let estimate = fixture.reach("見積もりを計算");
        assert!(!fixture.click(estimate), "estimate must not trigger Save");
        let save = fixture.reach("G-code として保存…");
        assert!(fixture.click(save), "visible Save must signal the caller");
        assert!(
            !fixture.dialog.is_open(),
            "successful request closes dialog"
        );
    }

    #[test]
    fn gcode_dialog_states_are_identifiable_from_painted_text() {
        for visuals in [egui::Visuals::dark(), egui::Visuals::light()] {
            let mut fixture = Dialog::new(1100.);
            fixture.ctx.set_visuals(visuals);
            fixture.reach("警告: 未検証の機能です。初回は必ず印刷を見守ってください。");
            // The dialog names the selected printer-table entry.
            let mini = format!("選択中: {}", Preset::BambuA1Mini.spec().name_ja);
            let a1 = format!("選択中: {}", Preset::BambuA1.spec().name_ja);
            fixture.reach(&mini);
            // Change the preset in the fixture, then inspect the selection line.
            fixture.dialog.settings = GcodeSettings::for_preset(Preset::BambuA1);
            fixture.reach(&a1);
            let (frame, _) = fixture.frame(vec![]);
            assert!(fixture.visible(&frame, &mini).is_none());

            fixture.reach("保存不可: 有効な見積もりが必要です。");
            let save = fixture.reach("G-code として保存…");
            assert!(!fixture.click(save));
            assert!(fixture.dialog.is_open());

            fixture.trees = Err("テスト入力に失敗しました。".into());
            let estimate = fixture.reach("見積もりを計算");
            assert!(!fixture.click(estimate));
            fixture.reach("エラー: テスト入力に失敗しました。");
            fixture.reach("保存不可: 有効な見積もりが必要です。");
            let save = fixture.reach("G-code として保存…");
            assert!(!fixture.click(save));
            assert!(fixture.dialog.is_open());

            fixture.trees = Ok(vec![printable_box()]);
            let estimate = fixture.reach("見積もりを計算");
            assert!(!fixture.click(estimate));
            assert!(matches!(fixture.dialog.estimate, Some(Ok(_))));
            let save = fixture.reach("G-code として保存…");
            let (frame, _) = fixture.frame(vec![]);
            assert!(
                fixture
                    .visible(&frame, "保存不可: 有効な見積もりが必要です。")
                    .is_none()
            );
            assert!(
                fixture
                    .visible(&frame, "エラー: テスト入力に失敗しました。")
                    .is_none()
            );
            assert!(fixture.click(save));
            assert!(!fixture.dialog.is_open());
        }
    }

    #[test]
    fn gcode_estimate_and_save_remain_reachable_at_scaled_laptop_height() {
        estimate_and_save(480.);
    }

    #[test]
    fn gcode_report_does_not_hide_save_on_a_standard_height_window() {
        estimate_and_save(720.);
    }

    #[test]
    fn gcode_estimate_and_save_still_work_at_tall_window_height() {
        estimate_and_save(900.);
    }
}

#[cfg(test)]
mod paste_limit_tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect};
    use nodes::{
        model::{Graph, NodeId, NodeKind},
        script::MAX_SCRIPT_BYTES,
    };

    const ORIGINAL: &str = "; 残す文章";
    struct Editor {
        ctx: egui::Context,
        graph: Graph,
        id: NodeId,
    }

    impl Editor {
        fn new(kind: NodeKind) -> Self {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            let mut graph = Graph::default();
            let id = graph.add(kind, [0., 0.]).unwrap();
            graph.node_mut(id).unwrap().script = ORIGINAL.into();
            Self { ctx, graph, id }
        }

        fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 650.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = ui.button("別のボタン");
                        script_editor(ui, &mut self.graph, self.id);
                    });
                },
            )
        }

        fn click(&mut self, at: Pos2) {
            self.frame(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }

        fn paste(&mut self, into: Pos2, contents: String) -> egui::FullOutput {
            self.click(into);
            assert!(self.ctx.wants_keyboard_input());
            self.frame(vec![
                Event::Key {
                    key: Key::A,
                    physical_key: Some(Key::A),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND | Modifiers::CTRL,
                },
                Event::Paste(contents),
            ])
        }

        fn text(&self) -> &str {
            &self.graph.node(self.id).unwrap().script
        }
    }

    fn position(output: &egui::FullOutput, text: &str) -> Option<Pos2> {
        fn find(shape: &egui::Shape, text: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(shape) if shape.galley.text().contains(text) => {
                    Some(shape.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, text)),
                _ => None,
            }
        }
        output.shapes.iter().find_map(|shape| {
            find(&shape.shape, text).filter(|&point| shape.clip_rect.contains(point))
        })
    }

    #[test]
    fn oversized_ascii_paste_does_not_commit_its_valid_prefix_on_blur() {
        let mut editor = Editor::new(NodeKind::GcodeStart);
        let painted = editor.frame(vec![]);
        let input = position(&painted, ORIGINAL).unwrap();
        let outside = position(&painted, "別のボタン").unwrap();
        let valid_prefix = format!(";{}\n", "a".repeat(126)).repeat(MAX_SCRIPT_BYTES / 128);
        assert_eq!(valid_prefix.len(), MAX_SCRIPT_BYTES);
        assert!(nodes::gcode_job::validate_script(&valid_prefix).is_ok());
        editor.paste(input, format!("{valid_prefix}; 最後まで残す"));
        editor.click(outside);
        assert!(
            editor.text() == ORIGINAL,
            "committed {} bytes",
            editor.text().len()
        );
    }

    #[test]
    fn utf8_overflow_keeps_prior_script_and_corrected_paste_can_apply() {
        let mut editor = Editor::new(NodeKind::GcodeEnd);
        let painted = editor.frame(vec![]);
        let input = position(&painted, ORIGINAL).unwrap();
        let outside = position(&painted, "別のボタン").unwrap();
        let long = format!(";{}\n", "あ".repeat(80)).repeat(34);
        assert!(long.chars().count() < MAX_SCRIPT_BYTES && long.len() > MAX_SCRIPT_BYTES);
        editor.paste(input, long);
        editor.click(outside);
        assert!(
            editor.text() == ORIGINAL,
            "committed {} bytes",
            editor.text().len()
        );
        editor.paste(input, "; 修正できた".into());
        editor.click(outside);
        assert_eq!(editor.text(), "; 修正できた");
    }

    #[test]
    fn replacement_project_with_matching_node_id_and_script_drops_its_draft() {
        let mut editor = Editor::new(NodeKind::GcodeStart);
        let painted = editor.frame(vec![]);
        let input = position(&painted, ORIGINAL).unwrap();
        let draft = "; 前の作品の未保存文";
        editor.paste(input, draft.into());
        assert_eq!(editor.text(), ORIGINAL);

        let mut replacement = Graph::default();
        let replacement_id = replacement.add(NodeKind::GcodeStart, [0., 0.]).unwrap();
        assert_eq!(replacement_id, editor.id);
        replacement.node_mut(replacement_id).unwrap().script = ORIGINAL.into();
        script_project_changed(&editor.ctx);
        editor.graph = replacement;
        let replacing = editor.frame(vec![]);
        let outside = position(&replacing, "別のボタン").unwrap();
        assert!(position(&replacing, draft).is_none());
        editor.click(outside);
        assert_eq!(editor.text(), ORIGINAL);
    }

    #[test]
    fn local_undo_cannot_replace_a_script_just_restored_by_project_history() {
        use nodes::persistence::{History, Project};

        const APPLIED: &str = "; 前の版の文章";
        const RESTORED: &str = "; 履歴から戻した原文";
        let mut editor = Editor::new(NodeKind::GcodeStart);
        let painted = editor.frame(vec![]);
        let input = position(&painted, ORIGINAL).unwrap();
        let outside = position(&painted, "別のボタン").unwrap();
        editor.paste(input, APPLIED.into());
        editor.click(outside);
        assert_eq!(editor.text(), APPLIED);

        let mut previous = editor.graph.clone();
        previous.node_mut(editor.id).unwrap().script = RESTORED.into();
        let mut history = History::default();
        history.checkpoint_owned(Project::new("previous", previous));
        let mut current = Project::new("current", std::mem::take(&mut editor.graph));
        let replaced = history.undo_replacing(&mut current).unwrap();
        script_graph_restored(&editor.ctx, &replaced.graph, &current.graph);
        editor.graph = current.graph;

        let painted = editor.frame(vec![]);
        editor.click(position(&painted, RESTORED).unwrap());
        editor.frame(vec![Event::Key {
            key: Key::Z,
            physical_key: Some(Key::Z),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND | Modifiers::CTRL,
        }]);
        editor.click(outside);
        assert_eq!(editor.text(), RESTORED);
    }

    #[test]
    fn valid_script_at_the_byte_limit_can_commit_on_blur() {
        let mut editor = Editor::new(NodeKind::GcodeStart);
        let painted = editor.frame(vec![]);
        let input = position(&painted, ORIGINAL).unwrap();
        let outside = position(&painted, "別のボタン").unwrap();
        let valid = format!(";{}\n", "a".repeat(126)).repeat(MAX_SCRIPT_BYTES / 128);
        assert_eq!(valid.len(), MAX_SCRIPT_BYTES);
        editor.paste(input, valid.clone());
        editor.click(outside);
        assert!(editor.text() == valid, "expected exact, byte-limit script");
    }
}
