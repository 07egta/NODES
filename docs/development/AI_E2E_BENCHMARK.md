# AI E2E ベンチマーク (#1041 / #1029)

## 対象と現状（2026-12-07 JST）

初回基準main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`。再監査時のmain: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`（23コミット先行、試験ファイルへの変更なし）。
対象 [#1041](https://github.com/07egta/NODES/issues/1041)、親 [#1029](https://github.com/07egta/NODES/issues/1029)。
[PR #809](https://github.com/07egta/NODES/pull/809) は読み取り専用、[#943](https://github.com/07egta/NODES/pull/943) は隔離グラフ編集・3MF hexのみ（保存/GUI/STLなし）、[#945](https://github.com/07egta/NODES/pull/945) は型付き計画。着手時点ではすべてopen/unmerged。各実差分の対象ファイルを確認し、既存CLI・Graph API・評価器・MCP・永続化・エクスポートの製品コードや依存を変更しない。
現行mainのCLIは build/apply/evaluate/diagnose/validate/export-stl を持つ。既存の [CLI花器検証](../../scripts/validate_cli_vase.py) と [CLI統合テスト](../../tests/cli_workflows.rs) を補完する。花器作成要求は既存の `examples/interop/ai-vase.json` をそのまま利用し、エラー復旧試験のDivideのみ追加する。

## 固定課題 v1（単位mm）

| ID | 初期→変更 | 独立oracle | 備考 |
|---|---|---|---|
| vase | 半径32→36、高さ104、肉厚2.4、110度ねじり、72×40分割 | 11808三角形、高さ104、境界0、幅増加、非ゼロ体積 | 既存花器要求 |
| ellipsoid | 球半径20→25、64×32分割、XYZ倍率1.5/0.75/1 | 閉じた楕円体、頂点の解析式偏差、理論体積との差2%未満、3968三角形（期待値） | 自由曲面のメッシュ表現。NURBS精度の検証ではない |
| catenoid | 半径20→24、extent=1.2、64×32 | 4096三角形、境界128、半径式 r=R cosh(z/R)、高さ2.4R | 既存mathematical fixture。基準mainの制限付きGraph APIの許可対象に数学曲面モジュールが明記されていない。実際のcatalog/buildで拒否されれば不足として記録。許可範囲は本PRで変えない |
| block | 幅20→30、奥行10、高さ12 | 12三角形、体積2400→3600 mm³、境界0、正しい寸法 | 機械部品の単純ブランク |

全課題でDivide(8/1)を追加、初期評価、保存/出力、分母0による失敗の確認、分母2への修正、寸法変更、再読込・再評価・出力を実施する。
実モデル向けプロンプトはMCPのみを許可し、直接ファイル編集/シェル代替は禁止と明記する。基準mainのCLI検証では既存APIが失敗時に原子的に拒否するため、失敗前のプロジェクトと出力先が保持されたことを確認してから修正する。
独立メッシュoracleは有限値、面積、寸法、符号付き体積（閉じた整合エッジの場合のみ）、exact座標溶接による辺の境界/非多様体/向き、ハッシュを算出。自己交差、頂点ファン、局所肉厚、製造可能性、NURBS厳密性の認証ではない。
3MFは単一mmメッシュ、単一build、変換なしのみを検査する小さな開発用oracle。製品codecを再実装しない。未知構造/圧縮サイズ超過/不正なindexを拒否。STLと3MFのbounds/areaを比較し、STLは実CLIで保存グラフを再評価・再出力した三角形集合とも比較する（循環順序/面順序のみ無視、向きは保持）。v1の保存構造を前提にし、今後の形式変更は別担当の仕様に合わせてテストadapterを更新する。

## 実行区分

- **synthetic unit tests**: 作成した偽ログと合成メッシュを使うharness検証。実MCP、実CLI、実AI成功ではない。
- **deterministic_cli**: 本物のnodes-cliを子プロセスとして起動。固定JSON操作。MCP、3MF、GUI、LLMは未実施。トークン消費なしではなく測定対象外。
- **real_opencode**: 本物のOpenCodeの接続確認・非対話runを起動し生ログと成果物を収集。OpenCodeのバージョン/指定model/OS/実行ファイルSHA256/CLI SHA256/構成SHA256/指定NODES commit/経過時間/操作数/観測応答bytes/トークンカテゴリ/幾何値/失敗を記録。合格候補でも `needs_manual_review`。ログとWindows配布バイナリ・GUIを人が照合するまで実機合格ではない。
- source_revisionは呼び出し元の申告で、バイナリと一致することをハッシュだけで証明しない。製品のBUILD-INFOとCI成果物のSHAを照合すること。

Python 3.11+の標準ライブラリのみ。既存の開発用Python validatorと同じ位置づけで、外部クライアント実行・JSONL・ZIP/XML・集計の小規模補助に使用。Rustで専用runnerを作る代替もあるが、製品バイナリを追加せず独立oracleとして試験しやすい方を選択。本体や通常のオフラインCAD利用・配布へのPython依存追加なし。

## 決定的検証

リポジトリルートで実行（PowerShellの例）。
```powershell
python scripts/test_ai_e2e_benchmark.py
cargo build --release --locked --bin nodes-cli
$sha = git rev-parse HEAD
foreach ($case in @("vase","ellipsoid","catenoid","block")) {
  python scripts/ai_e2e_benchmark.py deterministic_cli --case $case --client target/release/nodes-cli.exe --source-revision $sha --output-dir "C:/nodes-bench/cli-$case-01"
}
```
出力先は必ず新規ディレクトリ。Linuxは.exeなし。失敗もreport.jsonを保存し、原則終了コード1。既存 `validate_cli_vase.py` も実行し、既存の期待値との整合を確認する。Rustのfmt/check/strict Clippy/testは既存Checkの対象SHAで別途確認。

## Windows実機・OpenCode測定（統合後）

1. 信頼できるWindows配布物のNODES.exe、nodes-cli.exe、nodes-agent.exeとBUILD-INFO/署名/チェックサムを確認し、版/commit/ハードウェアを記録する。使い捨てVM/専用OSユーザーで、個人ファイルや他MCPサーバーを利用できないようにする。外部モデル通信と費用を明示的に承認する。
2. #1030/#1031/#1032/#1035/#1036/#1039 の統合版で専用GUIテストセッションを起動。対象プロジェクトのみ編集・保存・書き出しを許可し、セッション/パス制限、監査ログを有効化する。
3. OpenCodeの版と公式仕様を確認し、専用のレビュー済みJSON configを作る（通常のglobal configや他プロジェクトの設定には触れない）。v2のMCP設定は `mcp.servers` 以下。使用する版に合わせ、ローカル同梱バイナリと明示セッションの接続のみ許可、shell/read/write/network等の余分なツール/サーバー/プラグインは拒否。許可されたprovider以外は使わない。既存設定のマージやglobal pluginsに注意。プロンプトは権限境界ではない。このrunnerはsandboxではなく、構成の安全性を自動保証しない。
4. 公式CLI `opencode mcp list` と `opencode run --standalone --format json --model ...` を使用。モデル・認証は操作者が準備する（秘密を設定JSON/コマンド/ログに直接記述しない）。各試行は新規ディレクトリ、新規セッション、同一model/version/設定。デフォルトで600秒（最大3600秒）の直接子プロセスタイムアウト。OSサンドボックス/子孫全体の強制停止やファイルサイズの実行時上限ではない。タイムアウト時はVMで残存プロセスを確認する。出力は32MiB読込上限。生ログ・MCP config・パス・モデル応答は秘密を含む可能性があるため、公開前に必ずレビュー/秘匿処理する。
5. 各ケース3回以上を新規試行（失敗も分母に含む）。測定条件の変更時は別グループ。再試行で都合のよい結果のみ選ばない。接続・GUI同期・エラー修正などはMCP監査ログ/画面記録と合わせて照合する。

```powershell
python scripts/ai_e2e_benchmark.py prompt --case vase
python scripts/ai_e2e_benchmark.py real_opencode --case vase --client C:/tools/opencode.exe --nodes-cli C:/nodes/nodes-cli.exe --source-revision $sha --model <provider/model> --reviewed-config C:/bench-config/isolated.json --output-dir C:/nodes-bench/vase-run01
```
`<provider/model>` は実際の指定値で置き換える。GUI連携の作業フォルダ/許可出力先をこの新規ディレクトリに合わせること。設定は操作者が提供し、runnerは新規ディレクトリ内にコピーするのみ。未統合の機能があればfail/欠落証拠として保存し、モックで埋めない。

実行記録: version/connection/opencode等の stdout/stderr、各コマンドの終了コード/時間/bytes、before/after.morph、STL、3MF、report.json。JSONLは既知の `tool_use.part.callID/tool/state` と `step_finish.part.tokens` のみ計測し、未知/欠落のusageはnull。モデル内部の実トークン消費、キャッシュ課金やMCP wire bytesとは異なる。観測済みtool出力のUTF-8 bytesとクライアントstdoutサイズは別指標。使用カテゴリを足して課金額を推定しない。
OpenCodeの新版でイベント構造が変化した場合はparserの対応が必要。実クライアントでの確認なしに互換性を主張しない。
参考: [公式 MCP](https://opencode.ai/docs/mcp-servers)、[CLI commands](https://opencode.ai/docs/cli/commands)、[config](https://opencode.ai/docs/config)（2026-12-07に参照）。

## レビュー・集計

実測合格候補のreport SHA256と操作者のレビューを紐付ける。audit.jsonは
`{"report_sha256":"<sha256>","reviewer":"<reviewer>","checks":{...}}`。
`REVIEW_CHECKS` の全キーに `{"passed":true/false,"evidence":"監査ログの行番号、動画時刻、配布物検証記録等"}` を記録する。単なる「成功」では不可。レビュー者の主張はrunnerが独立認証しない。
```powershell
python scripts/ai_e2e_benchmark.py review --report C:/nodes-bench/vase-run01/report.json --audit C:/nodes-bench/audit.json --output C:/nodes-bench/vase-run01-reviewed.json
python scripts/ai_e2e_benchmark.py summary C:/nodes-bench/vase-run01-reviewed.json C:/nodes-bench/cli-vase-01/report.json
```
exit 2 は人手レビュー待ち。reportを上書きせず別ファイルに出す。同じrun_idの元reportとレビュー済reportを二重計上しない。集計はmode/fixture/commit/model/OS/client SHA/CLI SHA/version/config SHA別、attempts/status/中央値を表示する。実AIのoperator_reviewed_passes_over_all_attemptsは未レビューを分母に含む下限で、決定的CLI成功率とは混ぜない。

追加集計: `measurements` では全試行を分母に各計測値の measured / missing / median / min / max を出す。実OpenCodeのtool calls、tool errors、観測出力bytes、トークン5カテゴリ、モデル実行時間を個別集計し、欠測はnull、実測0は0として区別する。CLIのプロセス起動回数はMCPツール呼出数と混ぜない。形状は初期/変更後/3MF別に集計し、面積、体積、境界・非多様体・方向異常、利用可能な解析式誤差の観測値を表示する（後続検証失敗でも観測値は合格証拠ではない）。異なるOS/CPU情報の試行は分離するが、同型CPUでも実機や負荷が同一とは証明しない。合成テストのmodeや、実OpenCodeの未レビューpassなど不正なmode/statusは集計から拒否する。

## 評価レポート（初回・未測定）

| 項目 | 状態 |
|---|---|
| 固定課題・独立oracle・ログ解析・レビューゲート | 実装、検証待ち |
| synthetic harness | 旧head `cfc206502ab02310a0e248f9a7f3435dba2efdda` の9テストは [Ubuntu/Windows CI成功](https://github.com/07egta/NODES/actions/runs/47824679431)。集計用2テスト追加後は新headで再検証が必要 |
| CLI実行ベースライン | 未測定（この環境にはRust/Cargoなし、直接clone不可） |
| Windows配布物・OpenCode実クライアント | 未測定（実機/クライアント/認証なし） |
| GUI同期、保存/3MFの統合 | 未検証、関連PR依存 |
| AI成功率・操作回数・時間・トークン消費・形状品質 | 実測値なし。ゼロや成功とみなさない |
| #1029 | open維持。全子Issue/ exact-SHA CI / Windows実機の全受入条件達成時だけ閉じる |

このPRは試験基盤の先行実装。結果を実測で埋め、レビューを完了するまでは製品の統合完了としない。


## 事前登録した実機試行・証拠の再照合

4課題×3試行以上の計画を先に作成し、欠落した試行を成功率の分母から消さない。
```powershell
$sha = git rev-parse HEAD
python scripts/ai_e2e_benchmark.py plan --source-revision $sha --model provider/model --trials 3 --output-dir C:/nodes-bench/suite-01
```
出力ルート直下の `vase-01` ～ `vase-03`、`catenoid-01` ～ `catenoid-03`、
`ellipsoid-01` ～ `ellipsoid-03`、`block-01` ～ `block-03` を各実行の
`--output-dir` に指定する（ディレクトリは runner が新規作成）。各試行の GUI セッション、
許可出力先、OpenCode の構成は別途操作者が準備・照合する。構成のセッション/パスは
試行ごとに変わり得るため、個々の構成ハッシュを保持し、同等の権限・モデル設定かを人がレビューする。

候補レポートには生ログ、構成、保存グラフ、STL/3MF、再出力 STL の SHA256 を記録する。
レビュー時はファイルの欠落・改変、コマンド記録、ログから再計算したテレメトリ、
独立形状検査、再出力照合を再確認する。以前の manifest なしレポートは新しい受入ゲート
では再測定が必要。レビュー済み JSON を各試行の `reviewed.json` として保存する。
```powershell
python scripts/ai_e2e_benchmark.py suite --directory C:/nodes-bench/suite-01
```
suite は計画 SHA/model/Windows/課題の一致、run ID の重複、候補の実行環境の一致、
原本とレビューの対応をチェック。missing/invalid/failed/needs_manual_review/
reviewed_pass/reviewed_fail を分離し、計画全試行と記録済み試行の両方を分母に出す。
全試行記録・レビュー完了の `complete` と全試行合格の `all_reviewed_pass` は別。
後者だけ exit 0 とする保守的なローカルゲートであり、Issue の自動closeは行わない。
事前登録日時、実機由来、レビュー者の身元、計画外試行の不存在までは証明しない。
生ログ・構成は認証情報や個人パスが含まれ得るため、このゲートから自動アップロードしない。

本追加の合成テストは実機実測ではない。公開レポートは個別に秘匿・レビューし、元の
証拠ハッシュを保持したまま安全な公開用要約を別途作成する。


## CI による実 CLI ベースライン（実 AI ではない）

PR専用workflowの `Windows hosted deterministic CLI (not OpenCode or GUI)` は、
合成テスト合格後に対象PR headを明示的にcheckoutし、既存Checkと同じRust toolchainで
`cargo build --locked --bin nodes-cli` を実行する。既存CheckのWindowsキャッシュを
読み取りのみで再利用する。全4課題を実CLIで試し、失敗も収集し、1件でも失敗すれば
ジョブは失敗する。Windows hosted runner・dev profileの機能ベースラインであり、
配布ZIP、実機GUI、OpenCode、MCP、トークン、release性能の合格証拠ではない。
カテノイドの許可不足など未統合機能がある場合は赤のまま記録する。
成果物は決定的なfixtureのみ（実AIのログ・構成・認証情報はアップロードしない）。
既存Checkのfmt/check/strict Clippy/testは別ジョブとして確認する。
今回のworkflowのcheckoutはPR head SHAを明示しており、従来の既定merge SHAと区別する。
