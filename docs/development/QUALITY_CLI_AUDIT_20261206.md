# 独立品質監査 — 2026-12-06

関連: [#276](https://github.com/07egta/NODES/issues/276), [#210](https://github.com/07egta/NODES/issues/210), [#424](https://github.com/07egta/NODES/issues/424), [#259](https://github.com/07egta/NODES/issues/259), [#261](https://github.com/07egta/NODES/issues/261), [#202](https://github.com/07egta/NODES/issues/202).

## 実行と再現

製品コード・Cargo・CI設定は変更しない。Python標準ライブラリを用いた任意実行の外部プロセス監査であり、Rustのアプリ/カーネルを置き換えない。Rust側だけでは配布済みCLIのプロセス制限・GNU timeによる最大RSS・独立STL解析を一つの既存インターフェースで測る基盤がなく、既存の開発用Pythonスクリプトと同様の境界とした。依存追加なし。

```sh
cargo build --release --locked --bin nodes-cli
python3 scripts/quality_audit.py --cli target/release/nodes-cli --examples examples --output /tmp/nodes-quality-new --source-sha "$(git rev-parse HEAD)" --seed 20261206 --count 8 --timeout 3
```

Windowsではnodes-cli.exe、出力先とSHAを適切に指定する。GNU timeのない環境ではRSSはnull。出力先は新規ディレクトリ必須。生成した.morph、破損入力、STLとJSON報告を保存する。既存サンプルは読み込みのみ。exit 0は監査完了を表し、各ケースの合否はreport.jsonで確認する。

## 既存範囲と競合確認

着手時のmainはe80abc7d6065e85165fdfe01c1f1674001404447。Open PR一覧は2ページ143件。再確認時は148件、mainは476946207e9988d71759a98d8a686a5d4dfe9f1dに進んだ。比較APIでは4コミット、src/curve_geometry.rsのみ変更。PR基準は後者、実測バイナリは前者で区別する。再確認時に全PRの宣言・タイトルを検索し、関連PRの変更ファイルを確認した（全148件の全パッチは未取得）。#810の100k Boolean campaign、#855の複数出力、#865のData Tree conformance、#825/#829/#838/#856/#857/#860/#862/#863などとファイル範囲は分離する。既存tests/robustness_tests.rs、large_graph_tests.rs、example_edit_workflows.rs、nurbs_kernel.rs、data_tree_contracts.rs、dispatch_named_ports.rs、cli_workflows.rs、scripts/compare_engine_perf.py、docs/CLI.mdを参照。重複する製品修正はしない。

## 実測の出典

[Check 47610171473](https://github.com/07egta/NODES/actions/runs/47610171473) のLinux/Windows既存ジョブはいずれも成功。配布Linux release artifact [15971707944](https://github.com/07egta/NODES/actions/runs/47610171473/artifacts/15971707944) を取得し、BUILD-INFO.txtのコミットe80abc7d6065e85165fdfe01c1f1674001404447を確認。展開済みCLI SHA256: 80681d88d955129b95d27248eea39874fd882b40c5b5186fdd4091c562039d8f。

実行環境: Linux 6.18.64 x86_64, glibc 2.41, 5論理CPU, Python 3.13.5, RAYON_NUM_THREADS=1, プロセス制限3秒、seed=20261206、count=8。今回のスクリプトのGit blobは28a9c231a36ceec38a80f5f707b4d7b699003e04。実行したローカル版とGitHub上のblobが一致した。元のJSON報告 SHA256: 0eafe6a339c95aa6f0c4d446e3b9afb9c0f5c5de40a34f46234e976f057e51c8。

## 基準結果（独立CLI監査）

134ケース / 262プロセス呼び出し。104ケースpass、22ケースCLI安全方針による未評価、8ケース期待どおりの不正入力拒否。正常終了210、拒否52、異常終了0、timeout 0。観測異常終了率0/262であって一般のクラッシュ率を保証しない。

| 分野 | pass/件数 | 評価時間p50 (ms) | 評価時間p95 (ms) | 最大RSS (KiB) |
|---|---:|---:|---:|---:|
| B-rep 直方体 | 8/8 | 2.047 | 2.299 | 9412 |
| Boolean（平行な重なり箱） | 4/4 | 9.046 | 9.521 | 11828 |
| NURBS（直線上3次） | 8/8 | 0.119 | 0.177 | 6836 |
| Data Tree（Graft/Flattenの件数） | 8/8 | 0.067 | 0.116 | 6144 |
| フィレット（1辺） | 1/1 | 47.325 | 47.707 | 18412 |
| チェーン（1k/10k） | 2/2 | 16.352 | 90.001 | 89928 |
| 付属morph | 70/92 | 0.313 | 21.267 | 28736 |
| GHX変換と再読込 | 2/2 | 0.060 | 0.084 | 7180 |
| STL独立解析 | 1/1 | — | — | 6416 |
| 不正JSON切断 | 8/8期待拒否 | — | — | — |

正常終了210プロセスのwall p50/p95/p99=4.488/27.418/103.032 ms。評価時間206測定のp50/p95/p99=0.299/22.374/57.691 ms。RSS最大89928 KiB。混合ワークロードの要約であり、同じ処理の遅延分布ではない。個別の2反復や小さな母数のp95/p99は探索的記述値。warm cacheやGUIフレーム時間ではない。

1k chain: 評価3.319/2.770ms、wall 21.600/33.128ms、RSS 14080/14396KiB。
10k chain: 評価90.001/29.385ms、wall 425.884/189.838ms、RSS 89928/89828KiB。最終値は1000/10000で独立算術期待値と一致。計測揺れがあるので速度向上率は主張しない。

直方体とBooleanの独立体積式の最大相対誤差は0、NURBS直線長は1.858e-16。比較公差は相対1e-8、絶対1e-9（今回の単位/入力スケール）。B-rep閉殻はCLIの報告フラグを確認しただけで独立したB-repトポロジー検査ではない。フィレットは閉殻フラグ確認のみ、正確なG1/G2や体積誤差のoracleなし。STLは12三角形・逆向き有向辺の一対一対応・独立符号付き体積2400 mm³・2回の出力SHA256一致。自己交差や頂点近傍多様体性を保証する検査ではない。

成功した評価は別プロセスの2回のCLI可視プレビューと件数を比較。CLIは先頭8項目までの省略表示なので、全形状/全ブランチのビット一致とは扱わない。

## 未評価サンプル・不具合トリアージ

下記22件は2回とも invalid_project / untrusted graph contains an executable or unsupported node。docs/CLI.mdに明記された安全方針と一致する。製品の破損と断定せず、既存の信頼済みデスクトップ/統合テスト経路で評価する（P1品質カバレッジ・#276）。今回の生成oracleに再現した製品不具合なし。新規Issueは重複防止のため起票しない。

```text
09.morph
12.morph
generative/09-density-wall.morph
genesis/facade.morph
genesis/sculpture.morph
implicit/formula-superellipsoid.morph
implicit/formula-torus.morph
implicit/rounded-box-intersection.morph
loom-ring.morph
loom-shell.morph
loom-vase.morph
math/smooth-vase-radius.morph
mathematical/catenoid.morph
mathematical/dini_surface.morph
mathematical/enneper_surface.morph
mathematical/helicoid.morph
mathematical/klein_bottle.morph
mathematical/mobius_strip.morph
mesh-fabrication/hollow-vessel-check.morph
mesh-fabrication/topology-laboratory.morph
omega08_curl_field.morph
optimization/01-bounded-search.morph
```

再現: nodes-cli evaluate examples/09.morph。CLIの許可リスト変更で回避しない。異常終了、時間切れ、oracle不一致が今後発生した場合はseed、入力SHA、CLI SHA、出力JSON、コマンド、実行環境、症状を保存し、データ消失/クラッシュはP0、精度/トポロジーはP1として既存Issueを検索する。

## 残り

- 最新mainのrelease artifactは監査時点でCI進行中（Check 47617416051）。上記数値を新しいSHAへ転用しない。
- 複数出力は既存CIのvector_xyz_ports / vector_xyz_sparse_ports各1件がLinux/Windowsとも成功したログを確認。今回のCLI監査には専用のPortProject全データoracleはなく、独立追試は未実施。
- STEP/IGES/3DM往復、一般曲面/有理NURBS/トリム/接触Boolean、一般フィレット、Path Mapper/不規則ツリー、100kノード、GUI/Intel Arc/Windows RSS・メモリ、Grasshopper実測との比較は未実施。既存テスト成功は独立の数値比較ではない。
- Rust toolchainとGitHub直接ネットワークがローカルにないため、ソース再ビルド/fmt/Clippy/新PRのRust CIは未検証。監査スクリプトの実動作はe80abc7配布バイナリで確認した。
- Rhino/Grasshopperの同等環境・同等入力の実測なし。完成度パーセントや商用CAD超えの主張はしない。
