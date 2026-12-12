//! Same projection and picking contract under full and interactive shading.
use super::*;
use std::time::Duration;

fn fixture() -> Viewport {
    let mut viewport = Viewport::default();
    // Two partially overlapping triangles with distinct owners and normals.
    for (z, id, selected) in [(0.0, 7, false), (8.0, 9, true)] {
        let p = [[-35.0, -20.0, z], [35.0, -20.0, z], [0.0, 40.0, z]];
        for v in p {
            viewport.scene.include(v);
        }
        viewport.scene.triangles.push(WorldTriangle {
            p,
            normals: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
            face: [0.0, 0.0, 1.0],
            plate: false,
            node_id: id,
            selected,
        });
    }
    viewport
}

#[test]
fn adaptive_shading_preserves_raster_owners_and_painter_hit_geometry() {
    let mut viewport = fixture();
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0));
    for raster in [true, false] {
        viewport.accurate_depth = raster;
        for orthographic in [true, false] {
            viewport.orthographic = orthographic;
            let camera = viewport.camera(rect);
            let hash = viewport.projection_hash(rect, true, 1.0);
            let full = viewport.project(camera, rect, 1.0, true, hash);
            viewport
                .frame_budget
                .observe_full(Duration::from_millis(30));
            assert!(viewport.frame_budget.update(1.0, true));
            let cheap = viewport.project(camera, rect, 1.0, true, hash);
            assert_eq!(cheap.hash, full.hash);
            assert_eq!(cheap.raster_size, full.raster_size);
            assert_eq!(cheap.raster_owners, full.raster_owners);
            assert_eq!(cheap.raster_nodes, full.raster_nodes);
            if raster {
                assert!(full.raster_owners.iter().any(|&owner| owner != 0));
                assert_ne!(
                    cheap.image.as_ref().unwrap().pixels,
                    full.image.as_ref().unwrap().pixels
                );
            } else {
                assert!(!full.triangles.is_empty());
            }
            assert_eq!(
                cheap
                    .triangles
                    .iter()
                    .map(|t| (t.p, t.node_id))
                    .collect::<Vec<_>>(),
                full.triangles
                    .iter()
                    .map(|t| (t.p, t.node_id))
                    .collect::<Vec<_>>()
            );
            // Probe actual picking on a uniform sample lattice.
            let samples = |v: &Viewport| {
                (0..30)
                    .flat_map(|y| (0..40).map(move |x| Pos2::new(x as f32 * 10., y as f32 * 10.)))
                    .map(|p| v.pick(p))
                    .collect::<Vec<_>>()
            };
            let original_pixels = full.image.as_ref().map(|image| image.pixels.clone());
            viewport.projected = Some(full);
            let expected = samples(&viewport);
            assert!(expected.iter().any(Option::is_some));
            viewport.projected = Some(cheap);
            assert_eq!(samples(&viewport), expected);
            assert!(viewport.frame_budget.update(1.16, false));
            assert!(!viewport.frame_budget.reduced());
            let restored = viewport.project(camera, rect, 1.0, true, hash);
            assert_eq!(
                restored.image.as_ref().map(|image| &image.pixels),
                original_pixels.as_ref()
            );
            viewport.projected = Some(restored);
            assert_eq!(samples(&viewport), expected);
            viewport.projected = None;
        }
    }
}

#[test]
fn interactive_preview_restores_without_new_geometry_or_input() {
    let mut viewport = fixture();
    viewport.first_fit = false;
    viewport
        .frame_budget
        .observe_full(Duration::from_millis(30));
    viewport.auto_rotate = true;
    let context = egui::Context::default();
    let frame = |viewport: &mut Viewport, time, pending| {
        let _ = context.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400., 300.))),
                time: Some(time),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let items = if pending { None } else { Some(&[][..]) };
                    viewport.show_snapshot(ui, items, true, false);
                });
            },
        );
    };
    frame(&mut viewport, 1.0, false);
    assert!(viewport.frame_budget.reduced());
    assert!(viewport.projected.as_ref().unwrap().reduced_shading);
    let generation = viewport.generation;
    viewport.auto_rotate = false;
    frame(&mut viewport, 1.05, true);
    assert!(viewport.frame_budget.reduced());
    frame(&mut viewport, 1.1, false);
    assert!(viewport.frame_budget.reduced());
    assert!(viewport.frame_budget.recovery_delay(1.1, false).is_some());
    frame(&mut viewport, 1.25, false);
    assert!(!viewport.frame_budget.reduced());
    assert!(!viewport.projected.as_ref().unwrap().reduced_shading);
    assert_eq!(viewport.generation, generation);
}

#[test]
#[ignore = "manual release CPU projection timing; not native GPU frame time"]
fn benchmark_adaptive_shading_projection() {
    let mut viewport = fixture();
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.));
    // Many small visible triangles; no dependency on an external geometry file.
    viewport.scene.triangles.clear();
    for i in 0..20_000 {
        let x = f64::from(i % 200) * 0.4 - 40.0;
        let y = f64::from(i / 200) * 0.8 - 40.0;
        viewport.scene.triangles.push(WorldTriangle {
            p: [[x, y, 0.0], [x + 0.4, y, 0.0], [x, y + 0.8, 0.0]],
            normals: [[0.0, 0.0, 1.0]; 3],
            face: [0.0, 0.0, 1.0],
            plate: false,
            node_id: 7,
            selected: false,
        });
    }
    let mut full = Vec::new();
    let mut reduced = Vec::new();
    for frame in 0..240 {
        viewport.yaw = -1.0 + f64::from(frame / 2) * 0.004;
        viewport.frame_budget = frame_budget::FrameBudget::default();
        if frame % 2 == 1 {
            viewport
                .frame_budget
                .observe_full(Duration::from_millis(30));
            viewport.frame_budget.update(0.0, true);
        }
        let camera = viewport.camera(rect);
        let hash = viewport.projection_hash(rect, true, 1.0);
        let start = std::time::Instant::now();
        std::hint::black_box(viewport.project(camera, rect, 1.0, true, hash));
        let ms = start.elapsed().as_secs_f64() * 1_000.0;
        if frame >= 20 {
            if viewport.frame_budget.reduced() {
                reduced.push(ms);
            } else {
                full.push(ms);
            }
        }
    }
    for (label, samples) in [("full", &mut full), ("reduced", &mut reduced)] {
        samples.sort_unstable_by(f64::total_cmp);
        let q = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1];
        println!(
            "preview {label} triangles=20000 samples={} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3}",
            samples.len(),
            q(50),
            q(95),
            q(99)
        );
    }
}

#[test]
fn interactive_budget_keeps_an_unchanged_full_projection() {
    let mut viewport = fixture();
    viewport.first_fit = false;
    let context = egui::Context::default();
    let frame = |viewport: &mut Viewport, time, pending| {
        let _ = context.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400., 300.))),
                time: Some(time),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let items = if pending { None } else { Some(&[][..]) };
                    viewport.show_snapshot(ui, items, true, false);
                });
            },
        );
    };
    frame(&mut viewport, 1.0, false);
    assert!(!viewport.projected.as_ref().unwrap().reduced_shading);
    viewport
        .frame_budget
        .observe_full(Duration::from_millis(30));
    frame(&mut viewport, 1.05, true);
    assert!(viewport.frame_budget.reduced());
    assert!(!viewport.projected.as_ref().unwrap().reduced_shading);
}
