//! Offline beginner exercise: build, transform, and export a simple shape.
//! Progress follows the actual connected graph, not counts or parameter hashes.

use crate::{theme, ui_polish};
use eframe::egui::{self, RichText};
use nodes::engine::Evaluation;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use std::collections::BTreeSet;

const SETTING_KEY: &str = "tutorial";

const STEPS: [(&str, &str); 5] = [
    (
        "箱を作ろう",
        "空いている所で Tab を押し、「箱」または box を検索して追加します。右の 3D 画面に形が出ます。",
    ),
    (
        "移動につなごう",
        "箱を選び「つないで追加」または Ctrl+Shift+K。「移動」を検索して Enter でつながります。丸から丸へのドラッグでも接続できます。",
    ),
    (
        "位置を変えてみよう",
        "移動を選び、右の設定で X を 20 など 0 以外に変えます。Ctrl+Z で戻せます。",
    ),
    (
        "完成形を指定しよう",
        "移動を選び Ctrl+Shift+K で「出力」を検索して Enter。移動の右の丸から出力の「形状」にドラッグしても接続できます。",
    ),
    (
        "STL に書き出そう",
        "計算が終わったら書き出し画面で形状を確認し、STL の保存先を選びます。ファイルが作成されたらこの実習は完了です。",
    ),
];

/// The first unmet milestone on a single Box -> Move -> Output chain.
/// Undo, disconnection and deletion immediately move progress backwards.
fn practice_progress(graph: &Graph) -> (usize, Vec<NodeId>) {
    let boxes: BTreeSet<NodeId> = graph
        .nodes
        .iter()
        .filter(|node| node.kind == NodeKind::Box && !node.off)
        .map(|node| node.id)
        .collect();
    if boxes.is_empty() {
        return (0, Vec::new());
    }
    let mut connected = false;
    let mut moved = BTreeSet::new();
    for node in &graph.nodes {
        if node.kind != NodeKind::Move
            || node.off
            || !node
                .inputs
                .get("geometry")
                .is_some_and(|id| boxes.contains(id))
        {
            continue;
        }
        connected = true;
        if !node.inputs.contains_key("x")
            && node
                .params
                .get("x")
                .is_some_and(|x| x.is_finite() && *x != 0.)
        {
            moved.insert(node.id);
        }
    }
    if !connected {
        return (1, Vec::new());
    }
    if moved.is_empty() {
        return (2, Vec::new());
    }
    let outputs: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| {
            node.kind == NodeKind::Output
                && !node.off
                && node
                    .inputs
                    .get("geometry")
                    .is_some_and(|id| moved.contains(id))
        })
        .map(|node| node.id)
        .collect();
    (if outputs.is_empty() { 3 } else { 4 }, outputs)
}

pub enum Action {
    Examples,
    NewPractice,
    ExportStl,
}

#[derive(Default)]
pub struct Tutorial {
    active: bool,
    practice_started: bool,
    exported: bool,
}

impl Tutorial {
    /// Active on the first launch only (and never when a file or screenshot was requested).
    pub fn first_run_from(allowed: bool, settings: &ui_polish::SettingsSnapshot) -> Self {
        let done = settings.get(SETTING_KEY).is_some_and(|v| v == "done");
        Self {
            active: allowed && !done,
            ..Self::default()
        }
    }

    pub fn start(&mut self) {
        self.active = true;
        self.project_changed();
    }

    /// A different document cannot satisfy milestones in an earlier exercise.
    pub fn project_changed(&mut self) {
        self.practice_started = false;
        self.exported = false;
    }

    fn observe_graph(&mut self, graph: &Graph) -> Option<usize> {
        if !self.active {
            return None;
        }
        if graph.nodes.is_empty() {
            self.practice_started = true;
        }
        self.practice_started.then(|| practice_progress(graph).0)
    }

    /// Called only after the exporter has successfully written an explicit Output STL.
    pub fn record_stl_export(&mut self, graph: &Graph, evaluation: &Evaluation) {
        if !self.active || !self.practice_started || evaluation.cancelled {
            return;
        }
        let (_, outputs) = practice_progress(graph);
        // A different output may also have been exported. Require actual triangles
        // from the exercise's own Output, not just a successful file notification.
        if outputs.iter().any(|id| {
            evaluation
                .outputs
                .get(id)
                .and_then(|result| result.as_ref().ok())
                .is_some_and(|tree| {
                    tree.branches.values().flatten().any(
                        |value| matches!(value, Value::Mesh(mesh) if !mesh.triangles.is_empty()),
                    )
                })
        }) {
            self.exported = true;
        }
    }

    fn finish(&mut self) {
        self.active = false;
        // A failed write only means the guide may show again next time.
        let _ = ui_polish::save_setting_line(&format!("{SETTING_KEY}=done"));
    }

