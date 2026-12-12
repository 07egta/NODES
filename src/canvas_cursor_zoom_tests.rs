//! Cursor zoom regression fixtures: real egui input routing and coordinate oracles.
use super::*;
use crate::ui_polish::NavPreset;

fn fixture() -> (Project, Rect) {
    let mut project = Project::new("cursor zoom", Graph::default());
    project.pan = [-20., 35.];
    project.zoom = 1.;
    let rect = Rect::from_min_size(egui::pos2(37., 19.), egui::vec2(900., 700.));
    (project, rect)
}

fn close(actual: f32, expected: f32, tolerance: f32) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} within {tolerance}"
    );
}

fn anchored(project: &Project, rect: Rect, pointer: Pos2, world: [f32; 2], dpr: f32) {
    // Screen and world expectations are independent of the zoom implementation.
    let actual = to_screen(world, rect, project.pan, project.zoom);
    assert!((actual - pointer).length() * dpr < 0.02);
    let actual_world = to_world(pointer, rect, project.pan, project.zoom);
    for (actual, expected) in actual_world.into_iter().zip(world) {
        close(actual, expected, 0.02 / (dpr * project.zoom));
    }
}

#[test]
fn cursor_zoom_known_screen_world_and_pan_coordinates() {
    let (mut project, rect) = fixture();
    let pointer = egui::pos2(137., 129.);
    let world = [120., 75.];
    anchored(&project, rect, pointer, world, 1.);
    zoom_pointer(
        &mut project,
        rect,
        Some(pointer),
        NavPreset::Trackpad,
        0.,
        1.5,
    );
    close(project.zoom, 1.5, 1e-6);
    close(project.pan[0], -80., 1e-4);
    close(project.pan[1], -2.5, 1e-4);
    anchored(&project, rect, pointer, world, 1.);
    zoom_pointer(
        &mut project,
        rect,
        Some(pointer),
        NavPreset::Trackpad,
        0.,
        1. / 1.5,
    );
    close(project.zoom, 1., 1e-6);
    close(project.pan[0], -20., 1e-4);
    close(project.pan[1], 35., 1e-4);
    anchored(&project, rect, pointer, world, 1.);
}

#[test]
fn cursor_zoom_wheel_round_trips_at_canvas_edges() {
    for preset in [NavPreset::Standard, NavPreset::Mouse] {
        let (initial, rect) = fixture();
        for pointer in [
            rect.left_top(),
            rect.right_top(),
            rect.left_bottom(),
            rect.right_bottom(),
            rect.center(),
        ] {
            let mut project = initial.clone();
            // With initial zoom 1 and pan (-20,35), the inverse is explicit.
            let local = pointer - rect.min;
            let world = [local.x + 20., local.y - 35.];
            for _ in 0..64 {
                zoom_pointer(&mut project, rect, Some(pointer), preset, 80., 1.);
                close(project.zoom, 0.16_f32.exp(), 1e-5);
                anchored(&project, rect, pointer, world, 2.);
                zoom_pointer(&mut project, rect, Some(pointer), preset, -80., 1.);
                close(project.zoom, 1., 1e-5);
                anchored(&project, rect, pointer, world, 2.);
            }
            close(project.pan[0], initial.pan[0], 0.005);
            close(project.pan[1], initial.pan[1], 0.005);
        }
    }
}

#[test]
fn cursor_zoom_clamps_using_actual_scale_and_saturation_is_bit_stable() {
    for (start, delta, limit) in [(2., 500., 2.5), (0.2, -500., 0.1)] {
        let (mut project, rect) = fixture();
        project.zoom = start;
        project.pan = [-20.123_45, 35.678_91];
        let pointer = rect.right_bottom();
        let local = pointer - rect.min;
        let world = [
            (local.x - project.pan[0]) / start,
            (local.y - project.pan[1]) / start,
        ];
        zoom_about(&mut project, rect, pointer, delta);
        assert_eq!(project.zoom, limit);
        anchored(&project, rect, pointer, world, 2.);
        let saturated = (project.zoom.to_bits(), project.pan.map(f32::to_bits));
        for _ in 0..256 {
            zoom_about(&mut project, rect, pointer, delta);
            assert_eq!(
                (project.zoom.to_bits(), project.pan.map(f32::to_bits)),
                saturated
            );
        }
        // Reverse direction must move immediately, without hidden accumulated zoom.
        zoom_about(&mut project, rect, pointer, -delta.signum() * 40.);
        assert_ne!(project.zoom, limit);
        anchored(&project, rect, pointer, world, 2.);
    }
}

