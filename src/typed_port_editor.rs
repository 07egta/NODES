//! Opt-in typed wire beta. Never changes the ordinary desktop save pipeline.
mod copy;

use eframe::egui;
use nodes::model::{NodeId, NodeKind};
use nodes::multi_port::session::{PortSession, WireGesture};
use nodes::multi_port::{PortRef, X_PORT, Y_PORT, Z_PORT};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

const SHOWN_LIMIT: usize = 256;
const AXES: [(u32, &str); 3] = [(X_PORT, "X"), (Y_PORT, "Y"), (Z_PORT, "Z")];

fn source_caption(point_sources: &HashSet<NodeId>, endpoint: PortRef) -> String {
    if point_sources.contains(&endpoint.node)
        && let Some((_, axis)) = AXES.iter().find(|(id, _)| *id == endpoint.port)
    {
        return format!("#{} 出力 {axis}", endpoint.node);
    }
    // Port IDs are scoped to a kind; Dispatch A (port 1) is not Point X.
    format!("#{} 出力ポート {}", endpoint.node, endpoint.port)
}

#[derive(Clone, Copy)]
enum CopyFormat {
    Typed,
    Normal,
}

struct Editor {
    source: PathBuf,
    session: PortSession,
    pending: Option<(PortRef, WireGesture)>,
    filename: String,
    notice: String,
    last_copy: Option<PathBuf>,
}

impl Editor {
    #[cfg(test)]
    fn open(source: PathBuf) -> Result<Self, String> {
        Self::open_with_cancel(source, &|| false)
    }

    fn open_with_cancel(source: PathBuf, stop: &dyn Fn() -> bool) -> Result<Self, String> {
        let session = PortSession::load_tagged_with_cancel(&source, stop)?;
        Ok(Self {
            source,
            session,
            pending: None,
            filename: String::new(),
            notice: String::new(),
            last_copy: None,
        })
    }

    fn save_copy(&mut self, format: CopyFormat) {
        let name = self.filename.trim();
        let path = Path::new(name);
        let mut parts = path.components();
        if !matches!(parts.next(), Some(Component::Normal(_)))
            || parts.next().is_some()
            || name.contains(['/', '\\', ':'])
            || path.extension().and_then(|x| x.to_str()) != Some("morph")
        {
            self.notice = "同じフォルダーに保存する新しい .morph の名前を入力してください。".into();
            return;
        }
        let destination = self.source.with_file_name(name);
        let (result, completion) = match format {
            CopyFormat::Typed => (
                copy::publish_copy(self.session.document(), &destination, |_| Ok(())),
                "コピーを保存しました",
            ),
            CopyFormat::Normal => (
                copy::publish_normal_copy(self.session.document(), &destination, |_| Ok(())),
                "通常形式でコピーを保存しました",
            ),
        };
        match result {
            Ok(()) => {
                self.notice = format!("{completion}: {name}");
                self.last_copy = Some(destination);
            }
            Err(error) => self.notice = error.notice(),
        }
    }

    fn copy_filename(&mut self, ui: &mut egui::Ui, id: egui::Id, full_width: bool) {
        let edit = egui::TextEdit::singleline(&mut self.filename)
            .id(id)
            .hint_text("作品-配線.morph")
            .char_limit(180);
        let response = if full_width {
            ui.add_sized([ui.available_width(), ui.spacing().interact_size.y], edit)
        } else {
            ui.add(edit)
        };
        if !self.filename.trim().is_empty() {
            response.on_hover_text(&self.filename);
        }
    }

    fn copy_buttons(&mut self, ui: &mut egui::Ui) {
        let enabled = !self.filename.trim().is_empty() && self.pending.is_none();
        if ui
            .add_enabled(enabled, egui::Button::new("別名でコピーを保存"))
            .clicked()
        {
            self.save_copy(CopyFormat::Typed);
        }
        if ui
            .add_enabled(enabled, egui::Button::new("通常形式のコピーを保存"))
            .on_hover_text("通常版で開ける別ファイルを作ります。点の配線は座標ノードに変わり、元の作品は変更されません。")
            .clicked()
        {
            self.save_copy(CopyFormat::Normal);
        }
    }

    fn history(&mut self, undo: bool) {
        self.pending = None;
        let changed = if undo {
            self.session.undo()
        } else {
            self.session.redo()
        };
        match changed {
            Ok(true) => {
                self.notice = if undo {
                    "配線を元に戻しました。"
                } else {
                    "配線をやり直しました。"
                }
                .into()
            }
            Ok(false) => {}
            Err(e) => self.notice = e,
        }
    }

