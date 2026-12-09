//! Read-only console adapter for analytic scan recognition. The existing XYZ
//! parser is reused without modification; only bounded report previews are printed.
use super::{CliError, PREVIEW_ITEMS, problem};
use nodes::point_cloud;
use nodes::scan_recognition::{self, Primitive, RecognitionOptions};
use serde_json::{Value as Json, json};
use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

const MAX_SCAN_BYTES: usize = 128 * 1024 * 1024;

fn primitive_json(primitive: Primitive) -> Json {
    match primitive {
        Primitive::Plane { origin, normal } => {
            json!({"kind": "plane", "origin": origin, "normal": normal})
        }
        Primitive::Cylinder {
            origin,
            axis,
            radius,
        } => {
            json!({"kind": "cylinder", "axis_origin": origin, "axis": axis, "radius": radius})
        }
        Primitive::Sphere { center, radius } => {
            json!({"kind": "sphere", "center": center, "radius": radius})
        }
    }
}

pub(super) fn run(
    path: &Path,
    tolerance: &OsStr,
    budget: Option<Duration>,
) -> Result<Json, CliError> {
    let tolerance = tolerance
        .to_str()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|t| (1e-9..=1e6).contains(t))
        .ok_or_else(|| {
            problem(
                "usage",
                "Tolerance must be a finite distance between 1e-9 and 1e6.",
            )
        })?;
    let metadata = std::fs::metadata(path).map_err(|e| problem("scan_io", e.to_string()))?;
    if !metadata.is_file() {
        return Err(problem("scan_io", "Scan must be a regular XYZ file."));
    }
    if metadata.len() > MAX_SCAN_BYTES as u64 {
        return Err(problem("scan_size", "Scan exceeds the 128 MiB limit."));
    }
    let file = File::open(path).map_err(|e| problem("scan_io", e.to_string()))?;
    if !file
        .metadata()
        .map_err(|e| problem("scan_io", e.to_string()))?
        .is_file()
    {
        return Err(problem("scan_io", "Scan must be a regular XYZ file."));
    }
    let mut bytes = Vec::new();
    file.take((MAX_SCAN_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| problem("scan_io", e.to_string()))?;
    if bytes.len() > MAX_SCAN_BYTES {
        return Err(problem("scan_size", "Scan exceeds the 128 MiB limit."));
    }

    let start = Instant::now();
    let stop = || budget.is_some_and(|limit| start.elapsed() >= limit);
    let error = |message: String| {
        problem(
            if stop() {
                "scan_timeout"
            } else {
                "scan_failed"
            },
            message,
        )
    };
    let points = point_cloud::parse_xyz(&bytes, &stop).map_err(error)?;
    drop(bytes);
    let options = RecognitionOptions {
        tolerance,
        max_radius: (3. * tolerance).max(1e6),
        ..RecognitionOptions::default()
    };
    let result = scan_recognition::segment_primitives(&points, options, &stop).map_err(error)?;
    let mut faces = Vec::with_capacity(result.faces.len());
    for (id, candidate) in result.faces.iter().enumerate() {
        if stop() {
            return Err(problem("scan_timeout", "Scan report timed out."));
        }
        let preview: Vec<_> = candidate
            .inliers
            .iter()
            .zip(&candidate.residuals)
            .take(PREVIEW_ITEMS)
            .map(|(index, distance)| json!({"index": index, "distance": distance}))
            .collect();
        let (surface, surface_error) = match candidate
            .observed_surface(&stop)
            .and_then(|value| value.geometry().exact_form())
        {
            Ok(form) => (json!(form), None),
            Err(message) => {
                if stop() {
                    return Err(problem("scan_timeout", message));
                }
                (Json::Null, Some(message))
            }
        };
        faces.push(json!({
            "id": id,
            "primitive": primitive_json(candidate.primitive()),
            "inlier_count": candidate.inliers.len(),
            "support_fraction_of_remaining": candidate.support_fraction,
            "directional_coverage": candidate.angular_coverage,
            "heuristic_confidence": candidate.confidence,
            "residual": {
                "mean": candidate.deviation.mean,
                "rms": candidate.deviation.rms,
                "max": candidate.deviation.max,
                "preview": preview,
                "preview_truncated": candidate.inliers.len() > PREVIEW_ITEMS,
            },
            "sample_count": candidate.sample_count,
            "summary": candidate.summary(),
            "cad_support": surface,
            "cad_support_error": surface_error,
        }));
    }
    if stop() {
        return Err(problem("scan_timeout", "Scan report timed out."));
    }
    Ok(json!({
        "point_count": points.len(),
        "tolerance": tolerance,
        "units": "input_coordinates",
        "faces": faces,
        "unassigned_count": result.unassigned.len(),
        "unassigned_preview": result.unassigned.iter().take(PREVIEW_ITEMS).copied().collect::<Vec<_>>(),
        "confidence_is_probability": false,
        "bounds_are_inferred_not_trims": true,
        "solids_completed": false,
    }))
}
