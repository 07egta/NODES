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
            return activation_is_current(&response).then_some(action);
        }
    }
    None
}

/// Popup dismissal happens *after* the content callback. Don't let a
/// canceled click, or a hit from the previous popup position, reach the graph.
fn activation_is_current(response: &egui::Response) -> bool {
    let pointer = response.clicked_by(egui::PointerButton::Primary);
    let local = response.ctx.layer_transform_from_global(response.layer_id);
    response.ctx.input(|input| {
        let mut released = false;
        for event in &input.raw.events {
            match event {
                egui::Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    ..
                } => return false,
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } if pointer => {
                    // A later pointer move isn't the release. Multiple primary
                    // releases can't be attributed to one egui click safely.
                    let at = local.map_or(*pos, |transform| transform * *pos);
                    if released || !response.interact_rect.contains(at) {
                        return false;
                    }
                    released = true;
                }
                _ => {}
            }
        }
        !pointer || released // Keyboard and accessibility activations need no pointer.
    })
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
            let frame = |events: Vec<egui::Event>| {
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
            let (buttons, initial) = frame(vec![]);
            assert_eq!(initial, None);
            let pos = buttons[expected.label()];
            let (_, pressed) = frame(vec![egui::Event::PointerMoved(pos), pointer(pos, true)]);
            assert_eq!(pressed, None, "press must not execute {expected:?}");
            let (_, released) = frame(vec![pointer(pos, false)]);
            assert_eq!(released, Some(expected));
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
    #[test]
    fn viewport_context_delete_requires_an_uncanceled_release_on_the_current_button() {
        use egui::{Event, Key, Pos2, Rect};
        for (escape, resize) in [(false, false), (true, false), (false, true)] {
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Melt);
            let frame = |width: f32, events| {
                let mut hit = None;
                let mut intent = None;
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 540.))),
                    events,
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let rect = ui.available_rect_before_wrap();
                        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                        response.context_menu(|ui| {
                            intent = show_with(ui, 47, |action, button| {
                                if action == ViewportContextAction::DeleteSourceNode {
                                    hit = Some(button.interact_rect);
                                }
                            });
                        });
                    });
                });
                (hit, intent)
            };
            let at = egui::pos2(590., 240.);
            frame(1150., vec![]);
            frame(1150., vec![Event::PointerMoved(at), secondary(at, true)]);
            frame(1150., vec![secondary(at, false)]);
            for _ in 0..3 {
                frame(1150., vec![]);
            }
            let p = frame(1150., vec![])
                .0
                .expect("visible delete button")
                .center();
            frame(1150., vec![Event::PointerMoved(p)]);
            assert_eq!(frame(1150., vec![pointer(p, true)]).1, None);
            let mut release = vec![pointer(p, false)];
            if escape {
                release.push(Event::Key {
                    key: Key::Escape,
                    physical_key: Some(Key::Escape),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let (hit, intent) = frame(if resize { 800. } else { 1150. }, release);
            assert_eq!(hit.unwrap().contains(p), !resize);
            assert_eq!(
                intent,
                (!escape && !resize).then_some(ViewportContextAction::DeleteSourceNode)
            );
            assert!(!egui::Popup::is_any_open(&ctx));
        }
    }

    fn viewport_frame(
        ctx: &egui::Context,
        viewport: &mut super::super::Viewport,
        items: &[super::super::PreviewItem],
        events: Vec<egui::Event>,
    ) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = viewport.show(ui, items);
                });
            },
        );
    }

    fn secondary(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn viewport_context_secondary_click_fixtures_target_empty_and_stale() {
        use nodes::model::{Tree, Value};

        for (enabled, on_shape, expected) in [
            (true, true, Some(47)),
            (true, false, None),
            (false, true, None),
        ] {
            let ctx = egui::Context::default();
            let mut viewport = super::super::Viewport {
                box_select_enabled: enabled,
                ..Default::default()
            };
            let items = [super::super::PreviewItem {
                node_id: 47,
                tree: Tree::single(Value::Point([0.0, 0.0, 0.0])),
                selected: true,
            }];
            viewport_frame(&ctx, &mut viewport, &items, Vec::new());
            let projected_point = viewport
                .projected
                .as_ref()
                .expect("rendered projection")
                .points[0]
                .p;
            let at = if on_shape {
                projected_point
            } else {
                egui::Pos2::new(15.0, 15.0)
            };
            viewport_frame(
                &ctx,
                &mut viewport,
                &items,
                vec![egui::Event::PointerMoved(at), secondary(at, true)],
            );
            assert_eq!(viewport.take_context_action(), None);
            viewport_frame(&ctx, &mut viewport, &items, vec![secondary(at, false)]);
            assert_eq!(viewport.take_context_selection(), expected);
            assert_eq!(viewport.take_context_action(), None);
            assert_eq!(viewport.scene.points.len(), 1);
        }
    }

    #[test]
    fn viewport_context_document_clear_discards_captured_source_and_actions() {
        let mut viewport = super::super::Viewport {
            context_target: Some(47),
            ..Default::default()
        };
        viewport.pending_context_selection = Some(47);
        viewport.pending_context_action = Some((47, ViewportContextAction::DeleteSourceNode));
        viewport.clear();
        assert_eq!(viewport.context_target, None);
        assert_eq!(viewport.take_context_selection(), None);
        assert_eq!(viewport.take_context_action(), None);
    }
}