    fn disconnect(&mut self, to: NodeId, key: &str, expected: PortRef) {
        let lease = self.session.lease();
        self.notice = match self
            .session
            .replace_input_wire(&lease, Some(expected), None, to, key)
        {
            Ok(true) => format!("配線を外しました: #{to} / {key}"),
            Ok(false) => "外す配線がありません。".into(),
            Err(e) => format!("配線を外せません。{e}"),
        };
    }

    fn target(&mut self, to: NodeId, key: &str) {
        if let Some((_, gesture)) = self.pending.take() {
            self.notice = match self.session.finish_wire(gesture, to, key) {
                Ok(true) => format!("配線しました: #{to} / {key}"),
                Ok(false) => "配線はすでに同じです。".into(),
                Err(e) => format!("配線できません。{e}"),
            };
        }
    }
}

impl eframe::App for Editor {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let filename_id = egui::Id::new("typed-port-copy-name");
        let cancel = ctx.input(|i| {
            i.key_pressed(egui::Key::Escape)
                && !i.events.iter().any(|e| matches!(e, egui::Event::Ime(_)))
        });
        if cancel && !ctx.memory(|m| m.has_focus(filename_id)) {
            self.pending = None;
        }
        let point_sources: HashSet<_> = self
            .session
            .document()
            .project
            .graph
            .nodes
            .iter()
            .filter(|node| node.kind == NodeKind::Point)
            .map(|node| node.id)
            .collect();
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("複数出力の配線（試験版）");
            ui.label("点の出力 X・Y・Z を選び、足し算の入力 A・B を選んで接続します。元の作品は上書きしません。");
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(self.session.can_undo(), egui::Button::new("元に戻す")).clicked() {
                    self.history(true);
                }
                if ui.add_enabled(self.session.can_redo(), egui::Button::new("やり直す")).clicked() {
                    self.history(false);
                }
                if ui.add_enabled(self.pending.is_some(), egui::Button::new("選択を取り消す")).clicked() {
                    self.pending = None;
                }
                if let Some((selected, _)) = self.pending.as_ref() {
                    ui.label(format!("選択中: {}", source_caption(&point_sources, *selected)));
                }
            });
            if ui.available_width() < 580. {
                ui.label("コピーのファイル名");
                self.copy_filename(ui, filename_id, true);
                ui.horizontal_wrapped(|ui| self.copy_buttons(ui));
            } else {
                ui.horizontal_wrapped(|ui| {
                    self.copy_filename(ui, filename_id, false);
                    self.copy_buttons(ui);
                });
            }
            if !self.notice.is_empty() {
                ui.add(egui::Label::new(&self.notice).wrap());
            }
            let model = &self.session.document().project.graph;
            let sources: Vec<_> = model.nodes.iter().filter(|n| n.kind == NodeKind::Point).take(SHOWN_LIMIT).map(|n| n.id).collect();
            let targets: Vec<_> = model.nodes.iter().filter(|n| n.kind == NodeKind::Add && n.baked.is_none()).take(SHOWN_LIMIT).map(|n| n.id).collect();

            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("点の出力");
                for id in sources {
                    ui.horizontal_wrapped(|ui| {
                        for (port, axis) in AXES {
                            let endpoint = PortRef { node: id, port };
                            let selected = self.pending.as_ref().is_some_and(|(p, _)| *p == endpoint);
                            let output = ui.push_id(("source", id, port), |ui| ui.add(egui::Button::new(format!("#{id} 出力 {axis}")).selected(selected))).inner;
                            if output.clicked() {
                                output.request_focus();
                                match self.session.begin_wire(endpoint) {
                                    Ok(gesture) => self.pending = Some((endpoint, gesture)),
                                    Err(err) => self.notice = err,
                                }
                            }
                        }
                    });
                }
                ui.heading("足し算の入力");
                for id in targets {
                    ui.horizontal_wrapped(|ui| {
                        for (key, name) in [("a", "A"), ("b", "B")] {
                            if ui.push_id(("target", id, key), |ui| ui.add_enabled(self.pending.is_some(), egui::Button::new(format!("#{id} 入力 {name}")))).inner.clicked() {
                                self.target(id, key);
                            }
                            if let Some(source) = self.session.document().wires.iter().find(|w| w.to == id && w.input == key).map(|w| w.from) {
                                ui.label(format!("← {}", source_caption(&point_sources, source)));
                                let remove = ui.push_id(("disconnect", id, key), |ui|
                                    ui.add_enabled(self.pending.is_none(), egui::Button::new(format!("#{id} 入力 {name} の配線を外す")))
                                ).inner;
                                if remove.clicked() {
                                    self.disconnect(id, key, source);
                                }
                            }
                        }
                    });
                }
                ui.label("点と足し算の候補はそれぞれ最大256ノードまで表示します。");
            });
        });
    }
}

