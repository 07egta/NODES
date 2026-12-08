//! Cursor zoom fixtures; no OS DPI conversion belongs inside GraphCanvas.
use super::*;
use crate::ui_polish::NavPreset;

fn project(pan: [f32; 2], zoom: f32) -> Project {
    let mut p = Project::new("cursor zoom fixture", Graph::default());
    p.pan = pan;
    p.zoom = zoom;
    p
}

fn assert_anchor(p: &Project, rect: Rect, cursor: Pos2, world: [f32; 2], scale: f32) {
    let drawn = to_screen(world, rect, p.pan, p.zoom);
    assert!(
        drawn.distance(cursor) * scale < 0.25,
        "cursor {cursor:?}, drawn {drawn:?}, scale {scale}, pan {:?}, zoom {}",
        p.pan,
        p.zoom
    );
    let actual = to_world(cursor, rect, p.pan, p.zoom);
    for axis in 0..2 {
        assert!((actual[axis] - world[axis]).abs() * p.zoom * scale < 0.25);
    }
}

#[test]
fn cursor_zoom_exact_coordinate_oracle() {
    let rect = Rect::from_min_size(egui::pos2(40., 20.), egui::vec2(900., 700.));
    let cursor = egui::pos2(340., 220.);
    let mut p = project([60., -40.], 1.2);
    let world = [200., 200.];
    assert_anchor(&p, rect, cursor, world, 1.);
    zoom_about_factor(&mut p, rect, cursor, 1.5);
    assert!((p.zoom - 1.8).abs() < 1e-6);
    assert!((p.pan[0] + 60.).abs() < 1e-4);
    assert!((p.pan[1] + 160.).abs() < 1e-4);
    assert_anchor(&p, rect, cursor, world, 1.);
    zoom_about_factor(&mut p, rect, cursor, 2. / 3.);
    assert!((p.zoom - 1.2).abs() < 1e-6);
    assert!((p.pan[0] - 60.).abs() < 1e-4);
    assert!((p.pan[1] + 40.).abs() < 1e-4);
    assert_anchor(&p, rect, cursor, world, 1.);
}

#[test]
fn cursor_zoom_round_trips_at_all_four_edges_and_center() {
    for scale in [1., 1.25, 1.5, 2., 2.5] {
        let rect =
            Rect::from_min_size(egui::pos2(73., 51.), egui::vec2(1600., 1000.) / scale);
        for cursor in [
            rect.min,
            rect.right_top(),
            rect.left_bottom(),
            rect.max,
            rect.center(),
        ] {
            let mut p = project([31.125, -47.375], 0.8);
            let local = cursor - rect.min;
            let world = [(local.x - 31.125) / 0.8, (local.y + 47.375) / 0.8];
            for _ in 0..100 {
                zoom_about(&mut p, rect, cursor, 123.);
                assert_anchor(&p, rect, cursor, world, scale);
                zoom_about(&mut p, rect, cursor, -123.);
                assert_anchor(&p, rect, cursor, world, scale);
            }
            assert!((p.zoom - 0.8).abs() < 1e-4);
            assert!((p.pan[0] - 31.125).abs() * scale < 0.25);
            assert!((p.pan[1] + 47.375).abs() * scale < 0.25);
        }
    }
}

#[test]
fn cursor_zoom_limit_and_subrepresentable_step_are_exact_noops() {
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
    let cursor = egui::pos2(200.388, 350.75);
    for (limit, outward, inward) in [(0.1, -500., 100.), (2.5, 500., -100.)] {
        let mut p = project([37.128_1, -15.375], limit);
        let before = (p.pan.map(f32::to_bits), p.zoom.to_bits());
        for _ in 0..100 {
            zoom_about(&mut p, rect, cursor, outward);
            zoom_about_factor(&mut p, rect, cursor, 1. + 1e-12);
            assert_eq!((p.pan.map(f32::to_bits), p.zoom.to_bits()), before);
        }
        let world = [
            (cursor.x - p.pan[0]) / limit,
            (cursor.y - p.pan[1]) / limit,
        ];
        zoom_about(&mut p, rect, cursor, inward);
        assert_ne!(p.zoom.to_bits(), limit.to_bits());
        assert_anchor(&p, rect, cursor, world, 1.);
    }
    for (start, factor, expected) in [(1., 100., 2.5_f32), (1., 0.001, 0.1)] {
        let mut p = project([70., -30.], start);
        let world = [cursor.x - 70., cursor.y + 30.];
        zoom_about_factor(&mut p, rect, cursor, factor);
        assert_eq!(p.zoom.to_bits(), expected.to_bits());
        assert_anchor(&p, rect, cursor, world, 1.);
    }
}

