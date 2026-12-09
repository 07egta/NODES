//! Independent, headless CPU measurements through the existing Viewport::show_shared.
//! No hardware context, GPU upload, swap/present, or evaluator timing is measured.

use super::*;
use std::time::Instant;

const SCREEN: [f32; 2] = [800.0, 600.0];
const WARMUP: usize = 3;
const SAMPLES: usize = 21;

// Tile the same 100 x 100 mm patch at fixed total resolution. Each tile is
// a distinct mesh and PreviewItem, not a new independent CAD object model.
fn patch(side: u32, tiles: u32) -> Arc<Vec<PreviewItem>> {
    assert!(tiles > 0 && side >= tiles && side.is_multiple_of(tiles));
    let n = side / tiles;
    let mut items = Vec::with_capacity((tiles * tiles) as usize);
    for ty in 0..tiles {
        for tx in 0..tiles {
            let mut vertices = Vec::new();
            let mut triangles = Vec::new();
            for y in 0..=n {
                for x in 0..=n {
                    let px = 100.0 * f64::from(tx * n + x) / f64::from(side) - 50.0;
                    let py = 100.0 * f64::from(ty * n + y) / f64::from(side) - 50.0;
                    vertices.push([px, py, 0.0]);
                }
            }
            for y in 0..n {
                for x in 0..n {
                    let a = y * (n + 1) + x;
                    let b = a + 1;
                    let c = a + n + 1;
                    let d = c + 1;
                    triangles.extend([[a, b, d], [a, d, c]]);
                }
            }
            items.push(PreviewItem {
                node_id: u64::from(ty * tiles + tx + 1),
                tree: Tree::single(Value::Mesh(Arc::new(Mesh {
                    vertices,
                    triangles,
                }))),
                selected: false,
            });
        }
    }
    Arc::new(items)
}

fn viewport() -> Viewport {
    Viewport {
        first_fit: false,
        yaw: -FRAC_PI_2,
        pitch: 1.1,
        target: [0.0; 3],
        span: 180.0,
        show_grid: false,
        ..Viewport::default()
    }
}

fn context() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.set_pixels_per_point(1.0);
    ctx.set_visuals(egui::Visuals::dark());
    // Prime the context before timing initial scene adoption.
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(SCREEN[0], SCREEN[1]),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label("viewport benchmark");
            });
        },
    );
    ctx
}

#[derive(serde::Serialize)]
struct Sample {
    update_ms: f64,
    tessellate_ms: f64,
    cpu_frame_ms: f64,
    raster_submitted_triangles: usize,
    raster_size: [usize; 2],
    projection_hash: u64,
}

fn frame(ctx: &egui::Context, view: &mut Viewport, items: &Arc<Vec<PreviewItem>>) -> Sample {
    let start = Instant::now();
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(SCREEN[0], SCREEN[1]),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = view.show_shared(ui, items);
            });
        },
    );
    let update_end = Instant::now();
    let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
    std::hint::black_box(&primitives);
    let end = Instant::now();
    let projection = view.projected.as_ref().expect("viewport projected");
    assert!(projection.raster);
    Sample {
        update_ms: (update_end - start).as_secs_f64() * 1000.0,
        tessellate_ms: (end - update_end).as_secs_f64() * 1000.0,
        cpu_frame_ms: (end - start).as_secs_f64() * 1000.0,
        raster_submitted_triangles: projection.raster_nodes.len(),
        raster_size: projection.raster_size,
        projection_hash: projection.hash,
    }
}

fn summary(samples: &[Sample]) -> serde_json::Value {
    let mut ordered: Vec<_> = samples.iter().map(|s| s.cpu_frame_ms).collect();
    ordered.sort_by(f64::total_cmp);
    let p95 = (ordered.len() * 95).div_ceil(100) - 1;
    serde_json::json!({
        "samples": ordered.len(),
        "p50_cpu_ms": ordered[ordered.len() / 2],
        "p95_cpu_ms": ordered[p95],
        "max_cpu_ms": ordered[ordered.len() - 1],
        "over_60hz_cpu_budget": ordered.iter().filter(|&&v| v > 1000.0 / 60.0).count(),
        "over_30hz_cpu_budget": ordered.iter().filter(|&&v| v > 1000.0 / 30.0).count(),
        "raw": samples,
    })
}

