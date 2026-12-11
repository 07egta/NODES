//! Stock viewport point-pick baseline. Only test code; no alternate picker.
use super::*;
use std::hint::black_box;
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
enum Workload {
    ManyFaces,
    DenseMeshLayers,
    Points,
    Curves,
}

#[derive(Clone, Copy)]
struct Query {
    point: Pos2,
    expected: Option<(u64, ElementKind)>,
}

fn screen_world(camera: Camera, x: f32, y: f32, z: f64) -> V3 {
    [
        f64::from(x - camera.center.x),
        f64::from(camera.center.y - y),
        z,
    ]
}

fn face(camera: Camera, x: f32, y: f32, z: f64, id: u64) -> WorldTriangle {
    WorldTriangle {
        p: [
            screen_world(camera, x, y, z),
            screen_world(camera, x + 2.0, y, z),
            screen_world(camera, x, y + 2.0, z),
        ],
        normals: [[0.0, 0.0, 1.0]; 3],
        face: [0.0, 0.0, 1.0],
        plate: false,
        node_id: id,
        selected: false,
    }
}

fn fixture(workload: Workload, count: usize, raster: bool) -> (Viewport, Vec<Query>) {
    let is_face = matches!(workload, Workload::ManyFaces | Workload::DenseMeshLayers);
    let (width, height, cols, pitch) = if is_face {
        (1024.0, 832.0, 500, 2.0)
    } else {
        (3024.0, 2424.0, 150, 20.0)
    };
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height));
    let camera = Camera {
        right: [1.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        eye: [0.0, 0.0, 1.0],
        target: [0.0; 3],
        scale: 1.0,
        center: rect.center(),
        perspective: false,
        distance: 100.0,
    };
    let mut view = Viewport {
        show_grid: false,
        accurate_depth: raster,
        ..Default::default()
    };
    let cells = if matches!(workload, Workload::DenseMeshLayers) {
        assert_eq!(count & 1, 0);
        count / 2
    } else {
        count
    };
    assert!(cells > 0);
    let origin = |i: usize| {
        (
            8.0 + (i % cols) as f32 * pitch,
            8.0 + (i / cols) as f32 * pitch,
        )
    };
    let owner = |i: usize| match workload {
        Workload::ManyFaces => (i as u64, ElementKind::Face),
        Workload::DenseMeshLayers => (43, ElementKind::Face),
        Workload::Points => (i as u64, ElementKind::Point),
        Workload::Curves => (i as u64, ElementKind::Curve),
    };
    for i in 0..cells {
        let (x, y) = origin(i);
        let id = owner(i).0;
        assert!(x + pitch < width && y + pitch < height);
        match workload {
            Workload::ManyFaces => view.scene.triangles.push(face(camera, x, y, 0.0, id)),
            Workload::DenseMeshLayers => {
                // Identical projected coverage, but distinct depths and owners.
                // Both insertion orders occur; owner 43 must always win.
                let near = face(camera, x, y, 20.0, id);
                let far = face(camera, x, y, -20.0, 42);
                if i & 1 == 0 {
                    view.scene.triangles.extend([near, far]);
                } else {
                    view.scene.triangles.extend([far, near]);
                }
            }
            Workload::Points => view.scene.points.push(WorldPoint {
                p: screen_world(camera, x + 4.0, y + 4.0, 0.0),
                node_id: id,
                selected: false,
            }),
            Workload::Curves => view.scene.segments.push(WorldSegment {
                a: screen_world(camera, x + 2.0, y + 4.0, 0.0),
                b: screen_world(camera, x + 6.0, y + 4.0, 0.0),
                node_id: id,
                selected: false,
                color: None,
            }),
        }
    }
    assert!(view.scene.triangles.len() <= MAX_TRIANGLES);
    assert!(view.scene.points.len() <= MAX_POINTS);
    assert!(view.scene.segments.len() <= MAX_SEGMENTS);
    // Projection, shading, raster owner generation and allocations are setup,
    // not measured. The actual production pick() uses this completed snapshot.
    view.projected = Some(view.project(camera, rect, 1.0, true, 0));
    let projection = view.projected.as_ref().unwrap();
    let retained = match workload {
        Workload::ManyFaces | Workload::DenseMeshLayers if raster => {
            assert!(projection.triangles.is_empty());
            projection.raster_nodes.len()
        }
        Workload::ManyFaces | Workload::DenseMeshLayers => projection.triangles.len(),
        Workload::Points => projection.points.len(),
        Workload::Curves => projection.segments.len(),
    };
    assert_eq!(retained, count, "fixture must not silently lose primitives");
    // Analytical oracle: interior and exterior of each known screen cell, not
    // a second implementation of the picker and not sampled owner-buffer data.
    let samples = cells.min(128);
    let mut queries = Vec::with_capacity(samples * 2 + 2);
    for j in 0..samples {
        let i = if samples == 1 {
            0
        } else {
            j * (cells - 1) / (samples - 1)
        };
        let (x, y) = origin(i);
        let (hit, miss) = if is_face { (0.5, 1.5) } else { (4.0, 14.0) };
        queries.push(Query {
            point: Pos2::new(x + hit, y + hit),
            expected: Some(owner(i)),
        });
        queries.push(Query {
            point: Pos2::new(x + miss, y + miss),
            expected: None,
        });
    }
    // Both an inside background pixel and an outside-viewport query.
    queries.push(Query {
        point: Pos2::new(1.5, 1.5),
        expected: None,
    });
    queries.push(Query {
        point: Pos2::new(-1.0, -1.0),
        expected: None,
    });
    (view, queries)
}

