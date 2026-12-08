//! Continuous-motion and snapshot regressions for the sample-exact projection LOD.
use super::*;

const TARGET: u64 = 42;

fn face(p: [V3; 3], node_id: u64) -> WorldTriangle {
    WorldTriangle {
        p,
        normals: [[0.0, 0.0, 1.0]; 3],
        face: [0.0, 0.0, 1.0],
        plate: false,
        node_id,
        selected: false,
    }
}

fn target_vertices(offset: f64) -> [V3; 3] {
    [
        [offset + 0.12, -0.12, 0.0],
        [offset + 1.02, -0.12, 0.0],
        [offset + 0.12, -1.02, 0.0],
    ]
}

fn owners(projection: &Projection) -> Vec<Option<u64>> {
    projection
        .raster_owners
        .iter()
        .map(|index| {
            index
                .checked_sub(1)
                .and_then(|i| projection.raster_nodes.get(i as usize))
                .copied()
        })
        .collect()
}

fn assert_same_pixels(candidate: &Projection, full: &Projection) {
    assert_eq!(candidate.raster_size, full.raster_size);
    assert_eq!(
        candidate.image.as_ref().map(|im| &im.pixels),
        full.image.as_ref().map(|im| &im.pixels)
    );
    assert_eq!(owners(candidate), owners(full));
}

#[test]
fn zoom_boundary_never_drops_a_covered_small_node() {
    let mut view = Viewport {
        show_grid: false,
        ..Viewport::default()
    };
    let far = [
        [5000.0, 0.0, 0.0],
        [5001.0, 0.0, 0.0],
        [5000.0, 1.0, 0.0],
    ];
    view.scene.triangles = (0..LOD_MIN_TRIANGLES + 1)
        .map(|_| face(far, 1))
        .collect();
    // The old every-fourth rule omitted this entire node below 1 logical pixel.
    let index = view.scene.triangles.len();
    assert_ne!(index % 4, 0);
    view.scene.triangles.push(face(target_vertices(0.0), TARGET));
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(128.0));

    for perspective in [false, true] {
        for dpi in [1.0, 1.25] {
            let mut old_would_skip = 0;
            let mut old_would_keep = 0;
            for (step, zoom) in [1.06, 1.16, 1.08, 1.14, 1.10, 1.12, 1.06, 1.16]
                .into_iter()
                .enumerate()
            {
                let camera = Camera {
                    right: [1.0, 0.0, 0.0],
                    up: [0.0, 1.0, 0.0],
                    eye: [0.0, 0.0, 1.0],
                    target: [if step % 2 == 0 { 0.02 } else { -0.02 }, 0.0, 0.0],
                    scale: zoom,
                    center: rect.center(),
                    perspective,
                    distance: 100.0,
                };
                let projected = target_vertices(0.0).map(|p| camera.project(p));
                let bounds = Rect::from_points(&projected);
                if bounds.width() < 1.0 && bounds.height() < 1.0 {
                    old_would_skip += 1;
                } else {
                    old_would_keep += 1;
                }
                let full = view.project_with_lod(camera, rect, dpi, true, 0, false);
                let candidate = view.project(camera, rect, dpi, true, 0);
                assert_same_pixels(&candidate, &full);
                assert!(
                    owners(&candidate).contains(&Some(TARGET)),
                    "visible isolated node disappeared at step {step}, zoom {zoom}"
                );
            }
            assert!(old_would_skip > 0 && old_would_keep > 0);
        }
    }
}

fn dense_mesh() -> Arc<Mesh> {
    // 101,250 valid triangles, outside the small test viewport. Indexed grid
    // keeps vertex adjacency bounded and avoids stressing mesh simplification.
    let side = 225u32;
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for y in 0..=side {
        for x in 0..=side {
            vertices.push([5000.0 + f64::from(x), f64::from(y), 0.0]);
        }
    }
    for y in 0..side {
        for x in 0..side {
            let a = y * (side + 1) + x;
            let b = a + side + 1;
            triangles.extend([[a, a + 1, b], [a + 1, b + 1, b]]);
        }
    }
    Arc::new(Mesh {
        vertices,
        triangles,
    })
}

fn snapshot(dense: &Arc<Mesh>, offset: f64, selected: bool) -> Arc<Vec<PreviewItem>> {
    Arc::new(vec![
        PreviewItem {
            node_id: 1,
            tree: Tree::single(Value::Mesh(Arc::clone(dense))),
            selected: false,
        },
        PreviewItem {
            node_id: TARGET,
            tree: Tree::single(Value::Mesh(Arc::new(Mesh {
                vertices: target_vertices(offset).to_vec(),
                triangles: vec![[0, 1, 2]],
            }))),
            selected,
        },
    ])
}

