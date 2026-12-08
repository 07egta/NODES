//! Context actions for node-owned geometry in the existing 3D preview.
//! Independent CAD objects are not yet rendered/picked by this viewport.
//! Actions are requests only: NodesApp validates the live graph and dispatches
//! through its existing edit/history/inspector commands.
use eframe::egui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewportContextAction {
    LocateSourceNode,
    DuplicateSourceNode,
    DeleteSourceNode,
    ToggleSourcePreview,
    OpenSourceProperties,
}

impl ViewportContextAction {
    const ALL: [Self; 5] = [
        Self::LocateSourceNode,
        Self::DuplicateSourceNode,
        Self::DeleteSourceNode,
        Self::ToggleSourcePreview,
        Self::OpenSourceProperties,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::LocateSourceNode => "移動・編集する元ノードへ",
            Self::DuplicateSourceNode => "元ノードを複製",
            Self::DeleteSourceNode => "元ノードを削除",
            Self::ToggleSourcePreview => "プレビュー表示を切り替え",
            Self::OpenSourceProperties => "元ノードの属性を表示",
        }
    }
}

pub(super) fn show(ui: &mut egui::Ui, id: u64) -> Option<ViewportContextAction> {
    show_with(ui, id, |_, _| {})
}

fn show_with(
    ui: &mut egui::Ui,
    id: u64,
    mut inspect: impl FnMut(ViewportContextAction, &egui::Response),
) -> Option<ViewportContextAction> {
    ui.label(format!("表示形状の生成元ノード #{id}"));
    ui.label(egui::RichText::new("このメニューはノード由来のプレビュー用です。").small());
    ui.separator();
    for action in ViewportContextAction::ALL {
        let response = ui.button(action.label());
        inspect(action, &response);
        if response.clicked() {
            ui.close();
            return Some(action);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn pointer(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn viewport_context_action_buttons_dispatch_exact_existing_command_intents() {
        for expected in ViewportContextAction::ALL {
            let ctx = egui::Context::default();
            let mut buttons = BTreeMap::new();
            let mut received = None;
            let mut frame = |events: Vec<egui::Event>| {
                let mut rects = BTreeMap::new();
                let mut action = None;
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(600.0, 420.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            action = show_with(ui, 47, |choice, response| {
                                rects.insert(choice.label(), response.rect.center());
                            });
                        });
                    },
                );
                (rects, action)
            };
            let (rects, initial) = frame(vec![]);
            buttons.extend(rects);
            assert_eq!(initial, None);
            let pos = buttons[expected.label()];
            let (_, pressed) =
                frame(vec![egui::Event::PointerMoved(pos), pointer(pos, true)]);
            assert_eq!(pressed, None, "press must not execute {expected:?}");
            let (_, released) = frame(vec![pointer(pos, false)]);
            received = released;
            assert_eq!(received, Some(expected));
        }
    }

    #[test]
    fn viewport_context_actions_are_source_node_actions_not_cad_kernel_commands() {
        assert_eq!(ViewportContextAction::ALL.len(), 5);
        for action in ViewportContextAction::ALL {
            let label = action.label();
            assert!(!label.is_empty());
            assert!(label.contains("ノード") || label.contains("プレビュー"));
        }
    }
}
