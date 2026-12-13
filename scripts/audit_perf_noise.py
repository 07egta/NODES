#!/usr/bin/env python3
"""Descriptive A/A noise audit; not a candidate regression gate."""
import argparse
import hashlib
import json
import math
import os
import statistics
import subprocess
import sys
from pathlib import Path

import compare_engine_perf as engine

DOMAINS = ("startup", "evaluation", "geometry", "memory", "ui_response")
ENV_KEYS = ("os", "cpu_model", "runner_class", "image", "profile", "toolchain",
            "configuration")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def unique_keys(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"duplicate JSON key: {key}")
        result[key] = value
    return result


def reject_constant(value):
    raise ValueError(f"non-finite JSON constant: {value}")


def load(path):
    return json.loads(path.read_bytes(), object_pairs_hook=unique_keys,
                      parse_constant=reject_constant)


def save(path, value):
    # Never overwrite or silently reuse earlier evidence.
    with path.open("x", encoding="utf-8") as stream:
        json.dump(value, stream, indent=2, allow_nan=False, ensure_ascii=False)
        stream.write("\n")


def hex_id(value, length):
    return (isinstance(value, str) and len(value) == length
            and all(c in "0123456789abcdef" for c in value))


def nonempty(value):
    return isinstance(value, str) and bool(value.strip())


def number(value):
    # A generous finite bound also avoids overflow in medians/differences.
    return type(value) in (int, float) and 0 <= value <= 10**15


def validate(block):
    require(isinstance(block, dict) and block.get("schema") == "nodes-aa-v1",
            "unsupported A/A block schema")
    require(hex_id(block["base_sha"], 40) and block["base_sha"] == block["candidate_sha"],
            "A/A requires identical full base/candidate SHA")
    require(hex_id(block["fixture_sha256"], 64), "missing fixture/manifest SHA256")
    require(hex_id(block["raw_sha256"], 64), "missing original evidence SHA256")
    for key in ("run_id", "source", "protocol"):
        require(nonempty(block[key]), f"missing {key}")
    env = block["environment"]
    require(isinstance(env, dict) and all(nonempty(env.get(k)) for k in ENV_KEYS),
            "incomplete environment metadata")
    require(all(nonempty(k) and nonempty(v) for k, v in env.items()),
            "environment must contain nonempty strings")
    warmup = block["warmups_per_side"]
    require(type(warmup) is int and 1 <= warmup <= 1000, "warmups required")
    order = block["order"]
    require(isinstance(order, list) and 7 <= len(order) <= 1000
            and all(o in ("AB", "BA") for o in order)
            and all(x != y for x, y in zip(order, order[1:])),
            "need at least seven alternating AB/BA pairs")
    metrics = block["metrics"]
    require(isinstance(metrics, dict) and metrics, "no measured metrics")
    for name, m in metrics.items():
        require(nonempty(name) and isinstance(m, dict), "invalid metric")
        require(m["domain"] in DOMAINS and m["unit"] in ("ms", "bytes"),
                f"{name}: unsupported domain or unit")
        require(number(m["absolute_floor"]) and m["absolute_floor"] > 0
                and number(m["relative_floor"]) and m["relative_floor"] <= 1,
                f"{name}: invalid proposed thresholds")
        for side in ("a", "b"):
            values = m[side]
            require(isinstance(values, list) and len(values) == len(order)
                    and all(number(v) for v in values), f"{name}: invalid {side} samples")
    return block


def metric_spec(m):
    return {key: m[key] for key in ("domain", "unit", "absolute_floor", "relative_floor")}


def direction(a, b, absolute, relative):
    ma, mb = statistics.median(a), statistics.median(b)
    count = sum(y - x >= max(absolute, relative * x) for x, y in zip(a, b))
    needed = math.ceil(2 * len(a) / 3)
    median_hit = mb - ma >= max(absolute, relative * ma)
    return {"a_median": ma, "b_median": mb, "exceeding_pairs": count,
            "required_pairs": needed, "median_exceeded": median_hit,
            "would_flag": median_hit and count >= needed}