#[test]
fn cursor_zoom_invalid_inputs_and_pan_envelope() {
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
    let cursor = egui::pos2(200., 300.);
    let mut p = project([11., -23.], 1.);
    for factor in [0., -1., f64::NAN, f64::INFINITY, 1.] {
        zoom_about_factor(&mut p, rect, cursor, factor);
    }
    for scroll in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.] {
        zoom_about(&mut p, rect, cursor, scroll);
    }
    for pos in [
        egui::pos2(-1., 300.),
        egui::pos2(801., 300.),
        egui::pos2(f32::NAN, 300.),
    ] {
        zoom_about_factor(&mut p, rect, pos, 1.5);
    }
    zoom_about_factor(
        &mut p,
        Rect::from_min_size(cursor, Vec2::ZERO),
        cursor,
        1.5,
    );
    assert_eq!((p.pan, p.zoom), ([11., -23.], 1.));

    // Exact anchoring cannot coexist with the existing pan envelope here.
    let mut p = project([9_900_000., -9_900_000.], 1.);
    zoom_about_factor(&mut p, rect, cursor, 2.);
    assert_eq!((p.pan, p.zoom), ([1.0e7, -1.0e7], 2.));
    zoom_about_factor(&mut p, rect, cursor, 0.5);
    assert!(p.pan.iter().all(|v| v.is_finite() && v.abs() <= 1.0e7));
}

#[test]
fn cursor_zoom_pointer_routing_keeps_plain_trackpad_pan_and_avoids_double_zoom() {
    for preset in [NavPreset::Standard, NavPreset::Mouse, NavPreset::Trackpad] {
        assert_eq!(pointer_zoom_factor(preset, true, 0., 1.25), Some(1.25));
        assert_eq!(pointer_zoom_factor(preset, true, 120., 1.25), Some(1.25));
        assert!(pointer_zoom_factor(preset, true, 120., 1.).is_some());
        assert_eq!(pointer_zoom_factor(preset, false, 0., 1.), None);
        assert_eq!(pointer_zoom_factor(preset, false, f32::NAN, 1.), None);
        if preset == NavPreset::Trackpad {
            assert_eq!(pointer_zoom_factor(preset, false, 120., 1.), None);
            assert_eq!(pointer_zoom_factor(preset, false, 0., 4.), Some(4.));
            let small = 1.000_05_f32;
            assert_eq!(
                pointer_zoom_factor(preset, false, 0., small),
                Some(f64::from(small))
            );
        } else {
            assert!(pointer_zoom_factor(preset, false, 120., 1.).is_some());
            assert_eq!(pointer_zoom_factor(preset, false, 0., 1.25), None);
        }
    }
}

#[test]
fn cursor_zoom_egui_input_factors_and_dpi_transitions() {
    let ctx = egui::Context::default();
    let mut p = project([31.125, -47.375], 0.8);
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    // Feed actual egui events rather than passing a precomputed factor.
    // Keep the same context and graph transform while the monitor scale changes.
    for scale in [1., 1.25, 1.5, 2., 1.] {
        let rect =
            Rect::from_min_size(egui::pos2(73., 51.), egui::vec2(1600., 1000.) / scale);
        let pixel = egui::vec2(400., 300.);
        let cursor = Pos2::ZERO + pixel / scale;
        for factor in [1.25_f32, 0.8] {
            let prior_zoom = p.zoom;
            let prior_pan = p.pan;
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(1800., 1200.) / scale,
                )),
                events: vec![egui::Event::PointerMoved(cursor), egui::Event::Zoom(factor)],
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let _ = ctx.run(raw, |ctx| {
                assert!((ctx.pixels_per_point() - scale).abs() < 0.001);
                ctx.input(|i| {
                    let pos = i.pointer.hover_pos().unwrap();
                    let factor = pointer_zoom_factor(
                        NavPreset::Trackpad,
                        i.modifiers.command,
                        i.smooth_scroll_delta.y,
                        i.zoom_delta(),
                    )
                    .unwrap();
                    zoom_about_factor(&mut p, rect, pos, factor);
                });
            });
            let world = [
                (cursor.x - rect.min.x - prior_pan[0]) / prior_zoom,
                (cursor.y - rect.min.y - prior_pan[1]) / prior_zoom,
            ];
            assert!((p.zoom - prior_zoom * factor).abs() < 1e-5);
            assert_anchor(&p, rect, cursor, world, scale);
        }
    }

    let mut seen = false;
    let _ = ctx.run(
        egui::RawInput {
            modifiers: command,
            events: vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., 40.),
                modifiers: command,
            }],
            ..Default::default()
        },
        |ctx| {
            ctx.input(|i| {
                let factor = pointer_zoom_factor(
                    NavPreset::Trackpad,
                    i.modifiers.command,
                    i.smooth_scroll_delta.y,
                    i.zoom_delta(),
                );
                seen |= factor.is_some_and(|f| f > 1.);
            });
        },
    );
    assert!(seen, "modified wheel must deliver a zoom step");
}
