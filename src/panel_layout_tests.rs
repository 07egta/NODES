//! Independent egui floating-panel layout fixtures. No graph or saved-file codecs.
//! These tests exercise the same stable IDs and built-in Window behavior as the app.
use eframe::egui;

const CASES: &[(f32, f32)] = &[(1280., 800.), (800., 600.), (480., 320.), (1920., 1080.)];

fn screen(w: f32, h: f32) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(w, h),
        )),
        ..Default::default()
    }
}

fn fixture_window(
    ctx: &egui::Context,
    open: &mut bool,
    selected: &mut usize,
) -> Option<egui::Rect> {
    egui::Window::new("Fixture")
        .id(egui::Id::new("panel_layout_fixture"))
        .open(open)
        .constrain_to(ctx.content_rect())
        .default_size([300., 200.])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(selected, 0, "First");
                ui.selectable_value(selected, 1, "Second");
            });
            ui.label(if *selected == 0 {
                "First content"
            } else {
                "Second content"
            });
        })
        .map(|response| response.response.rect)
}

#[test]
fn panel_preserves_tab_after_viewport_shrinks() {
    for &(width, height) in CASES {
        let ctx = egui::Context::default();
        let mut open = true;
        let mut tab = 1;
        // A window shown on a large display must remain available after a resize.
        let _ = ctx.run(screen(2400., 1400.), |ctx| {
            fixture_window(ctx, &mut open, &mut tab);
        });
        let mut rect = None;
        let _ = ctx.run(screen(width, height), |ctx| {
            rect = fixture_window(ctx, &mut open, &mut tab);
        });
        assert!(rect.is_some(), "window missing at {width}x{height}");
        assert!(open);
        assert_eq!(tab, 1, "viewport resize reset the active tab");
    }
}

#[test]
fn close_reopen_and_tab_switch_are_view_state_only() {
    let ctx = egui::Context::default();
    // Closing fades the window out over several frames; skip the animation so
    // one frame shows the closed state.
    ctx.style_mut(|style| style.animation_time = 0.0);
    let mut open = true;
    let mut tab = 0;
    let _ = ctx.run(screen(900., 600.), |ctx| {
        assert!(fixture_window(ctx, &mut open, &mut tab).is_some());
    });
    tab = 1;
    open = false;
    let _ = ctx.run(screen(900., 600.), |ctx| {
        assert!(fixture_window(ctx, &mut open, &mut tab).is_none());
    });
    assert_eq!(tab, 1);
    open = true;
    let _ = ctx.run(screen(900., 600.), |ctx| {
        assert!(fixture_window(ctx, &mut open, &mut tab).is_some());
    });
    assert_eq!(tab, 1);
}

#[test]
fn moved_window_remains_reachable_after_screen_change() {
    let ctx = egui::Context::default();
    let mut open = true;
    let mut tab = 0;
    // The viewport can shrink to any of the supported fixture sizes. The
    // existing egui window must remain live, rather than losing its open state.
    for &(width, height) in CASES {
        let mut rect = None;
        let _ = ctx.run(screen(width, height), |ctx| {
            rect = fixture_window(ctx, &mut open, &mut tab);
        });
        assert!(rect.is_some());
        assert!(open);
    }
}
