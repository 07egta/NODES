# 独立分岐の初回評価・並列化境界の補足

対象: main `ce63f51c848f4d91eea199396165a292f2e11f2d` の既存 `engine::Evaluator`。
製品コード、並列基盤、キャッシュ、依存関係は変更しない。差分評価、深い直列、
ネイティブ多ポート、GUI、GPU、他の形状カーネルは対象外。

## 入力と測定

- Series（開始3、間隔2、1/128/512項目）から全 Add へ直接接続する2レベルのスター。
  各枝 j (1始まり) は入力値 + j。枝幅 6/7/8/9/15/16/17。ノード数は幅+1、
  エッジ数は幅。最大出力は枝8704項目と根512項目。保持重みの上限内。
- main の評価器は8ノード未満では逐次、最大8スレッド、レベルを最大8ノードずつに
  分割する。幅6/7/8は閾値周辺、幅8/9と16/17はバッチ境界。cap 1 と未指定
  （OS報告値を内部で制限）を比較する。cap は実際に生成されたスレッド数ではない。
- 各セル7回、毎回新しい Evaluator。計測前に各capで1回だけ捨てる cold run。
  cap の順を交互に反転。グラフ構築、出力検証、解放、コンパイルは計測外。
  プロセスやOSキャッシュまで冷却する測定ではない。
- 全ノード computed、cached=0、全出力のパス・項目数・値を独立した整数式で検証。
  エラー・取消・不正出力は panic/非ゼロ終了で無効。速度の合否閾値は設けない。
- 外側 Instant 壁時間、内部 elapsed_ms、全プロセスの user+kernel CPU時間。
  Linux 64-bit は clock_gettime(CLOCK_PROCESS_CPUTIME_ID)、Windows は GetProcessTimes。
  stdのみのOS境界（benchmark限定のFFI）。Windowsの100ns単位は実効計測分解能ではない。
  短いセルではゼロCPU時間や大きな比が観測されうる。欠測/未実行をゼロとしない。
  CPU時間は評価を挟む最小範囲の時計取得コストとプロセス内他活動も含む。
- 7生サンプル、中央値・最小・最大壁時間、cap1比、枝出力項目/秒、
  CPU等価コア = 合計CPU時間 / 合計壁時間（単一コア100%、OS報告論理並列度で
  正規化した参考割合も記録）。実コア占有、CPU周波数、スレッド別使用率を示さない。
  同一条件で幅と項目数を変え、固定仕事量で cap 比を読む。ホスト間は直接比較しない。

## 再現

PowerShell（信頼できるクリーンな checkout、AC電源、負荷の少ない環境で実行）:

```powershell
$env:NODES_BENCH_SHA = git rev-parse HEAD
$env:NODES_BENCH_PROFILE = 'release'
rustc --version --verbose
Get-CimInstance Win32_Processor | Format-List Name,NumberOfCores,NumberOfLogicalProcessors
cargo run --release --locked --example fanout_cold_bench > fanout.json
if ($LASTEXITCODE -ne 0) { throw 'benchmark failed' }
```

Linux 64-bit:

```sh
export NODES_BENCH_SHA="$(git rev-parse HEAD)"
export NODES_BENCH_PROFILE=release
rustc --version --verbose
lscpu
cargo run --release --locked --example fanout_cold_bench > fanout.json
```

profile_label/source_sha は実行者のラベル。専用 CI は head checkout を確認し、
既存 Check と同様の dev profile（CARGO_PROFILE_DEV_DEBUG=0）で Windows/Linux を測る。
release と混在比較しない。生JSONとCPU/コンパイラ情報を exact-head artifact に保存。
成功した実行の JSON status=MEASURED と 42行 × 7サンプルを確認する。
短時間の共有CIはノイズが多い。特にCPUの低精度・競合・OSのスレッド作成失敗を考慮し、
実機の性能保証や線形スケーリングを主張しない。

## 調整と現状

main の tests/engine_perf_tests.rs は独立Sphere 48個の単発比較、チェーンの差分/取消、
既存 examples/coverage_perf.rs は直列cold/warm/slider。既存 #982/#983 は別ドメインと
比較収集、#1015 はデスクトップ、#1165 はタグ付きport、#1130 はネイティブ評価器、
#1828 は既存ベンチのA/A監査。提出直後に先行 #2008（広範囲の connected fan-out、1/2/4/8 cap、release）を検出。
実差分を確認し、幅1/64/256/1024を削除、明示cap2/4/8を削除した。
#2008を広範囲測定の担当とし、このPRは幅6/7/8/9/15/16/17と自動capの
閾値・バッチ境界に限定する。#2008と同一の広範囲測定を再実装しない。
計測は独立してmain上で実行可能、ただし統合時は重複するOS時計処理を一本化するか
#2008への境界ケース移植を検討する。devとreleaseの数値は直接比較しない。

ローカル環境に cargo/rustc がなく GitHub の直接cloneはDNS失敗。実測および
fmt/compileは専用CIの結果待ち。数値・性能向上の主張はしない。Draftのみ、マージ禁止。
