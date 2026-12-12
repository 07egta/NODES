//! Developer-only probe: distinguish the Rhino codec's IR from NODES geometry APIs.
use cadmpeg_codec_rhino::RhinoCodec;
use cadmpeg_ir::codec::{Codec, DecodeOptions};
use nodes::export_3dm::write_scene;
use nodes::import::{parse_3dm, parse_3dm_brep_scene};
use serde_json::{Value, json};
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

fn codec_inventory(bytes: &[u8]) -> Value {
    match RhinoCodec.decode(&mut Cursor::new(bytes), &DecodeOptions::default()) {
        Ok(decoded) => {
            let m = &decoded.ir().model;
            json!({
                "points": m.points.len(),
                "curves": m.curves.len(),
                "surfaces": m.surfaces.len(),
                "bodies": m.bodies.len(),
                "tessellations": m.tessellations.len(),
            })
        }
        Err(error) => json!({"error": error.to_string()}),
    }
}

fn probe(bytes: &[u8], dir: &Path) -> Value {
    let mesh = match parse_3dm(bytes, &|| false) {
        Ok(mesh) => {
            let vertices = mesh.vertices.len();
            let triangles = mesh.triangles.len();
            match write_scene(&dir.join("mesh.3dm"), &[mesh], &[]) {
                Ok((_, summary)) => json!({
                    "import": "accepted", "vertices": vertices, "triangles": triangles,
                    "written": summary.total_written(), "warnings": summary.warnings,
                }),
                Err(error) => json!({"import": "accepted", "export_error": error}),
            }
        }
        Err(error) => json!({"import": "rejected", "error": error}),
    };
    let brep = match parse_3dm_brep_scene(bytes, &|| false) {
        Ok(scene) => {
            let metrics: Vec<_> = scene
                .breps
                .iter()
                .map(|b| {
                    json!({
                        "faces": b.face_count(), "edges": b.edge_count(),
                        "closed": b.is_closed(), "volume": b.volume(),
                    })
                })
                .collect();
            let bodies: Vec<_> = scene.breps.into_iter().map(Arc::new).collect();
            match write_scene(&dir.join("brep.3dm"), &[], &bodies) {
                Ok((_, summary)) => json!({
                    "import": "accepted", "metrics": metrics,
                    "import_warnings": scene.warnings, "written": summary.total_written(),
                    "export_warnings": summary.warnings,
                }),
                Err(error) => json!({"import": "accepted", "export_error": error,
                    "metrics": metrics, "import_warnings": scene.warnings}),
            }
        }
        Err(error) => json!({"import": "rejected", "error": error}),
    };
    json!({"codec_inventory": codec_inventory(bytes), "mesh": mesh, "brep": brep})
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err("usage: rhino_free_geometry_audit INPUT.3dm NEW_OUTPUT_DIRECTORY".into());
    }
    let bytes = std::fs::read(&args[0])?;
    let dir = Path::new(&args[1]);
    std::fs::create_dir(dir)?;
    let result = probe(&bytes, dir);
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}
