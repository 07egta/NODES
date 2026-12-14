//! General egui control focus outline. This is presentation only: it never
//! requests/surrenders focus or consumes keyboard events.
use eframe::egui::{self, Color32, Stroke, StrokeKind};

/// Paint the current keyboard-focused *general control* after the normal UI.
/// Use egui's own focus owner, response, modal layer and enabled state instead
/// of tracking a second focus state. The canvas' custom port focus is separate.
pub fn paint(ctx: &egui::Context, color: Color32) {
    let Some((response, rect)) = focused_control(ctx) else {
        return;
    };
    ctx.layer_painter(response.layer_id).rect_stroke(
        rect,
        egui::CornerRadius::same(6),
        Stroke::new(2.0_f32, color),
        StrokeKind::Outside,
    );
}

/// Separate the eligibility decision so it can be exercised with RawInput.
fn focused_control(ctx: &egui::Context) -> Option<(egui::Response, egui::Rect)> {
    if !ctx.input(|i| i.focused) {
        return None;
    }
    let id = ctx.memory(|m| m.focused())?;
    let response = ctx.read_response(id)?;
    // No decoration for a disabled, noninteractive, offscreen or background
    // widget. A hidden background control must not shine through a modal.
    if !response.has_focus()
        || !response.enabled()
        || !response.sense.is_focusable()
        || !ctx.memory(|m| m.allows_interaction(response.layer_id))
        || !response.rect.is_positive()
        || !response.rect.is_finite()
    {
        return None;
    }
    let clip = ctx.content_rect();
    let visible = response.interact_rect.intersect(clip);
    if !visible.is_positive() || !visible.is_finite() {
        return None;
    }
    // Only paint a complete outline, never a misleading rectangle extending
    // outside a scroll viewport or the window.
    if !visible.contains_rect(response.rect) {
        return None;
    }
    let rect = response.rect;
    Some((response, rect))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{self, Mode};

    #[test]
    fn tab_and_shift_tab_follow_egui_focus_without_modifying_keys() {
        let ctx = egui::Context::default();
        let mut first_id = None;
        let mut second_id = None;
        let run = |events: Vec<egui::Event>,
                   first_id: &mut Option<egui::Id>,
                   second_id: &mut Option<egui::Id>| {
            ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        *first_id = Some(ui.button("first").id);
                        *second_id = Some(ui.button("second").id);
                    });
                    paint(ctx, Color32::WHITE);
                },
            )
        };
        let _ = run(vec![], &mut first_id, &mut second_id);
        ctx.memory_mut(|m| m.request_focus(second_id.unwrap()));
        let _ = run(vec![], &mut first_id, &mut second_id);
        assert_eq!(ctx.memory(|m| m.focused()), second_id);
        let shift_tab = egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::SHIFT,
        };
        let _ = run(vec![shift_tab], &mut first_id, &mut second_id);
        let _ = run(vec![], &mut first_id, &mut second_id);
        assert_eq!(ctx.memory(|m| m.focused()), first_id);
        let tab = egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = run(vec![tab], &mut first_id, &mut second_id);
        let _ = run(vec![], &mut first_id, &mut second_id);
        assert_eq!(ctx.memory(|m| m.focused()), second_id);
    }

    #[test]
    fn disabled_or_unfocused_controls_have_no_outline() {
        let ctx = egui::Context::default();
        let mut disabled_id = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                disabled_id = Some(ui.add_enabled(false, egui::Button::new("disabled")).id);
            });
        });
        let id = disabled_id.unwrap();
        ctx.memory_mut(|m| m.request_focus(id));
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add_enabled(false, egui::Button::new("disabled"));
            });
            assert!(focused_control(ctx).is_none());
            paint(ctx, Color32::WHITE);
        });
        assert!(!out.shapes.iter().any(|x| {
            matches!(&x.shape, egui::Shape::Rect(rect) if rect.stroke.width == 2.0 && rect.stroke.color == Color32::WHITE)
        }));
    }

    #[test]
    fn modal_hides_background_focus_and_close_restores_visible_control() {
        let ctx = egui::Context::default();
        let mut main_id = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                main_id = Some(ui.button("main").id);
            });
        });
        let id = main_id.unwrap();
        ctx.memory_mut(|m| m.request_focus(id));
        // A modal layer must take precedence over a stale background focus ID.
        // The function never restores focus or bypasses the dialog policy.
        // egui 0.33 applies a modal layer from the frame after it is first
        // shown (Memory::top_modal_layer is the previous frame's), so check
        // the modal's second frame.
        for frame in 0..2 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = ui.button("main");
                });
                egui::Modal::new(egui::Id::new("focus-test-modal")).show(ctx, |ui| {
                    let _ = ui.button("modal");
                });
                if frame == 1 {
                    assert_ne!(focused_control(ctx).map(|(r, _)| r.id), Some(id));
                }
            });
        }
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = ui.button("main");
            });
        });
        ctx.memory_mut(|m| m.request_focus(id));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = ui.button("main");
            });
            assert_eq!(focused_control(ctx).map(|(r, _)| r.id), Some(id));
        });
    }

    #[test]
    fn focus_outline_follows_os_focus_without_stealing_widget_focus() {
        let ctx = egui::Context::default();
        let color = Color32::from_rgb(251, 72, 202);
        let mut target_id = None;
        let frame = |focused: bool, target_id: &mut Option<egui::Id>| {
            ctx.run(
                egui::RawInput {
                    focused,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        *target_id = Some(ui.button("focus target").id);
                    });
                    paint(ctx, color);
                },
            )
        };
        let _ = frame(true, &mut target_id);
        let id = target_id.unwrap();
        ctx.memory_mut(|m| m.request_focus(id));
        let active = frame(true, &mut target_id);
        let count = |out: &egui::FullOutput| {
            out.shapes
                .iter()
                .filter(|x| {
                    matches!(
                        &x.shape,
                        egui::Shape::Rect(rect)
                            if rect.stroke.width == 2.0 && rect.stroke.color == color
                    )
                })
                .count()
        };
        assert_eq!(count(&active), 1);
        assert_eq!(ctx.memory(|m| m.focused()), Some(id));

        let inactive = frame(false, &mut target_id);
        assert_eq!(count(&inactive), 0);
        assert_eq!(ctx.memory(|m| m.focused()), Some(id));

        let resumed = frame(true, &mut target_id);
        assert_eq!(count(&resumed), 1);
    }

    #[test]
    fn focus_outline_palette_remains_visible_in_light_and_dark() {
        fn linear(v: u8) -> f64 {
            let n = f64::from(v) / 255.0;
            if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            }
        }
        fn luminance(c: Color32) -> f64 {
            0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
        }
        for mode in [Mode::Light, Mode::Dark, Mode::Melt] {
            let ctx = egui::Context::default();
            theme::set_mode(mode);
            theme::apply_style(&ctx);
            let accent = theme::focus_ring();
            let surface = theme::panel_bg();
            let a = luminance(accent);
            let b = luminance(surface);
            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(ratio >= 3.0, "{mode:?}: focus outline contrast {ratio}");
            assert!(ctx.style().visuals.widgets.active.bg_stroke.width >= 1.0);
        }
    }
}
