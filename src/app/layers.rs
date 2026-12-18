//! Session-local presentation layers. A membership identifies an entire preview
//! producer, not a mesh item or a persistent CAD object.
use nodes::model::{Graph, NodeId, NodeKind};
use std::collections::{BTreeMap, BTreeSet};

type LayerId = u64;
const DEFAULT_LAYER: LayerId = 0;
const MAX_LAYERS: usize = 4096;
const MAX_DEPTH: usize = 24;

#[derive(Clone, Debug)]
struct Layer {
    name: String,
    parent: Option<LayerId>,
    visible: bool,
    locked: bool,
    color: [u8; 3],
}

impl Layer {
    fn new(name: String, parent: Option<LayerId>) -> Self {
        Self {
            name,
            parent,
            visible: true,
            locked: false,
            color: [112, 173, 202],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Flags {
    visible: bool,
    locked: bool,
}

impl Flags {
    fn selectable(self) -> bool {
        self.visible && !self.locked
    }
}

struct LayerBook {
    layers: BTreeMap<LayerId, Layer>,
    membership: BTreeMap<NodeId, LayerId>,
    next_id: LayerId,
    graph_stamp: Option<(usize, NodeId)>,
}

impl Default for LayerBook {
    fn default() -> Self {
        Self {
            layers: BTreeMap::from([(DEFAULT_LAYER, Layer::new("既定".into(), None))]),
            membership: BTreeMap::new(),
            next_id: 1,
            graph_stamp: None,
        }
    }
}

impl LayerBook {
    fn valid_name(
        &self,
        name: &str,
        parent: Option<LayerId>,
        except: Option<LayerId>,
    ) -> Result<String, &'static str> {
        let name = name.trim();
        if name.is_empty()
            || name.chars().count() > 128
            || name.chars().any(|c| c.is_control() || c == '/')
        {
            return Err("名前は1〜128文字（/・制御文字を除く）にしてください。");
        }
        let normalized = name.to_lowercase();
        if self.layers.iter().any(|(&id, layer)| {
            Some(id) != except && layer.parent == parent && layer.name.to_lowercase() == normalized
        }) {
            return Err("同じ階層に同名のレイヤーがあります。");
        }
        Ok(name.to_owned())
    }

    fn depth(&self, id: LayerId) -> usize {
        let mut depth = 0;
        let mut current = self.layers.get(&id).and_then(|layer| layer.parent);
        while let Some(parent) = current {
            depth += 1;
            current = self.layers.get(&parent).and_then(|layer| layer.parent);
        }
        depth
    }

    fn add(&mut self, name: &str, parent: Option<LayerId>) -> Result<LayerId, &'static str> {
        if self.layers.len() >= MAX_LAYERS {
            return Err("レイヤー数の上限に達しました。");
        }
        if parent.is_some_and(|id| !self.layers.contains_key(&id) || self.depth(id) >= MAX_DEPTH) {
            return Err("親レイヤーが無効か、階層が深すぎます。");
        }
        let name = self.valid_name(name, parent, None)?;
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or("レイヤーIDの上限です。")?;
        self.layers.insert(id, Layer::new(name, parent));
        Ok(id)
    }

    fn rename(&mut self, id: LayerId, name: &str) -> Result<(), &'static str> {
        let parent = self.layers.get(&id).ok_or("レイヤーがありません。")?.parent;
        let name = self.valid_name(name, parent, Some(id))?;
        self.layers.get_mut(&id).expect("validated id").name = name;
        Ok(())
    }

    fn is_under(&self, id: LayerId, ancestor: LayerId) -> bool {
        let mut current = Some(id);
        while let Some(id) = current {
            if id == ancestor {
                return true;
            }
            current = self.layers.get(&id).and_then(|layer| layer.parent);
        }
        false
    }

