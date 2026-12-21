# AI設計ワークフロー v1 (#1035 / #1038)

既存の `nodes-cli` に独立したサブコマンドを追加。特定LLMの接続、MCP transport、GUI、権限ポリシー、プロバイダーによる自然言語計画（#945）や探索アルゴリズムは担当外。外部AIが候補を決定して渡す。#943/#809の隔離セッションを変更しない。

## 起動

ユーザーが指定した専用ワークスペース（実在するローカルディレクトリ）に、fixtureのJSONをコピーして実行する。例:

```sh
nodes-cli catalog
nodes-cli workflow WORKSPACE plan.json --validate
nodes-cli workflow WORKSPACE plan.json --evaluate-only
nodes-cli workflow WORKSPACE plan.json
nodes-cli validate WORKSPACE/part.morph
nodes-cli evaluate WORKSPACE/part.morph
```

`--validate` は全候補の構造、ファイル名、保存先、許可ノード、数値と配線を検証する。評価・保存・出力を行わない。意図的に無効な候補を含むfixture（part.json）はこの段階では失敗する。通常実行は無効な候補も履歴に記録して次に進む。

`--evaluate-only` は通常実行と同じ候補評価、診断、制約判定と出力形式の形状型検査を行うが、ステージング・保存・出力を一切行わない。全条件達成時の状態は `goals_met`（保存完了を意味しない）、artifacts は空配列。外部AIは候補を1件ずつ渡し、失敗報告の修正可能な入力や測定値を読んで次の計画を作成できる。最終的に通常実行を明示して保存する。各呼び出しの予算は独立し、外部AI側が呼び出し総数・全体の期限を管理する。通常実行は再評価するため、プレビューが保存時の成功や同一結果を保証するものではない。プレビューでも保存先の検証・既存ファイル拒否は行う。

## 型付き計画

- version: 1。source: 省略または null で新規。既存 .morph の場合は同じワークスペースのファイル名を指定。元作品は変更しない。
- candidates: 1〜32件の既存 Graph API v1 Request。各候補は同じ元作品（または空グラフ）から独立して開始。各候補のグラフ検証・評価・制約判定を行い、最初の全条件達成かつ要求した出力形式と形状型が適合する候補を採用。評価失敗からの修正や数値最適化は外部AIが次の候補を作る。自動推測・自動削除・独自ソルバーなし。
- goals: 1〜16件。range（metric: width_mm / depth_mm / height_mm / signed_volume_mm3 / triangles, min / max は有限の包含範囲）、closed_mesh（メッシュ位相条件）。
- save: 明示した未使用の .morph ファイル名。exports: 0〜4件の {file, format}。format は stl / 3mf / obj / step。拡張子と一致させる。B-rep と Mesh の混在を暗黙変換しない。STLは既存CLIと同じ明示的Mesh Output。
- cancel_file: 省略可。同じワークスペースの専用ファイル名。存在した場合または検査エラーの場合に協調停止。内容は読み込まない。
- limits: iterations 1〜32、timeout_ms 1〜120000、max_weight 1〜3000000、max_output_bytes 1〜134217728。計画1MiB、候補グラフ512ノード、既存APIとエンジンの上限も適用。

全候補は型付きで解析し、未知フィールドを拒否する。数値・配線の意味的検証は既存Graph APIを使用。診断の原因候補と数値入力範囲は既存診断・カタログから取得し、修正が必ず成功すると主張しない。入力が配線されたポートは直接修正候補として挙げない。失敗ノードには既存Graph APIが返すネイティブIDとノード種類、追加時の別名（既存ノードの場合は null）を含めるため、同じ入力名を持つ複数ノードも区別して修正できる。

## 出力契約

stdout に既存CLI形式の JSON 1件。result.status は validated / preflight_failed / goals_met（評価のみ） / achieved（保存完了） / not_achieved / stopped / save_failed / partial / failed / usage。成功終了コード0、失敗1、引数誤り2。attempts は0始まりの候補番号、状態、測定値、個別条件、または失敗理由・上流原因候補（最大16件）を含む。寸法条件を満たしていても出力型が不適合なら候補状態は export_incompatible となり、次候補へ進む。実際のcodecの成否は保存時にのみ確定する。artifacts は公開済みのファイルだけを列挙する。履歴は実行終了時に返し、ストリーミングではない。

