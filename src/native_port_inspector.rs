//! Opt-in read-only viewer for v3 connection metadata. No evaluation or editing.
use eframe::egui;
use nodes::model::NodeId;
use nodes::multi_port::OutputPort;
use nodes::multi_port::native_file::NativePortProject;
use nodes::multi_port::native_inspect::inspect_node_wire_indices;
use nodes::persistence::ports::native::open_v3_read_only as open;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

struct Details {
    caption: String,
    outputs: Vec<OutputPort>,
    incoming: Vec<usize>,
    outgoing: Vec<usize>,
}

struct View {
    document: NativePortProject,
    selected: Option<NodeId>,
    // Index in this immutable document, never retained across file loads.
    followed_wire: Option<usize>,
    details: Option<Result<Details, String>>,
}

impl View {
    fn select(&mut self, id: NodeId) {
        if self.selected == Some(id) {
            return;
        }
        self.selected = Some(id);
        self.details = Some(
            inspect_node_wire_indices(&self.document.graph, id).map(|detail| {
                let node = detail.node;
                let name = if node.name.is_empty() {
                    node.kind.spec().label
                } else {
                    &node.name
                };
                Details {
                    caption: format!("選択中: #{}  {}", id, clip(name)),
                    outputs: detail.outputs,
                    incoming: detail.incoming,
                    outgoing: detail.outgoing,
                }
            }),
        );
    }

    fn show(&mut self, ctx: &egui::Context) {
        // Only fresh Enter should activate a link. A held Enter can otherwise
        // fire again after Tab moves focus to a different wire. Keep pointer,
        // accessibility and other keys on egui's normal activation path.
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
            });
        });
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
                let height = ui.spacing().interact_size.y;
                egui::ScrollArea::vertical().show_rows(ui, height, nodes.len(), |ui, range| {
                    for node in &nodes[range] {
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
        let mut peer = None;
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
                    ui.label(&d.caption);
                    if let Some(index) = self.followed_wire {
                        ui.add(
                            egui::Label::new(format!("たどった接続: {}", self.wire_caption(index)))
                                .wrap(),
                        );
                    }
                    ui.label(format!(
                        "出力 {} 件｜入力接続 {} 件｜出力接続 {} 件",
                        d.outputs.len(),
                        d.incoming.len(),
                        d.outgoing.len()
                    ));
                    ui.separator();
                    let height = ui.spacing().interact_size.y.max(
                        ui.text_style_height(&egui::TextStyle::Monospace)
                            + 2. * ui.spacing().button_padding.y,
                    );
                    let total = d.outputs.len() + d.incoming.len() + d.outgoing.len();
                    egui::ScrollArea::vertical()
                        .id_salt(self.selected)
                        .show_rows(ui, height, total, |ui, range| {
                            for i in range {
                                if let Some(port) = d.outputs.get(i) {
                                    let label = format!(
                                        "出力  {}  [ID {}]  {:?}",
                                        port.label, port.id, port.kind
                                    );
                                    fixed_row(
                                        ui,
                                        height,
                                        egui::Label::new(egui::RichText::new(&label).monospace())
                                            .truncate(),
                                    )
                                    .on_hover_text(label);
                                } else {
                                    let j = i - d.outputs.len();
                                    let (name, index, incoming) =
                                        if let Some(&index) = d.incoming.get(j) {
                                            ("入力", index, true)
                                        } else {
                                            ("接続", d.outgoing[j - d.incoming.len()], false)
                                        };
                                    let wire = &self.document.graph.wires()[index];
                                    let label = format!("{name}  {}", self.wire_caption(index));
                                    let (target, hint) = if incoming {
                                        (wire.from.node, "接続元のノードを表示")
                                    } else {
                                        (wire.to, "接続先のノードを表示")
                                    };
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
                                        .on_hover_text(format!("{hint}\n{label}"))
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if response.clicked() {
                                        peer = Some((target, index));
                                    }
                                }
                            }
                        });
                }
            }
        });
        if let Some((id, wire)) = peer {
            self.select(id);
            self.followed_wire = Some(wire);
            ctx.request_repaint();
        }
    }

    fn wire_caption(&self, index: usize) -> String {
        let wire = &self.document.graph.wires()[index];
        let label = self
            .document
            .graph
            .extra_outputs()
            .get(&wire.from.node)
            .and_then(|ports| ports.iter().find(|port| port.id == wire.from.port))
            .map(|port| port.label);
        let endpoint = match label {
            Some(label) => format!("#{}:{label} [ID {}]", wire.from.node, wire.from.port),
            None => format!("#{}:{}", wire.from.node, wire.from.port),
        };
        format!("{endpoint} → #{}:{}", wire.to, clip(&wire.input))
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

struct Inspector(State);

impl Inspector {
    fn start(path: PathBuf, ctx: egui::Context) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        match std::thread::Builder::new()
            .name("nodes-v3-inspect-open".into())
            .spawn(move || {
                let _ = tx.send(open(&path));
                ctx.request_repaint();
            }) {
            Ok(_) => Self(State::Loading(rx)),
            Err(_) => Self(State::Error(
                "作品の読み込みを開始できませんでした。".into(),
            )),
        }
    }
}