    fn move_to(&mut self, id: LayerId, parent: Option<LayerId>) -> Result<bool, &'static str> {
        let layer = self.layers.get(&id).ok_or("レイヤーがありません。")?;
        if id == DEFAULT_LAYER {
            return Err("既定レイヤーは移動できません。");
        }
        if layer.parent == parent {
            return Ok(false);
        }
        if let Some(parent) = parent
            && (!self.layers.contains_key(&parent) || self.is_under(parent, id))
        {
            return Err("自分自身または子孫を親にできません。");
        }
        let old_depth = self.depth(id);
        let new_depth = parent.map_or(0, |parent| self.depth(parent) + 1);
        let subtree_depth = self
            .layers
            .keys()
            .filter(|&&child| self.is_under(child, id))
            .map(|&child| self.depth(child) - old_depth)
            .max()
            .unwrap_or(0);
        if new_depth + subtree_depth > MAX_DEPTH {
            return Err("移動先の階層が深すぎます。");
        }
        self.valid_name(&layer.name, parent, Some(id))?;
        self.layers.get_mut(&id).expect("validated id").parent = parent;
        Ok(true)
    }

    fn layer_of(&self, node: NodeId) -> LayerId {
        self.membership.get(&node).copied().unwrap_or(DEFAULT_LAYER)
    }

    fn assign(&mut self, graph: &Graph, nodes: &BTreeSet<NodeId>, layer: LayerId) -> bool {
        if !self.layers.contains_key(&layer) {
            return false;
        }
        let mut changed = false;
        // Scan the graph once rather than looking up every selected ID linearly.
        for node in graph.nodes.iter().filter(|node| nodes.contains(&node.id)) {
            if self.layer_of(node.id) == layer {
                continue;
            }
            if layer == DEFAULT_LAYER {
                self.membership.remove(&node.id);
            } else {
                self.membership.insert(node.id, layer);
            }
            changed = true;
        }
        changed
    }

    fn flags(&self, id: LayerId) -> Flags {
        let mut flags = Flags {
            visible: true,
            locked: false,
        };
        let mut current = Some(id);
        while let Some(id) = current {
            let Some(layer) = self.layers.get(&id) else {
                break;
            };
            flags.visible &= layer.visible;
            flags.locked |= layer.locked;
            current = layer.parent;
        }
        flags
    }

    fn set_flags(
        &mut self,
        ids: &BTreeSet<LayerId>,
        visible: Option<bool>,
        locked: Option<bool>,
    ) -> bool {
        let mut changed = false;
        for id in ids {
            if let Some(layer) = self.layers.get_mut(id) {
                if let Some(value) = visible {
                    changed |= layer.visible != value;
                    layer.visible = value;
                }
                if let Some(value) = locked {
                    changed |= layer.locked != value;
                    layer.locked = value;
                }
            }
        }
        changed
    }

    fn prune(&mut self, graph: &Graph) {
        // Normal edits never reuse IDs and add/remove changes either the count
        // or next_id. Document replacement and history restoration invalidate
        // the stamp explicitly. Avoid allocating an ID set on idle frames.
        let stamp = (graph.nodes.len(), graph.next_id);
        if self.graph_stamp == Some(stamp) {
            return;
        }
        self.graph_stamp = Some(stamp);
        if !self.membership.is_empty() {
            let live: BTreeSet<_> = graph.nodes.iter().map(|node| node.id).collect();
            self.membership.retain(|id, _| live.contains(id));
        }
    }

    fn rows(&self, query: &str) -> Vec<(LayerId, usize, String)> {
        let mut children: BTreeMap<Option<LayerId>, Vec<LayerId>> = BTreeMap::new();
        for (&id, layer) in &self.layers {
            children.entry(layer.parent).or_default().push(id);
        }
        let mut rows = Vec::new();
        let mut stack = Vec::new();
        if let Some(roots) = children.get(&None) {
            stack.extend(roots.iter().rev().map(|&id| (id, 0, String::new())));
        }
        let query = query.trim().to_lowercase();
        while let Some((id, depth, prefix)) = stack.pop() {
            let name = &self.layers[&id].name;
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            if query.is_empty() || path.to_lowercase().contains(&query) {
                rows.push((id, depth, path.clone()));
            }
            if let Some(ids) = children.get(&Some(id)) {
                stack.extend(
                    ids.iter()
                        .rev()
                        .map(|&child| (child, depth + 1, path.clone())),
                );
            }
        }
        rows
    }
}

