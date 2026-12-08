//! Measure the shared synchronous prepared-mesh export boundary in a fresh process.

use nodes::model::Mesh;
use nodes::stl_export::{OutputFormat, write_bodies_colored};
use std::error::Error;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

type BenchResult<T> = Result<T, Box<dyn Error>>;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> io::Result<Self> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-export-boundary-{}-{now}",
            std::process::id()
        ));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy)]
struct Memory {
    resident_bytes: u64,
    peak_resident_bytes: u64,
}

#[cfg(target_os = "linux")]
fn memory() -> io::Result<Memory> {
    let status = fs::read_to_string("/proc/self/status")?;
    let read_kib = |key: &str| -> io::Result<u64> {
        let line = status
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .ok_or_else(|| io::Error::other(format!("missing {key}")))?;
        let mut fields = line.split_whitespace();
        let kib: u64 = fields
            .next()
            .ok_or_else(|| io::Error::other("missing memory value"))?
            .parse()
            .map_err(io::Error::other)?;
        if fields.next() != Some("kB") {
            return Err(io::Error::other("unexpected /proc memory unit"));
        }
        kib.checked_mul(1024)
            .ok_or_else(|| io::Error::other("memory counter overflow"))
    };
    Ok(Memory {
        resident_bytes: read_kib("VmRSS:")?,
        peak_resident_bytes: read_kib("VmHWM:")?,
    })
}

#[cfg(windows)]
fn memory() -> io::Result<Memory> {
    use std::ffi::c_void;

    // PROCESS_MEMORY_COUNTERS from the Windows SDK. The pseudo-handle
    // returned by GetCurrentProcess needs no CloseHandle.
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        #[link_name = "GetCurrentProcess"]
        fn get_current_process() -> *mut c_void;
    }
    #[link(name = "psapi")]
    unsafe extern "system" {
        #[link_name = "GetProcessMemoryInfo"]
        fn get_process_memory_info(
            process: *mut c_void,
            counters: *mut Counters,
            size: u32,
        ) -> i32;
    }

    let size = std::mem::size_of::<Counters>() as u32;
    let mut counters = Counters {
        cb: size,
        ..Counters::default()
    };
    // SAFETY: the current-process pseudo-handle is valid; the writable
    // repr(C) buffer has the SDK layout and size for this architecture.
    if unsafe { get_process_memory_info(get_current_process(), &mut counters, size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Memory {
        resident_bytes: counters.working_set_size as u64,
        peak_resident_bytes: counters.peak_working_set_size as u64,
    })
}

#[cfg(not(any(target_os = "linux", windows)))]
fn memory() -> io::Result<Memory> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "peak memory probe is available on Windows and Linux",
    ))
}

// Two disjoint open, planar, indexed grids with exactly 2 * side^2 triangles
// total. Integral coordinates avoid f32 precision collapse in binary STL.
fn grid(side: u32, x_offset: u32) -> Mesh {
    let rows = side / 2;
    let stride = side + 1;
    let mut vertices = Vec::with_capacity(((rows + 1) * stride) as usize);
    let mut triangles = Vec::with_capacity((2 * side * rows) as usize);
    for y in 0..=rows {
        for x in 0..=side {
            vertices.push([f64::from(x + x_offset), f64::from(y), 0.]);
        }
    }
    for y in 0..rows {
        for x in 0..side {
            let a = y * stride + x;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            triangles.extend([[a, b, d], [a, d, c]]);
        }
    }
    Mesh {
        vertices,
        triangles,
    }
}

fn run_case(format_name: &str, side: u32, mode: &str) -> BenchResult<serde_json::Value> {
    let format = match format_name {
        "stl" => OutputFormat::StlBinary,
        "obj" => OutputFormat::Obj,
        "ply" => OutputFormat::Ply,
        _ => return Err("format must be stl, obj, or ply".into()),
    };
    let separate = match mode {
        "combined" => false,
        "split" => true,
        _ => return Err("mode must be combined or split".into()),
    };
    if !(2..=448).contains(&side) || !side.is_multiple_of(2) {
        return Err("side must be an even integer between 2 and 448".into());
    }

    let scratch = Scratch::new()?;
    let path = scratch.0.join(format!("result.{}", format.extension()));
    let bodies = [grid(side, 0), grid(side, side + 2)];
    let triangles: usize = bodies.iter().map(|mesh| mesh.triangles.len()).sum();
    let vertices: usize = bodies.iter().map(|mesh| mesh.vertices.len()).sum();
    assert_eq!(triangles, 2 * (side as usize).pow(2));

    let before = memory()?;
    let start = Instant::now();
    let result = write_bodies_colored(format, &path, &bodies, separate, false);
    let elapsed = start.elapsed();
    let after = memory()?;
    let summary = result.map_err(|error| error.to_string())?;

    // Evidence checks are outside the timed and sampled boundary.
    assert_eq!(summary.triangles, triangles);
    assert_eq!(summary.files.len(), if separate { 2 } else { 1 });
    assert_eq!(fs::read_dir(&scratch.0)?.count(), summary.files.len());
    let mut output_bytes = 0u64;
    for file in &summary.files {
        assert_eq!(file.parent(), Some(scratch.0.as_path()));
        let bytes = fs::metadata(file)?.len();
        assert!(bytes > 0);
        if format == OutputFormat::StlBinary {
            let faces = if separate { triangles / 2 } else { triangles };
            assert_eq!(bytes, 84 + 50 * faces as u64);
        }
        output_bytes += bytes;
    }
    let elapsed_ms = elapsed.as_secs_f64() * 1000.;
    Ok(serde_json::json!({
        "sha": std::env::var("NODES_BENCH_SHA").ok(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "debug_assertions": cfg!(debug_assertions),
        "format": format_name,
        "mode": mode,
        "side": side,
        "input_vertices": vertices,
        "input_triangles": triangles,
        "files": summary.files.len(),
        "output_bytes": output_bytes,
        "elapsed_ms": elapsed_ms,
        "rss_before_bytes": before.resident_bytes,
        "rss_after_bytes": after.resident_bytes,
        "process_peak_before_bytes": before.peak_resident_bytes,
        "process_peak_after_bytes": after.peak_resident_bytes,
        "new_process_high_water_bytes": after.peak_resident_bytes.saturating_sub(before.peak_resident_bytes),
        "sync_ui_block_proxy_ms": elapsed_ms,
        "elapsed_60hz_frame_intervals": elapsed.as_secs_f64() * 60.,
        "actual_gui_latency_measured": false
    }))
}

fn main() -> BenchResult<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [format, side, mode] = args.as_slice() else {
        return Err("usage: large_export_boundary_benchmark <stl|obj|ply> <even-side> <combined|split>".into());
    };
    println!("{}", run_case(format, side.parse()?, mode)?);
    Ok(())
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests {
    use super::*;

    #[test]
    fn tiny_matrix_checks_boundary_and_evidence() {
        for format in ["stl", "obj", "ply"] {
            for mode in ["combined", "split"] {
                let result = run_case(format, 4, mode).unwrap();
                assert_eq!(result["input_triangles"].as_u64(), Some(32));
                assert!(result["output_bytes"].as_u64().unwrap() > 0);
                assert!(result["process_peak_after_bytes"].as_u64().unwrap() > 0);
                assert_eq!(result["actual_gui_latency_measured"].as_bool(), Some(false));
            }
        }
    }
}
