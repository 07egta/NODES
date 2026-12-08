//! Independent CLI: explicit opt-in, no GUI state or GPU initialization.
mod render;

use image::ImageEncoder;
use nodes::graph_api;
use nodes::model::{NodeKind, Value};
use nodes::persistence::save_bytes_atomic;
use render::{Options, Scene, SurfaceFactors};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

const HELP: &str = "\
nodes-pbr-reference reference OUTPUT.png [settings.json]\n\
nodes-pbr-reference project PROJECT.morph OUTPUT.png [settings.json]\n\
独立した CPU 参照レンダラー。明示的 Output の Mesh のみ対応。\n\
設定 JSON: version, options, default_material, materials, timeout_ms。\n\
詳細: docs/development/OFFLINE_PBR_REFERENCE.md\n";
const MAX_SETTINGS_BYTES: usize = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    node_id: u64,
    factors: SurfaceFactors,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    version: u32,
    options: Options,
    default_material: Option<SurfaceFactors>,
    materials: Vec<Binding>,
    timeout_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            options: Options::default(),
            default_material: None,
            materials: Vec::new(),
            timeout_ms: 300_000,
        }
    }
}

impl Settings {
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_SETTINGS_BYTES {
            return Err("Settings exceed 64 KiB.".into());
        }
        let settings: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if settings.version != 1
            || !(1..=300_000).contains(&settings.timeout_ms)
            || settings.materials.len() > 4096
        {
            return Err("Unsupported settings version or limits exceeded.".into());
        }
        settings.bindings()?;
        Ok(settings)
    }

    fn bindings(&self) -> Result<BTreeMap<u64, SurfaceFactors>, String> {
        let mut bindings = BTreeMap::new();
        for b in &self.materials {
            if bindings.insert(b.node_id, b.factors).is_some() {
                return Err(format!("Duplicate material binding: {}", b.node_id));
            }
        }
        Ok(bindings)
    }
}

