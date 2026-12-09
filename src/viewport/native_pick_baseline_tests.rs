//! Current-main 3D picker baseline; scene creation and projection are not timed.

use super::*;
use std::hint::black_box;
use std::time::Instant;

type Query = (Pos2, Option<u64>);
const FRONT: u64 = 900_001;
const QUERIES: usize = 128;
const REPEATS: usize = 3;

struct Fixture {
    view: Viewport,
    hits: Vec<Query>,
    misses: Vec<Query>,
}

fn camera() -> Camera {
    Camera {
        right: [1.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        eye: [0.0, 0.0, 1.0],
        target: [0.0; 3],
        scale: 1.0,
        center: Pos2::new(512.0, 512.0),
        perspective: false,
        distance: 100.0,
    }
}

fn world(x: f64, y: f64, z: f64) -> V3 {
    [x - 512.0, 512.0 - y, z]
}

fn cell(index: usize, columns: usize, pitch: f64) -> (f64, f64) {
    (
        12.0 + (index % columns) as f64 * pitch,
        12.0 + (index / columns) as f64 * pitch,
    )
}

fn quad(mesh: &mut Mesh, x: f64, y: f64, side: f64, z: f64) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.extend([
        world(x, y, z),
        world(x + side, y, z),
        world(x, y + side, z),
        world(x + side, y + side, z),
    ]);
    mesh.triangles
        .extend([[base, base + 2, base + 1], [base + 1, base + 2, base + 3]]);
}

fn hit_indices(count: usize) -> impl Iterator<Item = usize> {
    (0..QUERIES).map(move |i| match i {
        0 => 0,
        1 => count - 1,
        _ => (i * 7919 + 17) % count,
    })
}

fn misses(edge: f32) -> Vec<Query> {
    (0..QUERIES)
        .map(|i| (Pos2::new(edge - 5.0 - i as f32, edge - 5.0), None))
        .collect()
}

fn mesh_fixture(cells: usize, distinct: bool, raster: bool) -> Fixture {
    let (columns, pitch) = if distinct { (100, 8.0) } else { (300, 3.0) };
    let mut view = Viewport {
        show_grid: false,
        accurate_depth: raster,
        ..Viewport::default()
    };
    // A nearer surface inserted first, to test visible ownership rather than
    // simply returning the last source object. The other quads lie at z=0.
    let mut front = Mesh::default();
    quad(&mut front, 12.0, 12.0, pitch - 1.0, 1.0);
    add_mesh(&mut view.scene, &front, FRONT, false);

    let mut dense = Mesh::default();
    for i in 0..cells {
        let (x, y) = cell(i, columns, pitch);
        if distinct {
            let mut mesh = Mesh::default();
            quad(&mut mesh, x, y, pitch - 1.0, 0.0);
            add_mesh(&mut view.scene, &mesh, i as u64 + 1, false);
        } else {
            quad(&mut dense, x, y, pitch - 1.0, 0.0);
        }
    }
    if !distinct {
        add_mesh(&mut view.scene, &dense, 1, false);
    }
    let expected_faces = 2 * (cells + 1);
    assert_eq!(view.scene.triangles.len(), expected_faces);
    assert!(!view.scene.reduced);
    assert_eq!(view.scene.invalid, 0);

    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(1024.0));
    view.projected = Some(view.project(camera(), rect, 1.0, true, 0));
    let projected = view.projected.as_ref().unwrap();
    assert_eq!(projected.raster, raster);
    assert_eq!(
        projected.raster_nodes.len() + projected.triangles.len(),
        expected_faces,
        "fixture must not be culled or thinned"
    );
    let hits = hit_indices(cells)
        .map(|i| {
            let (x, y) = cell(i, columns, pitch);
            let expected = if i == 0 {
                FRONT
            } else if distinct {
                i as u64 + 1
            } else {
                1
            };
            (Pos2::new(x as f32 + 0.5, y as f32 + 0.5), Some(expected))
        })
        .collect();
    Fixture {
        view,
        hits,
        misses: misses(1024.0),
    }
}