/// The app owns this state, so presentation edits never change the graph,
/// evaluator revision, document dirty flag, or native persistence.
pub(super) struct Layers {
    book: LayerBook,
    pub(super) open: bool,
    chosen: BTreeSet<LayerId>,
    query: String,
    name: String,
    color: [u8; 3],
    message: String,
    move_source: Option<LayerId>,
}

impl Default for Layers {
    fn default() -> Self {
        Self {
            book: LayerBook::default(),
            open: false,
            chosen: BTreeSet::from([DEFAULT_LAYER]),
            query: String::new(),
            name: String::new(),
            color: [112, 173, 202],
            message: String::new(),
            move_source: None,
        }
    }
}

impl Layers {
    pub(super) fn visible(&self, id: NodeId) -> bool {
        self.book.flags(self.book.layer_of(id)).visible
    }

    pub(super) fn selectable(&self, id: NodeId) -> bool {
        self.book.flags(self.book.layer_of(id)).selectable()
    }

    // Only live nodes directly assigned to chosen layers are selected.
    // Keep canvas editing independent of the viewport layer policy.
    fn select_chosen_nodes(&self, graph: &Graph, selection: &mut BTreeSet<NodeId>) -> bool {
        let next: BTreeSet<_> = graph
            .nodes
            .iter()
            .filter(|node| {
                self.chosen.contains(&self.book.layer_of(node.id)) && self.selectable(node.id)
            })
            .map(|node| node.id)
            .collect();
        if *selection == next {
            return false;
        }
        *selection = next;
        true
    }

    pub(super) fn prune(&mut self, graph: &Graph) {
        self.book.prune(graph);
    }

    /// Graph history can reuse numeric IDs for unrelated nodes. Without a
    /// persistent object identity, never keep those assignments on restore.
    pub(super) fn graph_restored(&mut self) {
        self.book.membership.clear();
        self.book.graph_stamp = None;
    }

    fn one_chosen(&self) -> Option<LayerId> {
        if self.chosen.len() == 1 {
            self.chosen.iter().next().copied()
        } else {
            None
        }
    }

    fn refresh_chosen_fields(&mut self, previous: Option<LayerId>) {
        let selected = self.one_chosen();
        if selected == previous {
            return;
        }
        if let Some(layer) = selected.and_then(|id| self.book.layers.get(&id)) {
            self.name.clone_from(&layer.name);
            self.color = layer.color;
        }
    }