fn measure(series: &str, side: u32, tiles: u32, samples: usize) -> serde_json::Value {
    let items = patch(side, tiles);
    let ctx = context();
    let mut view = viewport();
    let source_triangles = (2 * side * side) as usize;
    let first = frame(&ctx, &mut view, &items);
    let retained = view.scene.triangles.len();
    let ids: BTreeSet<_> = view.scene.triangles.iter().map(|t| t.node_id).collect();
    let generation = view.generation;
    assert_eq!(view.scene.invalid, 0);
    assert!(retained > 0 && retained <= source_triangles && retained <= MAX_TRIANGLES);
    if source_triangles <= MAX_TRIANGLES {
        assert_eq!(retained, source_triangles);
        assert_eq!(ids.len(), items.len());
    }
    assert!(first.raster_submitted_triangles > 0);
    assert!(first.raster_submitted_triangles <= retained);
    assert!(view.test_pick_point().is_some(), "must render visible pixels");
    for _ in 0..WARMUP {
        let _ = frame(&ctx, &mut view, &items);
    }
    let hash = view.projected.as_ref().unwrap().hash;
    let mut idle = Vec::with_capacity(samples);
    for _ in 0..samples {
        let sample = frame(&ctx, &mut view, &items);
        assert_eq!(sample.projection_hash, hash, "idle must reuse projection");
        idle.push(sample);
    }
    // Same geometry and Arc; only camera yaw changes. Repeated frames must
    // invalidate projection without rebuilding the scene.
    for _ in 0..WARMUP {
        view.yaw += 0.005;
        let _ = frame(&ctx, &mut view, &items);
    }
    let mut previous = view.projected.as_ref().unwrap().hash;
    let mut orbit = Vec::with_capacity(samples);
    for _ in 0..samples {
        view.yaw += 0.005;
        let sample = frame(&ctx, &mut view, &items);
        assert_ne!(sample.projection_hash, previous, "orbit must reproject");
        assert_eq!(sample.raster_size, first.raster_size);
        assert!(sample.raster_submitted_triangles > 0);
        assert!(sample.raster_submitted_triangles <= retained);
        previous = sample.projection_hash;
        orbit.push(sample);
    }
    assert_eq!(view.generation, generation);
    assert_eq!(view.test_cache_state().work.scene_builds, 1);
    serde_json::json!({
        "series": series,
        "side": side,
        "tiles_per_axis": tiles,
        "preview_objects": items.len(),
        "retained_preview_objects": ids.len(),
        "source_triangles": source_triangles,
        "retained_triangles": retained,
        "scene_reduced": view.scene.reduced,
        "scene_builds": view.test_cache_state().work.scene_builds,
        "screen_points": SCREEN,
        "pixels_per_point": 1.0,
        "warmup_per_phase": WARMUP,
        "initial_scene_frame": first,
        "idle": summary(&idle),
        "orbit": summary(&orbit),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "debug_assertions": cfg!(debug_assertions),
        "mode": "CPU software depth, headless egui; no GPU/present",
    })
}

#[test]
fn viewport_frame_scaling_fixture_smoke() {
    let single = measure("smoke", 16, 1, 3);
    let tiled = measure("smoke", 16, 4, 3);
    assert_eq!(single["retained_triangles"], 512);
    assert_eq!(tiled["retained_triangles"], 512);
    assert_eq!(single["retained_preview_objects"], 1);
    assert_eq!(tiled["retained_preview_objects"], 16);
    println!("VIEWPORT_FRAME_SCALING {}", single);
    println!("VIEWPORT_FRAME_SCALING {}", tiled);
}

/// cargo test --release --locked --bin NODES benchmark_viewport_frame_scaling -- --ignored --nocapture --test-threads=1
#[test]
#[ignore = "manual performance measurements; not a timing gate"]
fn benchmark_viewport_frame_scaling() {
    for side in [16, 64, 128, 224, 256, 316, 320] {
        println!(
            "VIEWPORT_FRAME_SCALING {}",
            measure("triangle_count", side, 1, SAMPLES)
        );
    }
    for tiles in [1, 4, 16, 32] {
        println!(
            "VIEWPORT_FRAME_SCALING {}",
            measure("preview_object_count", 128, tiles, SAMPLES)
        );
    }
}
