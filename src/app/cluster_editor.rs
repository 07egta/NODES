//! Definition-scoped canvas navigation. The live root graph is never replaced
//! by an inner graph; each accepted edit updates only its owning definition.
use crate::{canvas::GraphCanvas, theme};
use eframe::egui::{self, RichText};
use nodes::{
    annotations, cluster,
    model::{Graph, NodeId, NodeKind},
    persistence::{self, Project},
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Step {
    instance: NodeId,
    definition: u64,
}

/// Instance IDs are local to each graph; definition IDs alone do not establish
/// parentage. Resolve both at every level, including after undo/redo.
fn resolve<'a>(root: &'a Graph, path: &[Step]) -> Result<&'a Graph, String> {
    let mut graph = root;
    if path.len() > cluster::MAX_CLUSTER_DEPTH {
        return Err("部品の階層が深すぎます。".into());
    }
    for step in path {
        let node = graph
            .node(step.instance)
            .filter(|node| node.kind == NodeKind::Cluster && node.cluster == Some(step.definition))
            .ok_or("部品の参照が変更されました。")?;
        let def = root
            .clusters
            .iter()
            .find(|def| Some(def.id) == node.cluster)
            .ok_or("部品の定義が見つかりません。")?;
        graph = &def.graph;
    }
    Ok(graph)
}

fn child(root: &Graph, path: &[Step], id: NodeId) -> Result<Step, String> {
    let graph = resolve(root, path)?;
    let definition = graph
        .node(id)
        .filter(|node| node.kind == NodeKind::Cluster)
        .and_then(|node| node.cluster)
        .ok_or("部品を選択してください。")?;
    let step = Step {
        instance: id,
        definition,
    };
    let mut next = path.to_vec();
    next.push(step);
    if path.iter().any(|parent| parent.definition == definition) {
        return Err("循環する部品には入れません。".into());
    }
    resolve(root, &next)?;
    Ok(step)
}

/// Validate the edited graph including annotations, baked data and references,
/// then validate the root boundary with the replacement installed. Restore the
/// original on error. The format, exposed port order and all other definitions
/// are untouched.
fn commit_inner(root: &mut Graph, path: &[Step], mut candidate: Graph) -> Result<(), String> {
    let old = resolve(root, path)?;
    let step = path.last().ok_or("ホームは部品ではありません。")?;
    if !candidate.clusters.is_empty() {
        return Err("内部グラフに部品定義を保存できません。".into());
    }
    if *old == candidate && persistence::same_parameter_bits(old, &candidate) {
        return Ok(());
    }
    if candidate.nodes.len() > cluster::MAX_CLUSTER_NODES {
        return Err("部品のノード数の上限を超えています。".into());
    }
    // Validate inner baked data and annotations through the ordinary graph
    // validator. Definition copies exist only during this changed edit.
    // Legacy graphs can contain slots beyond a definition's declared inputs.
    // Do not silently create new wires to such slots in this editor.
    for node in &candidate.nodes {
        if node.kind != NodeKind::Cluster {
            continue;
        }
        let count = cluster::real_input_count(root, node);
        for (key, source) in &node.inputs {
            let existed = old.node(node.id).and_then(|n| n.inputs.get(key)) == Some(source);
            if !existed
                && !node
                    .kind
                    .spec()
                    .inputs
                    .iter()
                    .take(count)
                    .any(|s| s.key == key)
            {
                return Err("公開されていない部品の入力には接続できません。".into());
            }
        }
    }
    candidate.clusters.clone_from(&root.clusters);
    candidate.validate()?;
    candidate.clusters.clear();
    let index = root
        .clusters
        .iter()
        .position(|def| def.id == step.definition)
        .ok_or("部品の定義が見つかりません。")?;
    let original = std::mem::replace(&mut root.clusters[index].graph, candidate);
    if let Err(error) = root.validate() {
        root.clusters[index].graph = original;
        return Err(error);
    }
    Ok(())
}