struct EditorWatch {
    stop: Arc<AtomicBool>,
    deadline: Instant,
}
impl solidcraft_kernel::watch::Watch for EditorWatch {
    fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || Instant::now() >= self.deadline
    }
    fn progress(&self, _: &'static str, _: usize, _: usize) {}
}
struct OpenTask {
    stop: Arc<AtomicBool>,
    ready: mpsc::Receiver<Result<Editor, String>>,
}
impl Drop for OpenTask {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct OpeningEditor {
    label: String,
    task: Option<OpenTask>,
    editor: Option<Editor>,
    notice: String,
}
impl OpeningEditor {
    fn start(path: PathBuf, ctx: &egui::Context) -> Self {
        use solidcraft_kernel::watch::{Watch, watching};
        let label: String = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .take(100)
            .collect();
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let (tx, ready) = mpsc::sync_channel(1);
        let context = ctx.clone();
        let started = std::thread::Builder::new()
            .name("nodes-port-editor-open".into())
            .spawn(move || {
                let watch = Arc::new(EditorWatch {
                    stop: signal.clone(),
                    deadline: Instant::now() + Duration::from_secs(30),
                });
                let result = watching(watch.clone(), || {
                    Editor::open_with_cancel(path, &|| watch.cancelled())
                });
                let result = if watch.cancelled() {
                    Err("作品の読み込みを停止しました。".into())
                } else {
                    result
                };
                if !signal.load(Ordering::Relaxed) {
                    let _ = tx.send(result);
                    context.request_repaint();
                }
            });
        if started.is_ok() {
            Self {
                label,
                task: Some(OpenTask { stop, ready }),
                editor: None,
                notice: String::new(),
            }
        } else {
            Self {
                label,
                task: None,
                editor: None,
                notice: "読み込みを開始できませんでした。".into(),
            }
        }
    }
}

impl eframe::App for OpeningEditor {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(editor) = &mut self.editor {
            editor.update(ctx, frame);
            return;
        }
        let mut clicked = false;
        let mut held = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.task.is_some() {
                ui.heading("読み込み中");
                ui.label(&self.label);
                ui.spinner();
                let button = ui.button("読み込みを中止");
                clicked = button.clicked();
                held = button.is_pointer_button_down_on();
            } else {
                ui.label(&self.notice);
            }
        });
        if clicked {
            self.task.take(); // Drop sets the owned worker's latch.
            self.notice = "作品の読み込みを停止しました。".into();
            ctx.request_repaint();
            return;
        }
        if held {
            return; // A worker repaint cannot remove a held Stop button.
        }
        if let Some(task) = &self.task {
            match task.ready.try_recv() {
                Ok(Ok(editor)) => self.editor = Some(editor),
                Ok(Err(error)) => self.notice = error,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.notice = "作品を読み込めませんでした。".into()
                }
                Err(mpsc::TryRecvError::Empty) => return,
            }
            self.task.take();
            ctx.request_repaint();
        }
    }
}

