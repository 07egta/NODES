//! Geometry-only round trip of an existing native 3DM file for an external oracle.
use nodes::export_3dm::write_scene;
use nodes::import::{parse_3dm, parse_3dm_breps};
use std::error::Error;
use std::path::Path;
use std::sync::Arc;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [route, input, output] = args.as_slice() else {
        return Err("usage: rhino_native_fixture_roundtrip mesh|brep INPUT OUTPUT".into());
    };
    let output = Path::new(output);
    if output.exists() {
        return Err("output must not exist".into());
    }
    let bytes = std::fs::read(input)?;
    let (size, summary) = match route.to_str() {
        Some("mesh") => {
            let mesh = parse_3dm(&bytes, &|| false)?;
            write_scene(output, &[mesh], &[])?
        }
        Some("brep") => {
            let bodies = parse_3dm_breps(&bytes, &|| false)?;
            let breps: Vec<_> = bodies.into_iter().map(Arc::new).collect();
            write_scene(output, &[], &breps)?
        }
        _ => return Err("unknown route".into()),
    };
    println!("{size} bytes; {summary:?}");
    if summary.total_written() != 1
        || summary.meshes_skipped != 0
        || summary.breps_skipped != 0
        || !summary.warnings.is_empty()
    {
        return Err("expected one geometry with no export warnings".into());
    }
    Ok(())
}