fn read_settings(path: &Path) -> Result<Settings, String> {
    if !fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err("Settings must be a regular file.".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Settings must be a regular file.".into());
    }
    let mut bytes = Vec::new();
    file.take((MAX_SETTINGS_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Settings::decode(&bytes)
}

fn different(source: &Path, destination: &Path) -> Result<(), String> {
    if source == destination
        || matches!(
            (fs::canonicalize(source), fs::canonicalize(destination)),
            (Ok(a), Ok(b)) if a == b
        )
    {
        Err("Image destination must differ from every input file.".into())
    } else {
        Ok(())
    }
}

fn project_scene(
    path: &Path,
    settings: &Settings,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Scene, String> {
    let project = graph_api::load_safe(path)?;
    if cancel() {
        return Err("Rendering cancelled.".into());
    }
    let evaluated = graph_api::evaluate(&project.graph, cancel)?;
    if evaluated.cancelled || cancel() {
        return Err("Graph evaluation cancelled.".into());
    }
    // As in the existing mesh image-export draft, do not publish a partial
    // graph evaluation or implicitly convert exact CAD geometry.
    if project
        .graph
        .nodes
        .iter()
        .any(|node| !matches!(evaluated.outputs.get(&node.id), Some(Ok(_))))
    {
        return Err("Graph contains failed or missing node results.".into());
    }
    let mut bindings = settings.bindings()?;
    let mut scene = Scene::default();
    for node in &project.graph.nodes {
        if cancel() {
            return Err("Rendering cancelled.".into());
        }
        if node.kind != NodeKind::Output {
            continue;
        }
        if node.off {
            return Err(format!("Output {} is disabled.", node.id));
        }
        let factors = bindings
            .remove(&node.id)
            .or(settings.default_material)
            .unwrap_or_default();
        let tree = evaluated
            .outputs
            .get(&node.id)
            .ok_or_else(|| format!("Output {} has no result.", node.id))?
            .as_ref()
            .map_err(|e| format!("Output {}: {e}", node.id))?;
        if tree.item_count() == 0 {
            return Err(format!("Output {} is empty.", node.id));
        }
        for value in tree.branches.values().flatten() {
            if cancel() {
                return Err("Rendering cancelled.".into());
            }
            match value {
                Value::Mesh(mesh) => scene.add_mesh(mesh.as_ref(), factors)?,
                _ => return Err(format!("Output {} requires explicit Mesh.", node.id)),
            }
        }
    }
    if !bindings.is_empty() {
        return Err("Material binding does not refer to an Output node.".into());
    }
    if scene.triangle_count() == 0 {
        return Err("No explicit nonempty Mesh Output.".into());
    }
    Ok(scene)
}

fn png_bytes(pixels: &[u8], options: Options) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            pixels,
            options.width as u32,
            options.height as u32,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn save_png(
    path: &Path,
    pixels: &[u8],
    options: Options,
    cancel: impl Fn() -> bool,
) -> Result<usize, String> {
    if cancel() {
        return Err("Rendering cancelled before encoding.".into());
    }
    let bytes = png_bytes(pixels, options)?;
    if cancel() {
        return Err("Rendering cancelled before saving.".into());
    }
    // Atomic publication is deliberately not interruptible once it starts.
    save_bytes_atomic(path, &bytes)?;
    Ok(bytes.len())
}

fn fingerprint(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
    });
    format!("{hash:016x}")
}

fn run(args: &[OsString]) -> Result<serde_json::Value, String> {
    let (source, destination, config) = match args {
        [mode, out] if mode == "reference" => (None, Path::new(out), None),
        [mode, out, config] if mode == "reference" => {
            (None, Path::new(out), Some(Path::new(config)))
        }
        [mode, source, out] if mode == "project" => {
            (Some(Path::new(source)), Path::new(out), None)
        }
        [mode, source, out, config] if mode == "project" => (
            Some(Path::new(source)),
            Path::new(out),
            Some(Path::new(config)),
        ),
        _ => return Err(HELP.into()),
    };
    if let Some(source) = source {
        different(source, destination)?;
    }
    if let Some(config) = config {
        different(config, destination)?;
    }
    let settings = match config {
        Some(path) => read_settings(path)?,
        None => Settings::default(),
    };
    let started = Instant::now();
    let deadline = Duration::from_millis(settings.timeout_ms);
    let cancel = || started.elapsed() >= deadline;
    let scene = match source {
        Some(path) => project_scene(path, &settings, &cancel)?,
        None => {
            if settings.default_material.is_some() || !settings.materials.is_empty() {
                return Err("Reference scene has fixed material assignments.".into());
            }
            render::reference_scene()?
        }
    };
    let render_start = Instant::now();
    let pixels = render::render(&scene, settings.options, cancel)?;
    let render_ms = render_start.elapsed().as_secs_f64() * 1000.0;
    let png_start = Instant::now();
    let png_size = save_png(destination, &pixels, settings.options, cancel)?;
    let png_ms = png_start.elapsed().as_secs_f64() * 1000.0;
    Ok(serde_json::json!({
        "ok": true,
        "renderer": "cpu_pbr_reference_v1",
        "width": settings.options.width,
        "height": settings.options.height,
        "samples_per_pixel": settings.options.samples * settings.options.samples,
        "triangles": scene.triangle_count(),
        "rgba_bytes": pixels.len(),
        "png_bytes": png_size,
        "raw_rgba_fnv1a64": fingerprint(&pixels),
        "render_ms": render_ms,
        "encode_and_save_ms": png_ms,
        "total_ms": started.elapsed().as_secs_f64() * 1000.0,
        "gpu_used": false,
        "color": "linear_srgb_reinhard_then_srgb_straight_alpha"
    }))
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && matches!(args[0].to_str(), Some("--help" | "-h")) {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    match run(&args) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", serde_json::json!({"ok": false, "error": error}));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn strict_settings_and_duplicate_assignments() {
        assert!(Settings::decode(br#"{"version":2}"#).is_err());
        assert!(Settings::decode(br#"{"unknown":true}"#).is_err());
        assert!(Settings::decode(br#"{"timeout_ms":0}"#).is_err());
        assert!(Settings::decode(&vec![b' '; MAX_SETTINGS_BYTES + 1]).is_err());
        assert!(
            Settings::decode(
                br#"{"materials":[{"node_id":1,"factors":{}},{"node_id":1,"factors":{}}]}"#
            )
            .is_err()
        );
        assert!(Settings::decode(br#"{"options":{"samples":2}}"#).is_ok());
    }

    #[test]
    fn png_roundtrip_dimensions_and_channels() {
        let opt = Options {
            width: 2,
            height: 1,
            ..Options::default()
        };
        let pixels = [188, 0, 0, 128, 0, 0, 0, 0];
        let png = png_bytes(&pixels, opt).unwrap();
        let decoded = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        assert_eq!(decoded.dimensions(), (2, 1));
        assert_eq!(decoded.as_raw(), &pixels);
        assert_eq!(fingerprint(b"hello"), "a430d84680aabd0b");
    }

    #[test]
    fn cancellation_before_publish_keeps_existing_bytes() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-pbr-reference-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("existing.png");
        fs::write(&path, b"old").unwrap();
        let opt = Options {
            width: 1,
            height: 1,
            ..Options::default()
        };
        let polls = Cell::new(0);
        let result = save_png(&path, &[0, 0, 0, 255], opt, || {
            polls.set(polls.get() + 1);
            polls.get() == 2
        });
        let after = fs::read(&path).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(result.is_err());
        assert_eq!(after, b"old");
    }
}
