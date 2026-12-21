# 通常 CAD / ノード / AI 実機 E2E — #1068, #1050, #208

## 基準と監査

2026-12-07 取得 main: [db4e2d07ffa13e790e50d19e52a29ba082d2fdcd](https://github.com/07egta/NODES/commit/db4e2d07ffa13e790e50d19e52a29ba082d2fdcd)。これは調査基準であり、テスト実行 SHA ではない。#1050 の全子 Issue、#1068、#208 は閉じない。

- 現行 main の src/persistence.rs、src/main.rs、docs/CLI.md、docs/USER_GUIDE_JA.md、docs/VERIFICATION.md、docs/WINDOWS_RUNTIME.md、Check、tests/ux_tests.rs、既存 GUI/STL 検査を確認。過去の Linux GUI・Windows 起動・自動テストの記録を今回の実機合格に転用しない。
- [#1014](https://github.com/07egta/NODES/pull/1014)（DPI/UI、#208 関連）、[#1016](https://github.com/07egta/NODES/pull/1016)（セッション限定レイヤー）、[#1017](https://github.com/07egta/NODES/pull/1017)（カメラ）、[#1018](https://github.com/07egta/NODES/pull/1018)（生成元ノード単位の選択）、[#1021](https://github.com/07egta/NODES/pull/1021)（ノードプロパティ）、[#1106](https://github.com/07egta/NODES/pull/1106) / [#1124](https://github.com/07egta/NODES/pull/1124)（コマンド）を調査時点で未マージと確認。#1106 はノード追加型の代表操作であり、ノード0の独立CADの代替にはならない。
- [#1159](https://github.com/07egta/NODES/pull/1159) / #1049: docs/development/ISSUE_1049_E2E.md の native integration gate、数値・順序・100〜10000 ノード測定を再利用する。
- [#1113](https://github.com/07egta/NODES/pull/1113) / #1041: docs/development/AI_E2E_BENCHMARK.md、scripts/ai_e2e_benchmark.py の real_opencode/review/summary と inspect_stl を再利用する。#1041 の既存 block は単純ブランクであり、本課題の独立 CAD セッション/穴/フィレットの証拠ではない。統合後に同じセッション向けケースを担当者と追加し、同じ run の reviewed report を添付する。別のトークン解析・ベンチマーク・MCP実装は追加しない。
- #276 の全体性能計測も別担当。ここでは人が通常 CAD を操作した経過時間と GUI プロセスの累積ピークのみ記録し、#1049/#1041 の計測と混ぜない。

## 実行可能な検証基盤

`tests/fixtures/cad-native-e2e/scenarios.json` は 23 ゲートの手順、依存 Issue、独立期待値、必須成果物を定義する。製品の保存形式やコマンド名を推測して実装しない。現時点の基盤は**手動実機操作＋機械的証拠検査**であり、GUI 自動操作・画面認識による実行器ではない。

`scripts/cad_native_e2e.py` は init/plan/record/check/stl-oracle を提供。途中失敗も保持し、pass に必要な測定値・証拠を満たさない場合 invalid とする。動画の実内容や人手計測の正しさは独立認証しない。Python 3.11+ 標準ライブラリのみ、開発・QA 専用。Rust 製品・配布物・既存テスト計測・共通 CI に依存を追加しない。

### 独立オラクル（mm、mm³）

| 課題 | 操作 | 許容値・期待値 |
|---|---|---|
| 箱 | 40×30×20 → 50×30×20 | 24000 → 30000、外形±0.001mm・体積±0.1mm³ |
| 自由曲面 | 3本の二次非有理 Bezier 断面を Loft、中央断面変更 | t=.5 の点は (120,0,10), (120,20,15), (120,40,5)。中央変更後 (120,20,20)。表面への距離≤0.001mm、端点も一致、精密な開曲面 |
| 穴付き部品 | 60×40×12 の箱、半径5の貫通穴 | 28800−300π ≈ 27857.5222、±0.5mm³ |
| フィレット | 穴から遠い垂直外辺1本、半径2、全高12 | 28800−300π−12(4−π) ≈ 27847.2213、±0.5mm³。断面で正接・貫通穴・閉性 |
| Undo/Redo | 箱 50→55→Undo→Redo→Undo | 55→50→55→50、失敗/取消時の不変性 |
| 混合設計 | 参照箱 52、Bake品54、AIが元箱56 | 永続ID、別形状と上流の不変性、参照結果56、再起動後の一致 |

曲面断面点は二次 Bernstein 式から計算した期待値で NODES から生成した正解ではない。中間断面を通らない Loft モードは別のモデルとして扱い、この課題の合格にしない。制御曲線は保存前に必要に応じ非表示/構築用レイヤーへ移す。solid_count/surface_count は成果物の独立立体と曲面を数え、断面曲線は別途記録。体積の正しさだけで有効B-repや接線連続を保証しない。STL は別の近似許容差を使用し、曲面は STEP で検証する。STL は正向きの閉じた有効メッシュと穴の断面観察を別々に確認（自己交差・全製造適性は範囲外）。

## Windows 実機手順

1. 専用ユーザー・新しい作業フォルダで、使用する通常配布版の NODES.exe / nodes-cli.exe / nodes-agent.exe、BUILD-INFO、配布物チェックサム/署名・CI artifact を照合する。公開に秘密や個人データを含めない。対象 SHA を明示する。既存 [Windows runtime](../WINDOWS_RUNTIME.md) の startup-check は起動診断としてのみ使い、通常GUIの代用にはしない。
2. 実機の Windows 版、NODES版、GPU/ドライバ、CPU/RAM、DPI、画面解像度、入力機器、build profile を記録する。通常起動のノードなし CAD から始め、同じ作品を保存し、ノード/AIへ移行する。自動生成のノードが1つでも必要なら direct gate は fail または unverified（理由を記録）とする。
3. 各段階の動画（アプリ領域のみ、開始〜終了）・スクリーンショット・数値測定ログを採取。ファイル名、動画時刻、実際に入力した日本語/英語のコマンド、対象 ID、操作順序、成功/失敗メッセージを記録。起動・保存・再起動を含む。#208 の既存チュートリアル/リルート/右クリック/ワイヤ/ギャラリー/整列は別の使い捨てノード作品で確認し、混合作品を汚さない。通常DPIと150%/200%を可能なら別runで比較。撮れない機能は理由を書き、再現可能な不具合は個別IssueとPRの証拠にリンクする。
4. 同一Windowsプロセスの経過時間と累積PeakWorkingSet64を記録する。起動し直したら PID をログに明記する。操作者の作業時間は製品計算時間と区別し、動画撮影負荷を明記。shared/mixed のAI/グラフ計測は上記の既存担当のレポートを添付。安全な権限・専用GUIセッション・同一revision・許可出力先を利用し、直接ファイル編集/シェルでの代替は不可。
5. STEP/STL は選択した各作品だけ書き出し、独立ツールで読み直した計測ログ・寸法・単位・精密型・穴の断面証拠を保持。STL検査は統合後に下記の stl-oracle を使用する。未統合なら明記して未検証のままとする。
6. 同一SHAで #1049 のネイティブレポートと #1041 の実 OpenCode のレビュー済レポートを取得。AIの report.json と動画/MCP監査ログから同一ドキュメント・セッション・コマンド経路を照合。ホスト版や合成レポートを実機の代わりに使わない。

PowerShell（新規の試験ディレクトリ、個人作品を使わない）:

```powershell
$sha = git rev-parse HEAD
$run = "C:/nodes-qa/cad-run-01"
python scripts/cad_native_e2e.py init $run --source-sha $sha --mode physical_windows --version "実際の版" --machine "実際のCPU/RAM/GPU/DPI/driver/profile" --binary C:/nodes/NODES.exe --build-info C:/nodes/BUILD-INFO.txt
python scripts/cad_native_e2e.py plan
# 通常起動（他のNODESプロセスと区別）
$p = Start-Process C:/nodes/NODES.exe -PassThru
$timer = [System.Diagnostics.Stopwatch]::StartNew()
# 画面収録し、startup の操作を実際に行う
$timer.Stop()
$p.Refresh()
$elapsed = $timer.Elapsed.TotalSeconds
$peak = $p.PeakWorkingSet64
# 操作者が取得した video.mp4 / startup.png と観測値を $run に置く
# 以下のJSONは観測の形式例。実際に観測した値以外を書かない
# {"node_count":0,"cad_mode":true,"normal_launch":true,"unit":"mm"}
python scripts/cad_native_e2e.py record $run startup --status pass --reason "動画時刻と操作ログへの参照" --observations "$run/startup-observed.json" --artifact video=video.mp4 --artifact screenshot=startup.png --duration-s $elapsed --peak-bytes $peak
# 機能未統合の記録例
python scripts/cad_native_e2e.py record $run box_create --status unverified --reason "独立CADコマンド未統合"
# 統合後：#1041 の inspect_stl をそのまま呼ぶ
python scripts/cad_native_e2e.py stl-oracle $run --box box.stl --part part.stl
python scripts/cad_native_e2e.py check $run
```

上記の未統合例は仮の記録であり、現在の実機結果ではない。pass の観測JSONの全キー・成果物roleは plan を参照する。ファイルは相対パス指定、別roleに同一内容を流用しない。複数ゲートで同じ連続動画を使う場合は時刻を分けて指示可。review は独立レビュアーが manifest SHA256、配布物照合の根拠、全ゲートの passed/evidence を記録する（秘密を含まない）。

```json
{
  "manifest_sha256": "check の値",
  "reviewer": "実際のレビュアー",
  "package_provenance": "配布物SHA256とCI artifact/BUILD-INFOの照合記録",
  "checks": {
    "startup": {"passed": true, "evidence": "動画00:00–00:42、実機情報、操作ログ"}
  }
}
```

上は形式例であり全ゲートが必要。review.jsonを作成後 `python scripts/cad_native_e2e.py check $run --review "$run/review.json"`。0=物理Windowsと申告された、全ゲートの証拠構造および人手レビューが揃った候補。2=不足・未検証・synthetic。1=読込等のエラー。レビューは認証/署名ではなく、親Issueの自動クローズは絶対に行わない。単一操作者・単一書込プロセスの運用。確定済のpass/failは上書きせず、新しいrunで再試行。途中で中断したrunも残す。動画・ログ等はPR/Actions成果物に秘密を除いて添付し、証拠のSHAを維持する。

## Rhino 公開仕様比較

McNeel 公式 Rhino **8** Help を 2026-12-07 に参照。Rhino 9 の実装/動作や Grasshopper 2 の互換性を推測しない。以下は同等の利用目的であって性能や内部実装の等価性ではない。

| 操作 | 公開仕様 | NODES 受入確認 |
|---|---|---|
| 箱・寸法 | [Box](https://docs.mcneel.com/rhino/8/help/en-us/commands/box.htm) は底面の2隅と高さ。 [Scale1D](https://docs.mcneel.com/rhino/8/help/en-us/commands/scale.htm) は単一方向の寸法変更 | box_create / box_edit |
| 自由曲面 | [Loft](https://docs.mcneel.com/rhino/8/help/en-us/commands/loft.htm) は順序付き断面曲線、スタイル/再構築設定。 [History](https://docs.mcneel.com/rhino/8/help/en-us/commands/history.htm) は入力更新に対応するコマンドが限定される | surface_create / surface_edit、同じ公差・断面を指定 |
| 穴・接線フィレット | [Boolean solids](https://docs.mcneel.com/rhino/8/help/en-us/seealso/sak_boolean.htm) の Difference は体積差、[FilletEdge](https://docs.mcneel.com/rhino/8/help/en-us/commands/filletedge.htm) はエッジ間接線面・トリム/結合・半径設定 | part_hole / part_fillet、同じ半径・対象辺 |
| 選択・レイヤー | [Select](https://docs.mcneel.com/rhino/8/help/en-us/commands/select.htm)、[Layer](https://docs.mcneel.com/rhino/8/help/en-us/commands/layer.htm) の所属・表示・ロック・色 | selection_layers |
| 履歴 | [Undo/Redo](https://docs.mcneel.com/rhino/8/help/en-us/commands/undoselected.htm) は形状操作を戻す/やり直す。ファイル操作やビュー変更は別 | history（形状・取消の原子性のみ） |
| 保存と出力 | [Save](https://docs.mcneel.com/rhino/8/help/en-us/commands/save.htm) と [Export](https://docs.mcneel.com/rhino/8/help/en-us/commands/export.htm) はモデル保存・選択書き出しを区別 | save_reload / export、.morphと.3dmは同一形式ではない |
| 同一文書のノード・AI参照 | 今回参照した Rhino Help だけでは NODES 固有の MCP セッション/共通APIと同等の契約を確認できない | node_reference / bake / ai_same_session は NODES 独自要件、Rhinoと同一機能と主張しない |

Rhino 実測: 未実施。Rhino を使える場合、同一ハードウェア、リリース版、単位mm・絶対公差0.001mm、同じ形状/フィレット/メッシュ設定で各課題を独立新規ファイルから行う。操作手数、経過時間、ピークメモリ、成功/失敗、実際の版/ログ、設定/出力の違いを別レポートに記録する。比較不可能な条件は N/A。比較結果がない状態で互換性や速度優位を主張しない。

## 初回検証台帳

| 項目 | 現状・失敗/未検証理由 |
|---|---|
| 基準mainと関連PR | 調査済（上記SHA・リンク） |
| シナリオ・検査・合成回帰 | 作成。テスト実行はCIまたは実行環境で確認 |
| 23ゲートの実機記録 | **0/23 実行済**。物理 Windows / GUI / 配布物が利用できない著者環境 |
| 通常CAD、永続オブジェクト、混合操作、AI | #1061〜#1067、#1032/#1033/#1036 等の統合・実機証拠待ち。未検証 |
| #208 スクリーンショット | 0/6 機能を新規撮影。過去画像で代用しない |
| Rhino | 公開仕様の比較のみ。版付き実測なし |
| fmt/check/strict Clippy/test | ローカル環境に cargo/rustfmt なし、実行していない。既存 Check で対象SHAの結果を取得する |
| #1049/#1041/性能 | 関連PRは調査時未マージ。数値・成功率・トークン・時間・メモリは未測定 |
| #1050/#1068/#208 | open のまま。全子Issueと実機/CI受入条件が確認されるまで完了扱いしない |

```sh
python3 scripts/test_cad_native_e2e.py
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

合成テストは証拠検査のロジックのみで、実GUI、カーネル、外部AI、ファイルcodecの合格にはならない。

## 再監査: 上流・CI の証拠構造と GUI 計測

既存 Draft PR #1174 を継続する。基準 main は上記 SHA のまま（再取得時一致）。合成テストだけでは実機の成果を証明できないため、次の検査を追加した。

- `shared_1049`: #1159 の文書の8 native integration gatesを再利用する。上流の安定したJSON schemaがまだないため、**既存レポートの手動索引**のみ定義する。報告値を生成したり再計測したりしない。upstream_report の JSON: schema=1, issue=1049, source_sha=対象SHA, mode=physical_windows, reviewer, report_reference, checks。checks は `independent_outputs`, `ordered_fanin`, `error_repair_cancel`, `undo_redo_cluster`, `native_save_reload`, `real_ghx`, `real_cli_mcp`, `native_load_measurement` の8キーで、各値は `{"passed":true,"evidence":"実際のログ/レポート/動画の参照"}`。欠落・異なるSHA・不合格は invalid とする。上流が機械可読な形式を公開したら担当者と調整する。
- `shared_1041`: #1113 の review済み real_opencode report v1 をそのまま利用する。元reportのハッシュ、11レビュー項目、クライアント/モデル/run ID、ツール呼出・トークン5分類・経過時間を検査する。さらに `ai_same_session` が合格していない場合は invalid。#1041 の既存4課題は通常CAD同一セッションの証明ではないので、レビュアーは同じ作品/セッションのログと動画の対応を必ず確認する。
- `quality_ci`: quality_log と ci_reference はログ本文を置き換える新しい CI ではなく、同一対象SHAでの実ログへの索引JSON（両方 schema=1, source_sha=対象SHA）。quality_log の commands は上記4つの完全な cargo コマンド文字列をキーにし、各値は tested_sha, exit_code=0, evidence。ci_reference の jobs は linux/windows の2キー、各値は workflow="Check", run_id（正整数）, conclusion="success", tested_sha, evidence（checkout ログへの参照）。PRのhead_shaではなく**実際のcheckout SHA**を記録する。現行 Check は pull_request で merge SHA を使うため、head と異なる結果を流用してはならない。対象と一致する merge commit で検証するか、対象headで別途明示実行する。
- direct/mixed/legacy_ui の各GUIゲートに operator wall time と process peak working set を記録する。check結果には各ゲートの値とphase別の measured/missing/min/max、status_counts を出す。失敗時に測れた値も残す。未測定は null（0と区別）で、累積プロセスピークを操作ごとの増分として合算しない。#1041 のAI時間と#1049のグラフ負荷時間は別レポートの値を参照する。
- いずれの索引も人手レビューのための構造検査であり、GitHub上の証拠や物理機種・動画・MCP通信を自動認証するものではない。shared_1041 も同一セッションの暗号学的認証ではない。新しい厳格な条件を満たさない旧記録は合格にしない。

追加の合成回帰8件: 上流のSHA/チェックリスト不一致、AI汎用報告と同一セッションの区別、AIレビュー欠落、CI checkoutの不一致、strict Clippy失敗、GUI計測欠測と失敗時値、mixedの計測必須。実機は引き続き 0/23、#208 は 0/6、Rhino実測なし。親Issueは自動クローズしない。

### AI 同一セッション証拠の関連付け

`shared_1041` は追加で `session_link` を必須にする。これは独自ベンチマークではなく既存報告と実機操作の索引である。schema=1, source_sha, upstream_run_id（#1041 reportのrun_id）, upstream_report_sha256, native_mcp_log_sha256, native_project_sha256, native_video_sha256, session_ref, document_ref, reviewer, evidence をJSONで記録する。SHA256は実際に添付する各ファイルをハッシュ化した値であり、別run/別作品の使い回しを検出する。session_ref/document_refは秘密を含まない一貫した参照（必要に応じ匿名化）とし、evidenceには動画時刻、MCP監査ログの該当箇所、同じrevisionでの編集・再読込を示す対応を記録する。アクセストークン・APIキーは保存しない。内容が本当に同じセッションかは引き続き人手レビューで判定する。

追加合成回帰1件（計22件）: 上流run ID・ネイティブ作品ハッシュの不一致を拒否。fixtureを更新したため既存manifestのfixture_sha256が違う場合は新規runを作成する。実機は未実施。
