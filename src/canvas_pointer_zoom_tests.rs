use super::*;
use crate::ui_polish::NavPreset;
use egui::{Event, Modifiers, MouseWheelUnit};

fn world_oracle(p: &Project, rect: Rect, pointer: Pos2) -> [f64; 2] {
    [
        (f64::from(pointer.x) - f64::from(rect.min.x) - f64::from(p.pan[0])) / f64::from(p.zoom),
        (f64::from(pointer.y) - f64::from(rect.min.y) - f64::from(p.pan[1])) / f64::from(p.zoom),
    ]
}

fn assert_anchor(p: &Project, rect: Rect, pointer: Pos2, world: [f64; 2], scale: f32) {
    let projected = to_screen([world[0] as f32, world[1] as f32], rect, p.pan, p.zoom);
    let inverse = to_world(pointer, rect, p.pan, p.zoom);
    assert!(
        projected.distance(pointer) * scale < 0.1,
        "anchor {pointer:?}, projected {projected:?}, scale {scale}"
    );
    for (actual, expected) in inverse.into_iter().zip(world) {
        assert!((f64::from(actual) - expected).abs() * f64::from(p.zoom * scale) < 0.1);
    }
}

#[test]
fn pointer_zoom_separates_wheel_and_gesture_channels() {
    let rect = Rect::from_min_size(egui::pos2(40., 60.), egui::vec2(800., 500.));
    let pos = egui::pos2(140., 260.);
    for preset in NavPreset::ALL {
        let mut p = Project::new("zoom channels", Graph::default());
        p.pan = [30., -20.];
        p.zoom = 1.;
        let world = world_oracle(&p, rect, pos);
        assert_eq!(world, [70., 220.]);
        // Plain vertical scroll belongs to pan in the trackpad preset.
        pointer_zoom(&mut p, rect, pos, preset, 100., 1.);
        let expected = if preset == NavPreset::Trackpad {
            1.
        } else {
            0.2_f32.exp()
        };
        assert!((p.zoom - expected).abs() < 1e-6);
        assert_anchor(&p, rect, pos, world, 1.);
        p.pan = [30., -20.];
        p.zoom = 1.;
        pointer_zoom(&mut p, rect, pos, preset, 0., 1.25);
        assert!((p.zoom - 1.25).abs() < 1e-6);
        assert!((p.pan[0] - 12.5).abs() < 1e-4);
        assert!((p.pan[1] + 75.).abs() < 1e-4);
        assert_anchor(&p, rect, pos, world, 1.);
        // Independent channels combine once, not as duplicate wheel input.
        p.pan = [30., -20.];
        p.zoom = 1.;
        pointer_zoom(&mut p, rect, pos, preset, 100., 1.25);
        assert!((p.zoom - expected * 1.25).abs() < 1e-6);
        assert_anchor(&p, rect, pos, world, 1.);
    }
}

#[test]
fn pointer_zoom_round_trips_at_edges_and_saturates_without_drift() {
    let rect = Rect::from_min_size(egui::pos2(73., 51.), egui::vec2(900., 700.));
    for pos in [rect.min, rect.right_top(), rect.left_bottom(), rect.max] {
        let mut p = Project::new("zoom edge", Graph::default());
        p.pan = [31.25, -47.5];
        p.zoom = 0.8;
        let world = world_oracle(&p, rect, pos);
        for _ in 0..40 {
            pointer_zoom(&mut p, rect, pos, NavPreset::Trackpad, 0., 1.25);
            assert_anchor(&p, rect, pos, world, 2.);
            pointer_zoom(&mut p, rect, pos, NavPreset::Trackpad, 0., 0.8);
            assert_anchor(&p, rect, pos, world, 2.);
        }
        assert!((p.zoom - 0.8).abs() < 1e-5);
        assert!((p.pan[0] - 31.25).abs() < 0.02);
        assert!((p.pan[1] + 47.5).abs() < 0.02);

        for (limit, outward, inward) in [(2.5, 2., 0.8), (0.1, 0.5, 1.25)] {
            // Reach the actual clamp from inside the valid range.
            p.zoom = if limit > 1. { 2.4 } else { 0.11 };
            let world = world_oracle(&p, rect, pos);
            pointer_zoom(&mut p, rect, pos, NavPreset::Trackpad, 0., outward);
            assert_eq!(p.zoom, limit);
            assert_anchor(&p, rect, pos, world, 2.);
            let before = (p.pan, p.zoom);
            for _ in 0..40 {
                pointer_zoom(&mut p, rect, pos, NavPreset::Trackpad, 0., outward);
            }
            assert_eq!((p.pan, p.zoom), before);
            pointer_zoom(&mut p, rect, pos, NavPreset::Trackpad, 0., inward);
            assert_ne!(p.zoom, limit);
            assert_anchor(&p, rect, pos, world, 2.);
        }
    }
}