#[derive(Debug, PartialEq, Eq)]
struct FrameState {
    hash: u64,
    owners: Vec<Option<u64>>,
    uploaded: bool,
}

fn frame(
    ctx: &egui::Context,
    view: &mut Viewport,
    items: Option<&Arc<Vec<PreviewItem>>>,
) -> FrameState {
    let mut state = None;
    let mut reference_image = None;
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(144.0))),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if let Some(items) = items {
                    view.show_shared(ui, items);
                } else {
                    view.show_previous(ui);
                }
                let cached = view.projected.as_ref().expect("projection after frame");
                let rect = cached.rect;
                let camera = view.camera(rect);
                let dark = ui.visuals().dark_mode;
                let scale = raster_scale(rect, ctx.pixels_per_point());
                let hash = view.projection_hash(rect, dark, scale);
                assert_eq!(cached.hash, hash);
                let full = view.project_with_lod(camera, rect, scale, dark, hash, false);
                let candidate = view.project(camera, rect, scale, dark, hash);
                assert_same_pixels(&candidate, &full);
                let resolved = owners(cached);
                assert_eq!(resolved, owners(&full));
                reference_image = full.image;
                state = Some(FrameState {
                    hash,
                    owners: resolved,
                    uploaded: false,
                });
            });
        },
    );
    let texture_id = view.texture.as_ref().expect("depth texture").id();
    let mut state = state.expect("headless viewport frame");
    let upload = output
        .textures_delta
        .set
        .iter()
        .rev()
        .find(|(id, _)| *id == texture_id);
    if let Some((_, delta)) = upload {
        // Compare the actual uploaded image, not just a second projection.
        let egui::ImageData::Color(image) = &delta.image;
        let reference = reference_image.as_ref().expect("full reference image");
        assert_eq!(image.size, reference.size);
        assert_eq!(image.pixels, reference.pixels);
    }
    state.uploaded = upload.is_some();
    state
}

#[test]
fn camera_replay_keeps_previous_then_adopts_edit_and_reuses_idle_projection() {
    let ctx = egui::Context::default();
    let mut view = Viewport {
        first_fit: false,
        show_grid: false,
        span: 116.0,
        ..Viewport::default()
    };
    view.set_view("top");
    let dense = dense_mesh();
    let original = snapshot(&dense, 0.0, false);
    let edited = snapshot(&dense, 2.0, true);
    let initial = frame(&ctx, &mut view, Some(&original));
    assert!(initial.uploaded);
    assert!(view.scene.triangles.len() > LOD_MIN_TRIANGLES);
    assert!(initial.owners.contains(&Some(TARGET)));
    let generation = view.generation;
    let rect = view.projected.as_ref().unwrap().rect;
    for zoom in [1.07, 1.15, 1.09, 1.13, 1.07, 1.10] {
        let factor = zoom / view.camera(rect).scale;
        view.zoom_by(rect, factor, None);
        let moving = frame(&ctx, &mut view, Some(&original));
        assert!(moving.owners.contains(&Some(TARGET)));
        assert_eq!(view.generation, generation);
    }

    // No completed evaluation yet: the old snapshot must still be drawable.
    let pending = frame(&ctx, &mut view, None);
    assert!(pending.owners.contains(&Some(TARGET)));
    assert_eq!(view.generation, generation);

    // Completed geometry moves the same node by two world units and selects it.
    let adopted = frame(&ctx, &mut view, Some(&edited));
    assert_ne!(view.generation, generation);
    assert_ne!(adopted.hash, pending.hash);
    assert_ne!(adopted.owners, pending.owners);
    assert!(adopted.owners.contains(&Some(TARGET)));
    assert!(adopted.uploaded);

    // No camera or scene change: no replacement texture is necessary. The
    // stopped frame is still full retained-scene quality by the reference above.
    let stopped = frame(&ctx, &mut view, Some(&edited));
    assert_eq!(stopped.hash, adopted.hash);
    assert_eq!(stopped.owners, adopted.owners);
    assert!(!stopped.uploaded);

    // Painter modes must never discard the small node just for being subpixel.
    let camera = view.camera(rect);
    for (wireframe, accurate_depth) in [(true, true), (false, false)] {
        view.wireframe = wireframe;
        view.accurate_depth = accurate_depth;
        let projection = view.project(camera, rect, 1.0, true, 0);
        assert!(projection.triangles.iter().any(|t| t.node_id == TARGET));
    }
}
