//! In-session project-open errors. Keep parser diagnostics separate from actionable guidance.
use eframe::egui;
use nodes::persistence::TAGGED_PORT_OPEN_REASON;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    TaggedPorts,
    Version,
    Format,
    Content,
    Access,
    Limit,
}

impl Kind {
    fn from_error(path: &Path, reason: &str) -> Self {
        // The current persistence API returns String. Match only its known
        // prefixes; do not guess a schema or parse the file a second time.
        if reason == TAGGED_PORT_OPEN_REASON {
            Self::TaggedPorts
        } else if reason.starts_with("この作品は形式 v") {
            Self::Version
        } else if reason.starts_with("作品を開けませんでした:")
            || reason.starts_with("作品を読み込めませんでした:")
            || reason.starts_with("作品には通常のファイルを")
        {
            Self::Access
        } else if reason.starts_with("作品ファイルが大きすぎます") {
            Self::Limit
        } else if reason.starts_with("作品の内容を読み取れませんでした")
            && path
                .extension()
                .is_some_and(|ext| !ext.eq_ignore_ascii_case("morph"))
        {
            Self::Format
        } else {
            Self::Content
        }
    }

    fn guidance(self) -> &'static str {
        match self {
            Self::TaggedPorts => {
                "複数出力の試験形式です。NODESの実行ファイルに --edit-ports と作品ファイルのパスを渡して、複数出力エディタで開いてください。"
            }
            Self::Version => {
                "この作品の保存バージョンには対応していません。対応するNODESで開いてください。"
            }
            Self::Format => {
                "NODESの作品として読み込めない形式です。作品ファイル（.morph）を選んでください。"
            }
            Self::Content => {
                "作品が破損しているか、読み込めない内容が含まれています。元の作品やバックアップを確認してください。"
            }
            Self::Access => "ファイルを読み取れません。場所やアクセス権を確認してください。",
            Self::Limit => "作品が読み込み可能なサイズを超えています。元の作品を保持してください。",
        }
    }
}

/// Keep display text bounded and avoid interpreting control characters in a label.
/// This is not a privacy redactor; technical details are only shown on request.
fn bounded(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut result: String = chars
        .by_ref()
        .take(limit)
        .map(|ch| {
            if ch.is_control() && ch != '\n' {
                '�'
            } else {
                ch
            }
        })
        .collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}

pub(super) struct Failure {
    kind: Kind,
    basename: String,
    detail: String,
    expanded: bool,
}

impl Failure {
    pub(super) fn new(path: &Path, reason: &str) -> Self {
        Self {
            kind: Kind::from_error(path, reason),
            basename: path
                .file_name()
                .map(|name| bounded(&name.to_string_lossy(), 160))
                .unwrap_or_else(|| "ファイル名不明".into()),
            detail: bounded(reason, 600),
            expanded: false,
        }
    }

