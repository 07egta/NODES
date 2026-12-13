#!/usr/bin/env bash
set -euo pipefail

sanitizer="${1:-}"
target="${TARGET:-x86_64-unknown-linux-gnu}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cxx="${CXX:-clang++}"
evidence_dir="${SANITIZER_EVIDENCE_DIR:-$root/sanitizer-evidence}"
mkdir -p "$evidence_dir"
cd "$root"

case "$sanitizer" in
  address)
    rust_fixture="address.rs"
    expected="AddressSanitizer: heap-buffer-overflow"
    native_define="NODES_PROBE_ADDRESS"
    ;;
  leak)
    rust_fixture="leak.rs"
    expected="LeakSanitizer: detected memory leaks"
    native_define="NODES_PROBE_LEAK"
    ;;
  thread)
    rust_fixture="thread.rs"
    expected="ThreadSanitizer: data race"
    native_define="NODES_PROBE_THREAD"
    ;;
  *)
    echo "usage: $0 {address|leak|thread}" >&2
    exit 2
    ;;
esac

out="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/nodes-sanitizer-probe-$sanitizer"
rm -rf "$out"
mkdir -p "$out"

rustc \
  -Zsanitizer="$sanitizer" \
  -Zexternal-clangrt \
  -Cdebuginfo=2 \
  -Cforce-frame-pointers=yes \
  -Clinker="$cxx" \
  -Clink-arg="-fsanitize=$sanitizer" \
  --target "$target" \
  --edition=2024 \
  "$root/tests/sanitizer_probes/$rust_fixture" \
  -o "$out/rust-probe"

"$cxx" \
  -std=c++20 \
  -O1 \
  -g \
  -fno-omit-frame-pointer \
  -fsanitize="$sanitizer" \
  -pthread \
  "-D$native_define" \
  -c "$root/tests/sanitizer_probes/native_probe.cpp" \
  -o "$out/native_probe.o"

rustc \
  -Zsanitizer="$sanitizer" \
  -Zexternal-clangrt \
  -Cdebuginfo=2 \
  -Cforce-frame-pointers=yes \
  -Clinker="$cxx" \
  -Clink-arg="-fsanitize=$sanitizer" \
  -Clink-arg=-pthread \
  -Clink-arg="$out/native_probe.o" \
  --target "$target" \
  --edition=2024 \
  "$root/tests/sanitizer_probes/native_ffi.rs" \
  -o "$out/native-ffi-probe"

run_expected_failure() {
  local label="$1"
  local binary="$2"
  local expected_diagnostic="${3:-$expected}"
  local log="$evidence_dir/probe-$sanitizer-$label.log"
  local status=0

  set +e
  case "$sanitizer" in
    address)
      ASAN_OPTIONS="${ASAN_OPTIONS:-detect_leaks=0:halt_on_error=1:detect_stack_use_after_return=1}" "$binary" >"$log" 2>&1
      status=$?
      ;;
    leak)
      LSAN_OPTIONS="${LSAN_OPTIONS:-exitcode=23:report_objects=1}" "$binary" >"$log" 2>&1
      status=$?
      ;;
    thread)
      TSAN_OPTIONS="${TSAN_OPTIONS:-halt_on_error=1:exitcode=66:history_size=7}" "$binary" >"$log" 2>&1
      status=$?
      ;;
  esac
  set -e

  if [ "$status" -eq 0 ]; then
    echo "ERROR: $sanitizer did not stop the intentional $label defect" >&2
    cat "$log" >&2
    return 1
  fi

  if ! grep -Fq "$expected_diagnostic" "$log"; then
    echo "ERROR: $sanitizer exited $status without the expected diagnostic: $expected_diagnostic" >&2
    cat "$log" >&2
    return 1
  fi

  echo "PASS: $sanitizer detected the intentional $label defect (exit $status)" | tee -a "$log"
}

if [ "$sanitizer" = "address" ]; then
  rustc \
    -Zsanitizer=address \
    -Zexternal-clangrt \
    -Cdebuginfo=2 \
    -Cforce-frame-pointers=yes \
    -Clinker="$cxx" \
    -Clink-arg=-fsanitize=address \
    --target "$target" \
    --edition=2024 \
    "$root/tests/sanitizer_probes/simd.rs" \
    -o "$out/simd-probe"
fi

run_expected_failure rust "$out/rust-probe"
run_expected_failure native-ffi "$out/native-ffi-probe"
if [ "$sanitizer" = "address" ]; then
  run_expected_failure simd "$out/simd-probe" "AddressSanitizer: stack-buffer-overflow"
fi
