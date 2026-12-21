//! Paired, single-input impact sweep of the existing evaluator.
//! No product changes, instrumentation, or timing thresholds.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind};
use std::time::Instant;

#[derive(Clone, Copy)]
struct Case {
    leaves: usize,
    affected: usize,
    workers: usize,
}

impl Case {
    fn total(self) -> usize {
        self.leaves + 2
    }

    fn changed(self) -> usize {
        self.affected + 1
    }

    fn graph(self) -> Graph {
        let mut graph = Graph::default();
        graph.add(NodeKind::Number, [0., 0.]).unwrap();
        graph.add(NodeKind::Add, [200., 0.]).unwrap();
        let number = graph.nodes[0].clone();
        let add = graph.nodes[1].clone();
        graph.nodes = (0..self.total())
            .map(|id| {
                let mut node = if id < 2 { number.clone() } else { add.clone() };
                node.id = id as NodeId;
                if id < 2 {
                    node.params
                        .insert("value".into(), if id == 0 { 3. } else { 17. });
                } else {
                    // Exactly affected leaves depend on the edited Number;
                    // every other leaf has the same cost but a different source.
                    let source = if id - 2 < self.affected { 0 } else { 1 };
                    node.inputs.insert("a".into(), source);
                    node.params.insert("b".into(), id as f64);
                }
                node
            })
            .collect();
        graph.next_id = self.total() as NodeId;
        graph.validate().unwrap();
        graph
    }

    fn check(self, run: &Evaluation, edited: bool, incremental: bool) {
        assert!(!run.cancelled);
        assert_eq!(run.outputs.len(), self.total());
        assert_eq!(run.node_timings.len(), self.total());
        let computed = if incremental {
            self.changed()
        } else {
            self.total()
        };
        assert_eq!(
            (run.computed, run.cached),
            (computed, self.total() - computed)
        );
        let source_value = if edited { 7. } else { 3. };
        for id in 0..self.total() {
            let affected = id == 0 || (id >= 2 && id - 2 < self.affected);
            let expected: f64 = match id {
                0 => source_value,
                1 => 17.,
                _ => id as f64 + if affected { source_value } else { 17. },
            };
            let id = id as NodeId;
            let tree = run.outputs[&id].as_ref().unwrap();
            assert_eq!(tree.branches.len(), 1);
            let (path, items) = tree.branches.iter().next().unwrap();
            assert_eq!(path.as_slice(), &[0]);
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].number().unwrap().to_bits(), expected.to_bits());
            assert_eq!(
                run.node_timings[&id].cached,
                incremental && !affected,
                "unexpected cache status at node {id}"
            );
        }
    }
}

fn timed(evaluator: &mut Evaluator, graph: &Graph) -> (Evaluation, f64) {
    let start = Instant::now();
    let result = evaluator.evaluate(graph, &|| false);
    (result, start.elapsed().as_secs_f64() * 1000.)
}

fn pair(case: Case, sample: usize) -> (f64, f64) {
    let mut graph = case.graph();
    let mut retained = Evaluator::default();
    let mut fresh = Evaluator::default();
    retained.set_max_threads(case.workers);
    fresh.set_max_threads(case.workers);
    let before = retained.evaluate(&graph, &|| false);
    case.check(&before, false, false);
    drop(before);
    // The only edit in this pair. No graph topology or cache API changes.
    graph.nodes[0].params.insert("value".into(), 7.);

    // Alternate AB/BA; both paths evaluate the identical edited graph.
    // Graph construction, priming, mutation and oracle checks are untimed.
    let (incremental, incremental_ms, full, full_ms) = if sample.is_multiple_of(2) {
        let (incremental, incremental_ms) = timed(&mut retained, &graph);
        let (full, full_ms) = timed(&mut fresh, &graph);
        (incremental, incremental_ms, full, full_ms)
    } else {
        let (full, full_ms) = timed(&mut fresh, &graph);
        let (incremental, incremental_ms) = timed(&mut retained, &graph);
        (incremental, incremental_ms, full, full_ms)
    };
    case.check(&incremental, true, true);
    case.check(&full, true, false);
    assert_eq!(incremental.outputs, full.outputs);
    println!(
        "sample,{},{},{},{},{},{},{},{},{},{:.6},{:.6}",
        case.total(),
        case.affected,
        case.workers,
        sample,
        if sample.is_multiple_of(2) { "AB" } else { "BA" },
        incremental.computed,
        incremental.cached,
        full.computed,
        full.cached,
        incremental_ms,
        full_ms
    );
    (incremental_ms, full_ms)
}

#[test]
fn single_input_impact_oracle() {
    for percent in [0, 1, 10, 50, 100] {
        pair(
            Case {
                leaves: 100,
                affected: percent,
                workers: 1,
            },
            0,
        );
    }
}

fn stats(mut values: Vec<f64>) -> (f64, f64, f64, f64) {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    let p95 = (n * 95).div_ceil(100) - 1;
    let median = (values[(n - 1) / 2] + values[n / 2]) / 2.;
    (median, values[p95], values[0], values[n - 1])
}

#[test]
#[ignore = "explicit timing run; use release profile and nocapture"]
fn single_input_impact_matrix() {
    println!();
    println!(
        "sample_header,total_nodes,affected_leaves,worker_cap,pair,order,incremental_computed,incremental_cached,full_computed,full_cached,incremental_ms,full_ms"
    );
    println!(
        "summary_header,total_nodes,affected_leaves,worker_cap,pairs,incremental_median_ms,incremental_p95_ms,incremental_min_ms,incremental_max_ms,full_median_ms,full_p95_ms,full_min_ms,full_max_ms"
    );
    for leaves in [100, 1_000, 10_000] {
        for workers in [1, 4] {
            for percent in [0, 1, 10, 50, 100] {
                let case = Case {
                    leaves,
                    affected: leaves * percent / 100,
                    workers,
                };
                // Ten pairs balance AB/BA; retain all raw observations.
                let (incremental, full): (Vec<_>, Vec<_>) =
                    (0..10).map(|sample| pair(case, sample)).unzip();
                let (im, ip, il, ih) = stats(incremental);
                let (fm, fp, fl, fh) = stats(full);
                println!(
                    "summary,{},{},{},10,{im:.6},{ip:.6},{il:.6},{ih:.6},{fm:.6},{fp:.6},{fl:.6},{fh:.6}",
                    case.total(),
                    case.affected,
                    case.workers
                );
            }
        }
    }
}
