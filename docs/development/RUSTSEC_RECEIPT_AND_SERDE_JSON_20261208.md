# Rust dependency audit: actual CI receipt and minimal serde_json candidate

2026-12-08 UTC. This is a **draft remediation candidate**, not a security clearance.

## Scope and coordination

- Initial main: `29305e2b9b9015ac1143966cab004438eed03623`; refreshed base: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Compare shows two intervening commits, four math/project-diff source/test paths, no Cargo files. Both have root lock blob `2e75d0a09777c90922a67d6dac5467b3f97aa550`.
- [#1271](https://github.com/07egta/NODES/pull/1271) owns dependency health collector/MSRV evidence; [#1487](https://github.com/07egta/NODES/pull/1487) owns RustSec workflow, SBOM and security release evidence. Their changed paths were inspected; neither edits Cargo.lock. No duplicate scanner, CI workflow or license policy is introduced here. Other open PRs were searched for serde_json/dependency updates; not an exhaustive conflict audit.
- Root lock: 441 packages, 431 registry entries, 10 path entries; four workspace members. Lock entries include inactive/other-platform/dev packages. Not a binary inventory.

## Actual cargo-audit evidence (before candidate)

Reused the real [Security release evidence run 48017324303](https://github.com/07egta/NODES/actions/runs/48017324303), [RustSec job 147309455536](https://github.com/07egta/NODES/actions/runs/48017324303/job/147309455536), from #1487.
- PR head: `a5924f2cd2f7c651429b702d17fd010660069a98`; actual checkout per artifact: `15d21b986604d315ecf7883796f578e24b32aec7`. The artifact's exact lock bytes match both audited main revisions' Git blob. This is **same-lock evidence**, not a claim that the full trees are identical.
- cargo-audit 0.23.0 installed; DB clone began 2026-12-08 09:31:06.8275298 UTC (job log); pinned DB `c12b32d91533e8987f841fbe08cb8b77da0058fb` (artifact advisory-db-sha.txt). DB HEAD commit time 08:22:59 UTC; 1,628 advisories loaded per audit.json. JSON DB last-commit/last-updated fields are null, so use the separate receipt, not guessed timestamps.
- Independently retrieved DB tree and selected advisory files via GitHub during this audit (approximately 10:12–10:15 UTC, 19:12–19:15 JST; full DB not downloaded locally). [DB snapshot](https://github.com/RustSec/advisory-db/tree/c12b32d91533e8987f841fbe08cb8b77da0058fb).
- [Artifact 16152324697](https://github.com/07egta/NODES/actions/runs/48017324303/artifacts/16152324697), ZIP SHA-256 `ec09c7255de827e81c1da661319e8d5ea6ffa73adf88914e09bae47525e02189`, independently matched upload log. audit.json SHA-256 `d311797f46b89265a2186c2730e2d644c7aae8e5bf39a1813050fd5b4294f1ae`. Root lock SHA-256 `3cd534867232bfd10f21e6ff697cb26f4e199110c8b7c86649966b87f6b4758c`.
- Scanner exit 1; settings contain no advisory ignores, severity or target filters. **269 yanked-lookup errors** in the job log; yanked coverage incomplete. The valid JSON vulnerability and informational lists are retained, not an all-clear. A separate upstream-heads job failed; both target inventory jobs passed. Overall security workflow failed.

| Classification | Package (locked) | Evidence / action |
|---|---|---|
| Vulnerability, priority remediation | serde_json 1.0.154 | RUSTSEC-2026-0649, -0650, -0659; fixed ranges intersect at >=1.0.157. Root and standalone vendor lock both contain old version. Root candidate below. |
| Unmaintained | cgmath 0.18.0 | RUSTSEC-2026-0196; parents matext4cgmath and truck-base. Plan upstream geometry compatibility, no replacement here. |
| Unmaintained | chrono 0.4.45 | RUSTSEC-2026-0543; parent truck-stepio. Preserve STEP date/serialization behavior. |
| Unmaintained | paste 1.0.15 | RUSTSEC-2024-0436; parent simba. Coordinate with physics/nalgebra owner. |
| Unmaintained | proc-macro-error 1.0.4 | RUSTSEC-2024-0370; parent truck-derivers. Macro/build compatibility before replacement. |
| Unmaintained | ttf-parser 0.25.1 | RUSTSEC-2026-0192; parent owned_ttf_parser. Validate fonts/GUI before upgrade. |
| Unsound | cgmath 0.18.0 | RUSTSEC-2026-0197; no patched range, function-level review required. |
| Unsound | heapless 0.8.0 | RUSTSEC-2026-0574 through -0582 (9 warnings); parent rstar 0.12.2. Verify actual affected API usage and upstream-compatible migration. |
| Yanked candidate, incomplete coverage | pin-project-lite 0.2.18 | One yanked warning in JSON; 269 index errors mean independent registry verification needed. Parents futures-util, polling, tokio, tracing. No blind update. |

Totals from actual JSON: 3 vulnerability entries (one package), 5 unmaintained warnings, 10 unsound warnings and 1 yanked warning (provisional). Not CVSS scores, not demonstrated NODES exploitability, not a complete vulnerability inventory beyond this DB/tool scope.

## Target/feature evidence and unnecessary dependencies

Recovered [Linux artifact 16155233062](https://github.com/07egta/NODES/actions/runs/48017324303/artifacts/16155233062) and [Windows artifact 16151191946](https://github.com/07egta/NODES/actions/runs/48017324303/artifacts/16151191946). Both report the same actual checkout SHA above.
- Linux default-feature normal/build candidate graph: 322 packages; Windows MSVC: 296. All rows in each report matched root lock by name/version/source/checksum (path entries by null source/checksum). Linux lock hash matches exact bytes. Windows report hash `52af13482e4b2d40c3d50593ae6777ab4a0508a75cac4506e01459e66230d034` equals SHA-256 of the exact Linux lock after LF->CRLF conversion; inferred line-ending explanation, not independently recovered Windows lock bytes.
- All eight distinct names from the audit findings appear in both target candidate graphs. serde_json resolved features include float_roundtrip, raw_value and unbounded_depth; the last two are also declared by the vendored Rhino codec. Presence does not establish function reachability or linked binary membership. Review project/JSON load, CLI, CAD codec and non-ASCII errors.
- 18 glam versions appear in both reported candidate graphs, with lock parents glamx/nalgebra. No feature/ABI analysis proving removability or actual binary bloat. Do not delete by duplicate count alone.
- wgpu 27.0.1 and bytemuck 1.25.2 are directly used in `src/compute_wgpu.rs` (device/queue and cast_slice/try_cast_slice), despite the default desktop GUI using glow. xml-rs 1.0.0 provides xml used by `src/ghx.rs`; the older 0.8.29 is also locked via gl_generator. cadmpeg core/IR/codec are explicitly used by `tests/rhino9_codec_compat.rs`. No direct dependency proven unused. A negative code-search result is not proof of absence.
- Complete cargo-machete/cargo-udeps checks across workspace, tests, examples, platform cfg and macros were not executable locally; removal remains unverified.

## Narrow candidate: root serde_json 1.0.154 -> 1.0.157

The registry index [serde_json](https://github.com/rust-lang/crates.io-index/blob/master/se/rd/serde_json), observed blob `eb18e890dd6a80c3ceba2557f9051641a1e45b30`, lists 1.0.157 published 2026-12-07 03:08:15 UTC, yanked=false, archive checksum `debc07d7854b58dfc9e9b75c1ed833dbc8fa7e5a1458fc0c7e33d217567eb9cc`. Compared both index records: all non-dev dependency declarations, features/features2 and declared MSRV 1.71 are identical. Dev-only trybuild requirement changed ^1.0.108 -> ^1.0.125; not part of root normal dependency graph. The published archive itself was not downloaded or rehashed here.

Root Cargo.toml already allows version 1 and enables float_roundtrip. The sole root lock entry has no version-qualified incoming reference; only its version and registry checksum change. Candidate lock blob `b9ab24bbba3cf022dc34630605205aa647beba25`, SHA-256 `20989cb62fb18020869561eb453c3a98d07c2094eb697d207a892d2b9a6f595f`. Python tomllib parsed both locks; 441 entries each; exactly one differing package, only version/checksum, identical dependency lists and every other field/package. No manifest, feature, vendor source, other dependency or existing CI changes. **This is a registry-derived lock candidate, not output of a successful Cargo resolver.** Do not merge until the exact-head validation below succeeds.

## Unchecked scopes

- Standalone `vendor/cadmpeg-codec-rhino/Cargo.lock` (69 entries, 68 registry, one path; blob `727eb6f3136e8b616aefdfa18a7a5d644b5eee96`) also locks serde_json 1.0.154; separate scanner run not performed. Preserve upstream standalone lock until its own tests/owner review. The patched root lock controls the desktop path dependency resolution, not standalone vendor builds.
- `tools/gpu-compute` and `tools/gpu-nurbs-lab` are independent opt-in workspaces, no tracked separate Cargo.lock at audited tree; their actual resolved graph was not scanned. The root lock cannot certify them. Other vendored code, native libraries, OS, GPU driver, build scripts, runtime binary membership, license/reproducible archives, malicious code and advisories outside this DB remain unverified.
- No local Rust toolchain/cargo/cargo-audit installed; direct GitHub clone DNS failed. No local compilation, real candidate scan, MSRV build, or Windows GUI execution claimed. Existing main CI run 48037318063 on initial base was queued when first queried; #1271 Check 47943058698 completed success on its separate branch, not a candidate pass.

## Reproduce and release gate

Use a trusted disposable clean checkout of the pinned base and a separate fresh DB checkout, with a functioning Cargo registry. Run:
```sh
git rev-parse HEAD
cargo update -p serde_json --precise 1.0.157
git diff -- Cargo.lock
cargo metadata --locked --format-version 1
cargo test --workspace --all-targets --locked
cargo build --release --locked --bins
cargo tree --locked -i serde_json -e features
cargo audit --version
git -C /path/to/advisory-db rev-parse HEAD
cargo audit --db /path/to/advisory-db --no-fetch --no-yanked --file Cargo.lock --json
```
The resolver must produce exactly the candidate lock (no extra changes); compare SHA-256, then run both Linux and Windows and the existing persistence/Rhino/GHX regression suites. Record UTC DB acquisition, exact source/checkout SHA, lock hash, tool version, JSON and exit status. The no-yanked scan explicitly excludes yanked checks; separately run a fully functional index/yanked audit. Confirm all three serde_json advisories no longer match; do not assume other warnings disappear. Root and vendor independent locks must be scanned separately; generate temporary locks for opt-in GPU workspaces only in a disposable checkout and record their resolution. For declared Rust 1.88, perform explicit MSRV tests rather than inferring from the normal CI toolchain 1.100.0. Rerun #1487's inventory after the update and reconcile notice/ledger coverage with its owner.

Normal Check CI is already triggered on pull requests; record candidate head and actual merge checkout separately in PR discussion. Keep this draft until resolver, compatibility and re-audit results are available. No issue closure, auto-merge or main write.