    /// Returns whether visibility, locking, membership, hierarchy, or the
    /// panel's node selection changed, so an in-flight viewport cage edit
    /// can be cancelled without touching the graph.
    pub(super) fn show(
        &mut self,
        ctx: &eframe::egui::Context,
        graph: &Graph,
        selection: &mut BTreeSet<NodeId>,
    ) -> bool {
        use eframe::egui::{self, Color32, RichText};
        if !self.open {
            return false;
        }
        let mut open = self.open;
        let mut changed = false;
        egui::Window::new("レイヤー管理")
            .id(egui::Id::new("scene_layers_session"))
            .open(&mut open)
            .default_width(460.)
            .show(ctx, |ui| {
                ui.label("この作品を開いている間のみ有効 · 保存・出力・ノード接続は変更しません。");
                ui.label(
                    "分類単位：生成元ノードの全出力。色は一覧用、ロックは3D選択・ケージ編集用。",
                );
                ui.label(
                    "親の非表示・ロックは子へ継承。ボタンは選択レイヤー自身の設定を変更します。",
                );
                ui.horizontal(|ui| {
                    ui.label("検索");
                    ui.text_edit_singleline(&mut self.query);
                    if ui.small_button("解除").clicked() {
                        self.query.clear();
                    }
                });
                let rows = self.book.rows(&self.query);
                let mut counts = BTreeMap::<LayerId, [usize; 3]>::new();
                for node in &graph.nodes {
                    let category = if node.baked.is_some() {
                        1
                    } else if node.kind == NodeKind::SubdCageEdit {
                        2
                    } else {
                        0
                    };
                    counts.entry(self.book.layer_of(node.id)).or_default()[category] += 1;
                }
                ui.label("生成 / 固定値 / ケージ編集（ノード数）");
                let previous_single = self.one_chosen();
                egui::ScrollArea::vertical()
                    .id_salt("layer_rows")
                    .max_height(260.)
                    .show_rows(ui, 26., rows.len(), |ui, range| {
                        for (id, depth, path) in &rows[range] {
                            let id = *id;
                            ui.push_id(id, |ui| {
                                let layer = &self.book.layers[&id];
                                let flags = self.book.flags(id);
                                let count = counts.get(&id).copied().unwrap_or_default();
                                ui.horizontal(|ui| {
                                    let mut checked = self.chosen.contains(&id);
                                    if ui.checkbox(&mut checked, "").changed() {
                                        if checked {
                                            self.chosen.insert(id);
                                        } else {
                                            self.chosen.remove(&id);
                                        }
                                    }
                                    ui.add_space((*depth).min(8) as f32 * 10.);
                                    let color = Color32::from_rgb(
                                        layer.color[0],
                                        layer.color[1],
                                        layer.color[2],
                                    );
                                    let label = RichText::new("■").color(color);
                                    ui.label(label);
                                    if ui
                                        .selectable_label(self.chosen.contains(&id), &layer.name)
                                        .on_hover_text(path)
                                        .clicked()
                                    {
                                        self.chosen = BTreeSet::from([id]);
                                        self.name = layer.name.clone();
                                        self.color = layer.color;
                                    }
                                    ui.label(format!("{}/{}/{}", count[0], count[1], count[2]));
                                    ui.label(if flags.visible {
                                        "表示"
                                    } else if layer.visible {
                                        "非表示 (親)"
                                    } else {
                                        "非表示"
                                    });
                                    ui.label(if layer.locked {
                                        "ロック"
                                    } else if flags.locked {
                                        "ロック (親)"
                                    } else {
                                        "解除"
                                    });
                                    ui.label(if flags.selectable() {
                                        "選択可"
                                    } else {
                                        "選択不可"
                                    })
                                    .on_hover_text(
                                        "実効状態：表示中かつ非ロックのときだけ3D選択可能",
                                    );
                                });
                            });
                        }
                    });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{} レイヤーを選択", self.chosen.len()));
                    if ui.small_button("検索結果を選択").clicked() {
                        self.chosen = rows.iter().map(|row| row.0).collect();
                    }
                    if ui.small_button("選択解除").clicked() {
                        self.chosen.clear();
                    }
                });
                self.refresh_chosen_fields(previous_single);
                ui.horizontal(|ui| {
                    for (label, visible, locked) in [
                        ("表示", Some(true), None),
                        ("非表示", Some(false), None),
                        ("ロック", None, Some(true)),
                        ("解除", None, Some(false)),
                    ] {
                        if ui
                            .add_enabled(!self.chosen.is_empty(), egui::Button::new(label))
                            .clicked()
                        {
                            changed |= self.book.set_flags(&self.chosen, visible, locked);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("名前");
                    ui.text_edit_singleline(&mut self.name);
                });
                ui.horizontal_wrapped(|ui| {
                    let parent = self.one_chosen();
                    let root = ui.button("新規レイヤー").clicked();
                    let child = ui
                        .add_enabled(parent.is_some(), egui::Button::new("子レイヤー"))
                        .clicked();
                    if root || child {
                        match self.book.add(&self.name, if child { parent } else { None }) {
                            Ok(id) => {
                                self.chosen = BTreeSet::from([id]);
                                self.name.clear();
                                self.message.clear();
                            }
                            Err(error) => self.message = error.into(),
                        }
                    }
                    if ui
                        .add_enabled(parent.is_some(), egui::Button::new("名称変更"))
                        .clicked()
                        && let Some(id) = parent
                    {
                        self.message = self
                            .book
                            .rename(id, &self.name)
                            .err()
                            .unwrap_or_default()
                            .into();
                    }
                });
                if let Some(source) = self.move_source {
                    ui.label(format!(
                        "移動元: {} · 移動先レイヤーを1つ選択",
                        self.book.layers[&source].name
                    ));
                    ui.horizontal_wrapped(|ui| {
                        let target = self.one_chosen();
                        let to_parent = ui
                            .add_enabled(target.is_some(), egui::Button::new("選択先の子へ"))
                            .clicked();
                        let to_root = ui.button("最上位へ").clicked();
                        if to_parent || to_root {
                            match self
                                .book
                                .move_to(source, if to_root { None } else { target })
                            {
                                Ok(did_change) => {
                                    changed |= did_change;
                                    self.move_source = None;
                                    let previous_single = self.one_chosen();
                                    self.chosen = BTreeSet::from([source]);
                                    self.refresh_chosen_fields(previous_single);
                                    self.message.clear();
                                }
                                Err(error) => self.message = error.into(),
                            }
                        }
                        if ui.button("移動を取消").clicked() {
                            self.move_source = None;
                        }
                    });
                } else if ui
                    .add_enabled(
                        self.one_chosen().is_some_and(|id| id != DEFAULT_LAYER),
                        egui::Button::new("親を変更…"),
                    )
                    .clicked()
                {
                    self.move_source = self.one_chosen();
                }
                ui.horizontal(|ui| {
                    ui.color_edit_button_srgb(&mut self.color);
                    if ui
                        .add_enabled(
                            !self.chosen.is_empty(),
                            egui::Button::new("選択レイヤーに色を設定"),
                        )
                        .clicked()
                    {
                        for id in &self.chosen {
                            if let Some(layer) = self.book.layers.get_mut(id) {
                                layer.color = self.color;
                            }
                        }
                    }
                });
                ui.separator();
                ui.label(format!("キャンバスで {} ノードを選択中", selection.len()));
                if ui
                    .add_enabled(
                        self.one_chosen().is_some() && !selection.is_empty(),
                        egui::Button::new("選択ノードをこのレイヤーへ"),
                    )
                    .clicked()
                    && let Some(id) = self.one_chosen()
                {
                    changed |= self.book.assign(graph, selection, id);
                }
                if ui
                    .add_enabled(
                        !selection.is_empty(),
                        egui::Button::new("選択ノードを既定に戻す"),
                    )
                    .clicked()
                {
                    changed |= self.book.assign(graph, selection, DEFAULT_LAYER);
                }
                if ui
                    .add_enabled(
                        !self.chosen.is_empty(),
                        egui::Button::new("選択レイヤーに直接属する選択可能ノードを選択"),
                    )
                    .clicked()
                {
                    changed |= self.select_chosen_nodes(graph, selection);
                }
                if !self.message.is_empty() {
                    ui.label(&self.message);
                }
            });
        self.open = open;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Use the actual window and painted controls, not direct selection/rename helpers.
    struct LayerPointer {
        ctx: eframe::egui::Context,
        time: f64,
        layers: Layers,
        graph: Graph,
        selection: BTreeSet<NodeId>,
    }

    impl LayerPointer {
        fn new(layers: Layers) -> Self {
            Self {
                ctx: eframe::egui::Context::default(),
                time: 0.0,
                layers,
                graph: Graph::default(),
                selection: BTreeSet::new(),
            }
        }

        fn frame(&mut self, events: Vec<eframe::egui::Event>) -> eframe::egui::FullOutput {
            use eframe::egui;
            self.time += 0.2;
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 900.0),
                    )),
                    focused: true,
                    time: Some(self.time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    self.layers.show(ctx, &self.graph, &mut self.selection);
                },
            )
        }

        fn click(&mut self, label: &str) {
            use eframe::egui::{Event, Modifiers, PointerButton, Pos2, Shape};

            fn center(shape: &Shape, label: &str) -> Option<Pos2> {
                match shape {
                    Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    Shape::Vec(items) => items.iter().find_map(|item| center(item, label)),
                    _ => None,
                }
            }

            let _ = self.frame(vec![]);
            let output = self.frame(vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| {
                    center(&shape.shape, label).filter(|&pos| shape.clip_rect.contains(pos))
                })
                .unwrap_or_else(|| panic!("control is not visible: {label}"));
            for pressed in [true, false] {
                let _ = self.frame(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
        }
    }

    #[test]
    fn layer_selection_clearing_default_does_not_discard_new_layer_draft() {
        let mut ui = LayerPointer::new(Layers {
            open: true,
            name: "新規外装".into(),
            query: "既定".into(),
            ..Layers::default()
        });

        ui.click("検索結果を選択");
        assert_eq!(ui.layers.one_chosen(), Some(DEFAULT_LAYER));
        assert_eq!(ui.layers.name, "新規外装");

        ui.click("選択解除");
        assert!(ui.layers.chosen.is_empty());
        ui.click("新規レイヤー");
        assert!(
            ui.layers
                .book
                .layers
                .values()
                .any(|layer| layer.name == "新規外装"),
            "clearing layer selection discarded a pending new-layer name"
        );
        assert_eq!(ui.layers.book.layers[&DEFAULT_LAYER].name, "既定");
    }

    #[test]
    fn layer_selection_search_does_not_rename_other_layer_with_previous_draft() {
        let mut layers = Layers {
            open: true,
            ..Layers::default()
        };
        let a = layers.book.add("外装", None).unwrap();
        let b = layers.book.add("内装", None).unwrap();
        let color = [61, 79, 191];
        layers.book.layers.get_mut(&b).unwrap().color = color;
        layers.chosen = BTreeSet::from([a]);
        layers.name = "外装の下書き".into();
        layers.query = "内装".into();
        let mut ui = LayerPointer::new(layers);

        ui.click("検索結果を選択");
        assert_eq!(ui.layers.one_chosen(), Some(b));
        ui.click("名称変更");

        assert_eq!(
            ui.layers.book.layers[&b].name, "内装",
            "wrong layer renamed"
        );
        assert_eq!(ui.layers.book.layers[&a].name, "外装");
        assert_eq!(ui.layers.color, color);
    }

    fn exercise_move_and_unchanged_rename(already_child: bool) {
        let mut layers = Layers {
            open: true,
            ..Layers::default()
        };
        let b = layers.book.add("内装", None).unwrap();
        let a = layers.book.add("外装", already_child.then_some(b)).unwrap();
        let source_color = [79, 61, 191];
        layers.book.layers.get_mut(&a).unwrap().color = source_color;
        layers.chosen = BTreeSet::from([a]);
        layers.name = "外装の下書き".into();
        let mut ui = LayerPointer::new(layers);

        ui.click("親を変更…");
        assert_eq!(ui.layers.move_source, Some(a));
        ui.click("内装");
        assert_eq!(ui.layers.one_chosen(), Some(b));
        ui.click("選択先の子へ");
        assert_eq!(ui.layers.book.layers[&a].parent, Some(b));
        assert_eq!(ui.layers.one_chosen(), Some(a));
        assert_eq!(ui.layers.move_source, None);
        ui.click("名称変更");

        assert_eq!(
            ui.layers.book.layers[&a].name, "外装",
            "move target's name leaked into reselected source"
        );
        assert_eq!(ui.layers.book.layers[&b].name, "内装");
        assert_eq!(ui.layers.color, source_color);
    }

    #[test]
    fn layer_selection_move_rebinds_draft_to_reselected_source() {
        exercise_move_and_unchanged_rename(false);
    }

    #[test]
    fn layer_selection_noop_move_rebinds_draft_to_reselected_source() {
        exercise_move_and_unchanged_rename(true);
    }

    #[test]
    fn hierarchy_inherits_flags_and_preserves_child_preferences() {
        let mut book = LayerBook::default();
        let parent = book.add("建築", None).unwrap();
        let child = book.add("外装", Some(parent)).unwrap();
        let ids = BTreeSet::from([parent]);
        book.set_flags(&ids, Some(false), Some(true));
        assert_eq!(
            book.flags(child),
            Flags {
                visible: false,
                locked: true
            }
        );
        book.set_flags(&BTreeSet::from([child]), Some(false), None);
        book.set_flags(&ids, Some(true), Some(false));
        assert_eq!(
            book.flags(child),
            Flags {
                visible: false,
                locked: false
            }
        );
    }

    #[test]
    fn names_are_unique_per_parent_and_search_uses_full_path() {
        let mut book = LayerBook::default();
        let a = book.add("Building", None).unwrap();
        let b = book.add("別棟", None).unwrap();
        assert!(book.add(" building ", None).is_err());
        let child = book.add("外装", Some(a)).unwrap();
        assert!(book.add("外装", Some(b)).is_ok());
        assert!(book.rename(child, "bad/name").is_err());
        assert_eq!(
            book.rows("BUILDING/外装"),
            vec![(child, 1, "Building/外装".into())]
        );
        assert!(book.rename(a, "別棟").is_err());
    }

    #[test]
    fn membership_never_edits_graph_and_restore_clears_reused_ids() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Number, [1., 0.]).unwrap();
        let original = graph.clone();
        let mut layers = Layers::default();
        let layer = layers.book.add("部品", None).unwrap();
        assert!(
            layers
                .book
                .assign(&graph, &BTreeSet::from([a, b, u64::MAX]), layer)
        );
        assert_eq!(layers.book.membership.len(), 2);
        assert!(!layers.book.assign(&graph, &BTreeSet::from([a]), layer));
        layers
            .book
            .set_flags(&BTreeSet::from([layer]), None, Some(true));
        assert!(layers.visible(a));
        assert!(!layers.selectable(a));
        assert_eq!(graph, original);
        graph.nodes.retain(|node| node.id != b);
        layers.prune(&graph);
        assert_eq!(layers.book.membership.len(), 1);
        layers.graph_restored();
        assert!(layers.selectable(a));
    }

    #[test]
    fn reparent_keeps_identity_and_rejects_cycles_and_sibling_conflicts() {
        let mut book = LayerBook::default();
        let a = book.add("A", None).unwrap();
        let b = book.add("B", None).unwrap();
        let child = book.add("child", Some(a)).unwrap();
        let grandchild = book.add("grandchild", Some(child)).unwrap();
        assert!(book.move_to(a, Some(grandchild)).is_err());
        assert!(book.move_to(DEFAULT_LAYER, Some(b)).is_err());
        let _duplicate = book.add("child", Some(b)).unwrap();
        assert!(book.move_to(child, Some(b)).is_err());
        assert_eq!(book.layers[&child].parent, Some(a));
        assert!(book.move_to(child, None).unwrap());
        assert_eq!(book.layers[&grandchild].parent, Some(child));
        assert_eq!(book.depth(grandchild), 1);
        book.set_flags(&BTreeSet::from([b]), Some(false), None);
        assert!(book.move_to(grandchild, Some(b)).unwrap());
        assert!(!book.flags(grandchild).visible);
    }

    #[test]
    fn bounded_depth_and_bulk_operations() {
        let mut book = LayerBook::default();
        let mut parent = None;
        for i in 0..=MAX_DEPTH {
            parent = Some(book.add(&format!("Layer {i}"), parent).unwrap());
        }
        assert!(book.add("overflow", parent).is_err());
        let ids = book.layers.keys().copied().collect();
        assert!(book.set_flags(&ids, Some(false), Some(true)));
        assert!(!book.set_flags(&ids, Some(false), Some(true)));
        assert!(
            book.layers
                .keys()
                .all(|&id| !book.flags(id).visible && book.flags(id).locked)
        );
    }
}

#[cfg(test)]
#[path = "layer_operation_fixtures.rs"]
mod layer_operation_fixtures;
