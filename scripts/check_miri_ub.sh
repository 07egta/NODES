#!/usr/bin/env bash
set -euo pipefail

manifest="tools/miri-probes/Cargo.toml"
tmpdir="$(mktemp -d)"
trap 'rm -rf "$tmpdir"' EXIT

run_expected_ub() {
    local bin="$1"
    local log="$tmpdir/$bin.log"

    if cargo +nightly-2026-12-01 miri run --locked --manifest-path "$manifest" --bin "$bin" >"$log" 2>&1; then
        echo "FAIL: Miri accepted intentional UB fixture: $bin" >&2
        cat "$log" >&2
        return 1
    fi

    if ! grep -F "Undefined Behavior" "$log" >/dev/null; then
        echo "FAIL: fixture failed without a Miri UB diagnostic: $bin" >&2
        cat "$log" >&2
        return 1
    fi

    echo "PASS: Miri rejected intentional UB fixture: $bin"
}

run_expected_ub ub_uninitialized
run_expected_ub ub_use_after_free
