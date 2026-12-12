//! Independent legacy display-spacing oracle; no UI or geometry changes.

use super::*;

fn camera(scale: f64) -> Camera {
    Camera {
        right: [1.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        eye: [0.0, 0.0, 1.0],
        target: [3.0, -2.0, 8.0],
        scale,
        center: Pos2::new(320.0, 240.0),
        perspective: false,
        distance: 100.0,
    }
}

fn display(view: &Viewport, camera: Camera, dark: bool) -> Projection {
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0));
    view.project(camera, rect, 1.0, dark, 0)
}

fn line(shape: &Shape) -> [Pos2; 2] {
    match shape {
        Shape::LineSegment { points, .. } => *points,
        _ => panic!("expected a grid line"),
    }
}

#[test]
fn legacy_world_grid_adapts_spacing_and_keeps_world_axes_at_origin() {
    // Explicit expected 1/2/5/10/100 mm intervals, not the renderer's formula.
    for (span, step) in [
        (19.5, 1.0),
        (39.0, 2.0),
        (91.0, 5.0),
        (195.0, 10.0),
        (1950.0, 100.0),
    ] {
        for dark in [false, true] {
            let mut view = Viewport {
                span,
                accurate_depth: false,
                ..Viewport::default()
            };
            let camera = camera(2.0);
            let on = display(&view, camera, dark);
            assert_eq!(on.under.len(), 108);
            let vertical = line(&on.under[0]);
            let next_vertical = line(&on.under[2]);
            let horizontal = line(&on.under[1]);
            let next_horizontal = line(&on.under[3]);
            assert_eq!(vertical[0].x, vertical[1].x);
            assert_eq!(horizontal[0].y, horizontal[1].y);
            assert_eq!(next_vertical[0].x - vertical[0].x, step * 2.0);
            assert_eq!(horizontal[0].y - next_horizontal[0].y, step * 2.0);

            let origin = camera.project([0.0; 3]);
            for p in line(&on.under[106]) {
                assert_eq!(p.y, origin.y);
            }
            for p in line(&on.under[107]) {
                assert_eq!(p.x, origin.x);
            }
            view.show_grid = false;
            assert!(display(&view, camera, dark).under.is_empty());
        }
    }
}

#[test]
fn legacy_custom_bed_grid_keeps_ten_mm_spacing_under_zoom() {
    for (span, scale) in [(40.0, 2.0), (400.0, 0.5)] {
        for dark in [false, true] {
            let mut view = Viewport {
                span,
                accurate_depth: false,
                printer: Printer::Custom,
                custom_bed: [35.0, 25.0, 50.0],
                ..Viewport::default()
            };
            let camera = camera(scale);
            let on = display(&view, camera, dark);
            // 35 x 25 mm: four vertical and three horizontal ruling lines,
            // in addition to the floor fill and four outline segments.
            assert_eq!(on.under.len(), 12);
            for (i, shape) in on.under[1..=4].iter().enumerate() {
                let x = -17.5 + i as f64 * 10.0;
                assert_eq!(
                    line(shape),
                    [
                        camera.project([x, -12.5, 0.0]),
                        camera.project([x, 12.5, 0.0]),
                    ]
                );
            }
            for (i, shape) in on.under[5..=7].iter().enumerate() {
                let y = -12.5 + i as f64 * 10.0;
                assert_eq!(
                    line(shape),
                    [
                        camera.project([-17.5, y, 0.0]),
                        camera.project([17.5, y, 0.0]),
                    ]
                );
            }

            view.show_grid = false;
            let off = display(&view, camera, dark);
            assert_eq!(off.under.len(), 5);
            assert_eq!(on.over.len(), 8);
            assert_eq!(off.over.len(), 8);
            for (a, b) in on.under[8..].iter().zip(&off.under[1..]) {
                assert_eq!(line(a), line(b));
            }
            for (a, b) in on.over.iter().zip(&off.over) {
                assert_eq!(line(a), line(b));
            }
        }
    }
}
