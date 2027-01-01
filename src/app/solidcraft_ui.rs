//! SolidCraft 連携 window: send, automatic update and import. All talking to SolidCraft happens
//! on a background thread, so the canvas stays responsive.

use super::*;
use nodes::solidcraft_link::{self as link, Care, Installation, SendError, Shapes, Target};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

enum Done {
    Sent(link::Report),
    Received(PathBuf),
}

struct Job {
    reply: Receiver<Result<(Installation, Done), SendError>>,
    cancel: Arc<AtomicBool>,
    document: u64,
    sending: bool,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct SolidcraftUi {
    open: bool,
    /// Edit a `.sc` file instead of the design open in SolidCraft.
    to_file: bool,
    file: String,
    /// Send again after every recalculation.
    live: bool,
    sent_serial: Option<u64>,
    job: Option<Job>,
    found: Option<Installation>,
    message: Option<(String, bool)>,
    /// Where and what the last send tried.
    tried: Option<(Target, u64)>,
    /// `tried`, when it was refused only because later features might move. The user's consent
    /// counts for that target and result alone.
    doubtful: Option<(Target, u64)>,
    /// The project file this state belongs to: "Save As" starts a new link.
    project: Option<PathBuf>,
    warnings: Vec<String>,
}

impl SolidcraftUi {
    pub(super) fn open(&mut self) {
        self.open = true;
    }

    /// Another project must not be sent into the previous project's design.
    pub(super) fn project_changed(&mut self) {
        *self = Self {
            open: self.open,
            to_file: self.to_file,
            found: self.found.take(),
            project: self.project.take(),
            ..Self::default()
        };
    }
}

impl NodesApp {
    fn solidcraft_target(&self) -> Result<Target, String> {
        if !self.solidcraft.to_file {
            return Ok(Target::App);
        }
        let text = self.solidcraft.file.trim().trim_matches('"');
        let path = PathBuf::from(text);
        if !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("sc"))
        {
            return Err(".sc ファイルの場所を C:\\ から入力してください。".into());
        }
        Ok(Target::File(path))
    }

    fn solidcraft_project(&self) -> Result<PathBuf, String> {
        self.file_path
            .clone()
            .ok_or_else(|| "先に作品を保存してください。連携ファイルを作品の隣に置きます。".into())
    }

