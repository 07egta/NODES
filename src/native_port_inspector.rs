//! Opt-in read-only viewer for v3 connection metadata. No evaluation or editing.
use eframe::egui;
use nodes::model::{InputSpec, NodeId, NodeKind};
use nodes::multi_port::native_file::NativePortProject;
use nodes::multi_port::native_inspect::inspect_node_wire_indices;
use nodes::multi_port::{OutputPort, PRIMARY_PORT, PortRef, declared_outputs};
use nodes::persistence::ports::native::open_v3_read_only as open;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

struct Details {
    output_is_fixed: bool,
    outputs: Vec<OutputPort>,
    outgoing_by_output: Vec<usize>,
    declared_inputs: Vec<(InputSpec, usize)>,
    incoming: Vec<usize>,
    incoming_positions: Vec<(usize, usize)>,
    source_output_labels: std::collections::BTreeMap<PortRef, &'static str>,
    target_input_labels:
        std::collections::BTreeMap<NodeId, std::collections::BTreeMap<&'static str, &'static str>>,
    outgoing: Vec<usize>,
}

struct View {
    document: NativePortProject,
    selected: Option<NodeId>,
    // Indices are scoped to the immutable snapshot loaded by this view.
    followed_wire: Option<(usize, NodeId)>,
    details_scroll_y: f32,
    details_scroll_max_y: Option<f32>,
    details: Option<Result<Details, String>>,
    search: SidebarSearch,
}

#[derive(Default)]
struct SidebarSearch {
    query: String,
    matches: Vec<usize>,
    composing: bool,
}

fn normalize_sidebar_search(text: &str) -> String {
    text.trim()
        .chars()
        .flat_map(|ch| {
            let ascii = match ch {
                '\u{ff01}'..='\u{ff5e}' => char::from_u32(ch as u32 - 0xfee0).unwrap_or(ch),
                _ => ch,
            };
            ascii.to_lowercase()
        })
        .collect()
}

impl View {
    fn select(&mut self, id: NodeId) {
        if self.selected == Some(id) {
            return;
        }
        self.selected = Some(id);
        self.details_scroll_y = 0.;
        self.details_scroll_max_y = None;
        let graph = &self.document.graph;
        self.details = Some(inspect_node_wire_indices(graph, id).map(|detail| {
            let mut counts = std::collections::BTreeMap::new();
            for &index in &detail.outgoing {
                let endpoint = graph.wires()[index].from;
                *counts.entry(endpoint.port).or_insert(0usize) += 1;
            }
            // The visually sorted output index need not match the stored
            // endpoint ID. Keep these counts in the display order only now.
            let outgoing_by_output = detail
                .outputs
                .iter()
                .map(|port| counts.get(&port.id).copied().unwrap_or(0))
                .collect();
            let mut incoming_by_key = std::collections::BTreeMap::new();
            let mut ordinals = Vec::with_capacity(detail.incoming.len());
            for &index in &detail.incoming {
                let count = incoming_by_key
                    .entry(graph.wires()[index].input.as_str())
                    .or_insert(0usize);
                *count += 1;
                ordinals.push(*count);
            }
            let incoming_positions = detail
                .incoming
                .iter()
                .zip(ordinals)
                .map(|(&index, position)| {
                    (
                        position,
                        incoming_by_key[graph.wires()[index].input.as_str()],
                    )
                })
                .collect();
            let declared_inputs = detail
                .node
                .kind
                .spec()
                .inputs
                .iter()
                .map(|spec| (*spec, incoming_by_key.get(spec.key).copied().unwrap_or(0)))
                .collect();
            // Collect only endpoints referenced by these rows. A single node
            // scan resolves declaration labels by persistent node/port IDs, never
            // by visible position or by a port number shared with another node.
            let mut touched_sources =
                std::collections::BTreeMap::<_, std::collections::BTreeSet<_>>::new();
            for &index in detail.incoming.iter().chain(&detail.outgoing) {
                let from = graph.wires()[index].from;
                touched_sources
                    .entry(from.node)
                    .or_default()
                    .insert(from.port);
            }
            let mut source_output_labels = std::collections::BTreeMap::new();
            for node in &graph.metadata().nodes {
                let Some(ports) = touched_sources.get(&node.id) else {
                    continue;
                };
                if let Some(extra) = graph.extra_outputs().get(&node.id) {
                    for port in extra.iter().filter(|port| ports.contains(&port.id)) {
                        source_output_labels.insert(
                            PortRef {
                                node: node.id,
                                port: port.id,
                            },
                            port.label,
                        );
                    }
                }
                if ports.contains(&PRIMARY_PORT)
                    && node.kind == NodeKind::ListItem
                    && node.baked.is_none()
                {
                    source_output_labels
                        .entry(PortRef::primary(node.id))
                        .or_insert("i");
                }
                for port in declared_outputs(node.kind)
                    .into_iter()
                    .filter(|port| ports.contains(&port.id))
                {
                    source_output_labels
                        .entry(PortRef {
                            node: node.id,
                            port: port.id,
                        })
                        .or_insert(port.label);
                }
            }
            let touched_targets: std::collections::BTreeSet<_> = detail
                .incoming
                .iter()
                .chain(detail.outgoing.iter())
                .map(|&i| graph.wires()[i].to)
                .collect();
            let target_input_labels = graph
                .metadata()
                .nodes
                .iter()
                .filter(|n| touched_targets.contains(&n.id))
                .map(|n| {
                    (
                        n.id,
                        n.kind
                            .spec()
                            .inputs
                            .iter()
                            .filter(|spec| !spec.label.eq_ignore_ascii_case(spec.key))
                            .map(|spec| (spec.key, spec.label))
                            .collect(),
                    )
                })
                .collect();
            Details {
                source_output_labels,
                target_input_labels,
                output_is_fixed: detail.node.baked.is_some(),
                outputs: detail.outputs,
                declared_inputs,
                incoming: detail.incoming,
                incoming_positions,
                outgoing: detail.outgoing,
                outgoing_by_output,
            }
        }));
    }

