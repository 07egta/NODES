# GUI セッション IPC (#1032)

基準 main: b6adb9e7688104acc1971ac87c617ca8b9fc0699。

## 既存実装との差

- PR #809: 読み取り専用の stdio MCP プレビュー。
- PR #943: nodes-agent の revision 付き**隔離グラフ**。GUI の NodesApp.project とは別オブジェクト。
- PR #945: 型付き計画・承認層。既存の権限ポリシーや MCP transport は本 PR では変更しない。
- main の graph_api::apply は既存の安全な原子的グラフ編集 API。NodesApp の EditTracker、History、queue_compute はそのまま使用する。

## 利用方法

1. 対象 GUI ウィンドウのステータスバー「AI接続」→「この作品へのローカル接続を許可」。
2. 「接続情報をコピー（秘密）」で protocol/endpoint/token の JSON を取得し、信頼するローカルクライアントに渡す。トークンは設定や .morph に保存しない。クリップボード同期やログ、チャット、コマンドラインへの貼り付けを避ける。
3. 接続後、まず inspect で revision と現行グラフを取得する。編集は expected_revision と graph_api v1 の request を送る。別の人の変更で revision が変わったら再取得し、編集内容を見直す。自動で上書き・再試行しない。
4. GUI の「切断・トークン失効」または新規/開く/復旧/終了で旧接続を失効させる。別ウィンドウには別 endpoint と token を発行する。

### 同梱のローカルクライアント

新規の Rust バイナリ nodes-gui-ipc は MCP transport と独立。cargo build --bin nodes-gui-ipc --locked でビルドし、外部AIのローカルツールから子プロセスとして起動できる。引数ではなく stdin に次の JSON を書き、EOF を送る。stdout は応答 JSON のみ、7秒で子プロセスの接続/応答待ちを終了。失敗時の自動再試行はしない。

~~~json
{"connection":{"protocol":1,"endpoint":"<GUIが発行したendpoint>","token":"<GUIが発行したtoken>"},"command":{"op":"inspect"}}
~~~

Windows/Unix の専用ローカル endpoint 形式以外を拒否。任意ファイルや外部ホストに接続しない。Windows クライアントは identification レベルの security QoS でサーバーによるクライアントの偽装を制限する。秘密を永続ファイル、履歴、チャット、引数に残さず、信頼するローカルプロセスだけに stdin で渡す。

既定 OFF。Windows は実プロセスユーザー SID の DACL（NETWORK SID 拒否、PIPE_REJECT_REMOTE_CLIENTS、FIRST_PIPE_INSTANCE）付き名前付きパイプ、Unix は root 所有 sticky /tmp 以下に作る mode 0700 の専用ディレクトリ内 Unix domain socket。TCP、外部ネットワーク、既定の全体待受は使用しない。OS 管理者/root や同一ユーザーの悪意あるプロセスからの完全な隔離は保証しない。

## ローカル IPC プロトコル v1（MCP ではない）

1 接続に 1 要求・1 応答。4 byte big-endian unsigned length + UTF-8 JSON（要求/応答各 1 MiB 以内、空不可）。応答を読み終えたクライアントは 1 byte ACK (0x00) を書いて閉じる。半閉じ・応答前の追加データは禁止。Windows の DisconnectNamedPipe は未読応答を破棄するため ACK が必要。5 秒の I/O/配送予算のうち最後の 1 秒を応答と ACK に予約する。GUI 配送は受理から最大 4 秒。1 ワーカー・1 処理中の接続、UI キュー容量 1。

例（token はダミー、実際の値は GUI から安全に渡す）:

~~~json
{"protocol":1,"token":"<secret>","command":{"op":"inspect"}}
~~~

成功例: {"ok":true,"revision":0,"evaluation_pending":false,"graph":{...}}

~~~json
{"protocol":1,"token":"<secret>","command":{"op":"edit","expected_revision":0,"request":{"api_version":1,"edits":[{"op":"add","alias":"number","kind":"number","position":[0,0]}]}}}
~~~

kind の厳密な表記は既存 graph_api の catalog に従う。成功は revision と aliases を返す。編集成功直後の evaluation_pending は保守的に true（最新状態は inspect で取得）。評価中でも現在のグラフを返し、古い評価結果を現行形状と見せない。

