use super::Viewport;
use eframe::egui::{Pos2, Rect, Vec2};

fn test_rect() -> Rect {
    Rect::from_min_size(Pos2::new(17.0, 29.0), Vec2::new(960.0, 540.0))
}

#[test]
fn camera_state_round_trip_preserves_position_target_projection_and_zoom() {
    for preset in ["front", "top", "right", "iso"] {
        for orthographic in [true, false] {
            let mut source = Viewport::default();
            source.set_view(preset);
            source.orthographic = orthographic;
            source.zoom_by(test_rect(), 1.75, None);
            source.pan_by_screen(test_rect(), Vec2::new(37.0, -19.0));
            let saved = source.camera_state();
            saved.validate().unwrap();

            let mut restored = Viewport::default();
            restored.auto_rotate = true;
            restored.restore_camera_state(saved).unwrap();
            assert_eq!(restored.camera_state(), saved);
            assert!(!restored.auto_rotate);
            assert_eq!(restored.camera(test_rect()).target, saved.target);
            assert_eq!(restored.camera(test_rect()).perspective, !orthographic);

            restored.set_view("front");
            assert_ne!(restored.camera_state(), saved);
            restored.restore_camera_state(saved).unwrap();
            assert_eq!(restored.camera_state(), saved);
        }
    }
}

#[test]
fn invalid_camera_state_is_rejected_without_partial_mutation() {
    let mut viewport = Viewport::default();
    let before = viewport.camera_state();

    let mut invalid_position = before;
    invalid_position.position[0] += 1.0;
    assert!(viewport.restore_camera_state(invalid_position).is_err());
    assert_eq!(viewport.camera_state(), before);

    let mut invalid_zoom = before;
    invalid_zoom.zoom = f64::NAN;
    assert!(viewport.restore_camera_state(invalid_zoom).is_err());
    assert_eq!(viewport.camera_state(), before);

    let mut invalid_projection_position = before;
    invalid_projection_position.target[1] = f64::INFINITY;
    assert!(viewport.restore_camera_state(invalid_projection_position).is_err());
    assert_eq!(viewport.camera_state(), before);
}

#[test]
fn named_view_restore_coexists_with_builtin_direction_presets() {
    let mut viewport = Viewport::default();
    let saved = viewport.camera_state();
    for (name, expected_eye) in [
        ("front", [0.0, -1.0, 0.0]),
        ("right", [1.0, 0.0, 0.0]),
        ("top", [0.0, 0.0, 1.0]),
    ] {
        viewport.set_view(name);
        let (_, _, eye) = viewport.basis();
        for axis in 0..3 {
            assert!((eye[axis] - expected_eye[axis]).abs() < 1.0e-12);
        }
        viewport.restore_camera_state(saved).unwrap();
        assert_eq!(viewport.camera_state(), saved);
    }
}