    fn start_solidcraft(
        &mut self,
        ctx: &egui::Context,
        sending: bool,
        work: impl FnOnce(&Installation, &dyn Fn() -> bool) -> Result<Done, SendError> + Send + 'static,
    ) {
        let known = self.solidcraft.found.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (send, reply) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let stop = || stop.load(Ordering::Relaxed);
            let result = known
                .map_or_else(|| link::find(&stop), Ok)
                .map_err(SendError::from)
                .and_then(|installation| {
                    let done = work(&installation, &stop)?;
                    Ok((installation, done))
                });
            let _ = send.send(result);
            ctx.request_repaint();
        });
        self.solidcraft.message = None;
        self.solidcraft.warnings.clear();
        self.solidcraft.doubtful = None;
        self.solidcraft.job = Some(Job {
            reply,
            cancel,
            document: self.document_generation,
            sending,
        });
    }

    fn send_to_solidcraft(&mut self, ctx: &egui::Context, care: Care) -> Result<(), String> {
        // Without an Output node the selection is sent, which must never happen by itself.
        if care == Care::Automatic && !self.has_output() {
            return Err("「出力」ノードが無くなったため、自動の送信を止めました。".into());
        }
        let project = self.solidcraft_project()?;
        let target = self.solidcraft_target()?;
        let shapes = Shapes::from_trees(&self.result_trees()?);
        let name = self.project.name.clone();
        self.solidcraft.sent_serial = Some(self.evaluation_serial);
        self.solidcraft.tried = Some((target.clone(), self.evaluation_serial));
        self.start_solidcraft(ctx, true, move |installation, stop| {
            link::send(
                installation,
                &shapes,
                &name,
                &link::link_folder(&project),
                &target,
                care,
                stop,
            )
            .map(Done::Sent)
        });
        Ok(())
    }

    fn receive_from_solidcraft(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let destination = link::link_folder(&self.solidcraft_project()?).join("design.step");
        let source = self.solidcraft_target()?;
        // The import changes the graph; sending that back would replace its own source.
        self.solidcraft.live = false;
        self.start_solidcraft(ctx, false, move |installation, stop| {
            link::receive(installation, &source, &destination, stop)?;
            Ok(Done::Received(destination))
        });
        Ok(())
    }

    fn finish_solidcraft(&mut self) {
        let Some(job) = &self.solidcraft.job else {
            return;
        };
        let result = match job.reply.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err(SendError::from("連携の処理が途中で止まりました。"))
            }
        };
        let current = job.document == self.document_generation;
        self.solidcraft.job = None;
        if !current {
            return;
        }
        match result {
            Ok((installation, done)) => {
                self.solidcraft.found = Some(installation);
                let message = match done {
                    Done::Sent(report) => {
                        let message = report.message();
                        if !report.warnings.is_empty() {
                            // Show the warning before another automatic send can hide it.
                            self.solidcraft.live = false;
                            self.solidcraft.open = true;
                        }
                        self.solidcraft.warnings = report.warnings;
                        message
                    }
                    Done::Received(path) => {
                        self.solidcraft.live = false;
                        self.show_received_design(&path);
                        "SolidCraft の設計を design.step に取り込みました".into()
                    }
                };
                self.solidcraft.message = Some((message, false));
            }
            Err(error) => {
                self.solidcraft.live = false;
                self.solidcraft.found = None;
                let doubt = matches!(error, SendError::Doubt(_));
                self.solidcraft.doubtful = self.solidcraft.tried.take().filter(|_| doubt);
                self.solidcraft.open = true;
                let error = error.to_string();
                self.notify(error.clone(), true);
                self.solidcraft.message = Some((error, true));
            }
        }
    }

    /// The first import adds a node; later ones refresh it and whatever is connected to it.
    fn show_received_design(&mut self, path: &Path) {
        let exists =
            self.project.graph.nodes.iter().any(|node| {
                node.kind == NodeKind::ExactStepImport && Path::new(&node.script) == path
            });
        if exists {
            self.queue_compute();
        } else {
            self.set_import_file(path, NodeKind::ExactStepImport, None, None);
        }
    }

    fn has_output(&self) -> bool {
        self.project
            .graph
            .nodes
            .iter()
            .any(|node| node.kind == NodeKind::Output)
    }

    pub(super) fn solidcraft_tick(&mut self, ctx: &egui::Context) {
        if self.solidcraft.project != self.file_path {
            if self.solidcraft.project.is_some() {
                self.solidcraft.project_changed();
            }
            self.solidcraft.project = self.file_path.clone();
        }
        self.finish_solidcraft();
        let ui = &self.solidcraft;
        if !ui.live
            || ui.job.is_some()
            || self.stale()
            || self.timeline.playing()
            || ui.sent_serial == Some(self.evaluation_serial)
        {
            return;
        }
        if let Err(error) = self.send_to_solidcraft(ctx, Care::Automatic) {
            self.solidcraft.live = false;
            self.notify(error.clone(), true);
            self.solidcraft.message = Some((error, true));
        }
    }

    /// The strip uses the same target, cancellation and conflict handling as the full dialog.
    pub(super) fn solidcraft_strip(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        expanded: bool,
    ) {
        let state = &self.solidcraft;
        let busy = state.job.is_some();
        let (status, color) = match (&state.job, &state.message) {
            (Some(job), _) if job.sending => ("送信中", theme::teal()),
            (Some(_), _) => ("受信中", theme::teal()),
            (_, Some((_, true))) => ("要確認", theme::error()),
            _ if state.live => ("自動", theme::teal()),
            _ if state.to_file => ("ファイル", theme::muted()),
            _ if state.found.is_some() => ("通信済み", theme::teal()),
            _ => ("未接続", theme::muted()),
        };
        let target = if state.to_file {
            state.file.as_str()
        } else {
            "開いている SolidCraft"
        };
        let label = egui::RichText::new(format!("SolidCraft  ·  {status}")).color(color);
        let details = ui
            .add(egui::Button::new(label).frame(false))
            .on_hover_text(format!("連携先と履歴を確認\n{target}"))
            .clicked();
        if details {
            self.solidcraft.open();
        }
        if !expanded {
            return;
        }
        let auto_allowed = self.solidcraft.live
            || (!busy && self.solidcraft.sent_serial.is_some() && self.has_output());
        ui.add_enabled(
            auto_allowed,
            egui::Checkbox::new(&mut self.solidcraft.live, "自動"),
        )
        .on_hover_text("再計算後に出力の形状を送ります")
        .on_disabled_hover_text("出力ノードをつなぎ、一度送ってください");
        let receive = ui
            .add_enabled_ui(!busy, |ui| {
                studio::labelled(ui, studio::Icon::Receive, "取り込む")
            })
            .inner
            .on_hover_text("設計の立体を STEP として取り込みます")
            .clicked();
        let send = ui
            .add_enabled_ui(!busy, |ui| studio::labelled(ui, studio::Icon::Send, "送る"))
            .inner
            .on_hover_text(
                "出力または選択形状を送ります。連携先は SolidCraft ボタンから変更できます",
            )
            .clicked();
        if send || receive {
            let result = if send {
                self.send_to_solidcraft(ctx, Care::Ask)
            } else {
                self.receive_from_solidcraft(ctx)
            };
            if let Err(error) = result {
                self.solidcraft.message = Some((error, true));
                self.solidcraft.open();
            }
        }
    }

    pub(super) fn solidcraft_window(&mut self, ctx: &egui::Context) {
        if !self.solidcraft.open {
            return;
        }
        if self.solidcraft.file.is_empty()
            && let Some(project) = &self.file_path
        {
            self.solidcraft.file = project.with_extension("sc").to_string_lossy().into_owned();
        }
        let has_output = self.has_output();
        let sent = self.solidcraft.sent_serial.is_some();
        let current = self.solidcraft_target().ok();
        let can_insist = self
            .solidcraft
            .doubtful
            .as_ref()
            .is_some_and(|(target, serial)| {
                current.as_ref() == Some(target)
                    && *serial == self.evaluation_serial
                    && !self.stale()
            });
        let (mut open, mut send, mut receive, mut stop) = (true, None, false, false);
        egui::Window::new("SolidCraft 連携")
            .open(&mut open)
            .collapsible(true)
            .resizable(false)
            .default_width(360.)
            .show(ctx, |ui| {
                let state = &mut self.solidcraft;
                let busy = state.job.is_some();
                ui.add_enabled_ui(!busy && !state.live, |ui| {
                    ui.radio_value(&mut state.to_file, false, "開いている SolidCraft");
                    ui.radio_value(&mut state.to_file, true, ".sc ファイル");
                    if state.to_file {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.file)
                                .desired_width(f32::INFINITY),
                        );
                        ui.label(theme::small(
                            "このファイルを SolidCraft で開いているときは、閉じてから送ってください。",
                        ));
                    }
                });
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        if ui
                            .button("SolidCraft へ送る")
                            .on_hover_text("「出力」ノードか、選んだノードの形状を送ります。2回目からは前に送った形状だけを置き換えます。")
                            .clicked()
                        {
                            send = Some(Care::Ask);
                        }
                        receive = ui
                            .button("SolidCraft から取り込む")
                            .on_hover_text("設計の立体を「STEP 読み込み」ノードに入れます。")
                            .clicked();
                    });
                });
                ui.add_enabled(
                    state.live || (!busy && sent && has_output),
                    egui::Checkbox::new(&mut state.live, "計算が終わるたびに自動で送る"),
                )
                .on_disabled_hover_text("「出力」ノードにつなぎ、一度送ると使えます。");
                if let Some(job) = &state.job {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let stopping = job.cancel.load(Ordering::Relaxed);
                        ui.label(match (stopping, job.sending) {
                            (true, _) => "中止しています…",
                            (_, true) => "送っています…",
                            _ => "取り込んでいます…",
                        });
                        stop = ui
                            .add_enabled(!stopping, egui::Button::new("中止"))
                            .clicked();
                    });
                } else if let Some((message, error)) = &state.message {
                    if *error {
                        ui.colored_label(theme::error(), message);
                    } else {
                        ui.label(theme::small(message.clone()));
                    }
                    if can_insist && ui.button("それでも送る").clicked() {
                        send = Some(Care::Force);
                    }
                    egui::ScrollArea::vertical()
                        .max_height(160.)
                        .show(ui, |ui| {
                            for warning in &state.warnings {
                                ui.colored_label(theme::error(), format!("⚠ {warning}"));
                            }
                        });
                }
            });
        self.solidcraft.open = open;
        if stop {
            // The job stays until its worker has ended, so no second one can overlap it.
            self.solidcraft.live = false;
            if let Some(job) = &self.solidcraft.job {
                job.cancel.store(true, Ordering::Relaxed);
            }
        }
        let started = if let Some(care) = send {
            self.send_to_solidcraft(ctx, care)
        } else if receive {
            self.receive_from_solidcraft(ctx)
        } else {
            Ok(())
        };
        if let Err(error) = started {
            self.solidcraft.message = Some((error, true));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Harness {
        app: NodesApp,
        ctx: egui::Context,
        viewport: eframe::Frame,
        time: f64,
    }

    impl Harness {
        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1800., 1000.),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let (app, viewport) = (&mut self.app, &mut self.viewport);
            self.ctx
                .run(input, |ctx| eframe::App::update(app, ctx, viewport))
        }

        fn settle(&mut self) {
            let started = Instant::now();
            loop {
                self.frame(vec![]);
                let app = &self.app;
                let waiting = app.solidcraft.live
                    && app.solidcraft.sent_serial != Some(app.evaluation_serial);
                if app.solidcraft.job.is_none() && !app.stale() && !waiting {
                    self.frame(vec![]);
                    return;
                }
                assert!(started.elapsed() < Duration::from_secs(120), "too slow");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn find(&mut self, text: &str) -> Option<egui::Pos2> {
            fn search(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(label) if label.galley.text() == text => {
                        Some(label.pos + label.galley.size() / 2.)
                    }
                    egui::Shape::Vec(list) => list.iter().find_map(|shape| search(shape, text)),
                    _ => None,
                }
            }
            let output = self.frame(vec![]);
            output
                .shapes
                .iter()
                .rev()
                .find_map(|shape| search(&shape.shape, text))
        }

        fn click(&mut self, text: &str) {
            let pos = self
                .find(text)
                .unwrap_or_else(|| panic!("「{text}」 is not shown"));
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
            self.settle();
        }

        fn message(&self) -> (String, bool) {
            self.app.solidcraft.message.clone().unwrap()
        }
    }

    #[test]
    #[ignore = "needs SolidCraft"]
    fn the_window_sends_updates_imports_and_asks() {
        let scratch =
            std::env::temp_dir().join(format!("nodes-solidcraft-ui-{}", std::process::id()));
        std::fs::create_dir(&scratch).unwrap();
        let path = scratch.join("箱.morph");
        let mut graph = Graph::default();
        let solid = graph.add(NodeKind::ExactBox, [0., 0.]).unwrap();
        let output = graph.add(NodeKind::Output, [300., 0.]).unwrap();
        graph.connect(solid, output, "geometry").unwrap();
        persistence::save(&path, &Project::new("箱", graph)).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = NodesApp::new(&cc, Some(path), Some(scratch.join("unused.png")));
        let mut ui = Harness {
            app,
            ctx,
            viewport: eframe::Frame::_new_kittest(),
            time: 0.,
        };
        ui.app.solidcraft.open();
        ui.settle();
        const LIVE: &str = "計算が終わるたびに自動で送る";
        ui.click(LIVE);
        assert!(!ui.app.solidcraft.live, "nothing was sent yet");
        ui.click(".sc ファイル");
        ui.click("SolidCraft へ送る");
        assert!(!ui.message().1, "{:?}", ui.message());
        let design = scratch.join("箱.sc");
        let first = std::fs::read(&design).unwrap();

        ui.click(LIVE);
        assert!(ui.app.solidcraft.live);
        let node = ui.app.project.graph.node_mut(solid).unwrap();
        node.params.insert("height".into(), 12.);
        ui.app.queue_compute();
        ui.settle();
        assert!(ui.app.solidcraft.live, "{:?}", ui.message());
        assert!(first != std::fs::read(&design).unwrap());

        ui.click("SolidCraft から取り込む");
        assert!(!ui.app.solidcraft.live);
        let imported = ui.app.project.graph.nodes.iter();
        let imported = imported
            .clone()
            .find(|node| node.kind == NodeKind::ExactStepImport)
            .unwrap()
            .id;
        let evaluation = ui.app.evaluation.as_ref().unwrap();
        let tree = evaluation.outputs[&imported].as_ref().unwrap();
        let Some(nodes::model::Value::Brep(body)) = tree.branches.values().flatten().next() else {
            panic!("a B-rep expected");
        };
        assert!((body.volume().unwrap() - 40. * 40. * 12.).abs() < 1e-3);

        // Another kind of solid could move later features: the window asks first.
        let node = ui.app.project.graph.node_mut(solid).unwrap();
        node.kind = NodeKind::ExactCylinder;
        node.params.clear();
        ui.app.queue_compute();
        ui.settle();
        let before = std::fs::read(&design).unwrap();
        ui.click("SolidCraft へ送る");
        assert!(ui.message().1);
        assert!(before == std::fs::read(&design).unwrap());
        ui.click("それでも送る");
        assert!(!ui.message().1, "{:?}", ui.message());
        assert!(before != std::fs::read(&design).unwrap());
        assert_eq!(ui.app.solidcraft.warnings.len(), 1);
        drop(ui);
        std::fs::remove_dir_all(&scratch).unwrap();
    }
}
