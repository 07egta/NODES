//! Build once: cargo build --locked --release --example mesh_remesh_benchmark
//! Run with side lengths 100, 250, 499 (full remesh) or 1000 (edge-map only).
//! Run each executable separately with /usr/bin/time -v to measure peak RSS.
//! The 2M-face mode deliberately does not bypass the production Mesh limit.
use nodes::mesh_fabrication::{area_center, audit};
use nodes::mesh_tools::{edge_map, remesh};
use nodes::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use std::time::Instant;

fn grid(side: usize) -> Mesh {
    let width = side + 1;
    let mut mesh = Mesh {
        vertices: Vec::with_capacity(width * width),
        triangles: Vec::with_capacity(2 * side * side),
    };
    for y in 0..width {
        for x in 0..width {
            mesh.vertices.push([x as f64, y as f64, 0.]);
        }
    }
    for y in 0..side {
        for x in 0..side {
            let a = (y * width + x) as u32;
            let b = a + 1;
            let d = a + width as u32;
            let c = d + 1;
            mesh.triangles.extend([[a, b, c], [a, c, d]]);
        }
    }
    mesh
}

fn main() -> Result<(), String> {
    let side = std::env::args()
        .nth(1)
        .map_or(Ok(100), |arg| arg.parse::<usize>())
        .map_err(|e| e.to_string())?;
    if ![100, 250, 499, 1000].contains(&side) {
        return Err("Choose 100, 250, 499 or 1000.".into());
    }
    let mesh = grid(side);
    let faces = mesh.triangles.len();
    let vertices = mesh.vertices.len();
    let stop = &|| false;
    let start = Instant::now();
    let edges = edge_map(&mesh.triangles, stop)?;
    let edge_ms = start.elapsed().as_secs_f64() * 1000.;
    if edges.len() != 3 * side * side + 2 * side {
        return Err("Unexpected grid edge count.".into());
    }
    drop(edges);
    if faces > MAX_TRIANGLES || vertices > MAX_VERTICES {
        // Low-level topology benchmark only; assert the full API still rejects
        // a mesh beyond the existing production budgets.
        if remesh(&mesh, 1.6, 1, stop).is_ok() {
            return Err("Production remesh unexpectedly accepted an oversized mesh.".into());
        }
        println!("mode=edge_map_only,vertices={vertices},faces={faces},edge_ms={edge_ms:.3}");
        return Ok(());
    }
    let start = Instant::now();
    let out = remesh(&mesh, 1.6, 1, stop)?;
    let remesh_ms = start.elapsed().as_secs_f64() * 1000.;
    let report = audit(&out, stop)?;
    let (area, _) = area_center(&out, stop)?;
    let expected = (side * side) as f64;
    if report.boundary_edges != 4 * side
        || report.non_manifold_edges != 0
        || report.non_manifold_vertices != 0
        || report.orientation_conflicts != 0
        || report.duplicate_faces != 0
        || report.degenerate_faces != 0
        || (area - expected).abs() > expected * 1e-8
    {
        return Err(format!(
            "Unexpected remesh quality: {report:?}, area={area}"
        ));
    }
    println!(
        "mode=remesh,vertices={vertices},faces={faces},output_faces={},edge_ms={edge_ms:.3},remesh_ms={remesh_ms:.3},area={area:.6},boundary_edges={}",
        out.triangles.len(),
        report.boundary_edges
    );
    Ok(())
}
