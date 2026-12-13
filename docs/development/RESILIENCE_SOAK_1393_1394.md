# NODES #1393 / #1394 — fault injection and resilience soak

基準 SHA: `29305e2b9b9015ac1143966cab004438eed03623`  
対象: #1393, #1394  
方針: 既存の保存・復旧・評価・GPU・worker 実装は置き換えず、独立テストと計測だけを追加する。

## 追加した検証

- `tests/resilience_fault_injection.rs`
  - GPU デバイス消失を accelerator boundary で注入し、CPU reference のみが公開されることを確認
  - worker thread を panic させ、最新結果の受け取り、channel close、pending payload の解放を確認
  - loopback TCP stream の切断を注入し、EOF と一回だけの要求配送を確認
  - read-only 保存先で既存作品のバイト列が保全されることを確認
  - 8 MiB の上限付きメモリ圧力と `try_reserve_exact(usize::MAX)` の安全な容量エラーを確認
  - 実 evaluator のキャンセル後に再評価できることを確認
- `src/persistence.rs` の unit tests
  - 部分 staging write 後の `ErrorKind::StorageFull` を注入し、旧ファイルと staging cleanup を確認
  - staging 完了後・公開直前の失敗を注入し、旧ファイル保全を確認
- `examples/resilience_soak.rs`
  - template project の parameter edit、Undo/Redo、評価、save/reload、RecoverySlot、CPU fallback、bounded memory pressure を反復
  - 17 cycle ごとに評価キャンセルと再試行
  - worker panic と loopback IPC disconnect を開始時に注入
  - 任意で WGPU dispatch を有効化
  - 60 秒ごとに cycle p50/p95、fault injection、recovery count を JSONL 出力し、worker panic / IPC disconnect / GPU device loss / evaluation cancel の内訳を final summary に記録
- `scripts/run_resilience_soak.py`
  - Windows/Linux の RSS、peak RSS、thread count、handle/FD count を標準ライブラリだけで計測
  - supervisor が実プロセスの連続稼働時間を monotonic clock で計測
  - summary に実時間、クラッシュ、回復成功率、RSS 増減、thread/handle 範囲を保存
- `.github/workflows/resilience-soak.yml`
  - 手動起動専用。self-hosted runner の `nodes-soak` label を要求
  - 6 時間未満の step に分けて 24 時間の detached workload を観測
  - Linux / Windows を選択可能。GPU test は明示 opt-in

## 実行方法

通常 CI は pull request の `windows.yml` が fmt / check / clippy / all-target tests を実行する。

Soak は workflow_dispatch から実行する。workflow ファイルが default branch に入るまでは GitHub の手動 dispatch 対象にならないため、この Draft PR の段階では 24 時間ジョブを起動できない。main へのマージはこの作業では行わない。

runner は `self-hosted` に加えて `nodes-soak` label を持つ必要がある。workflow の platform 入力で Windows または Linux を選ぶ。24 時間後に `summary.json`、`events.jsonl`、`resources.jsonl`、stderr log を artifact として保存する。

## 正確性と安全性の境界

- StorageFull は `ErrorKind::StorageFull` を staging writer に返すテスト注入である。実ディスクを満杯にはしない。
- WGPU の実デバイス消失 callback test は既存の `compute_wgpu::tests::device_loss_fallback_preserves_adapter_receipt_without_reusing_device` を再利用する。GPU opt-in runner が必要で、通常 CI では実行しない。
- 新しい IPC test は loopback TCP の EOF 契約を検証する。基準 main に production GUI IPC transport はないため、製品 IPC の end-to-end 検証とは主張しない。
- worker panic test は `latest_channel` を使う。GUI の `NodesApp::mark_worker_failed` を外部から直接駆動する UI automation ではない。
- memory injection は最大 64 MiB に制限する。OS-wide OOM、Windows commit limit、VRAM exhaustion は起こさない。
- VRAM telemetry は未実装のため `null` と記録する。RSS を VRAM の代用にしない。
- headless soak では viewport/display toggle、実際の GUI open/close、物理的な GPU removal は実施しない。
- 実行時間は supervisor が計測した workload process の実連続時間である。24 時間未満の結果は `met_target_duration=false` となり、成功扱いしない。
- self-hosted runner の detached process が step 間で存続することが必要。runner policy が detached process を終了した場合は summary 不在として失敗する。
- この環境には Rust/Cargo toolchain がないため、ローカル Rust compile/test と 24 時間実機 soak は未実行。CI の対象 SHA 結果を確認するまで完成扱いしない。

## Acceptance checklist

- [ ] exact-head Linux Check success
- [ ] exact-head Windows Check success
- [ ] fault-injection integration tests success
- [ ] StorageFull and pre-publication tests success
- [ ] optional WGPU device-loss test success on a compute-capable adapter (or explicitly unavailable)
- [ ] actual continuous runtime >= 86,400 seconds
- [ ] crash count, RSS growth, thread/handle counts, and recovery success rate retained
- [ ] VRAM and GUI-only coverage limitations remain explicit
