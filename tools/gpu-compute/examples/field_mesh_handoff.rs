//! Export a fully checked sampled sphere to the production CPU mesher fixture.
#[path = "field_mesh_handoff/cube.rs"]
mod cube;

use cube::{Cube, side};
use nodes_gpu_compute::{
    Failure, GpuEngine,
    fields::{Field, Grid, GridOptions, Primitive, sample_closed_grid},
};
use std::{
    fs::OpenOptions,
    io::{BufReader, BufWriter},
    sync::atomic::AtomicBool,
    time::Instant,
};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let backend = match args.next().as_deref() {
        Some("--cpu") => None,
        Some("--dx12") => Some(wgpu::Backends::DX12),
        Some("--vulkan") => Some(wgpu::Backends::VULKAN),
        _ => return Err("usage: field_mesh_handoff --cpu|--dx12|--vulkan FILE".into()),
    };
    let path = args.next().ok_or("missing output path")?;
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let extent = 2.3;
    let resolution = 32;
    let side = side(extent, resolution)?;
    let pitch = 2.0 * extent / resolution as f64;
    let grid = Grid {
        origin: [-extent - pitch * 0.5; 3],
        step: [pitch; 3],
        dims: [side; 3],
    };
    let tile = 4093;
    let mut engine = backend
        .map(|backend| GpuEngine::new(backend, tile, tile as u64 * 64 + 64))
        .transpose()
        .map_err(|e| format!("requested physical GPU unavailable: {e:?}"))?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(grid.sample_count().map_err(|e| format!("{e:?}"))?)
        .map_err(|_| "field fixture exceeds host memory")?;
    let start = Instant::now();
    let report = sample_closed_grid(
        grid,
        Field::Primitive {
            kind: Primitive::Sphere,
            center: [0.0; 3],
            size: 1.17,
        },
        GridOptions {
            tile_samples: tile,
            ..Default::default()
        },
        1024 * 1024,
        engine.as_mut(),
        &AtomicBool::new(false),
        |offset, tile| {
            if offset != values.len() {
                return Err(Failure::InvalidOutput);
            }
            values.extend_from_slice(tile);
            Ok(())
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    if backend.is_some() && (report.fallback_tiles != 0 || report.verified_tiles == 0) {
        return Err(format!("hardware verification did not pass: {report:?}"));
    }
    println!(
        "field_handoff total_ms={:.3} adapter={:?} {report:?}",
        start.elapsed().as_secs_f64() * 1000.0,
        engine.as_ref().map(GpuEngine::adapter_info)
    );
    let cube = Cube::new(extent, resolution, values)?;
    // No replacement of an existing fixture. The reader validates the header,
    // length, shell, finite values and absence of trailing bytes.
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    cube.write(BufWriter::new(file)).map_err(|e| e.to_string())?;
    let decoded = Cube::read(BufReader::new(
        std::fs::File::open(path).map_err(|e| e.to_string())?,
    ))?;
    let point = [-extent + (resolution as f64 / 2.0 - 0.5) * pitch; 3];
    if decoded.at(point)? >= 0.0 {
        return Err("expected sphere interior".into());
    }
    Ok(())
}
