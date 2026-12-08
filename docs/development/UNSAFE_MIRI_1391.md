# Issue #1391: unsafe境界・Miri検証記録

## 基準と結論

- 監査対象 main SHA: 29305e2b9b9015ac1143966cab004438eed03623（2026-12-08）。
- 通常CI toolchain: Rust 1.100.0。Cargo.tomlのMSRV宣言: 1.88。rust-toolchain.tomlは存在しない。
- Miri専用toolchain: nightly-2026-12-01に固定。通常ビルドのtoolchain・MSRV・Cargo.toml・root Cargo.lockは変更しない。
- このPRは検査用の独立crate、隔離UB fixture、条件付きCI、監査記録のみ。製品コードのunsafeやallocatorは追加しない。
- GitHubのコード検索は0件を返したが incomplete_results=true であり、検索結果を「unsafeなし」の証明には使わない。以下は列挙したファイルの直接確認結果であり、全807 Rustファイル・全vendor・全transitive dependencyを網羅した安全証明ではない。

## unsafe / FFI / 所有権境界

| 境界 | 確認内容 | 検証方針 |
|---|---|---|
| CPU compute | src/compute.rs は純RustのCPU基準計算と VectorAccelerator trait。直接unsafe/extern/raw pointerなし。既存unit testはStub adapterで成功・不正結果・取消を検証する | 独立Miri crateから同じファイルをpath importし、CPU結果・mock fallback・所有権を実行 |
| GPU | src/compute_wgpu.rs はwgpuのsafe API、bytemuckのsafe cast APIを利用。GPU driver/OS/backendの内部FFIは外部crate境界 | MiriでGPUを初期化しない。VectorAccelerator mockで契約を検証。実GPUは既存ignored test/別CIで扱う |
| GPU実験crate | tools/gpu-computeは独立workspace。wgpu / pollster / bytemuck / nagaを使い、root desktop workspaceには含まれない | Miri harnessからリンクしない。shader/driver/FFIはNaga検証・native GPU CI・実機試験の範囲 |
| SIMD | mainにはPR #974のAVX実装は未統合。Draft #974のsrc/math_nodes/batch.rsには #[target_feature(enable="avx")] unsafe関数、_mm256_loadu_pd / _mm256_storeu_pdがある。実行前にis_x86_feature_detected!("avx")を確認し、chunks_exact_mut(4)で4要素範囲を作る | MiriはAVX intrinsics/target_feature実行環境ではない。AVX pathをMiriで実行したとは扱わない。mainの純Rust CPU reference/fallbackをMiri対象にする。#974のscalar fallbackは同PRがmainへrebaseされた後に直接pathで追加検証する |
| pointer / borrow | 手動確認したsrc/engine.rsのstd::ptr::eqはsafe pointer identity比較であり、raw pointer dereferenceではない。列挙したfirst-partyファイルにextern blockやraw pointer dereferenceは見つからなかった | disjoint mutable/shared borrowをMiriで検証。MaybeUninitの完全初期化prefixのみraw slice化する |
| uninitialized memory | 列挙した製品ファイルではMaybeUninit / set_len / transmuteを確認できなかった | test-onlyで全slot初期化後のMaybeUninit sliceを検証し、未初期化readの隔離fixtureがMiriに拒否されることを確認 |
| Arena / allocator | mainに独自Arena allocator実装・直接依存のarena crateは確認できない。#1360は別Issue。#1361はscratch poolの別Issue | 製品allocatorを新設しない。Vecのcheckpoint/truncate/drop/capacity再利用を安全な参照モデルで検証。これは本番Arenaの性能・正当性試験ではない |
| codec / 型変換 | computeのf32→f64→f32とprimitive little-endian byte表現を分離して検証。CADMPEG等の完全なCAD codecはMiri harnessに取り込まない | primitive roundtripのみMiri。CAD codec全体・外部FFIは通常fixture/native testで別途検証 |

### 手動で直接確認したfirst-partyファイル

src/compute.rs、src/compute_wgpu.rs、tools/gpu-compute/src/lib.rs、src/engine.rs、src/math_nodes.rs、src/gh_vector.rs、src/mesh_gpu.rs、src/physics.rs、src/script.rs、src/nodes_shape.rs、src/lib.rs、src/main.rs、crates/sc-geom/src/lib.rs、crates/sc-kernel/src/lib.rs、crates/sc-sketch/src/lib.rs。

