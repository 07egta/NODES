//! Offline image export: separate from the NODES GUI and GPU scheduler.
use nodes::graph_api;
use nodes::image_export::{self, Background, Options, View};
use nodes::model::{NodeKind, Value};
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

const HELP: &str = "\
nodes-render PROJECT.morph OUTPUT.png WIDTH HEIGHT [options]\n\
  --samples 1|2|4       samples per axis (default 2)\n\
  --transparent         straight-alpha PNG (default white background)\n\
  --view iso|top|front|right (default iso)\n\
  --memory-mib N        export payload budget, 1..512 (default 64)\n\
  --tile N              max tile side, 16..512 (default 256)\n\
  --timeout-ms N        cooperative evaluation + export deadline (default 300000)\n\
Explicit enabled Output nodes must contain nonempty Mesh values.\n\
CPU orthographic mesh illustration; no material, lighting or viewport effects.\n";

fn number(value: &OsString) -> Result<usize, String> {
    value
        .to_str()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "Expected an unsigned integer.".into())
}

fn run(args: &[OsString]) -> Result<image_export::Report, String> {
    if args.len() < 4 {
        return Err(HELP.into());
    }
    let input = Path::new(&args[0]);
    let destination = Path::new(&args[1]);
    if input == destination
        || matches!((std::fs::canonicalize(input), std::fs::canonicalize(destination)),
            (Ok(a), Ok(b)) if a == b)
    {
        return Err("Image destination must differ from the source project.".into());
    }
    let mut options = Options {
        width: number(&args[2])?,
        height: number(&args[3])?,
        ..Options::default()
    };
    let mut timeout = Duration::from_secs(300);
    let mut i = 4;
    while i < args.len() {
        let flag = args[i].to_str().ok_or("Invalid option.")?;
        i += 1;
        if flag == "--transparent" {
            options.background = Background::Transparent;
            continue;
        }
        let value = args.get(i).ok_or("Missing option value.")?;
        i += 1;
        match flag {
            "--samples" => options.samples = number(value)?,
            "--tile" => options.tile_side = number(value)?,
            "--memory-mib" => {
                options.memory_bytes = number(value)?
                    .checked_mul(1024 * 1024)
                    .ok_or("Memory budget overflow.")?;
            }
            "--timeout-ms" => timeout = Duration::from_millis(number(value)? as u64),
            "--view" => {
                options.view = match value.to_str() {
                    Some("iso") => View::Isometric,
                    Some("top") => View::Top,
                    Some("front") => View::Front,
                    Some("right") => View::Right,
                    _ => return Err("Unknown view.".into()),
                };
            }
            _ => return Err(format!("Unknown option: {flag}")),
        }
    }
    let started = Instant::now();
    let cancel = || started.elapsed() >= timeout;
    let project = graph_api::load_safe(input)?;
    let evaluation = graph_api::evaluate(&project.graph, &cancel)?;
    if evaluation.cancelled || cancel() {
        return Err("Image export cancelled or evaluation timed out.".into());
    }
    let mut meshes = Vec::new();
    for node in &project.graph.nodes {
        if node.kind != NodeKind::Output {
            continue;
        }
        if node.off {
            return Err(format!("Output {} is disabled.", node.id));
        }
        let tree = evaluation
            .outputs
            .get(&node.id)
            .ok_or_else(|| format!("Output {} has no evaluation.", node.id))?
            .as_ref()
            .map_err(|e| format!("Output {}: {e}", node.id))?;
        if tree.item_count() == 0 {
            return Err(format!("Output {} is empty.", node.id));
        }
        for value in tree.branches.values().flatten() {
            match value {
                Value::Mesh(mesh) => meshes.push(mesh.as_ref()),
                _ => {
                    return Err(format!(
                        "Output {} requires explicit mesh conversion.",
                        node.id
                    ));
                }
            }
        }
    }
    if meshes.is_empty() {
        return Err("Connect meshes to explicit Output nodes.".into());
    }
    // Reject failed unrelated nodes as well: never publish a partial evaluation.
    if project
        .graph
        .nodes
        .iter()
        .any(|n| !matches!(evaluation.outputs.get(&n.id), Some(Ok(_))))
    {
        return Err("Graph evaluation contains failed or missing node results.".into());
    }
    image_export::save_meshes_png(destination, &meshes, options, cancel)
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && matches!(args[0].to_str(), Some("--help" | "-h")) {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    match run(&args) {
        Ok(report) => {
            println!(
                "{}",
                serde_json::json!({
                    "ok": true,
                    "format": "png",
                    "renderer": "cpu_mesh_orthographic",
                    "width": report.width,
                    "height": report.height,
                    "triangles": report.triangles,
                    "tile_side": report.tile_side,
                    "tile_count": report.tile_count,
                    "estimated_peak_export_bytes": report.estimated_peak_bytes
                })
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", serde_json::json!({"ok": false, "error": error}));
            ExitCode::FAILURE
        }
    }
}
