//! Native command-line SVG exchange without a browser or external renderer.
use nodes::svg_io::{MAX_SVG_BYTES, encode_svg, parse_svg};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

fn read_svg(path: &Path) -> Result<Vec<u8>, String> {
    let initial = std::fs::metadata(path).map_err(|e| format!("SVG: {e}"))?;
    if !initial.is_file() || initial.len() > MAX_SVG_BYTES as u64 {
        return Err("SVG: not a regular file or exceeds the 8 MiB limit".into());
    }
    let file = File::open(path).map_err(|e| format!("SVG: {e}"))?;
    let metadata = file.metadata().map_err(|e| format!("SVG: {e}"))?;
    if !metadata.is_file() || metadata.len() > MAX_SVG_BYTES as u64 {
        return Err("SVG: not a regular file or exceeds the 8 MiB limit".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_SVG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("SVG: {e}"))?;
    if bytes.len() > MAX_SVG_BYTES {
        return Err("SVG: input byte limit".into());
    }
    Ok(bytes)
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [command, input, output] if command == "--roundtrip" => {
            let bytes = read_svg(Path::new(input))?;
            let doc = parse_svg(&bytes, &|| false)?;
            let text = encode_svg(&doc, &|| false)?;
            nodes::persistence::save_bytes_atomic(Path::new(output), text.as_bytes())
        }
        [command, input] if command == "--inspect" => {
            let bytes = read_svg(Path::new(input))?;
            let doc = parse_svg(&bytes, &|| false)?;
            let [width, height] = doc.dimensions_mm();
            let paths = doc.curves_mm(&|| false)?;
            let subpaths = paths.iter().map(|p| p.subpaths.len()).sum::<usize>();
            let spans = paths
                .iter()
                .flat_map(|p| &p.subpaths)
                .map(|p| p.spans.len())
                .sum::<usize>();
            let closed = paths
                .iter()
                .flat_map(|p| &p.subpaths)
                .filter(|p| p.closed)
                .count();
            println!(
                "width_mm={width} height_mm={height} paths={} subpaths={subpaths} closed={closed} nurbs_spans={spans}",
                paths.len()
            );
            Ok(())
        }
        _ => Err(
            "Usage: nodes-svg --roundtrip INPUT.svg OUTPUT.svg | nodes-svg --inspect INPUT.svg"
                .into(),
        ),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
