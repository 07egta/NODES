#!/usr/bin/env python3
"""Prepare a detached profiling worktree or summarize evaluator JSONL evidence.

No writes to the source checkout. Anchor counts are checked before making a
worktree. Do not use the instrumented binary as the uninstrumented baseline.
"""
import argparse
import collections
import json
import math
from pathlib import Path
import statistics
import subprocess

EDITS = json.loads("[[\"let order = match graph.topological_nodes() {\",\"let order = match probe_timed(0, || graph.topological_nodes()) {\",1],[\"let hidden = crate::remote_nodes::sources(graph);\",\"let hidden = probe_timed(1, || crate::remote_nodes::sources(graph));\",1],[\"'levels: for level in levels(&order, &hidden) {\",\"'levels: for level in probe_timed(2, || levels(&order, &hidden)) {\",1],[\".map(|c| (c.result.clone(), c.revision, c.weight));\",\".map(|c| (probe_timed(3, || c.result.clone()), c.revision, c.weight));\",1],[\"result: result.clone(),\",\"result: probe_timed(4, || result.clone()),\",1],[\".map(Cow::into_owned)\",\".map(|tree| probe_timed(5, || tree.into_owned()))\",6],[\"inputs\\n                .into_iter()\\n                .next()\\n                .ok_or(\\\"形状がありません。\\\")?\\n                .into_owned(),\",\"probe_timed(5, || inputs.into_iter().next().ok_or(\\\"形状がありません。\\\").map(Cow::into_owned))?,\",1],[\"let inputs = node_inputs(node, outputs, cancel)?;\",\"let inputs = probe_timed(6, || node_inputs(node, outputs, cancel))?;\",1],[\"dt::flatten(t)\",\"probe_timed(7, || dt::flatten(t))\",1],[\"dt::graft(t)\",\"probe_timed(7, || dt::graft(t))\",1],[\"Cow::Owned(dt::apply_transform(&tree, mode)?)\",\"Cow::Owned(probe_timed(7, || dt::apply_transform(&tree, mode))?)\",1],[\"let matched: &mut dyn Iterator<Item = dt::BranchMatch<'_>> = if use_ordinal {\",\"let branch_start = Instant::now();\\n    let matched: &mut dyn Iterator<Item = dt::BranchMatch<'_>> = if use_ordinal {\",1],[\"let mut result = Tree::default();\\n    let mut total_items = 0usize;\",\"probe_record(8, branch_start);\\n    let mut result = Tree::default();\\n    let mut total_items = 0usize;\",1],[\"for dt::BranchMatch { path, lists } in matched {\",\"for dt::BranchMatch { path, lists } in std::iter::from_fn(|| probe_timed(8, || matched.next())) {\",1],[\"dt::ItemMatches::new(&lists, item_mode, MAX_ITEMS.saturating_sub(total_items))?;\",\"probe_timed(9, || dt::ItemMatches::new(&lists, item_mode, MAX_ITEMS.saturating_sub(total_items)))?;\",1],[\"while matches.next_into(&mut args) {\",\"while probe_timed(9, || matches.next_into(&mut args)) {\",1],[\"if let Ok(mut cell) = cell.lock() {\",\"if let Ok(mut cell) = probe_timed(10, || cell.lock()) {\",1]]")
PROBE = "\nconst PROBE_NAMES: [&str; 11] = [\n    \"topological_nodes\", \"remote_sources\", \"levels\", \"cache_hit_clone\",\n    \"cache_store_clone\", \"cow_into_owned\", \"input_resolution_inclusive\",\n    \"tree_transform\", \"branch_matching\", \"item_matching\", \"result_mutex_acquire\",\n];\nstatic PROBE_NS: [std::sync::atomic::AtomicU64; PROBE_NAMES.len()] =\n    [const { std::sync::atomic::AtomicU64::new(0) }; PROBE_NAMES.len()];\nstatic PROBE_CALLS: [std::sync::atomic::AtomicU64; PROBE_NAMES.len()] =\n    [const { std::sync::atomic::AtomicU64::new(0) }; PROBE_NAMES.len()];\n\nfn probe_record(index: usize, start: Instant) {\n    let ns = start.elapsed().as_nanos().min(u64::MAX as u128) as u64;\n    PROBE_NS[index].fetch_add(ns, Ordering::Relaxed);\n    PROBE_CALLS[index].fetch_add(1, Ordering::Relaxed);\n}\n\nfn probe_timed<T>(index: usize, f: impl FnOnce() -> T) -> T {\n    let start = Instant::now();\n    let result = f();\n    probe_record(index, start);\n    result\n}\n\npub fn evaluator_probe_reset() {\n    for index in 0..PROBE_NAMES.len() {\n        PROBE_NS[index].store(0, Ordering::Relaxed);\n        PROBE_CALLS[index].store(0, Ordering::Relaxed);\n    }\n}\n\npub fn evaluator_probe_snapshot() -> serde_json::Value {\n    let mut result = serde_json::Map::new();\n    for (index, name) in PROBE_NAMES.iter().enumerate() {\n        result.insert((*name).into(), serde_json::json!({\n            \"ns\": PROBE_NS[index].load(Ordering::Relaxed),\n            \"calls\": PROBE_CALLS[index].load(Ordering::Relaxed)\n        }));\n    }\n    serde_json::Value::Object(result)\n}\n"