|形式|使用する既存処理|制限|
|---|---|---|
|.morph|persistence::save + graph_api::load_safe + 新規評価|既存形式v1、再評価Output比較、パラメータビット照合|
|STL|persistence::export_stl|f32三角形、mm、精度/属性損失あり|
|3MF|stl_export::encode_3mf|実験的メッシュ出力、mm、色・設計履歴なし|
|OBJ|persistence::export_obj|f64テキストメッシュ、mm、単位はコメント|
|STEP|kernel_bridge::step_export|ネイティブB-rep AP242、mm、Meshは拒否|

B-repの制約評価は表示メッシュ近似（basisで明示）。STEPは既存カーネル出力を使用し、任意B-repの厳密再現・他CADでの読込みを保証しない。STL/3MF/OBJは解析曲面や属性の保存を保証しない。closed_mesh は自己交差、入れ子殻、肉厚、実機造形等の安全性の証明ではない。manufacturing_verified / printability_verified は常に false。

## ファイル安全性と制限

- ユーザー選択済みのルートのみ。計画・読み込み・保存・取消・エクスポートは平坦なファイル名（日本語対応）。絶対パス、区切り、トラバーサル、Windows ADS/予約名、シンボリックリンク、reparse point、既存出力、大小文字違いの重複を拒否。
- 出力は同一ファイルシステム内の固有一時フォルダで既存原子的保存を使用。全ファイル生成・サイズ確認と .morph 再読込/再評価が成功してから、hard_link によって既存ファイルを置換しない原子的なファイル単位の公開を行う。リンク非対応FSは安全に失敗する。
- 一括ファイルの公開はFSトランザクションではない。公開後の停止/失敗は partial と公開済みファイル一覧を返す。公開済みの正常ファイルは勝手に削除しない。通常失敗では一時領域を削除するが、強制終了時に一時領域が残る可能性がある。
- 既存ユーザー権限基盤とは別の、信頼済み専用ワークスペース内での保守的操作。第三者による同時の親ディレクトリ交換・リンク競合やOS権限隔離を防ぐサンドボックスではない。入力とディレクトリを外部の非信頼プロセスに変更させないこと。ファイル単位原子性はクラッシュ後のディレクトリエントリ永続性を保証しない。
- 時間は協調的な予算。検証・メッシュ統計・codec・ディスク書込中の強制停止はしない。max_weight は評価後の論理データ重みであり実RSSのハード上限ではない。出力上限はステージング時に検証（STLは事前に予測）。他codecの一時メモリと一時ディスク量を厳密には制限しない。ハード制限はOS隔離が必要。

## 再現テスト

```sh
cargo test --locked --test ai_workflow_cli
cargo fmt --all -- --check
cargo check --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
```

fixtureは tests/fixtures/ai_workflow/vase.json（評価失敗→高さ未達→成功）、part.json（不正寸法→未達→成功、STL/OBJ/3MF）、step.json（厳密直方体のSTEP）、lattice.json（既存の陰関数直交格子で棒半径の誤りを診断し修正）。テストは実CLI子プロセス、保存/再評価、独立STLバイト解析、OBJ面数、3MF包のマーカー、既存STEP再読込、拒否/取消/上限を確認する。格子テストは一候補ずつの読み取り専用実行、診断を読んだ決定的モックによる修正、保存、独立STL解析を行う。別テストでMesh→STEP不適合候補からB-repへの切替と評価モードの事前検証も確認する。実機CAD・造形・OS隔離の検証は含まない。

基準main: db4e2d07ffa13e790e50d19e52a29ba082d2fdcd。ローカル環境にRustツールチェーンがないため上記の実行結果は未確認。CIの対象SHAの結果を確認すること。