def audit(blocks):
    require(len(blocks) >= 3, "need at least three independent A/A blocks")
    blocks = [validate(b) for b in blocks]
    first = blocks[0]
    for key in ("run_id", "source"):
        require(len({b[key] for b in blocks}) == len(blocks), f"duplicate {key}")
    # Identical raw documents cannot establish independent repeats.
    require(len({b["raw_sha256"] for b in blocks}) == len(blocks),
            "duplicate raw evidence; independence not established")
    for block in blocks[1:]:
        for key in ("base_sha", "fixture_sha256", "protocol", "environment",
                    "warmups_per_side"):
            require(block[key] == first[key], f"incomparable {key}")
        require(len(block["order"]) == len(first["order"]), "different pair count")
        require(block["metrics"].keys() == first["metrics"].keys(),
                "different metric set; missing evidence is not zero")
        for name, m in block["metrics"].items():
            require(metric_spec(m) == metric_spec(first["metrics"][name]),
                    f"incomparable metric: {name}")
    results = {}
    for name, m in first["metrics"].items():
        absolute, relative = m["absolute_floor"], m["relative_floor"]
        details, deltas, median_gaps = [], [], []
        for block in blocks:
            a, b = block["metrics"][name]["a"], block["metrics"][name]["b"]
            forward = direction(a, b, absolute, relative)
            reverse = direction(b, a, absolute, relative)
            deltas.extend(abs(x - y) for x, y in zip(a, b))
            median_gaps.append(abs(forward["a_median"] - forward["b_median"]))
            details.append({"run_id": block["run_id"], "a_to_b": forward,
                            "b_to_a": reverse})
        hits = sum(d["a_to_b"]["would_flag"] or d["b_to_a"]["would_flag"]
                   for d in details)
        results[name] = {
            **metric_spec(m), "blocks_with_threshold_hit": hits,
            "blocks_observed": len(blocks),
            "median_absolute_pair_delta": statistics.median(deltas),
            "max_absolute_pair_delta": max(deltas),
            "max_absolute_block_median_gap": max(median_gaps),
            "interpretation": "THRESHOLD_HIT_ON_IDENTICAL_SHA" if hits else
                              "NO_HIT_OBSERVED_NOT_A_PASS",
            "blocks": details,
        }
    covered = {m["domain"] for m in first["metrics"].values()}
    return {"schema": "nodes-aa-audit-v1", "status": "DESCRIPTIVE_ONLY",
            "unmeasured_domains": [d for d in DOMAINS if d not in covered],
            "warning": "Observed A/A variation only; no candidate pass or error-rate guarantee.",
            "metrics": results, "raw_blocks": blocks}


def engine_block(raw, raw_sha, meta):
    require(raw["samples"] == engine.SAMPLES
            and raw["absolute_threshold_ms"] == engine.ABS_MS
            and raw["relative_threshold"] == engine.RELATIVE
            and raw["profile"] == "cargo test (not release)",
            "unsupported existing engine report contract")
    expected = {f"{name}.{key}" for name, (_, keys) in engine.PATTERNS.items()
                for key in keys}
    require(set(raw["metrics"]) == expected, "missing or extra engine metrics")
    env = dict(meta["environment"])
    env.update(os=raw["platform"], profile=raw["profile"], toolchain=raw["rustc"],
               logical_cpus=str(raw["logical_cpus"]))
    require(type(raw["logical_cpus"]) is int and raw["logical_cpus"] > 0,
            "unknown logical CPU count")
    metrics = {}
    for name, m in raw["metrics"].items():
        a, b = m["base_ms"], m["candidate_ms"]
        require(all(isinstance(v, list) and len(v) == engine.SAMPLES
                    and all(number(x) for x in v) for v in (a, b)),
                f"invalid engine samples: {name}")
        calculated = engine.classify(a, b)
        require(all(m.get(key) == value for key, value in calculated.items()),
                f"engine report summary mismatch: {name}")
        metrics[name] = {"domain": "evaluation", "unit": "ms", "a": a, "b": b,
                         "absolute_floor": engine.ABS_MS, "relative_floor": engine.RELATIVE}
    return validate({
        "schema": "nodes-aa-v1", "base_sha": raw["base_sha"],
        "candidate_sha": raw["candidate_sha"], "fixture_sha256": meta["fixture_sha256"],
        "raw_sha256": raw_sha, "run_id": meta["run_id"], "source": meta["source"],
        "protocol": "existing-engine-perf-dev-v1", "environment": env,
        "warmups_per_side": 1, "order": ["AB" if i % 2 == 0 else "BA"
                                        for i in range(engine.SAMPLES)],
        "metrics": metrics,
    })


def git(root, *args):
    return subprocess.check_output(["git", "-C", str(root), *args], timeout=60)


def fixture_digest(root):
    # Hash committed bytes, not checkout-specific CRLF conversions.
    paths = ("tests/engine_perf_tests.rs", "scripts/compare_engine_perf.py",
             "Cargo.toml", "Cargo.lock")
    digest = hashlib.sha256()
    for path in paths:
        data = git(root, "show", f"HEAD:{path}")
        digest.update(path.encode() + b"\0" + hashlib.sha256(data).digest())
    return digest.hexdigest()


def cargo_target(root):
    raw = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
        cwd=root, timeout=180)
    path = Path(json.loads(raw)["target_directory"])
    require(path.is_absolute(), "Cargo target directory must be absolute")
    return path.resolve()


