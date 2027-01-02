# 依存ライブラリ・ライセンス確認記録

確認日: **2026-11-26 UTC**

対象 Cargo.lock SHA-256: `39580f7254769a1ad65c48d05472dee4db82709713e9ba1dd8d633290f03f6ca`

本体の [MIT](../LICENSE-MIT) / [Apache-2.0](../LICENSE-APACHE) 方針は維持している。今回の依存監査・notice 追補では Cargo.toml、Cargo.lock、依存の機能フラグを変更していない。

## 実装言語との関係

[実装言語方針](LANGUAGE_POLICY.md) に従い、本体はRust、他言語は必要な補助用途に限定する。既存のPython監査・検証ツール、PowerShellビルド補助、Rust側に組み込んだRhaiユーザースクリプトは継続する。通常の本体利用に外部のPython/Node.js/.NET runtimeを要求しない。

Rust製crateであることだけでは、依存先の言語や配布条件を確認したことにはならない。新しい他言語ライブラリやruntimeを使う場合は、Rustで代替しない理由、境界、Windows配布への影響と確認結果を記録する。言語方針の更新は、以下の既存監査の対象・ライセンス選択・未確認事項を変更しない。

## 最新の CI による宣言・同梱本文の確認

[通常CI run 45852634502](https://github.com/07egta/NODES/actions/runs/45852634502) のLinux依存監査は成功した。`cargo metadata --locked --format-version 1` の実データを [audit_dependencies.py](../scripts/audit_dependencies.py) で処理し、配布artifactに入った出力を [dependency-manifests.json](development/dependency-manifests.json) へそのまま保存した。対象sourceは `2f94df459533774f83593835ba1e22d4924a3c42`、実checkoutは `19717e70917718af1374e387720b29b619c1c1ed`。両者のtree一致とartifact ZIP SHA-256を確認している。出典は [CI_COMMITTED_VALIDATION.json](development/CI_COMMITTED_VALIDATION.json)。

| 項目 | この CI で確認した値 |
|---|---:|
| metadata 内のパッケージ | **303**（本体 1、第三者 302） |
| license 宣言あり | **303** |
| license 宣言欠落 | **0** |
| Cargo.lock に存在し、metadata に含まれなかったパッケージ | **0** |
| 同梱本文の SHA-256 が記録と一致 | **226 ファイル** |
| 上記の本文が対応するパッケージ | **122 件** |
| 構文を自動解釈しなかった license 宣言 | **14 件** |
| 一つ以上の review reason が付いたパッケージ | **184 件** |
| GNU 系トークンを含む宣言 | **1 件**（`r-efi 6.0.0`、MIT の選択肢あり） |
| MPL 宣言 | **1 件**（`smartstring 1.0.1`） |

14 件は `MIT/Apache-2.0`、`Unlicense/MIT` などの slash を使う宣言である。スクリプトはこれらを推測で `OR` に変換せず、`ambiguous` として原文を保持する。184 件の review reason には同梱本文の対応記録がないことや、この構文上の限定も含む。これは 184 件が使用不可という判定ではない。件数は本体を含む metadata 全体に対する値であり、ライセンスの自動承認を意味しない。

226 ファイルの照合対象は、既存の Windows 台帳 114 package と Rhai 関連7件・r-efi 1件を含む追加台帳8 packageが指す Git 追跡済み本文である。名前・バージョン・registry checksum で対応を確かめ、実際の本文を SHA-256 と比較した。**registry archive 全体の再ハッシュ、各ターゲットへのリンク状況、最終配布物のランタイム監査はこの処理に含まれない。**

`r-efi` の MIT notice は追補コミットを統合した上で、今回の通常CIにより再照合された。以前の診断run 45846736773は225ファイル / 121 packageであり、現在の226 / 122は手作業の加算ではなく再生成された実測値である。

## 実行環境中断後の回収状態（履歴）

ローカル実行環境が unavailable となり、作成済みの完全な inventory JSON と Cargo cache を読み出せなくなった時点では、GitHub に保存されていた監査、実際の検査結果、記録済みコミットから再取得した公式ファイルを使って**回収版**を作成した。[dependency-inventory.json](development/dependency-inventory.json) はその履歴を保持するファイルであり、今回の実測 JSON で上書きしていない。失われた JSON と同一のファイルであるとは主張しない。

| 項目 | 回収版の状態 |
|---|---:|
| Cargo.lock 全パッケージ | 303（本体 1、第三者 302） |
| 名前・バージョン・registry checksum を保存 | 第三者 302 件すべて |
| 同一 checksum の既存監査からライセンス宣言を回収 | 114 件 |
| 記録済み公式コミットから manifest を再取得 | Rhai 関連 7 件 |
| 中断前の実際のツール出力から宣言を回収 | 5 件 |
| 回収ファイルに宣言を保存できた合計 | **126 件** |
| 中断前には調査したが詳細な manifest 記録を回収できない | 80 件 |
| 中断前から正確なバージョンの metadata が未取得 | 96 件 |

当時回収できた 126 件の宣言には GPL / LGPL / AGPL はなかった。これは当時の部分集合についての記録であり、現在の全宣言に GNU 系トークンがないという意味ではない。最新の CI では残る宣言も取得し、`r-efi` の選択肢に `LGPL-2.1-or-later` が含まれることを確認している。既存依存 `smartstring 1.0.1` の `MPL-2.0+` も引き続き明示する。

この一覧は **lock 全体**の記録であり、optional・別 OS 用の依存も含む。現在の特定ターゲットで使われる dependency graph や、全項目が実行ファイルに含まれるかを示すものではない。

### 中断前に実行して報告した検査

ローカル検査では 206 件の宣言を確認した。内訳は archive SHA-256 と manifest bytes を照合した 198 件、既存監査の同一 checksum を照合した 8 件だった。未取得は 96 件であり、既存 114 package の同梱本文 212 ファイルは監査 SHA-256 と一致した。

これらは中断前の実測結果である。今回の回収で 198 archive を再検証したという意味ではない。126 件以外の宣言を推測で埋めたり、中断前の件数を現在の回収済み件数に読み替えたりしていない。

## 機械可読 inventory の読み方

| ファイル | 役割 |
|---|---|
| [dependency-manifests.json](development/dependency-manifests.json) | 2f94df4の通常Linux CIで取得した303 packageの宣言と226本文の照合結果。`r-efi` notice追補を含む |
| [dependency-inventory.json](development/dependency-inventory.json) | 中断後の回収履歴。第三者 302 件の名前・version・checksum と、その時点で回収できた宣言を保持 |
| [additional-dependency-audit.json](../licenses/additional-dependency-audit.json) | Rhai 関連の取得記録と、CI 後に保存した `r-efi` の MIT 選択・notice の追補 |

新しい一覧は宣言の原文、演算子構造の限定的な解析、license-file の宣言、同梱本文の照合結果を分けて記録する。SPDX 識別子全体や例外の適用可能性を検証するものではない。構文上の `OR` 選択肢の存在と法的な使用可否を同一視しない。再生成方法と制限は [DEPENDENCY_METADATA.md](development/DEPENDENCY_METADATA.md) にある。

以下は旧回収 JSON の区分である。旧ファイルの `declared_license: null` は**その時点の**詳細未回収または未調査を表し、現在の metadata に宣言がないという意味ではない。

| metadata_status | 件数 | 意味 |
|---|---:|---|
| `prior_audit_matching_checksum` | 114 | GitHub に残っている既存監査と name / version / checksum が一致 |
| `upstream_commit_recovered` | 7 | 中断前に記録した VCS commit の公式 manifest と本文を再取得 |
| `pre_outage_tool_output_recovered` | 5 | 中断前の出力に正確な package / version / license 宣言が残っている |
| `pre_outage_manifest_detail_unrecovered` | 80 | 以前の検査対象だが詳細記録が現在読めない。再取得が必要 |
| `previously_unavailable` | 96 | 中断前から exact-version metadata が未取得 |

5 件の履歴由来の宣言は `hexf-parse 0.2.1`、`linux-raw-sys 0.4.15 / 0.12.1`、`rustix 0.38.44 / 1.1.6`。これらも fresh manifest read として扱わない。

Cargo manifest の license フィールドは上流作者の宣言であり、本文、著作権表示、使用機能、コンパイラ・OS ランタイムの検査を代替しない。仕様は [Cargo の license / license-file](https://doc.rust-lang.org/cargo/reference/manifest.html#the-license-and-license-file-fields) と [cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) を参照する。

## 直接依存

バージョンと機能フラグは [Cargo.lock](../Cargo.lock) / [Cargo.toml](../Cargo.toml) に基づく。Rust 最低要件は中断前に読んだ正確なバージョンの manifest の記録であり、最低バージョンで実ビルドした結果ではない。

| パッケージ | 用途・明示機能 | license 宣言 | manifest の Rust 要件 |
|---|---|---|---|
| [eframe 0.33.3](https://crates.io/crates/eframe/0.33.3) | GUI。default features 無効、`default_fonts, glow, x11` | `MIT OR Apache-2.0` | 1.88 |
| [image 0.25.10](https://crates.io/crates/image/0.25.10) | 画像。default features 無効、`png` | `MIT OR Apache-2.0` | 1.88.0 |
| [rhai 1.27.0](https://crates.io/crates/rhai/1.27.0) | スクリプト。default features 無効、`std, no_module, no_time, no_custom_syntax` | `MIT OR Apache-2.0` | 1.66.0 |
| [serde 1.0.229](https://crates.io/crates/serde/1.0.229) | 保存データ。`derive, rc` | `MIT OR Apache-2.0` | 1.56 |
| [serde_json 1.0.154](https://crates.io/crates/serde_json/1.0.154) | JSON 保存形式 | `MIT OR Apache-2.0` | 1.71 |
| [xml-rs 0.8.29](https://crates.io/crates/xml-rs/0.8.29) | 公開 XML に基づく GHX 読み書き | `MIT` | 1.70 |
| solidcraft-geom / solidcraft-kernel 0.26.0（path, `crates/sc-*`） | 厳密 NURBS / B-rep / T-spline / STEP。SolidCraft から取り込み、truck の修正版を `[patch.crates-io]` で `vendor/` から使う。[SOLIDCRAFT_CHANGES.md](SOLIDCRAFT_CHANGES.md) | `MIT OR Apache-2.0`（truck は `Apache-2.0`） | 1.88（NODES 側で宣言） |

スクリプトの機能フラグだけで安全性を証明したとは扱わない。実行制限と API 登録方針は [ARCHITECTURE.md](ARCHITECTURE.md) と実装で管理する。

## Rhai 関連 7 件の本文・出典

7 package の 13 本文・著作権ファイルと SOURCE.txt を保存した。出典 URL、上流 Git blob SHA、保存したテキストの SHA-256 は [additional-dependency-audit.json](../licenses/additional-dependency-audit.json) にある。

| パッケージ | 宣言 | 本文・ソースの記録 |
|---|---|---|
| `rhai 1.27.0` | MIT OR Apache-2.0 | [SOURCE.txt](../licenses/crates/rhai-1.27.0/SOURCE.txt) |
| `rhai_codegen 3.3.0` | MIT OR Apache-2.0 | [SOURCE.txt](../licenses/crates/rhai_codegen-3.3.0/SOURCE.txt) |
| `thin-vec 0.2.21` | MIT OR Apache-2.0 | [SOURCE.txt](../licenses/crates/thin-vec-0.2.21/SOURCE.txt) |
| `const-random 0.1.20` | MIT OR Apache-2.0 | [SOURCE.txt](../licenses/crates/const-random-0.1.20/SOURCE.txt) |
| `const-random-macro 0.1.18` | MIT OR Apache-2.0 | [SOURCE.txt](../licenses/crates/const-random-macro-0.1.18/SOURCE.txt) |
| `tiny-keccak 2.0.2` | CC0-1.0 | [SOURCE.txt](../licenses/crates/tiny-keccak-2.0.2/SOURCE.txt) |
| `smartstring 1.0.1` | MPL-2.0+ | [SOURCE.txt](../licenses/crates/smartstring-1.0.1/SOURCE.txt) |

今回の回収では公式 repository の固定コミットから本文を取得した。crate archive 自体は再取得していないため、すべての本文が失われたローカルファイルと byte 単位で同じだとは扱わない。Rhai の MIT / Apache 本文は、中断前の LF 版 SHA-256 と一致した。

`rhai_codegen` の crate VCS metadata は中断前に `dirty: true` を報告していた。その事実を追加監査に残した。記録されたコミットの root license 本文を補っているが、公開 crate の全 source とその commit の完全一致を意味しない。

### smartstring の MPL

既存依存 smartstring の宣言は `MPL-2.0+`、同梱本文は MPL 2.0 である。NODES は今回そのソースを変更していない。完全なソースは [registry archive](https://static.crates.io/crates/smartstring/smartstring-1.0.1.crate) と [記録された公式コミット](https://github.com/bodil/smartstring/tree/e407ca23c747257a812d2d2e70bf336412718c3a) から入手でき、Cargo.lock の checksum を SOURCE.txt に保存した。

[MPL 2.0 第 3.2 節](https://www.mozilla.org/en-US/MPL/2.0/#distribution-of-executable-form) は実行形式を配布する場合のソース提供と入手方法の通知を規定している。配布担当者は、そのバージョンと変更内容に対応したソース・通知を維持する。MPL を本体の MIT / Apache-2.0 に読み替えるものではない。

### r-efi 6.0.0 の MIT 選択（追補を通常CIで照合済み）

`r-efi 6.0.0` の宣言は `MIT OR Apache-2.0 OR LGPL-2.1-or-later`。この既存依存について **MIT の選択肢を明示的に選ぶ**。GNU 系トークンの存在だけで LGPL の採用や必須条件と判断せず、元の宣言もそのまま記録する。

[追補コミット 3ed93188](https://github.com/07egta/NODES/commit/3ed93188c6eb56f0bb5c8f9f1e5246e7a6fb1a6f) は公式 `v6.0.0` タグと、その対象コミット `7e1b0322d31d625f81a5656096330934f9cd835d` の [Cargo.toml](https://github.com/r-efi/r-efi/blob/7e1b0322d31d625f81a5656096330934f9cd835d/Cargo.toml) を照合した。MIT 本文と著作権表示を含む [公式 AUTHORS](https://github.com/r-efi/r-efi/blob/7e1b0322d31d625f81a5656096330934f9cd835d/AUTHORS) をそのまま保存し、追加台帳の既存 7 件を変更せず 1 件を追記した。

- 保存先: `licenses/crates/r-efi-6.0.0/AUTHORS`、出典: `SOURCE.txt`。
- 本文サイズ: 3,733 UTF-8 bytes。
- Git blob: `79c8b7c4a1dabcfbc718b7fe6d43b1892f9850cd`（公式ソースと一致）。
- SHA-256: `d027e91dbc9cdbb2f1190068e498bd6b61cff022b6a032b191021ba658d96111`。

この追補は旧run 45846736773の `225 ファイル / 121 package` に含まれず、最新の通常run 45852634502の `226 / 122` で照合された。公式タグ・manifest・notice の照合を行ったもので、registry archive の再取得や SHA-256 再計算は実施していない。全依存・配布物の監査完了を意味しない。

### フォントとランタイム

`epaint_default_fonts 0.33.3` の宣言は `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0`。NODES JP と egui 同梱フォントの個別表示は [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md#フォント) と `licenses/` に残す。

既存の Windows 監査と MinGW runtime 通知は **x86_64-pc-windows-gnullvm の過去の配布物**を対象とする。新しい CI artifact は Windows MSVC を使うため、古い監査をその実行ファイル全体の確認結果として扱わない。今回の全 package の宣言取得は、Windows MSVC / Linux の実際のリンク対象、OS・コンパイラの runtime、各 artifact の配布条件・同梱義務の監査を代替しない。

## CI と Rust

[Integration recovery diagnostics](../.github/workflows/integration-recovery.yml) の run 45846736773 は、Linux 上で formatter / Clippy による修正を適用した作業ツリーを検証し、Rust テスト **431 passed / 0 failed / 2 ignored**、`cargo check --all-targets --locked`、fmt、strict Clippy（`-D warnings`）に成功した。依存監査・registry 生成・性能測定の step も成功し、その出力を回収した。2 件の ignored test は成功件数に含めていない。

この診断runは修正済み作業ツリーに対する歴史的結果である。その後、2f94df4の未変更ソースは [通常の Check workflow](../.github/workflows/windows.yml) のLinuxで433 Rust tests、17 Python tests、fmt/check/strict Clippy、GUI/CLI release buildを通過した。同じsourceのWindowsも432 Rust testsと両バイナリrelease buildを通過した。詳細はTEST_RESULTS.mdに記録する。

| Job | 環境・制限 | 内容 |
|---|---|---|
| `linux` | Ubuntu 24.04、Rust 1.100.0、2 build jobs、35 分上限 | fmt / check / strict clippy / all-targets test、監査スクリプト・依存宣言の検証、GUI と CLI の release build、開発用 artifact |
| `windows` | Linux 通過後、Windows Server 2022 x64 / MSVC、Rust 1.100.0、45 分上限 | all-targets test、GUI と CLI の release build、開発用 artifact（14 日保持） |

PR、main / evolve / develop ブランチの push、手動実行に対応。使用 Actions は具体的 commit SHA に固定し、権限は `contents: read`。古い同一ブランチ実行をキャンセルし、公開 release は自動作成しない。

本体の最低 Rust 宣言は **1.88**。中断前に確認した 198 manifest の最大宣言値も 1.88 / 1.88.0 だったが、Rust 1.88 での実ビルド検証はしていない。CI は [公式 Rust 1.100.0](https://github.com/rust-lang/rust/releases/tag/1.100.0) を明示する。`rust-toolchain.toml` は追加していない。

workflow の YAML 構造と必須 step の失敗・skip が成功扱いされないことを確認している。成功 CI の記録には回収した出力の SHA-256 と検証範囲を残す。通常CIの結果は診断runと分けて記録する。Windows CI が成功しても、Windows 11 GUI 操作、Intel Arc 描画、3D プリント実機の検証を代替しない。

## 再開する作業

1. Cargo.lock・notice・台帳が変わった際はmanifest inventoryを再生成し、source SHAとartifactの出典を更新する。
2. 14 件の構文上の未解釈宣言と、本文記録がない package を exact-version の公式資料で確認する。184 件の review reason を個別の意味に沿って処理する。
3. 必要な exact-version crate archive を取得し、archive bytes の SHA-256 と Cargo.lock を独立に照合する。
4. Windows MSVC と Linux の実際の dependency graph、最終 artifact の runtime、フォント、選択機能と必要な通知を確認する。
5. source変更時には通常CIを継続する。ターゲットごとの検証結果を保存し、古い件数を流用しない。

再生成には **`--filter-platform` を付けない** metadata を使う。監査スクリプトは packages と resolution nodes が一致する完全な入力を要求する。ターゲット別の graph は別途保存・確認する。

```sh
python3 -B scripts/audit_dependencies.py --self-test
cargo metadata --locked --format-version 1 > /tmp/nodes-cargo-metadata.json
python3 -B scripts/audit_dependencies.py \
  --metadata /tmp/nodes-cargo-metadata.json \
  --output docs/development/dependency-manifests.json
cargo tree --locked --target x86_64-pc-windows-msvc --edges normal,build --prefix none
cargo tree --locked --target x86_64-unknown-linux-gnu --edges normal,build --prefix none
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

## PR #352 で追加した依存（確認日 2026-11-30 UTC）

導入理由: 閉メッシュの和・差・積（manifold-rust）。直接依存: manifold-rust =0.19.6 (Apache-2.0)。clipper2-rust は Boost Software License 1.0（寛容ライセンス。既存の clipboard-win と同じ系統）。以下は main に無かった新規パッケージ。
## PR #349 で追加した依存（確認日 2026-11-30 UTC）

導入理由: wgpuでベクトル演算をGPU実行し、CPU結果と照合する。GPUが無い環境はCPUへ自動で切り替え、理由を返す。直接依存: wgpu =27.0.1 (MIT OR Apache-2.0)、bytemuck 1 (Zlib OR Apache-2.0 OR MIT)。以下は main に無かった新規パッケージ。

ライセンスは crates.io API と `cargo metadata --locked` で確認した。GPL/LGPL/AGPLのみの依存はない（`r-efi` は既存で MIT OR Apache-2.0 OR LGPL の選択式）。デスクトップ専用でwasmは対象外。

| crate | version | license |
|---|---|---|
| clipper2-rust | 1.3.0 | BSL-1.0 |
| dashu-base | 0.5.1 | MIT OR Apache-2.0 |
| dashu-int | 0.5.1 | MIT OR Apache-2.0 |
| dashu-ratio | 0.5.1 | MIT OR Apache-2.0 |
| manifold-rust | 0.19.6 | Apache-2.0 |
| num-modular | 0.6.5 | Apache-2.0 |
| khronos-egl | 6.0.0 | MIT/Apache-2.0 |
| malloc_buf | 0.0.6 | MIT |
| objc | 0.2.7 | MIT |
| wgpu-core-deps-emscripten | 27.0.0 | MIT OR Apache-2.0 |
| windows | 0.58.0 | MIT OR Apache-2.0 |
| windows-core | 0.58.0 | MIT OR Apache-2.0 |
| windows-implement | 0.58.0 | MIT OR Apache-2.0 |
| windows-interface | 0.58.0 | MIT OR Apache-2.0 |
| windows-result | 0.2.0 | MIT OR Apache-2.0 |
| windows-strings | 0.1.0 | MIT OR Apache-2.0 |

## PR #350 で追加した依存（確認日 2026-11-30 UTC）

導入理由: Rhino .3dm のメッシュ読み込み。直接依存: cadmpeg-codec-rhino / cadmpeg-core / cadmpeg-ir =0.6.12（いずれも Apache-2.0）。以下は main に無かった新規パッケージ。
## PR #351 で追加した依存（確認日 2026-11-30 UTC）

導入理由: 剛体球の落下軌道をRapier（Parry含む）で計算する。直接依存: rapier3d-f64 =0.32.0 (Apache-2.0, enhanced-determinism)。以下は main に無かった新規パッケージ。

ライセンスは crates.io API と `cargo metadata --locked` で確認した。GPL/LGPL/AGPLのみの依存はない（`r-efi` は既存で MIT OR Apache-2.0 OR LGPL の選択式）。デスクトップ専用でwasmは対象外。

| crate | version | license |
|---|---|---|
| base64 | 0.23.1 | MIT OR Apache-2.0 |
| block-buffer | 0.12.1 | MIT OR Apache-2.0 |
| cadmpeg-codec-rhino | 0.6.12 | Apache-2.0 |
| cadmpeg-container | 0.6.12 | Apache-2.0 |
| cadmpeg-core | 0.6.12 | Apache-2.0 |
| cadmpeg-ir | 0.6.12 | Apache-2.0 |
| const-oid | 0.10.3 | Apache-2.0 OR MIT |
| constant_time_eq | 0.6.2 | CC0-1.0 OR MIT-0 OR Apache-2.0 |
| cpufeatures | 0.3.1 | MIT OR Apache-2.0 |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 |
| digest | 0.11.3 | MIT OR Apache-2.0 |
| fastrand | 2.5.0 | Apache-2.0 OR MIT |
| hybrid-array | 0.4.15 | MIT OR Apache-2.0 |
| nix | 0.32.0 | MIT |
| ordered-float | 2.10.1 | MIT |
| roxmltree | 0.21.2 | MIT OR Apache-2.0 |
| ruzstd | 0.9.1 | MIT |
| serde-value | 0.7.0 | MIT |
| sha1 | 0.11.0 | MIT OR Apache-2.0 |
| sha2 | 0.11.2 | MIT OR Apache-2.0 |
| tempfile | 3.27.0 | MIT OR Apache-2.0 |
| twox-hash | 2.1.5 | MIT |
| typed-path | 0.13.0 | MIT OR Apache-2.0 |
| typenum | 1.20.1 | MIT OR Apache-2.0 |
| zeroize | 1.9.2 | Apache-2.0 OR MIT |
| zeroize_derive | 1.5.0 | Apache-2.0 OR MIT |
| zip | 9.7.3 | MIT |
| approx | 0.5.1 | Apache-2.0 |
| byteorder | 1.5.0 | Unlicense OR MIT |
| downcast-rs | 2.0.2 | MIT OR Apache-2.0 |
| ena | 0.14.4 | MIT OR Apache-2.0 |
| glam | 0.14.0 | MIT OR Apache-2.0 |
| glam | 0.15.2 | MIT OR Apache-2.0 |
| glam | 0.16.0 | MIT OR Apache-2.0 |
| glam | 0.17.3 | MIT OR Apache-2.0 |
| glam | 0.18.0 | MIT OR Apache-2.0 |
| glam | 0.19.0 | MIT OR Apache-2.0 |
| glam | 0.20.5 | MIT OR Apache-2.0 |
| glam | 0.21.3 | MIT OR Apache-2.0 |
| glam | 0.22.0 | MIT OR Apache-2.0 |
| glam | 0.23.0 | MIT OR Apache-2.0 |
| glam | 0.24.2 | MIT OR Apache-2.0 |
| glam | 0.25.0 | MIT OR Apache-2.0 |
| glam | 0.27.0 | MIT OR Apache-2.0 |
| glam | 0.28.0 | MIT OR Apache-2.0 |
| glam | 0.29.3 | MIT OR Apache-2.0 |
| glam | 0.30.10 | MIT OR Apache-2.0 |
| glam | 0.31.1 | MIT OR Apache-2.0 |
| glam | 0.32.1 | MIT OR Apache-2.0 |
| glamx | 0.1.3 | MIT OR Apache-2.0 |
| hash32 | 0.3.1 | MIT OR Apache-2.0 |
| heapless | 0.8.0 | MIT OR Apache-2.0 |
| matrixmultiply | 0.3.11 | MIT/Apache-2.0 |
| nalgebra | 0.34.2 | Apache-2.0 |
| nalgebra-macros | 0.3.0 | Apache-2.0 |
| num-derive | 0.4.2 | MIT OR Apache-2.0 |
| num-integer | 0.1.47 | MIT OR Apache-2.0 |
| num-rational | 0.4.1 | MIT OR Apache-2.0 |
| ordered-float | 5.4.0 | MIT |
| parry3d-f64 | 0.26.1 | Apache-2.0 |
| paste | 1.0.15 | MIT OR Apache-2.0 |
| profiling-procmacros | 1.0.18 | MIT OR Apache-2.0 |
| rapier3d-f64 | 0.32.0 | Apache-2.0 |
| rawpointer | 0.2.1 | MIT/Apache-2.0 |
| rstar | 0.12.2 | MIT OR Apache-2.0 |
| safe_arch | 0.7.4 | Zlib OR Apache-2.0 OR MIT |
| simba | 0.9.1 | Apache-2.0 |
| typenum | 1.20.1 | MIT OR Apache-2.0 |
| vec_map | 0.8.2 | MIT/Apache-2.0 |
| wide | 0.7.33 | Zlib OR Apache-2.0 OR MIT |

## 一時同梱 cadmpeg-codec-rhino 0.6.12（Rhino 9 互換、確認日 2026-12-06 UTC）

Rhino 9 (archive 90) の既知の空 V9 テーブルと、平面 NURBS B-rep の trim ISO 値を扱うため、公開 `cadmpeg-codec-rhino 0.6.12` に検証済みの4ファイルパッチだけを当てて `vendor/cadmpeg-codec-rhino` に一時同梱する。上流リポジトリへの変更、公開投稿、crates.io への再公開、バージョン更新は行わない。`cadmpeg-core` / `cadmpeg-ir` は manifest で `=0.6.12` に固定し、`cadmpeg-container` は `cadmpeg-codec-rhino` の caret 要件 `0.6.12` を Cargo.lock が 0.6.12 に固定している。

- 名前 / バージョン / ライセンス: `cadmpeg-codec-rhino` / `0.6.12` / `Apache-2.0`
- 公開パッケージの VCS commit: `9d7592c64b11bd8dcdac7794087f050506619b75`（path: `crates/cadmpeg-codec-rhino`）
- 公開 Cargo.toml SHA-256: `5773a14b348620078dffc904534ad2144051c89d7f9803266958665323cb31e2`
- 変更前の registry checksum: `dc9f134b98b6cb4aa9b32237596d4db9ad657c1b81c05265841447b4d164ba83`
- 接続: workspace `[patch.crates-io]` の `cadmpeg-codec-rhino = { path = "vendor/cadmpeg-codec-rhino" }`
- 変更ファイル: `src/container.rs`, `src/writer.rs`, `src/writer/model.rs`, `src/writer/tests/planar.rs` の4件のみ（各ファイル先頭に Apache-2.0 §4(b) の変更告知あり）
- 変更後 content SHA-256 (LF): `97e4cf99236b1c9a70614d1c0e5747ac404abe8ca59eb346400c6c28d3b379c0` / `d781b7e5fc77d622b49dd70e300d48ced4de2d8b7de27ce83666c00de2848083` / `4a47936c40d7cb49739790a827fd2e913c551a5fba2d04d9f03f1d72b5486135` / `a67c90513ffd4f0bdda43b07c09043f499aa7dba77c52d11527d164709875f8f`
- ISO 境界判定: 近傍は全軸 span/32。NURBS carrier の境界許容差は active domain の境界に隣接する knot span（min は domain start から次の大きい knot、max は domain end の前の小さい knot まで）を使い、unclamped 軸の外側 knot span は使わない。Plane などその他の carrier は全 domain を使う（openNURBS `ON_NurbsSurface::GetParameterTolerance` と同じ）
- 公開 `.crate` は110ファイル。vendor tree も110ファイルで、106 identical / 4 modified / 0 extra。nested `Cargo.lock`（SHA-256 `d26fb8b637d8b9c23b39deaf4e4f0c1ba3891bcbdd02a316b4e70b02e304c935`）は保持する。`.cargo-ok` は `.crate` に含まれない registry cache marker のため含めない
- 出典・解除条件: [RHINO9_CODEC_VENDOR.md](development/RHINO9_CODEC_VENDOR.md)、[vendor/README.md](../vendor/README.md)

公開 crate には LICENSE 本文が含まれないため、公開パッケージの VCS commit にある公式 Apache-2.0 本文を `licenses/crates/cadmpeg-codec-rhino-0.6.12/LICENSE` に保存した。URL、Git blob、SHA-256、registry checksum は同ディレクトリの `SOURCE.txt` に記録する。

**依存監査上の制約**: path 同梱により Cargo.lock の `cadmpeg-codec-rhino` から registry source / checksum が消える。`scripts/audit_dependencies.py` は checked-in license text を name + version + registry checksum で照合するため、この path パッケージには LICENSE 本文を checksum で紐付けられず、`no_checksum_attributed_checked_in_license_text` を review reason として記録する。監査は失敗しない。過去の Rhai 回収 ledger (`licenses/additional-dependency-audit.json`) の scope は書き換えず、元 checksum と上流 commit を `SOURCE.txt` / この文書に保持する。監査スクリプトの仕様はこの変更で変えない。

解除条件: 上流公開版が archive 90 の空 V9 テーブルと trim ISO の両方を取り込んだら、`[patch.crates-io]` と `vendor/cadmpeg-codec-rhino` を外し、Cargo.lock を上流 registry 版に戻して checksum を再記録する。

## 精密カーネル進化で参照した OSS（Cargo 依存の追加なし、確認日 2026-11-30 UTC）

優先順位は ①solidcore / SMLib 系の精密 B-rep・NURBS、②Monstertruck 由来の Boolean・フィレット・修復、③curvo の曲面・可変半径フィレット、④Rhino 3DM（別担当 #350）。いずれも Cargo.toml / Cargo.lock の依存は増やしていない。許可するライセンスは MIT / Apache-2.0 / BSD / 0BSD のみ。

| OSS | ライセンス | 取り込み方 | 場所・版 |
|---|---|---|---|
| [Monstertruck](https://github.com/virtualritz/monstertruck)（truck 派生） | Apache-2.0 | 局所 B-spline 基底（BasisWindow）の考え方を vendored truck に移植。本文は `vendor/truck-geometry/LICENSE-MONSTERTRUCK` | 上流 467ac2f、PR #287、[KERNEL_EVOLUTION_OMEGA01.md](development/KERNEL_EVOLUTION_OMEGA01.md) |
| [solidcore](https://github.com/tangency-labs/solidcore) / NVIDIA USD BRep（SMLib） | Apache-2.0 | 監査のみ。ソースは複製しておらず、ガウス・ルジャンドル求積は独立実装（`crates/sc-geom/src/mass_quadrature.rs`）。SmIntegrator.cpp の Numerical Recipes 由来部分は移植禁止 | PR #296、[OMEGA02_SMLIB_PORT.md](development/OMEGA02_SMLIB_PORT.md) |
| [Curvo](https://github.com/mattatz/curvo) | MIT | 曲面の最近点の比較基準のみ。コードは複製していない | PR #290、[OSS_OMEGA04_CURVO.md](development/OSS_OMEGA04_CURVO.md) |

重複の扱い: `kernel_bridge.rs` / `kernel_ops.rs` に既にある機能（可変フィレット、削除面の修復付き削除、縫い合わせ、STEP/IGES 入出力）は再実装せず、足りない部分だけを橋渡し層に足す。カーネル本体を変えた場合は [SOLIDCRAFT_CHANGES.md](SOLIDCRAFT_CHANGES.md) に記録する。

## プロファイラ（puffin、確認日 2026-12-13 UTC）

導入理由: ノード評価ごとの処理時間を表示する開発用プロファイラ。表示メニューの「プロファイラ」で有効化し、既定は off。off の間は計測データを作らない。直接依存: `puffin =0.20.0`、`puffin_egui =0.30.0`（default features 無効、egui 0.33.3 に一致）。`puffin_egui` が `egui_extras =0.33.3`（serde feature 付き）を使う。両者とも `MIT OR Apache-2.0`。crates.io の宣言では puffin 系の最低 Rust は 1.92.0。CI は Rust 1.100.0 を使うため、本体の宣言 1.88 は変えていない。

以下は main に無かった新規パッケージ（`cargo metadata --locked` で確認）。`accesskit` と `egui_extras`、`enum-map` 系、`puffin` 系は crates.io の配布物に本文がなく、上流リポジトリ（EmbarkStudios/puffin、emilk/egui、AccessKit/accesskit、xfix/enum-map）の同タグ相当の LICENSE-MIT / LICENSE-APACHE を取得して `licenses/crates/` に置いた。GPL/LGPL/AGPL のみの依存はない。

| crate | version | license |
|---|---|---|
| accesskit | 0.21.1 | MIT OR Apache-2.0 |
| anyhow | 1.0.105 | MIT OR Apache-2.0 |
| bincode | 1.3.3 | MIT |
| deranged | 0.5.9 | MIT OR Apache-2.0 |
| egui_extras | 0.33.3 | MIT OR Apache-2.0 |
| enum-map / enum-map-derive | 2.7.3 / 0.17.0 | MIT OR Apache-2.0 |
| enumn | 0.1.14 | MIT OR Apache-2.0 |
| itertools | 0.14.0（既存の 0.13.0 と併存） | MIT OR Apache-2.0 |
| log-once | 0.4.1 | MIT/Apache-2.0 |
| lz4_flex | 0.13.2 | MIT |
| natord | 1.0.9 | MIT |
| num-conv / powerfmt | 0.2.2 / 0.2.1 | MIT OR Apache-2.0 |
| puffin / puffin_egui | 0.20.0 / 0.30.0 | MIT OR Apache-2.0 |
| time / time-core / time-macros | 0.3.55 / 0.1.9 / 0.2.32 | MIT OR Apache-2.0 |
| vec1 | 1.12.1 | MIT OR Apache-2.0 |
## 2D オフセットノードで追加した依存（確認日 2026-12-13 UTC）

導入理由: 平面の折れ線・円弧の曲線を、角を丸く結び、自己交差を除いて複数の距離でオフセットする（`CurveOffset2d` / 「2Dオフセット」）。直接依存: cavalier_contours =0.9.0 (MIT OR Apache-2.0、純 Rust)。以下は main に無かった新規パッケージ。既存の ahash・num-traits・smallvec は Cargo.lock の版を変えず共有する。

| crate | version | license |
|---|---|---|
| cavalier_contours | 0.9.0 | MIT OR Apache-2.0 |
| static_aabb2d_index | 2.1.0 | MIT OR Apache-2.0 |

ライセンスは crates.io のメタデータと `Cargo.toml` の `license` 欄で確認した。GPL/LGPL/AGPL の依存はない。Cargo.lock の差分はこの 2 件の追加と、本体パッケージへの依存 1 行だけである。

## SolidCraft 用プラグイン（plugins/solidcraft）

確認日: 2026-12-24 UTC。本体の `Cargo.toml` / `Cargo.lock` には新しいパッケージを足していない。プラグインと組み立て道具は、それぞれ独立した workspace と `Cargo.lock` を持つ。

| 直接依存 | 使う場所 | 理由 | license 宣言 |
|---|---|---|---|
| clipper2-rust =1.3.0 | プラグイン | 模様の 2D 演算（本体と同じ版） | BSL-1.0 |
| wit-bindgen 0.63 | プラグイン（wasm のみ） | SolidCraft のプラグイン用インターフェース | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| walrus 0.29 / wit-component 0.264 | 組み立て道具のみ | wasm をコンポーネントに変換 | `MIT/Apache-2.0` / `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| zip 9.10.1 / serde_json 1 | 組み立て道具のみ | 配布 zip とライセンス一覧の作成 | `MIT` / `MIT OR Apache-2.0` |

`cargo metadata` で両方の依存の license 宣言を確認し、宣言の欠落と、GPL 系しか選べないものは 0 件だった。GPL 系の語を含むのは `r-efi`（UEFI 向け。`MIT OR Apache-2.0 OR LGPL-2.1-or-later`）だけで、本体と同じく MIT を選ぶ。配布物には入らない。組み込んだ全クレートの一覧と同梱ライセンス文は、組み立て時に `THIRD-PARTY-LICENSES.txt` として zip に入る。`plugin.wit` は SolidCraft（`MIT OR Apache-2.0`）から複製した。rapier3d-f64 は wasm では使わない（物理エンジンを含めると SolidCraft の上限 16 MiB を超えるため）。
