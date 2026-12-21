//! Standalone, offline IFC4 semantic inspection (no proprietary CAD runtime).
use solidcraft_kernel::ifc::{MAX_IFC_BYTES, parse_ifc4};
use std::fs::File;
use std::io::{self, Read};
use std::process::ExitCode;

fn inspect() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let path = args.next().ok_or("Usage: nodes-ifc INPUT.ifc")?;
    if args.next().is_some() {
        return Err("Usage: nodes-ifc INPUT.ifc".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_IFC_BYTES as u64 {
        return Err("IFC input must be a regular file of at most 8 MiB.".into());
    }
    let mut input = Vec::new();
    file.take(MAX_IFC_BYTES as u64 + 1)
        .read_to_end(&mut input)
        .map_err(|e| e.to_string())?;
    if input.len() > MAX_IFC_BYTES {
        return Err("IFC input exceeds 8 MiB.".into());
    }
    let text = std::str::from_utf8(&input).map_err(|e| e.to_string())?;
    let document = parse_ifc4(text)?;
    serde_json::to_writer_pretty(io::stdout().lock(), &document).map_err(|e| e.to_string())?;
    Ok(())
}

fn main() -> ExitCode {
    match inspect() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
