# 外部AIセッションの総予算と受入試験 (#1038 / #1041)

## 責務

既存 #1126 の Rust `nodes-cli workflow` が単一実行の評価、診断、制約、保存と CAD 出力を所有する。#1113 は実AI用ベンチマークと独立形状 oracle を所有する。本変更は複数の評価をまたいだ総予算を守る開発専用アダプタを提供する。製品の Rust コア、MCP、GUI、codec、最適化ソルバー、配布設定は変更しない。Python 3.11+ 標準ライブラリのみ。製品起動・配布には Python を要求しない。将来製品に組み込む場合は同じセッション契約を Rust で実装し、OS 隔離を別途検証する。

基準 main: 29305e2b9b9015ac1143966cab004438eed03623。
依存 CLI の試験固定 SHA: ed1553d9c25c4fb749096ff4b6e725c13e1d4816 (#1126、未マージ)。
#1113 の 719e9d694a716d6d84f3dc2b69f4731e6ff3c50e とはファイル範囲が分離されている。

## 使用方法

専用の未作成ワークスペース（親は存在）を指定し、#1126 の CLI をビルドしてから次を実行する。例では失敗・未達報告に応じ、あらかじめ用意した次候補へ進む決定的モック。自然言語の理解や実 LLM の利用ではない。

```powershell
python scripts/ai_cross_call.py --cli target/debug/nodes-cli.exe --plan tests/fixtures/ai_workflow/part.json --workspace test-output --max-calls 4 --seconds 120 --publish
```

--publish を指定しない場合は goals_met までで止め、CAD ファイルを出力しない。Python からは Session.evaluate(candidate) が一候補の実診断を返し、信頼済み呼び出し側で次候補を生成できる。Session.publish() は最後に受け入れた候補だけを再評価・保存する。呼び出し側は固定された goals / save / exports / limits を変更しないこと。並列操作やネットワーク公開はサポートしない。ユーザーの明示的な出力承認は呼び出し側の責務。

- 総呼出数には保存時の再評価も含める。単調時刻期限（候補生成の待ち時間も含む）、累積保持 stdout + stderr、同一候補の再試行、取消ファイル agent-cancel.flag を検査する。
- 既存の論理データ重み上限と出力サイズ上限は各 CLI 呼出で維持。回復可能な失敗のみ次候補へ進み、停止・予算・不明な応答・保存途中の失敗は停止する。
- CLI envelope、終了コード、個別 goal 達成、読み取り専用の無出力、保存前後の metrics、公開一覧とサイズ、native reload / re-evaluation フラグを検証し、ファイル SHA256 を記録する。部分公開や公開後の不一致は成功にせず、調査用にファイルを保持する。自動再保存や上書きはしない。
- JSON report: 候補 SHA256、phase、status、attempts（診断を含む）、artifacts、各呼出の経過 ms と保持応答 bytes、総計、時刻とファイル内容を除いた候補・状態・測定値・制約の sequence_sha256。ファイル SHA256 は個別に記録し、OS 間のバイト一致は主張しない。
- 入力テンプレートと実行ファイルは信頼済みとし、新規グラフ・専用ディレクトリに限定。外部AIからの任意シェル実行なし。OS sandbox、悪意ある子プロセスや第三者による同時ディレクトリ操作、全プロセスツリーの停止、ハード RSS 上限、再起動後の永続予算、厳密な実時間上限は保証しない。直接 CLI 子を kill した場合は一時ファイルや部分公開が残り得る。終了後の cleanup を自動実行しない。
- 出力確認は CLI の契約検証。独立した STL/3MF/STEP の幾何 oracle は既存 #1126/#1113 を利用し、物理造形・安全性の認証はしない。固定候補の試験は一般的な最適化アルゴリズムではない。

## 検証

```
python scripts/test_ai_cross_call.py
```

9件の合成プロトコル試験は Linux コンテナで 9/9 成功（25.466 秒、Python、模擬子プロセス。NODES/Rust/実 LLM の性能測定ではない）。テスト済み blob: supervisor 9664250ab65d0e186764b1a084c1669b6f4ace13、tests 78c6a62249e34b54cbd0073cc8b1314899bcca1a。

専用 CI は supervisor の PR head と依存 CLI の固定 SHA を別々に checkout・照合する。Windows hosted runner の実 CLI で vase / part / lattice を各2回、状態・計測値の再現性を比較し、別の予算枯渇試験も行う。実行報告は実 LLM ではない。既存 Check は独立して main 向け差分を検証する。未実行または失敗は成功に含めない。

## 既存担当への引き継ぎ

- #1126 の exact-head-associated Check 47843087373 は Linux strict Clippy で失敗、Windows skipped。tests/ai_workflow_cli.rs:91 の `chunks_exact(50)` を `as_chunks::<50>().0` に置き換える提案（既存長さ検査を維持）。本PRは他担当のファイルを変更しない。
- #1113 の Check 47843106868 は Linux/Windows 成功。一方 E2E 47843106724 の Windows 実CLIでは vase / ellipsoid / block 成功、catenoid 失敗。合成2OS成功とは別。カテノイドの API 許可等は製品担当へ引き継ぐ。
- 実機 Windows の配布物・OpenCode・GUI 同期、MCP transport、認証済み実 LLM、トークン使用量、実造形は未確認。#1038/#1041 を閉じず、既存の担当PRと統合後に再検証する。
