# Release security evidence / upstream review (#1254, #1332, #1351)

基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。既存依存監査 [#1271](https://github.com/07egta/NODES/pull/1271)、製品方針 #1326、入力境界 #1209/#1213、配布 provenance #226 と既存 audit_dependencies.py を尊重する。依存更新・価格・ライセンス変更・main へのマージは行わない。

## 脅威モデルと境界（静的確認）

| 境界 | 現行コードで確認できる防御 | 未検証・残存リスク |
| --- | --- | --- |
| STL/OBJ/3DM/3MF | src/import.rs: 通常ファイル確認（open 前後）、64 MiB take、メッシュ上限、OBJ 演算予算 | ファイル置換競合、全フォーマット CPU/メモリの厳密上限ではない |
| 3MF | src/threemf_import.rs: ZIP central directory の4096 entry、64 MiB 展開、rels 256 KiB、CRC、外部 relationship 非解決、ファイル展開なし | 展開率の独立上限・OSプロセス隔離は確認できない。未知 entry は全て検証されるとは限らない |
| 3DM | src/import/rhino.rs: 64 MiB input、128 MiB total expansion / retained、1,000,000 entities | vendor を含む実測 RSS、時間上限、未知 table を含む fuzz は未確認 |
| GHX | src/ghx.rs: 8 MiB、深さ64、100,000要素、32,768 wire。変換時に実行しない | #1048/#1213 と個別境界を調整。外部 SDK を実行しないことと native OS sandbox は別 |
| .morph / .morphpart | src/persistence.rs、cluster.rs: byte 上限と graph validation | native project は信頼済みとは限らない。GUI 自動評価・外部参照と許可モデルの全経路は未検証。#1209/#1055 の変更を再実装しない |
| 拡張 | src/node_package.rs: data-only、4 MiB、全定義で API allowlist と script payload 禁止、inspect/import は評価しない | OS 権限の分離、一般 DLL/プラグインの検査を保証しない |
| Rhai | src/script.rs: no_module/no_time、eval禁止、operation/depth/array/map/string/mesh budget、協調停止、登録 API に file/network/process 無し | 同一プロセス内。native helper が戻らない場合の強制停止、Rhai/FFI脆弱性、OS sandbox は未検証 |
| 供給網 | Cargo.lock、固定 action SHA、既存ライセンス台帳 | path vendor の registry checksum 欠落、build.rs/proc macro と runtime、フォント、MPL ソース、署名・権利・特許、依存 reachability |

入力を開く前に信頼できる入手元と権限を確認。未知ファイルで native parser を動かす場合はネットワークなし・機密なし・読み取り専用入力・専用出力の隔離プロセス/VM を使う（製品に実装済みの機能ではない）。既存入力テストに加え、独立境界 fixture を通常 Check で実行する。

## Windows/Linux 候補 SBOM と NOTICE

各 native runner の既存 Cargo.lock と default feature を使用する。Cargo metadata の `--filter-platform` は resolve のフィルターであり packages 配列を絞らないため、root の normal/build edge を辿る。dev-only と非到達 package を除外。Cargo の feature unification / host build / proc-macro の差、最終 binary の実リンク・同梱内容は別検証。CycloneDX 1.6 JSON は候補であり外部 schema 検証未実施。registry checksum は archive の宣言値で binary hash ではない。

既存台帳の実本文の照合を再利用し、NOTICE は SHA 一致本文の表示と不明点の明示を行う。原文ファイルは変更せず、照合済み本文と追跡済み出典メモ・vendor/フォント/runtime 等の補助本文を license-evidence/ に原 bytes で収録し、ハッシュと不足パスを JSON に記録する。補助本文・出典メモは法的帰属や同梱の証明ではない。実配布時は既存 docs/THIRD_PARTY_NOTICES.md、licenses/、vendor/LICENSE、crates/sc-*/LICENSE、フォントと runtime の実物を配布物単位で照合する。path package の帰属、MPL の対応ソース（smartstring 等）、ライセンス選択、第三者商標/特許は法務・実配布監査に残る。生成された NOTICE は単体で配布許可ではない。

```sh
python scripts/security_release_report.py self-test
cargo metadata --locked --format-version 1 > full.json
cargo metadata --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu > filtered.json
python scripts/security_release_report.py release --full full.json --filtered filtered.json --target x86_64-unknown-linux-gnu --source "$(git rev-parse HEAD)" --output evidence
```

Windows は target を x86_64-pc-windows-msvc にし UTF-8 (BOMなし) で metadata を保存。CI は checkout SHA に紐づく SBOM/NOTICE/JSON と、別ジョブの RustSec DB SHA / Cargo.lock hash / audit JSON / exit code を保存する。脆弱性検出・ツール失敗は成功にしない。ロック全体の監査であり、path vendor・実行到達性は別。ツールは固定版だが registry/toolchain/DB の取得には CI のネット接続が要る。製品のオフライン動作を変更しない。

## 上流更新

現行の記録（既存 docs/DEPENDENCIES.md, docs/SOLIDCRAFT_CHANGES.md, vendor/README.md, docs/development/RHINO9_CODEC_VENDOR.md）:

| 上流 | 現行 pin / 取り込み | 注意 |
| --- | --- | --- |
| tangency-labs/solidcraft | melt3D 7f18150bdcc156944fee71617705d66213757dab, SolidCraft 0.26.0 | upstream original revision と fork の差を別確認 |
| ricosjp/truck / matext4cgmath | SolidCraft 経由 vendor 5 crate（Cargo.toml/lock） | 個別 upstream exact SHA は未確認、推測しない |
| virtualritz/monstertruck | 467ac2f50bdca4dd75c6f3d220909443d8853d04（KERNEL_EVOLUTION_OMEGA01.md）、#287 | crate 全体でなく局所基底の移植。上流 HEAD と pin の差は更新候補にすぎない |
| cadmpeg/cadmpeg | 9d7592c64b11bd8dcdac7794087f050506619b75 / 0.6.12 | Rhino codec の4ファイル変更は既存 vendor 記録を保持 |

1. 公式 URL を確認し、隔離された別 repo に候補を fetch（checkout/build/スクリプト実行はしない）。タグだけでなく full SHA、署名の有無・release notes・配布 crate checksum を記録。候補 SHA が不明なら停止。
2. 読み取り専用で base/local/candidate の Git tree を比較。ファイル同士の重複変更・削除・ライセンス/manifest/build.rs・リンク/submodule を確認。ハッシュが同じなら内容同一（Git object format が同じ場合）。パス構成が違う移植は同一比較として扱わない。例（SolidCraft fork 内の geom の base と候補が揃う場合）:
```sh
python scripts/security_release_report.py upstream --upstream-repo /trusted/melt3D --local-repo . --base 7f18150bdcc156944fee71617705d66213757dab --candidate FULL_CANDIDATE_SHA --local "$(git rev-parse HEAD)" --upstream-path crates/geom --local-path crates/sc-geom --output upstream-review.json
```
3. 変更告知・ライセンス選択と原文・出典・MPL ソース・build script・依存差分を人がレビュー。既存修正を落とさず別の Draft PR で最小差分を適用。上流から取得したファイルを未確認のまま実行しない。
4. 既知形状（NURBS/B-rep/Boolean、STEP、Rhino 9）の回帰、性能・精度、Windows/Linux Check を更新前後で比較。SBOM・NOTICE・RustSec を再生成し対象SHAを確認。自動更新/自動マージは行わない。

毎週の CI は依存監査と固定公開URLの git ls-remote HEAD による候補シグナルを記録する（PRでも実行）。未解決pin・取得失敗を明示し、既存pinを更新しない。HEAD はreleaseとは限らない。候補ソース取得・通知・候補PRの自動作成は未実装。上流の現時点の新規 release、実際の配布 ZIP、幾何回帰の前後実測、外部 CycloneDX schema、OS sandbox の侵入試験は未検証。Python は build-only の既存監査拡張で、Rust 本体に runtime 依存を増やさない。