#[test]
fn cursor_zoom_ignores_invalid_and_outside_input_and_keeps_pan_bound() {
    let (mut project, rect) = fixture();
    let before = (project.pan, project.zoom);
    for delta in [0., f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        zoom_about(&mut project, rect, rect.center(), delta);
        assert_eq!((project.pan, project.zoom), before);
    }
    for factor in [0., -1., f32::NAN, f32::INFINITY, 1.] {
        zoom_pointer(
            &mut project,
            rect,
            Some(rect.center()),
            NavPreset::Trackpad,
            120.,
            factor,
        );
        assert_eq!((project.pan, project.zoom), before);
    }
    for pointer in [
        None,
        Some(rect.right_bottom() + egui::vec2(1., 0.)),
        Some(rect.left_top() - egui::vec2(0., 1.)),
        Some(egui::pos2(f32::NAN, 0.)),
    ] {
        zoom_pointer(&mut project, rect, pointer, NavPreset::Standard, 80., 1.);
        assert_eq!((project.pan, project.zoom), before);
    }
    project.pan = [9.9e6, -9.9e6];
    let before = (project.pan, project.zoom);
    zoom_about(&mut project, rect, rect.center(), 500.);
    assert_eq!((project.pan, project.zoom), before);
    zoom_about(&mut project, rect, rect.center(), -500.);
    assert!(project.zoom < before.1);
    assert!(project.pan.iter().all(|v| v.abs() <= 1.0e7));
}

fn sample_frame(
    ctx: &egui::Context,
    scale: f32,
    time: f64,
    modifiers: egui::Modifiers,
    events: Vec<egui::Event>,
) -> (Vec2, f32, Option<Pos2>) {
    let mut raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(1800., 1400.) / scale,
        )),
        time: Some(time),
        modifiers,
        events,
        ..Default::default()
    };
    raw.viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(scale);
    let mut sample = (Vec2::ZERO, 1., None);
    let _ = ctx.run(raw, |ctx| {
        sample = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
    });
    sample
}

fn wheel(delta: f32, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0., delta),
        modifiers,
    }
}

#[test]
fn cursor_zoom_real_egui_trackpad_ctrl_scroll_and_modifier_release() {
    let ctx = egui::Context::default();
    let (mut project, rect) = fixture();
    let pointer = egui::pos2(137., 129.);
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let (scroll, factor, at) = sample_frame(
        &ctx,
        1.,
        0.,
        command,
        vec![egui::Event::PointerMoved(pointer), wheel(4., command)],
    );
    assert_eq!(scroll, Vec2::ZERO);
    close(factor, 0.02_f32.exp(), 1e-6);
    zoom_pointer(
        &mut project,
        rect,
        at,
        NavPreset::Trackpad,
        scroll.y,
        factor,
    );
    close(project.zoom, 0.02_f32.exp(), 1e-5);
    anchored(&project, rect, pointer, [120., 75.], 1.);

    // Large wheel steps are smoothed by egui over multiple frames.
    let (scroll, factor, at) = sample_frame(&ctx, 1., 0.016, command, vec![wheel(40., command)]);
    assert_eq!(scroll, Vec2::ZERO);
    assert!(factor > 1.);
    zoom_pointer(
        &mut project,
        rect,
        at,
        NavPreset::Trackpad,
        scroll.y,
        factor,
    );
    let previous = project.zoom;
    let (scroll, factor, at) = sample_frame(&ctx, 1., 0.032, egui::Modifiers::NONE, vec![]);
    assert_eq!(scroll, Vec2::ZERO);
    assert!(factor > 1.);
    zoom_pointer(
        &mut project,
        rect,
        at,
        NavPreset::Trackpad,
        scroll.y,
        factor,
    );
    assert!(project.zoom > previous);
    anchored(&project, rect, pointer, [120., 75.], 1.);

    // Plain two-finger scroll belongs to the existing pan path, not zoom.
    let fresh = egui::Context::default();
    let (scroll, factor, at) = sample_frame(
        &fresh,
        1.,
        0.,
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(pointer),
            wheel(4., egui::Modifiers::NONE),
        ],
    );
    assert_eq!(scroll.y, 4.);
    assert_eq!(factor, 1.);
    let before = (project.zoom, project.pan);
    zoom_pointer(
        &mut project,
        rect,
        at,
        NavPreset::Trackpad,
        scroll.y,
        factor,
    );
    assert_eq!((project.zoom, project.pan), before);
}

