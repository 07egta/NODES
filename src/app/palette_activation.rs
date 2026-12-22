//! The node search accepts the highlighted result only from its query field.

use eframe::egui;

pub(super) fn take_query_enter(ui: &egui::Ui, query: egui::Id) -> bool {
    // Buttons and result rows must receive Enter themselves when focused
    // through Tab/Shift+Tab, just as they receive Space and pointer clicks.
    ui.memory(|memory| memory.has_focus(query))
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
}

pub(super) fn preserve_query_arrow_focus(ui: &egui::Ui, query: egui::Id, consumed_arrow: bool) {
    if !ui.memory(|memory| memory.has_focus(query)) {
        return;
    }
    let (arrow, tab, platform_tab) = ui.input(|input| {
        let mut arrow = consumed_arrow;
        let mut tab = None;
        let mut platform_tab = false;
        for event in &input.events {
            let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } = event
            else {
                continue;
            };
            arrow |= matches!(key, egui::Key::ArrowLeft | egui::Key::ArrowRight);
            if *key == egui::Key::Tab {
                match *modifiers {
                    egui::Modifiers::NONE => tab = Some(egui::FocusDirection::Next),
                    egui::Modifiers::SHIFT => tab = Some(egui::FocusDirection::Previous),
                    _ => platform_tab = true,
                }
            }
        }
        (arrow, tab, platform_tab)
    });
    if arrow && !platform_tab {
        // egui schedules focus before this widget consumes keys; a later
        // arrow in the batch can replace an earlier Tab direction.
        // Keep arrows for caret, search cursor and port input; preserve Tab.
        ui.memory_mut(|memory| {
            memory.move_focus(tab.unwrap_or(egui::FocusDirection::None));
        });
    }
}

/// Reveal focused search results, but require an on-screen target for a
/// synthetic Enter/Space click. egui can compute that click before the same
/// response surrenders focus to another pointer event.
pub(super) fn visible_result_clicked(ui: &egui::Ui, response: &egui::Response) -> bool {
    if response.clicked_by(egui::PointerButton::Primary) {
        return true;
    }
    let clip = ui.clip_rect();
    if clip.contains_rect(response.rect) {
        return response.clicked();
    }
    let clicked = response.clicked();
    if response.has_focus() && (response.gained_focus() || clicked) {
        response.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
    }
    // Non-pointer clicks can outlive their originating key event after another
    // widget consumes it. Test the clicked row's visibility directly.
    clicked && clip.contains(response.rect.center())
}

#[cfg(test)]
mod visible_result_tests {
    use super::*;

    fn frame(
        ctx: &egui::Context,
        bottom: f32,
        events: Vec<egui::Event>,
    ) -> (bool, bool, bool, bool) {
        let mut observed = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_max(
                    egui::Pos2::ZERO,
                    egui::pos2(200., 160.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_clip_rect(egui::Rect::from_min_max(
                        egui::Pos2::ZERO,
                        egui::pos2(160., bottom),
                    ));
                    let rect = egui::Rect::from_min_max(egui::pos2(12., 50.), egui::pos2(90., 70.));
                    let id = egui::Id::new("palette clipped result witness");
                    let response = ui.interact(rect, id, egui::Sense::click());
                    observed = Some((
                        response.clicked(),
                        response.clicked_by(egui::PointerButton::Primary),
                        response.has_focus(),
                        visible_result_clicked(ui, &response),
                    ));
                });
            },
        );
        observed.unwrap()
    }

    fn pointer(x: f32, y: f32, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: egui::pos2(x, y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn blank_pointer_release_and_space_cannot_activate_clipped_row_that_loses_focus() {
        let ctx = egui::Context::default();
        frame(&ctx, 44., vec![]);
        ctx.memory_mut(|memory| {
            memory.request_focus(egui::Id::new("palette clipped result witness"))
        });
        assert!(frame(&ctx, 44., vec![pointer(170., 130., true)]).2);
        let events = vec![
            pointer(170., 130., false),
            egui::Event::Key {
                key: egui::Key::Space,
                physical_key: Some(egui::Key::Space),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        assert_eq!(frame(&ctx, 44., events), (true, false, false, false));
    }

    #[test]
    fn physical_click_on_visible_fragment_can_activate_partially_clipped_row() {
        let ctx = egui::Context::default();
        frame(&ctx, 57., vec![]);
        frame(&ctx, 57., vec![pointer(35., 54., true)]);
        let (clicked, pointer_clicked, _, accepted) =
            frame(&ctx, 57., vec![pointer(35., 54., false)]);
        assert!(clicked && pointer_clicked && accepted);
    }
}