この範囲で直接確認できたraw-pointer関連箇所はsrc/engine.rsのsafeなstd::ptr::eqテストのみ。vendor以下、依存crate内部、OS/GPU driverのFFIは別途の完全監査が必要。

## 既存PRとの重複回避

- #974: perf/math/vector AVX batch。head cebb6c5cc277de722957664c43ed24af991c5fed、base f19b5ba7308be052fc06a8657c065667c6e0b027。現在のmainに対して90 commits behind / 8 ahead、compare status diverged。AVX unsafe実装の所有者はこのDraftであり、本PRはそのコードを編集・複製しない。
- #1187: src/gh_maths.rsのlist scratch再利用。PR本文でunsafe/new dependencyなしと明記。変更ファイルが異なる。
- #1188: vector frame batch fixture。#974のSIMD kernelを再実装せず、別のsafe evaluation hook。変更ファイルが異なる。
- #804: point-cloud neighbor scratch。point_cloud.rsの再利用候補であり、本PRは変更しない。
- #1356 / #1360 / #1361: SIMD、Arena、memory poolの別Issue。実装を横取りせず、今回の対象は境界監査と検査だけ。
- mainの最新基準はPR作成直前に再取得したSHA。古いPRのCI結果を本PRの成功として流用しない。

## Miri harness

tools/miri-probesはroot workspaceとは独立した依存なしcrate。製品のsrc/compute.rsを相対pathで直接importするため、CPU基準計算は複製コードではない。GPU、GUI、wgpu、platform FFIをbuild graphに含めない。

Miri対象テスト:
1. 実際のcompute::add_vectors CPU referenceとmock acceleratorの不正出力fallback。
2. 0 / 1 / 63 / 64 / 255 / 256 / 257 / 1025要素の境界、f32/f64変換と結果bit。
3. Vec-backed checkpoint scratchのrewind、drop exactly once、capacity保持。
4. split_at_mutによる共有/排他的borrow境界。
5. 全要素を初期化してからMaybeUninit配列をslice化するpointer境界、f32 little-endian primitive roundtrip。
6. 別binに隔離した未初期化readとuse-after-free。通常テストでは実行せず、MiriがUndefined Behavior診断を出すことだけを確認する。

Miri jobは既存Check workflowに追加し、PRタイトルに#1391がある場合またはworkflow_dispatch時だけ実行する。Ubuntu 24.04、30分timeout、nightly-2026-12-01 + miri/rust-src。通常のlinux/windows job、Rust 1.100.0、MSRV、root dependenciesは変更しない。

## 再現コマンド

    rustup +nightly-2026-12-01 component add miri rust-src
    cargo +nightly-2026-12-01 miri setup
    cargo +nightly-2026-12-01 miri test --locked --manifest-path tools/miri-probes/Cargo.toml --lib miri_ -- --test-threads=1
    bash scripts/check_miri_ub.sh

通常CIの既存ゲートは引き続き次を実行する。

    cargo fmt --all -- --check
    cargo check --all-targets --locked
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --all-targets --locked

## 未確認事項・制限

- 作業コンテナにはcargo/rustcがなく、github.comのDNS解決も失敗したため、ローカルRust compile/fmt/Clippy/test/Miriは実行できていない。CIの対象SHA結果を別途確認し、未実行を成功扱いしない。
- #974はmainより90 commits遅れている。AVX intrinsicのMiri実行、PR rebase後のscalar fallback Miri、AVX native runtime testは未確認。
- GPU driver、wgpu、OS FFI、CADMPEG codec、vendored third-party crate内部はこのMiri harnessの実行範囲外。
- mainの全Rustソース・全依存のunsafe/FFIを網羅的に列挙したとは主張しない。追加監査では各crateのunsafe検索、Cargo treeのtarget別確認、vendorの上流revision/license確認を続ける。
- Vec-backed arena testは標準Vecのdrop/reuseを確認するだけで、#1360の本番Arena allocatorやallocator性能を検証しない。
- intentional UB fixtureはMiri検出器の自己テストであり、製品コードの不具合再現ではない。
- 速度向上、全unsafeの安全性、GPU/Windows実機の安全性を主張しない。Issue #1391はこのDraftだけで自動closeしない。