def separate_targets(a, b):
    a, b = a.resolve(), b.resolve()
    require(not a.is_relative_to(b) and not b.is_relative_to(a),
            "Cargo targets overlap; use independent target directories")


def capture_engine(a, b, metadata, output):
    a, b, output = a.resolve(), b.resolve(), output.resolve()
    require(a != b, "need separate checkouts")
    sha_a, sha_b = (git(root, "rev-parse", "HEAD").decode().strip() for root in (a, b))
    require(hex_id(sha_a, 40) and sha_a == sha_b, "not identical SHA")
    require(all(not git(root, "status", "--porcelain", "--untracked-files=all").strip()
                for root in (a, b)), "dirty worktree")
    meta = load(metadata)
    meta["fixture_sha256"] = fixture_digest(a)
    require(meta["fixture_sha256"] == fixture_digest(b), "different fixture sources")
    for key in ("run_id", "source"):
        require(nonempty(meta[key]), f"missing {key}")
    for key in ("cpu_model", "runner_class", "image", "configuration"):
        require(nonempty(meta["environment"].get(key)), f"missing environment {key}")
    require(not os.environ.get("CARGO_TARGET_DIR"),
            "existing comparator forbids shared CARGO_TARGET_DIR")
    targets = [cargo_target(root) for root in (a, b)]
    separate_targets(*targets)
    versions = [subprocess.check_output(["cargo", "--version"], cwd=root, timeout=60)
                .decode().strip() for root in (a, b)]
    require(versions[0] == versions[1], "Cargo version mismatch")
    meta["environment"]["cargo_version"] = versions[0]
    # Record explicit timing-relevant overrides, not the entire environment.
    keys = ("CARGO_BUILD_JOBS", "CARGO_INCREMENTAL", "CARGO_PROFILE_DEV_DEBUG",
            "CARGO_PROFILE_TEST_DEBUG", "CARGO_PROFILE_TEST_OPT_LEVEL",
            "CARGO_BUILD_TARGET", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS",
            "RAYON_NUM_THREADS", "RUSTUP_TOOLCHAIN")
    meta["environment"]["build_overrides"] = json.dumps(
        {key: os.environ[key] for key in keys if key in os.environ}, sort_keys=True)
    output.mkdir()  # fresh directory only; preserve failures and logs
    raw_path = output / "engine-perf.json"
    cmd = [sys.executable, str(a / "scripts/compare_engine_perf.py"),
           "--base", str(a), "--candidate", str(b), "--output", str(raw_path)]
    with (output / "capture.log").open("xb") as log:
        run = subprocess.run(cmd, stdout=log, stderr=subprocess.STDOUT,
                             cwd=a, timeout=5400, check=False)
    save(output / "capture.json", {"command": cmd, "returncode": run.returncode,
                                  "metadata": meta, "source_sha": sha_a,
                                  "target_directories": [str(p) for p in targets]})
    # Exit 1/2 is expected for a noisy comparator, but must have complete evidence.
    require(run.returncode in (0, 1, 2) and raw_path.is_file(), "capture failed")
    require(all(git(root, "rev-parse", "HEAD").decode().strip() == sha_a
                and not git(root, "status", "--porcelain", "--untracked-files=all").strip()
                for root in (a, b)), "source changed during capture")
    raw = load(raw_path)
    require(raw["base_sha"] == sha_a and raw["candidate_sha"] == sha_a,
            "captured source mismatch")
    block = engine_block(raw, hashlib.sha256(raw_path.read_bytes()).hexdigest(), meta)
    statuses = {m["status"] for m in raw["metrics"].values()}
    expected_exit = 1 if "regression" in statuses else 2 if "inconclusive" in statuses else 0
    require(run.returncode == expected_exit, "comparator exit code disagrees with raw metrics")
    save(output / "aa-block.json", block)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    capture = sub.add_parser("capture-engine", help="reuse current engine comparator for A/A")
    capture.add_argument("--a", type=Path, required=True)
    capture.add_argument("--b", type=Path, required=True)
    capture.add_argument("--metadata", type=Path, required=True)
    capture.add_argument("--output", type=Path, required=True)
    check = sub.add_parser("audit", help="describe noise across independent A/A blocks")
    check.add_argument("blocks", nargs="+", type=Path)
    check.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    try:
        if args.command == "capture-engine":
            capture_engine(args.a, args.b, args.metadata, args.output)
        else:
            save(args.output, audit([load(p) for p in args.blocks]))
    except (ValueError, KeyError, TypeError, AttributeError, OSError,
            subprocess.SubprocessError) as error:
        parser.exit(2, f"Invalid or incomplete A/A evidence: {error}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
