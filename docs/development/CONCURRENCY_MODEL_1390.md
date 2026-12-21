# #1390 — 並行評価の有界モデルと回帰検査

基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。
本PRは開発テストに限定し、製品の並列基盤・保存形式・公開API・依存ロックを変更しない。
参照: [#1390](https://github.com/07egta/NODES/issues/1390), #1043, #1036, #1357, #1371, #1382。

## 同期契約と既存作業

| 対象 | main の契約 / 今回のモデル | 差・制限 |
|---|---|---|
| src/latest_channel.rs | Mutexで保護された1 pending、1 wake。wakeを受けてからtakeまでを別遷移とする。送信者終了・受信者終了・置換・解放を検証。 | std mpsc内部・poison・destructorの再入・OSメモリ順序は対象外。 |
| src/app.rs: Worker / queue_compute / adoptable_result / compute_tick | 最終revision照合とsendの間を分離。通常編集では同文書の中間表示を許可し、文書切替で古い結果を拒否。 | GUIは旧表示を残す仕様。pick/exportは最新revisionのみ。モデルの文書タグはoracleで、実製品の追加fieldではない。u64 wrap、実GUI操作、repaintのOS配送は未検証。 |
| src/engine.rs: Evaluator::evaluate | 2 lane、2仕事、claim一意・結果slot分離・join後にownerがcommit・キャンセルlatch。完了済みの正しい旧キーのキャッシュは残せる。 | cache重み、実kernel、例外、Relaxed atomicの弱メモリ実行、native observerのthread-local性は対象外。 |
| src/multi_port.rs: PortEvaluator | 同一endpoint要求の重複と異なるportの結果識別、変更されたsemantic keyで再開。 | 現状はlowering adapterであり、ネイティブ単一演算の複数出力共有を保証しない（#1043）。 |

#1196 は app.rs/viewport.rs/scene_worker.rs/viewport_cache_tests.rs の非同期シーン担当、#1223 は GUI IPC とdeadline/late commit担当（#1111依存）、#976 は engine.rs/scheduler.rs/engine_perf_tests.rs とCargoの並列スケジューラ担当。
実差分ファイルを確認し、上記を変更しない。関連する#1357/#1371/#1382の担当は既存契約を維持し、統合後に本モデルと実APIテストを再実行すること。
#1043のネイティブ複数出力化、#1036のIPC本体、GPU/実機検証は独立した担当に残す。
基準mainの実ソースを優先し、古いARCHITECTURE/STATUSの記述を現在の実装と混同しない。

## 検査方法

`python scripts/check_concurrency_model.py` は標準ライブラリのみの独立した有限状態BFS。
同じ状態を重複探索せず、反例は最短の遷移列を出す。正常モデルは1 SPSC・2送信、2文書/3 revision、2 worker lane/2仕事に限定。
状態上限は各モデル100,000（到達時は失敗、打ち切りを合格にしない）。有限・単調な進行段階を検査し、一般の無限実行やfairnessを証明しない。
SC抽象化のためLoomの弱メモリ探索ではない。Pythonは既存の開発支援言語で、実行環境にRustがない場合にもoracleを実行できるため採用。Rust/Loomを採用する場合はdev-only別crate・依存ロック/ライセンス監査・preemption上限を設けること。今回の追加外部パッケージは0、製品依存とライセンス変更は0。
独立モデルは製品コードを実行しない。モデルの故意の欠陥は実製品の欠陥と同一視しない。

## 実測 (2026-12-08 JST)

Linux Chat container Python 3.13.5。検査scriptのgit blob SHA: `4623fb132a27261d760d260e3d04ac06f47beee5`。
同一blobで実行した結果:

| 正常モデル | unique states | transitions | terminal |
|---|---:|---:|---:|
| mailbox drain | 24 | 31 | 2 |
| mailbox receiver close | 33 | 58 | 4 |
| revision admission | 63 | 85 | 5 |
| cache lanes | 84 | 124 | 8 |
| 合計 | 204 | 298 | 19 |

9/9 mutantで指定された失敗を検出。代表反例:
- unlocked signal: signal before unlocked publish → publish without wake → signal before unlocked publish → consume wake → take snapshot → publish without wake → sender closes → receiver closes (final notification lost)
- stale admission: edit A → worker takes request → worker checks revision → replace with B → publish candidate → UI receives 1 (cross-document stale)
- duplicate publish: worker takes request → worker checks revision → publish candidate → UI receives 1 → duplicate worker publication
- duplicate claim: lane 0 claims 1 → lane 1 claims 1
- deadlock: lane 0 claims 1 → cancel → lane 1 exits (no progress)
- cache cancellation: lane 0 claims 1 → cancel → lane 0 finishes 1 → lane 0 exits → lane 1 exits → owner joins and commits
- さらに receiver close leak、stale key、port alias の3反例。全traceは上記commandで再現する。

## 実API試験・CI

`cargo test --locked --test concurrency_revision_regressions -- --nocapture`
- real latest_channel + std threads + Evaluator: 最終check後の遅延送信、2/3の要求合流、旧結果の識別と新結果の独立serial oracle、非変更キャッシュ、送信者終了。
- Evaluator: 1/4 worker cap、one-shot cancellation 3条件、変更後にcold oracleと一致、warm cache hit。
- PortEvaluator: 重複要求とunique要求の計算数/出力、軸別fanout、キャンセル後に変更を採用してfresh oracleと一致。
- 実アプリのprivate Workerを直接起動しない。実API試験のstrict admissionはテストharnessであり、同文書の中間表示の詳細はモデルのみ。
- Rust/Cargo/rustfmtがローカル環境に存在せず、直接cloneもDNS不通。Rust試験とfmt/Clippyは未実行。実OS/GPU/GUI・Loom弱メモリも未検証。
- 既存 Check の fmt/check/strict Clippy/all-targets/Windows gateはそのまま。新規 Bounded concurrency model はPR headを明示checkoutし、SHA照合後にWindows/Linuxで標準Pythonを実行（各5分上限）。既存CIがsynthetic merge commitを検証することとは区別する。

正常な抽象モデルの範囲で製品の不具合を断定できる反例はないため、競合回避のため推測でproductionを修正しない。次は既存PR統合後の実API再検証、必要に応じてLoomでmutex/wake/atomicの対応モデルを拡張し、実製品反例に限定して最小修正する。Draftのまま、mainへmergeせず、包括Issueを閉じない。
