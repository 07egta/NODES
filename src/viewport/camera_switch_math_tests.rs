//! Analytic camera-switch regressions; no GPU, scene traversal or picking.

use super::{V3, Viewport, add, cross, dot, mul};
use eframe::egui::{self, Pos2, Rect, Shape, Vec2};

fn close3(actual: V3, expected: V3) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 1.0e-12, "{actual:?} != {expected:?}");
    }
}

fn close2(actual: Pos2, expected: Pos2) {
    assert!(
        actual.distance(expected) < 0.002,
        "{actual:?} != {expected:?}"
    );
}

// Independent, analytic world-to-view axes, rather than reusing yaw/pitch.
fn presets() -> [(&'static str, V3, V3, V3); 4] {
    let a = 1.0 / 2.0_f64.sqrt();
    let b = 1.0 / 6.0_f64.sqrt();
    let c = 1.0 / 3.0_f64.sqrt();
    [
        (
            "front",
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, -1.0, 0.0],
        ),
        (
            "right",
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
        ),
        (
            "top",
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ),
        ("iso", [a, a, 0.0], [-b, b, 2.0 * b], [c, -c, c]),
    ]
}

#[test]
fn preset_axes_and_isometric_foreshortening_are_exact() {
    let mut view = Viewport::default();
    for (name, right, up, eye) in presets() {
        view.auto_rotate = true;
        view.set_view(name);
        let (r, u, e) = view.basis();
        close3(r, right);
        close3(u, up);
        close3(e, eye);
        close3(cross(r, u), e);
        assert!(!view.auto_rotate);
    }
    let (r, u, _) = view.basis();
    // Unit X, Y, Z segments have equal projected length in true isometry.
    for axis in 0..3 {
        let length_squared = r[axis] * r[axis] + u[axis] * u[axis];
        assert!((length_squared - 2.0 / 3.0).abs() < 1.0e-12);
    }
}

#[test]
fn preset_switches_keep_pivot_and_focal_plane_scale() {
    for span in [1.0e-6, 140.0, 1.0e9] {
        let pivot = mul([0.27, -0.39, 0.63], span);
        for size in [Vec2::new(900.0, 300.0), Vec2::new(300.0, 900.0)] {
            let rect = Rect::from_min_size(Pos2::new(31.0, 47.0), size);
            let center = rect.center() + Vec2::new(0.0, 6.0);
            let offset = size.x.min(size.y) * 0.125;
            for orthographic in [true, false] {
                let mut view = Viewport {
                    span,
                    target: pivot,
                    orthographic,
                    ..Default::default()
                };
                // Revisit all presets without accumulating target or scale drift.
                for (name, right, up, _) in presets().into_iter().cycle().take(12) {
                    view.set_view(name);
                    let camera = view.camera(rect);
                    assert_eq!(view.target, pivot);
                    assert_eq!(view.span, span);
                    assert_eq!(view.orthographic, orthographic);
                    close2(camera.project(pivot), center);
                    close2(
                        camera.project(add(pivot, mul(right, span * 0.125))),
                        center + Vec2::new(offset, 0.0),
                    );
                    close2(
                        camera.project(add(pivot, mul(up, span * 0.125))),
                        center - Vec2::new(0.0, offset),
                    );
                }
            }
        }
    }
}

fn controls_frame(
    ctx: &egui::Context,
    view: &mut Viewport,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0))),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| view.controls(ui));
        },
    )
}

fn find_projection_label(shape: &Shape) -> Option<Pos2> {
    match shape {
        Shape::Text(t) if t.galley.text() == "正投影" => Some(t.pos + t.galley.size() * 0.5),
        Shape::Vec(shapes) => shapes.iter().find_map(find_projection_label),
        _ => None,
    }
}

fn toggle_projection(ctx: &egui::Context, view: &mut Viewport) {
    let output = controls_frame(ctx, view, vec![]);
    let pos = output
        .shapes
        .iter()
        .find_map(|shape| find_projection_label(&shape.shape))
        .expect("projection checkbox must be visible");
    controls_frame(ctx, view, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        controls_frame(
            ctx,
            view,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
}

#[test]
fn toolbar_projection_round_trip_keeps_focal_plane_size() {
    let ctx = egui::Context::default();
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 400.0));
    let mut view = Viewport {
        target: [23.0, -17.0, 51.0],
        span: 80.0,
        ..Default::default()
    };
    view.set_view("front");
    let pivot = view.target;
    let left = add(pivot, [-10.0, 0.0, 0.0]);
    let right = add(pivot, [10.0, 0.0, 0.0]);
    // Front looks from -Y; this segment is 40 mm closer to the eye.
    let near_left = add(left, [0.0, -40.0, 0.0]);
    let near_right = add(right, [0.0, -40.0, 0.0]);
    let expected_center = rect.center() + Vec2::new(0.0, 6.0);
    for expected_ortho in [true, false, true, false, true] {
        if view.orthographic != expected_ortho {
            toggle_projection(&ctx, &mut view);
        }
        assert_eq!(view.orthographic, expected_ortho);
        assert_eq!(view.target, pivot);
        assert_eq!(view.span, 80.0);
        let camera = view.camera(rect);
        close2(camera.project(pivot), expected_center);
        close2(camera.project(left), expected_center - Vec2::new(50.0, 0.0));
        close2(camera.project(right), expected_center + Vec2::new(50.0, 0.0));
        let near_width = camera
            .project(near_left)
            .distance(camera.project(near_right));
        let expected_width = if expected_ortho { 100.0 } else { 400.0 / 3.0 };
        assert!((near_width - expected_width).abs() < 0.002);
        assert!((dot(camera.eye, [0.0, -1.0, 0.0]) - 1.0).abs() < 1.0e-12);
    }
}