エラー: authentication_failed, invalid_request, too_many_edits, revision_conflict, busy, busy_or_disconnected, disconnected_or_timeout, unsupported_or_large_graph, unsupported_or_unsafe_graph, graph_edit_rejected, response_too_large 等。gui_timeout は GUI 配送期限切れで未 claim の操作を取消できたことを表す。outcome_unknown は GUI の claim 後に応答を確定できなかったことを表す。接続エラー後は自動再試行せず inspect で状態を確認。コミットが確定した直後に応答が失われた場合、変更が既に行われた可能性がある。

## スレッド・安全性

- IPC、認証、パース、Graph API 適用はワーカー。UI は try_recv / try_send と有限サイズのグラフ複製・交換のみ。egui の repaint をワーカーから要求。UI 上で blocking I/O、join、グラフ評価をしない。
- GUI が先に人間の編集を確定し、独立 IPC revision を増加させる。snapshot 取得後、ワーカーで候補を検証し、UI が revision を再照合して適用。入力中、ドラッグ、ダイアログ、Undo/Redo と同じフレームは busy。切断/時間切れの検出後、claim 前のチケットは取消。claim 済みのコミットは取り消さない。
- コミットは graph のみを交換。既存 EditTracker による Undo/Redo checkpoint、dirty 状態、再計算を利用。保存パス、カメラ、Project 本体、履歴コアは置換しない。
- 現行 Graph API の許可範囲を保持。スクリプト、クラスタ、Bake を含む作品、512 ノード超、128 編集超、過大なメタデータは拒否（明示制限）。UI で作れる全作品の編集は保証しない。ユーザーの作品に含まれるノード名・メモ等は inspect に含まれるので機密に注意。外部 AI の操作権限ポリシーは別担当。
- getrandom 0.2.17、windows-sys 0.61.2 は既に Cargo.lock に存在するパッケージの直接利用。新規 crate バージョンなし。依存グラフ/feature と notice 監査の再確認は必要。

Win32 仕様: https://learn.microsoft.com/windows/win32/api/namedpipeapi/nf-namedpipeapi-createnamedpipew / https://learn.microsoft.com/windows/win32/ipc/named-pipe-security-and-access-rights 。PIPE_NOWAIT は独立ワーカー内の bounded polling に限定（GUI 非ブロッキング、将来 overlapped I/O への移行余地）。[ConnectNamedPipe の公式仕様](https://learn.microsoft.com/windows/win32/api/namedpipeapi/nf-namedpipeapi-connectnamedpipe) に従い、非ゼロ戻り値は待受準備として扱い、ERROR_PIPE_CONNECTED のみ接続成立とみなす。OS 側の切断を観測する直前に claim する競合は完全には排除できない。Unix クラッシュ後は古いソケットディレクトリが残り得るが再利用しない。

## 検証

実装したテスト: 認証・フレーム上限・切断/期限切れチケット・同 revision 競合・人間操作/gesture・実 IPC の snapshot と commit 間の人間編集・Windows の空待受と再接続・評価中の状態・実 IPC での参照/編集、別 window の token/graph 分離、古い token の拒否。headless egui フレームで実 IPC 編集→Undo→保存→別作品を開く→接続失効を検証するテスト、クライアントの endpoint/トークン拒否テストも追加。

実機確認手順:
- Windows で別 OS ユーザーから名前付きパイプを開けないこと、リモート接続拒否、同一ユーザーでも不正 token が拒否されること。
- 2 ウィンドウで別プロジェクトを開き、GUI から選択した一方だけに変更が反映されること。
- inspect → 人間がノードを移動 → 古い revision の edit を拒否。最新版で edit → GUI を Undo/Redo し、保存・再読込する。
- 評価中、ドラッグ中、プロジェクト切替、切断、GUI 終了、5 秒を超えた要求、巨大/不正 frame を検証する。
- MCP #1031 の担当はこのプロトコルを既存 MCP ツールの backend として接続し、操作権限 #1033 を適用する。現時点では MCP のツール呼出しから GUI へ自動配送するアダプターは含まない。

この作業環境には Rust toolchain がなく、直接 clone も DNS 不通。テストは作成したが未実行。対象 SHA の cargo fmt --check、cargo check --all-targets --locked、cargo clippy --all-targets --locked -- -D warnings、cargo test --all-targets --locked、Windows 実機・外部 MCP クライアントの成功を確認するまで Issue を閉じない。共有 app.rs/Cargo.toml/Cargo.lock は他 PR との統合時に競合を再検証する。