#[test]
fn cursor_zoom_real_egui_pinch_across_native_dpi_transitions() {
    let ctx = egui::Context::default();
    let (mut project, _) = fixture();
    let mut time = 0.;
    for scale in [1., 1.25, 1.5, 2., 1.] {
        let rect = Rect::from_min_size(egui::pos2(37., 19.), egui::vec2(1600., 1200.) / scale);
        // Quantize an independent screen target to physical pixels, then
        // pass logical points, as the native integration does.
        let pointer = egui::pos2(
            (137.3_f32 * scale).round() / scale,
            (129.7_f32 * scale).round() / scale,
        );
        let local = pointer - rect.min;
        let world = [
            (local.x - project.pan[0]) / project.zoom,
            (local.y - project.pan[1]) / project.zoom,
        ];
        let before = (project.zoom, project.pan);
        for pinch in [1.25, 0.8] {
            let (scroll, factor, at) = sample_frame(
                &ctx,
                scale,
                time,
                egui::Modifiers::NONE,
                vec![egui::Event::PointerMoved(pointer), egui::Event::Zoom(pinch)],
            );
            time += 0.016;
            close(ctx.pixels_per_point(), scale, 1e-6);
            assert_eq!(scroll, Vec2::ZERO);
            close(factor, pinch, 1e-6);
            assert_eq!(at, Some(pointer));
            zoom_pointer(
                &mut project,
                rect,
                at,
                NavPreset::Trackpad,
                scroll.y,
                factor,
            );
            anchored(&project, rect, pointer, world, scale);
        }
        close(project.zoom, before.0, 1e-6);
        close(project.pan[0], before.1[0], 1e-3);
        close(project.pan[1], before.1[1], 1e-3);
    }
}

#[test]
fn cursor_zoom_extreme_pan_rejects_infeasible_steps_without_anchor_jump() {
    let (initial, rect) = fixture();
    for pan in [
        [9.0e6, -9.0e6],
        [-9.0e6, 9.0e6],
        [9.9e6, 0.],
        [0., -9.9e6],
        [1.0e7, -1.0e7],
    ] {
        for start in [0.1, 0.2, 1., 2., 2.5] {
            for pointer in [
                rect.left_top(),
                rect.right_top(),
                rect.left_bottom(),
                rect.right_bottom(),
                rect.center(),
            ] {
                let mut project = initial.clone();
                project.pan = pan;
                project.zoom = start;
                let local = pointer - rect.min;
                let local = [f64::from(local.x), f64::from(local.y)];
                for delta in [500., 500., 40., -40., -500., -500., 40., 40., -40.] {
                    let before = (project.pan, project.zoom);
                    // Independent inverse/forward oracle, not to_world or zoom_about.
                    let world: [f64; 2] = std::array::from_fn(|i| {
                        (local[i] - f64::from(before.0[i])) / f64::from(before.1)
                    });
                    let requested = (before.1 * (delta * 0.002_f32).exp()).clamp(0.1, 2.5);
                    let ideal: [f64; 2] =
                        std::array::from_fn(|i| local[i] - world[i] * f64::from(requested));
                    zoom_about(&mut project, rect, pointer, delta);
                    if requested == before.1 || ideal.iter().any(|v| v.abs() > 1.0e7) {
                        assert_eq!((project.pan, project.zoom), before);
                    } else {
                        assert_eq!(project.zoom, requested);
                    }
                    // At 10 million points f32 pan has a 1-point ULP.
                    // One rounding back to f32 permits <= 0.5 point per axis.
                    for ((offset, coordinate), target) in
                        project.pan.into_iter().zip(world).zip(local)
                    {
                        let actual = f64::from(offset) + coordinate * f64::from(project.zoom);
                        assert!((actual - target).abs() <= 0.500_01);
                    }
                    assert!(project.pan.iter().all(|v| v.abs() <= 1.0e7));
                }
            }
        }
    }
}
