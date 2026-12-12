# NODES — 開始時 main の独立製品完成度監査 (2026-12-08 JST)

**判定: 開発版 / Windows 一般配布・Rhino/GH 完全互換の承認は HOLD。**
監査対象は [開始時 main b6e148016e1a7a6c5827b76f21647addb8bc2685](https://github.com/07egta/NODES/commit/b6e148016e1a7a6c5827b76f21647addb8bc2685) (tree 496e07b724080bbcd595ca2779083987a77fedb4, merge #898, 2026-12-08 20:01 JST)。2026-12-08 20:39 JST 頃の着手時に固定。監査自身のコミット、後続 main、未統合 Draft、過去の成功を対象機能に加算しない。全リンクのソースは [固定ツリー](https://github.com/07egta/NODES/tree/b6e148016e1a7a6c5827b76f21647addb8bc2685) を基準とする。

## 1. 評価方法と証拠の境界

- 実装済: 対象 SHA に実装経路が存在することを静的確認。動作成功とは別。部分対応: 経路はあるが対象・型・操作・形式・精度などに既知の制限。未実装: 確認した対象経路が存在しない、または実装が未統合。未調査は未実装と混同しない。
- CI 成功・失敗・取消・待機・未確認を独立に扱う。実機成功・失敗・未確認も独立。テストコード、テスト名、スクリーンショット、CI の存在だけでは実行成功にならない。
- GitHub REST の main ref、再帰 tree (2223 entries, truncated=false)、主要ソースとテスト、workflows、公開 release、関連 PR の実変更パスを確認。全関数・全ノードの動的検証ではない。ローカル環境は Linux、cargo/rustc/pwsh が PATH に存在せず、git ls-remote は github.com の DNS 解決に失敗。Windows 実機、Rhino/GH 実機、3Dプリンタ、CI artifact の実行は行っていない。
- 本文は製品可否のスナップショットであり、PR統合台帳・マージ判定システム・個別実装/fixture の代替ではない。数値の合算による根拠のない総合%を出さない。

## 2. 対象 SHA の CI と配布証拠

| 項目 | SHA / 観測した結果 | 判定 |
|---|---|---|
| main Check (push) | [48045626221](https://github.com/07egta/NODES/actions/runs/48045626221), head_sha=b6e148016e1a7a6c5827b76f21647addb8bc2685, head_branch=main, attempt=1, status=queued、Linux job 147406076201 queued、Windows job は未取得 | **CI未確認**。成功・失敗の推定禁止 |
| main auto-merge | [48045626304](https://github.com/07egta/NODES/actions/runs/48045626304), 同SHA、cancelled | 製品テストの証拠でない |
| 同 SHA の別ブランチ push | REST の head_sha フィルタにより取得した19件中、main 2件以外の17件は cancelled (最後の再取得時点)。例 [48051723122](https://github.com/07egta/NODES/actions/runs/48051723122) | 取消を合格扱いしない; main run と区別 |
| Commit status API / PR event | status 配列空、対象SHAの pull_request runs は取得時0 | 空は緑ではない |
| 過去 Check | README の 45916077764 / 25f981b (Linux523/Windows521 pass との記載) | 歴史的記録、今回の合格件数ではない |
| 公開 release | [v0.1.0](https://github.com/07egta/NODES/releases/tag/v0.1.0)、タグの実コミット 857307537096a86340f55dd8bed47bca8bffd87b、公開assetは Morphlet-0.1.0-Windows-x64.zip | 対象SHAと異なる。README の NODES-0.1.0-Windows-x64.zip というリンク名との不一致も確認要。ダウンロード/実行未確認 |

固定 [Check workflow](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/.github/workflows/windows.yml) は Rust 1.100.0、Linux fmt/metadata/check/clippy/test/bench/build と Windows test/build/packaged CLI 等を定義し、windows は linux に依存する。workspace 全 crate の独立テストには --workspace が必要。通常の PR workflow は GitHub の合成 merge checkout を用いる可能性があるため、run.head_sha と実 checkout (GITHUB_SHA、Verify checked-out source ステップ) を別記する。本監査PRの成功でも開始時 main の成功には置換しない。Docs-only PR は windows-distribution.yml の paths filter を満たさない。

## 3. 8 領域の製品評価

すべての行に共通して **CI=対象SHAの成功未確認、Windows実機=未確認**。以下の実装判定は固定ソースからの静的評価。

| 領域 | 実装状況 | 観測証拠 (固定 tree 内パス) | 残る受入条件 |
|---|---|---|---|
| 起動 | 部分対応 | Cargo.toml: eframe/egui Glow; src/main.rs L132-181: startup-check/probe/launch; src/startup.rs L154-176 Glow, L284 check | Windows 11 新規環境・Intel Arc、AMD、NVIDIA、ソフトウェアfallback、DPI、オフライン。起動と操作可能を分離 |
| 基本CAD | 部分対応 | src/app.rs L787-904 保存/開く、L1475-1637 copy/paste/duplicate/Bake、L1777-1788 Undo/Redo、L4015 コマンド; src/baked.rs L1-12 は node snapshot; src/persistence.rs L243-278 atomic/backup | 独立した CAD scene/object、選択/作図/編集/階層layer/属性/undo とノード連携を end-to-end 確認。src/cad_scene.rs は tree にない |
| GH互換 | 部分対応 | src/model.rs L1076-1895 816個の一意 Self:: entries; enum は817 (Clusterはallに含まれない); src/data_tree.rs、src/engine.rs、src/multi_port.rs L17-83 固定Result/XYZ/Dispatch | 一般 ordered multi-port、型/リスト照合/空枝/Null/Cluster/制御/GUI配線/保存の期待値。全GH1/GH2動作互換は未証明 |
| 幾何 | 部分対応 | src/kernel_bridge.rs L23 tolerance、L1111/1161/1191 loft/sweep、L1248 Boolean、L1481/1490/1500 fillet/chamfer/shell; crates/sc-{geom,kernel,sketch}; src/curve_geometry.rs、surface_kernel.rs、mesh_fabrication.rs、subd.rs、implicit.rs | 解析値・トポロジー・退化/巨大座標・接線/重複・曲面trim・可変半径・失敗時保存/非破壊。Rhino相当の全適用範囲は未証明 |
| ファイル交換 | 部分対応 | src/import.rs L60-74、src/stl_export.rs L27-64、src/nurbs_nodes.rs L1542-1640、src/ghx.rs L407/717、src/export_3dm.rs | 下表の形式別の外部アプリ独立再読込、単位、属性、複雑面、欠落を明示。native schema往復と外部交換を別扱い |
| 性能 | 部分対応 | src/engine.rs L153-297 cache/threads; tests/engine_perf_tests.rs: downstream/cache/parallel/cancel; src/compute.rs CPU reference/fallback、src/compute_wgpu.rs L79 GL; src/stock_preview_bench_tests.rs、.github/workflows/engine-perf.yml | Windows 実測の起動1秒、60FPS、メモリ、アイドルCPU、10倍主張の同条件比較。CPU ベンチとGPU描画/計算を混同しない |
| AI操作 | 部分対応 | src/graph_api.rs L230-275: Add/Connect/Set(f64)/Disconnect/Reset/Move/Remove、L323-482 build/apply/evaluate/save/load; src/bin/nodes-cli.rs L27-65 実コマンド | 隔離オフライン CLI は実装、一般 MCP nodes-agent / GUI live IPC / 型付き一般ツールは未統合。実際のモデル接続・権限・失敗原子性を確認 |
| 配布 | 部分対応 | .github/workflows/windows.yml; .github/workflows/windows-distribution.yml static CRT/NSIS candidate; scripts/windows_distribution.py、scripts/test-windows-installer.ps1 | clean Windows 11 でZIP/installer、署名状態、DLL、2 exe、オフライン、更新/アンインストールとユーザーデータ保持、実際の候補artifactのハッシュ |

### 3.1 実装済 / 部分 / 未実装の区別（主要なサブ機能）

| 状態 | 対象 | 境界 |
|---|---|---|
| 実装済 | ネイティブ GUI 起動経路、ノード検索/選択、作品保存/Undo、既存 Data Tree、数値 Graph API、STL 入出力、計算 cache | 上表の実装経路のみ。CI・実機の成功ではない |
| 部分対応 | node Bake/Internalise、B-rep/曲面/メッシュ、GHX変換、固定複数出力、GPUアクセラレータ、3DM/STEP/IGES、配布候補 | 適用範囲・統合・独立oracle・実機証拠が不足 |
| 未実装（対象製品経路の確認範囲） | 独立 CAD scene の #1134、一般 native ordered PortRef graph の #1117、nodes-agent MCP の #1162、DXF codec #1109、glTF/GLB codec #952 | tree と関連PRの実ファイルを照合。候補が存在しても main の能力ではない |
| 未確認 | それ以外の未読ルート、最新の全ノード数値精度、実機の体感、全外部形式、全GH互換 | 根拠のない未実装断定や成功数の計上をしない |

### 3.2 GH の登録数と互換率

- 固定 [src/model.rs L1076-L1895](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/model.rs#L1076-L1895) の各行を /^\s*Self::(\w+),\s*$/ で抽出: 816個、重複0、enumの単純variant 817、差は Cluster のみ。**静的列挙数**。コンパイルされた picker 数・実装品質・GH対応コンポーネント数ではない。
- docs/compatibility/nodes_inventory.json: registered_count=299, picker_count=298, source_revision=null, verified_count=null。README は370と記載。これらは固定ソースの現在の列挙結果と一致しない古い資料。
- docs/compatibility/gh2_official_inventory.json: GH2 9.3.26329.6001、1,419件、全件 UNKNOWN、individual_component_pages_fetched=0、gh_reference_evaluations_performed=0。GH1 と GH2 は別分母。816/1419 を互換率とするのは不適切 (重複対応/独自ノード/複数出力/仕様差)。今回新たに動的検証されたGHオラクル件数=0、全mainにおける VERIFIED 総数は不明。
- model.rs L2665-2680 legacy Node inputs は BTreeMap<String,NodeId>、params は BTreeMap<String,f64>。multi_port.rs L54-83 は primary に固定 XYZ/Dispatch を追加する。全ネイティブ ordered input/output の存在を意味しない。#1117 と別担当の downstream fixtures を待つ。

### 3.3 ファイル形式別

| 形式 | 固定 main の実装判定 | 受入時に確認すること |
|---|---|---|
| .morph / .morphpart | 実装経路あり (native) | 通常/タグ付き形式、旧版、保存失敗、回復、履歴と形状保存 |
| STL | 入出力実装 | ASCII/binary、方向、独立三角形数・寸法・閉曲面、単位をファイルに持たない |
| OBJ | 入出力実装、属性の完全互換は未確認 | 負index・UV・法線・MTL欠損の表示と欠落、再読込 |
| 3MF | 部分対応 (export label は試験的; import.rs) | ZIP単位/変換/材質/複数body、外部スライサー |
| PLY | 部分対応: stl_export::OutputFormat::Ply あり、import::format_of に PLY なし | point/mesh、色、binary、unknown property、ヘッダー拒否。importを実装済としない |
| STEP | 部分対応: B-rep import/export bridge、AP242 route | AP203/214/242、単位、曲面/複数body/警告、独立再読込 |
| IGES | 部分対応: ExactStepImport/Export の .igs/.iges 分岐、kernel_bridge.rs L1794/L1985-L2004 | B-rep subset・standalone curve/surface・単位・部分読込。READMEの旧「未対応」より固定実装を優先 |
| 3DM | 部分対応: mesh/export と B-rep/import 経路 | 平面/曲面・trim、複数body/属性/単位、Rhinoで外部検証。古いREADMEの制限だけから最新の全範囲を断定しない |
| GHX | 部分対応: inspect + strict scalar convert (L717)、未対応は拒否 | GUID/ポート/順序/配置、外部GHで確認。一般 exporter の確認なし |
| GH binary / DXF / glTF/GLB | 対応する製品 codec 確認なし; DXF/glTF は未統合候補あり | #1109/#952 を算入しない。ネイティブ入出力の実装、独立fixtureを別担当で検証 |
| その他 (E57, USD, FBX, DWG 等) | 本監査では全経路未調査 | 未確認。対応を宣伝しない |

## 4. 再現可能な検証手順 (実行予定、今回実行していない)

### 4.1 固定 checkout / CI の取得

既存 clone から新しい作業ディレクトリを作り、他担当のブランチを触らず detached checkout する。GitHub CLI の認証は各自で実施、トークンを成果物に含めない。

```powershell
$sha = 'b6e148016e1a7a6c5827b76f21647addb8bc2685'
git fetch origin main
git worktree add --detach ../nodes-audit-b6e1480 $sha
Set-Location ../nodes-audit-b6e1480
if ((git rev-parse HEAD).Trim() -ne $sha) { throw 'wrong checkout' }
if (git status --porcelain) { throw 'dirty checkout' }
gh api "repos/07egta/NODES/actions/runs/48045626221"
gh api "repos/07egta/NODES/actions/runs/48045626221/attempts/1/jobs" --paginate
gh api "repos/07egta/NODES/commits/$sha/status"
gh api "repos/07egta/NODES/actions/runs?head_sha=$sha&event=push&per_page=100" --paginate
```

最新 attempt の全 jobs/steps、結論、head_branch/main、head_sha、実 checkout SHA、logs URL、artifact 名・SHA256 を保存する。別SHA/取消/skipped/queued は合格でない。実行が存在しない場合は CI未確認のまま。過去 run の変更・再実行は本監査の範囲外。

### 4.2 Rust 品質ゲート

Windows の Rust 1.100.0 + MSVC Build Tools / SDK、Linux は workflow の依存を用意。各終了コードを個別保存する (失敗した行の後を成功扱いしない)。実行例:

```powershell
rustc --version --verbose
cargo --version
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo build --release --locked --bins
cargo test --workspace --all-targets --locked
cargo run --locked --example coverage_inventory -- --source-revision $sha
```

最後の JSON は別ファイルに保存し、source_revision・registered_count・picker_count・verified_count を記録。列挙とoracleを分ける。workspace 独立 test は root Check に追加したと主張しない。tree の tests/*.rs は156ファイル、テスト実行件数ではない。以下は固定 tree に存在する対象テストであり、合格を主張しない。

| 分野 | 既存テストを使う再現コマンド |
|---|---|
| 起動/UI | cargo test --locked --bin NODES startup ; cargo test --locked --test ux_tests |
| 保存/操作 | cargo test --locked --test persistence_tests ; cargo test --locked --test example_edit_workflows |
| GH | cargo test --locked --test grasshopper_coverage ; cargo test --locked --test data_tree_contracts ; cargo test --locked --test multi_output_evaluation_regressions |
| 幾何 | cargo test --locked --test nurbs_exactness_regressions ; cargo test --locked --test certified_cylinder_kernel_coverage ; cargo test --locked --test omega92_boolean |
| ファイル | cargo test --locked --test cad_exchange_regressions ; cargo test --locked --test step_io ; cargo test --locked --test stl_export_tests ; cargo test --locked --test import_tests |
| 性能 | cargo test --locked --test engine_perf_tests -- --nocapture --test-threads=1 ; cargo test --locked --test large_graph_tests |
| AI/CLI | cargo test --locked --test cli_workflows ; cargo test --locked --test cli_request_preservation ; cargo test --locked --test graph_api_tree_tests |

セミコロンは別々に実行する意味。cargo test の filter が0件なら未検証。例: cli_workflows.rs L213 transaction, L271 failed apply, L459 STL roundtrip, L643 GHX inspect/convert の期待値はソース上確認済み。

### 4.3 Windows 手動の最小受入セッション

新規ローカル Windows 11 x64 テストユーザー、別コピーの作例、既存の個人作品/設定を使わない。バイナリ SHA256、Windows build、CPU/GPU/driver、RAM、電源モード、DPI、テーマ、locale、対象コミットを記録する。テスト時刻とスクリーンショット/動画/ログのファイル名を揃える。未対応操作は代替手順で成功扱いしない。

| ID | 操作 | 独立期待値 / 不合格条件 |
|---|---|---|
| W01 | fresh profile から通常起動、startup-check NEW_REPORT_DIRECTORY、ソフトウェア指定、オフライン再起動 | GUIが見えること、操作可能、クラッシュなし。単色でない画像は操作可能証明ではない |
| W02 | 空作品→点/円/箱/数値ノードを検索・作成→接続→パラメータ編集→Undo/Redo→保存/終了/再開 | ノードID/接続/値/位置一致、失敗時既存作品不変。Rhino式通常CADがないなら未対応 |
| W03 | 長さ3/1のリスト、非連続path、空枝、XYZ出力、Dispatch、Flatten/Graft/Cluster | 手書き期待 tree と出力ポート毎に比較。GH1/GH2 は別 fixture と参照版 |
| W04 | 10mm 立方体、半径5mm球、平行/接線/重複/退化、Boolean/fillet/shell | 箱体積1000mm³、面積600mm²、球体積500π/3 mm³、面積100π mm²; 厳密B-rep値と近似mesh値は別、誤差/許容差/失敗理由/トポロジーを記録 |
| W05 | 箱を STL/OBJ/3MF/PLY/3DM/STEP/IGES の可能な経路から出力、外部ソフトで読み直す | 元と再読込 bbox/体積/単位/属性比較、欠落の警告、入力SHA256不変。未対応形式は未実装として残す |
| W06 | fresh startup と warm、100/1000/10000 node、同一scene 60秒、idle foreground/background | 下記性能プロトコル。起動秒数やFPSは実計測なしに記入禁止 |
| W07 | CLI catalog→build/apply/evaluate/diagnose/export-stl、失敗入力、timeout | JSON1件・exit code、失敗時の既存宛先hash不変、型/権限の拒否。MCP/実LLM/GUI接続は別受入 |
| W08 | 同一SHAのZIP展開/インストール→NODES.exe と nodes-cli.exe の動作→更新/アンインストール | DLL不足なし、署名状態、hash、ファイル関連付け、別テストユーザーの設定/作品を保持、旧releaseとは区別 |

W04 の球体積は 4/3 π r³ = 500π/3。許容差は幾何・出力ごとに測定前に定義 (例: 箱の寸法1e-6 mm、解析体積相対1e-6を仮の受入基準とし、mesh精度は別途 chord/分割に合わせ事前定義)。失敗した形状を欠落させたり近似を厳密と表示しない。

### 4.4 性能計測プロトコル

- 測定条件は同じ機材、電源、OS/GPU driver、release build、解像度、作品/seed、renderer。ウォームアップ3回、測定10回以上、raw per-run と median/p95、ピークRSS/commit、エラー/中断を記録。性能の改善倍率には同じ条件の比較対象SHAを必須とする。
- 起動: process start→window visible→最初の実操作が反映された時刻。冷起動は reboot 等で条件を明記、warmとは分ける。目標1秒は操作可能までの median と p95 を別記し、測定回数を添える。
- FPS: 同一 scene でカメラ/ノード操作時の frame time distribution を記録 (60FPS相当16.67ms)。静止時CPUは60秒以上、foreground/backgroundを分ける。GPU backend と CPU fallback を併記。CLI evaluator の elapsed_ms をGUI FPSに換算しない。
- 既存 engine-perf、stock_preview、各担当の専用計測を用い、監査自身は新規 profiler/benchmark を実装しない。製品起動・性能/メモリ PR #1714/#982/#1015/#1203 が提供する候補の結果は main に統合され再検証されるまで別扱い。

## 5. 次の開発優先順位 (提案、マージ指示ではない)

| 優先 | 次の仕事 / 理由 | 担当候補との関係 / 完了証拠 |
|---|---|---|
| P0 | 対象統合SHAのCheck完了を確保し、保存・起動・配布が通るまで一般配布を保留。データ損失と起動不能は全機能より先 | #1689 #1714 #1116、保存境界の #1590 #1693、別統合担当 #1103 #1459。exact SHA、Linux/Windows成功、clean machine W01/W02/W08 |
| P1 | ordinary CAD document/object と一般 multi-port graph を統合担当の計画に委ねる。API/ファイル/Cluster/GUI/互換の土台のため | #1134 #1117 を main と混同せず、stable IDs・旧作品・Undo・layer・port migration をW02/W03で確認 |
| P1 | 精密幾何の正しさと失敗の非破壊性。Boolean/trim/fillet/単位の独立oracleを先に固める | #259/#407、#1084、#1155 等の既存担当。解析/トポロジー/外部CAD fixture W04/W05 |
| P1 | GH基本互換 (型、枝/照合、出力、保存) と実際の作例を優先。登録数の増加だけをKPIにしない | #1042-1049、#1123。versioned GH reference のケース別一致率、未対応明示 |
| P1 | 外部ツール接続の原子性・読み取り/権限・versioned capabilities | #1131 #1162 #1032、CLIの既存契約を保持。W07 と実MCP/client統合の証拠 |
| P2 | Windows実機の操作 latency/idle/メモリを改善し、測定に基づくボトルネックから最適化 | #1714 #982 #1015 #1203。W06 raw metrics、旧SHAと対照、機能回帰なし |
| P2 | DXF、glTF、PLY import、より広い3DM/STEP/IGES、配布channel等を個別担当に任せる | #1109 #952 #1116 等。外部独立再読込/エラー/属性保持をW05/W08 |
| P3 | 全GH2・高度なハイブリッド形状・新AI/プラグイン機能の網羅 | P0/P1 が通った後。個別の製品使用シナリオを根拠に選ぶ |

P0/P1/P2/P3 は AGENT_COORDINATION.md の優先度に沿った監査提案。PRのレビュー/マージ可否は別担当。依存の順序は main の実統合とテスト結果で再確認する。

## 6. 既存作業との分離 / 最終記録

- 過去の OMEGA100 製品監査 (#223、変更パス docs/development/OMEGA100_PRODUCT_AUDIT.md) は別SHAの比較証拠計画。OMEGA30 は11/28の別SHA。両文書を変更しない。
- #1459 の integration-inventory-20261208/、#1103 の MERGE_AUDIT.md / audit_merge_queue.py は統合台帳・PRキュー。今回その台帳を複製せず、他PRにコメント・編集・マージ・rerunしない。
- #1127 の docs/compatibility/rhino9-product/ と check_rhino9_product.py は Rhino9 比較行列。今回の主眼は固定mainの製品受入/HOLDであり、比較oracleやスクリプトを再実装しない。
- #1689 (WINDOWS_RELEASE_SESSION_GATE.md, tests/windows_release_session_smoke.rs), #1714 (startup observer), #982/#1015 (性能 harness), #1116 (配布), #1117/#1134 (core/CAD), #1162 (MCP), #1109/#952/#1123 (interop) の変更パスを取得し、今回の新規パスと重複しないことを確認。関連PR検索は対象を絞ったもので、全open PRの全diffを保証しない。
- 対象ファイルはこの監査文書1つ。ランタイム、テスト実装、依存、CI workflow、共有README、他PRを変更しない。実機・Rust実行は未実施。対象mainのCIは観測時点で queued。Draft 自身の CI は PR 作成後に別途 PR 本文へ追記し、対象mainから分離する。
- 作業担当: ChatGPT GPT-6.2。監査資料の作成のみ。**Draft維持 / mainへマージしない。**
