//! Frozen reference for the pre-LOD grid at main 54b8034b38e25038460ccc14e0ae30952ddf6565.
//! This does not import or test the new canvas renderer. It gives #1630 an independent
//! baseline with the same egui version and a controlled logical viewport/DPI.

use eframe::egui::{self, Color32, Pos2, Rect, Shape};
use std::{hint::black_box, time::Instant};

fn legacy_grid(painter: &egui::Painter, rect: Rect, pan: [f32; 2], zoom: f32, hidden: bool) {
    // The former src/canvas.rs loop, including its cutoff, f32 stepping and radius.
    let spacing = 24.0 * zoom;
    if !hidden && spacing >= 8.0 {
        let sx = rect.left() + pan[0].rem_euclid(spacing);
        let sy = rect.top() + pan[1].rem_euclid(spacing);
        let mut x = sx;
        while x < rect.right() {
            let mut y = sy;
            while y < rect.bottom() {
                painter.circle_filled(egui::pos2(x, y), 0.8, Color32::from_rgb(48, 48, 50));
                y += spacing;
            }
            x += spacing;
        }
    }
}

fn frame(
    ctx: &egui::Context,
    rect: Rect,
    pan: [f32; 2],
    zoom: f32,
    hidden: bool,
    dpr: f32,
) -> egui::FullOutput {
    let mut raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, rect.max)),
        ..Default::default()
    };
    raw.viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(dpr);
    ctx.run(raw, |ctx| {
        let painter = ctx
            .layer_painter(egui::LayerId::background())
            .with_clip_rect(rect);
        legacy_grid(&painter, rect, pan, zoom, hidden);
    })
}

fn visit_dots(shape: &Shape, visit: &mut impl FnMut(Pos2)) {
    match shape {
        Shape::Circle(dot) => {
            if dot.radius == 0.8 && dot.fill == Color32::from_rgb(48, 48, 50) {
                visit(dot.center);
            }
        }
        Shape::Vec(children) => {
            for child in children {
                visit_dots(child, visit);
            }
        }
        _ => {}
    }
}

fn dot_count(output: &egui::FullOutput) -> usize {
    let mut count = 0;
    for clipped in &output.shapes {
        visit_dots(&clipped.shape, &mut |_| count += 1);
    }
    count
}

#[test]
fn legacy_grid_reference_work_counts() {
    let cases = [
        (1280., 800., 0.10, [0., 0.], false, 0),
        (1280., 800., 0.33, [0., 0.], false, 0),
        (1280., 800., 1. / 3., [0., 0.], false, 16_000),
        (1280., 800., 0.50, [0., 0.], false, 7_169),
        (1280., 800., 1.00, [0., 0.], false, 1_836),
        (1280., 800., 2.50, [0., 0.], false, 308),
        (1920., 1080., 1. / 3., [0., 0.], false, 32_400),
        (3840., 2160., 1. / 3., [-4., 6.], false, 129_600),
        (3840., 2160., 1.00, [0., 0.], false, 14_400),
        (1920., 1080., 1.00, [-12., 17.], false, 3_600),
        (1920., 1080., 1.00, [0., 0.], true, 0),
    ];
    let ctx = egui::Context::default();
    for (width, height, zoom, pan, hidden, expected) in cases {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, height));
        let output = frame(&ctx, rect, pan, zoom, hidden, 1.);
        assert_eq!(dot_count(&output), expected, "{rect:?} {zoom} {pan:?}");
    }
}

#[test]
fn legacy_grid_reference_phase_and_dpi() {
    // World origin projects to rect.min + pan; the first visible multiple is
    // rect.min + pan.rem_euclid(spacing), including negative pan.
    let rect = Rect::from_min_size(egui::pos2(17., 31.), egui::vec2(49., 49.));
    let expected = [
        egui::pos2(34., 34.),
        egui::pos2(34., 58.),
        egui::pos2(58., 34.),
        egui::pos2(58., 58.),
    ];
    for dpr in [1., 1.25, 1.5, 2.] {
        let ctx = egui::Context::default();
        let output = frame(&ctx, rect, [-7., 3.], 1., false, dpr);
        assert_eq!(output.pixels_per_point, dpr);
        let mut centres = Vec::new();
        for clipped in &output.shapes {
            visit_dots(&clipped.shape, &mut |centre| centres.push(centre));
        }
        assert_eq!(centres, expected, "DPI {dpr}");
    }
}

/// Informational CPU paint + tessellation baseline; never a GPU or FPS claim.
#[test]
#[ignore = "manual release benchmark of the frozen legacy background grid"]
fn benchmark_legacy_background_grid() {
    for (width, height, zoom, dpr) in [
        (1280., 800., 1. / 3., 1.),
        (1280., 800., 1., 1.),
        (1920., 1080., 1. / 3., 1.),
        (1920., 1080., 1., 2.),
        (3840., 2160., 1. / 3., 1.),
        (3840., 2160., 1., 1.),
    ] {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, height));
        let ctx = egui::Context::default();
        let mut samples = Vec::new();
        let mut total_dots = 0;
        for i in 0..30 {
            let pan = [i as f32 * 0.375, -(i as f32) * 0.625];
            let start = Instant::now();
            let output = frame(&ctx, rect, pan, zoom, false, dpr);
            let paint_elapsed = start.elapsed();
            let dots = dot_count(&output);
            let tessellation_start = Instant::now();
            black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
            let elapsed_ms = (paint_elapsed + tessellation_start.elapsed()).as_secs_f64() * 1000.;
            if i >= 5 {
                samples.push(elapsed_ms);
                total_dots += dots;
            }
        }
        samples.sort_unstable_by(f64::total_cmp);
        let p50 = samples[samples.len() / 2];
        let p95 = samples[(samples.len() * 95).div_ceil(100) - 1];
        println!(
            "legacy-grid logical={width}x{height} zoom={zoom:.3} dpr={dpr:.2} p50_ms={p50:.3} p95_ms={p95:.3} dots_per_frame={:.1}",
            total_dots as f64 / samples.len() as f64
        );
    }
}
