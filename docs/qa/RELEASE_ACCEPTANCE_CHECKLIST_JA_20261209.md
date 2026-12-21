# 正式配布の独立品質受入チェックリスト — Windows / 日本語

初版観測日: 2026-12-09 JST。基準 main: [ce63f51c848f4d91eea199396165a292f2e11f2d](https://github.com/07egta/NODES/commit/ce63f51c848f4d91eea199396165a292f2e11f2d)（#1839 の merge commit, 10:52:37 UTC）。**判定 HOLD（正式配布の承認なし）**。

これは製品・配布物の受入判定表であり、統合計画、機能実装、マージ許可ではない。他の99件を含む未統合PRの完了を仮定しない。実際に配布する候補を再評価できる形式にする。毎回、候補の完全SHA・バイナリハッシュ・実機構成を固定し、別SHAの実測を流用しない。

## 1. 判定ルール

- **達成**: この行の合格条件を満たす、対象SHAと環境に結び付いた再現可能な証跡がある。
- **未達**: 対象SHAの実測が条件外、または実装・仕様上の明示された制限と要求が矛盾する。どちらかを記録する。
- **未検証**: 未実行、環境なし、計測欠落、CI未完了/取消、別SHAの結果のみ、比較oracleなし等。失敗と成功のいずれにも数えない。
- 静的検査、CI、CLI実行、GUI実機、外部ツール比較、実機造形は別の証拠種別。テストファイルの存在は成功ではない。ヘッドレス評価時間は起動・FPSではない。
- A01–A08, A10–A15 は正式配布の基本ゲート（A12は外部AI連携を正式機能として広告する場合に必須、非提供なら明記し機能範囲から外す判断をオーナーが記録）。A09は完全GH互換を名乗るための追加ゲート。限定対応を明示する配布でもA08は必須。判定保留・既知の制約・対象外は隠さない。
- 下記の試行回数、メモリ余裕、公差、試験シナリオは本チェックリストの**提案判定条件**であり、既に合意された製品仕様ではない。起動1秒以内、60 FPS、16GB、Windows/日本語優先は依頼の目標。対象外の変更や既存テストの置換は行わない。

## 2. 初版受入結果（基準SHAのみ）

| ID | 領域 / 合格条件 | 判定 | 2026-12-09観測・不足している証跡 |
| --- | --- | --- | --- |
| A01 | 品質CI: Linux/Windows Check の必須ジョブ全成功、対象checkout一致 | 未検証 | Check 48285624337 pending、ジョブ一覧空。実行結果未確認。 |
| A02 | Windows配布: 同一SHAのGUI/CLI x64 release、ZIP展開、SHA-256/BUILD-INFO照合、依存とライセンス記録 | 未検証 | 現行workflowに両バイナリビルド/包装手順あり。同SHAの成功artifact・実機起動未取得。 |
| A03 | オフライン/初回: 新規ユーザープロファイルから既知のVC++ runtime条件だけで基本操作・正常終了、Rhino等の追加依存なし | 未検証 | READMEとWINDOWS_RUNTIMEに設計と制限の記述。Windows 11実機なし。 |
| A04 | 日本語UI: 日本語メニュー・ヘルプ・エラー、IME確定/取消、ファイル名とパス、100/150/200% DPIで必須操作可能 | 未検証 | 日本語ガイドあり。#1953 等は未統合候補。実入力/画面検査なし。 |
| A05 | 起動: 通常起動から入力受付まで1,000ms以内（定義・反復条件は§4） | 未検証 | 初回起動の実測なし。ヘッドレス/first visible windowの値で代用不可。 |
| A06 | 描画: Intel Arc内蔵GPU、実提示FPS平均60以上、p95フレーム間隔16.67ms以下（§4） | 未検証 | #1839は統合済みだが測定プロトコル・比較器のみ、Windows Arc実測なし。 |
| A07 | RAM 16GB: 代表/大規模作品の評価、編集、保存、閉じる操作をOOM・クラッシュなく完了、メモリ基準§4 | 未検証 | 物理16GB環境・計測なし。CI runnerは代替不可。 |
| A08 | 限定GH互換: 公開対応範囲の数値/Tree/ポート/複数出力・GHXの期待値一致、非対応は明示的拒否 | 未検証 | data_tree/grasshopper/multi_output等のテストソース、限定GHX CLI入口あり。現SHA実行・GH oracleなし。 |
| A09 | 完全GH互換を名乗れること（GH binary/全標準機能・往復、GH1/GH2別のoracle） | 未達 | docs/CLI.md に GH binary と完全互換は未対応と明記。仕様上の制限であり、今回の実行失敗ではない。 |
| A10 | 通常CAD: 作図→選択→移動→取消/Undo/Redo→Bake元グラフの保持→保存→再開、独立オブジェクトの座標/属性一致 | 未検証 | src/baked.rs、CAD関連テスト/複数のDraftあり。通し操作・通常CADの完全な可用性は未確認。 |
| A11 | AI基本連携: 制限付きGraph API/CLIの実操作、catalog・build/apply/evaluate、失敗時元ファイル保持 | 未検証 | docs/CLI.md と tests/cli_workflows.rs が根拠。現在のCLIを実行していない。 |
| A12 | 外部AI: 公開済みMCP/OpenCode等の接続、能力一覧と実操作の整合、編集・復元・切断、未対応を明示 | 未検証 | READMEには一般MCPサーバー未完成の記載。#1113等のDraftの成功を仮定しない。接続・実機証跡なし。 |
| A13 | 保存: native作品（ノード/Tree/複数出力/独立CAD/属性）を日本語パスで保存→終了→再開、原本/失敗保全 | 未検証 | persistence/Windows path等のテストあり。A15は構造検査のみで読込・往復未確認。 |
| A14 | 3Dプリント: 既知寸法の閉じたメッシュをSTLに出力し独立検査・外部スライサーで確認、非対応/不正入力を拒否 | 未検証 | 既存CLI花器手順とSTLテストあり。対象SHAで再生成・スライサー未実行。3MFは別形式の検証が必要。 |
| A15 | 同梱番号付きサンプルの静的整合性: 01–14全件JSON、schema=1、ID一意、数値参照先が存在、各1 Output | 達成 | 今回の固定SHA上で14/14、82ノード、70数値接続、欠落0、重複0、Output 14。§3の範囲のみ。 |

集計: 15行中 **達成1 / 未達1 / 未検証13**。A09は完全互換の制約。A15以外の基本ゲートを達成とはしない。CIと実機の裏付けが不足し、正式配布はHOLD。既存の開発版配布を削除したり既存PRを閉じたりはしない。

### CIと歴史的証拠の区別

| 対象 | 観測 | 判定への使用 |
| --- | --- | --- |
| 固定main [Check 48285624337](https://github.com/07egta/NODES/actions/runs/48285624337) | push, pending, conclusionなし、取得ジョブ0 | A01未検証 |
| 固定main [auto-merge 48285624381](https://github.com/07egta/NODES/actions/runs/48285624381) | cancelled | Checkの代用不可 |
| [Check 45916077764](https://github.com/07egta/NODES/actions/runs/45916077764) | README記載、25f981bのLinux523/Windows521成功 | 過去の参考値、現mainの測定値ではない |
| [Check 45857217255](https://github.com/07egta/NODES/actions/runs/45857217255) | docs/CLI.md記載、c44a897aのCLI回帰を含む旧結果 | 過去の参考値 |
| 本チェックリストのDraft head | PR作成後に別途コメントへ記録 | mainのCheckと別。文書差分のCIで実機合格としない。 |

観測方法: GitHubのコミットSHA指定 Actions run 検索（event=push/pull_request）とjob一覧。対象mainのpull_request event結果0。実際のcheckoutログは取得できず、結論を推定しない。実行環境はLinux x86_64、gitは存在するが GitHubへの git ls-remote はDNS解決失敗、cargo / pwsh はPATH上になし。Windows/Intel Arc/Rhino/GH/スライサー・実機造形を実行できない。これは製品の失敗ではなく今回の検証制約。

## 3. 今回実施した静的検査（A15）

固定SHAのGitHub Contents APIから各 .morph のUTF-8内容を取得し、JavaScriptのJSON.parseで個別に検査した。トップレベル tests/ は162エントリ（.rsファイル160、ディレクトリ2）を取得。これはファイル数でありテスト実行件数ではない。

| 作品 | ノード数 | 数値参照数 | 欠落参照 | ID重複 | Output |
| --- | ---: | ---: | ---: | ---: | ---: |
| 01 | 3 | 2 | 0 | 0 | 1 |
| 02 | 4 | 3 | 0 | 0 | 1 |
| 03 | 4 | 3 | 0 | 0 | 1 |
| 04 | 2 | 1 | 0 | 0 | 1 |
| 05 | 4 | 3 | 0 | 0 | 1 |
| 06 | 6 | 5 | 0 | 0 | 1 |
| 07 | 7 | 6 | 0 | 0 | 1 |
| 08 | 8 | 7 | 0 | 0 | 1 |
| 09 | 8 | 7 | 0 | 0 | 1 |
| 10 | 9 | 10 | 0 | 0 | 1 |
| 11 | 3 | 2 | 0 | 0 | 1 |
| 12 | 4 | 3 | 0 | 0 | 1 |
| 13 | 9 | 8 | 0 | 0 | 1 |
| 14 | 11 | 10 | 0 | 0 | 1 |
| 合計 | 82 | 70 | 0 | 0 | 14 |

全件 schema_version=1、inputsの値は全て旧形式の数値参照。ポート型、循環、評価、幾何、保存後の一致はこの検査の対象外。04は曲線作品でありSTL出力成功を期待しない（examples/README.md）。13/14はG-code系作品で実機造形を保証しない。

再現用の PowerShell 7 相当手順（本環境ではPowerShell自体は未実行、同条件の静的JS検査を実行済み）。必ず固定checkoutのrootで実行する。

```powershell
$rows = 1..14 | ForEach-Object {
    $path = 'examples/{0:00}.morph' -f $_
    $p = Get-Content -Raw -LiteralPath $path | ConvertFrom-Json -AsHashtable
    $nodes = @($p.graph.nodes)
    $ids = @($nodes | ForEach-Object { $_.id })
    $dup = $ids.Count - @($ids | Sort-Object -Unique).Count
    $refs = @($nodes | ForEach-Object {
        if ($null -ne $_.inputs) { $_.inputs.Values }
    })
    $missing = @($refs | Where-Object { $_ -notin $ids }).Count
    $nonNumeric = @($refs | Where-Object {
        $_ -isnot [long] -and $_ -isnot [int] -and $_ -isnot [double]
    }).Count
    $outputs = @($nodes | Where-Object { $_.kind -eq 'output' }).Count
    if ($p.schema_version -ne 1 -or $nodes.Count -eq 0 -or $dup -ne 0 -or
        $missing -ne 0 -or $nonNumeric -ne 0 -or $outputs -ne 1) {
        throw "Static sample check failed: $path"
    }
    [pscustomobject]@{File=$path; Nodes=$nodes.Count; Refs=$refs.Count;
        Missing=$missing; DuplicateIds=$dup; Outputs=$outputs}
}
$rows | Format-Table
$rows | Measure-Object -Property Nodes,Refs,Missing,DuplicateIds,Outputs -Sum
```

将来schemaが変わった場合は適切な検査を追加し、旧schema向けの本手順を全形式保証として使わない。

## 4. 再現手順（未実行の実機受入を含む）

### A01–A03: 候補固定・ビルド・配布

新規の作業コピーで以下を実行し、既存作品を変更しない。将来の候補ではSHAを置き換え、結果を新しい記録として残す。

```powershell
git clone https://github.com/07egta/NODES.git nodes-acceptance
Set-Location nodes-acceptance
$sha = 'ce63f51c848f4d91eea199396165a292f2e11f2d'
git checkout --detach $sha
if ((git rev-parse HEAD) -ne $sha) { throw 'Wrong checkout' }
if (git status --porcelain) { throw 'Dirty checkout' }
rustc --version --verbose
cargo --version
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo build --release --locked --bins
Get-FileHash target/release/NODES.exe,target/release/nodes-cli.exe -Algorithm SHA256
gh api "repos/07egta/NODES/actions/runs?head_sha=$sha&event=push"
```

各コマンドの終了コードとログを個別に保存し、非0ならその工程は未達。CIでは [windows.yml](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/.github/workflows/windows.yml) のLinux fmt/check/clippy/test/build、Windows test/build/packageを確認。runとcheckout SHA、job/step終了状態を確認（PRの合成merge SHAとPR headの区別も記録）。Windows x64 ZIPは同SHAのBUILD-INFO.txt、同梱2 exeのハッシュと依存記録を照合。新規Windows 11ユーザーで展開し、[WINDOWS_RUNTIME](../WINDOWS_RUNTIME.md) のVC++ v14 x64再頒布条件を満たして両exeを確認。ローカルでネットワークを切断し、作品作成・保存・再開・STL出力を完了、正常終了を確認。接続済み外部AIはオフライン対象外。配布候補そのものの検証を必須とする。実行ファイルの有無のみでは合格させない。

### A04: Windows日本語の人手確認

日本語ロケール、100/150/200% DPI、1366x768と1920x1080、標準テーマで同じ操作を行う。メニュー、ノード検索（日本語名・英語別名）、数値入力、IME変換/確定/取消、エラー表示、ヘルプ、名前に日本語と空白を含む作品の保存/再読込、未保存確認をチェック。表示欠落/文字化け・誤操作・必須機能の到達不能があれば失敗。スクリーンショットと入力手順、DPI・ロケールを記録。英語ノード別名や外部ライブラリの診断など仕様上残る英語は個別に記録。

### A05–A07: 性能、Windows実機

共通: Windows 11、物理RAM 16GB、Intel Core Ultra/Arc内蔵GPUを優先。OS build、CPU/GPU、ドライバー、RAM、電源モード、AC有無、解像度、DPI、Hz、温度/負荷、候補SHA、exeと作品のSHA-256、三角形数/ノード数を記録。別環境は参考値として別表にし、16GB/Arcの合格に使わない。Release binaryの通常動作で計測、デバッグ計測と分離。

- **起動 A05**: プロセス生成要求から、通常ウィンドウの表示に加え、ノード検索等の実入力が受け付けられて描画に反映されるまでをETWまたは同一時刻基準の高速度録画等で測る。初回プロファイル、再起動後のcold（別ブート3回）、warm（同じ条件10回）を分ける。各ms、中央値、最大、p95（nearest-rank）を記録。提案ゲート: cold/warmとも全試行1,000ms以下。初回設定の追加ダイアログは別記。ウィンドウ表示のみは参考値。毎回プロセス終了を確認。
- **FPS A06**: 60Hz以上のディスプレイで同じウィンドウサイズ/設定、examples/01.morph と代表大規模作品を開き、実際の3D回転/ズーム・ノードパンを各30秒×3回（初期warmup 5秒を別記）。同じ入力系列、同じ実描画負荷。PresentMonでNODESの対象プロセス/単一swapchainの無trace提示間隔を採取、平均FPS=1000/平均ms、p50/p95/max、16.67ms超過割合を報告。提案ゲート: 各run平均60 FPS以上、p95 16.67ms以下。アイドル時の低再描画は失敗としない。採取不能・混在は未検証。ヘッドレスCPUフレームやGL traceはFPSの代用不可。既存 [RENDER_PIPELINE_TRACE_AUDIT](../development/RENDER_PIPELINE_TRACE_AUDIT.md) を使用。
- **RAM A07**: 新規セッションでbaseline、作品読込直後、全評価完了、編集・保存後、作品を閉じて30秒後を各3回。代表作品は01、負荷作品は利用者の想定上限からノード/メッシュ規模（例: 1,000ノード・100万三角形、現行制限があれば記録）を固定し、実際に到達した数を記録。1秒間隔でプロセスPrivate Bytes/Working SetとシステムAvailable Memoryを測定しピークを保存。提案ゲート: クラッシュ/OOMなし、ピークPrivate Bytes 8GiB以下、システムavailable最小2GiB以上、閉じた後の増加量も報告（baselineとの差が1GiB超なら要調査）。目標値を環境に合わせて黙って緩和しない。キャッシュによる残留の有無とリークの断定は分ける。

### A08–A09: GH互換

固定SHAの既存テストを先に実行する。

```powershell
cargo test --locked --test grasshopper_coverage
cargo test --locked --test data_tree_tests
cargo test --locked --test data_tree_contracts
cargo test --locked --test multi_output_evaluation_regressions
cargo test --locked --test graph_api_tree_tests
cargo test --locked --test cli_workflows
```

GH1/GH2ごとに版・GUID・入力値・出力枝パス・項目順序・空枝・多出力ポート順をfixture化し、同じ入力で比較する。Flatten/Graft/Simplify、Shortest/Longest/Cross、Curve/Surface/Mesh、複数出力接続をそれぞれ検証し、数値公差を事前宣言（例: スカラー絶対1e-9または相対1e-9、座標はモデル単位で個別に定義）。幾何の近似は公差を記録し、型/枝/順序の不一致は別に記録。公開対応外を明示し、非対応GHX・binary GHを無理に変換しない。docs/compatibility/REFERENCE_NOTES.md のoracleと分母の方針を尊重する。登録ノード件数/テスト件数をGH互換率にしない。

```powershell
$cli = '.\target\release\nodes-cli.exe'
$work = Join-Path $env:TEMP ('nodes-qa-' + [guid]::NewGuid().ToString())
New-Item -ItemType Directory $work | Out-Null
& $cli inspect-ghx examples/interop/scalar-point.ghx "$work/report.json"
& $cli convert-ghx examples/interop/scalar-point.ghx "$work/imported.morph"
& $cli evaluate "$work/imported.morph"
```

docs/CLI.mdの限定GHX例。各終了コード/JSONと期待値を保存。外部GHで生成したfixtureがない場合、比較oracle部分は未検証。

### A10–A13: 通常CAD・AI・保存

- CAD: 新規作品に現候補で実際に選択できる作図コマンドを使用。原点と異なる位置に非対称の形状を作り、軸移動（例 +10mm X）で点/境界の変化を検査。取消/Undo/Redo、複数選択、Bake元グラフと独立CADオブジェクトの分離を確認し保存→再起動。未実装操作は未達または未検証として明示し、代替グラフ操作で通常CADを合格にしない。
- AI: catalogで許可ノードと入出力を確認し、既存 ai-add.json を build、evaluate。docs/CLI.md の set(node="0", input="value", value=11) 要求で apply、再評価。期待値12→16。元作品のSHA-256を取得し、別出力と比較。失敗要求（例: 未許可ノード）で出力先と原本が変更されないかハッシュで確認。実際のCLI JSON/終了コードを保存。外部接続は既存実装とドキュメントの能力に限定し、接続→一覧→読取/対応済み編集→GUI整合/復元→切断を実施。MCP実装をCLI呼出だけで代替しない。資格情報は証跡から除く。
- 保存: 正常・破損・上書き取消・書込不能の各fixtureをコピーし、元ファイルのSHA-256を保全。日本語/空白パスでグラフ、パラメータ、ID/ポート、Tree、複数出力、Baked/独立CAD、属性とレイヤーを保存→閉じる→再起動→再評価。実際に対応する項目で意味上の一致、元作品破壊なしを確認。JSONバイト一致と意味一致を区別する。

```powershell
cargo test --locked --test persistence_tests
cargo test --locked --test windows_path_format_matrix
cargo test --locked --test cli_request_preservation
cargo test --locked --test cli_workflows
& $cli catalog
& $cli build examples/interop/ai-add.json "$work/addition.morph"
& $cli evaluate "$work/addition.morph"
```

編集要求の具体例と制限は [CLI](../CLI.md)、対象SHAの実テストに従う。未統合の新APIを呼び出さない。

### A14: STLとスライサー

既存独立検査を流用し、新規・空の出力先で実行する。Pythonは既存開発補助スクリプト用で、配布アプリの必須runtimeにしない。

```powershell
cargo test --locked --test stl_export_tests
cargo test --locked --test fabrication_tests
cargo test --locked --test threemf_import_tests
python -B scripts/validate_cli_vase.py --cli target/release/nodes-cli.exe --request examples/interop/ai-vase.json --output-dir "$work/vase"
```

docs/CLI.mdの花器基準: 半径32→36mm、高さ104mm、肉厚パラメータ2.4mm、期待メッシュ5,906頂点・11,808三角形、バイナリSTLサイズ590,484 bytes。これは既存の期待値であり今回の実測値ではない。独立reportのハッシュ、寸法（高さ104mm、公差0.01mmを提案）、三角形数、有限値、閉じた辺/非多様体、面方向と体積、パラメータ変更後の形状差を確認。診断のprintability_verified=falseは実造形保証がないことを示す。Bambu Studio/PrusaSlicer等で単位mm、同寸法、向き、スライス成功、層プレビューを確認し、版・機種・設定・画面を保存。実造形は別ゲートとして結果を明示。3MFが正式サポートと宣言される場合は別の出力/再読込/外部スライス実証を行う。曲線のみの04や誤った出力の拒否、既存出力先の保全も確認。メッシュ閉鎖だけで製造可能性を保証しない。

## 5. 既存ソース・PRの分担

以下は固定mainにあるソースまたは関連作業の参照。Open/Draftの結果をmainの成果に加算しない。

| 参照 | 本表との関係 |
| --- | --- |
| [AGENTS.md](../../AGENTS.md), [PRODUCT_DIRECTION](../PRODUCT_DIRECTION.md), [README](../../README.md) | Windows、日本語、Rust、独立性、製品方針と既知制約 |
| [#1749](https://github.com/07egta/NODES/pull/1749) (Open Draft, b6e1480基準) | 前日の8領域固定main監査。本表はその静的調査を再実装せず、新SHAの受入判定・測定条件・再利用テンプレートと実測静的サンプルに限定。変更パス MAIN_PRODUCT_ACCEPTANCE_B6E1480_20261208.md とは別。 |
| [#1689](https://github.com/07egta/NODES/pull/1689) (Open Draft) | Windowsセッションの実行fixture。docs/development/WINDOWS_RELEASE_SESSION_GATE.md と tests/windows_release_session_smoke.rs は変更しない。 |
| [#1839](https://github.com/07egta/NODES/pull/1839) (merged, 基準mainのmerge) | 描画比較器と証跡プロトコル。合成fixtureと実機FPSを分離。 |
| [#1714](https://github.com/07egta/NODES/pull/1714), [#1976](https://github.com/07egta/NODES/pull/1976), [#1953](https://github.com/07egta/NODES/pull/1953) | 起動、Windowsビルド同一性、日本語UIの候補。今回統合しない。 |
| [#1174](https://github.com/07egta/NODES/pull/1174), [#1113](https://github.com/07egta/NODES/pull/1113) (Open) | CAD/AI E2Eと外部AI証拠。変更ファイルを参照したが未統合機能は使用しない。 |
| [#1917](https://github.com/07egta/NODES/pull/1917), [#1949](https://github.com/07egta/NODES/pull/1949) (Open Draft) | 混合作品保存、スライサーfixture。既存のテストと重複する実装はしない。 |

開始時open PR先頭100件、release acceptance / release readiness / release checklist / quality acceptance 等の検索、#1749/#1689/#1839/#1113/#1174/#1917/#1949の変更パスを確認した。並行開発中で全PRの全差分までは未確認。docs/qa内に同名ファイルなし。今回の差分は独立文書1件のみ、依存PRなし、統合作業なし。

## 6. 次回の証跡記入テンプレート

各行について以下を1記録ずつ保存する。空欄や途中で中断した試験は未検証。既存記録を消さずに候補ごとに追記する。

```text
Gate ID:
判定: 達成 / 未達 / 未検証
候補の完全SHA:
配布物・実行ファイルSHA-256:
CI run / checkout SHA / job / step:
観測日時(JST)・担当:
OS / CPU / GPU / RAM / driver / power / DPI / display:
fixtureパス・SHA-256 / GHまたはslicerの版:
実行コマンドと終了コード / 手動操作列:
期待値・公差:
実測値（単位、全反復、中央値/p95/max等）:
ログ・画像・計測CSV・出力先:
既知の制限 / 未検証理由 / 次に必要な確認:
```

受入判定者は基本ゲートすべてを同一の正式配布候補に対して確認し、残課題と公開する対応範囲を記録する。A09未達のまま完全互換と宣伝しない。対象SHAが変われば再検証する。今回の判定は HOLD。Draftを維持し、mainへのマージや全PR統合は行わない。