## IPC 境界の追加監査（2026-12-08）

Refs #1032 / #1036. #1111 の head `33a3cfa17b1f9900c56d2c36a4c63641739ba4a0` を基準にした後続差分。main は `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`（IPC 未統合、app.rs に競合）。#1129 の権限契約・#1162 の MCP transport・評価器は変更しない。

従来の同一期限では、GUI が停止して配送が時間切れになるとエラー送信も期限切れになり、クライアントは応答フレームを受け取れない。既存5秒予算内で応答時間を予約し、claim 済みと未 claim の取消を区別する。claim の直前と直後で期限を確認する。並行する実 IPC クライアント、GUI 停止中の commit、配送直後の切断、claim 後の取消結果について4件の回帰テストを追加。旧 Check 47842205806 の windows.rs 整形差分も適用。

ローカル Rust toolchain 不在・GitHub DNS 解決不可。新規テスト未実行。CI と実機検証、#1111 の最新 main との統合、#1129 との単一 document owner 統合は未完。応答喪失後は inspect で確認し、自動再試行しない。

## 選択・評価状態・保存競合の追加契約

#1223 の正確な head `a00e526992ac0f4183fa03ea6153263076aca641` に積む追加差分。親 Check 47938229925 は Linux/Windows 成功（親のみ）。本差分の CI は新しい SHA で確認する。

- inspect の v1 既存フィールドを維持し、selected_nodes（昇順の既存ノード ID）と document（name、dirty、evaluation_revision、result_revision、in_flight_revision、queued、worker_failed）を追加。null は評価結果/実行中要求が存在しないことを表す。計算進捗は evaluator の観測状態であり百分率は捏造しない。絶対ファイルパスや token は返さない。
- select: {"op":"select","expected_revision":0,"nodes":[1,2]}。空配列で解除、重複/存在しない ID は invalid_selection、古い revision は revision_conflict。人間・AI の選択変更も同一セッション revision を進める。選択のみは作品を dirty にせず、履歴・評価を変更しない。変更なしの選択は revision 不変。既存の安全性・busy・ticket 制約を維持する。
- GUI の通常 open/save はロードした正確なバイトを保存元とする。手動保存は保存先の内容を比較してから協調ロック（.nodes-backups/ファイル名/save.lock）をオーナー情報（PID・時刻・nonce・ホスト・起動ID・プロセス生成時刻）付きで無置換公開により取得し、ステージング後、バックアップ前後でも再比較。競合は上書きせず再読込/別名保存へ誘導する。ロックと回復ガードは完全な内容を同期してから無置換公開し、除去は原子的な退避後の同一性再確認でのみ行う。ロック取得時は既存ロックのオーナーを OS のプロセス生存確認（Windows は待機状態と終了コード・生成時刻、Linux は kill と /proc の生成時刻・起動ID）で調べ、同一ホストで終了済みと確認できた場合だけ回復ガード付きで再取得する。別ホスト、PID 再利用を判別できない環境、生存中、旧形式・破損・空のロックやガードは自動削除せず、手動確認を案内して失敗する。新規公開はハードリンクを優先し、非対応ファイルシステムでは Windows の無置換 MoveFileExW、Linux の renameat2(RENAME_NOREPLACE)、macOS の renamex_np(RENAME_EXCL) で完全なステージングを原子的に公開し、それ以外は fail closed とする（最終パスへのコピー公開はしない）。通常 v1 codec は変更しない。
- このロックは新 API を使う GUI 同士の協調方式。旧バージョン、直接 CLI、他社エディター等が最後の比較と rename の間に書く場合の完全な filesystem CAS は保証しない。Save As の既存別ファイルは確定した保存呼出し時点の内容を比較対象にする。共有ドライブ上の原子性、クラッシュ復旧、別 OS ユーザーの隔離、実 MCP 権限統合、配布物同梱は追加検証が必要。
- 実 OS IPC の選択/不正 ID/重複/人間の選択競合/状態観測、headless GUI の選択、取消済み ticket、通常ファイルの二つの読み手による古い保存元の拒否・ロック非奪取・日本語パスの fixture を追加。ローカル Rust toolchain は不在。新しい対象 SHA の CI と Windows 実機結果は別途記録する。