    fn show(&mut self, ctx: &egui::Context) {
        let mut selected = None;
        egui::SidePanel::left("native-nodes")
            .default_width(205.)
            .min_width(155.)
            .resizable(true)
            .show(ctx, |ui| {
                ui.heading("ノード");
                let nodes = &self.document.graph.metadata().nodes;
                if nodes.is_empty() {
                    ui.label("ノードがありません。");
                    return;
                }
                let search_id = egui::Id::new("native-v3-node-search");
                let focused = ui.memory(|m| m.has_focus(search_id));
                let (fresh_enter, ime_event) = ui.input(|input| {
                    let mut fresh = false;
                    let mut ime = false;
                    if !focused {
                        self.search.composing = false;
                    }
                    for event in &input.events {
                        match event {
                            egui::Event::Key {
                                key: egui::Key::Enter,
                                pressed: true,
                                repeat: false,
                                modifiers,
                                ..
                            } if *modifiers == egui::Modifiers::NONE => fresh = true,
                            egui::Event::Ime(e) if focused => {
                                ime = true;
                                match e {
                                    egui::ImeEvent::Preedit(mark) => {
                                        self.search.composing = !mark.is_empty()
                                    }
                                    egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => {
                                        self.search.composing = false
                                    }
                                    egui::ImeEvent::Enabled => {}
                                }
                            }
                            _ => {}
                        }
                    }
                    (fresh, ime)
                });
                let label = ui.label("ノード検索");
                let (change, cleared_search) = ui
                    .horizontal_wrapped(|ui| {
                        let edited = ui
                            .add(
                                egui::TextEdit::singleline(&mut self.search.query)
                                    .id(search_id)
                                    .return_key(None)
                                    .hint_text("ノード名または #番号")
                                    .char_limit(96)
                                    .desired_width((ui.available_width() - 20.).clamp(100., 170.)),
                            )
                            .labelled_by(label.id)
                            .changed();
                        let cleared =
                            !self.search.query.is_empty() && ui.button("絞り込みを解除").clicked();
                        if cleared {
                            self.search.query.clear();
                            ui.memory_mut(|m| m.request_focus(search_id));
                        }
                        (edited || cleared, cleared)
                    })
                    .inner;
                let active = !self.search.query.trim().is_empty();
                if change {
                    let q = normalize_sidebar_search(&self.search.query);
                    self.search.matches.clear();
                    if !q.is_empty() {
                        let exact = q.strip_prefix('#').map(|term| term.parse::<NodeId>().ok());
                        for (index, node) in nodes.iter().enumerate() {
                            let hit = match exact {
                                Some(id) => id == Some(node.id),
                                None => {
                                    normalize_sidebar_search(&node.name).contains(&q)
                                        || normalize_sidebar_search(node.kind.spec().label)
                                            .contains(&q)
                                }
                            };
                            if hit {
                                self.search.matches.push(index);
                            }
                        }
                    }
                }
                if active
                    && focused
                    && !change
                    && fresh_enter
                    && !ime_event
                    && !self.search.composing
                    && ui.memory(|m| m.has_focus(search_id))
                    && let Some(id) = normalize_sidebar_search(&self.search.query)
                        .strip_prefix('#')
                        .and_then(|digits| digits.parse::<NodeId>().ok())
                    && let [index] = self.search.matches.as_slice()
                    && nodes[*index].id == id
                {
                    selected = Some(id);
                }
                let count = if active {
                    self.search.matches.len()
                } else {
                    nodes.len()
                };
                if count == 0 {
                    ui.label("一致するノードがありません。");
                    return;
                }
                let mut scroll = egui::ScrollArea::vertical();
                let height = ui.spacing().interact_size.y;
                if change {
                    let offset = if cleared_search {
                        // A virtual list cannot scroll to a widget that was
                        // not laid out. Map the retained selection to its
                        // full-list index on explicit clear, exactly once.
                        self.selected
                            .and_then(|id| nodes.iter().position(|node| node.id == id))
                            .map_or(0., |index| {
                                let gap = ui.spacing().item_spacing.y;
                                let pitch = height + gap;
                                let viewport = ui.available_height().max(height);
                                let center = index as f32 * pitch - (viewport - height) / 2.;
                                let end = (nodes.len() as f32 * pitch - gap - viewport).max(0.);
                                center.clamp(0., end)
                            })
                    } else {
                        0.
                    };
                    scroll = scroll.vertical_scroll_offset(offset);
                }
                scroll.show_rows(ui, height, count, |ui, range| {
                    for index in range {
                        let node = &nodes[if active {
                            self.search.matches[index]
                        } else {
                            index
                        }];
                        let name = if node.name.is_empty() {
                            node.kind.spec().label
                        } else {
                            &node.name
                        };
                        let label = format!("#{}  {}", node.id, clip(name));
                        let response = ui
                            .push_id(node.id, |ui| {
                                ui.add(
                                    egui::Button::selectable(
                                        self.selected == Some(node.id),
                                        &label,
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&label)
                            })
                            .inner;
                        if response.clicked() {
                            selected = Some(node.id);
                        }
                    }
                });
            });
        if let Some(id) = selected {
            self.followed_wire = None;
            self.select(id);
        }
        // Search already requires a fresh Enter and tracks its IME state.
        // Preserve its raw repeat events; suppress repeats for wire buttons
        // after the sidebar has processed its own focus and interactions.
        if !ctx.memory(|m| m.has_focus(egui::Id::new("native-v3-node-search"))) {
            ctx.input_mut(|input| {
                input.events.retain(|event| {
                    !matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Enter,
                            pressed: true,
                            repeat: true,
                            ..
                        }
                    )
                })
            });
        }
        let mut peer = None;
        let mut return_to = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading(clip(&self.document.name));
            ui.label("読み取り専用 · 接続情報のみ");
            ui.separator();
            match &self.details {
                None => {
                    if self.document.graph.metadata().nodes.is_empty() {
                        ui.label("この作品には接続情報がありません。");
                    } else {
                        ui.label("左からノードを選んでください。");
                    }
                }
                Some(Err(error)) => {
                    ui.label(clip(error));
                }
                Some(Ok(d)) => {
                    if let Some((index, from)) = self.followed_wire {
                        let label = self.wire_caption(d, index);
                        // Keep the common short caption and Back on one row.
                        // At smaller widths the caption can wrap independently.
                        ui.horizontal_wrapped(|ui| {
                            if let Some(label) = &label {
                                let caption = format!("たどった接続: {label}");
                                let link = ui
                                    .add(
                                        egui::Label::new(egui::RichText::new(&caption).underline())
                                            .wrap()
                                            .sense(egui::Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("接続情報をコピー");
                                link.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button,
                                        link.enabled(),
                                        format!("接続情報をコピー: {label}"),
                                    )
                                });
                                if link.clicked() {
                                    ui.ctx().copy_text(label.clone());
                                }
                            }
                            if ui.button(format!("元のノード #{from} に戻る")).clicked() {
                                return_to = Some(from);
                            }
                        });
                    }
                    if d.output_is_fixed {
                        ui.label("出力を固定済み。入力は計算に使われません。");
                    }
                    ui.label(format!(
                        "出力 {} 件｜入力接続 {} 件｜出力接続 {} 件",
                        d.outputs.len(),
                        d.incoming.len(),
                        d.outgoing.len()
                    ));
                    ui.separator();
                    let height = ui
                        .text_style_height(&egui::TextStyle::Monospace)
                        .max(ui.spacing().interact_size.y + 2. * ui.spacing().button_padding.y);
                    let total = d.outputs.len()
                        + d.declared_inputs.len()
                        + d.incoming.len()
                        + d.outgoing.len();
                    let pitch = height + ui.spacing().item_spacing.y;
                    let content_height = total as f32 * pitch - ui.spacing().item_spacing.y;
                    let available = ui.available_height();
                    let mut page_shift = 0.;
                    if content_height > available {
                        let next = self
                            .details_scroll_max_y
                            .is_none_or(|end| end - self.details_scroll_y > 0.5);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(
                                    self.details_scroll_y > 0.5,
                                    egui::Button::new("詳細の前のページ"),
                                )
                                .clicked()
                            {
                                page_shift = -1.;
                            }
                            if ui
                                .add_enabled(next, egui::Button::new("詳細の次のページ"))
                                .clicked()
                            {
                                page_shift = 1.;
                            }
                        });
                    }
                    let viewport = ui.available_height().max(height);
                    let mut scroll = egui::ScrollArea::vertical().id_salt(self.selected);
                    if page_shift != 0. {
                        let page = (viewport / pitch).floor().max(1.) * pitch;
                        // egui clamps against the rendered content, not the estimated toolbar height.
                        scroll = scroll.vertical_scroll_offset(
                            (self.details_scroll_y + page_shift * page).max(0.),
                        );
                    }
                    let area = scroll.show_rows(ui, height, total, |ui, range| {
                        for i in range {
                            if let Some(port) = d.outputs.get(i) {
                                mono_row(
                                    ui,
                                    height,
                                    format!(
                                        "出力  {}  [ID {}]  接続 {} 件  {:?}",
                                        port.label, port.id, d.outgoing_by_output[i], port.kind
                                    ),
                                );
                            } else if let Some((input, count)) =
                                d.declared_inputs.get(i - d.outputs.len())
                            {
                                mono_row(
                                    ui,
                                    height,
                                    format!(
                                        "入力端子  {}  [{}]  配線 {} 件  {:?}",
                                        input.label, input.key, count, input.kind
                                    ),
                                );
                            } else {
                                let j = i - d.outputs.len() - d.declared_inputs.len();
                                let (name, index, incoming) =
                                    if let Some(&index) = d.incoming.get(j) {
                                        let (position, count) = d.incoming_positions[j];
                                        (format!("入力 {position}/{count}"), index, true)
                                    } else {
                                        ("接続".to_owned(), d.outgoing[j - d.incoming.len()], false)
                                    };
                                let Some(caption) = self.wire_caption(d, index) else {
                                    continue;
                                };
                                let wire = &self.document.graph.wires()[index];
                                let target = if incoming { wire.from.node } else { wire.to };
                                let label = format!("{name}  {caption}");
                                let response = ui
                                    .push_id(
                                        ("navigate-wire", self.selected, index, incoming),
                                        |ui| {
                                            fixed_row(
                                                ui,
                                                height,
                                                egui::Button::new(
                                                    egui::RichText::new(&label).monospace(),
                                                )
                                                .truncate()
                                                .frame(true)
                                                .frame_when_inactive(false),
                                            )
                                        },
                                    )
                                    .inner
                                    .on_hover_text(format!("ノード #{} を表示\n{label}", target))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if response.clicked() {
                                    peer = Some((target, index));
                                }
                            }
                        }
                    });
                    let scroll_max_y = (area.content_size.y - area.inner_rect.height()).max(0.);
                    if self.details_scroll_max_y != Some(scroll_max_y)
                        || self.details_scroll_y != area.state.offset.y
                    {
                        ctx.request_repaint();
                    }
                    self.details_scroll_max_y = Some(scroll_max_y);
                    self.details_scroll_y = area.state.offset.y;
                }
            }
        });
        if let Some(from) = return_to {
            self.followed_wire = None;
            self.select(from);
            ctx.request_repaint();
        } else if let Some((id, index)) = peer {
            let from = self.selected;
            self.select(id);
            self.followed_wire = from.map(|from| (index, from));
            ctx.request_repaint();
        }
    }

    fn wire_caption(&self, details: &Details, index: usize) -> Option<String> {
        let wire = self.document.graph.wires().get(index)?;
        let endpoint = match details.source_output_labels.get(&wire.from) {
            Some(label) => format!("#{}:{label} [ID {}]", wire.from.node, wire.from.port),
            None => format!("#{}:{}", wire.from.node, wire.from.port),
        };
        let key = clip(&wire.input);
        let target = details
            .target_input_labels
            .get(&wire.to)
            .and_then(|labels| labels.get(wire.input.as_str()))
            .map(|label| format!("{} [{key}]", clip(label)))
            .unwrap_or(key);
        Some(format!("{endpoint} → #{}:{target}", wire.to))
    }
}