/// Context-menu duplicate narrows the selection to the clicked node before
/// the fallible edit runs. Restore the pre-frame selection when that edit is
/// refused; a successful duplicate keeps selecting the new nodes.
fn apply_cluster_duplicate(
    selected: &mut BTreeSet<NodeId>,
    selection_before: BTreeSet<NodeId>,
    result: Result<BTreeSet<NodeId>, String>,
) -> Result<(), String> {
    match result {
        Ok(ids) => {
            *selected = ids;
            Ok(())
        }
        Err(message) => {
            *selected = selection_before;
            Err(message)
        }
    }
}

pub(super) struct ClusterEditor {
    path: Vec<Step>,
    canvas: GraphCanvas,
    pan: [f32; 2],
    zoom: f32,
    add_at: Option<[f32; 2]>,
    ime_composing: bool,
    /// Parent document metadata, captured once when the editor opens.
    parent: Option<Project>,
}

impl Default for ClusterEditor {
    fn default() -> Self {
        Self {
            path: Vec::new(),
            canvas: GraphCanvas::default(),
            pan: [32., 100.],
            zoom: 1.,
            add_at: None,
            ime_composing: false,
            parent: None,
        }
    }
}

impl ClusterEditor {
    pub(super) fn is_open(&self) -> bool {
        !self.path.is_empty()
    }

    pub(super) fn reset_canvas(&mut self) {
        self.canvas = GraphCanvas::default();
        self.canvas.fit_requested = true;
        self.pan = [32., 100.];
        self.zoom = 1.;
        self.add_at = None;
        self.ime_composing = false;
    }

    pub(super) fn clear(&mut self) {
        self.path.clear();
        self.parent = None;
        self.reset_canvas();
    }

    /// Open from the parent document, retaining its metadata for whole-project
    /// size checks without cloning the parent graph.
    pub(super) fn open(&mut self, project: &Project, id: NodeId) -> Result<(), String> {
        self.parent = Some(project.with_graph(Graph::default()));
        if let Err(error) = self.enter(&project.graph, id) {
            self.parent = None;
            return Err(error);
        }
        Ok(())
    }

    /// Undo/redo replaces the whole parent Project while the editor stays open.
    /// Refresh the metadata snapshot so size checks use the current document.
    pub(super) fn refresh_parent(&mut self, project: &Project) {
        if self.is_open() {
            self.parent = Some(project.with_graph(Graph::default()));
        }
    }

    #[cfg(test)]
    pub(super) fn parent_name(&self) -> Option<&str> {
        self.parent.as_ref().map(|parent| parent.name.as_str())
    }

    pub(super) fn enter(&mut self, root: &Graph, id: NodeId) -> Result<(), String> {
        let step = child(root, &self.path, id)?;
        self.path.push(step);
        self.reset_canvas();
        Ok(())
    }

