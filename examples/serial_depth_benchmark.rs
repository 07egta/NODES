//! Cold, width-one evaluator measurements with process-isolated stack budgets.
use nodes::engine::Evaluator;
use nodes::model::{Graph, MAX_NODES, NodeId, NodeKind};
use std::io::{self, Write};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const DEPTHS: [usize; 6] = [100, 1_000, 2_000, 5_000, 10_000, 16_384];
const STACKS_KIB: [usize; 4] = [0, 1_024, 2_048, 8_192];
const REPEATS: usize = 5;
const CASE_TIMEOUT: Duration = Duration::from_secs(90);
const _: () = assert!(MAX_NODES >= 16_384);

fn chain(depth: usize) -> Graph {
    assert!((2..=MAX_NODES).contains(&depth));
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let mut source = graph.nodes[0].clone();
    source.params.insert("value".into(), 2.);
    let mut add = graph.nodes[1].clone();
    add.params.insert("b".into(), 1.);
    graph.nodes = (0..depth)
        .map(|i| {
            let mut node = if i == 0 {
                source.clone()
            } else {
                add.clone()
            };
            node.id = i as NodeId;
            if i > 0 {
                node.inputs.insert("a".into(), (i - 1) as NodeId);
            }
            node
        })
        .collect();
    graph.next_id = depth as NodeId;
    graph
}

fn flush() {
    io::stdout().flush().expect("flush evidence");
}

fn measure(depth: usize, stack_kib: usize) {
    println!("stage=construct_validate depth={depth} stack_kib={stack_kib}");
    flush();
    let graph = chain(depth);
    graph.validate().unwrap();
    let path = vec![0];
    let mut samples = [0.; REPEATS];
    for (repeat, wall_ms) in samples.iter_mut().enumerate() {
        let mut evaluator = Evaluator::default();
        evaluator.set_max_threads(1);
        println!("stage=evaluate depth={depth} stack_kib={stack_kib} repeat={repeat}");
        flush();
        let start = Instant::now();
        let result = evaluator.evaluate(&graph, &|| false);
        *wall_ms = start.elapsed().as_secs_f64() * 1_000.;
        let engine_ms = result.elapsed_ms;
        println!("stage=verify_drop depth={depth} stack_kib={stack_kib} repeat={repeat}");
        flush();
        assert!(!result.cancelled);
        assert_eq!((result.computed, result.cached), (depth, 0));
        assert_eq!(result.outputs.len(), depth);
        assert_eq!(result.node_timings.len(), depth);
        assert!(engine_ms.is_finite() && engine_ms >= 0.);
        for i in 0..depth {
            let id = i as NodeId;
            let tree = result.outputs[&id].as_ref().unwrap();
            assert_eq!(tree.branches.len(), 1, "node {id}");
            let items = &tree.branches[&path];
            assert_eq!(items.len(), 1, "node {id}");
            assert_eq!(items[0].number().unwrap(), (i + 2) as f64, "node {id}");
            assert!(!result.node_timings[&id].cached);
        }
        drop(result);
        drop(evaluator);
        println!(
            "sample depth={depth} edges={} stack_kib={stack_kib} repeat={repeat} wall_ms={:.3} engine_ms={engine_ms:.3}",
            depth - 1,
            *wall_ms
        );
        flush();
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "summary depth={depth} stack_kib={stack_kib} n={REPEATS} min_ms={:.3} median_ms={:.3} max_ms={:.3}",
        samples[0],
        samples[REPEATS / 2],
        samples[REPEATS - 1]
    );
    flush();
}

fn child_case(depth: usize, stack_kib: usize) {
    let mut builder = thread::Builder::new().name("serial-depth".into());
    if stack_kib != 0 {
        builder = builder.stack_size(stack_kib * 1024);
    }
    builder
        .spawn(move || measure(depth, stack_kib))
        .expect("spawn evaluator thread")
        .join()
        .expect("evaluator thread panicked");
}

fn isolated_case(depth: usize, stack_kib: usize) -> bool {
    println!("case=start depth={depth} stack_kib={stack_kib}");
    flush();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("--case")
        .arg(depth.to_string())
        .arg(stack_kib.to_string())
        .spawn()
        .expect("spawn isolated case");
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("poll isolated case") {
            let success = status.success();
            println!(
                "case=exit depth={depth} stack_kib={stack_kib} success={success} status={status}"
            );
            flush();
            return success;
        }
        if start.elapsed() >= CASE_TIMEOUT {
            let _ = child.kill();
            child.wait().expect("reap timed-out case");
            println!("case=timeout depth={depth} stack_kib={stack_kib}");
            flush();
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [flag, depth, stack] = args.as_slice() {
        assert_eq!(flag, "--case");
        let depth = depth.parse().expect("integer depth");
        let stack_kib = stack.parse().expect("integer stack KiB");
        assert!(DEPTHS.contains(&depth) && STACKS_KIB.contains(&stack_kib));
        child_case(depth, stack_kib);
        return;
    }
    assert!(args.is_empty() || (args.len() == 1 && args[0] == "--matrix"));
    println!(
        "metadata os={} arch={} debug_assertions={} rust_min_stack={:?} logical_cpus={} max_nodes={MAX_NODES}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg!(debug_assertions),
        std::env::var_os("RUST_MIN_STACK"),
        thread::available_parallelism().map_or(1, |n| n.get())
    );
    let mut all_pass = true;
    for stack_kib in STACKS_KIB {
        let mut highest = 0;
        let mut passed = 0;
        for depth in DEPTHS {
            if isolated_case(depth, stack_kib) {
                highest = depth;
                passed += 1;
            } else {
                all_pass = false;
            }
        }
        println!(
            "capacity stack_kib={stack_kib} highest_passing_depth={highest} passed={passed}/{}",
            DEPTHS.len()
        );
        flush();
    }
    if !all_pass {
        std::process::exit(1);
    }
}

#[test]
fn small_chain_oracle() {
    child_case(100, 0);
}
