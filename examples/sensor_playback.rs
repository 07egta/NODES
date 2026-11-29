//! Offline sensor playback: drive one numeric parameter of a template graph from a
//! bounded, deterministic time series and re-evaluate with a shared cache.
//! cargo run --release --example sensor_playback -- [steps]
//! No device, network or file access. Samples outside the safe range are rejected.
use nodes::{engine::Evaluator, templates};

const MAX_STEPS: usize = 600;
const SAMPLE_MIN: f64 = -1.0;
const SAMPLE_MAX: f64 = 1.0;

/// Synthetic sensor value in [-1, 1] for step `i` (two slow sine waves).
fn sample(i: usize) -> f64 {
    let t = i as f64 * 0.05;
    (0.6 * t.sin() + 0.4 * (t * 0.37).sin()).clamp(SAMPLE_MIN, SAMPLE_MAX)
}

/// Accepts only finite samples inside the declared range.
fn accept(value: f64) -> Option<f64> {
    (value.is_finite() && (SAMPLE_MIN..=SAMPLE_MAX).contains(&value)).then_some(value)
}

fn main() {
    let steps = std::env::args()
        .nth(1)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(60)
        .clamp(1, MAX_STEPS);
    let mut project = templates::create(0);
    let target = project
        .graph
        .nodes
        .iter()
        .find_map(|n| n.params.iter().next().map(|(k, v)| (n.id, k.clone(), *v)));
    let Some((id, key, base)) = target else {
        eprintln!("template has no numeric parameter");
        return;
    };
    let mut evaluator = Evaluator::default();
    let (mut computed, mut cached, mut rejected) = (0usize, 0usize, 0usize);
    for i in 0..steps {
        let Some(value) = accept(sample(i)) else {
            rejected += 1;
            continue;
        };
        if let Some(node) = project.graph.node_mut(id) {
            node.params.insert(key.clone(), base * (1.0 + 0.25 * value));
        }
        let result = evaluator.evaluate(&project.graph, &|| false);
        computed += result.computed;
        cached += result.cached;
    }
    println!(
        "steps={steps} parameter={key} computed={computed} cached={cached} rejected={rejected}"
    );
}
