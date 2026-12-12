# ノードキャンバス操作の独立 CPU 基準計測

基準 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`（2026-12-09）。
描画、選択、評価器、3D、レイアウトの本体は変更しない。
既存 `src/canvas_perf.rs` はパン座標直接変更による描画＋テッセレーションを計測する。
本 fixture は同じ現行 GraphCanvas::show を実際の RawInput で駆動し、
中ボタンドラッグ、ホイール、矩形選択中を比較する。#1194/#1819/#1200 の
既存計測・最適化には変更を加えない。#1818/#1816/#1817/#1821/#997/#1844/#1848
の実差分も確認し、本体の変更を回避した。統合後に再測定すること。

## 再現

```sh
cargo test --release --locked --bin NODES canvas_interaction_bench::benchmark_canvas_interaction_frames -- --exact --ignored --nocapture --test-threads=1
```

- 100 / 1,000 / 10,000 ノード、10 / 32 / 100 列。Number と Add の非循環格子。
  各列先頭を Number、その他を Add として直前のノードと（第2行以降）上の行に接続する。
  接続数は実グラフから出力し、グラフを検証してから計測する。
- 論理 1280x800、初期 zoom 0.8 と 0.2、pan [40,40]、標準ナビゲーション、
  既定のグリッド・ミニマップ。各条件は独立の Context/Project/Canvas。
  Evaluation は None（配線は描画するが評価済みデータ由来の線種・値は測らない）。
- 操作ごとに 16 ウォームアップ、64 サンプル、独立3反復。固定 1/60 秒の
  入力時刻は決定論的入力用であり測定時間ではない。
- update: 入力から egui Context::run 完了まで（GraphCanvas::show を含む）。
  tessellation: egui テッセレーション。total: 実際の単調時計で測った両方の経過。
  イベント作成、グラフ作成、事後の状態確認、集計は計測外。
- p50/p95/p99/max は各反復の最近順位法。p95_gap_ms = total p95 - 1000/60。
  over_budget は16.666…ms超過フレーム数。cpu_capacity_fps は1000/p50であり
  実ディスプレイのFPSではない。p95が予算内でもGPU/OSの残り時間は必要。
- pan/zoom/選択の変更フレーム数を記録し、入力未反映のまま成功しないよう
  pan と選択は全計測フレームで変化、zoom は両方向を要求する。
  矩形選択で先頭ノードと選択数の変化、全操作後のグラフ不変を確認。
  入力処理から CPU 状態反映までの上限として update を使用し、
  OS入力遅延・GPU描画・画面提示・input-to-photon は測定対象外。

## 測定結果

| 項目 | p50/p95/p99 | 60 FPSとの差 | 状態 |
|---|---|---|---|
| Pan (全規模・倍率) | 未測定 | 未測定 | Rust実行待ち |
| Zoom (全規模・倍率) | 未測定 | 未測定 | Rust実行待ち |
| Marquee (全規模・倍率) | 未測定 | 未測定 | Rust実行待ち |
| Windows実画面のFPS/入力遅延 | 未測定 | 未測定 | 実機が必要 |

ローカルでは cargo/rustc が PATH に見つからず、GitHub の直接 clone は
DNS 解決失敗。実測値、ビルド結果、CI成功は主張しない。
専用ワークフローは候補headそのものをチェックアウトし、SHA・CPU・メモリ・
コンパイラ・出力を保存する。CI結果が取得できた場合はPRに記録する。
共有CIのmerge candidate結果と候補headの計測は別物。
Windows-hosted runner の CPU 計測と物理PCの画面提示は別。
60 FPS を性能合否のCIハードゲートにはせず、数値を報告する。

追加の実機計測は同じ操作・画面寸法・表示倍率を記録し、OS、CPU、GPU、
RAM、DPI、リフレッシュレート、電源モード、実行SHAを明記。
フレーム提示間隔と入力から表示までの遅延は別の計測器で採取する。
