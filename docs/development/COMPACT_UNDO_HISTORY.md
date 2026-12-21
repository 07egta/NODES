# Undo / Redo の差分履歴

## 対象と既存実装

調査基準: main `3fcf10c7d256823d7da57dfde5fd212e77a98422`。関連: #266 (Time Machine)、#677 (履歴一覧)。
既存の History は最大64件の完全 Project を保持していた。EditTracker は既にドラッグの開始状態を保持し、終了時に1件の履歴を作る。
#919 の同一フレーム編集の修正、#908 の一括パラメータ編集テスト、#891 のキャンバス操作は別PRなので再実装しない。

## 構造

- undo と redo はそれぞれ1つの完全状態 (tip) と、それを起点に古い状態へ逆向きに復元する差分列を保持。
- ノードとクラスタ定義はIDが一致する順序を高速経路で比較。変更された要素だけを差分に保持する。
- 追加・削除・並べ替え時は、再利用する位置を連続範囲に圧縮する。ノードの順序、next_id、全配線、スクリプト、固定データ、クラスタ、操作盤、注釈を復元する。
- パラメータと位置の符号付きゼロ、および固定データ内の浮動小数点表現も比較する。保存スキーマ、入出力処理、自動保存、Gumball、キャンバス配置は変更しない。
- 従来の checkpoint / checkpoint_owned / undo_replacing / redo_replacing / clear API と64件上限を維持。前もって checkpoint するAPIの従来契約は変えない。
- commit_edit は操作完了後の before/after を比較し、無変更とナビゲーションだけの変更では履歴もRedoも変更しない。
- transaction は1つの成功操作を1件として記録し、Err では元の Project に戻す。操作側が検証する必要があり、panic は捕捉しない。
- EditTracker の既存ドラッグ結合は維持し、終了時の確定を commit_edit に集約する。

## 計算量と限界

同一ID順では O(N) の比較と変更要素のみの保持。順序変更時は O(N log N) の一時的なID索引を作る。過去の順序は連続範囲として保持する。削除・復元時の完全状態は正確である必要があるため、Undo/Redo時には必要に応じて次のtipを1回複製する。現行 EditTracker の変更フレーム単位の全体複製はこのPRで廃止していない。クラスタ内の変更はクラスタ単位、注釈や操作盤は変更された配列単位で保持する。大きな固定データの変更や全ノード変更では圧縮効果が小さい。バイト単位の上限やクラッシュ復旧は対象外。

64件、2,048ノード、1操作につき1ノードのみ変更のテストでは、旧方式は 131,072 個のノード値を保持し、新方式の期待値は 2,111 個 (2,048 + 63)。約98.4%少ない保持要素数であり、実際のヒープ量やRSSの計測値ではない。

## 検証

- 独立した完全スナップショットのオラクルと2,500手の決定的なランダム操作列を比較する。
- 削除・再接続・一括操作・順序・次ID・符号付きゼロ・失敗ロールバック・Redo分岐・履歴上限を検証する。
- 2,048ノードの疎な編集で保持要素数を検証する。
- 手動ベンチマークは4,096ノード・2,000編集と64件のUndo/Redo往復。旧方式と新方式を別プロセスで実行する。

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --lib --locked persistence::history::tests
cargo test --test persistence_tests --locked
cargo test --lib --locked history_long_session_benchmark -- --ignored --nocapture --test-threads=1
NODES_HISTORY_BASELINE=1 cargo test --lib --locked history_long_session_benchmark -- --ignored --nocapture --test-threads=1
```

Windows PowerShellでは旧方式の実行前に `$env:NODES_HISTORY_BASELINE = "1"`、新方式の実行前に `Remove-Item Env:NODES_HISTORY_BASELINE -ErrorAction SilentlyContinue` を使用する。出力はチェックポイントとUndo/Redoの経過時間、保持ノード数、Nodeのインライン領域のバイト数 (ヒープを含まない)、Linuxでは /proc/self/status の VmRSS と VmHWM。Windowsのプロセス実メモリは別途計測する。

作成環境にはRustツールチェーンと直接cloneのネットワークがないため、ビルド・fmt・Clippy・実テスト・ベンチマークは未実行。CIおよびWindows実操作で確認するまで性能向上を実測結果として扱わない。

## Session timeline integration

Merged latest main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` using the unchanged original History block and exact gesture-tracker context; applied formatting corrections from the failed Check run. `checkpoint_owned_recorded` now returns actual slot insertion even at eviction, so #1149 can synchronize metadata without duplicating snapshots. Integration still requires resolving the shared persistence/app hunks and verifying the combined SHA. The new insertion/duplicate/eviction regression does not claim heap or latency measurements.