pub(crate) fn launch(path: &Path, icon: egui::IconData) -> eframe::Result<()> {
    let path = path.to_owned();
    eframe::run_native(
        "NODES · 複数出力の配線",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([760., 620.])
                .with_icon(icon),
            renderer: eframe::Renderer::Glow,
            ..Default::default()
        },
        Box::new(move |cc| {
            crate::theme::configure(&cc.egui_ctx, crate::theme::Mode::Dark);
            Ok(Box::new(OpeningEditor::start(path, &cc.egui_ctx)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::{
        model::{Graph, Value},
        multi_port::{PortEvaluator, PortProject},
        persistence::Project,
    };
    use std::fs;

    fn find(shape: &egui::Shape, exact: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == exact => Some(t.pos + t.galley.size() * 0.5),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, exact)),
            _ => None,
        }
    }

    #[test]
    fn held_stop_beats_editor_worker_completion_without_file_actions() {
        let staged = PortProject::from_legacy(Project::new("late", Graph::default()))
            .unwrap()
            .encode()
            .unwrap();
        let (tx, ready) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let mut opening = OpeningEditor {
            label: "試作.morph".into(),
            task: Some(OpenTask {
                stop: stop.clone(),
                ready,
            }),
            editor: None,
            notice: String::new(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut draw = |v: &mut OpeningEditor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720., 640.),
                    )),
                    events,
                    ..Default::default()
                },
                |g| eframe::App::update(v, g, &mut frame),
            )
        };
        let first = draw(&mut opening, vec![]);
        let contains =
            |f: &egui::FullOutput, name: &str| f.shapes.iter().find_map(|s| find(&s.shape, name));
        let at = contains(&first, "読み込みを中止").unwrap();
        assert!(contains(&first, "別名でコピーを保存").is_none());
        let event = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = draw(
            &mut opening,
            vec![egui::Event::PointerMoved(at), event(true)],
        );
        tx.send(Ok(Editor {
            source: PathBuf::from("never-saved.morph"),
            session: PortSession::open_tagged(&staged).unwrap(),
            pending: None,
            filename: String::new(),
            notice: String::new(),
            last_copy: None,
        }))
        .unwrap();
        let held = draw(&mut opening, vec![]);
        assert!(contains(&held, "読み込みを中止").is_some() && opening.editor.is_none());
        let _ = draw(&mut opening, vec![event(false)]);
        let last = draw(&mut opening, vec![]);
        assert!(stop.load(Ordering::Relaxed) && opening.task.is_none() && opening.editor.is_none());
        assert!(contains(&last, "作品の読み込みを停止しました。").is_some());
        assert!(contains(&last, "別名でコピーを保存").is_none());
    }

    #[test]
    fn real_editor_worker_opens_only_tagged_projects_without_writing() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-port-open-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let path = dir.0.join("tagged.morph");
        let legacy = dir.0.join("ordinary.morph");
        let project = Project::new("loaded", Graph::default());
        let old = serde_json::to_vec(&project).unwrap();
        let tagged = PortProject::from_legacy(project).unwrap().encode().unwrap();
        fs::write(&path, &tagged).unwrap();
        fs::write(&legacy, &old).unwrap();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |open: &mut OpeningEditor| {
            let _ = ctx.run(egui::RawInput::default(), |g| {
                eframe::App::update(open, g, &mut frame)
            });
        };
        for (p, expected) in [(&path, Some(&tagged)), (&legacy, None)] {
            let mut open = OpeningEditor::start(p.clone(), &ctx);
            let end = Instant::now() + Duration::from_secs(2);
            while open.task.is_some() {
                assert!(Instant::now() < end);
                paint(&mut open);
                std::thread::sleep(Duration::from_millis(2));
            }
            match (open.editor, expected) {
                (Some(e), Some(bytes)) => {
                    assert_eq!(e.session.encoded(), bytes);
                    assert!(!e.session.can_undo() && !e.session.can_redo());
                    assert!(e.pending.is_none() && e.last_copy.is_none());
                }
                (None, None) => assert!(!open.notice.is_empty()),
                _ => panic!("strict tagged opening mismatch"),
            }
        }
        assert_eq!(fs::read(&path).unwrap(), tagged);
        assert_eq!(fs::read(&legacy).unwrap(), old);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }

    #[test]
    fn reopened_wire_can_be_disconnected_without_touching_a_different_input() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-wire-unlink-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let origin = dir.0.join("original.morph");
        let dest = dir.0.join("別名.morph");
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let one = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let two = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        graph.node_mut(point).unwrap().params.insert("x".into(), 2.);
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert("z".into(), 19.);
        graph.node_mut(one).unwrap().params.insert("b".into(), 100.);
        graph.node_mut(two).unwrap().params.insert("b".into(), 100.);
        let mut before = PortProject::from_legacy(Project::new("loaded wiring", graph)).unwrap();
        before
            .connect(
                PortRef {
                    node: point,
                    port: Z_PORT,
                },
                one,
                "a",
            )
            .unwrap();
        before
            .connect(
                PortRef {
                    node: point,
                    port: X_PORT,
                },
                two,
                "a",
            )
            .unwrap();
        let before = before.encode().unwrap();
        fs::write(&origin, &before).unwrap();
        let mut e = Editor::open(origin.clone()).unwrap();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut window = eframe::Frame::_new_kittest();
        let mut run = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(760., 630.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut window),
            )
        };
        let mut click = |e: &mut Editor, key: &str| {
            let s = run(e, vec![]);
            let at = s.shapes.iter().find_map(|s| find(&s.shape, key)).unwrap();
            let evt = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = run(e, vec![egui::Event::PointerMoved(at), evt(true)]);
            let _ = run(e, vec![evt(false)]);
        };
        assert!(!e.session.can_undo());
        click(&mut e, &format!("#{one} 入力 A の配線を外す"));
        let removed = e.session.encoded().to_vec();
        assert!(e.session.document().wires.iter().all(|w| w.to != one));
        assert_eq!(e.session.document().wires.len(), 1);
        assert!(e.session.document().wires.iter().any(|w| w.to == two
            && w.from
                == PortRef {
                    node: point,
                    port: X_PORT
                }));
        click(&mut e, "元に戻す");
        assert_eq!(e.session.encoded(), before);
        click(&mut e, "やり直す");
        assert_eq!(e.session.encoded(), removed);
        e.filename = "別名.morph".into();
        click(&mut e, "別名でコピーを保存");
        assert_eq!(fs::read(&origin).unwrap(), before);
        let reopened = PortProject::load_tagged(&dest).unwrap();
        let refs = [PortRef::primary(one), PortRef::primary(two)];
        let v = PortEvaluator::default()
            .evaluate(&reopened, &refs, &|| false)
            .unwrap();
        for (id, expected) in refs.into_iter().zip([100., 102.]) {
            assert!(
                matches!(v.outputs[&id].as_ref().unwrap().branches.values().next().unwrap().as_slice(),[Value::Number(n)] if *n==expected)
            );
        }
    }

    #[test]
    fn compact_source_captions_distinguish_point_axis_and_other_port_identity() {
        let mut g = Graph::default();
        let point = g.add(NodeKind::Point, [0.; 2]).unwrap();
        let dispatch = g.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let number = g.add(NodeKind::Number, [0.; 2]).unwrap();
        let a = g.add(NodeKind::Add, [0.; 2]).unwrap();
        let b = g.add(NodeKind::Add, [0.; 2]).unwrap();
        let mut doc = PortProject::from_legacy(Project::new("試験", g)).unwrap();
        doc.connect(
            PortRef {
                node: point,
                port: Z_PORT,
            },
            a,
            "a",
        )
        .unwrap();
        doc.connect(
            PortRef {
                node: dispatch,
                port: 1,
            },
            a,
            "b",
        )
        .unwrap();
        doc.connect(PortRef::primary(number), b, "a").unwrap();
        let before = doc.encode().unwrap();

        fn visible(frame: &egui::FullOutput, exact: &str) -> Option<egui::Pos2> {
            fn text(shape: &egui::Shape, clip: egui::Rect, exact: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(t)
                        if t.galley.text() == exact
                            && !t.galley.elided
                            && clip.contains(t.pos)
                            && clip.contains(t.pos + t.galley.size()) =>
                    {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|s| text(s, clip, exact)),
                    _ => None,
                }
            }
            frame
                .shapes
                .iter()
                .find_map(|s| text(&s.shape, s.clip_rect, exact))
        }

        for [w, h] in [[360., 500.], [560., 400.]] {
            let mut editor = Editor {
                source: PathBuf::from("unwritten.morph"),
                session: PortSession::open_tagged(&before).unwrap(),
                pending: None,
                filename: String::new(),
                notice: String::new(),
                last_copy: None,
            };
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let mut frame = eframe::Frame::_new_kittest();
            let mut paint = |e: &mut Editor, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w, h),
                        )),
                        events,
                        ..Default::default()
                    },
                    |c| eframe::App::update(e, c, &mut frame),
                )
            };
            let _ = paint(&mut editor, vec![]);
            let f = paint(&mut editor, vec![]);
            let z_caption = format!("← #{point} 出力 Z");
            for expected in [z_caption.clone(), format!("← #{dispatch} 出力ポート 1")] {
                assert!(visible(&f, &expected).is_some(), "{w}×{h}: {expected}");
            }
            assert!(visible(&f, &format!("← #{dispatch} 出力 X")).is_none());
            assert!(visible(&f, &format!("← #{point} / 3")).is_none());
            let at = visible(&f, &format!("#{point} 出力 Z")).unwrap();
            let pointer = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(
                &mut editor,
                vec![egui::Event::PointerMoved(at), pointer(true)],
            );
            let _ = paint(&mut editor, vec![pointer(false)]);
            let f = paint(&mut editor, vec![]);
            assert!(visible(&f, &format!("選択中: #{point} 出力 Z")).is_some());
            assert!(visible(&f, &z_caption).is_some());
            assert!(editor.pending.is_some() && !editor.session.can_undo());
            let ordinary = format!("← #{number} 出力ポート 0");
            if visible(&f, &ordinary).is_none() {
                let _ = paint(
                    &mut editor,
                    vec![
                        egui::Event::PointerMoved(egui::pos2(w * 0.6, h * 0.8)),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0., -180.),
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let mut complete = false;
                for _ in 0..12 {
                    let f = paint(&mut editor, vec![]);
                    if visible(&f, &ordinary).is_some() {
                        complete = true;
                        break;
                    }
                }
                assert!(complete, "{w}×{h}: {ordinary} not visible after scrolling");
            }
            assert_eq!(editor.session.encoded(), before);
        }
    }

    #[test]
    fn compact_wide_filename_saves_normal_by_keyboard_and_tagged_by_pointer() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-compact-save-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let origin = dir.0.join("原本.morph");
        let before = PortProject::from_legacy(Project::new("試験", Graph::default()))
            .unwrap()
            .encode()
            .unwrap();
        fs::write(&origin, &before).unwrap();
        let mut editor = Editor::open(origin.clone()).unwrap();
        let original_lease = editor.session.lease();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 585.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        fn visible(frame: &egui::FullOutput, exact: &str) -> Option<egui::Pos2> {
            fn find(shape: &egui::Shape, clip: egui::Rect, exact: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(t)
                        if t.galley.text() == exact
                            && !t.galley.elided
                            && clip.contains(t.pos)
                            && clip.contains(t.pos + t.galley.size()) =>
                    {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, clip, exact)),
                    _ => None,
                }
            }
            frame
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, s.clip_rect, exact))
        }
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            pressed,
            modifiers,
            physical_key: None,
            repeat: false,
        };
        let initial = paint(&mut editor, vec![]);
        assert!(visible(&initial, "コピーのファイル名").is_some());
        let field = visible(&initial, "作品-配線.morph").unwrap();
        let _ = paint(
            &mut editor,
            vec![egui::Event::PointerMoved(field), pointer(field, true)],
        );
        let _ = paint(&mut editor, vec![pointer(field, false)]);
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new("typed-port-copy-name"))));
        let normal = format!("{}-通常.morph", "設".repeat(70));
        let typed = format!("{}-試験.morph", "幅".repeat(70));
        let long = paint(&mut editor, vec![egui::Event::Text(normal.clone())]);
        assert_eq!(editor.filename, normal);
        let typed_button = visible(&long, "別名でコピーを保存").unwrap();
        assert!(visible(&long, "通常形式のコピーを保存").is_some());
        assert!(field.y < typed_button.y);
        for _ in 0..2 {
            let _ = paint(
                &mut editor,
                vec![key(egui::Key::Tab, true, egui::Modifiers::NONE)],
            );
            let _ = paint(
                &mut editor,
                vec![key(egui::Key::Tab, false, egui::Modifiers::NONE)],
            );
        }
        let _ = paint(
            &mut editor,
            vec![key(egui::Key::Enter, true, egui::Modifiers::NONE)],
        );
        let _ = paint(
            &mut editor,
            vec![key(egui::Key::Enter, false, egui::Modifiers::NONE)],
        );
        let ordinary = dir.0.join(&normal);
        assert_eq!(
            editor.last_copy.as_deref(),
            Some(ordinary.as_path()),
            "{}",
            editor.notice
        );
        assert!(nodes::persistence::load(&ordinary).is_ok());
        assert!(PortProject::load_tagged(&ordinary).is_err());

        let _ = paint(
            &mut editor,
            vec![egui::Event::PointerMoved(field), pointer(field, true)],
        );
        let _ = paint(&mut editor, vec![pointer(field, false)]);
        let _ = paint(
            &mut editor,
            vec![
                key(egui::Key::A, true, egui::Modifiers::COMMAND),
                egui::Event::Text(typed.clone()),
            ],
        );
        let f = paint(
            &mut editor,
            vec![key(egui::Key::A, false, egui::Modifiers::COMMAND)],
        );
        assert_eq!(editor.filename, typed);
        let p = visible(&f, "別名でコピーを保存").unwrap();
        let _ = paint(
            &mut editor,
            vec![egui::Event::PointerMoved(p), pointer(p, true)],
        );
        let _ = paint(&mut editor, vec![pointer(p, false)]);
        let tagged = dir.0.join(&typed);
        assert_eq!(
            editor.last_copy.as_deref(),
            Some(tagged.as_path()),
            "{}",
            editor.notice
        );
        assert_eq!(fs::read(tagged).unwrap(), before);
        assert_eq!(fs::read(&origin).unwrap(), before);
        assert!(editor.session.lease_is_current(&original_lease) && !editor.session.can_undo());
        assert_eq!(editor.source, origin);
    }

    #[test]
    fn normal_copy_click_exports_shared_coordinate_cards_without_changing_editor() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-normal-copy-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let original = dir.0.join("元の作品.morph");
        let destination = dir.0.join("通常形式.morph");
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [100., 300.]).unwrap();
        let first = graph.add(NodeKind::Add, [500., 0.]).unwrap();
        let second = graph.add(NodeKind::Add, [500., 300.]).unwrap();
        let other = graph.add(NodeKind::Add, [500., 600.]).unwrap();
        for (axis, n) in [("x", 2.), ("y", 7.), ("z", 19.)] {
            graph.node_mut(point).unwrap().params.insert(axis.into(), n);
        }
        for (id, n) in [(first, 100.), (second, 200.), (other, 100.)] {
            graph.node_mut(id).unwrap().params.insert("b".into(), n);
        }
        let mut doc = PortProject::from_legacy(Project::new("配線を移す", graph)).unwrap();
        let z = PortRef {
            node: point,
            port: Z_PORT,
        };
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        doc.connect(z, second, "a").unwrap();
        doc.connect(x, other, "a").unwrap();
        let original_bytes = doc.encode().unwrap();
        fs::write(&original, &original_bytes).unwrap();
        let mut editor = Editor::open(original.clone()).unwrap();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(860., 680.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let at = paint(e, vec![])
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label))
                .unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        click(&mut editor, &mut paint, &format!("#{point} 出力 Z"));
        click(&mut editor, &mut paint, &format!("#{first} 入力 A"));
        let edited = editor.session.encoded().to_vec();
        let lease = editor.session.lease();
        assert!(editor.session.can_undo() && !editor.session.can_redo());
        click(&mut editor, &mut paint, "作品-配線.morph");
        let _ = paint(
            &mut editor,
            vec![egui::Event::Text("通常形式.morph".into())],
        );
        click(&mut editor, &mut paint, "通常形式のコピーを保存");
        assert!(
            editor.notice.contains("通常形式でコピーを保存"),
            "{}",
            editor.notice
        );
        assert_eq!(editor.last_copy.as_deref(), Some(destination.as_path()));
        assert_eq!(editor.source, original);
        assert_eq!(editor.session.encoded(), edited);
        assert!(editor.session.lease_is_current(&lease));
        assert!(editor.session.can_undo() && !editor.session.can_redo());
        assert_eq!(fs::read(&original).unwrap(), original_bytes);
        let saved = fs::read(&destination).unwrap();
        let plain = nodes::persistence::load(&destination).unwrap();
        assert_eq!(plain.graph.nodes.len(), 6);
        assert!(PortProject::load_tagged(&destination).is_err());
        let adapter = plain.graph.node(first).unwrap().inputs["a"];
        assert_eq!(plain.graph.node(second).unwrap().inputs["a"], adapter);
        assert_ne!(plain.graph.node(other).unwrap().inputs["a"], adapter);
        assert_eq!(
            plain.graph.node(adapter).unwrap().kind,
            NodeKind::PointComponent
        );
        let result = nodes::engine::Evaluator::default().evaluate(&plain.graph, &|| false);
        let scalar = |id| {
            result.outputs[&id]
                .as_ref()
                .unwrap()
                .branches
                .values()
                .flatten()
                .next()
                .unwrap()
                .number()
                .unwrap()
        };
        assert_eq!(
            [scalar(first), scalar(second), scalar(other)],
            [119., 219., 102.]
        );

        click(&mut editor, &mut paint, "通常形式のコピーを保存");
        assert!(editor.notice.contains("すでにファイルがあります"));
        assert_eq!(fs::read(&destination).unwrap(), saved);
        assert_eq!(fs::read(&original).unwrap(), original_bytes);
        assert!(editor.session.lease_is_current(&lease));
        click(&mut editor, &mut paint, "元に戻す");
        assert_eq!(editor.session.encoded(), original_bytes);
        click(&mut editor, &mut paint, "やり直す");
        assert_eq!(editor.session.encoded(), edited);
    }

    #[test]
    fn real_pointer_selects_typed_z_undoes_and_saves_without_overwriting() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-port-panel-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let source = dir.0.join("original.morph");
        let dest = dir.0.join("別名.morph");
        let mut graph = Graph::default();
        let p = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        graph.node_mut(p).unwrap().params.insert("z".into(), 19.);
        graph
            .node_mut(target)
            .unwrap()
            .params
            .insert("b".into(), 100.);
        let before = PortProject::from_legacy(Project::new("beta", graph))
            .unwrap()
            .encode()
            .unwrap();
        fs::write(&source, &before).unwrap();
        let mut editor = Editor::open(source.clone()).unwrap();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720., 660.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let click = |paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     e: &mut Editor,
                     name: &str| {
            let snap = paint(e, vec![]);
            let at = snap
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, name))
                .unwrap_or_else(|| panic!("missing {name}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        click(&mut paint, &mut editor, &format!("#{p} 出力 Z"));
        assert_eq!(editor.session.encoded(), before);
        let _ = paint(&mut editor, vec![key(egui::Key::Escape, true)]);
        let _ = paint(&mut editor, vec![key(egui::Key::Escape, false)]);
        assert!(editor.pending.is_none());
        click(&mut paint, &mut editor, &format!("#{target} 入力 A"));
        assert_eq!(editor.session.encoded(), before);
        assert!(!editor.session.can_undo());
        click(&mut paint, &mut editor, &format!("#{p} 出力 Z"));
        assert!(editor.pending.is_some());
        // Tab moves from the focused Z control to the first enabled input.
        let _ = paint(&mut editor, vec![key(egui::Key::Tab, true)]);
        let _ = paint(&mut editor, vec![key(egui::Key::Tab, false)]);
        let _ = paint(&mut editor, vec![key(egui::Key::Enter, true)]);
        let _ = paint(&mut editor, vec![key(egui::Key::Enter, false)]);
        let after = editor.session.encoded().to_vec();
        assert_ne!(
            after,
            before,
            "selection / notice {:?}: {}",
            editor.pending.as_ref().map(|p| p.0),
            editor.notice
        );
        assert_eq!(
            editor.session.document().wires[0].from,
            PortRef {
                node: p,
                port: Z_PORT
            }
        );
        click(&mut paint, &mut editor, "元に戻す");
        assert_eq!(editor.session.encoded(), before);
        click(&mut paint, &mut editor, "やり直す");
        assert_eq!(editor.session.encoded(), after);
        click(&mut paint, &mut editor, "作品-配線.morph");
        let _ = paint(&mut editor, vec![egui::Event::Text("別名.morph".into())]);
        click(&mut paint, &mut editor, "別名でコピーを保存");
        assert_eq!(editor.last_copy.as_deref(), Some(dest.as_path()));
        assert_eq!(fs::read(&dest).unwrap(), after);
        click(&mut paint, &mut editor, "別名でコピーを保存");
        assert!(editor.notice.contains("すでにファイルがあります"));
        assert_eq!(fs::read(&dest).unwrap(), after);
        assert!(editor.session.can_undo());
        let reopened = PortProject::load_tagged(&dest).unwrap();
        assert_eq!(reopened.project.graph.nodes.len(), 2);
        assert_eq!(
            reopened.wires[0].from,
            PortRef {
                node: p,
                port: Z_PORT
            }
        );
        let v = PortRef::primary(target);
        let r = PortEvaluator::default()
            .evaluate(&reopened, &[v], &|| false)
            .unwrap();
        assert!(
            matches!(r.outputs[&v].as_ref().unwrap().branches.values().next().unwrap().as_slice(),[Value::Number(n)] if *n==119.)
        );
        assert_eq!(fs::read(&source).unwrap(), before);
    }
}
