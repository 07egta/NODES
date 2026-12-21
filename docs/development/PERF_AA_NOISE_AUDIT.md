# 同一SHA A/A ノイズ監査（Draft）

## 目的・担当境界
開始時 main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`。
既存の #1205（現行 coverage_perf と起動・表示を含む比較）、#982/#983
（広域ベンチマーク）、#1533（100作品）、#1015（Windowsセッション）は変更しない。
この補助ツールは **同一コード・同一プロファイルの A/A 対照実験** のみに
限定し、共有CI環境で提案閾値を超える揺らぎを記録する。A/B の製品比較や
既存ゲートを置換しない。個別演算・Rust本体・依存・既存CIを変更しない。
Python標準ライブラリのみ、既存Python計測器の開発用オーケストレーション。
通常のアプリに Python は不要。

## 既存 engine-perf の再利用
同一ホストで同じ完全SHAの clean な2つの checkout を準備する。例（Bash、
PowerShellでも git worktree と python を使用可能）:

```sh
git worktree add --detach ../noise-a <full-sha>
git worktree add --detach ../noise-b <full-sha>
# CARGO_TARGET_DIR を共有しない。各 checkout に独立した target を使う。
python3 scripts/audit_perf_noise.py capture-engine --a ../noise-a --b ../noise-b \
  --metadata run1-meta.json --output ../noise-run1
```

メタデータは次のフィールドを持つ JSON オブジェクトとし、値には
実際の情報を入力する（雛形は測定値を含まない）:
- run_id: 独立したセッションの一意な識別子
- source: GitHub Actions run/attempt URL または保存した実験ログの一意な参照
- environment: cpu_model, runner_class, image, configuration の非空文字列。
  configuration には Rust/Cargo 環境変数、電源条件、並行負荷、設定等を記録し、
  可能なら別途機器情報を保存する。プローブから得る os / toolchain /
  profile / logical_cpus は自動追記される。

capture-engine は SHA、clean tree、固定ソース指紋、既存 comparator
による左右それぞれ1ウォームアップと7対の交互測定を再利用する。
同一SHAでも既存ゲートの終了コード1/2はノイズの観測になり得るため、
完全な raw JSON があり内容が検証できた場合だけ取り込む。
ビルドとプロセスの終了ログ、コマンド、 raw JSON、メタデータと
正規化したブロックを新規ディレクトリに保存する。測定開始前後のSHAと
作業ツリーを確認する。設定や機器情報は実験者の申告であり、暗号学的な
実行証明ではない。Cargo metadata で実際の target directory が重複・包含しないことを確認し、
Cargo バージョンと指定されたビルド関連環境変数を記録する。
共有targetディレクトリの追加設定は利用しない。
デバッグ/テストプロファイルの計測を release と混同しない。

最低3つの独立したセッションで同じ構成と固定入力を維持し、
別の run ID/source と新しい出力ディレクトリを使う。
可能なら別のランナー割当でも再現性を評価するが、機種やイメージが
異なるものは別集計にする。失敗や途中打切りのログも残す。

```sh
python3 scripts/audit_perf_noise.py audit ../noise-run1/aa-block.json \
  ../noise-run2/aa-block.json ../noise-run3/aa-block.json --output ../noise-audit.json
```

## 他の測定の取り込み（任意、実測のみ）
`audit` は別プローブで取得した同一SHAの生測定も正規化JSON
(`nodes-aa-v1`) として取り込める。各ブロックの構造は
`scripts/test_audit_perf_noise.py` の合成 fixture を参照する。
base_sha/candidate_sha は同じ完全40桁SHA、fixture_sha256 は固定入力・
プローブ・設定の manifest のSHA256、raw_sha256 は原本のSHA256。
run_id/source、protocol、environment（os, cpu_model, runner_class,
image, profile, toolchain, configuration）、warmups_per_side、order
（7対以上の交互 AB/BA）を記録する。metric 名ごとに
domain、unit（ms または bytes）、a/b の各生サンプル、absolute_floor、
relative_floor を指定する。大きい値が悪い指標だけを取り込む。
各試行の正常終了、出力の正しさ、同一設定を別途検証すること。
不成功・未測定は生値に入れず、未測定の領域は出力に明記される。
異なるプロトコルや固定入力、環境、単位、閾値、サンプル数を混合しない。

| 領域 | 現行 main の測定・証拠 | 指標の区別 |
| --- | --- | --- |
| 起動 | src/startup.rs の startup-probe と外部単調時計 | プロセス開始から screenshot verified marker まで。初入力応答とは別 |
| 評価 | compare_engine_perf.py、examples/coverage_perf.rs | cold / warm / edit は別指標 |
| 幾何 | coverage_perf.rs、geometry_numeric_benchmark.rs | 固定ケース別、正しさ検査が成功した値のみ |
| メモリ | feather_memory_benchmark.rs + OSプロセス計測 | peak RSS/working set は OS・定義別。経過msをメモリにしない |
| UI応答 | src/ui_profile.rs のCPU側診断、実機の入力応答トレース | CPU処理時間、実際の表示・入力応答は別。FPSや入力遅延への換算をしない |

このPRでは engine 以外の新しい収集器を追加しない（上記関連PRの
担当範囲）。実機に依存する項目は原本を保持し、環境の違うデータを
同一の比較として扱わない。上記の領域を測定済みとは主張しない。

## 判定
各方向の中央値差が max(絶対閾値, 相対閾値×基準中央値) 以上、
かつ ceil(2N/3) 対以上が同様に閾値を超えると、その方向は
would_flag。既存 engine の7対なら5対。A/A では実際の性能変更ではなく
閾値が同一コードでも反応したという観測。左右を逆転しても評価する。
最大・中央値の絶対ペア差、最大ブロック中央値差、ヒットブロック数、
全生サンプルを保存する。3ブロックは最低限の運用方針であり、統計的に
保証された偽陽性率ではない。ヒットなしを合格と呼ばず、閾値を自動変更
しない。候補A/Bで退行が疑われた場合は再測定し、物理Windows実機でも
確認する。監査の終了コード0は有効な記述的レポート作成のみを意味する。

## 検証
`python scripts/test_audit_perf_noise.py` は合成契約テストのみ。
実測値・高速化率は未測定。Linux/Windows専用の軽量CIも合成テストのみ。
実際の同一SHA計測は別途上記コマンドで実施する。