    fn ascend(&mut self, depth: usize) {
        self.path.truncate(depth);
        self.reset_canvas();
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        root: &mut Graph,
        allowed: bool,
    ) -> Result<(), String> {
        if !allowed {
            self.ime_composing = false;
            // Canvas key handlers inspect input directly. Do not invoke them
            // behind a save picker or other modal, even in a disabled Ui.
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label("部品編集中 · ダイアログを閉じると編集を再開できます。");
            });
            return Ok(());
        }
        let mut view = match resolve(root, &self.path) {
            Ok(inner) => Project::new("部品編集", inner.clone()),
            Err(error) => {
                self.clear();
                ctx.request_repaint();
                return Err(error);
            }
        };
        view.pan = self.pan;
        view.zoom = self.zoom;

        let path = self.path.clone();
        let step = path.last().ok_or("部品の階層がありません。")?;
        let def = root
            .clusters
            .iter()
            .find(|def| def.id == step.definition)
            .ok_or("部品の定義が見つかりません。")?;
        let output = def.output;
        let port_labels: Vec<_> = def
            .inputs
            .iter()
            .enumerate()
            .flat_map(|(index, port)| {
                port.targets().map(move |(id, key)| {
                    format!("入力 {}: {} → #{id}/{key}", index + 1, port.label)
                })
            })
            .collect();
        // Keep composition state across frames, not only frames containing
        // an IME event. Match the root find dialog's keyboard precedence.
        let mut ime_event = false;
        ctx.input(|input| {
            if !input.raw.focused {
                self.ime_composing = false;
            }
            for event in &input.events {
                if let egui::Event::Ime(event) = event {
                    ime_event = true;
                    match event {
                        egui::ImeEvent::Preedit(text) => self.ime_composing = !text.is_empty(),
                        egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => {
                            self.ime_composing = false;
                        }
                        egui::ImeEvent::Enabled => {}
                    }
                }
            }
        });
        // Esc belongs first to text input, IME, popups and active wiring.
        let mut back = None;
        let escape_allowed = !ctx.wants_keyboard_input()
            && !ime_event
            && !self.ime_composing
            && !egui::Popup::is_any_open(ctx)
            && self.canvas.connecting.is_none()
            && ctx.input(|i| i.raw.focused && !i.pointer.any_down());
        if escape_allowed
            && ctx.input_mut(|input| {
                let mut fresh_escape = false;
                input.events.retain(|event| {
                    if let egui::Event::Key {
                        key: egui::Key::Escape,
                        modifiers,
                        pressed: true,
                        repeat,
                        ..
                    } = event
                        && modifiers.matches_logically(egui::Modifiers::NONE)
                    {
                        // A held key may cancel a wire first; only a fresh
                        // press should navigate to the parent after that.
                        fresh_escape |= !*repeat;
                        return false;
                    }
                    true
                });
                fresh_escape
            })
        {
            back = Some(path.len() - 1);
        }
        let mut enter = None;
        let mut error = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::canvas_bg()))
            .show(ctx, |ui| {
                ui.add_enabled_ui(allowed, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("ホーム").clicked() {
                            back = Some(0);
                        }
                        for (index, step) in path.iter().enumerate() {
                            ui.label("›");
                            if let Some(def) = root.clusters.iter().find(|d| d.id == step.definition) {
                                let label = short_name(&def.name);
                                let response = ui
                                    .add(egui::Button::new(label).truncate())
                                    .on_hover_text(&def.name);
                                if response.clicked() && index + 1 < path.len() {
                                    back = Some(index + 1);
                                }
                            }
                        }
                    });
                    ui.label(theme::small(
                        "部品定義を編集中（すべてのインスタンスに反映） · Esc: 一つ上 · Ctrl+S: 保存 · Ctrl+Z/Y: 元に戻す/やり直す",
                    ));
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("全体").clicked() {
                            self.canvas.fit_requested = true;
                        }
                        if self.canvas.selected.len() == 1
                            && let Some(&id) = self.canvas.selected.iter().next()
                            && view.graph.node(id).is_some_and(|n| n.kind == NodeKind::Cluster)
                            && ui.small_button("部品の中へ").clicked()
                        {
                            enter = Some(id);
                        }
                        ui.menu_button("ノード追加", |ui| {
                            egui::ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                                for &kind in NodeKind::all() {
                                    if kind == NodeKind::Cluster {
                                        continue;
                                    }
                                    if ui.button(kind.spec().label).clicked() {
                                        let at = self
                                            .add_at
                                            .take()
                                            .unwrap_or_else(|| self.canvas.center_for_add(&view));
                                        match view.graph.add(kind, at) {
                                            Ok(id) => self.canvas.select_only(id),
                                            Err(message) => error = Some(message),
                                        }
                                        ui.close();
                                    }
                                }
                            });
                        });
                        if self.add_at.is_some() && ui.small_button("追加位置を解除").clicked() {
                            self.add_at = None;
                        }
                    });
                    ui.collapsing("公開入出力（参照専用）", |ui| {
                        for label in &port_labels {
                            ui.label(label);
                        }
                        ui.label(format!("出力: #{output}"));
                    });
                    if self.canvas.selected.len() == 1
                        && let Some(&id) = self.canvas.selected.iter().next()
                        && let Some(node) = view.graph.node(id).cloned()
                    {
                        ui.push_id((&path, id), |ui| {
                            ui.collapsing("選択ノードの数値設定", |ui| {
                                ui.label(RichText::new(&node.name).strong());
                                if node.baked.is_none() {
                                    for (index, input) in node.kind.spec().inputs.iter().enumerate()
                                        .take(cluster::real_input_count(root, &node))
                                    {
                                        if node.inputs.contains_key(input.key)
                                            || cluster::input_needs_link(root, &node, index, input)
                                        {
                                            continue;
                                        }
                                        if let Some(default) = input.default {
                                            let control = super::inspector_numeric_spec(&view.graph, &node, input);
                                            let spec = control.as_ref().unwrap_or(input);
                                            let label = cluster::input_label(root, &node, index, input);
                                            ui.horizontal(|ui| {
                                                ui.label(label);
                                                if let Some(n) = view.graph.node_mut(id) {
                                                    super::inspector_numeric_parameter(ui, n, spec, default);
                                                }
                                            });
                                        }
                                    }
                                }
                            });
                        });
                    }
                    ui.separator();
                    self.canvas.allow_keyboard_zoom_once(!ctx.wants_keyboard_input());
                    let selection_before = self.canvas.selected.clone();
                    let outcome = self.canvas.show(ui, &mut view, None, true);
                    if let Some(message) = outcome.error {
                        error = Some(message);
                    }
                    if let Some(id) = outcome.delete
                        && let Err(message) = super::NodesApp::apply_canvas_delete(
                            &mut view.graph,
                            &mut self.canvas,
                            Some(id),
                        )
                    {
                        error = Some(message);
                    }
                    if outcome.duplicate {
                        let result = if let Some(parent) = self.parent.as_ref() {
                            nodes::graph_clipboard::duplicate_selection_in_cluster(
                                parent,
                                root,
                                step.definition,
                                &mut view.graph,
                                &self.canvas.selected,
                                [28., 28.],
                            )
                        } else {
                            Err("部品編集の親作品情報がありません".into())
                        };
                        if let Err(message) = apply_cluster_duplicate(
                            &mut self.canvas.selected,
                            selection_before.clone(),
                            result,
                        ) {
                            error = Some(message);
                        }
                    }
                    if outcome.toggle_off {
                        for node in &mut view.graph.nodes {
                            if self.canvas.selected.contains(&node.id) {
                                node.off = !node.off;
                            }
                        }
                    }
                    if outcome.group {
                        let ids: Vec<_> = self.canvas.selected.iter().copied().collect();
                        if let Err(message) = annotations::add_group(&mut view.graph, &ids, "グループ") {
                            error = Some(message);
                        }
                    }
                    if let Some(at) = outcome.add_note_at {
                        match annotations::add_note(&mut view.graph, "", at) {
                            Ok(index) => self.canvas.edit_note(index),
                            Err(message) => error = Some(message),
                        }
                    }
                    if let Some(at) = outcome.add_at {
                        self.add_at = Some(at);
                    }
                    if let Some((_, at)) = outcome.drop_wire {
                        self.add_at = Some(at);
                        error = Some("ノード追加から配置し、配線を接続してください。".into());
                    }
                    if outcome.bake
                        || outcome.unbake
                        || outcome.view_values
                        || outcome.help.is_some()
                        || outcome.help_index
                        || outcome.open_templates
                    {
                        error = Some("部品内の評価値・固定・辞書・作品例は未対応です。".into());
                    }
                });
            });
        self.pan = view.pan;
        self.zoom = view.zoom;
        if let Err(message) = commit_inner(root, &path, view.graph) {
            // The root still holds the previous valid graph. Reset transient
            // gestures/IDs rather than leaving a rejected wire or deletion selected.
            self.reset_canvas();
            ctx.request_repaint();
            return Err(format!("部品の編集を取り消しました: {message}"));
        }
        if let Some(depth) = back {
            self.ascend(depth);
            ctx.request_repaint();
        } else if let Some(id) = enter {
            self.enter(root, id)?;
            ctx.request_repaint();
        }
        error.map_or(Ok(()), Err)
    }
}

