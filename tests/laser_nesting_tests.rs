use nodes::laser_nesting::{NestingError, NestingResult, NestingSettings, nest};
use solidcraft_geom::{Loop2, Region2, Seg2, Vec2};
use std::time::Instant;

fn rect(w: f64, h: f64) -> Region2 {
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

fn settings(w: f64, h: f64, gap: f64) -> NestingSettings {
    NestingSettings {
        width: w,
        height: h,
        margin: 0.0,
        gap,
        rotations_degrees: vec![0.0, 90.0],
    }
}

// Independent rectangle/line vertex oracle: never trust the returned bounds.
fn verify_lines(result: &NestingResult, parts: &[Region2], s: &NestingSettings) {
    let mut seen = vec![false; parts.len()];
    let mut boxes: Vec<(Vec2, Vec2)> = Vec::new();
    let mut area = 0.0;
    for p in &result.placed {
        assert!(!seen[p.part_index]);
        seen[p.part_index] = true;
        let mut lo = Vec2::new(f64::INFINITY, f64::INFINITY);
        let mut hi = Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut net_area = 0.0;
        for (i, outline) in p.region.loops().enumerate() {
            let mut twice_area = 0.0;
            for seg in &outline.segs {
                let Seg2::Line { a, b } = *seg else {
                    panic!("line fixture only");
                };
                for v in [a, b] {
                    lo.x = lo.x.min(v.x);
                    lo.y = lo.y.min(v.y);
                    hi.x = hi.x.max(v.x);
                    hi.y = hi.y.max(v.y);
                }
                twice_area += a.x * b.y - a.y * b.x;
            }
            net_area += if i == 0 { 1.0 } else { -1.0 } * twice_area.abs() / 2.0;
        }
        assert!(lo.x >= s.margin && lo.y >= s.margin);
        assert!(hi.x <= s.width - s.margin && hi.y <= s.height - s.margin);
        for &(a, b) in &boxes {
            assert!(
                lo.x - b.x >= s.gap
                    || a.x - hi.x >= s.gap
                    || lo.y - b.y >= s.gap
                    || a.y - hi.y >= s.gap
            );
        }
        boxes.push((lo, hi));
        assert!((net_area - parts[p.part_index].area()).abs() < 1e-7);
        area += net_area;
    }
    for &i in &result.unplaced {
        assert!(!seen[i]);
        seen[i] = true;
    }
    assert!(seen.into_iter().all(|v| v));
    assert!((result.utilization - area / (s.width * s.height)).abs() < 1e-10);
}

#[test]
fn rotation_changes_feasibility_and_exact_cardinal_fit() {
    let parts = vec![rect(7.0, 3.0)];
    let mut s = settings(3.0, 7.0, 0.0);
    s.rotations_degrees = vec![0.0];
    assert_eq!(nest(&parts, &s).unwrap().unplaced, vec![0]);
    s.rotations_degrees = vec![0.0, 90.0, 450.0];
    let result = nest(&parts, &s).unwrap();
    assert_eq!(result.placed.len(), 1);
    assert_eq!(result.placed[0].angle_degrees, 90.0);
    assert_eq!(result.utilization, 1.0);
    verify_lines(&result, &parts, &s);
}

#[test]
fn exact_spacing_and_sheet_margin() {
    let parts = vec![rect(4.0, 4.0); 5];
    let mut s = settings(11.0, 11.0, 1.0);
    s.margin = 1.0;
    let result = nest(&parts, &s).unwrap();
    assert_eq!(result.placed.len(), 4);
    assert_eq!(result.unplaced, vec![4]);
    assert_eq!(result.success_rate(), 0.8);
    assert!((result.utilization - 64.0 / 121.0).abs() < 1e-12);
    verify_lines(&result, &parts, &s);
    assert_eq!(result, nest(&parts, &s).unwrap());
}

#[test]
fn hole_area_and_concavity_preserved() {
    let mut ring = rect(8.0, 8.0);
    ring.holes.push(Loop2::polygon(&[
        Vec2::new(2.0, 2.0),
        Vec2::new(2.0, 6.0),
        Vec2::new(6.0, 6.0),
        Vec2::new(6.0, 2.0),
    ]));
    let concave = Region2 {
        outer: Loop2::polygon(&[
            Vec2::ZERO,
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, 1.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(1.0, 4.0),
            Vec2::new(0.0, 4.0),
        ]),
        holes: Vec::new(),
    };
    let parts = vec![concave, ring, rect(2.0, 2.0)];
    let s = settings(15.0, 9.0, 1.0);
    let result = nest(&parts, &s).unwrap();
    assert_eq!(result.placed.len(), 3);
    assert!((result.utilization - 59.0 / 135.0).abs() < 1e-12);
    assert_eq!(result.placed[0].region.holes.len(), 1);
    verify_lines(&result, &parts, &s);
}

#[test]
fn arcs_are_preserved_and_separated() {
    let circle = Region2 {
        outer: Loop2::circle(Vec2::new(50.0, -20.0), 2.0),
        holes: Vec::new(),
    };
    let result = nest(&[circle.clone(), circle], &settings(9.0, 4.0, 1.0)).unwrap();
    assert_eq!(result.placed.len(), 2);
    let centers: Vec<_> = result
        .placed
        .iter()
        .map(|p| match p.region.outer.segs[0] {
            Seg2::Arc { center, radius, .. } => {
                assert_eq!(radius, 2.0);
                assert!((2.0..=7.0).contains(&center.x));
                assert_eq!(center.y, 2.0);
                center
            }
            _ => panic!("arc type lost"),
        })
        .collect();
    assert!(centers[0].dist(centers[1]) >= 5.0);
    assert!((result.utilization - 8.0 * std::f64::consts::PI / 36.0).abs() < 1e-12);
}

#[test]
fn arbitrary_rotation_and_invalid_input() {
    let parts = vec![rect(6.0, 1.0)];
    let mut s = settings(5.1, 5.1, 0.0);
    s.rotations_degrees = vec![45.0];
    let result = nest(&parts, &s).unwrap();
    assert_eq!(result.placed.len(), 1);
    let extent = 7.0 / 2.0_f64.sqrt();
    assert!((result.placed[0].bounds.size().x - extent).abs() < 1e-12);
    verify_lines(&result, &parts, &s);
    s.gap = f64::NAN;
    assert_eq!(nest(&parts, &s), Err(NestingError::InvalidSettings));
    assert_eq!(
        nest(&[Region2::default()], &settings(10.0, 10.0, 1.0)),
        Err(NestingError::InvalidPart(0))
    );
    assert_eq!(
        nest(&vec![rect(1.0, 1.0); 513], &settings(10.0, 10.0, 1.0)),
        Err(NestingError::BudgetExceeded)
    );
    let empty = nest(&[], &settings(10.0, 10.0, 1.0)).unwrap();
    assert_eq!(empty.success_rate(), 0.0);
    assert_eq!(empty.utilization, 0.0);
}

#[test]
fn repeatable_batch_metrics() {
    // 10 x 10 grid of 9 mm squares separated by 1 mm; analytic optimum 100.
    let parts = vec![rect(9.0, 9.0); 100];
    let s = settings(99.0, 99.0, 1.0);
    let start = Instant::now();
    let result = nest(&parts, &s).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(result.placed.len(), 100);
    assert!((result.utilization - 8100.0 / 9801.0).abs() < 1e-12);
    verify_lines(&result, &parts, &s);
    assert_eq!(result, nest(&parts, &s).unwrap());
    eprintln!(
        "laser nesting: parts={} placed={} success={:.6} utilization={:.6} elapsed_us={}",
        parts.len(),
        result.placed.len(),
        result.success_rate(),
        result.utilization,
        elapsed.as_micros()
    );
}
