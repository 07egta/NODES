# Locked workspace build audit — 2026-12-09

## Scope and pinned inputs

Audited main commit: `ce63f51c848f4d91eea199396165a292f2e11f2d` ([source](https://github.com/07egta/NODES/commit/ce63f51c848f4d91eea199396165a292f2e11f2d)).
This is a documentation-only receipt: no manifest, lockfile, vendor, source, build script or CI configuration changes. The objective is dependency-resolution reproducibility, not bit-for-bit identical executable output, offline availability, security clearance, or proof of the declared minimum Rust version.

- Root package: nodes 0.1.0, edition 2024, rust-version 1.88; workspace resolver 3.
- Members: root, crates/sc-geom, crates/sc-kernel, crates/sc-sketch. All three SolidCraft packages are 0.26.0, edition 2024, rust-version 1.88.
- Root Cargo.lock format 4; Git blob `2e75d0a09777c90922a67d6dac5467b3f97aa550`; root Cargo.toml blob `255310281746bb0e7ead8bfa18e9135696da9aa6`.
- The six path patches under vendor are present and their package names/versions match source-less lock entries: cadmpeg-codec-rhino 0.6.12, matext4cgmath 0.1.0, truck-geometry 0.5.0, truck-meshalgo 0.4.0, truck-shapeops 0.4.0, truck-stepio 0.3.0.
- Root exact version pins (manifold-rust 0.19.6, wgpu 27.0.1, the three cadmpeg packages 0.6.12, rapier3d-f64 0.32.0, eframe 0.33.3, spade 2.15.1, xml-rs 1.0.0, miniz_oxide 0.9.1, rhai 1.27.0) are present in the lock. The additional versions of miniz_oxide and xml-rs are distinct resolved identities, not evidence of corruption.
- tools/gpu-compute and tools/gpu-nurbs-lab declare independent workspaces without checked-in lockfiles, outside this product lock contract. The vendor codec's own lockfile is not the root workspace resolver input.

## Static checks performed

The GitHub contents API supplied the pinned Cargo.lock and the complete, non-truncated Git tree. Parsed the lock's package records and dependency strings; checked identities, registry checksum syntax, and whether every dependency string maps uniquely to a name/version/source identity. Compared local manifest package declarations and root exact pins to the locked identities.

| Check | Observed |
| --- | --- |
| Package records / unique identities | 441 / 441 |
| crates.io registry records | 431 |
| Source-less records | 10 (four members + six patches) |
| Non-registry external sources | 0 |
| Registry checksum format failures | 0 |
| Dependency references | 1,217 |
| Missing or ambiguous dependency reference destinations | 0 |

This is a structural scan, not Cargo's feature/target/semver resolution or a rehash of downloaded archives. No reproducibility-related dependency mismatch identified; no version changes justified by this scan. Security findings are tracked separately; the lock still contains serde_json 1.0.154, with the proposed minimal update already owned by #1591.

## Existing coverage and non-duplication

- [#1257](https://github.com/07egta/NODES/pull/1257): Windows-first Cargo feature matrix, including workspace row. Do not duplicate its script.
- [#1271](https://github.com/07egta/NODES/pull/1271): dependency health/MSRV audit script and receipt.
- [#1487](https://github.com/07egta/NODES/pull/1487): SBOM/RustSec/target license evidence.
- [#1591](https://github.com/07egta/NODES/pull/1591): Cargo.lock serde_json version/checksum candidate, left untouched.
- [#1178](https://github.com/07egta/NODES/pull/1178), [#1116](https://github.com/07egta/NODES/pull/1116), [#1103](https://github.com/07egta/NODES/pull/1103): integration smoke, packaging and merge coordination, respectively.

Reviewed these PRs and changed paths; targeted searches for Cargo, lockfile, reproducible, dependency and locked workspace titles/keywords. This is not an exhaustive concurrent PR-file scan. Existing `scripts/audit_dependencies.py` and `.github/workflows/windows.yml` already validate locked metadata and build the desktop/CLI; avoid adding competing scripts or workflows.

## CI evidence: distinguish current SHA from historical inputs

- Current main [Check 48285624337](https://github.com/07egta/NODES/actions/runs/48285624337): push event, head SHA `ce63f51c848f4d91eea199396165a292f2e11f2d`, pending with no job rows at observation. No current-SHA compile/test pass claimed. Auto-merge run 48285624381 was cancelled and is irrelevant to build qualification.
- Historical main `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`: [Check 47923847914](https://github.com/07egta/NODES/actions/runs/47923847914), Linux job [146993780656](https://github.com/07egta/NODES/actions/runs/47923847914/job/146993780656) and Windows job [147011586036](https://github.com/07egta/NODES/actions/runs/47923847914/job/147011586036) both completed successfully. Job steps confirm Linux metadata/check/clippy/test/release and Windows test/release/metadata audit succeeded. Complete recursive trees at the two commits have identical blobs for all 14 tracked Cargo.toml/Cargo.lock files; neither tree has a tracked .cargo configuration or rust-toolchain file. Current main is 160 commits ahead in the GitHub comparison. This proves unchanged manifest/lock inputs relative to that historical success, not unchanged source code, native build scripts, environment or current build success.
- Current Check pins Rust 1.100.0. It runs root `--all-targets` checks/tests and release bins, not explicit `--workspace` test coverage. Windows job depends on Linux. Workspace validation remains separately necessary.
- Local environment has no cargo/rustc on PATH and GitHub clone DNS resolution fails. No Cargo command or Windows build was executed locally.

## Reproduce on Windows x64 MSVC (PowerShell 7)

Use a fresh checkout, MSVC build tools and Rust 1.100.0 installed as in Check. Run at the repository root. The pinned SHA below reproduces this baseline; to test a candidate replace it with that exact candidate SHA and label the result accordingly. Keep the checkout detached/clean; do not run cargo update or generate-lockfile to make the test pass.

```powershell
$expected = 'ce63f51c848f4d91eea199396165a292f2e11f2d'
git checkout --detach $expected
if ($LASTEXITCODE -ne 0) { throw 'Checkout failed' }
$head = git rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $head -ne $expected) { throw 'Wrong checkout' }
$dirty = git status --porcelain
if ($LASTEXITCODE -ne 0 -or $dirty) { throw 'Require a clean checkout' }
$paths = @(git ls-files -- Cargo.toml Cargo.lock ':(glob)**/Cargo.toml' ':(glob)**/Cargo.lock')
if ($LASTEXITCODE -ne 0 -or 'Cargo.lock' -notin $paths) { throw 'Missing tracked lockfile' }
function InputHashes {
    foreach ($p in ($paths | Sort-Object -Unique)) {
        "$p $((Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash)"
    }
}
$before = @(InputHashes)
rustc +1.100.0 -vV
if ($LASTEXITCODE -ne 0) { throw 'rustc unavailable' }
cargo +1.100.0 --version
if ($LASTEXITCODE -ne 0) { throw 'cargo unavailable' }
$hostLine = rustc +1.100.0 -vV | Select-String '^host: x86_64-pc-windows-msvc$'
if ($LASTEXITCODE -ne 0 -or -not $hostLine) { throw 'Expected Windows x64 MSVC host' }
$metadata = Join-Path ([IO.Path]::GetTempPath()) ("nodes-cargo-" + $expected + "-" + [Guid]::NewGuid() + ".json")
try {
    cargo +1.100.0 metadata --locked --format-version 1 | Set-Content -Encoding utf8NoBOM -LiteralPath $metadata
    if ($LASTEXITCODE -ne 0) { throw 'Locked metadata failed' }
    cargo +1.100.0 check --workspace --all-targets --locked
    if ($LASTEXITCODE -ne 0) { throw 'Workspace check failed' }
    cargo +1.100.0 test --workspace --all-targets --locked
    if ($LASTEXITCODE -ne 0) { throw 'Workspace tests failed' }
    cargo +1.100.0 build --release --locked --bins -p nodes
    if ($LASTEXITCODE -ne 0) { throw 'Release binaries failed' }
} finally {
    $after = @(InputHashes)
    if (Compare-Object $before $after) { throw 'Cargo input bytes changed' }
    git diff --exit-code HEAD -- Cargo.toml Cargo.lock ':(glob)**/Cargo.toml' ':(glob)**/Cargo.lock'
    if ($LASTEXITCODE -ne 0) { throw 'Tracked Cargo inputs changed' }
    $end = git rev-parse HEAD
    if ($LASTEXITCODE -ne 0 -or $end -ne $expected) { throw 'Checkout SHA changed' }
    Write-Output "SHA: $expected"
    Write-Output "Input SHA256 (working tree; line endings may differ across OS):"
    $after
    Write-Output "Metadata output (if generated): $metadata"
}
```

Retain command output, exit codes, exact checkout SHA, compiler/host, metadata and before/after hashes; report each command independently. Repeat with a fresh target directory if cold-build evidence is required. For Linux use the same four locked Cargo commands with the CI desktop libraries installed and record the native Linux host. A locked-resolution failure is not interchangeable with registry/network, native toolchain or compiler failures; classify errors before changing anything. No byte-identical binary guarantee follows from a lockfile.

Acceptance: exact SHA, locked metadata/check/workspace tests/release all exit zero, no tracked Cargo input change; failures/pending/skipped remain non-passes. Rust 1.88 compatibility and independent GPU workspaces are separate checks.
