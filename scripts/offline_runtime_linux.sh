#!/usr/bin/env bash
# Developer QA only. No host network settings are changed.
set -euo pipefail
self=$(realpath -- "${BASH_SOURCE[0]}")

verify_namespace() {
    local parent=$1 current interfaces
    current=$(readlink /proc/self/ns/net) || return 1
    interfaces=$(awk -F: 'NR>2 {gsub(/[[:space:]]/, "", $1); print $1}' /proc/net/dev) || return 1
    [[ "$current" != "$parent" && "$interfaces" == lo ]] || return 1
    awk '$1 != "Iface" && NF {found=1} END {exit found ? 1 : 0}' /proc/net/route || return 1
    printf 'parent=%s\ncurrent=%s\ninterfaces=%s\nipv4_routes=none\n' "$parent" "$current" "$interfaces"
}

if [[ ${1:-} == --gate ]]; then
    verify_namespace "$2"
    exit
fi
if [[ ${1:-} == --self-test ]]; then
    parent=$(readlink /proc/self/ns/net)
    if verify_namespace "$parent"; then
        echo 'Isolation gate incorrectly accepted its own namespace' >&2
        exit 1
    fi
    unshare --user --map-root-user --net --fork bash "$self" --gate "$parent"
    echo 'Isolation gate: PASS (not a NODES runtime test)'
    exit
fi

if [[ ${1:-} == --inside ]]; then
    shift
    parent=$1 gui=$2 cli=$3 out=$4 repo=$5 source=$6
    verify_namespace "$parent" > "$out/network-before.txt"
    cd "$out/empty-cwd"
    gui_status=failed
    if timeout --kill-after=5s 60s xvfb-run -a -s '-screen 0 1280x720x24 -nolisten tcp' \
        "$gui" --startup-probe "$out/gui.log" --software-rendering \
        > "$out/gui.stdout" 2> "$out/gui.stderr" &&
        grep -Fxq app-created "$out/gui.log" && grep -Fxq frame-rendered "$out/gui.log"; then
        gui_status=passed
    fi
    cli_status=failed
    if timeout --kill-after=5s 300s python3 -B "$repo/scripts/validate_cli_vase.py" \
        --cli "$cli" --request "$repo/examples/interop/ai-vase.json" \
        --output-dir "$out/vase" --source-revision "$source" \
        --source-context 'isolated Linux runtime; source attribution is caller-provided' \
        > "$out/vase.stdout" 2> "$out/vase.stderr"; then
        cli_status=passed
    fi
    verify_namespace "$parent" > "$out/network-after.txt"
    cmp "$out/network-before.txt" "$out/network-after.txt"
    sha256sum --check "$out/inputs.sha256" > "$out/input-integrity.txt"
    printf 'gui=%s\ncli=%s\n' "$gui_status" "$cli_status" > "$out/stages.txt"
    [[ "$gui_status" == passed && "$cli_status" == passed ]]
    exit
fi

if [[ $# != 3 ]]; then
    echo "Usage: bash $self NODES nodes-cli NEW_EVIDENCE_DIR | --self-test" >&2
    exit 2
fi
repo=$(cd -- "$(dirname -- "$self")/.." && pwd -P)
gui=$(realpath -e -- "$1")
cli=$(realpath -e -- "$2")
[[ -f "$gui" && -x "$gui" && -f "$cli" && -x "$cli" && "$gui" != "$cli" ]]
source=$(git -C "$repo" rev-parse HEAD)
# mkdir without -p refuses stale evidence, including symlinks.
mkdir -m 700 -- "$3"
out=$(realpath -e -- "$3")
mkdir -m 700 -- "$out"/{home,config,data,cache,runtime,tmp,empty-cwd}
sha256sum -- "$gui" "$cli" "$repo/scripts/validate_cli_vase.py" \
    "$repo/examples/interop/ai-vase.json" > "$out/inputs.sha256"
printf '%s\n' "$source" > "$out/checkout-sha.txt"
parent=$(readlink /proc/self/ns/net)
# Empty environment excludes inherited provider credentials, proxy and display settings.
# Fail closed if user/network namespaces are unavailable. No online fallback.
if unshare --user --map-root-user --net --fork env -i PATH=/usr/bin:/bin \
    LANG=C.UTF-8 HOME="$out/home" XDG_CONFIG_HOME="$out/config" \
    XDG_DATA_HOME="$out/data" XDG_CACHE_HOME="$out/cache" XDG_RUNTIME_DIR="$out/runtime" \
    TMPDIR="$out/tmp" LIBGL_ALWAYS_SOFTWARE=1 \
    bash "$self" --inside "$parent" "$gui" "$cli" "$out" "$repo" "$source" \
    > "$out/runner.stdout" 2> "$out/runner.stderr"; then
    printf 'passed\n' > "$out/result.txt"
else
    printf 'failed-or-unverified\n' > "$out/result.txt"
    echo "Offline acceptance failed or unverified; evidence: $out" >&2
    exit 1
fi
