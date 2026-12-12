//! Standalone offline adapter: bounded JSON stdin -> native .morph stdout.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{Project, encode_normal_copy};
use nodes::point_cloud::DeviationStats;
use nodes::reconstruction::{GridRecovery, StrokeFrame, fit_ordered_stroke, fit_organized_grid};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::io::{self, Read, Write};
use std::process::ExitCode;
use std::sync::Arc;

const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    origin: [f64; 3],
    x: [f64; 3],
    y: [f64; 3],
    units_per_sample: f64,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Stroke {
        samples: Vec<[f64; 2]>,
        frame: Frame,
        closed: bool,
        tolerance: f64,
    },
    Grid {
        samples: Vec<Option<[f64; 3]>>,
        dimensions: [usize; 2],
        controls: [usize; 2],
        tolerance: f64,
    },
}

fn stats_json(stats: DeviationStats) -> Json {
    json!({
        "count": stats.count,
        "mean": stats.mean,
        "rms": stats.rms,
        "max": stats.max
    })
}

fn report(value: &Json) -> Result<(), String> {
    let mut stderr = io::stderr().lock();
    serde_json::to_writer(&mut stderr, value).map_err(|e| e.to_string())?;
    stderr.write_all(b"\n").map_err(|e| e.to_string())
}

fn emit(kind: NodeKind, value: Value) -> Result<(), String> {
    let mut graph = Graph::default();
    let id = graph.add(kind, [0., 0.])?;
    graph.bake_node(id, &Tree::single(value))?;
    let bytes = encode_normal_copy(&Project::new("Reconstruction candidate", graph))?;
    io::stdout()
        .lock()
        .write_all(&bytes)
        .map_err(|e| e.to_string())
}

fn run() -> Result<bool, String> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take((MAX_INPUT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err("復元入力は16 MiBまでです。".into());
    }
    let request: Request = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    match request {
        Request::Stroke {
            samples,
            frame,
            closed,
            tolerance,
        } => {
            let frame = StrokeFrame {
                origin: frame.origin,
                x: frame.x,
                y: frame.y,
                units_per_sample: frame.units_per_sample,
            };
            let fit = fit_ordered_stroke(&samples, frame, tolerance, closed, &|| false)?;
            let data = json!({
                "status": "candidate_requires_review",
                "metric": "assigned_segment_distance",
                "retained_indices": fit.retained_indices,
                "residuals": fit.residuals,
                "stats": stats_json(fit.stats),
                "topology_certified": false
            });
            emit(NodeKind::CurvePolyline, Value::Curve(Arc::new(fit.curve)))?;
            report(&data)?;
            Ok(true)
        }
        Request::Grid {
            samples,
            dimensions,
            controls,
            tolerance,
        } => match fit_organized_grid(&samples, dimensions, controls, tolerance, &|| false)? {
            GridRecovery::Missing {
                missing_indices,
                unassigned_indices,
            } => {
                report(&json!({
                    "status": "missing_samples",
                    "missing_indices": missing_indices,
                    "unassigned_indices": unassigned_indices
                }))?;
                Ok(false)
            }
            GridRecovery::Candidate {
                surface,
                residuals,
                stats,
                outside_tolerance,
            } => {
                let accepted = outside_tolerance.is_empty();
                let status = if accepted {
                    "candidate_requires_review"
                } else {
                    "outside_tolerance"
                };
                let data = json!({
                    "status": status,
                    "metric": "corresponding_uv_distance",
                    "residuals": residuals,
                    "stats": stats_json(stats),
                    "outside_tolerance": outside_tolerance,
                    "topology_certified": false
                });
                if accepted {
                    emit(
                        NodeKind::BilinearSurface,
                        Value::Surface(Arc::new(*surface)),
                    )?;
                }
                report(&data)?;
                Ok(accepted)
            }
        },
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(2),
        Err(error) => {
            let _ = report(&json!({ "status": "error", "message": error }));
            ExitCode::from(1)
        }
    }
}
