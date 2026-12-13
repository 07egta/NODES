//! Developer-only probe: production geometry import -> production 3DM export.
//! No metadata is copied from the input by this adapter.
use nodes::export_3dm::write_scene;
use nodes::import::{parse_3dm, parse_3dm_brep_scene};
use std::path::Path;
use std::sync::Arc;

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 3 {
        return Err(
            "usage: rhino_attribute_roundtrip <mesh|brep> <input.3dm> <new-output.3dm>".into(),
        );
    }
    let input = Path::new(&args[1]);
    let output = Path::new(&args[2]);
    if output.exists() || input == output {
        return Err("refusing to overwrite an existing archive".into());
    }
    let bytes = std::fs::read(input).map_err(|e| e.to_string())?;
    let (meshes, breps) = match args[0].to_str() {
        Some("mesh") => (vec![parse_3dm(&bytes, &|| false)?], Vec::new()),
        Some("brep") => {
            let scene = parse_3dm_brep_scene(&bytes, &|| false)?;
            if !scene.warnings.is_empty() || scene.breps.len() != 1 {
                return Err(format!(
                    "expected one B-rep without import warnings: {:?}",
                    scene.warnings
                ));
            }
            (Vec::new(), scene.breps.into_iter().map(Arc::new).collect())
        }
        _ => return Err("unknown geometry kind".into()),
    };
    let (size, summary) = write_scene(output, &meshes, &breps)?;
    eprintln!("bytes={size}, summary={summary:?}");
    let skipped = summary.meshes_skipped + summary.breps_skipped;
    if summary.total_written() != 1 || skipped != 0 {
        return Err("expected exactly one written object, no skipped geometry".into());
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