fn short_name(name: &str) -> String {
    let mut chars = name.chars();
    let mut short: String = chars.by_ref().take(24).collect();
    if chars.next().is_some() {
        short.push('…');
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::{
        cluster::ClusterDef,
        engine::Evaluator,
        model::{Tree, Value},
    };

    fn fixture() -> (Graph, NodeId, NodeId) {
        let mut inner = Graph::default();
        let number = inner.add(NodeKind::Number, [0., 0.]).unwrap();
        inner
            .node_mut(number)
            .unwrap()
            .params
            .insert("value".into(), 3.);
        let mut outer = Graph::default();
        let nested = outer.add(NodeKind::Cluster, [0., 0.]).unwrap();
        outer.node_mut(nested).unwrap().cluster = Some(10);
        let mut root = Graph {
            clusters: vec![
                ClusterDef {
                    id: 10,
                    name: "内側".into(),
                    graph: inner,
                    inputs: Vec::new(),
                    output: number,
                },
                ClusterDef {
                    id: 20,
                    name: "外側".into(),
                    graph: outer,
                    inputs: Vec::new(),
                    output: nested,
                },
            ],
            ..Graph::default()
        };
        let instance = cluster::instantiate(&mut root, 20, [0., 0.]).unwrap();
        let other = cluster::instantiate(&mut root, 10, [100., 0.]).unwrap();
        root.validate().unwrap();
        (root, instance, other)
    }

    #[test]
    fn nested_path_resolves_local_ids_and_jumps_to_parent_or_home() {
        let (root, instance, _) = fixture();
        let mut editor = ClusterEditor::default();
        editor.enter(&root, instance).unwrap();
        editor.enter(&root, 0).unwrap();
        assert_eq!(editor.path.len(), 2);
        assert_eq!(
            resolve(&root, &editor.path).unwrap().nodes[0].kind,
            NodeKind::Number
        );
        editor.ascend(1);
        assert_eq!(
            resolve(&root, &editor.path).unwrap().nodes[0].kind,
            NodeKind::Cluster
        );
        editor.ascend(0);
        assert!(!editor.is_open());
        assert_eq!(resolve(&root, &editor.path).unwrap(), &root);
    }

    #[test]
    fn accepted_edit_is_shared_and_persists_in_ordinary_project() {
        let (mut root, instance, other) = fixture();
        let mut editor = ClusterEditor::default();
        editor.enter(&root, instance).unwrap();
        editor.enter(&root, 0).unwrap();
        let mut edit = resolve(&root, &editor.path).unwrap().clone();
        edit.node_mut(0).unwrap().params.insert("value".into(), 7.);
        let root_nodes = root.nodes.clone();
        commit_inner(&mut root, &editor.path, edit).unwrap();
        editor.ascend(0);
        assert_eq!(root.nodes, root_nodes);
        let project = Project::new("nested", root);
        let bytes = persistence::encode_normal_copy(&project).unwrap();
        let loaded = persistence::decode_project(&bytes).unwrap();
        assert_eq!(project, loaded);
        let eval = Evaluator::default().evaluate(&loaded.graph, &|| false);
        for id in [instance, other] {
            let tree = eval.outputs[&id].as_ref().unwrap();
            assert_eq!(tree, &Tree::single(Value::Number(7.)));
        }
    }

    #[test]
    fn invalid_boundary_edit_rolls_back_and_stale_path_is_rejected() {
        let (mut root, instance, other) = fixture();
        let mut editor = ClusterEditor::default();
        editor.enter(&root, instance).unwrap();
        editor.enter(&root, 0).unwrap();
        let original = root.clone();
        let mut edit = resolve(&root, &editor.path).unwrap().clone();
        edit.remove(0);
        assert!(commit_inner(&mut root, &editor.path, edit).is_err());
        assert_eq!(root, original);
        let retarget = root.node(other).unwrap().cluster;
        root.node_mut(instance).unwrap().cluster = retarget;
        assert!(resolve(&root, &editor.path).is_err());
    }

    fn input_frame(
        ctx: &egui::Context,
        root: &mut Graph,
        editor: &mut ClusterEditor,
        events: Vec<egui::Event>,
        allowed: bool,
    ) {
        let _ = ctx.run(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 700.),
                )),
                events,
                ..Default::default()
            },
            |ctx| editor.show(ctx, root, allowed).unwrap(),
        );
    }

    fn escape_event(pressed: bool) -> egui::Event {
        egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn escape_frame(
        ctx: &egui::Context,
        root: &mut Graph,
        editor: &mut ClusterEditor,
        pressed: bool,
    ) {
        input_frame(ctx, root, editor, vec![escape_event(pressed)], true);
    }

    #[test]
    fn escape_cancels_wire_before_ascending_one_level() {
        let (mut root, instance, _) = fixture();
        let mut editor = ClusterEditor::default();
        editor.enter(&root, instance).unwrap();
        editor.enter(&root, 0).unwrap();
        let ctx = egui::Context::default();
        editor.canvas.connecting = Some(0);
        escape_frame(&ctx, &mut root, &mut editor, true);
        assert_eq!(editor.path.len(), 2);
        assert!(editor.canvas.connecting.is_none());
        escape_frame(&ctx, &mut root, &mut editor, false);
        escape_frame(&ctx, &mut root, &mut editor, true);
        assert_eq!(editor.path.len(), 1);
        escape_frame(&ctx, &mut root, &mut editor, false);
        escape_frame(&ctx, &mut root, &mut editor, true);
        assert!(!editor.is_open());
    }

    #[test]
    fn held_escape_does_not_skip_cluster_breadcrumb_levels() {
        let (mut root, instance, _) = fixture();
        let original = root.clone();
        let mut editor = ClusterEditor::default();
        editor.enter(&root, instance).unwrap();
        editor.enter(&root, 0).unwrap();
        let ctx = egui::Context::default();

        escape_frame(&ctx, &mut root, &mut editor, true);
        assert_eq!(editor.path.len(), 1);
        // egui recognizes the still-down Escape as a repeat.
        escape_frame(&ctx, &mut root, &mut editor, true);
        assert_eq!(editor.path.len(), 1);
        escape_frame(&ctx, &mut root, &mut editor, false);
        escape_frame(&ctx, &mut root, &mut editor, true);
        assert!(!editor.is_open());
        assert_eq!(root, original);
    }

    #[test]
    fn held_escape_cancels_cluster_wire_without_ascending_on_repeat() {
        let (mut root, instance, _) = fixture();
        let original = root.clone();
        let mut editor = ClusterEditor::default();
        editor.enter(&root, instance).unwrap();
        editor.enter(&root, 0).unwrap();
        let ctx = egui::Context::default();
        editor.canvas.connecting = Some(0);

        escape_frame(&ctx, &mut root, &mut editor, true);
        assert!(editor.canvas.connecting.is_none());
        assert_eq!(editor.path.len(), 2);
        escape_frame(&ctx, &mut root, &mut editor, true);
        assert_eq!(editor.path.len(), 2);
        escape_frame(&ctx, &mut root, &mut editor, false);
        escape_frame(&ctx, &mut root, &mut editor, true);
        assert_eq!(editor.path.len(), 1);
        assert_eq!(root, original);
    }

    #[test]
    fn escape_during_composition_and_modal_does_not_change_hierarchy() {
        let (mut root, instance, _) = fixture();
        let mut editor = ClusterEditor::default();
        editor.enter(&root, instance).unwrap();
        editor.enter(&root, 0).unwrap();
        let ctx = egui::Context::default();
        input_frame(
            &ctx,
            &mut root,
            &mut editor,
            vec![egui::Event::Ime(egui::ImeEvent::Preedit("部品".into()))],
            true,
        );
        assert!(editor.ime_composing);
        escape_frame(&ctx, &mut root, &mut editor, true);
        assert_eq!(editor.path.len(), 2);
        escape_frame(&ctx, &mut root, &mut editor, false);
        input_frame(
            &ctx,
            &mut root,
            &mut editor,
            vec![egui::Event::Ime(egui::ImeEvent::Disabled)],
            true,
        );
        assert!(!editor.ime_composing);
        input_frame(
            &ctx,
            &mut root,
            &mut editor,
            vec![escape_event(true)],
            false,
        );
        assert_eq!(editor.path.len(), 2);
        escape_frame(&ctx, &mut root, &mut editor, false);
        escape_frame(&ctx, &mut root, &mut editor, true);
        assert_eq!(editor.path.len(), 1);
    }

    fn assert_parent_metadata(editor: &ClusterEditor, project: &Project) {
        let parent = editor.parent.as_ref().expect("parent metadata snapshot");
        assert_eq!(parent.schema_version, project.schema_version);
        assert_eq!(parent.name, project.name);
        assert_eq!(parent.pan, project.pan);
        assert_eq!(parent.zoom, project.zoom);
        assert_eq!(parent.controls, project.controls);
        assert_eq!(parent.cad_scene, project.cad_scene);
        assert!(parent.graph.nodes.is_empty());
        assert!(parent.graph.clusters.is_empty());
    }

    #[test]
    fn open_and_refresh_parent_track_parent_metadata_while_open() {
        let (root, instance, _) = fixture();
        let mut project = Project::new("変更前", root);
        project.pan = [12., 34.];
        project.zoom = 2.;
        project.controls = vec![instance];

        let mut editor = ClusterEditor::default();
        editor.refresh_parent(&project);
        assert!(editor.parent.is_none());

        editor.open(&project, instance).unwrap();
        assert_parent_metadata(&editor, &project);
        assert_eq!(editor.parent_name(), Some("変更前"));

        project.name = "変更後".into();
        project.pan = [56., 78.];
        project.zoom = 1.5;
        project.controls.clear();
        editor.refresh_parent(&project);
        assert_parent_metadata(&editor, &project);
        assert_eq!(editor.parent_name(), Some("変更後"));

        editor.clear();
        assert!(editor.parent.is_none());
        editor.refresh_parent(&project);
        assert!(editor.parent.is_none());

        let mut rejected = ClusterEditor::default();
        assert!(rejected.open(&project, 999_999).is_err());
        assert!(rejected.parent.is_none());
    }

    #[test]
    fn names_are_truncated_on_character_boundaries() {
        let name = "長".repeat(30);
        let label = short_name(&name);
        assert_eq!(label.chars().count(), 25);
        assert!(label.ends_with('…'));
        assert_eq!(short_name("短い"), "短い");
    }

    #[test]
    fn refused_cluster_duplicate_restores_selection_from_before_canvas_action() {
        let previous = BTreeSet::<NodeId>::from([1, 2]);
        let mut selected = BTreeSet::<NodeId>::from([3]);
        let result = apply_cluster_duplicate(&mut selected, previous.clone(), Err("8 MB".into()));
        assert!(result.is_err());
        assert_eq!(selected, previous);
    }

    #[test]
    fn accepted_cluster_duplicate_keeps_new_node_selection() {
        let mut selected = BTreeSet::<NodeId>::from([1, 2]);
        let selection_before = selected.clone();
        let fresh = BTreeSet::<NodeId>::from([7, 8]);
        apply_cluster_duplicate(&mut selected, selection_before, Ok(fresh.clone())).unwrap();
        assert_eq!(selected, fresh);
    }
}