fn fixed_row(ui: &mut egui::Ui, height: f32, widget: impl egui::Widget) -> egui::Response {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::top_down_justified(egui::Align::Min),
        |ui| {
            ui.set_min_height(height);
            ui.add(widget)
        },
    )
    .inner
}

fn mono_row(ui: &mut egui::Ui, height: f32, label: String) {
    fixed_row(
        ui,
        height,
        egui::Label::new(egui::RichText::new(&label).monospace()).truncate(),
    )
    .on_hover_text(label);
}

fn clip(text: &str) -> String {
    const LIMIT: usize = 60;
    let mut chars = text
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch });
    let mut shown: String = chars.by_ref().take(LIMIT).collect();
    if chars.next().is_some() {
        shown.push('…');
    }
    shown
}

enum State {
    Loading(mpsc::Receiver<Result<NativePortProject, String>>),
    Ready(Box<View>),
    Error(String),
}

struct Inspector(State, String);

fn source_basename(path: &Path) -> String {
    let Some(name) = path.file_name() else {
        return "ファイル名なし".into();
    };
    name.to_string_lossy()
        .chars()
        .take(255)
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

impl Inspector {
    fn start(path: PathBuf, ctx: egui::Context) -> Self {
        let source_name = source_basename(&path);
        let (tx, rx) = mpsc::sync_channel(1);
        match std::thread::Builder::new()
            .name("nodes-v3-inspect-open".into())
            .spawn(move || {
                let _ = tx.send(open(&path));
                ctx.request_repaint();
            }) {
            Ok(_) => Self(State::Loading(rx), source_name),
            Err(_) => Self(
                State::Error("作品の読み込みを開始できませんでした。".into()),
                source_name,
            ),
        }
    }
}

impl eframe::App for Inspector {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("native-source-name").show(ctx, |ui| {
            let label = format!("ファイル: {}", self.1);
            ui.add(egui::Label::new(&label).truncate())
                .on_hover_text(label);
        });
        if let State::Loading(rx) = &self.0 {
            self.0 = match rx.try_recv() {
                Ok(Ok(document)) => State::Ready(Box::new(View {
                    document,
                    selected: None,
                    followed_wire: None,
                    details_scroll_y: 0.,
                    details_scroll_max_y: None,
                    details: None,
                    search: Default::default(),
                })),
                Ok(Err(error)) => State::Error(error),
                Err(mpsc::TryRecvError::Disconnected) => {
                    State::Error("作品を読み込めませんでした。".into())
                }
                Err(mpsc::TryRecvError::Empty) => {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.heading("作品を読み込んでいます");
                        ui.spinner();
                    });
                    return;
                }
            };
        }
        match &mut self.0 {
            State::Ready(view) => view.show(ctx),
            State::Error(error) => {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.heading("作品を開けませんでした");
                    ui.label(clip(error));
                });
            }
            State::Loading(_) => {}
        }
    }
}