impl eframe::App for Inspector {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let State::Loading(rx) = &self.0 {
            self.0 = match rx.try_recv() {
                Ok(Ok(document)) => State::Ready(Box::new(View {
                    document,
                    selected: None,
                    followed_wire: None,
                    details: None,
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
        let watched = [&v3, &v1, &v2, &bad, &sentinel];
        let original = watched.map(|p| fs::read(p).unwrap());
        for (path, valid) in [
            (&v3, true),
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
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    viewer.update(ctx, &mut frame)
                });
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
        use nodes::model::{Graph, NodeKind};
        use nodes::multi_port::{PortRef, X_PORT, list_item, native_file::NativePortProject};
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
        save_copy(&path, &doc).unwrap();
        let initial = fs::read(&path).unwrap();

        let mut view = View {
            document: open(&path).unwrap(),
            selected: None,
            followed_wire: None,
            details: None,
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
                            egui::vec2(540., 360.),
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
        let click_painted_row = |view: &mut View, prefix: &str| {
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(540., 360.));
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
            let position = shapes
                .iter()
                .find_map(|item| {
                    row_center(&item.shape, prefix).filter(|p| item.clip_rect.contains(*p))
                })
                .expect("actual row painted within viewport");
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
        };
        let click_node = |view: &mut View, id| {
            click_painted_row(view, &format!("#{id}  "));
            assert_eq!(view.selected, Some(id), "real pointer selects the node row");
        };
        let idle = paint(&mut view);
        assert!(idle.iter().any(|s| s == "読み取り専用 · 接続情報のみ"));
        assert!(idle.iter().any(|s| s == "左からノードを選んでください。"));
        click_node(&mut view, list);
        let source = paint(&mut view);
        assert!(
            source
                .iter()
                .any(|s| s == "出力 3 件｜入力接続 0 件｜出力接続 2 件")
        );
        let row = |label: &str| {
            source
                .iter()
                .position(|s| s.starts_with(&format!("出力  {label}  [ID ")))
                .expect("signed output label visible")
        };
        assert!(row("-1") < row("i") && row("i") < row("+1"));
        click_node(&mut view, add);
        let target = paint(&mut view);
        assert!(
            target
                .iter()
                .any(|s| s == "出力 1 件｜入力接続 3 件｜出力接続 0 件")
        );
        for (expected, label, input) in [(previous, "-1", "a"), (next, "+1", "b")] {
            let full = format!(
                "入力  #{}:{label} [ID {}] → #{add}:{input}",
                expected.node, expected.port
            );
            let old = format!(
                "入力  #{}:{} → #{add}:{input}",
                expected.node, expected.port
            );
            assert!(target.contains(&full), "missing signed lane: {full}");
            assert!(!target.contains(&old), "numeric-only signed lane: {old}");
        }
        let ordinary = format!("入力  #{point}:{X_PORT} → #{add}:a");
        assert!(target.contains(&ordinary));
        assert!(!target.iter().any(|s| s.contains("出力  +1  [ID ")));

        // Two producers use local port ID 1. Clicking the signed row, not
        // the ordinary Point X row, must resolve that row's full endpoint.
        click_painted_row(
            &mut view,
            &format!("入力  #{list}:+1 [ID {}] → #{add}:b", next.port),
        );
        assert_eq!(
            view.selected,
            Some(list),
            "incoming wire selects its exact source"
        );
        assert!(
            paint(&mut view)
                .iter()
                .any(|s| s.starts_with(&format!("選択中: #{list}  ")))
        );
        click_painted_row(
            &mut view,
            &format!("接続  #{list}:+1 [ID {}] → #{add}:b", next.port),
        );
        assert_eq!(
            view.selected,
            Some(add),
            "outgoing wire selects its exact target"
        );
        click_painted_row(&mut view, &ordinary);
        assert_eq!(
            view.selected,
            Some(point),
            "ordinary port ID 1 selects the Point"
        );
        assert_eq!(view.document, doc);
        assert_eq!(fs::read(&path).unwrap(), initial);
        assert_eq!(fs::read_dir(&cleanup.0).unwrap().count(), 1);
    }

    #[test]
    fn tab_and_enter_follow_wire_peer_without_reusing_reverse_row_focus() {
        use super::{View, egui};
        use nodes::model::{Graph, NodeKind};
        use nodes::multi_port::{PortRef, list_item, native_file::NativePortProject};
        use nodes::persistence::Project;

        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let target = graph.add(NodeKind::Reroute, [100., 0.]).unwrap();
        let signed = graph.add(NodeKind::ListItem, [0., 120.]).unwrap();
        let merge = graph.add(NodeKind::Add, [100., 120.]).unwrap();
        let mut document =
            NativePortProject::from_legacy(Project::new("キーボードで配線をたどる", graph))
                .unwrap();
        list_item::resize(&mut document.graph, signed, (0, 0), (1, 1)).unwrap();
        let minus = list_item::port_id(-1).unwrap();
        let plus = list_item::port_id(1).unwrap();
        document
            .graph
            .connect(
                PortRef {
                    node: signed,
                    port: minus,
                },
                merge,
                "a",
            )
            .unwrap();
        document
            .graph
            .connect(
                PortRef {
                    node: signed,
                    port: plus,
                },
                merge,
                "b",
            )
            .unwrap();
        document
            .graph
            .connect(PortRef::primary(source), target, "value")
            .unwrap();
        let before = document.encode().unwrap();
        use std::{
            cell::Cell,
            fs,
            time::{SystemTime, UNIX_EPOCH},
        };
        let directory = std::env::temp_dir().join(format!(
            "nodes-v3-held-enter-{}-{}",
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
        let path = cleanup.0.join("配線.morph");
        fs::write(&path, &before).unwrap();
        let mut view = View {
            document: super::open(&path).unwrap(),
            selected: None,
            followed_wire: None,
            details: None,
        };
        view.select(source);

        // Both endpoint nodes have one output, so the two directions for this
        // one wire occupy the same virtual row at either end.
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(540., 360.));
        let repeat_observed = Cell::new(false);
        let run = |view: &mut View, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    repeat_observed.set(ctx.input(|i| {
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
                    view.show(ctx);
                },
            )
        };
        let key = |view: &mut View, key| {
            for pressed in [true, false] {
                let _ = run(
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
        fn center(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(shape.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| center(shape, label)),
                _ => None,
            }
        }
        let tab_to_row = |view: &mut View, label: &str| {
            for _ in 0..16 {
                let paint = run(view, vec![]);
                let pos = paint
                    .shapes
                    .iter()
                    .find_map(|item| {
                        center(&item.shape, label).filter(|point| item.clip_rect.contains(*point))
                    })
                    .expect("wire row painted in the viewport");
                if let Some(id) = ctx.memory(|memory| memory.focused())
                    && ctx.read_response(id).is_some_and(|response| {
                        response.sense.senses_click() && response.rect.contains(pos)
                    })
                {
                    return id;
                }
                key(view, egui::Key::Tab);
            }
            panic!("Tab did not focus the painted wire row");
        };

        let outgoing = format!("接続  #{source}:0 → #{target}:value");
        let incoming = format!("入力  #{source}:0 → #{target}:value");
        let outgoing_id = tab_to_row(&mut view, &outgoing);
        key(&mut view, egui::Key::Enter);
        assert_eq!(
            view.selected,
            Some(target),
            "Enter follows the focused wire"
        );
        key(&mut view, egui::Key::Enter);
        assert_eq!(
            view.selected,
            Some(target),
            "a second Enter without Tab must not activate the reciprocal wire"
        );
        let incoming_id = tab_to_row(&mut view, &incoming);
        assert_ne!(
            outgoing_id, incoming_id,
            "reciprocal wire rows cannot reuse focus identity"
        );
        key(&mut view, egui::Key::Enter);
        assert_eq!(view.selected, Some(source));
        let enter = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = tab_to_row(&mut view, &outgoing);
        let _ = run(&mut view, vec![enter(true)]);
        assert!(!repeat_observed.get() && view.selected == Some(target));
        // Swapping focus while Return is still physically down must not let
        // the OS's repeat activation immediately follow the reciprocal wire.
        let _ = tab_to_row(&mut view, &incoming);
        let _ = run(&mut view, vec![enter(true)]);
        assert!(
            repeat_observed.get(),
            "egui did not receive a held Enter repeat"
        );
        assert_eq!(
            view.selected,
            Some(target),
            "held Enter must not follow a newly focused reciprocal wire"
        );
        let _ = run(&mut view, vec![enter(false)]);
        let _ = run(&mut view, vec![enter(true)]);
        assert!(!repeat_observed.get());
        assert_eq!(view.selected, Some(source));
        let _ = run(&mut view, vec![enter(false)]);
        view.select(signed);
        let minus_text = format!("#{signed}:-1 [ID {minus}] → #{merge}:a");
        let plus_text = format!("#{signed}:+1 [ID {plus}] → #{merge}:b");
        for (followed, other) in [(&minus_text, &plus_text), (&plus_text, &minus_text)] {
            tab_to_row(&mut view, &format!("接続  {followed}"));
            key(&mut view, egui::Key::Enter);
            assert_eq!(view.selected, Some(merge));
            let paint = run(&mut view, vec![]);
            let painted = |line: &str| {
                paint.shapes.iter().any(|item| {
                    center(&item.shape, line).is_some_and(|p| item.clip_rect.contains(p))
                })
            };
            assert!(
                painted(&format!("たどった接続: {followed}")),
                "exact followed wire must stay visible"
            );
            assert!(!painted(&format!("たどった接続: {other}")));
            tab_to_row(&mut view, &format!("入力  {followed}"));
            key(&mut view, egui::Key::Enter);
            assert_eq!(view.selected, Some(signed));
        }
        assert_eq!(view.document.encode().unwrap(), before);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }
}