fn verify(view: &Viewport, queries: &[Query]) {
    for query in queries {
        assert_eq!(
            view.element_at(query.point),
            query.expected,
            "element at {:?}",
            query.point
        );
        assert_eq!(
            view.pick(query.point),
            query.expected.map(|(id, _)| id),
            "owner at {:?}",
            query.point
        );
    }
}

#[test]
fn stock_viewport_pick_oracle_smoke() {
    for raster in [false, true] {
        for workload in [Workload::ManyFaces, Workload::DenseMeshLayers] {
            let (view, queries) = fixture(workload, 100, raster);
            verify(&view, &queries);
        }
    }
    for workload in [Workload::Points, Workload::Curves] {
        let (view, queries) = fixture(workload, 100, false);
        verify(&view, &queries);
    }
}

fn summary(label: &str, samples: &mut [u128]) {
    samples.sort_unstable();
    let nearest_rank = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1];
    println!(
        "{label},n={},p50_ns={},p95_ns={},p99_ns={},max_ns={}",
        samples.len(),
        nearest_rank(50),
        nearest_rank(95),
        nearest_rank(99),
        samples[samples.len() - 1],
    );
}

fn measure(workload: Workload, count: usize, raster: bool) {
    let (view, queries) = fixture(workload, count, raster);
    verify(&view, &queries); // untimed oracle and warmup
    let mut hits = Vec::new();
    let mut misses = Vec::new();
    let mut outside = Vec::new();
    let rect = view.projected.as_ref().unwrap().rect;
    for round in 0..9 {
        // Rotate start and reverse order on alternating rounds.
        for j in 0..queries.len() {
            let offset = (j + round * 17) % queries.len();
            let i = if round & 1 == 0 {
                offset
            } else {
                queries.len() - 1 - offset
            };
            let q = queries[i];
            let start = Instant::now();
            let got = black_box(view.pick(black_box(q.point)));
            let elapsed = start.elapsed().as_nanos();
            assert_eq!(got, q.expected.map(|(id, _)| id));
            if !rect.contains(q.point) {
                outside.push(elapsed);
            } else if q.expected.is_some() {
                hits.push(elapsed);
            } else {
                misses.push(elapsed);
            }
        }
    }
    verify(&view, &queries);
    println!("workload={workload:?},primitives={count},raster={raster},mismatches=0");
    summary("hit", &mut hits);
    summary("inside_miss", &mut misses);
    summary("outside_miss", &mut outside);
}

#[test]
#[ignore = "manual release-only selection latency benchmark"]
fn stock_viewport_pick_latency_baseline() {
    println!(
        "os={},arch={},logical_cpus={:?},debug_assertions={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism(),
        cfg!(debug_assertions),
    );
    let release_build = !cfg!(debug_assertions);
    assert!(release_build, "run with --release");
    let mut timer: Vec<_> = (0..2048)
        .map(|_| {
            let start = Instant::now();
            let _ = black_box(0_u64);
            start.elapsed().as_nanos()
        })
        .collect();
    summary("timer_floor_not_subtracted", &mut timer);
    for raster in [true, false] {
        for count in [100, 1_000, 10_000] {
            measure(Workload::ManyFaces, count, raster);
        }
        for count in [10_000, 100_000, 200_000] {
            measure(Workload::DenseMeshLayers, count, raster);
        }
    }
    for count in [100, 1_000, 6_000] {
        measure(Workload::Points, count, false);
    }
    for count in [100, 1_000, 18_000] {
        measure(Workload::Curves, count, false);
    }
}