pub(crate) fn launch(path: &Path, icon: egui::IconData) -> eframe::Result<()> {
    let path = path.to_owned();
    eframe::run_native(
        "NODES · 複数出力の接続確認",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([800., 540.])
                .with_min_inner_size([540., 360.])
                .with_icon(icon),
            renderer: eframe::Renderer::Glow,
            ..Default::default()
        },
        Box::new(move |cc| {
            crate::theme::configure(&cc.egui_ctx, crate::theme::Mode::Dark);
            Ok(Box::new(Inspector::start(path, cc.egui_ctx.clone())))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::clip;

    #[test]
    fn display_never_puts_project_text_on_more_than_one_row() {
        assert_eq!(clip("名称\n\tA\r"), "名称  A ");
        assert_eq!(clip(&"あ".repeat(61)), format!("{}…", "あ".repeat(60)));
    }

    #[test]
    fn source_basename_omits_parent_and_flattens_controls() {
        use std::path::Path;
        assert_eq!(
            super::source_basename(&Path::new("private-parent").join("作\n品.morph")),
            "作 品.morph"
        );
        assert_eq!(super::source_basename(Path::new("")), "ファイル名なし");
    }

    #[test]
    fn async_viewer_opens_valid_v3_and_refuses_old_or_bad_files_without_writes() {
        use super::{Inspector, State, egui};
        use eframe::App as _;
        use nodes::model::{Graph, NodeKind};
        use nodes::multi_port::{list_item, native_file::NativePortProject};
        use nodes::persistence::{Project, ports::native::save_copy};
        use std::{
            fs,
            path::{Path, PathBuf},
            thread,
            time::{Duration, Instant, SystemTime, UNIX_EPOCH},
        };

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-async-viewer-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
        fs::create_dir(&root.0).unwrap();
        let v3 = root.0.join("接続確認.morph");
        let peer = root.0.join("同じ名前の別作品.morph");
        let v1 = root.0.join("旧V1.morph");
        let v2 = root.0.join("旧V2.morph");
        let bad = root.0.join("破損.morph");
        let missing = root.0.join("未作成.morph");
        let sidecar = root.0.join(".nodes-backups");
        fs::create_dir(&sidecar).unwrap();
        let sentinel = sidecar.join("unchanged");
        fs::write(&sentinel, b"existing-backup").unwrap();
        fs::write(&v1, include_bytes!("../tests/fixtures/morph_1045_v1.morph")).unwrap();
        fs::write(
            &v2,
            include_bytes!("../tests/fixtures/morph_1045_native_fanin.morph"),
        )
        .unwrap();
        fs::write(&bad, b"not a project").unwrap();
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::ListItem, [0.; 2]).unwrap();
        let mut doc = NativePortProject::from_legacy(Project::new("起動確認", graph)).unwrap();
        list_item::resize(&mut doc.graph, id, (0, 0), (1, 1)).unwrap();
        save_copy(&v3, &doc).unwrap();
        save_copy(&peer, &doc).unwrap();

        let snapshot = |dir: &Path| {
            let mut paths: Vec<_> = fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            paths.sort();
            paths
        };
        let before_root = snapshot(&root.0);
        let before_sidecar = snapshot(&sidecar);
        let watched = [&v3, &peer, &v1, &v2, &bad, &sentinel];
        let original = watched.map(|p| fs::read(p).unwrap());
        for (path, valid) in [
            (&v3, true),
            (&peer, true),
            (&v1, false),
            (&v2, false),
            (&bad, false),
            (&missing, false),
        ] {
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let mut viewer = Inspector::start(path.clone(), ctx.clone());
            let mut frame = eframe::Frame::_new_kittest();
            let until = Instant::now() + Duration::from_secs(4);
            loop {
                let output = ctx.run(egui::RawInput::default(), |ctx| {
                    viewer.update(ctx, &mut frame)
                });
                fn has_label(shape: &egui::Shape, matches: &impl Fn(&str) -> bool) -> bool {
                    match shape {
                        egui::Shape::Text(text) => matches(text.galley.text()),
                        egui::Shape::Vec(children) => {
                            children.iter().any(|shape| has_label(shape, matches))
                        }
                        _ => false,
                    }
                }
                if !matches!(&viewer.0, State::Loading(_)) {
                    let expected =
                        format!("ファイル: {}", path.file_name().unwrap().to_string_lossy());
                    assert!(
                        output
                            .shapes
                            .iter()
                            .any(|item| has_label(&item.shape, &|label| label == expected)),
                        "selected source basename was not painted: {expected}"
                    );
                    let root_label = root.0.to_string_lossy();
                    let exposing = format!("ファイル: {root_label}");
                    assert!(
                        !output
                            .shapes
                            .iter()
                            .any(|item| has_label(&item.shape, &|label| label
                                .starts_with(&exposing)))
                    );
                }
                match (&viewer.0, valid) {
                    (State::Ready(view), true) => {
                        assert_eq!(view.document.name, "起動確認");
                        assert!(view.selected.is_none());
                        break;
                    }
                    (State::Error(err), false) => {
                        assert!(!err.is_empty());
                        let v3_only = "この確認画面は複数出力のV3作品専用です。";
                        if path == &v1 || path == &v2 {
                            assert_eq!(err, v3_only);
                        } else {
                            assert_ne!(err, v3_only);
                        }
                        break;
                    }
                    (State::Loading(_), _) if Instant::now() < until => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    _ => panic!("unexpected viewer result for {}", path.display()),
                }
            }
        }
        assert_eq!(watched.map(|p| fs::read(p).unwrap()), original);
        assert_eq!(snapshot(&root.0), before_root);
        assert_eq!(snapshot(&sidecar), before_sidecar);
        assert!(!missing.exists());
    }

    #[test]
    fn closing_viewer_does_not_replace_an_external_same_length_v3_update() {
        use super::{Inspector, State, egui};
        use eframe::App as _;
        use nodes::model::{Graph, NodeKind};
        use nodes::multi_port::{PortRef, list_item, native_file::NativePortProject};
        use nodes::persistence::{Project, ports::native::save_copy};
        use std::{
            fs,
            path::{Path, PathBuf},
            thread,
            time::{Duration, Instant, SystemTime, UNIX_EPOCH},
        };

        fn ready(path: &Path) -> Inspector {
            let ctx = egui::Context::default();
            let mut viewer = Inspector::start(path.to_owned(), ctx.clone());
            let mut frame = eframe::Frame::_new_kittest();
            let until = Instant::now() + Duration::from_secs(4);
            loop {
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    viewer.update(ctx, &mut frame)
                });
                match &viewer.0 {
                    State::Ready(_) => return viewer,
                    State::Loading(_) if Instant::now() < until => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    State::Error(error) => panic!("V3 open failed: {error}"),
                    State::Loading(_) => panic!("V3 open timed out"),
                }
            }
        }
        fn read_first_input(viewer: &Inspector) -> &str {
            let State::Ready(view) = &viewer.0 else {
                panic!("viewer not ready")
            };
            &view.document.graph.wires()[0].input
        }

        let folder = std::env::temp_dir().join(format!(
            "nodes-v3-external-change-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&folder).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let cleanup = Cleanup(folder);
        let path = cleanup.0.join("元作品.morph");
        let sibling = cleanup.0.join("別の既存V2.morph");
        let v2 = include_bytes!("../tests/fixtures/morph_1045_native_fanin.morph");
        fs::write(&sibling, v2).unwrap();
        let backup_dir = cleanup.0.join(".nodes-backups");
        fs::create_dir(&backup_dir).unwrap();
        let sentinel = backup_dir.join("existing");
        fs::write(&sentinel, b"previous backup").unwrap();

        let mut graph = Graph::default();
        let list = graph.add(NodeKind::ListItem, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let mut document = NativePortProject::from_legacy(Project::new("外部変更", graph)).unwrap();
        list_item::resize(&mut document.graph, list, (0, 0), (1, 1)).unwrap();
        let source = PortRef {
            node: list,
            port: list_item::port_id(-1).unwrap(),
        };
        document.graph.connect(source, target, "a").unwrap();
        save_copy(&path, &document).unwrap();
        let opened = ready(&path);
        assert_eq!(read_first_input(&opened), "a");
        let original = fs::read(&path).unwrap();

        assert!(document.graph.disconnect(source, target, "a").unwrap());
        document.graph.connect(source, target, "b").unwrap();
        let replacement = cleanup.0.join("外部の一時ファイル.morph");
        save_copy(&replacement, &document).unwrap();
        let newer = fs::read(&replacement).unwrap();
        assert_ne!(newer, original);
        assert_eq!(newer.len(), original.len());
        fs::rename(&replacement, &path).unwrap();

        assert_eq!(read_first_input(&opened), "a");
        drop(opened);
        assert_eq!(fs::read(&path).unwrap(), newer);
        let reopened = ready(&path);
        assert_eq!(read_first_input(&reopened), "b");
        drop(reopened);
        assert_eq!(fs::read(&path).unwrap(), newer);
        assert_eq!(fs::read(&sibling).unwrap(), v2);
        assert_eq!(fs::read(&sentinel).unwrap(), b"previous backup");
        assert_eq!(fs::read_dir(&cleanup.0).unwrap().count(), 3);
        assert_eq!(fs::read_dir(backup_dir).unwrap().count(), 1);
    }

    #[test]
    fn selecting_native_nodes_paints_read_only_connection_metadata() {
        use super::{View, egui, open};
        use nodes::model::{Graph, NodeKind, Tree, Value};
        use nodes::multi_port::{
            DISPATCH_A_PORT, PortRef, X_PORT, list_item, native_file::NativePortProject,
        };
        use nodes::persistence::{Project, ports::native::save_copy};
        use std::{
            fs,
            time::{SystemTime, UNIX_EPOCH},
        };

        fn labels(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                egui::Shape::Vec(children) => {
                    for child in children {
                        labels(child, out);
                    }
                }
                _ => {}
            }
        }

        let directory = std::env::temp_dir().join(format!(
            "nodes-inspector-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&directory).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let cleanup = Cleanup(directory);
        let path = cleanup.0.join("端子.morph");
        let mut graph = Graph::default();
        let list = graph.add(NodeKind::ListItem, [0.; 2]).unwrap();
        let add = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let second_target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let literal = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let fixed = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let unwired = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let downstream = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let primary_target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let reroute_target = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let label_target = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        graph.connect(literal, fixed, "a").unwrap();
        graph
            .bake_node(fixed, &Tree::single(Value::Number(3.)))
            .unwrap();
        assert_eq!(
            graph
                .node(fixed)
                .unwrap()
                .baked
                .as_ref()
                .unwrap()
                .inputs
                .get("a"),
            Some(&literal)
        );
        graph.connect(fixed, downstream, "a").unwrap();
        let mut doc = NativePortProject::from_legacy(Project::new("端子確認", graph)).unwrap();
        list_item::resize(&mut doc.graph, list, (0, 0), (1, 1)).unwrap();
        let previous = PortRef {
            node: list,
            port: list_item::port_id(-1).unwrap(),
        };
        let next = PortRef {
            node: list,
            port: list_item::port_id(1).unwrap(),
        };
        doc.graph.connect(previous, add, "a").unwrap();
        assert_eq!(next.port, X_PORT, "the ordinary port shares the +1 ID");
        doc.graph
            .connect(
                PortRef {
                    node: point,
                    port: X_PORT,
                },
                add,
                "a",
            )
            .unwrap();
        doc.graph.connect(next, add, "b").unwrap();
        doc.graph
            .connect(PortRef::primary(list), reroute_target, "value")
            .unwrap();
        doc.graph
            .connect(PortRef::primary(list), primary_target, "a")
            .unwrap();
        doc.graph
            .connect(PortRef::primary(literal), primary_target, "b")
            .unwrap();
        doc.graph.connect(previous, second_target, "a").unwrap();
        doc.graph
            .connect(
                PortRef {
                    node: point,
                    port: X_PORT,
                },
                second_target,
                "a",
            )
            .unwrap();

        assert_eq!(DISPATCH_A_PORT, X_PORT);
        doc.graph
            .connect(
                PortRef {
                    node: point,
                    port: X_PORT,
                },
                label_target,
                "value",
            )
            .unwrap();
        doc.graph
            .connect(
                PortRef {
                    node: dispatch,
                    port: DISPATCH_A_PORT,
                },
                label_target,
                "value",
            )
            .unwrap();
        save_copy(&path, &doc).unwrap();
        let initial = fs::read(&path).unwrap();

        let mut view = View {
            document: open(&path).unwrap(),
            selected: None,
            followed_wire: None,
            details_scroll_y: 0.,
            details_scroll_max_y: None,
            details: None,
            search: Default::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let paint = |view: &mut View| {
            let mut result = Vec::new();
            // The first frame may measure the scroll rows. Inspect the next frame.
            for _ in 0..2 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(650., 600.),
                        )),
                        ..Default::default()
                    },
                    |ctx| view.show(ctx),
                );
                result.clear();
                for item in output.shapes {
                    labels(&item.shape, &mut result);
                }
            }
            result
        };
        fn row_center(shape: &egui::Shape, prefix: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text().starts_with(prefix) => {
                    Some(shape.visual_bounding_rect().center())
                }
                egui::Shape::Vec(children) => children.iter().find_map(|s| row_center(s, prefix)),
                _ => None,
            }
        }
        let click_node = |view: &mut View, id| {
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(650., 600.));
            let run = |view: &mut View, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(viewport),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ctx| view.show(ctx),
                )
            };
            let shapes = run(view, vec![]).shapes;
            let prefix = format!("#{id}  ");
            let position = shapes
                .iter()
                .find_map(|item| {
                    row_center(&item.shape, &prefix).filter(|p| item.clip_rect.contains(*p))
                })
                .expect("actual node row painted within viewport");
            for pressed in [true, false] {
                let _ = run(
                    view,
                    vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            assert_eq!(
                view.selected,
                Some(id),
                "real pointer selects the painted row"
            );
        };
        let idle = paint(&mut view);
        assert!(idle.iter().any(|s| s == "読み取り専用 · 接続情報のみ"));
        assert!(idle.iter().any(|s| s == "左からノードを選んでください。"));
        click_node(&mut view, list);
        let source = paint(&mut view);
        let author_label = format!("#{}:i [ID 0] → #{}:入力 [value]", list, reroute_target);
        assert!(
            source.contains(&format!("接続  {author_label}")),
            "a visible V3 wire must show the target declaration label and canonical key"
        );
        click_node(&mut view, label_target);
        let labelled = paint(&mut view);
        assert!(
            labelled.contains(&format!(
                "入力 1/2  #{point}:X [ID {X_PORT}] → #{label_target}:入力 [value]"
            )) && labelled.contains(&format!(
                "入力 2/2  #{dispatch}:A [ID {DISPATCH_A_PORT}] → #{label_target}:入力 [value]"
            )),
            "same numeric source ports must display their own published declaration"
        );
        assert!(
            !labelled
                .iter()
                .any(|row| row.contains(&format!("#{point}:A "))
                    || row.contains(&format!("#{dispatch}:X ")))
        );
        click_node(&mut view, reroute_target);
        let reroute = paint(&mut view);
        assert!(reroute.contains(&format!("入力 1/1  {author_label}")));
        click_node(&mut view, list);
        let primary = PortRef::primary(list);
        let primary_source_label = format!(
            "接続  #{list}:i [ID {}] → #{primary_target}:a",
            primary.port
        );
        assert!(
            source.contains(&primary_source_label),
            "List Item primary wires must use the declared i label"
        );
        assert!(
            source
                .iter()
                .any(|s| s == "出力 3 件｜入力接続 0 件｜出力接続 5 件")
        );
        let row = |label: &str| {
            source
                .iter()
                .position(|s| s.starts_with(&format!("出力  {label}  [ID ")))
                .expect("signed output label visible")
        };
        assert!(row("-1") < row("i") && row("i") < row("+1"));
        for (label, n) in [("-1", 2), ("i", 2), ("+1", 1)] {
            assert!(
                source[row(label)].contains(&format!("接続 {n} 件")),
                "port fan-out must count stable endpoints in each declared signed row"
            );
        }

        click_node(&mut view, primary_target);
        let primary_input = paint(&mut view);
        assert!(primary_input.contains(&format!(
            "入力 1/1  #{list}:i [ID {}] → #{primary_target}:a",
            primary.port
        )));
        assert!(primary_input.contains(&format!(
            "入力 1/1  #{literal}:Result [ID {}] → #{primary_target}:b",
            primary.port
        )));
        assert!(
            !primary_input
                .iter()
                .any(|row| row.contains(&format!("#{literal}:i")))
        );
        click_node(&mut view, add);
        let target = paint(&mut view);
        assert!(
            target
                .iter()
                .any(|s| s == "出力 1 件｜入力接続 3 件｜出力接続 0 件")
        );
        let signed_a = format!(
            "入力 1/2  #{}:-1 [ID {}] → #{add}:a",
            previous.node, previous.port
        );
        let ordinary_a = format!("入力 2/2  #{point}:X [ID {X_PORT}] → #{add}:a");
        let signed_b = format!("入力 1/1  #{}:+1 [ID {}] → #{add}:b", next.node, next.port);
        let visible_slots = |labels: &[String], target_id| {
            labels
                .iter()
                .filter(|row| row.starts_with("入力 ") && row.contains(&format!("→ #{target_id}:")))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            visible_slots(&target, add),
            [signed_a, ordinary_a, signed_b],
            "each input must restart wire positions in authored order"
        );
        for (expected, label, input, position) in
            [(previous, "-1", "a", "1/2"), (next, "+1", "b", "1/1")]
        {
            let full = format!(
                "入力 {position}  #{}:{label} [ID {}] → #{add}:{input}",
                expected.node, expected.port
            );
            let old = format!(
                "入力 {position}  #{}:{} → #{add}:{input}",
                expected.node, expected.port
            );
            assert!(target.contains(&full), "missing signed lane: {full}");
            assert!(!target.contains(&old), "numeric-only signed lane: {old}");
        }
        let ordinary = format!("入力 2/2  #{point}:X [ID {X_PORT}] → #{add}:a");
        assert!(target.contains(&ordinary));
        assert!(!target.iter().any(|s| s.contains("出力  +1  [ID ")));
        click_node(&mut view, second_target);
        let declared = paint(&mut view);
        assert!(
            declared
                .iter()
                .any(|row| row.starts_with("入力端子  A  [a]  配線 2 件"))
                && declared
                    .iter()
                    .any(|row| row.starts_with("入力端子  B  [b]  配線 0 件")),
            "declared input rows include both the fan-in and unwired canonical input"
        );
        let from_signed = format!(
            "入力 1/2  #{}:-1 [ID {}] → #{second_target}:a",
            previous.node, previous.port
        );
        let from_ordinary = format!("入力 2/2  #{point}:X [ID {X_PORT}] → #{second_target}:a");
        let first = declared
            .iter()
            .position(|s| s == &from_signed)
            .expect("signed input wire is preserved");
        let second = declared
            .iter()
            .position(|s| s == &from_ordinary)
            .expect("ordinary input wire is preserved");
        assert!(
            first < second,
            "declared inputs must retain wire append order"
        );

        const FIXED_NOTICE: &str = "出力を固定済み。入力は計算に使われません。";
        click_node(&mut view, fixed);
        let fixed_rows = paint(&mut view);
        assert!(
            fixed_rows.iter().any(|r| r == FIXED_NOTICE),
            "fixed input notice must distinguish intentionally inactive inputs"
        );
        assert!(
            fixed_rows
                .iter()
                .any(|r| r == "出力 1 件｜入力接続 0 件｜出力接続 1 件")
        );
        let saved_fixed = view
            .document
            .graph
            .metadata()
            .node(fixed)
            .unwrap()
            .baked
            .as_ref()
            .unwrap();
        assert_eq!(
            saved_fixed.inputs.get("a"),
            Some(&literal),
            "the restoration link was carried in the file"
        );
        click_node(&mut view, unwired);
        let ordinary_rows = paint(&mut view);
        assert!(!ordinary_rows.iter().any(|r| r == FIXED_NOTICE));
        assert!(
            ordinary_rows
                .iter()
                .any(|r| r == "出力 1 件｜入力接続 0 件｜出力接続 0 件")
        );
        for rows in [&fixed_rows, &ordinary_rows] {
            for prefix in ["入力端子  A  [a]  配線 0 件", "入力端子  B  [b]  配線 0 件"]
            {
                assert!(rows.iter().any(|r| r.starts_with(prefix)));
            }
        }
        assert_eq!(view.document, doc);
        assert_eq!(fs::read(&path).unwrap(), initial);
        assert_eq!(fs::read_dir(&cleanup.0).unwrap().count(), 1);

        let mut reversed = doc.clone();
        let point_endpoint = PortRef {
            node: point,
            port: X_PORT,
        };
        assert!(
            reversed
                .graph
                .replace_inputs(
                    add,
                    "a",
                    &[previous, point_endpoint],
                    &[point_endpoint, previous]
                )
                .unwrap()
        );
        let shifted_path = cleanup.0.join("parallel-reversed.morph");
        save_copy(&shifted_path, &reversed).unwrap();
        let shifted_bytes = fs::read(&shifted_path).unwrap();
        view.document = open(&shifted_path).unwrap();
        view.selected = None;
        view.followed_wire = None;
        view.details = None;
        click_node(&mut view, add);
        let shifted = paint(&mut view);
        assert_eq!(
            visible_slots(&shifted, add),
            [
                format!("入力 1/2  #{point}:X [ID {X_PORT}] → #{add}:a"),
                format!(
                    "入力 2/2  #{}:-1 [ID {}] → #{add}:a",
                    previous.node, previous.port
                ),
                format!("入力 1/1  #{}:+1 [ID {}] → #{add}:b", next.node, next.port),
            ],
            "changing one input's authored order is reflected after persisted reload only there"
        );
        assert_eq!(view.document, reversed);
        assert_eq!(fs::read(&shifted_path).unwrap(), shifted_bytes);
        assert_eq!(fs::read(&path).unwrap(), initial);
        assert_eq!(fs::read_dir(&cleanup.0).unwrap().count(), 2);
    }

    #[test]
    fn sidebar_exact_id_finds_late_duplicate_without_changing_the_project() {
        use super::{View, egui, open};
        use nodes::model::{Graph, NodeKind};
        use nodes::multi_port::{PortRef, list_item, native_file::NativePortProject};
        use nodes::persistence::{Project, ports::native::save_copy};
        use std::{
            fs,
            path::PathBuf,
            time::{SystemTime, UNIX_EPOCH},
        };
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let root = Scratch(std::env::temp_dir().join(format!("nodes-v3-sidebar-{}-{}",
            std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
        fs::create_dir(&root.0).unwrap();
        let file = root.0.join("接続を探す.morph");
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::ListItem, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        for _ in 0..590 {
            graph.add(NodeKind::Point, [0.; 2]).unwrap();
        }
        let late = graph.add(NodeKind::ListItem, [0.; 2]).unwrap();
        for id in [first, late] {
            graph.node_mut(id).unwrap().name = "同名の候補".into();
        }
        let mut doc = NativePortProject::from_legacy(Project::new("配線を確認", graph)).unwrap();
        list_item::resize(&mut doc.graph, late, (0, 0), (1, 1)).unwrap();
        let minus = list_item::port_id(-1).unwrap();
        let plus = list_item::port_id(1).unwrap();
        for (port, key) in [(minus, "a"), (plus, "b")] {
            doc.graph
                .connect(PortRef { node: late, port }, target, key)
                .unwrap();
        }
        save_copy(&file, &doc).unwrap();
        let bytes = fs::read(&file).unwrap();
        let mut view = View {
            document: open(&file).unwrap(),
            selected: None,
            followed_wire: None,
            details_scroll_y: 0.,
            details_scroll_max_y: None,
            details: None,
            search: Default::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760., 480.));
        let repeat_enter_seen = std::cell::Cell::new(false);
        let paint = |view: &mut View, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |c| {
                    repeat_enter_seen.set(c.input(|i| {
                        i.events.iter().any(|event| {
                            matches!(
                                event,
                                egui::Event::Key {
                                    key: egui::Key::Enter,
                                    pressed: true,
                                    repeat: true,
                                    ..
                                }
                            )
                        })
                    }));
                    view.show(c);
                },
            )
        };
        fn find(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(shape.visual_bounding_rect().center())
                }
                egui::Shape::Vec(children) => children.iter().find_map(|x| find(x, text)),
                _ => None,
            }
        }
        let click = |view: &mut View, label: &str, why: &str| {
            let frame = paint(view, vec![]);
            let at = frame
                .shapes
                .iter()
                .find_map(|x| find(&x.shape, label).filter(|p| x.clip_rect.contains(*p)))
                .unwrap_or_else(|| panic!("{why}: {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(view, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(view, vec![event(false)]);
        };
        click(
            &mut view,
            "ノード名または #番号",
            "read-only sidebar search field missing",
        );
        let name_query = "同名";
        let named = paint(&mut view, vec![egui::Event::Paste(name_query.into())]);
        for id in [first, late] {
            let label = format!("#{id}  同名の候補");
            assert!(
                named
                    .shapes
                    .iter()
                    .any(|s| find(&s.shape, &label).is_some())
            );
        }
        click(&mut view, name_query, "name query remains visible");
        let all = |pressed| egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        let _ = paint(&mut view, vec![all(true)]);
        let input = format!(
            "＃{}",
            late.to_string()
                .chars()
                .map(|d| char::from_u32(d as u32 + 0xfee0).unwrap())
                .collect::<String>()
        );
        let _ = paint(
            &mut view,
            vec![all(false), egui::Event::Paste(input.clone())],
        );
        let ids = paint(&mut view, vec![]);
        assert!(
            !ids.shapes
                .iter()
                .any(|s| find(&s.shape, &format!("#{first}  同名の候補")).is_some())
        );
        let enter = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = paint(&mut view, vec![enter(true)]);
        assert_eq!(
            view.selected,
            Some(late),
            "fresh Enter must inspect the exact ID"
        );
        let _ = paint(&mut view, vec![enter(false)]);
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new("native-v3-node-search"))));
        click(
            &mut view,
            &format!("#{late}  同名の候補"),
            "known late id must stay mouse reachable",
        );
        assert_eq!(view.selected, Some(late));
        assert_eq!(
            view.details
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap()
                .outputs
                .len(),
            3
        );
        click(&mut view, &input, "filtered query must remain visible");
        let _ = paint(&mut view, vec![all(true)]);
        let output = paint(
            &mut view,
            vec![all(false), egui::Event::Paste("見つからない".into())],
        );
        assert!(
            output
                .shapes
                .iter()
                .any(|s| find(&s.shape, "一致するノードがありません。").is_some())
        );
        assert_eq!(view.selected, Some(late));
        click(
            &mut view,
            "絞り込みを解除",
            "no-match must have an escape route",
        );
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new("native-v3-node-search"))));
        assert_eq!(view.selected, Some(late));
        assert_eq!(
            view.details
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap()
                .outputs
                .len(),
            3
        );
        let restored = paint(&mut view, vec![]);
        let selected_label = format!("#{late}  同名の候補");
        assert!(
            restored.shapes.iter().any(|shape| {
                find(&shape.shape, &selected_label).is_some_and(|p| shape.clip_rect.contains(p))
            }),
            "clearing the filter must reveal the selected row inside the sidebar"
        );
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new("native-v3-node-search"))));
        // Guard synthetic IME frames and a held Enter without losing focus.
        let set = |view: &mut View, text: &str| {
            let _ = paint(view, vec![all(true)]);
            let _ = paint(view, vec![all(false), egui::Event::Paste(text.into())]);
        };
        let query = format!("#{target}");
        set(&mut view, &query);
        let _ = paint(&mut view, vec![enter(true)]);
        let _ = paint(&mut view, vec![enter(false)]);
        assert_eq!(view.selected, Some(target));
        let paint_label = |view: &mut View, label: &str| {
            let out = paint(view, vec![]);
            out.shapes
                .iter()
                .find_map(|item| find(&item.shape, label).filter(|p| item.clip_rect.contains(*p)))
        };
        let tab_to = |view: &mut View, label: &str| {
            for _ in 0..16 {
                let pos = paint_label(view, label)
                    .unwrap_or_else(|| panic!("requested wire row is not painted: {label}"));
                if let Some(id) = ctx.memory(|m| m.focused())
                    && ctx.read_response(id).is_some_and(|response| {
                        response.sense.senses_click() && response.rect.contains(pos)
                    })
                {
                    return id;
                }
                for pressed in [true, false] {
                    let _ = paint(
                        view,
                        vec![egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: Some(egui::Key::Tab),
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                    );
                }
            }
            panic!("Tab must reach the exact signed wire row");
        };
        let plus_caption = format!("#{late}:+1 [ID {plus}] → #{target}:b");
        let minus_caption = format!("#{late}:-1 [ID {minus}] → #{target}:a");
        let from_target = tab_to(&mut view, &format!("入力 1/1  {plus_caption}"));
        let _ = paint(&mut view, vec![enter(true)]);
        assert_eq!(view.selected, Some(late));
        assert_eq!(view.search.query, query);
        assert!(paint_label(&mut view, &format!("たどった接続: {plus_caption}")).is_some());
        assert!(
            paint_label(&mut view, &selected_label).is_none(),
            "peer is outside filter but selected in details"
        );
        let to_target = tab_to(&mut view, &format!("接続  {plus_caption}"));
        assert_ne!(from_target, to_target);
        let _ = paint(&mut view, vec![enter(true)]);
        assert!(repeat_enter_seen.get(), "wire repeat event reached egui");
        assert_eq!(
            view.selected,
            Some(late),
            "held Enter cannot follow the reciprocal row"
        );
        let _ = paint(&mut view, vec![enter(false)]);
        let _ = paint(&mut view, vec![enter(true)]);
        let _ = paint(&mut view, vec![enter(false)]);
        assert_eq!(view.selected, Some(target));
        let back = format!("元のノード #{late} に戻る");
        assert!(!view.search.matches.is_empty());
        assert!(paint_label(&mut view, &selected_label).is_none());
        assert!(
            paint_label(&mut view, &back).is_some(),
            "wire navigation must expose a direct return"
        );
        let copy_wire = format!("たどった接続: {plus_caption}");
        fn clipboard_commands(output: egui::FullOutput) -> Vec<String> {
            output
                .platform_output
                .commands
                .into_iter()
                .filter_map(|command| match command {
                    egui::OutputCommand::CopyText(text) => Some(text),
                    _ => None,
                })
                .collect()
        }
        assert!(clipboard_commands(paint(&mut view, vec![])).is_empty());
        assert!(
            paint_label(&mut view, &copy_wire).is_some(),
            "followed wire must expose its copy action"
        );
        tab_to(&mut view, &copy_wire);
        assert_eq!(
            clipboard_commands(paint(&mut view, vec![enter(true)])),
            std::slice::from_ref(&plus_caption)
        );
        assert!(clipboard_commands(paint(&mut view, vec![enter(true)])).is_empty());
        assert!(clipboard_commands(paint(&mut view, vec![enter(false)])).is_empty());
        assert_eq!(view.selected, Some(target));
        assert_eq!(view.search.query, query);
        assert!(paint_label(&mut view, &back).is_some());
        tab_to(&mut view, &back);
        assert!(clipboard_commands(paint(&mut view, vec![enter(true)])).is_empty());
        let _ = paint(&mut view, vec![enter(false)]);
        assert_eq!(
            view.selected,
            Some(late),
            "return must use the exact filtered-out source"
        );
        assert_eq!(view.search.query, query);
        assert!(paint_label(&mut view, &back).is_none());
        assert!(paint_label(&mut view, &format!("たどった接続: {plus_caption}")).is_none());
        tab_to(&mut view, &format!("接続  {plus_caption}"));
        let _ = paint(&mut view, vec![enter(true)]);
        let _ = paint(&mut view, vec![enter(false)]);
        assert_eq!(view.selected, Some(target));
        tab_to(&mut view, &format!("入力 1/1  {minus_caption}"));
        let _ = paint(&mut view, vec![enter(true)]);
        let _ = paint(&mut view, vec![enter(false)]);
        assert_eq!(view.selected, Some(late));
        assert_eq!(view.search.query, query);
        assert!(paint_label(&mut view, &format!("たどった接続: {minus_caption}")).is_some());
        assert!(paint_label(&mut view, &format!("たどった接続: {plus_caption}")).is_none());
        click(
            &mut view,
            "絞り込みを解除",
            "keep Clear available after following the wire",
        );
        assert!(
            paint_label(&mut view, &selected_label).is_some(),
            "Clear revealed the followed node"
        );
        assert!(paint_label(&mut view, &format!("たどった接続: {minus_caption}")).is_some());
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new("native-v3-node-search"))));
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
        set(&mut view, "同名");
        let _ = paint(&mut view, vec![enter(true)]);
        let _ = paint(&mut view, vec![enter(false)]);
        assert_eq!(view.selected, Some(late), "name queries must not navigate");
        set(&mut view, "#18446744073709551615");
        let _ = paint(&mut view, vec![enter(true)]);
        let _ = paint(&mut view, vec![enter(false)]);
        assert_eq!(view.selected, Some(late), "missing ID must not navigate");
        set(&mut view, &format!("#{first}"));
        let _ = paint(
            &mut view,
            vec![egui::Event::Ime(egui::ImeEvent::Disabled), enter(true)],
        );
        assert_eq!(view.selected, Some(late), "IME frame must not navigate");
        let _ = paint(&mut view, vec![enter(true)]);
        assert!(ctx.input(|i| i.events.iter().any(|e| matches!(
            e,
            egui::Event::Key {
                key: egui::Key::Enter,
                pressed: true,
                repeat: true,
                ..
            }
        ))));
        assert_eq!(view.selected, Some(late), "held Enter must not navigate");
        let _ = paint(&mut view, vec![enter(false)]);
        let _ = paint(&mut view, vec![enter(true)]);
        let _ = paint(&mut view, vec![enter(false)]);
        assert_eq!(
            view.selected,
            Some(first),
            "fresh Enter after IME follows exact ID"
        );
        // Real text-edit preedit of a currently valid full-width ID. The
        // next fresh Enter frame contains no IME event: only the retained
        // composing state distinguishes it from a normal exact-ID lookup.
        let fullwidth: String = format!("#{late}")
            .chars()
            .map(|c| char::from_u32(c as u32 + 0xfee0).unwrap())
            .collect();
        let _ = paint(&mut view, vec![all(true)]);
        let preedit = paint(
            &mut view,
            vec![
                all(false),
                egui::Event::Ime(egui::ImeEvent::Enabled),
                egui::Event::Ime(egui::ImeEvent::Preedit(fullwidth.clone())),
            ],
        );
        assert!(view.search.composing);
        assert_eq!(
            super::normalize_sidebar_search(&view.search.query),
            format!("#{late}")
        );
        assert!(
            preedit
                .shapes
                .iter()
                .any(|s| find(&s.shape, &format!("#{late}  同名の候補")).is_some())
        );
        assert_eq!(view.selected, Some(first));

        let _ = paint(&mut view, vec![enter(true)]);
        assert!(ctx.input(|i| !i.events.iter().any(|e| matches!(e, egui::Event::Ime(_)))));
        assert_eq!(
            super::normalize_sidebar_search(&view.search.query),
            format!("#{late}")
        );
        assert_eq!(
            view.selected,
            Some(first),
            "Enter on a still-composing valid query must not navigate"
        );
        let _ = paint(&mut view, vec![enter(false)]);

        let _ = paint(
            &mut view,
            vec![
                egui::Event::Ime(egui::ImeEvent::Commit(fullwidth)),
                enter(true),
            ],
        );
        assert!(!view.search.composing);
        assert_eq!(
            super::normalize_sidebar_search(&view.search.query),
            format!("#{late}")
        );
        assert_eq!(
            view.selected,
            Some(first),
            "the commit frame must not navigate"
        );
        let _ = paint(&mut view, vec![enter(false)]);
        let _ = paint(&mut view, vec![enter(true)]);
        assert_eq!(
            view.selected,
            Some(late),
            "only a separate fresh Enter after commit may navigate"
        );
        let _ = paint(&mut view, vec![enter(false)]);
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }

    #[test]
    fn keyboard_pages_reveal_unpainted_wires_without_reordering_or_writing() {
        use super::{View, egui, open};
        use nodes::model::{Graph, NodeKind};
        use nodes::multi_port::{PortRef, X_PORT, native_file::NativePortProject};
        use nodes::persistence::{Project, ports::native::save_copy};
        use std::{
            fs,
            path::PathBuf,
            time::{SystemTime, UNIX_EPOCH},
        };

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(std::env::temp_dir().join(format!(
                "nodes-v3-wire-pages-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            )));
        fs::create_dir(&scratch.0).unwrap();
        let file = scratch.0.join("長い配線.morph");
        let mut graph = Graph::default();
        let from = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let targets: Vec<_> = (0..64)
            .map(|_| graph.add(NodeKind::Add, [0.; 2]).unwrap())
            .collect();
        let tail = targets[targets.len() - 3];
        // A detached signed output forces V3; the ordinary Point routes alone
        // would save as V2 and never reach the viewer's pagination test.
        let signed = graph.add(NodeKind::ListItem, [0.; 2]).unwrap();
        let signed_sink = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let mut doc =
            NativePortProject::from_legacy(Project::new("配線をページ移動", graph)).unwrap();
        for target in targets {
            doc.graph
                .connect(
                    PortRef {
                        node: from,
                        port: X_PORT,
                    },
                    target,
                    "a",
                )
                .unwrap();
        }
        nodes::multi_port::list_item::resize(&mut doc.graph, signed, (0, 0), (1, 1)).unwrap();
        let port = nodes::multi_port::list_item::port_id(-1).unwrap();
        doc.graph
            .connect(PortRef { node: signed, port }, signed_sink, "a")
            .unwrap();
        save_copy(&file, &doc).unwrap();
        let bytes = fs::read(&file).unwrap();
        let mut view = View {
            document: open(&file).unwrap(),
            selected: None,
            followed_wire: None,
            details_scroll_y: 0.,
            details_scroll_max_y: None,
            details: None,
            search: Default::default(),
        };
        for width in [700., 370.] {
            view.select(from);
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 360.));
            let frame = |view: &mut View, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        events,
                        focused: true,
                        ..Default::default()
                    },
                    |c| view.show(c),
                )
            };
            let key = |view: &mut View, key| {
                for pressed in [true, false] {
                    let _ = frame(
                        view,
                        vec![egui::Event::Key {
                            key,
                            physical_key: Some(key),
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                    );
                }
            };
            fn label_center(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        Some(shape.visual_bounding_rect().center())
                    }
                    egui::Shape::Vec(children) => {
                        children.iter().find_map(|s| label_center(s, label))
                    }
                    _ => None,
                }
            }
            let position = |view: &mut View, label: &str| {
                frame(view, vec![]).shapes.iter().find_map(|item| {
                    label_center(&item.shape, label).filter(|p| item.clip_rect.contains(*p))
                })
            };
            let focus = |view: &mut View, label: &str| {
                for _ in 0..28 {
                    let pos = position(view, label)
                        .expect("keyboard paging control or requested wire must be visible");
                    if let Some(id) = ctx.memory(|m| m.focused())
                        && ctx
                            .read_response(id)
                            .is_some_and(|r| r.sense.senses_click() && r.rect.contains(pos))
                    {
                        return;
                    }
                    key(view, egui::Key::Tab);
                }
                panic!("Tab must reach {label}");
            };
            let wire = format!("接続  #{from}:X [ID {X_PORT}] → #{tail}:a");
            const PREVIOUS: &str = "詳細の前のページ";
            const NEXT: &str = "詳細の次のページ";
            let previous_button = position(&mut view, PREVIOUS).expect("Previous is painted");
            let next_button = position(&mut view, NEXT).expect("Next is painted");
            if width == 370. {
                assert!(
                    next_button.y > previous_button.y + 5.,
                    "narrow toolbar must wrap"
                );
            }
            assert!(
                position(&mut view, &wire).is_none(),
                "test target must initially be clipped out"
            );
            for _ in 0..64 {
                let _ = position(&mut view, &wire);
                if view
                    .details_scroll_max_y
                    .is_some_and(|end| end - view.details_scroll_y <= 0.5)
                {
                    break;
                }
                let previous = view.details_scroll_y;
                focus(&mut view, "詳細の次のページ");
                key(&mut view, egui::Key::Enter);
                assert!(view.details_scroll_y > previous, "next page must advance");
                assert_eq!(view.selected, Some(from), "paging cannot select a peer");
                assert!(view.search.query.is_empty());
            }
            if width == 700. {
                assert!(
                    position(&mut view, &wire).is_some(),
                    "paging must expose the late wire"
                );
            }
            let end = view
                .details_scroll_max_y
                .expect("painted area must have measured extent");
            assert!(
                (view.details_scroll_y - end).abs() <= 0.5,
                "must reach measured bottom"
            );
            let before = view.details_scroll_y;
            focus(&mut view, "詳細の前のページ");
            key(&mut view, egui::Key::Enter);
            assert!(
                view.details_scroll_y < before,
                "previous page must move away from bottom"
            );
            focus(&mut view, "詳細の次のページ");
            key(&mut view, egui::Key::Enter);
            if width == 700. {
                focus(&mut view, &wire);
                key(&mut view, egui::Key::Enter);
                assert_eq!(view.selected, Some(tail));
            } else {
                assert!((view.details_scroll_y - end).abs() <= 0.5);
                assert_eq!(view.selected, Some(from));
            }
        }
        assert_eq!(view.document, doc);
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    }
}
