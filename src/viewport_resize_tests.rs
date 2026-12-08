//! Headless layout-resize regression fixtures using the live viewport show API.
//! Dimensions are egui points; this suite does not exercise the OS window or GPU.
use super::*;

struct ResizeFixture {
    ctx: egui::Context,
    view: Viewport,
    items: Vec<PreviewItem>,
}

impl ResizeFixture {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            view: Viewport {
                first_fit: false,
                show_grid: false,
                ..Viewport::default()
            },
            items: vec![PreviewItem {
                node_id: 19,
                tree: Tree::single(Value::Point([0.0, 0.0, 0.0])),
                selected: false,
            }],
        }
    }

    /// Vary the containing layout, rather than constructing a projection directly.
    fn frame(&mut self, size: [f32; 2], reserved: f32) {
        let _ = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(size[0], size[1]),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.add_space(reserved);
                    self.view.show(ui, &self.items);
                });
            },
        );
    }

    fn snapshot(&self) -> (Rect, u64) {
        let projected = self.view.projected.as_ref().expect("projection");
        (projected.rect, projected.hash)
    }
}

#[test]
fn resize_updates_bounds_and_camera_aspect_without_rebuilding_geometry() {
    let mut fixture = ResizeFixture::new();
    let mut previous: Option<(Rect, u64)> = None;
    for (size, reserved) in [
        ([1200.0, 800.0], 0.0),
        ([600.0, 800.0], 80.0),
        ([1100.0, 350.0], 20.0),
        ([160.0, 290.0], 30.0),
        ([1200.0, 800.0], 0.0),
    ] {
        fixture.frame(size, reserved);
        let (rect, hash) = fixture.snapshot();
        assert!(rect.is_positive(), "{rect:?}");
        assert!(rect.width() <= size[0] && rect.height() <= size[1]);
        assert!(rect.min.x >= 0.0 && rect.min.y >= 0.0);
        assert!(rect.max.x <= size[0] && rect.max.y <= size[1]);
        let camera = fixture.view.camera(rect);
        let center = camera.project([0.0, 0.0, 0.0]);
        assert!(center.x.is_finite() && center.y.is_finite());
        assert!(rect.contains(center), "camera target {center:?} escaped {rect:?}");
        // The camera uses the latest rectangle and equal point scaling on both axes.
        let horizontal = camera.project([1.0, 0.0, 0.0]);
        assert!(horizontal.x.is_finite() && horizontal.y.is_finite());
        let world_y = camera.project([0.0, 1.0, 0.0]);
        assert!(world_y.x.is_finite() && world_y.y.is_finite());
        if let Some((old_rect, old_hash)) = previous {
            if rect != old_rect {
                assert_ne!(hash, old_hash, "changed layout reused stale projection");
            }
        }
        previous = Some((rect, hash));
    }
    assert_eq!(fixture.view.cache_work.scene_builds, 1);
}

#[test]
fn minimize_and_restore_do_not_keep_a_stale_projection() {
    let mut fixture = ResizeFixture::new();
    fixture.frame([900.0, 700.0], 0.0);
    let (original_rect, original_hash) = fixture.snapshot();

    // A near-zero content rectangle represents the minimized / collapsed view.
    fixture.frame([1.0, 1.0], 0.0);
    assert!(fixture.view.projected.is_none(), "hidden frame must not be pickable");

    fixture.frame([360.0, 560.0], 20.0);
    let (restored_rect, restored_hash) = fixture.snapshot();
    assert!(restored_rect.is_positive());
    assert_ne!(restored_rect, original_rect);
    assert_ne!(restored_hash, original_hash);
    assert_eq!(fixture.view.cache_work.scene_builds, 1);
}

#[test]
fn continuous_resize_reprojects_on_each_layout_change() {
    let mut fixture = ResizeFixture::new();
    let mut previous: Option<(Rect, u64)> = None;
    for n in 0..48 {
        let width = 240.0 + (n * 13) as f32;
        let height = 620.0 - (n * 7) as f32;
        fixture.frame([width, height], 0.0);
        let (rect, hash) = fixture.snapshot();
        assert!(rect.is_positive());
        if let Some((old_rect, old_hash)) = previous {
            assert_ne!(rect, old_rect);
            assert_ne!(hash, old_hash);
        }
        previous = Some((rect, hash));
    }
    assert_eq!(fixture.view.cache_work.scene_builds, 1);
}
