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
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::from(SCREEN))),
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
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::from(SCREEN))),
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
    assert!(
        view.test_pick_point().is_some(),
        "must render visible pixels"
    );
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

/// cargo test --release --locked --bin NODES3D benchmark_viewport_frame_scaling -- --ignored --nocapture --test-threads=1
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

// Compare a no-op fit with the former unconditional projection invalidation
// on the same retained geometry and camera. Texture delta counts prove cache
// behaviour; egui texture bookkeeping is not a measured GPU transfer.
fn repeated_fit_fixture(side: u32, rounds: usize) -> serde_json::Value {
    let items = patch(side, 1);
    let ctx = context();
    let mut view = viewport();
    let _ = frame(&ctx, &mut view, &items);
    view.fit_previous();
    let _ = frame(&ctx, &mut view, &items);
    let hash = view.projected.as_ref().unwrap().hash;
    let generation = view.generation;
    let mut forced_ms = Vec::with_capacity(rounds);
    let mut cached_ms = Vec::with_capacity(rounds);
    for round in 0..rounds {
        let forced_first = round.is_multiple_of(2);
        for force in [forced_first, !forced_first] {
            let start = Instant::now();
            view.fit_previous();
            if force {
                view.projected = None;
            } else {
                assert_eq!(view.projected.as_ref().map(|p| p.hash), Some(hash));
            }
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::from(SCREEN))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = view.show_shared(ui, &items);
                    });
                },
            );
            let texture_id = view.texture.as_ref().unwrap().id();
            let updates = output
                .textures_delta
                .set
                .iter()
                .filter(|(id, _)| *id == texture_id)
                .count();
            let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
            std::hint::black_box(&primitives);
            let elapsed = start.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(updates, usize::from(force), "viewport texture updates");
            assert_eq!(view.projected.as_ref().unwrap().hash, hash);
            assert_eq!(view.generation, generation);
            if force {
                forced_ms.push(elapsed);
            } else {
                cached_ms.push(elapsed);
            }
        }
    }
    assert_eq!(view.test_cache_state().work.scene_builds, 1);
    let summarize = |samples: &[f64]| {
        let mut sorted = samples.to_vec();
        sorted.sort_by(f64::total_cmp);
        serde_json::json!({
            "p50_cpu_ms": sorted[sorted.len() / 2],
            "p95_cpu_ms": sorted[(sorted.len() * 95).div_ceil(100) - 1],
            "raw_cpu_ms": samples,
        })
    };
    serde_json::json!({
        "source_triangles": 2 * side * side,
        "retained_triangles": view.scene.triangles.len(),
        "raster_size": view.projected.as_ref().unwrap().raster_size,
        "forced_texture_updates": rounds,
        "cached_texture_updates": 0,
        "forced_invalidation": summarize(&forced_ms),
        "cached_fit": summarize(&cached_ms),
        "mode": "paired headless CPU; no GPU, presentation or process memory measurement",
    })
}

#[test]
fn repeated_fit_reuses_projection_and_texture() {
    let result = repeated_fit_fixture(16, 2);
    assert_eq!(result["source_triangles"], 512);
    assert_eq!(result["forced_texture_updates"], 2);
    assert_eq!(result["cached_texture_updates"], 0);
}

#[test]
#[ignore = "manual performance measurements; not a timing gate"]
fn benchmark_repeated_fit_cache() {
    for side in [64, 128, 316] {
        println!(
            "VIEWPORT_REPEATED_FIT {}",
            repeated_fit_fixture(side, SAMPLES)
        );
    }
}

/// Generate public, synthetic .morph + OBJ files for native Windows capture.
/// An explicitly named, nonexistent directory is mandatory. No existing files
/// are replaced; the generated project is tied to its absolute OBJ paths.
#[test]
#[ignore = "manual native benchmark fixture export"]
fn export_viewport_scaling_native_fixtures() {
    use nodes::engine::Evaluator;
    use nodes::model::{Graph, NodeKind};
    use std::io::{BufWriter, Write};

    let destination = std::path::PathBuf::from(
        std::env::var_os("NODES_VIEWPORT_FIXTURE_DIR").expect("set new fixture directory"),
    );
    std::fs::create_dir(&destination).expect("fixture directory must be new");
    let destination = destination.canonicalize().unwrap();

    for (series, side, tiles) in [
        ("triangles", 16, 1),
        ("triangles", 64, 1),
        ("triangles", 128, 1),
        ("triangles", 224, 1),
        ("triangles", 256, 1),
        ("triangles", 316, 1),
        ("triangles", 320, 1),
        ("objects", 128, 4),
        ("objects", 128, 16),
        ("objects", 128, 32),
    ] {
        let stem = format!("{series}-{side}-{tiles}");
        let dir = destination.join(&stem);
        std::fs::create_dir(&dir).unwrap();
        let mut graph = Graph::default();
        let mut output_ids = Vec::new();
        let items = patch(side, tiles);
        for (index, item) in items.iter().enumerate() {
            let value = item.tree.branches.values().flatten().next().unwrap();
            let Value::Mesh(mesh) = value else {
                panic!("patch must contain a mesh");
            };
            let obj = dir.join(format!("mesh-{index}.obj"));
            let mut writer = BufWriter::new(std::fs::File::create_new(&obj).unwrap());
            for [x, y, z] in &mesh.vertices {
                writeln!(writer, "v {x} {y} {z}").unwrap();
            }
            for [a, b, c] in &mesh.triangles {
                writeln!(writer, "f {} {} {}", a + 1, b + 1, c + 1).unwrap();
            }
            writer.flush().unwrap();

            let y = index as f32 * 180.0;
            let import = graph.add(NodeKind::ImportMesh, [0.0, y]).unwrap();
            let node = graph.node_mut(import).unwrap();
            node.script = obj.to_str().expect("UTF-8 fixture path").to_owned();
            // ImportMesh engine inputs are scale, centre, bed, in this order.
            let inputs = NodeKind::ImportMesh.spec().inputs;
            assert_eq!(inputs.len(), 3);
            for (input, value) in inputs.iter().zip([1.0, 0.0, 0.0]) {
                node.params.insert(input.key.to_owned(), value);
            }
            let output = graph.add(NodeKind::Output, [300.0, y]).unwrap();
            graph.connect(import, output, "geometry").unwrap();
            output_ids.push(output);
        }
        let project = persistence::Project::new(&stem, graph);
        let project_path = dir.join(format!("{stem}.morph"));
        persistence::save(&project_path, &project).unwrap();
        let loaded = persistence::load(&project_path).unwrap();
        let evaluation = Evaluator::default().evaluate(&loaded.graph, &|| false);
        let mut total = 0;
        for id in output_ids {
            let tree = evaluation.outputs[&id].as_ref().unwrap();
            let mut values = tree.branches.values().flatten();
            let Some(Value::Mesh(mesh)) = values.next() else {
                panic!("native fixture output must be a mesh");
            };
            assert!(values.next().is_none());
            total += mesh.triangles.len();
        }
        assert_eq!(total, (2 * side * side) as usize);
        println!(
            "NATIVE_FIXTURE {stem}: {} preview objects, {total} source triangles",
            items.len()
        );
    }
}
