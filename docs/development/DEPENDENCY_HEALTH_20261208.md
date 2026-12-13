# Rust dependency health audit — 2026-12-08 JST

Status: **partial audit / review required**. Scope is documentation and a read-only developer script; do not merge on the strength of this report. No product code, dependency manifest, Cargo.lock, workflow, or vendored crate changes.

## Evidence and scope

- Source: [main commit 1daf5712ac431d53aad5bdc8fa8db1e64cde10f5](https://github.com/07egta/NODES/commit/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5), rechecked before writing. Cargo.lock Git blob `2e75d0a09777c90922a67d6dac5467b3f97aa550`; Cargo.toml Git blob `255310281746bb0e7ead8bfa18e9135696da9aa6`. All lock counts below were obtained from that exact commit, not from earlier docs.
- 441 lock entries, 395 distinct names, 27 names with multiple versions; 431 registry entries, 10 local/path entries (four workspace members and six patched crates); zero git-source entries. Lock entries include inactive optional and other-platform dependencies, not an executable bill of materials.
- Existing [audit_dependencies.py](../../scripts/audit_dependencies.py) already inventories metadata declarations and matches tracked license evidence. This change complements it; no new CI or alternative SPDX parser. Existing [DEPENDENCIES.md](../DEPENDENCIES.md), [DEPENDENCY_METADATA.md](DEPENDENCY_METADATA.md), notices and ledgers remain untouched. Search of PR titles/body for dependency audit, cargo-deny, RustSec, MSRV and license found no exact open dependency-health audit title; #1103 owns integration coordination, #885 owns GPU routing, #102 (closed) mentions cargo-deny. Search is not an exhaustive changed-file scan of all concurrent PRs.
- Local execution environment has Python 3.13.5 and Git 2.47.3, but no cargo, rustc or pwsh, and GitHub clone failed DNS. GitHub connector provided source and existing CI evidence. No live Cargo dependency resolution, no actual cargo-audit run, no native Windows or MSRV run in this environment.

## Duplicates (entire lock)

| Name | Versions |
|---|---|
| approx | 0.4.0, 0.5.1 |
| bitflags | 1.3.2, 2.13.2 |
| calloop | 0.13.0, 0.14.5 |
| downcast-rs | 1.2.1, 2.0.2 |
| getrandom | 0.2.17, 0.4.3 |
| glam | 0.14.0, 0.15.2, 0.16.0, 0.17.3, 0.18.0, 0.19.0, 0.20.5, 0.21.3, 0.22.0, 0.23.0, 0.24.2, 0.25.0, 0.27.0, 0.28.0, 0.29.3, 0.30.10, 0.31.1, 0.32.1 |
| hashbrown | 0.16.1, 0.17.2 |
| jni-sys | 0.3.1, 0.4.1 |
| linux-raw-sys | 0.4.15, 0.12.1 |
| miniz_oxide | 0.8.9, 0.9.1 |
| objc2 | 0.5.3, 0.6.5 |
| objc2-app-kit | 0.2.2, 0.3.2 |
| objc2-foundation | 0.2.2, 0.3.2 |
| ordered-float | 2.10.1, 5.4.0 |
| redox_syscall | 0.4.1, 0.5.18, 0.9.5 |
| rustc-hash | 1.1.0, 2.1.3 |
| rustix | 0.38.44, 1.1.6 |
| syn | 1.0.109, 2.0.119, 3.0.10 |
| thiserror | 1.0.69, 2.0.21 |
| thiserror-impl | 1.0.69, 2.0.21 |
| windows-core | 0.58.0, 0.62.2 |
| windows-implement | 0.58.0, 0.60.2 |
| windows-interface | 0.58.0, 0.59.3 |
| windows-result | 0.2.0, 0.4.1 |
| windows-strings | 0.1.0, 0.5.1 |
| windows-sys | 0.52.0, 0.59.0, 0.61.2 |
| xml-rs | 0.8.29, 1.0.0 |

### Feature and consolidation candidates (no removals authorized)

1. **Measure first:** rapier3d-f64 0.32.0 -> nalgebra 0.34.2 lists 18 glam versions; glamx also lists 0.30.10. Cargo.lock does not show whether conversions are active. Compare Windows/Linux normal+build trees, then investigate actual activated conversion features. Do not remove Rapier or nalgebra, and do not count lock-only entries as build savings.
2. **Syn / build cost:** proc-macro-error 1.0.4 -> syn 1.0.109; truck-derivers -> proc-macro-error. Many derives use syn 2 or 3. Candidate is upstream migration and compile-time measurement, not replacing Truck or forcing a semver-incompatible patch.
3. **Compression:** png 0.18.1 -> miniz_oxide 0.8.9; nodes and flate2 -> 0.9.1. Wait for compatible png upstream versions, measure file IO and 3MF/PNG round-trip. Root uses miniz directly, so do not delete it solely because it is also transitive.
4. **XML:** gl_generator 0.14.0 -> xml-rs 0.8.29, nodes -> xml-rs 1.0.0. Build tooling and application XML have different constraints; investigate upstream updates only.
5. **Windows bindings:** glutin, glutin_egl_sys and winit list windows-sys 0.52.0; rustix 0.38.44 lists 0.59.0; eframe/arboard and others list 0.61.2. Target graph required; validate MSVC/GNU ABI and packaging before any alignment.
6. **Explicit features:** root wgpu =27.0.1 has default-features=false and std/gles/wgsl; eframe =0.33.3 has default-features=false and default_fonts/glow/x11; image only png. X11 may be target-gated on Windows and required on Linux. Retain wgpu backend choices and Rhai's no_module/no_time/no_custom_syntax, serde rc/derive and serde_json float_roundtrip pending evidence. The latter has an explicit bit-preserving persistence requirement. rapier enhanced-determinism is intentionally enabled. Root spade uses defaults while sc-kernel requests std only: compare unified features; never assume the narrower declaration wins. No feature is proven unused in this audit. Root has no declared feature matrix; sc-sketch declares solver-profiling. No fabricated GPU/CLI features.

## Known security advisories — fixed database snapshot, partial manual review

RustSec [advisory-db commit b5747e8b3a855e37e7667a550df07110e553de13](https://github.com/RustSec/advisory-db/commit/b5747e8b3a855e37e7667a550df07110e553de13), committer date 2026-12-07T22:07:28Z. Complete recursive tree (not truncated) contained 90 files with matching locked crate names (includes withdrawn, historical and possible placeholders). Read 38 advisory bodies manually, not all 90. Version comparisons below are package-level findings; no exploitation/reachability claim.

| Priority | Locked package | Advisory / finding | Follow-up |
|---|---|---|---|
| P0 | serde_json 1.0.154 | [0649](https://rustsec.org/advisories/RUSTSEC-2026-0649.html) and [0650](https://rustsec.org/advisories/RUSTSEC-2026-0650.html), both dated Dec 6: JSON validation and stack exhaustion; patched >=1.0.157 | Separate authorized update; test persistence bit round-trip, MCP/CLI/codec handling, bounded untrusted JSON and enabled raw_value feature/use. |
| P1 | cgmath 0.18.0 | [0197](https://rustsec.org/advisories/RUSTSEC-2026-0197.html) unsoundness at this exact version; [0196](https://rustsec.org/advisories/RUSTSEC-2026-0196.html) unmaintained; no patched version listed | truck-base and matext4cgmath dependency path. Audit affected calls, request scoped upstream fix; no wholesale Truck migration. |
| P1 | heapless 0.8.0 | RUSTSEC-2026-0574 through 0582: advisory package ranges report patched >=0.9.4, unsoundness warnings. 0579 function range starts at 0.9.2, so do not assert that API exists or is affected in 0.8.0. Other API/feature reachability also unverified. | rstar -> heapless, parry3d-f64 -> rstar. Review exact APIs and compatible upstream release, geometry/physics regression. |
| P2 | paste 1.0.15; proc-macro-error 1.0.4 | RUSTSEC-2024-0436 and 0370, unmaintained, no patched version | simba / truck-derivers upstream migration; these are maintenance warnings, not demonstrated runtime vulnerabilities. |
| P2 | chrono 0.4.45; ttf-parser 0.25.1 | RUSTSEC-2026-0543 and 0192, unmaintained | truck-stepio and owned_ttf_parser consumers respectively. Check upstream status and usage. |
| Not indicated by reviewed ranges | quick-xml 0.41.0, zip 9.7.3, thin-vec 0.2.21, webbrowser 1.2.7, url 2.5.9, rustix 0.38.44/1.1.6, tokio 1.54.1, bytes 1.12.2, crossbeam-epoch 0.9.21, memmap2 0.9.12, rand 0.8.8, ruzstd 0.9.1 | Reviewed IDs 2026-0194/0195, 0545–0548, 0367–0369, 0103, 0257, 0592, 0486, 0384/0386, 0007, 0204, 0186, 0097, 0344 respectively; these locked versions satisfy patched or unaffected ranges | Not an all-advisory clearance; 52 candidate bodies still unread. |
| Withdrawn | smartstring 1.0.1 | RUSTSEC-2026-0249 withdrawn Dec 3 (repository moved) | Do not count withdrawn warning; MPL licensing is separate. |

Exact reviewed RustSec sources are in `crates/<package>/RUSTSEC-<year>-<id>.md` at the fixed database commit above. Run cargo-audit without suppressing advisories and assess applicability, including local patches which may not map to registry advisories. Do not paste attack payloads into production or publicly claim NODES is exploitable from version-only evidence.

## License coverage

Root and three SolidCraft workspace manifests declare MIT OR Apache-2.0; [vendor/README.md](../../vendor/README.md) documents patched Truck stack Apache-2.0 and local changes. The local Rhino codec manifest declares Apache-2.0; check actual upstream text, patches and provenance. Existing checked-in `licenses/crates` has 123 distinct package directories by Git tree path. Two historical JSON ledgers contain 114 and 8 entries; **122 of current 431 registry lock entries match name/version/checksum in their union**; 309 lack a match in these two ledgers. This is a coverage gap in historical ledger attribution, not 309 missing licenses or a conclusion about license compliance. Current source has 441 total packages; checked-in `dependency-manifests.json` was generated for a 303-package historical snapshot (302 name/version matches now), so do not reuse its aggregate counts as current. License file bytes were not rehashed in this session. Existing CI performed fresh metadata inventory on exact source, but the resulting artifact was not retrieved/inspected.

Use the existing inventory tool to rehash checked-in texts and review declarations; use the target-specific normal/build tree to prioritize active dependency notices. Review MPL smartstring, GNU alternative r-efi, ambiguous slash syntax, font/runtime and native binary requirements independently. Retain notices, choose alternatives only after review. No legal clearance or assertion of linked binary coverage.

## Windows and MSRV

All four workspace manifests declare 1.88 (edition 2024); the vendored Rhino codec declares 1.88. [Rapier 0.32.0 manifest](https://github.com/dimforge/rapier/blob/v0.32.0/crates/rapier3d-f64/Cargo.toml) declares 1.86 and Apache-2.0; [manifold-rust 0.19.6 manifest](https://github.com/larsbrubaker/manifold-rust/blob/v0.19.6/Cargo.toml) declares 1.77 and Apache-2.0. wgpu 27.0.1 [release README](https://docs.rs/crate/wgpu/27.0.1/source/README.md) states workspace MSRV 1.88 (core policy differs). Exact nalgebra 0.34.2 upstream manifest could not be retrieved; do not infer its MSRV from another version. Actual target-resolved dependency rust-version fields may exceed root declaration and are unmeasured here.

[Check run 47923847914](https://github.com/07egta/NODES/actions/runs/47923847914) completed success; API head_sha equals pinned source. Linux job 146993780656 and Windows job 147011586036 completed success, including checked-out SHA verification, dependency inventory, tests, release binaries and packaged CLI. CI workflow uses Rust 1.100.0, Windows 2022, MSVC x64. Six other Check runs returned cancelled and are not counted as success. Windows job depends on Linux. This is native CI build/test evidence at 1.100.0, not MSRV 1.88, GPU driver, GUI, ARM64, MinGW or installer assurance.

Run the declared MSRV check natively on MSVC and repeat on Linux as appropriate; review target-resolved rust-version candidates, build errors and dependency constraints. Decide between an explicit supported minimum policy and compatible dependency selection in a separate authorized change. Do not silently bump or downgrade.

## Reproduce

New helper [audit_dependency_health.py](../../scripts/audit_dependency_health.py), Python 3.11+ and Git, from a clean trusted checkout. Developer-only Python requirement; no runtime dependency for NODES. Output must be a new directory outside the checkout. Use separate directories for runs. It records checkout SHA, UTC, SHA256 of tracked Cargo inputs, lock duplicates, commands/exit status and raw stdout/stderr; no updates/install commands. Cargo uses --locked, offline by default; use --online explicitly if a trusted dependency cache is absent. Build outputs may use the normal ignored target directory. Review raw receipts; do not publish local paths or private metadata without review.

```powershell
python scripts/audit_dependency_health.py --self-test
python scripts/audit_dependency_health.py --output ../nodes-audit-static
# Cargo and Rust must be installed. Use --online if cache is missing.
python scripts/audit_dependency_health.py --output ../nodes-audit-resolved --resolve --check-msrv
# Prepare a separate clean local RustSec Git checkout at the recorded commit.
# Install and version-pin cargo-audit separately, outside this project.
python scripts/audit_dependency_health.py --output ../nodes-audit-security --db ../advisory-db --db-rev b5747e8b3a855e37e7667a550df07110e553de13
```

MSRV check requires an already installed 1.88 Rustup toolchain and native Windows MSVC host; it does not install one. Cargo metadata filtered by platform is a candidate view; cargo tree normal/build and feature edges are the closer approximation to build selection, not a definitive link map. Run on each native target to distinguish host build-dependencies. Existing license script is called with full metadata. Security command uses a fixed clean database, --no-fetch and --no-yanked (yanked analysis out of scope); known local audit config paths are refused to avoid silently ignored advisories. A historical DB may fail freshness checks: record that failure and rerun with a newer explicit commit for current evidence, never substitute a clean result. Tool and configuration environment can still affect results. Cargo-audit may exit nonzero due to findings, missing tools or invalid DB; review raw JSON and stderr. Exit 0 means requested command execution, not legal/security approval; static-only mode deliberately does not require Cargo. Exit 2 flags unsuccessful/unverified requested operations; exit 3 flags source/input changes. No automatic dependency fixes. Reference: [Cargo tree](https://doc.rust-lang.org/cargo/commands/cargo-tree.html), [Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html), [RustSec cargo-audit](https://github.com/rustsec/rustsec/tree/main/cargo-audit).

### Validation of this change

- Script blob `65fde4dcd6139c5443ce9b2f534c126c024b31d3` matched locally tested bytes.
- Python 3.13.5: self-test 3/3 (duplicate counts, numeric Rust version comparison, resolved metadata/unknown MSRV); py_compile passed.
- Clean synthetic Git checkout: static receipt and input preservation passed; requesting resolution/MSRV without Cargo and with non-Windows host returned exit 2 and recorded unverified rather than success. These are fixture tests, not a NODES build.
- RustSec advisory version screening is partial as described. Full scanner, full current license attribution, resolved features, actual Rust 1.88 build and Windows hardware validation remain unverified. New PR CI is distinct from the main CI above. No main merge.

## Prioritized follow-up

P0: confirm serde_json advisory with complete locked audit, affected feature/API review and separately authorized patched-version change. P1: resolve Windows active graph, fresh license ledger coverage, MSRV test and heapless/cgmath advisories. P2: measure duplicate build cost and review upstream maintenance warnings; retain major dependency architecture. Close none of the related issues on this evidence.
