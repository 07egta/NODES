//! UI-only labels for the desktop editor's existing history availability API.
//! History snapshots do not include command descriptions. Never infer an
//! operation from a snapshot, or retain labels across document boundaries.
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
        Self::from_availability(enabled, direction)
    }

    /// The app passes its own availability (history plus any pending edit
    /// that has not been checkpointed yet), so the labels never disagree with
    /// what Ctrl+Z / Ctrl+Y would actually do.
    pub fn from_availability(enabled: bool, direction: Direction) -> Self {
        let (verb, shortcut) = match direction {
            Direction::Undo => ("元に戻す", "Ctrl+Z"),
            Direction::Redo => ("やり直す", "Ctrl+Y"),
        };
        // The existing History API exposes availability, but *not* names of
        // the actions that created checkpoints. Do not invent those names.
        let detail = if enabled {
            "操作名は履歴に記録されていません"
        } else {
            "履歴がありません"
        };
        Self {
            enabled,
            menu_label: format!("{verb}  {shortcut}"),
            tooltip: format!("{verb} · {shortcut}\n{detail}"),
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