    pub fn show(&mut self, ctx: &egui::Context, graph: &Graph) -> Option<Action> {
        if !self.active {
            return None;
        }
        let step = self.observe_graph(graph);
        let mut action = None;
        let mut close = false;
        egui::Area::new(egui::Id::new("tutorial_card"))
            .anchor(egui::Align2::LEFT_BOTTOM, [16., -48.])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::panel_bg())
                    .stroke(egui::Stroke::new(1_f32, theme::card_border()))
                    .corner_radius(10)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.set_max_width(300.);
                        if self.exported {
                            ui.label(
                                RichText::new("STL を書き出しました！")
                                    .strong()
                                    .color(theme::teal()),
                            );
                            ui.label("箱を作り、移動して、完成形を保存できました。編集を続けるには作品も .morph で保存しましょう。");
                            ui.add_space(8.);
                            ui.horizontal(|ui| {
                                if ui.button("作品例を見る").clicked() {
                                    action = Some(Action::Examples);
                                    close = true;
                                }
                                if ui.button("閉じる").clicked() {
                                    close = true;
                                }
                            });
                        } else if let Some(step) = step {
                            ui.label(theme::small(format!(
                                "はじめの実習 · {}/{}",
                                step + 1,
                                STEPS.len()
                            )));
                            let (title, body) = STEPS[step];
                            ui.label(RichText::new(title).strong().size(14.));
                            ui.label(RichText::new(body).size(12.));
                            if step == STEPS.len() - 1
                                && ui.button("STL 書き出し画面を開く").clicked()
                            {
                                action = Some(Action::ExportStl);
                            }
                        } else {
                            ui.label(RichText::new("はじめての形づくり").strong().size(14.));
                            for line in [
                                "1. 作品例を開いて形を見る。",
                                "2. ノードの数値を変えてみる。",
                                "3. 丸から丸へドラッグしてノードをつなぐ。",
                            ] {
                                ui.label(theme::small(line));
                            }
                            ui.add_space(8.);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button("作品例を見る").clicked() {
                                    action = Some(Action::Examples);
                                }
                                if ui.button("新規作品で練習").clicked() {
                                    action = Some(Action::NewPractice);
                                }
                            });
                            ui.label(theme::small("練習では、空の作品から箱を作り、STL に書き出すまでの5ステップを案内します。"));
                        }
                        if !self.exported {
                            ui.add_space(8.);
                            if ui.small_button("あとで（もう出さない）").clicked() {
                                close = true;
                            }
                        }
                    });
            });
        if close {
            self.finish();
        } else if matches!(action, Some(Action::Examples)) {
            // Give the picker the foreground without marking the exercise complete.
            self.active = false;
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guide() -> Tutorial {
        Tutorial {
            active: true,
            ..Tutorial::default()
        }
    }

    fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
        graph.add(kind, [0., 0.]).unwrap()
    }

    #[test]
    fn exercise_requires_a_connected_shape_and_real_stl_success() {
        let mut graph = Graph::default();
        let mut t = guide();
        assert_eq!(t.observe_graph(&graph), Some(0));
        let b = add(&mut graph, NodeKind::Box);
        assert_eq!(t.observe_graph(&graph), Some(1));
        let m = add(&mut graph, NodeKind::Move);
        assert_eq!(t.observe_graph(&graph), Some(1));
        graph.connect(b, m, "geometry").unwrap();
        assert_eq!(t.observe_graph(&graph), Some(2));
        graph.node_mut(m).unwrap().params.insert("x".into(), 20.);
        assert_eq!(t.observe_graph(&graph), Some(3));
        let o = add(&mut graph, NodeKind::Output);
        graph.connect(m, o, "geometry").unwrap();
        assert_eq!(t.observe_graph(&graph), Some(4));
        assert!(!t.exported);
        t.record_stl_export(&graph, &Evaluation::default());
        assert!(!t.exported);
        let evaluation = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let tree = evaluation.outputs.get(&o).unwrap().as_ref().unwrap();
        let value = tree.branches.values().flatten().next().unwrap();
        let Value::Mesh(mesh) = value else {
            panic!("expected a mesh");
        };
        assert_eq!(mesh.triangles.len(), 12);
        let min_x = mesh
            .vertices
            .iter()
            .map(|p| p[0])
            .fold(f64::INFINITY, f64::min);
        let max_x = mesh
            .vertices
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max);
        assert_eq!((min_x, max_x), (0., 40.));
        t.record_stl_export(&graph, &evaluation);
        assert!(t.exported);
    }

    #[test]
    fn unrelated_edits_and_unrelated_output_do_not_advance() {
        let mut graph = Graph::default();
        let b = add(&mut graph, NodeKind::Box);
        let m = add(&mut graph, NodeKind::Move);
        graph.connect(b, m, "geometry").unwrap();
        let number = add(&mut graph, NodeKind::Number);
        graph
            .node_mut(number)
            .unwrap()
            .params
            .insert("value".into(), 42.);
        graph.node_mut(m).unwrap().position = [40., 50.];
        assert_eq!(practice_progress(&graph).0, 2);
        graph.node_mut(m).unwrap().params.insert("x".into(), 20.);
        graph.connect(number, m, "x").unwrap();
        assert_eq!(practice_progress(&graph).0, 2);
        graph.node_mut(m).unwrap().inputs.remove("x");
        let o = add(&mut graph, NodeKind::Output);
        graph.connect(b, o, "geometry").unwrap();
        assert_eq!(practice_progress(&graph).0, 3);
        graph.connect(m, o, "geometry").unwrap();
        assert_eq!(practice_progress(&graph).0, 4);
        graph.node_mut(m).unwrap().off = true;
        assert_eq!(practice_progress(&graph).0, 1);
        graph.remove(b);
        assert_eq!(practice_progress(&graph).0, 0);
    }

    #[test]
    fn nonempty_project_requires_a_new_practice_and_reset() {
        let mut graph = Graph::default();
        add(&mut graph, NodeKind::Box);
        let mut t = guide();
        assert_eq!(t.observe_graph(&graph), None);
        assert_eq!(t.observe_graph(&Graph::default()), Some(0));
        assert_eq!(t.observe_graph(&graph), Some(1));
        t.record_stl_export(&graph, &Evaluation::default());
        assert!(!t.exported);
        t.project_changed();
        assert_eq!(t.observe_graph(&graph), None);
        assert_eq!(Tutorial::default().observe_graph(&graph), None);
    }

    fn intro_frame(
        ctx: &egui::Context,
        tutorial: &mut Tutorial,
        graph: &Graph,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Option<Action>) {
        let mut action = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480., 420.),
                )),
                events,
                ..Default::default()
            },
            |ctx| action = tutorial.show(ctx, graph),
        );
        (output, action)
    }

    fn label_position(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            egui::Shape::Vec(shapes) => {
                shapes.iter().find_map(|shape| label_position(shape, label))
            }
            _ => None,
        }
    }

    fn press_intro_button(
        ctx: &egui::Context,
        tutorial: &mut Tutorial,
        graph: &Graph,
        label: &str,
    ) -> Option<Action> {
        intro_frame(ctx, tutorial, graph, vec![]);
        let (visible, _) = intro_frame(ctx, tutorial, graph, vec![]);
        let position = visible
            .shapes
            .iter()
            .find_map(|shape| label_position(&shape.shape, label))
            .unwrap_or_else(|| panic!("first-run card didn't display {label}"));
        intro_frame(
            ctx,
            tutorial,
            graph,
            vec![egui::Event::PointerMoved(position)],
        );
        let button = |pressed| egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        intro_frame(ctx, tutorial, graph, vec![button(true)]);
        intro_frame(ctx, tutorial, graph, vec![button(false)]).1
    }

    #[test]
    fn startup_example_opens_the_example_picker_before_export() {
        let context = egui::Context::default();
        let graph = nodes::templates::create(0).graph;
        assert!(
            !graph.nodes.is_empty(),
            "the normal startup shows a template"
        );
        let mut tutorial = guide();
        assert!(matches!(
            press_intro_button(&context, &mut tutorial, &graph, "作品例を見る"),
            Some(Action::Examples)
        ));
        assert!(
            !tutorial.active,
            "the foreground card should not cover the picker"
        );
        assert!(!tutorial.practice_started && !tutorial.exported);
        tutorial.start();
        assert!(tutorial.active, "the guide can be manually reopened");
    }

    #[test]
    fn startup_can_still_start_the_five_step_exercise() {
        let context = egui::Context::default();
        let graph = nodes::templates::create(0).graph;
        let mut tutorial = guide();
        assert!(matches!(
            press_intro_button(&context, &mut tutorial, &graph, "新規作品で練習"),
            Some(Action::NewPractice)
        ));
        assert!(tutorial.active);
        assert_eq!(STEPS.len(), 5);
        assert_eq!(tutorial.observe_graph(&Graph::default()), Some(0));
    }

    // Unlike the desktop clean-profile fixture, exercise the existing guide's
    // dismissal itself as the first settings write and verify it after restart.
    #[test]
    fn first_run_dismissal_persists_on_clean_profile() {
        use std::fs;
        use std::path::{Path, PathBuf};
        use std::process::Command;
        use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

        const TEST: &str = "tutorial::tests::first_run_dismissal_persists_on_clean_profile";
        const PHASE: &str = "NODES_GUIDE_FIXTURE_PHASE";
        const ROOT: &str = "NODES_GUIDE_FIXTURE_ROOT";
        const OWNER: &str = "guide-fixture-owner";

        fn settings(root: &Path) -> PathBuf {
            if cfg!(windows) {
                root.join("NODES/settings.txt")
            } else {
                root.join("morphlet/settings.txt")
            }
        }

        fn child(root: &Path, phase: &str) {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
                .current_dir(root)
                .env(PHASE, phase)
                .env(ROOT, root);
            for key in [
                "LOCALAPPDATA",
                "APPDATA",
                "USERPROFILE",
                "HOME",
                "XDG_DATA_HOME",
                "XDG_CONFIG_HOME",
                "XDG_CACHE_HOME",
            ] {
                command.env(key, root);
            }
            let mut process = command.spawn().unwrap();
            let started = Instant::now();
            loop {
                if let Some(status) = process.try_wait().unwrap() {
                    assert!(status.success(), "{phase}: {status}");
                    break;
                }
                if started.elapsed() >= Duration::from_secs(90) {
                    let _ = process.kill();
                    let _ = process.wait();
                    panic!("{phase}: child timed out");
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            assert_eq!(
                fs::read_to_string(root.join(format!("{phase}.receipt"))).unwrap(),
                phase
            );
        }

        if let Ok(phase) = std::env::var(PHASE) {
            let root = PathBuf::from(std::env::var_os(ROOT).unwrap());
            assert_eq!(fs::read_to_string(root.join(OWNER)).unwrap(), TEST);
            assert_eq!(
                std::env::current_dir().unwrap().canonicalize().unwrap(),
                root.canonicalize().unwrap()
            );
            let path = settings(&root);
            assert_eq!(ui_polish::settings_path().as_ref(), Some(&path));
            let snapshot = ui_polish::SettingsSnapshot::load();
            assert!(!Tutorial::first_run_from(false, &snapshot).active);
            let mut tutorial = Tutorial::first_run_from(true, &snapshot);
            let graph = nodes::templates::create(0).graph;
            assert!(!graph.nodes.is_empty());
            match phase.as_str() {
                "missing-parent" | "existing-parent" => {
                    assert!(!path.try_exists().unwrap());
                    assert_eq!(
                        path.parent().unwrap().try_exists().unwrap(),
                        phase == "existing-parent"
                    );
                    assert!(tutorial.active);
                    // Opening examples hides the card, but is not completion.
                    let ctx = egui::Context::default();
                    assert!(matches!(
                        press_intro_button(&ctx, &mut tutorial, &graph, "作品例を見る"),
                        Some(Action::Examples)
                    ));
                    assert!(!tutorial.active);
                    assert!(!path.try_exists().unwrap());

                    // Another normal start still offers the guide. Only an
                    // explicit dismissal records the sparse tutorial setting.
                    let mut tutorial =
                        Tutorial::first_run_from(true, &ui_polish::SettingsSnapshot::load());
                    assert!(tutorial.active);
                    let ctx = egui::Context::default();
                    assert!(
                        press_intro_button(&ctx, &mut tutorial, &graph, "あとで（もう出さない）")
                            .is_none()
                    );
                    assert!(!tutorial.active);
                    assert_eq!(fs::read_to_string(&path).unwrap(), "tutorial=done\n");
                }
                "reopen" => {
                    assert_eq!(fs::read_to_string(&path).unwrap(), "tutorial=done\n");
                    assert!(!tutorial.active, "dismissed guide reappeared after restart");
                    let ctx = egui::Context::default();
                    let (output, action) = intro_frame(&ctx, &mut tutorial, &graph, vec![]);
                    assert!(action.is_none());
                    assert!(
                        output.shapes.iter().all(|shape| label_position(
                            &shape.shape,
                            "はじめての形づくり"
                        )
                        .is_none())
                    );
                    // The user can still open the existing guide manually.
                    tutorial.start();
                    assert!(tutorial.active);
                    assert_eq!(fs::read_to_string(&path).unwrap(), "tutorial=done\n");
                }
                _ => panic!("unexpected phase: {phase}"),
            }
            assert!(!path.with_file_name("favorites.json").try_exists().unwrap());
            assert!(!path.with_file_name("recovery.morph").try_exists().unwrap());
            fs::write(root.join(format!("{phase}.receipt")), phase).unwrap();
            return;
        }

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "nodes-guide-fixture-{}-{nonce}",
            std::process::id()
        ));
        // Take ownership only after exclusive creation succeeds.
        fs::create_dir(&root).unwrap();
        let root = Scratch(root);
        for phase in ["missing-parent", "existing-parent"] {
            let profile = root.0.join(format!("{phase} 日本語"));
            fs::create_dir(&profile).unwrap();
            fs::write(profile.join(OWNER), TEST).unwrap();
            if phase == "existing-parent" {
                fs::create_dir(settings(&profile).parent().unwrap()).unwrap();
            }
            child(&profile, phase);
            child(&profile, "reopen");
        }
    }
}