#[test]
fn pointer_zoom_ignores_neutral_invalid_and_outside_input() {
    let mut p = Project::new("zoom invalid", Graph::default());
    p.pan = [31.25, -47.5];
    p.zoom = 1.;
    let rect = Rect::from_min_size(egui::pos2(73., 51.), egui::vec2(900., 700.));
    let before = (p.pan, p.zoom);
    for factor in [1., 0., -1., f32::NAN, f32::INFINITY] {
        pointer_zoom(&mut p, rect, rect.center(), NavPreset::Mouse, 0., factor);
        assert_eq!((p.pan, p.zoom), before);
    }
    for pos in [
        rect.min - egui::vec2(1., 0.),
        rect.max + egui::vec2(0., 1.),
        egui::pos2(f32::NAN, 0.),
    ] {
        pointer_zoom(&mut p, rect, pos, NavPreset::Mouse, 120., 1.25);
        assert_eq!((p.pan, p.zoom), before);
    }
}

fn frame(
    ctx: &egui::Context,
    canvas: &mut GraphCanvas,
    project: &mut Project,
    scale: f32,
    modifiers: Modifiers,
    events: Vec<Event>,
) -> Rect {
    let mut raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(1600., 1000.) / scale,
        )),
        modifiers,
        events,
        ..Default::default()
    };
    raw.viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(scale);
    let _ = ctx.run(raw, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(30.);
            canvas.show(ui, project, None, false);
        });
    });
    canvas.last_rect.unwrap()
}

#[test]
fn pointer_zoom_real_canvas_handles_pinch_and_command_wheel_across_dpi() {
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    let mut p = Project::new("zoom input DPI", Graph::default());
    // No global nav preset mutation: these two zoom channels work in every preset.
    for scale in [1., 1.25, 1.5, 2., 1.] {
        p.pan = [31., -47.];
        p.zoom = 0.8;
        frame(&ctx, &mut canvas, &mut p, scale, Modifiers::NONE, vec![]);
        let rect = frame(&ctx, &mut canvas, &mut p, scale, Modifiers::NONE, vec![]);
        assert!((ctx.pixels_per_point() - scale).abs() < 0.001);
        let target = rect.max - egui::vec2(5., 7.);
        let pointer = egui::pos2(
            (target.x * scale).round() / scale,
            (target.y * scale).round() / scale,
        );
        frame(
            &ctx,
            &mut canvas,
            &mut p,
            scale,
            Modifiers::NONE,
            vec![Event::PointerMoved(pointer)],
        );
        let world = world_oracle(&p, rect, pointer);
        for (factor, expected_zoom) in [(1.25, 1.), (0.8, 0.8)] {
            let current = frame(
                &ctx,
                &mut canvas,
                &mut p,
                scale,
                Modifiers::NONE,
                vec![Event::Zoom(factor)],
            );
            assert_eq!(current, rect);
            assert!((p.zoom - expected_zoom).abs() < 1e-5);
            assert_anchor(&p, rect, pointer, world, scale);
        }
        assert!((p.zoom - 0.8).abs() < 1e-5);

        // Four logical points is below egui's smoothing threshold. Its default
        // command-wheel multiplier is exp(4 / 200), not the plain-wheel factor.
        frame(
            &ctx,
            &mut canvas,
            &mut p,
            scale,
            Modifiers::COMMAND,
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: egui::vec2(0., 4.),
                modifiers: Modifiers::COMMAND,
            }],
        );
        assert!((p.zoom - 0.8 * 0.02_f32.exp()).abs() < 1e-5);
        assert_anchor(&p, rect, pointer, world, scale);

        let outside = rect.min - egui::vec2(0., 10.);
        frame(
            &ctx,
            &mut canvas,
            &mut p,
            scale,
            Modifiers::NONE,
            vec![Event::PointerMoved(outside)],
        );
        let before = (p.pan, p.zoom);
        frame(
            &ctx,
            &mut canvas,
            &mut p,
            scale,
            Modifiers::NONE,
            vec![Event::Zoom(1.25)],
        );
        assert_eq!((p.pan, p.zoom), before);
    }
}
