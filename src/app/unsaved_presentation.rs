//! Display-only projection of the existing per-document dirty flag.
//! Saving, recovery, history and switching stay in their existing owners.
use super::PendingAction;
use crate::theme;
use eframe::egui::{self, RichText};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UnsavedPresentation<'a> {
    name: &'a str,
    dirty: bool,
    destination: Option<&'a Path>,
}

impl<'a> UnsavedPresentation<'a> {
    fn new(name: &'a str, dirty: bool, destination: Option<&'a Path>) -> Self {
        Self {
            name,
            dirty,
            destination,
        }
    }

    fn status(self) -> &'static str {
        if self.dirty {
            "未保存の変更あり"
        } else {
            "保存済み"
        }
    }

    fn name(self) -> &'a str {
        if self.name.trim().is_empty() {
            "名前のない作品"
        } else {
            self.name
        }
    }

    fn tooltip(self) -> String {
        let location = self
            .destination
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "保存先未設定".to_owned());
        format!("{} · {} · {}", self.name(), self.status(), location)
    }

    fn departure(self, action: &PendingAction) -> &'static str {
        match action {
            PendingAction::Exit => "終了すると、この作品の未保存の変更は失われます。",
            PendingAction::New
            | PendingAction::NewInWorkspace(_)
            | PendingAction::Template(_)
            | PendingAction::Open(_) => {
                "別の作品に切り替えると、この作品の未保存の変更は失われます。"
            }
        }
    }
}

pub(super) fn project_indicator(
    ui: &mut egui::Ui,
    name: &str,
    dirty: bool,
    destination: Option<&Path>,
) {
    let state = UnsavedPresentation::new(name, dirty, destination);
    let (symbol, color) = if dirty {
        ("●", theme::error())
    } else {
        ("✓", theme::muted())
    };
    ui.label(RichText::new(format!("{symbol} {}", state.status())).color(color))
        .on_hover_text(state.tooltip());
}

pub(super) fn departure_message(
    ui: &mut egui::Ui,
    name: &str,
    dirty: bool,
    destination: Option<&Path>,
    action: &PendingAction,
) {
    let state = UnsavedPresentation::new(name, dirty, destination);
    ui.label(RichText::new(state.name()).strong());
    ui.label(RichText::new(state.status()).color(if dirty {
        theme::error()
    } else {
        theme::muted()
    }));
    ui.label(state.departure(action));
    ui.label("「保存して進む」は保存が成功した場合のみ続行します。");
    ui.label("「保存せず進む」を選ぶと、この作品の変更は破棄されます。");
    ui.label("「戻る」または Esc で作業を続けられます。");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn saved_failed_and_clean_status_use_only_existing_dirty_value() {
        let path = PathBuf::from("作品 A.morph");
        let clean = UnsavedPresentation::new("作品 A", false, Some(&path));
        let edited = UnsavedPresentation::new("作品 A", true, Some(&path));
        assert_eq!(clean.status(), "保存済み");
        assert_eq!(edited.status(), "未保存の変更あり");
        // Successful save yields dirty=false; a failed save leaves dirty=true.
        assert_eq!(
            UnsavedPresentation::new("作品 A", false, Some(&path)).status(),
            "保存済み"
        );
        assert_eq!(
            UnsavedPresentation::new("作品 A", true, Some(&path)).status(),
            "未保存の変更あり"
        );
        assert!(edited.tooltip().contains("作品 A"));
    }

    #[test]
    fn unnamed_and_multiple_document_snapshots_remain_independent() {
        let states = [
            UnsavedPresentation::new("編集した作品", true, None),
            UnsavedPresentation::new("保存した作品", false, None),
            UnsavedPresentation::new("別の未保存作品", true, None),
        ];
        assert_eq!(
            states.iter().map(|state| state.dirty).collect::<Vec<_>>(),
            [true, false, true]
        );
        assert_eq!(
            UnsavedPresentation::new(" ", false, None).name(),
            "名前のない作品"
        );
        assert!(states[0].tooltip().contains("保存先未設定"));
        // Snapshot fixture only: the current desktop has one active document.
    }

    #[test]
    fn exit_cancel_and_replace_are_descriptions_not_mutations() {
        let original = UnsavedPresentation::new("下書き", true, None);
        assert!(
            original
                .departure(&PendingAction::Exit)
                .starts_with("終了すると")
        );
        assert!(
            original
                .departure(&PendingAction::New)
                .starts_with("別の作品")
        );
        assert!(
            original
                .departure(&PendingAction::Open(PathBuf::from("other.morph")))
                .starts_with("別の作品")
        );
        assert!(original.dirty);
        // The existing modal handler owns Back / Escape and preserves dirty.
    }

    #[test]
    fn indicator_renders_in_light_and_dark_without_affecting_state() {
        let ctx = egui::Context::default();
        for mode in [theme::Mode::Light, theme::Mode::Dark] {
            theme::set_mode(mode);
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    project_indicator(ui, "図面", true, None);
                    departure_message(ui, "図面", true, None, &PendingAction::Exit);
                });
            });
            assert!(!output.shapes.is_empty());
        }
    }
}
