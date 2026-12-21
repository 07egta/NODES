//! UI-only labels for the desktop editor's existing history availability API.
//! History snapshots do not include command descriptions. Never infer an
//! operation from a snapshot, or retain labels across document boundaries.
use super::keyboard_bindings::{Action, Bindings};
#[cfg(test)]
use nodes::persistence::History;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    Undo,
    Redo,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HistoryActionDisplay {
    pub enabled: bool,
    pub menu_label: String,
    pub tooltip: String,
}

impl HistoryActionDisplay {
    #[cfg(test)]
    pub fn from_history(history: &History, direction: Direction) -> Self {
        let enabled = match direction {
            Direction::Undo => history.can_undo(),
            Direction::Redo => history.can_redo(),
        };
        Self::from_availability(enabled, direction, &Bindings::default())
    }

    /// History availability controls whether a click can work. The live
    /// binding independently controls only the advertised shortcut.
    pub fn from_availability(enabled: bool, direction: Direction, bindings: &Bindings) -> Self {
        let (verb, action) = match direction {
            Direction::Undo => ("元に戻す", Action::Undo),
            Direction::Redo => ("やり直す", Action::Redo),
        };
        let shortcut = bindings.history_shortcut_label(action);
        // The existing History API exposes availability, but *not* names of
        // the actions that created checkpoints. Do not invent those names.
        let detail = if enabled {
            "操作名は履歴に記録されていません"
        } else {
            "履歴がありません"
        };
        let (menu_label, tooltip) = match shortcut {
            Some(key) => (
                format!("{verb}  {key}"),
                format!("{verb} · {key}\n{detail}"),
            ),
            None => (
                verb.to_owned(),
                format!("{verb} · ショートカット未割り当て\n{detail}"),
            ),
        };
        Self {
            enabled,
            menu_label,
            tooltip,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::{model::Graph, persistence::Project};

    fn project(name: &str) -> Project {
        Project::new(name, Graph::default())
    }

    #[test]
    fn actual_japanese_edit_menu_reflects_remapped_undo_and_disabled_redo() {
        use crate::app::{Bindings, Chord, KeyboardAction, Mods, NodesApp, WorkspaceMode};
        use eframe::egui;
        use nodes::model::NodeKind;

        fn text_pos(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
            fn walk(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.visual_bounding_rect().center())
                    }
                    egui::Shape::Vec(children) => {
                        children.iter().find_map(|shape| walk(shape, label))
                    }
                    _ => None,
                }
            }
            output.shapes.iter().find_map(|item| {
                walk(&item.shape, label).filter(|point| item.clip_rect.contains(*point))
            })
        }
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(
            &cc,
            None,
            Some(std::env::temp_dir().join("nodes-undo-menu-label.png")),
        );
        app.switch_workspace(WorkspaceMode::Mixed);
        app.keyboard_bindings = Bindings::default();
        app.keyboard_bindings
            .assign(
                KeyboardAction::Undo,
                Some(Some(Chord::new(egui::Key::J, Mods::Command))),
            )
            .unwrap();
        app.keyboard_bindings
            .assign(KeyboardAction::Redo, Some(None))
            .unwrap();
        let mut frame = eframe::Frame::_new_kittest();
        let mut draw = |app: &mut NodesApp, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400., 900.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, &mut frame),
            )
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers: egui::Modifiers::COMMAND,
            pressed,
            repeat: false,
        };
        draw(&mut app, vec![]);
        let before = app.project.graph.clone();
        app.history.checkpoint(&app.project);
        app.project.graph.add(NodeKind::Number, [54., 32.]).unwrap();
        let edited = app.project.graph.clone();
        assert_ne!(before, edited);
        for pressed in [true, false] {
            draw(&mut app, vec![key(egui::Key::Z, pressed)]);
        }
        assert_eq!(app.project.graph, edited, "old Ctrl+Z must be inactive");
        for pressed in [true, false] {
            draw(&mut app, vec![key(egui::Key::J, pressed)]);
        }
        assert_eq!(
            app.project.graph, before,
            "actual remapped Ctrl+J must undo"
        );
        assert!(app.can_redo_edit());
        for pressed in [true, false] {
            draw(&mut app, vec![key(egui::Key::Y, pressed)]);
        }
        assert_eq!(
            app.project.graph, before,
            "disabled Ctrl+Y must be inactive"
        );
        for pressed in [true, false] {
            let mut event = key(egui::Key::Z, pressed);
            if let egui::Event::Key { modifiers, .. } = &mut event {
                *modifiers |= egui::Modifiers::SHIFT;
            }
            draw(&mut app, vec![event]);
        }
        assert_eq!(
            app.project.graph, before,
            "disabling Redo must also disable its default Ctrl+Shift+Z alias"
        );

        let bar = draw(&mut app, vec![]);
        let edit = text_pos(&bar, "編集").expect("actual Japanese Edit menu");
        draw(&mut app, vec![egui::Event::PointerMoved(edit)]);
        for pressed in [true, false] {
            draw(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos: edit,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        let popup = draw(&mut app, vec![]);
        assert!(
            text_pos(&popup, "直接モデリング…").is_some(),
            "actual Edit menu should be open"
        );
        assert!(
            text_pos(&popup, "元に戻す  Ctrl+Z").is_none(),
            "Japanese Edit menu still advertises Ctrl+Z after Undo was remapped"
        );
        assert!(text_pos(&popup, "元に戻す  Ctrl+J").is_some());
        assert!(text_pos(&popup, "やり直す  Ctrl+Y").is_none());
        assert!(text_pos(&popup, "やり直す").is_some());
        assert_eq!(
            app.project.graph, before,
            "opening menu must not mutate the model"
        );
    }

    #[test]
    fn history_hints_follow_effective_bindings_not_action_availability() {
        use super::super::keyboard_bindings::{Chord, Mods};
        use eframe::egui::Key;

        let mut bindings = Bindings::default();
        let undo = HistoryActionDisplay::from_availability(false, Direction::Undo, &bindings);
        let redo = HistoryActionDisplay::from_availability(false, Direction::Redo, &bindings);
        assert_eq!(undo.menu_label, "元に戻す  Ctrl+Z");
        assert_eq!(redo.menu_label, "やり直す  Ctrl+Y");
        assert!(!undo.enabled && !redo.enabled);
        assert!(undo.tooltip.contains("履歴がありません"));

        bindings
            .assign(Action::Undo, Some(Some(Chord::new(Key::J, Mods::Command))))
            .unwrap();
        bindings.assign(Action::Redo, Some(None)).unwrap();
        let undo = HistoryActionDisplay::from_availability(true, Direction::Undo, &bindings);
        let redo = HistoryActionDisplay::from_availability(true, Direction::Redo, &bindings);
        assert_eq!(undo.menu_label, "元に戻す  Ctrl+J");
        assert!(undo.tooltip.contains("Ctrl+J"));
        assert!(!undo.tooltip.contains("Ctrl+Z"));
        assert_eq!(redo.menu_label, "やり直す");
        assert!(redo.tooltip.contains("ショートカット未割り当て"));
        assert!(!redo.tooltip.contains("Ctrl+Y"));
        assert!(!redo.tooltip.contains("Ctrl+Shift+Z"));
        assert!(undo.enabled && redo.enabled);

        bindings.assign(Action::Undo, None).unwrap();
        bindings.assign(Action::Redo, None).unwrap();
        let undo = HistoryActionDisplay::from_availability(true, Direction::Undo, &bindings);
        let redo = HistoryActionDisplay::from_availability(true, Direction::Redo, &bindings);
        assert_eq!(undo.menu_label, "元に戻す  Ctrl+Z");
        assert_eq!(redo.menu_label, "やり直す  Ctrl+Y");
    }

    #[test]
    fn empty_history_disables_both_and_explains_why() {
        let history = History::default();
        for direction in [Direction::Undo, Direction::Redo] {
            let display = HistoryActionDisplay::from_history(&history, direction);
            assert!(!display.enabled);
            assert!(display.tooltip.contains("履歴がありません"));
            assert!(!display.tooltip.contains("操作名は"));
        }
    }

    #[test]
    fn checkpoint_undo_redo_and_branch_show_actual_availability() {
        let mut history = History::default();
        let mut current = project("編集後");
        let before = project("編集前");
        history.checkpoint(&before);
        let undo = HistoryActionDisplay::from_history(&history, Direction::Undo);
        let redo = HistoryActionDisplay::from_history(&history, Direction::Redo);
        assert!(undo.enabled);
        assert!(!redo.enabled);
        assert!(undo.tooltip.contains("操作名は履歴に記録されていません"));
        assert!(undo.menu_label.contains("Ctrl+Z"));

        assert!(history.undo(&mut current));
        assert!(!HistoryActionDisplay::from_history(&history, Direction::Undo).enabled);
        let redo = HistoryActionDisplay::from_history(&history, Direction::Redo);
        assert!(redo.enabled);
        assert!(redo.menu_label.contains("Ctrl+Y"));

        // A new edit invalidates the redo branch through the existing API.
        history.checkpoint(&current);
        assert!(!HistoryActionDisplay::from_history(&history, Direction::Redo).enabled);
    }

    #[test]
    fn switching_documents_cannot_leak_old_history_labels() {
        let mut history = History::default();
        history.checkpoint(&project("作品A"));
        assert!(HistoryActionDisplay::from_history(&history, Direction::Undo).enabled);
        // The app replaces its History on successful open/new/recovery.
        history = History::default();
        let mut current = project("作品B");
        assert!(!HistoryActionDisplay::from_history(&history, Direction::Undo).enabled);
        assert!(!HistoryActionDisplay::from_history(&history, Direction::Redo).enabled);
        assert!(!history.undo(&mut current));
        assert_eq!(current.name, "作品B");
        assert!(
            HistoryActionDisplay::from_history(&history, Direction::Undo)
                .tooltip
                .contains("履歴がありません")
        );
    }
}
