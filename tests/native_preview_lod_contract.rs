//! Display-only LOD/cancellation contract. Root integration test so both
//! existing Linux and Windows Check jobs exercise it.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    Body, box_solid, decode_native_body, encode_native_body, native_adaptive_preview_mesh,
    native_preview_mesh, native_preview_mesh_cancellable, sphere, torus,
};
use std::cell::Cell;
use std::time::Instant;

fn decoded(body: Body) -> Body {
    decode_native_body(&encode_native_body(&body).unwrap()).unwrap()
}

#[test]
fn fixed_preview_cancel_variant_preserves_mesh_and_budget() {
    let body = decoded(torus(Vec3::ZERO, 20., 4.).unwrap());
    let mut fixed_budget = 100_000;
    let fixed = native_preview_mesh(&body, 8, &mut fixed_budget).unwrap();
    let mut budget = 100_000;
    let checkpoints = Cell::new(0usize);
    let candidate = native_preview_mesh_cancellable(&body, 8, &mut budget, || {
        checkpoints.set(checkpoints.get() + 1);
        false
    })
    .unwrap();
    assert_eq!(fixed.positions, candidate.positions);
    assert_eq!(fixed.triangles, candidate.triangles);
    assert_eq!(fixed_budget, budget);
    let mut untouched = 100_000;
    assert!(native_preview_mesh_cancellable(&body, 8, &mut untouched, || true).is_err());
    assert_eq!(untouched, 100_000);
    let mut cancelled_budget = 100_000;
    let calls = Cell::new(0usize);
    let last = checkpoints.get();
    let error = native_preview_mesh_cancellable(&body, 8, &mut cancelled_budget, || {
        calls.set(calls.get() + 1);
        calls.get() >= last
    })
    .unwrap_err();
    assert!(error.to_string().contains("cancelled"));
    // The final checkpoint rejects a completed but superseded mesh.
    assert_eq!(cancelled_budget, fixed_budget);
}

#[test]
fn adaptive_flat_body_and_expired_revision_leave_exact_native_bytes_unchanged() {
    let body = decoded(box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.)).unwrap());
    let original = encode_native_body(&body).unwrap();
    let mut budget = 100_000;
    let preview =
        native_adaptive_preview_mesh(&body, 0.1, 1.0, Some(8), &mut budget, || false).unwrap();
    assert_eq!(preview.detail, 1);
    assert_eq!(preview.sampled_error_px, Some(0.0));
    assert!(!preview.mesh.triangles.is_empty());
    assert_eq!(original, encode_native_body(&body).unwrap());

    let mut budget = 100_000;
    assert!(native_adaptive_preview_mesh(&body, 0.1, 1.0, None, &mut budget, || true).is_err());
    assert_eq!(budget, 100_000);
    for scale in [0.0, -1.0, f64::INFINITY, f64::NAN] {
        assert!(
            native_adaptive_preview_mesh(&body, scale, 1.0, None, &mut budget, || false).is_err()
        );
    }
    assert_eq!(budget, 100_000);
    assert_eq!(original, encode_native_body(&body).unwrap());
}

#[test]
fn curved_preview_reports_unmet_pixel_target_and_cancels_probes() {
    let body = decoded(sphere(Vec3::ZERO, 10.).unwrap());
    let original = encode_native_body(&body).unwrap();
    let preview =
        native_adaptive_preview_mesh(&body, 1e-6, 0.1, None, &mut 100_000, || false).unwrap();
    assert_eq!(preview.detail, 8);
    assert!(preview.sampled_error_px.is_some_and(|e| e > 0.1));
    assert!(preview.probes > 0);
    assert!(preview.mesh.positions.iter().all(|p| p.is_finite()));
    let calls = Cell::new(0usize);
    let mut budget = 100_000;
    let result = native_adaptive_preview_mesh(&body, 1e-6, 0.1, None, &mut budget, || {
        calls.set(calls.get() + 1);
        calls.get() > 12
    });
    assert!(result.is_err());
    assert_eq!(budget, 100_000);
    assert_eq!(original, encode_native_body(&body).unwrap());
}

fn sphere_centroid_error(mesh: &solidcraft_geom::Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|face| {
            let [a, b, c] = face.map(|i| mesh.positions[i as usize]);
            ((a + b + c).len() / 3.0 - 10.0).abs()
        })
        .fold(0.0, f64::max)
}

#[test]
#[ignore = "release timing and sampled geometric error; no wall-clock gate"]
fn benchmark_native_preview_lod() {
    let body = decoded(sphere(Vec3::ZERO, 10.).unwrap());
    for scale in [0.02, 0.2, 2.0] {
        for mode in ["fixed8", "adaptive"] {
            let mut timings = Vec::new();
            for _ in 0..7 {
                let mut budget = 100_000;
                let start = Instant::now();
                let (mesh, detail, predicted, probes) = if mode == "fixed8" {
                    (
                        native_preview_mesh(&body, 8, &mut budget).unwrap(),
                        8,
                        None,
                        0,
                    )
                } else {
                    let preview =
                        native_adaptive_preview_mesh(&body, scale, 1.0, None, &mut budget, || {
                            false
                        })
                        .unwrap();
                    (
                        preview.mesh,
                        preview.detail,
                        preview.sampled_error_px,
                        preview.probes,
                    )
                };
                timings.push(start.elapsed().as_secs_f64() * 1e3);
                println!(
                    "mode={mode} world_per_pixel={scale} detail={detail} triangles={} reserved={} probes={probes} estimated_px={predicted:?} centroid_error_px={}",
                    mesh.triangles.len(),
                    100_000 - budget,
                    sphere_centroid_error(&mesh) / scale
                );
            }
            timings.sort_by(f64::total_cmp);
            println!(
                "mode={mode} world_per_pixel={scale} p50_ms={} p95_ms={}",
                timings[3], timings[6]
            );
        }
    }
}