    /// Returns true only when the user dismisses the report.
    pub(super) fn show(&mut self, ctx: &egui::Context) -> bool {
        let response = egui::Modal::new(egui::Id::new("project_open_error")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 64.0).clamp(260.0, 460.0));
            ui.heading("作品を開けませんでした");
            ui.add(egui::Label::new(egui::RichText::new(&self.basename).strong()).wrap());
            ui.label(self.kind.guidance());
            ui.label("現在の作品は開いたままです。読み込み先のファイルも変更していません。");
            ui.add_space(8.0);
            if ui
                .button(if self.expanded {
                    "技術詳細を閉じる"
                } else {
                    "技術詳細を表示"
                })
                .clicked()
            {
                self.expanded = !self.expanded;
            }
            if self.expanded {
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(&self.detail).wrap());
                    });
            }
            ui.add_space(8.0);
            ui.button("閉じる").clicked()
        });
        response.inner || response.should_close()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{NodesApp, PendingAction};
    use nodes::{
        model::{Graph, NodeKind},
        persistence::{self, Project},
    };
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    const FIXTURES: &[(&str, &[u8], Kind)] = &[
        (
            "broken.MORPH",
            include_bytes!("../../tests/fixtures/project_open_errors/broken.MORPH"),
            Kind::Content,
        ),
        (
            "future.morph",
            include_bytes!("../../tests/fixtures/project_open_errors/future.morph"),
            Kind::Version,
        ),
        (
            "unknown.unsupported",
            include_bytes!("../../tests/fixtures/project_open_errors/unknown.unsupported"),
            Kind::Format,
        ),
    ];

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            // The clock alone is too coarse on Windows: parallel tests can read the same tick.
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let stamp = format!(
                "{stamp}-{}",
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            );
            let root = std::env::temp_dir()
                .join(format!("nodes-open-error-{}-{stamp}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn actual_failed_open_keeps_the_current_document_and_reports_each_fixture() {
        let scratch = Scratch::new();
        let current = scratch.0.join("編集中.morph");
        let next = scratch.0.join("正常な作品.morph");
        persistence::save(&current, &Project::new("Current", Graph::default())).unwrap();
        persistence::save(&next, &Project::new("Next", Graph::default())).unwrap();
        let current_bytes = fs::read(&current).unwrap();
        let next_bytes = fs::read(&next).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(
            &cc,
            Some(current.clone()),
            Some(scratch.0.join("unused.png")),
        );
        app.recovery.clear();
        app.history.checkpoint(&app.project);
        let id = app.project.graph.add(NodeKind::Number, [5., 10.]).unwrap();
        app.canvas.select_only(id);
        app.dirty = true;
        let edited = app.project.clone();
        let selected = app.canvas.selected.clone();
        let revision = app.revision;
        for &(name, bytes, kind) in FIXTURES {
            let path = scratch.0.join(name);
            fs::write(&path, bytes).unwrap();
            // Exercise the exact departure action used after "保存せず進む".
            app.perform(PendingAction::Open(path.clone()), &ctx);
            let failure = app.project_open_failure.as_ref().unwrap();
            assert_eq!(failure.kind, kind);
            assert_eq!(failure.basename, name);
            assert!(!failure.expanded);
            assert!(!failure.detail.is_empty());
            assert_eq!(app.project, edited);
            assert_eq!(app.file_path.as_ref(), Some(&current));
            assert_eq!(app.canvas.selected, selected);
            assert_eq!(app.revision, revision);
            assert!(app.dirty);
            assert!(app.history.can_undo());
            assert!(!app.replaced_document_this_frame);
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert_eq!(fs::read(&current).unwrap(), current_bytes);
        }
        // A valid replacement must clear the stale failure.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            app.perform(PendingAction::Open(next.clone()), ctx);
        });
        assert!(app.project_open_failure.is_none());
        assert_eq!(app.file_path.as_ref(), Some(&next));
        assert_eq!(app.project.name, "Next");
        assert!(!app.dirty);
        assert_eq!(fs::read(&current).unwrap(), current_bytes);
        assert_eq!(fs::read(&next).unwrap(), next_bytes);
    }

    #[test]
    fn error_source_priority_and_display_bounds() {
        let missing = Path::new("missing.other");
        assert_eq!(
            Kind::from_error(Path::new("振り分け.morph"), TAGGED_PORT_OPEN_REASON),
            Kind::TaggedPorts
        );
        assert_eq!(
            Kind::from_error(missing, "作品を開けませんでした: not found"),
            Kind::Access
        );
        assert_eq!(
            Kind::from_error(missing, "この作品は形式 v999 です。"),
            Kind::Version
        );
        assert_eq!(
            Kind::from_error(missing, "作品ファイルが大きすぎます。"),
            Kind::Limit
        );
        assert_eq!(bounded("a\0b", 3), "a�b");
        assert_eq!(bounded("作品詳細", 2), "作品…");
        assert_eq!(bounded("作品", 2), "作品");
    }

    fn has_label(shape: &egui::Shape, expected: &str) -> bool {
        match shape {
            egui::Shape::Text(text) => text.galley.job.text == expected,
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| has_label(shape, expected)),
            _ => false,
        }
    }

    #[test]
    fn technical_detail_is_hidden_until_expanded() {
        let mut failure = Failure::new(
            Path::new("broken.morph"),
            "作品の内容を読み取れませんでした: fixture diagnostic",
        );
        let ctx = egui::Context::default();
        let frame = |failure: &mut Failure, time| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720., 440.),
                    )),
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    failure.show(ctx);
                },
            )
        };
        // egui lays a new modal out invisibly on its first frame.
        frame(&mut failure, 0.);
        let compact = frame(&mut failure, 0.5);
        assert!(
            compact
                .shapes
                .iter()
                .any(|s| has_label(&s.shape, "技術詳細を表示"))
        );
        assert!(
            !compact
                .shapes
                .iter()
                .any(|s| has_label(&s.shape, &failure.detail))
        );
        failure.expanded = true;
        let expanded = frame(&mut failure, 1.);
        assert!(
            expanded
                .shapes
                .iter()
                .any(|s| has_label(&s.shape, "技術詳細を閉じる"))
        );
        assert!(
            expanded
                .shapes
                .iter()
                .any(|s| has_label(&s.shape, &failure.detail))
        );
    }

    fn button_center(shape: &egui::Shape, expected: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.job.text == expected => {
                Some(text.pos + text.galley.size() / 2.0)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| button_center(s, expected)),
            _ => None,
        }
    }

    fn interaction_input(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000., 600.),
            )),
            events,
            ..Default::default()
        }
    }

    fn primary_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn dirty_confirmation_buttons_keep_current_project_on_failed_open() {
        for (button, save_expected, failure_expected) in [
            ("戻る", false, false),
            ("保存せず進む", false, true),
            ("保存して進む", true, true),
        ] {
            let scratch = Scratch::new();
            let current = scratch.0.join("編集中.morph");
            let target = scratch.0.join("未対応.morph");
            let original = Project::new("Original", Graph::default());
            persistence::save(&current, &original).unwrap();
            let original_bytes = fs::read(&current).unwrap();
            let (_, fixture, _) = FIXTURES[1];
            fs::write(&target, fixture).unwrap();

            let ctx = egui::Context::default();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let mut app = NodesApp::new(
                &cc,
                Some(current.clone()),
                Some(scratch.0.join("unused.png")),
            );
            app.recovery.clear();
            app.history.checkpoint(&app.project);
            let id = app.project.graph.add(NodeKind::Number, [5., 10.]).unwrap();
            app.project.name = "未保存の編集".into();
            app.canvas.select_only(id);
            app.dirty = true;
            let edited = app.project.clone();
            let selection = app.canvas.selected.clone();

            let _ = ctx.run(interaction_input(vec![]), |ctx| {
                app.request(PendingAction::Open(target.clone()), ctx);
            });
            assert!(app.confirm_action.is_some());
            assert!(app.project_open_failure.is_none());

            let frame = |app: &mut NodesApp, events| {
                ctx.run(interaction_input(events), |ctx| app.confirm_dialog(ctx))
            };
            // egui lays a new modal out invisibly on its first frame.
            frame(&mut app, vec![]);
            let pos = frame(&mut app, vec![])
                .shapes
                .iter()
                .find_map(|shape| button_center(&shape.shape, button))
                .expect("expected confirmation button");
            frame(&mut app, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(&mut app, vec![primary_button(pos, pressed)]);
            }

            assert!(app.confirm_action.is_none(), "{button}");
            assert_eq!(app.project_open_failure.is_some(), failure_expected);
            if let Some(failure) = &app.project_open_failure {
                assert_eq!(failure.kind, Kind::Version);
            }
            assert_eq!(app.project, edited);
            assert_eq!(app.file_path.as_ref(), Some(&current));
            assert_eq!(app.canvas.selected, selection);
            assert!(app.history.can_undo());
            assert!(!app.replaced_document_this_frame);
            assert_eq!(app.dirty, !save_expected);
            assert_eq!(fs::read(&target).unwrap(), fixture);
            if save_expected {
                assert_eq!(persistence::load(&current).unwrap(), edited);
            } else {
                assert_eq!(fs::read(&current).unwrap(), original_bytes);
            }
        }
    }

    /// Exercise the existing ordinary Open departure dialog with a real, evaluable V2 file.
    /// Return the produced failure so the independent UI test can exercise the actual modal.
    fn refuse_persisted_dispatch_from_dirty_ordinary_open() -> Failure {
        use nodes::{
            model::{Tree, Value},
            multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, PortProject, PortRef},
        };
        use std::collections::BTreeMap;

        let scratch = Scratch::new();
        let current = scratch.0.join("編集中.morph");
        let target = scratch.0.join("振り分け A と B.morph");
        persistence::save(&current, &Project::new("普通の作品", Graph::default())).unwrap();

        let mut graph = Graph::default();
        let list = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let pattern = graph.add(NodeKind::Number, [0., 80.]).unwrap();
        let dispatch = graph.add(NodeKind::SetDispatch, [180., 20.]).unwrap();
        let sum = graph.add(NodeKind::Add, [400., 20.]).unwrap();
        let numbers = |items: &[f64]| Tree {
            branches: BTreeMap::from([(
                vec![0],
                items.iter().copied().map(Value::Number).collect(),
            )]),
        };
        graph
            .bake_node(list, &numbers(&[10., 20., 30., 40.]))
            .unwrap();
        graph.bake_node(pattern, &numbers(&[1., 0.])).unwrap();
        graph.connect(list, dispatch, "list").unwrap();
        graph.connect(pattern, dispatch, "pattern").unwrap();
        let mut typed = PortProject::from_legacy(Project::new("分配した作品", graph)).unwrap();
        let [a, b] = [DISPATCH_A_PORT, DISPATCH_B_PORT].map(|port| PortRef {
            node: dispatch,
            port,
        });
        typed.connect(a, sum, "a").unwrap();
        typed.connect(b, sum, "b").unwrap();
        let typed_bytes = typed.encode().unwrap();
        fs::write(&target, &typed_bytes).unwrap();
        let check_tagged = || {
            let reopened = PortProject::decode(&fs::read(&target).unwrap()).unwrap();
            let wire = |key| {
                reopened
                    .wires
                    .iter()
                    .find(|w| w.to == sum && w.input == key)
                    .map(|w| w.from)
            };
            assert_eq!(wire("a"), Some(a));
            assert_eq!(wire("b"), Some(b));
            let sum = PortRef::primary(sum);
            let results = PortEvaluator::default()
                .evaluate_safe(&reopened, &[a, b, sum], &|| false)
                .unwrap();
            let value = |p| {
                results.outputs[&p]
                    .as_ref()
                    .unwrap()
                    .branches
                    .values()
                    .flatten()
                    .map(|v| v.number().unwrap())
                    .collect::<Vec<_>>()
            };
            assert_eq!(value(a), [10., 30.]);
            assert_eq!(value(b), [20., 40.]);
            assert_eq!(value(sum), [30., 70.]);
        };
        check_tagged();
        // V2 belongs to a different editor; the ordinary scalar decoder must
        // not succeed by dropping either connection or falling back to V1.
        let version_reason = persistence::load(&target).unwrap_err();
        assert!(
            version_reason.starts_with("この作品は形式 v2")
                || (version_reason.contains("試験形式") && version_reason.contains("複数出力")),
            "expected a format refusal, not malformed Dispatch fixture: {version_reason}"
        );

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(
            &cc,
            Some(current.clone()),
            Some(scratch.0.join("unused.png")),
        );
        app.recovery.clear();
        app.history.checkpoint(&app.project);
        let id = app.project.graph.add(NodeKind::Number, [23., 45.]).unwrap();
        app.project.name = "保存していない編集".into();
        app.canvas.select_only(id);
        app.dirty = true;
        let edited = app.project.clone();
        let selection = app.canvas.selected.clone();
        let revision = app.revision;
        let current_bytes = fs::read(&current).unwrap();
        let entries = || {
            let mut files = fs::read_dir(&scratch.0)
                .unwrap()
                .map(|path| path.unwrap().file_name())
                .collect::<Vec<_>>();
            files.sort_unstable();
            files
        };
        let original_entries = entries();

        let _ = ctx.run(interaction_input(vec![]), |ctx| {
            app.request(PendingAction::Open(target.clone()), ctx);
        });
        assert!(app.confirm_action.is_some());
        assert!(app.project_open_failure.is_none());
        let frame = |app: &mut NodesApp, events| {
            ctx.run(interaction_input(events), |ctx| app.confirm_dialog(ctx))
        };
        frame(&mut app, vec![]);
        let pos = frame(&mut app, vec![])
            .shapes
            .iter()
            .find_map(|s| {
                button_center(&s.shape, "保存せず進む").filter(|&pos| s.clip_rect.contains(pos))
            })
            .expect("ordinary Open showed the actual dirty confirmation button");
        frame(&mut app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(&mut app, vec![primary_button(pos, pressed)]);
        }

        assert!(app.confirm_action.is_none());
        let failure = app
            .project_open_failure
            .take()
            .expect("ordinary Open refused V2");
        assert_eq!(failure.basename, "振り分け A と B.morph");
        assert!(!failure.expanded);
        assert_eq!(app.project, edited);
        assert_eq!(app.file_path.as_ref(), Some(&current));
        assert_eq!(app.canvas.selected, selection);
        assert_eq!(app.revision, revision);
        assert!(app.dirty && app.history.can_undo());
        assert!(!app.replaced_document_this_frame);
        assert_eq!(fs::read(&current).unwrap(), current_bytes);
        assert_eq!(fs::read(&target).unwrap(), typed_bytes);
        assert_eq!(
            entries(),
            original_entries,
            "ordinary rejection must not create sidecars"
        );
        check_tagged();
        failure
    }

    #[test]
    fn dirty_ordinary_open_of_tagged_dispatch_preserves_both_documents_and_history() {
        let _failure = refuse_persisted_dispatch_from_dirty_ordinary_open();
    }

    #[test]
    fn tagged_dispatch_ordinary_open_refusal_shows_the_typed_editor_route() {
        let mut failure = refuse_persisted_dispatch_from_dirty_ordinary_open();
        let ctx = egui::Context::default();
        let mut draw = |time| {
            let mut raw = interaction_input(vec![]);
            raw.time = Some(time);
            ctx.run(raw, |ctx| {
                assert!(!failure.show(ctx));
            })
        };
        let _ = draw(1.);
        let output = draw(1.5);
        let visibly_contains = |needle: &str| {
            fn in_shape(shape: &egui::Shape, clip: egui::Rect, needle: &str) -> bool {
                match shape {
                    egui::Shape::Text(text) => {
                        text.galley.text().contains(needle)
                            && clip.intersect(text.visual_bounding_rect()).is_positive()
                    }
                    egui::Shape::Vec(group) => {
                        group.iter().any(|shape| in_shape(shape, clip, needle))
                    }
                    _ => false,
                }
            }
            output
                .shapes
                .iter()
                .any(|s| in_shape(&s.shape, s.clip_rect, needle))
        };
        assert!(visibly_contains("作品を開けませんでした"));
        assert!(visibly_contains("振り分け A と B.morph"));
        assert!(
            visibly_contains("複数出力") && visibly_contains("--edit-ports"),
            "authentic typed Dispatch refusal did not show the supported typed-editor route"
        );
    }

    #[test]
    fn real_version_error_detail_and_dismiss_buttons() {
        let scratch = Scratch::new();
        let path = scratch.0.join("未来.morph");
        let (_, fixture, _) = FIXTURES[1];
        fs::write(&path, fixture).unwrap();
        let reason = persistence::load(&path).unwrap_err();
        let mut failure = Failure::new(&path, &reason);
        let ctx = egui::Context::default();
        let frame = |failure: &mut Failure, events| {
            let mut dismissed = false;
            let output = ctx.run(interaction_input(events), |ctx| {
                dismissed |= failure.show(ctx);
            });
            (output, dismissed)
        };
        let find = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| button_center(&shape.shape, label))
        };
        // egui lays a new modal out invisibly on its first frame.
        assert!(!frame(&mut failure, vec![]).1);
        let (compact, dismissed) = frame(&mut failure, vec![]);
        assert!(!dismissed);
        assert!(find(&compact, Kind::Version.guidance()).is_some());
        assert!(find(&compact, &reason).is_none());

        let expand = find(&compact, "技術詳細を表示").unwrap();
        frame(&mut failure, vec![egui::Event::PointerMoved(expand)]);
        for pressed in [true, false] {
            assert!(!frame(&mut failure, vec![primary_button(expand, pressed)]).1);
        }
        let (expanded, dismissed) = frame(&mut failure, vec![]);
        assert!(failure.expanded && !dismissed);
        assert!(find(&expanded, &reason).is_some());
        assert!(find(&expanded, Kind::Version.guidance()).is_some());

        let close = find(&expanded, "閉じる").unwrap();
        frame(&mut failure, vec![egui::Event::PointerMoved(close)]);
        assert!(!frame(&mut failure, vec![primary_button(close, true)]).1);
        assert!(frame(&mut failure, vec![primary_button(close, false)]).1);
        assert_eq!(fs::read(path).unwrap(), fixture);
    }
}