fn overlay_fixture(count: usize, points: bool) -> Fixture {
    let mut view = Viewport {
        show_grid: false,
        accurate_depth: false,
        ..Viewport::default()
    };
    for i in 0..count {
        let (x, y) = cell(i, 160, 19.0);
        if points {
            view.scene.points.push(WorldPoint {
                p: world(x + 5.0, y, 0.0),
                node_id: i as u64 + 1,
                selected: false,
            });
        } else {
            view.scene.segments.push(WorldSegment {
                a: world(x + 2.0, y, 0.0),
                b: world(x + 8.0, y, 0.0),
                node_id: i as u64 + 1,
                selected: false,
                color: None,
            });
        }
    }
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(3200.0));
    view.projected = Some(view.project(camera(), rect, 1.0, true, 0));
    let projected = view.projected.as_ref().unwrap();
    assert_eq!(projected.points.len() + projected.segments.len(), count);
    let hits = hit_indices(count)
        .map(|i| {
            let (x, y) = cell(i, 160, 19.0);
            (Pos2::new(x as f32 + 5.0, y as f32), Some(i as u64 + 1))
        })
        .collect();
    Fixture {
        view,
        hits,
        misses: misses(3200.0),
    }
}

fn check(fixture: &Fixture) {
    for &(point, expected) in fixture.hits.iter().chain(&fixture.misses) {
        assert_eq!(fixture.view.pick(point), expected, "{point:?}");
    }
}

fn measure(label: &str, view: &Viewport, class: &str, queries: &[Query]) {
    let mut times = Vec::with_capacity(queries.len() * REPEATS);
    let mut mismatches = 0;
    for round in 0..REPEATS {
        for i in 0..queries.len() {
            // Rotate order between passes. No setup, oracle or printing in
            // the timed interval; avoid optimizing away the returned ID.
            let (point, expected) = queries[(i + round * 37) % queries.len()];
            let start = Instant::now();
            let actual = black_box(view.pick(black_box(point)));
            let elapsed = start.elapsed().as_nanos();
            times.push(elapsed);
            mismatches += usize::from(actual != expected);
        }
    }
    times.sort_unstable();
    let percentile = |p: usize| times[(times.len() * p).div_ceil(100) - 1];
    println!(
        "PICK_BASELINE,{label},{class},{},{mismatches},{},{},{},{},{}",
        times.len(),
        percentile(50),
        percentile(95),
        percentile(99),
        times[0],
        times[times.len() - 1]
    );
    assert_eq!(mismatches, 0, "{label}/{class}");
}

fn run(label: &str, fixture: &Fixture) {
    check(fixture); // Untimed oracle and warm-up.
    measure(label, &fixture.view, "hit", &fixture.hits);
    measure(label, &fixture.view, "miss", &fixture.misses);
}

#[test]
fn native_pick_fixture_oracle_smoke() {
    for raster in [true, false] {
        check(&mesh_fixture(100, true, raster));
        check(&mesh_fixture(500, false, raster));
    }
    for points in [true, false] {
        check(&overlay_fixture(100, points));
    }
}

#[test]
#[ignore = "manual release CPU picker measurement; no FPS or scene-build timing"]
fn native_pick_baseline_release() {
    println!(
        "PICK_BASELINE_HEADER,scenario,query,samples,mismatches,p50_ns,p95_ns,p99_ns,min_ns,max_ns"
    );
    for raster in [true, false] {
        let mode = if raster { "depth_owner" } else { "painter" };
        for cells in [100, 1_000, 10_000] {
            let label = format!("{mode}_mesh_nodes_{}_faces_{}", cells + 1, 2 * (cells + 1));
            run(&label, &mesh_fixture(cells, true, raster));
        }
        for cells in [500, 10_000, 90_000] {
            let label = format!("{mode}_dense_2_nodes_faces_{}", 2 * (cells + 1));
            run(&label, &mesh_fixture(cells, false, raster));
        }
    }
    for count in [100, 1_000, MAX_POINTS] {
        run(&format!("overlay_points_{count}"), &overlay_fixture(count, true));
    }
    for count in [100, 1_000, MAX_SEGMENTS] {
        run(&format!("overlay_curves_{count}"), &overlay_fixture(count, false));
    }
}