def git(root, *args):
    return subprocess.check_output(["git", "-C", str(root), *args], text=True).strip()


def replace(source, old, new, expected=1):
    actual = source.count(old)
    if actual != expected:
        raise ValueError(f"probe anchor expected {expected}, found {actual}: {old!r}")
    return source.replace(old, new)


def prepare(root, destination):
    root = root.resolve()
    destination = destination.resolve()
    if destination.exists() or root == destination or root in destination.parents:
        raise ValueError("destination must be a new path outside the source checkout")
    if git(root, "status", "--porcelain"):
        raise ValueError("source checkout must be clean")
    sha = git(root, "rev-parse", "HEAD")
    engine = git(root, "show", f"{sha}:src/engine.rs")
    for old, new, expected in EDITS:
        engine = replace(engine, old, new, expected)
    # Append after all existing items, not before the module's inner doc comments.
    engine += "\n" + PROBE
    example = git(root, "show", f"{sha}:examples/evaluator_measurement.rs")
    example = replace(example, "    // The external probe inserts its reset here in a disposable worktree.",
                      "    nodes::engine::evaluator_probe_reset();")
    example = replace(example, "    let phases = Value::Null;",
                      "    let phases = nodes::engine::evaluator_probe_snapshot();")
    example = replace(example, "use serde_json::{Value, json};", "use serde_json::json;")
    subprocess.run(["git", "-C", str(root), "worktree", "add", "--detach",
                    str(destination), sha], check=True)
    (destination / "src/engine.rs").write_text(engine + "\n", encoding="utf-8")
    (destination / "examples/evaluator_measurement.rs").write_text(example + "\n", encoding="utf-8")
    print(f"Prepared {destination} at {sha}; instrumented sources are uncommitted.")
    print("Run cargo run --release --locked --example evaluator_measurement -- --full")
    print("Remove the disposable checkout with git worktree remove --force after use.")


def percentile(values, p):
    values = sorted(values)
    return values[max(0, math.ceil(len(values) * p) - 1)]


def report(paths):
    groups = collections.defaultdict(list)
    for path in paths:
        with path.open(encoding="utf-8") as stream:
            metadata = json.loads(next(stream))
            if metadata.get("type") != "metadata" or metadata.get("schema") != 1:
                raise ValueError(f"invalid metadata: {path}")
            print(f"\n### {path.name}: {metadata['sha']} / {metadata['os']} / {metadata['arch']}")
            for line in stream:
                row = json.loads(line)
                if row["type"] != "sample" or len(row["nodes"]) != row["count"]:
                    raise ValueError(f"invalid sample: {path}")
                key = (str(path), row["shape"], row["count"], row["threads"], row["phase"],
                       "profiled" if row["probes"] is not None else "baseline")
                groups[key].append(row)
    print("\n| File | Shape | Nodes | Threads | Phase | Mode | n | p50 ms | p95 ms | Hit rate |")
    print("|---|---|---:|---:|---|---|---:|---:|---:|---:|")
    for key, rows in sorted(groups.items()):
        path, shape, count, threads, phase, mode = key
        times = [row["wall_ms"] for row in rows]
        hits = statistics.mean(row["cache_hit_rate"] for row in rows)
        print(f"| {Path(path).name} | {shape} | {count} | {threads} | {phase} | {mode} | "
              f"{len(rows)} | {statistics.median(times):.3f} | {percentile(times, .95):.3f} | {hits:.2%} |")
    for key, rows in sorted(groups.items()):
        print(f"\n### {key[0]} / {key[1:]}")
        # Compare medians for the same node ID, not the maximum noisy single sample.
        per_node = collections.defaultdict(list)
        for row in rows:
            for node in row["nodes"]:
                per_node[(node["id"], node["kind"])].append(node["ms"])
        ranked = sorted(((statistics.median(v), k) for k, v in per_node.items()), reverse=True)
        print("| Node ID | Kind | Median ms |")
        print("|---:|---|---:|")
        for ms, (node_id, kind) in ranked[:10]:
            print(f"| {node_id} | {kind} | {ms:.6f} |")
        if rows[0]["probes"] is not None:
            print("\n| Probe | Median inclusive ms | Median calls |")
            print("|---|---:|---:|")
            for name in sorted(rows[0]["probes"]):
                ms = statistics.median(row["probes"][name]["ns"] / 1e6 for row in rows)
                calls = statistics.median(row["probes"][name]["calls"] for row in rows)
                print(f"| {name} | {ms:.6f} | {calls:g} |")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    prep = commands.add_parser("prepare")
    prep.add_argument("destination", type=Path)
    prep.add_argument("--root", type=Path, default=Path.cwd())
    summary = commands.add_parser("report")
    summary.add_argument("paths", type=Path, nargs="+")
    args = parser.parse_args()
    if args.command == "prepare":
        prepare(args.root, args.destination)
    else:
        report(args.paths)


if __name__ == "__main__":
    main()
