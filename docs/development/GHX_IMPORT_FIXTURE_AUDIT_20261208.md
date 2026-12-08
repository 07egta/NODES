# GH/GHX independent import fixture audit — 2026-12-08

Base main: `29305e2b9b9015ac1143966cab004438eed03623`. Scope: tests and a dedicated exact-head CI workflow only; no production code, codec, registry, evaluator, GH SDK, or native .morph persistence changes. Refs #1048, #261; #1045 remains untouched.

## Coordination

Reviewed changed-file lists of #857 (GHX parser), #1123 (reviewed endpoints), #1100 (migration report), #1159 (cross-boundary native E2E), #1234 (export golden), #1201 (load performance), #1453 (typed defaults and opaque cluster), and #1225 (#1045 persistence). The new fixture directory, integration test targets and workflow are distinct; no dependency on unmerged PRs. This audit is not an implementation of GHX export, GH binary or native multi-output migration.

## Coverage

- Original XML archives: see [fixture manifest](../../tests/fixtures/ghx-import-audit/README.md). Positive numeric cases test actual native input keys, source node identity, port indices, ordered fan-in, and independent arithmetic.
- Unknown component intentionally has a standard-looking display name, a nonzero library GUID, and two distinct output instance GUIDs. The report must retain both lanes in archived source order, plus the unresolved source. Conversion must refuse rather than route an unknown output to primary.
- Missing explicit default and missing pivot: mapped candidates are not a success metric. Refusal preserves existing destination and input files. Successful scalar native save/load uses the existing codec without changing it.
- Binary .gh: negative extension-boundary checks using an actual MIT-licensed upstream small A+B sample from RustHopper (see [provenance](../../tests/fixtures/ghx-import-audit/external/PROVENANCE.md)), plus two deliberate invalid-format probes. No binary decoder on audited main, and no Rhino/Grasshopper runtime validation. GHX export and real multi-output conversion are not verified.

## Separately classified codec reproduction

`ghx_import_codec_gap_repro` demonstrates that slider Min/Max/Digits differences are preserved as inert source XML but collapse to the same native Number graph. A green test here confirms the loss still occurs, not full compatibility. When slider metadata is supported, replace this baseline characterization with positive preservation assertions. Do not close #1048 or #261 on this basis.

## Reproduce

```sh
cargo test --locked --test ghx_import_fixture_audit
cargo test --locked --test ghx_import_codec_gap_repro
```

The dedicated workflow checks out the PR head SHA rather than the synthetic merge SHA, and runs the two targets independently. Existing Check workflow covers repository-wide fmt/check/strict Clippy/test on its own merge checkout. A queued, skipped, cancelled or failed run is not a passing result. Local container had no Cargo/rustfmt and could not resolve github.com; only CI can establish compilation and runtime results here. No Rhino result is claimed.
