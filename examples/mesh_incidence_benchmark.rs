//! Standalone reproducible benchmark; no external crates or app runtime.
//! rustc --edition=2024 -O examples/mesh_incidence_benchmark.rs -o mesh_incidence_benchmark
#[path = "../src/mesh_topology_queries/adjacency.rs"]
mod adjacency;

use adjacency::Incidence;
use std::collections::HashMap;
use std::hint::black_box;
use std::time::Instant;

enum Index {
    Scan,
    Csr(Incidence),
    Hash(HashMap<u32, Vec<u32>>),
    Sorted(Vec<u64>),
}

impl Index {
    fn sum(&self, triangles: &[[u32; 3]], vertex: u32) -> u64 {
        match self {
            Self::Scan => triangles
                .iter()
                .enumerate()
                .filter(|(_, t)| t.contains(&vertex))
                .map(|(f, _)| f as u64 + 1)
                .sum(),
            Self::Csr(index) => index
                .vertex_faces(vertex)
                .iter()
                .map(|&f| u64::from(f) + 1)
                .sum(),
            Self::Hash(index) => index
                .get(&vertex)
                .into_iter()
                .flatten()
                .map(|&f| u64::from(f) + 1)
                .sum(),
            Self::Sorted(index) => {
                let key = u64::from(vertex) << 32;
                let start = index.partition_point(|&v| v < key);
                index[start..]
                    .iter()
                    .take_while(|&&v| v >> 32 == u64::from(vertex))
                    .map(|&v| u64::from(v as u32) + 1)
                    .sum()
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    let mode = args.get(1).map_or("csr", String::as_str);
    let rows: u32 = args.get(2).map_or("500", String::as_str).parse()?;
    if !(1..=5000).contains(&rows) {
        return Err("rows must be between 1 and 5000".into());
    }
    let count: u32 = args
        .get(3)
        .map_or(if mode == "scan" { "16" } else { "100000" }, String::as_str)
        .parse()?;
    if count == 0 || count > 100_000 || (mode == "scan" && count > 1000) {
        return Err("invalid query count".into());
    }
    let width = 1000u32;
    let vertices = (width + 1) * (rows + 1);
    let mut triangles = Vec::with_capacity((2 * width * rows) as usize);
    for y in 0..rows {
        for x in 0..width {
            let a = y * (width + 1) + x;
            let b = a + 1;
            let c = a + width + 1;
            triangles.push([a, b, c]);
            triangles.push([b, c + 1, c]);
        }
    }
    let start = Instant::now();
    let index = match mode {
        "scan" => Index::Scan,
        "csr" => Index::Csr(Incidence::build(vertices as usize, &triangles, &|| false)?),
        "hash" => {
            let mut index = HashMap::<u32, Vec<u32>>::with_capacity(vertices as usize);
            for (f, t) in triangles.iter().enumerate() {
                for &v in t {
                    index.entry(v).or_default().push(f as u32);
                }
            }
            Index::Hash(index)
        }
        "sort" => {
            let mut index = Vec::with_capacity(triangles.len() * 3);
            for (f, t) in triangles.iter().enumerate() {
                for &v in t {
                    index.push((u64::from(v) << 32) | f as u64);
                }
            }
            index.sort_unstable();
            Index::Sorted(index)
        }
        _ => return Err("mode must be scan, csr, hash or sort".into()),
    };
    let build_ms = start.elapsed().as_secs_f64() * 1000.;
    let mut state = 1234u32;
    let mut checksum = 0u64;
    let mut first_16 = 0u64;
    let start = Instant::now();
    for i in 0..count {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let sum = black_box(index.sum(&triangles, state % vertices));
        checksum += sum;
        if i < 16 {
            first_16 += sum;
        }
    }
    let query_ms = start.elapsed().as_secs_f64() * 1000.;
    println!(
        "mode={mode} faces={} vertices={vertices} build_ms={build_ms:.3} query_ms={query_ms:.3} queries={count} checksum={checksum} first_16={first_16}",
        triangles.len()
    );
    if let Index::Csr(index) = &index {
        println!("index_buffer_bytes={}", index.allocated_bytes());
        // Verify a sample of edge and facet queries against independent scans.
        for selected in [0, triangles.len() / 2, triangles.len() - 1] {
            let [a, b, c] = triangles[selected];
            let mut neighbours = Vec::new();
            for (a, b) in [(a, b), (b, c), (c, a)] {
                let mut actual = Vec::new();
                index.visit_edge_faces(a, b, &|| false, |f| {
                    actual.push(f);
                    Ok(())
                })?;
                let expected: Vec<_> = triangles
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.contains(&a) && t.contains(&b))
                    .map(|(f, _)| f as u32)
                    .collect();
                if actual != expected {
                    return Err("edge scan parity failed".into());
                }
                neighbours.extend(actual.into_iter().filter(|&f| f as usize != selected));
            }
            neighbours.sort_unstable();
            neighbours.dedup();
            let expected: Vec<_> = triangles
                .iter()
                .enumerate()
                .filter(|(f, t)| {
                    *f != selected && t.iter().filter(|v| [a, b, c].contains(v)).count() >= 2
                })
                .map(|(f, _)| f as u32)
                .collect();
            if neighbours != expected {
                return Err("facet scan parity failed".into());
            }
        }
        // Time all three CSR edge lookups per sampled facet; no output allocation.
        let start = Instant::now();
        let mut hits = 0u64;
        for _ in 0..count {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let f = state as usize % triangles.len();
            let [a, b, c] = triangles[f];
            for (a, b) in [(a, b), (b, c), (c, a)] {
                index.visit_edge_faces(a, b, &|| false, |face| {
                    hits += u64::from(face) + 1;
                    Ok(())
                })?;
            }
        }
        println!(
            "three_edges_ms={:.3} queries={count} checksum={}",
            start.elapsed().as_secs_f64() * 1000.,
            black_box(hits)
        );
    }
    Ok(())
}
