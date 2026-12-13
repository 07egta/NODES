//! Independent analytic regression fixtures for alternate guillotine splits.
use nodes::laser_nesting::{NestingError, NestingSettings, nest, nest_with_stop};
use solidcraft_geom::{Loop2, Region2, Seg2, Vec2};
use std::cell::Cell;
use std::time::Instant;

fn rectangle(w: f64, h: f64) -> Region2 {
    Region2 {
        outer: Loop2::polygon(&[
            Vec2::ZERO,
            Vec2::new(w, 0.0),
            Vec2::new(w, h),
            Vec2::new(0.0, h),
        ]),
        holes: Vec::new(),
    }
}

fn settings(width: f64, height: f64, gap: f64) -> NestingSettings {
    NestingSettings {
        width,
        height,
        margin: 0.0,
        gap,
        rotations_degrees: vec![0.0, 90.0],
    }
}

#[test]
fn alternate_split_recovers_material_without_overlapping() {
    // The original adaptive split leaves the 2 x 5 part unplaced (35/64).
    // A horizontal split fits all three (45/64).
    let parts = [
        rectangle(2.0, 5.0),
        rectangle(3.0, 5.0),
        rectangle(4.0, 5.0),
    ];
    let s = settings(8.0, 8.0, 0.0);
    let result = nest(&parts, &s).unwrap();
    assert!(result.unplaced.is_empty());
    assert_eq!(result.placed.len(), 3);
    assert_eq!(result.utilization, 45.0 / 64.0);
    let mut boxes: Vec<(Vec2, Vec2)> = Vec::new();
    let mut seen = [false; 3];
    for p in &result.placed {
        assert!(!seen[p.part_index]);
        seen[p.part_index] = true;
        let mut lo = Vec2::new(f64::INFINITY, f64::INFINITY);
        let mut hi = Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut twice_area = 0.0;
        for segment in &p.region.outer.segs {
            let Seg2::Line { a, b } = *segment else {
                panic!("rectangle fixture must remain linear");
            };
            for v in [a, b] {
                lo.x = lo.x.min(v.x);
                lo.y = lo.y.min(v.y);
                hi.x = hi.x.max(v.x);
                hi.y = hi.y.max(v.y);
            }
            twice_area += a.x * b.y - a.y * b.x;
        }
        assert!(lo.x >= 0.0 && lo.y >= 0.0 && hi.x <= 8.0 && hi.y <= 8.0);
        assert_eq!(twice_area.abs() / 2.0, parts[p.part_index].area());
        for &(a, b) in &boxes {
            assert!(lo.x >= b.x || lo.y >= b.y || hi.x <= a.x || hi.y <= a.y);
        }
        boxes.push((lo, hi));
    }
    assert!(seen.into_iter().all(|v| v));
    assert_eq!(result, nest(&parts, &s).unwrap());
}

#[test]
fn cancellation_does_not_publish_partial_layouts() {
    let parts = vec![rectangle(2.0, 3.0); 32];
    let s = settings(10.0, 10.0, 0.25);
    assert_eq!(
        nest_with_stop(&parts, &s, &|| true),
        Err(NestingError::Cancelled)
    );
    let checks = Cell::new(0);
    let stop = || {
        checks.set(checks.get() + 1);
        checks.get() >= 80
    };
    assert_eq!(
        nest_with_stop(&parts, &s, &stop),
        Err(NestingError::Cancelled)
    );
    assert_eq!(checks.get(), 80);
    assert_eq!(nest(&parts, &s), nest_with_stop(&parts, &s, &|| false));
}

#[test]
fn bounded_multi_pass_performance_fixture() {
    let parts = vec![rectangle(9.0, 9.0); 120];
    let s = settings(99.0, 99.0, 1.0);
    let checks = Cell::new(0);
    let start = Instant::now();
    let result = nest_with_stop(&parts, &s, &|| {
        checks.set(checks.get() + 1);
        false
    })
    .unwrap();
    let elapsed = start.elapsed();
    assert_eq!(result.placed.len(), 100);
    assert_eq!(result.unplaced.len(), 20);
    assert!((result.utilization - 8100.0 / 9801.0).abs() < 1e-12);
    assert!(checks.get() < 100_000);
    assert_eq!(result, nest(&parts, &s).unwrap());
    eprintln!(
        "nesting alternate splits: placed={} utilization={:.6} checks={} elapsed_us={}",
        result.placed.len(),
        result.utilization,
        checks.get(),
        elapsed.as_micros()
    );
}
