//! Run with cargo run --release --example stl_obj_io_benchmark -- 100000 binary
//! Measures end-to-end public export and file import separately. One case per
//! process makes peak RSS measurement with external tools unambiguous.
use nodes::import::{MAX_IMPORT_BYTES, read_file};
use nodes::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use nodes::stl_export::{OutputFormat, write_bodies};
use std::path::PathBuf;
use std::time::Instant;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn grid(faces: usize) -> Mesh {
    const WIDTH: usize = 200;
    let height = faces / (2 * WIDTH);
    let mut vertices = Vec::with_capacity((WIDTH + 1) * (height + 1));
    for y in 0..=height {
        for x in 0..=WIDTH {
            vertices.push([x as f64, y as f64, 0.]);
        }
    }
    let mut triangles = Vec::with_capacity(faces);
    for y in 0..height {
        for x in 0..WIDTH {
            let a = (y * (WIDTH + 1) + x) as u32;
            let b = a + 1;
            let c = a + (WIDTH + 1) as u32;
            let d = c + 1;
            triangles.extend_from_slice(&[[a, b, d], [a, d, c]]);
        }
    }
    Mesh {
        vertices,
        triangles,
    }
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let faces = args
        .next()
        .unwrap_or_else(|| "100000".into())
        .parse::<usize>()
        .map_err(|e| e.to_string())?;
    let format = match args.next().as_deref().unwrap_or("binary") {
        "binary" => OutputFormat::StlBinary,
        "ascii" => OutputFormat::StlAscii,
        "obj" => OutputFormat::Obj,
        _ => return Err("format must be binary, ascii or obj".into()),
    };
    if faces == 0 || faces > 2_000_000 || !faces.is_multiple_of(400) {
        return Err("faces must be a positive multiple of 400, at most 2000000".into());
    }
    let mesh = grid(faces);
    let vertices = mesh.vertices.len();
    let directory = std::env::temp_dir().join(format!("nodes-io-bench-{}", std::process::id()));
    std::fs::create_dir(&directory).map_err(|e| e.to_string())?;
    let temp = TempDir(directory);
    let path = temp.0.join(format!("grid.{}", format.extension()));
    let start = Instant::now();
    let summary = write_bodies(format, &path, std::slice::from_ref(&mesh), false)?;
    let export_ms = start.elapsed().as_secs_f64() * 1000.;
    if summary.triangles != faces {
        return Err("export triangle count mismatch".into());
    }
    let bytes = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    println!(
        "format={format:?},faces={faces},vertices={vertices},bytes={bytes},export_ms={export_ms:.3}"
    );
    // The application deliberately enforces stricter limits on import than
    // export. Large export-only cases are reported, not treated as round trips.
    if faces > MAX_TRIANGLES || vertices > MAX_VERTICES || bytes > MAX_IMPORT_BYTES {
        println!("import=skipped (existing application limits)");
        return Ok(());
    }

    let path = path.to_str().ok_or("non-UTF-8 temp path")?;
    let start = Instant::now();
    let imported = read_file(path, &|| false)?;
    let import_ms = start.elapsed().as_secs_f64() * 1000.;
    if imported.vertices.len() != vertices || imported.triangles.len() != faces {
        return Err("roundtrip count mismatch".into());
    }
    // Import renumbers vertices in order of first use; compare actual ordered
    // facet coordinates, not indices. All grid coordinates are exact in f32.
    for (before, after) in mesh.triangles.iter().zip(&imported.triangles) {
        let expected = before.map(|i| mesh.vertices[i as usize]);
        let actual = after.map(|i| imported.vertices[i as usize]);
        if expected != actual {
            return Err("roundtrip facet coordinate mismatch".into());
        }
    }
    println!("import_ms={import_ms:.3},roundtrip=exact");
    Ok(())
}
