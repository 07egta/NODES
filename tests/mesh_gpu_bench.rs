//! Manual release-profile benchmark; no timing assertions or extra dependencies.
use nodes::mesh_gpu::{cache_miss_ratio, optimize_triangle_cache, optimize_vertex_fetch};
use nodes::model::Mesh;
use std::time::Instant;

#[test]
#[ignore = "manual release benchmark"]
fn large_indexed_grid() {
    const WIDTH: u32 = 400;
    let mut mesh = Mesh::default();
    for y in 0..=WIDTH {
        for x in 0..=WIDTH {
            mesh.vertices.push([f64::from(x), f64::from(y), 0.]);
        }
    }
    // Deliberately separate the two halves of each quad.
    for second in [false, true] {
        for y in 0..WIDTH {
            for x in 0..WIDTH {
                let a = y * (WIDTH + 1) + x;
                let b = a + 1;
                let d = a + WIDTH + 1;
                let c = d + 1;
                mesh.triangles
                    .push(if second { [a, c, d] } else { [a, b, c] });
            }
        }
    }
    let start = Instant::now();
    let before = cache_miss_ratio(&mesh, &|| false).unwrap();
    let reordered = optimize_triangle_cache(&mesh, &|| false).unwrap();
    let cache_elapsed = start.elapsed();
    let start = Instant::now();
    let fetched = optimize_vertex_fetch(&reordered, &|| false).unwrap();
    let fetch_elapsed = start.elapsed();
    let after = cache_miss_ratio(&fetched, &|| false).unwrap();
    assert!(after <= before);
    assert_eq!(mesh.vertices.len(), fetched.vertices.len());
    assert_eq!(mesh.triangles.len(), fetched.triangles.len());
    println!(
        "vertices={} triangles={} ACMR16={before:.6}->{after:.6} cache={cache_elapsed:?} fetch={fetch_elapsed:?}",
        mesh.vertices.len(),
        mesh.triangles.len()
    );
}
