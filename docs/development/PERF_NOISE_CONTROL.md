# 同一SHA A/A対照による性能退行判定の校正

## 担当範囲
基準main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`。#257 が統合した既存 engine-perf を利用し、#982/#983/#1205/#1533 の横断コレクター、#1181 の評価計測、#1182 の起動計測、#1015 のWindows実機収集を再実装しない。対象は **同一SHA同士の対照から共有環境の変動を見つける後処理** のみ。既存コード、CI、PR、fixture、Cargoには変更なし。未マージのPRへの依存なし。

Python標準ライブラリを使う理由: 既存のPython計測JSONを読み、開発時にのみ比較する小さな補助ツールであり、Rustアプリ本体への依存追加や再ビルドを避ける。Rustによる再実装は可能だがこの用途では不要。

## 既存の評価計測から利用する
1. 同一マシン・同一CIジョブ内に clean な独立worktree A1、A2、Bを作る。A1/A2のHEADは同じ完全SHA、Bは比較対象SHA。別々のCargo targetを使用し、共通CARGO_TARGET_DIRを設定しない。ツールチェーン、feature、環境、入力、測定条件を統一する。各worktreeでHEAD、git status、rustc --version --verbose、Cargo、CPU、OS、runner/run IDを記録する。
2. 基準の scripts/compare_engine_perf.py と tests/engine_perf_tests.rs のSHA256を取得し、A1/A2/Bのfixtureソースが一致することを確認する。変更されたfixtureは同一計測とみなさない。harnessとfixtureのdigestを記録。ハーネスは同じファイルを使う。各比較は既存スクリプト内で一回のウォームアップと七回のAB/BA対を行う。
3. 既存比較を A1/A2 (A/A) と A1/B (A/B) で実行する。例えば (各パスは手元の独立worktreeに置換):

```sh
python3 A1/scripts/compare_engine_perf.py --base A1 --candidate A2 --output aa-raw.json
python3 A1/scripts/compare_engine_perf.py --base A1 --candidate B --output ab-raw.json
```

既存比較の終了コード1/2は計測が完了して退行/曖昧を検出した可能性がある。生JSONが完全に作成されていること、各計測コマンドが成功したことを別途確認する。コマンド失敗、欠損または不正な結果を補完しない。生JSONとログは保存。A/AとA/Bは時間的に近接して実行し、条件変更時は全てやり直す。

4. 同一の metadata.json に session (同一実行を識別するID), environment (machine, os, cpu, toolchain, profileの実測文字列。追加のrunner ID/電源/負荷等も文字列として保存), fixture_sha256, harness_sha256 を設定する。後二者は実際の64桁SHA256。メタデータは操作者の申告であり暗号学的な実行証明ではない。

```sh
python3 scripts/perf_noise_control.py import-engine aa-raw.json metadata.json --output aa.json
python3 scripts/perf_noise_control.py import-engine ab-raw.json metadata.json --output ab.json
python3 scripts/perf_noise_control.py compare aa.json ab.json --output review.json
```

既存のdev profileの19指標を直接取り込む。release性能への外挿は禁止。raw JSONのdigestと元のサンプルを記録する。実行結果を再確認できるよう source/command/log/metadata とともに保存する。

## その他の既存計測との接続
既存実行機構を変えないため、評価以外は手動の正規化入力に対応する（自動収集・自動変換は未実装）。以下は現行mainで再利用可能な例と範囲。既存計測が単発なら、同条件で外側から反復する。成功したサンプルだけを選別しない。

| domain | existing measurement | 注意 |
| --- | --- | --- |
| startup | src/startup.rs, docs/development/LIGHTSPEED_STARTUP.md | 起動マーカーと入力可能を区別、warm/coldは別指標 |
| evaluation | scripts/compare_engine_perf.py, examples/coverage_perf.rs | dev/release、cold評価/キャッシュ評価は別指標 |
| geometry | examples/geometry_numeric_benchmark.rs, examples/mesh_topology_benchmark.rs | 同一固定入力と正しさの検証を維持 |
| memory | examples/feather_memory_benchmark.rs + OS process memory measurement | 実際のRSS/working setを外部計測、推定バイト数と混同しない |
| ui | src/canvas_perf.rs, src/stock_preview_bench_tests.rs | headless CPU draw/tessellationと物理画面の表示応答を区別 |

正規化JSONの schema は1、a_sha/b_shaは完全40桁SHA、evidence_sha256は保存済み生資料のSHA256、sessionとenvironmentは上述の同一条件、warmup_pairsは除外済み対の数 (1以上)、ordersは実際のAB/BA交互の順序リスト (7対以上)。metricsは配列で、各項目は domain, name, unit (ms/bytes/percent、増加が悪化), protocol (計測定義、profile、コマンド、測定器やharnessの版、入力条件を含める), fixture_sha256, relative, floor, a, b。a/bは実測のペア順でそれぞれA側・B側の値を入れる（BA順でも入れ替えない）。relative/floorは事前に決める正の閾値。元資料のSHA256は操作者が確認すること。複数profileなど条件が違う測定は別キャンペーンとする。存在しない実測値の代わりに0を入れない。欠損domainはunmeasuredになる。

## 判定
閾値は max(floor, relative × A/BのA側中央値)。A/Aの対内差の最大値、両側を合わせた中央値からの最大偏差、A/AとA/Bの基準中央値の差、A/Bの基準値の最大偏差のいずれかが閾値以上なら inconclusive_noise。A/Aは同一SHAであり、それ自体の変動を高速化/退行と呼ばない。

揺らぎが閾値未満の場合、A/Bの中央値差が閾値以上かつ70%以上の対応対で個別閾値を超えれば regression_candidate。中央値差のみ、または30%以上の対が超えて合意不足なら inconclusive_mixed。それ以外は no_regression_detected（観測された指標のみ）。欠損指標は unmeasured_control / unmeasured_candidate。結果はadvisoryであり、合格やマージ許可ではない。終了コード0は五domainに少なくとも一指標あり全て非検出、1は退行候補あり、2は不確定/欠損/入力不正。0でも全操作の性能保証ではない。

最大差は少数標本の保守的な経験的警告であり、信頼区間や将来の最大値の保証ではない。共有runnerは負荷が変動するため、別ジョブのA/Aを転用せず、候補は専用の同じWindows実機で再計測する。CPU時間をFPSと読み替えない。閾値は暫定で自動マージの判定には組み込まない。

## 検証
python3 -m unittest discover -s scripts -p test_perf_noise_control.py -v

10件の合成契約テストをローカルPython 3.13.5で実行し成功。合成値はNODESの実測ではない。専用CIはLinux/Windowsで正確なPR headをcheckoutし、この契約テストのみ実行する。Rust/Cargo・直接cloneが利用できず、本体の起動・評価・幾何・メモリ・UIの実測は全て未測定。実機測定、既存PRの統合、閾値の校正は別作業。
