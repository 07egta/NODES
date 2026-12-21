//! Time `persistence::mesh_stats_refs` on the Output trees of the stock
//! examples used by the viewport stock-preview benchmark. This is the print
//! check rebuilt with every changed viewport scene.
//!
//! cargo run --locked --release --example mesh_stats_benchmark
//!
//! Prints one JSON line per example: the median and range of `ROUNDS`
//! measured calls after `WARMUP` untimed calls. No historical claim.
use nodes::engine::Evaluator;
use nodes::model::NodeKind;
use nodes::persistence;
use std::hint::black_box;
use std::path::PathBuf;
use std::time::Instant;

const WARMUP: usize = 5;
const ROUNDS: usize = 41;

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
    for name in ["01.morph", "02.morph", "05.morph"] {
        let project = persistence::load(&root.join(name)).expect("load stock example");
        let output = project
            .graph
            .nodes
            .iter()
            .find(|node| node.kind == NodeKind::Output)
            .expect("stock example has an Output node")
            .id;
        let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
        let tree = evaluation.outputs[&output].as_ref().expect("Output tree");
        let report = persistence::mesh_stats_refs(std::iter::once(tree)).expect("mesh stats");
        for _ in 0..WARMUP {
            black_box(persistence::mesh_stats_refs(std::iter::once(black_box(tree))).ok());
        }
        let mut times: Vec<f64> = (0..ROUNDS)
            .map(|_| {
                let start = Instant::now();
                black_box(persistence::mesh_stats_refs(std::iter::once(black_box(tree))).ok());
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!(
            "{{\"path\":\"{name}\",\"triangles\":{},\"open_edges\":{},\"closed\":{},\"median_ms\":{:.4},\"min_ms\":{:.4},\"max_ms\":{:.4}}}",
            report.triangles,
            report.open_edges,
            report.is_closed(),
            times[ROUNDS / 2],
            times[0],
            times[ROUNDS - 1],
        );
    }
}
