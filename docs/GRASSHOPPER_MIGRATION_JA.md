# Grasshopper 経験者のための NODES 移行ガイド（GH1 → NODES）

調査基準: [main ce63f51](https://github.com/07egta/NODES/commit/ce63f51c848f4d91eea199396165a292f2e11f2d)（2026-12-09 JST）。
対象は GH1 の操作とデータ構造に慣れた利用者。GH2 の互換性、Rhino のプラグイン
互換性、任意の GH 定義の自動変換は保証しない。下の「実装済み」は対象 SHA
の実装経路をソースで確認した意味であり、実機・GH 比較・全ケースの成功を意味しない。

- **実装済み**: 対象の操作・経路が通常版に存在する。
- **部分対応**: 対応する経路はあるが、型・形式・対象ノード・実験版などの制約がある。
- **未対応**: 当該互換機能はない（類似機能とは区別）。
- **未確認**: 今回確認できたコード・証拠だけでは判断できない。対応済みとみなさない。

初めての基本操作は [日本語ユーザーガイド](USER_GUIDE_JA.md)、個別仕様の比較は
[Grasshopper の仕組み](GRASSHOPPER_MECHANICS.md)、ノード調査は
[GH 対応表](GH_COVERAGE.md) を参照。本書は移植の可否を判断するための補足で、
古い文書の「1 ノード 1 出力」などの記述を、実験経路まで一律に適用しない。
登録数やノード名だけから互換性を判断しない。

## 1. 操作を置き換える

| GH での目的 | NODES の操作 | 判定・注意 |
| --- | --- | --- |
| キャンバスから部品検索 | 空白のダブルクリック、Tab / Ctrl+K。キャンバス上で Space を短く押して離す | 実装済み。Space＋ドラッグは移動 |
| 同種部品の検索 | 日本語・英語の名前や登録語で検索。左のライブラリでも追加 | 実装済み。GH の全略称・プラグイン名は保証しない |
| 入出力を接続 | 出力から入力へドラッグ。出力から空白へドラッグすると接続候補検索 | 実装済み。通常グラフでは同一入力に後から接続すると置換。GH の Shift による任意の追加配線とは異なる |
| 複数選択・グループ化 | Shift＋クリック、Ctrl+G。解除は Ctrl+Shift+U | 実装済み。グループ化は Cluster 化とは別 |
| Undo / Redo | Ctrl+Z / Ctrl+Y（Ctrl+Shift+Z も Redo） | 実装済み。文字入力にフォーカス中の操作と区別 |
| Preview / Enable | 選択して Ctrl+Q（表示）、Ctrl+E（無効化） | 実装済み。表示だけを切るのと出力をなくすのは別 |
| キャンバス全体・選択範囲 | F / Shift+F | 実装済み。F はプレビューも全体表示 |
| Save / Open | Ctrl+S / Ctrl+O、別名保存 Ctrl+Shift+S | 実装済み。通常の作品は .morph |
| Rhino の Bake | NODES の値固定（Bake）と Rhino のドキュメントへの Bake を区別 | 部分対応。Rhino オブジェクトに直接送る機能として扱わない |

根拠: [src/app.rs L1798-L1963](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L1798-L1963)、[src/canvas.rs L1198-L1265](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1198-L1265)、
[src/model.rs L2862-L2907](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/model.rs#L2862-L2907)、[docs/IO_NOTES.md](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/docs/IO_NOTES.md)（値固定の対象と保存制約）。
操作の詳細・画面説明はユーザーガイドに委ねる。

## 2. 検索は目的別に使い分ける

| 目的 | 操作 | 判定 |
| --- | --- | --- |
| 新規ノードを置く | Tab / Ctrl+K、左のライブラリ | 実装済み |
| 選択した出力から接続候補を探す | Ctrl+Shift+K、または出力から空白にドラッグ | 実装済み。型候補は実行成功の保証ではない |
| 既存のノードを探す | Ctrl+F | 実装済み。追加検索ではない |
| 保存・書き出しなどアプリの操作 | Ctrl+Shift+P | 実装済み。新規ノード検索ではない |
| CLI で編集に使える種類・ポートを知る | nodes-cli catalog | 部分対応。制限付き Graph API の許可リストで、GUI 全種の一覧ではない |

検索語の実装テストには「円」→ Circle、「twist」→ Twist、「並べる」→
LinearArray、および「box」で Circle がヒットしないことがある。GH の名称で
見つからなければ、形状や操作の日本語でも探す。候補がない場合は未対応か
別名の可能性があるので、ポート・入出力・期待値を調べてから置き換える。
検索語から自動で作品全体を構築する機能と混同しない。

根拠: [src/app.rs L1931-L1963](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L1931-L1963)、[src/app.rs L6834-L6840](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L6834-L6840)、
[src/command_palette.rs L531-L618](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/command_palette.rs#L531-L618)、[src/node_shelf.rs L161-L196](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/node_shelf.rs#L161-L196)、
[CLI](CLI.md)。

## 3. Data Tree — 形が同じでもデータ構造を比較する

| GH1 の概念 | 判定 | NODES での確認点 |
| --- | --- | --- |
| 枝のパス・枝内リスト | 実装済み | パスは数値の列、枝は辞書順、枝内順序と明示的空枝を区別 |
| Flatten / Graft / Simplify / Reverse | 実装済み | 対応入力のツリー設定で選ぶ。Flatten は {0}、Reverse は枝内の項目順。Simplify の単一枝・空枝は GH UI と同一と仮定しない |
| Reparameterize | 部分対応 | 厳密幾何を持つ曲線の範囲を [0, 1] に変更。旧ポリラインや他の値は保持。曲面一般の UV 再パラメータ化とは異なる |
| Longest / Shortest / Cross | 部分対応 | 対応する Item アクセスで選択。旧互換設定や List / Tree 入力は別。GH の混合深度、空枝、既定値の厳密一致は未確認 |
| Path Mapper | 部分対応 | NODES の制限文法 {A;B}->{B;A} など。複数規則は先に一致したものを一度適用。GH の任意の式は移せない |
| Flip Matrix | 部分対応 | 長方形の兄弟枝を対象。ragged tree は拒否。疎な枝番号の復元を保証しない |
| Merge / Entwine | 部分対応 | 通常版の入力ポートを利用。GH の任意個数の同一ポートへの配線はできない |
| Null / 型付き Boolean・String・Path | 未対応 | Value に独立した型はない。Null と明示的空枝は別。Toggle は数値 0/1、パネル相当も数値用の経路 |
| GH2 の metadata・アクセス互換 | 未対応 | GH1 風のツリー操作を GH2 solver と同一視しない |

移植時には、元の GH 定義でパス、値、各枝の項目数を控える。NODES では値の
表示と入力の Item/List/Tree 表示を確認し、枝をそろえてから接続する。
下は GH 実行記録ではなく、NODES の照合仕様に基づく小さな照合例。

| A | B | モード | 加算の期待値（単一枝） |
| --- | --- | --- | --- |
| [1,2,3] | [10,20] | Shortest | [11,22] |
| [1,2,3] | [10,20] | Longest | [11,22,23] |
| [1,2,3] | [10,20] | Cross | [11,21,12,22,13,23] |

枝同士はパスの一致による join ではなく順序で対応し、少ない側の末尾枝を
再利用する経路がある。GH1 の結果と異なる場合はパスを見て原因を切り分ける。
旧互換の既定値を機械的に Longest に置き換えない。

根拠: [src/model.rs L3133-L3190](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/model.rs#L3133-L3190)、[src/data_tree.rs L160-L240](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/data_tree.rs#L160-L240)、
[src/data_tree.rs L368-L427](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/data_tree.rs#L368-L427)、[src/data_tree.rs L460](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/data_tree.rs#L460)、
[src/data_tree_nodes.rs L443-L447](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/data_tree_nodes.rs#L443-L447)、[src/gh_params_mesh.rs L1296-L1306](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/gh_params_mesh.rs#L1296-L1306)、
[Data Tree の詳細](DATA_TREE_ENGINE.md)。
公開仕様: [McNeel GH1 Advanced Data Structures](https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/advanced-data-structures/)。
GH との実測比較ではない。

## 4. 複数出力 — 通常版と試験版を混同しない

| 操作・仕組み | 判定 | 注意 |
| --- | --- | --- |
| 通常キャンバスの 1 ノード 1 出力、複数接続先 | 実装済み | 同一の出力を複数ノードに配れる。同一入力への複数の接続元は通常版では不可 |
| 点・ベクトルの X/Y/Z、Dispatch A/B | 部分対応 | 実験的な PortProject/PortEvaluator に名前付き出力がある。通常 GUI の任意ノードに開放されたわけではない |
| XYZ の編集画面 | 部分対応 | NODES --edit-ports PROJECT.morph で試験形式の編集画面。点・ベクトルから限定された入力への配線。通常形式コピーは対応する XYZ の明示ノード化など、制限内のみ |
| Dispatch A/B の直接配線 | 部分対応 | API と検証用グラフでは独立した A/B を扱う。試験 GUI の XYZ 編集対象と同一とみなさない |
| Split Tree | 部分対応 | 通常版の側選択で取得する経路を確認。二つの出力を直接独立配線する経路とは異なる |
| 任意の GH 部品のネイティブ多出力・可変 fan-in | 未対応 | ポートを追加できると仮定せず、明示の中継ノード・別の部品で再構成する |

試験形式の元作品を上書きせず、必要に応じて「試験形式のコピーを保存」を使う。
通常版で開く必要があるなら「通常形式のコピーを保存」の結果を別ファイルで
開いて確認する。変換できない配線は拒否されるため、元の試験形式を残す。
どちらも .morph の拡張子を持つ場合があるが、形式の中身は同じではない。
本書は試験形式を標準保存形式として推奨しない。

根拠: [src/multi_port.rs L17-L104](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/multi_port.rs#L17-L104)、[src/multi_port.rs L589-L604](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/multi_port.rs#L589-L604)、
[src/main.rs L120-L130](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/main.rs#L120-L130)、[src/typed_port_editor.rs L643-L646](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/typed_port_editor.rs#L643-L646)、
[src/typed_port_editor.rs L467-L475](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/typed_port_editor.rs#L467-L475)、
[tests/vector_xyz_ports.rs L22](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/tests/vector_xyz_ports.rs#L22)、[tests/dispatch_named_ports.rs L27](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/tests/dispatch_named_ports.rs#L27)、
[tests/split_tree_graph.rs L11](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/tests/split_tree_graph.rs#L11)。

### Kangaroo などのプラグインに当たるノード

| やりたいこと | NODES のノード | 注意 |
| --- | --- | --- |
| ケーブル網の形状探索 | **ケーブル網の形状探索**、**ケーブル網の軸力** | 線ごとに剛性と自然長を変えられる。釣り合わないときはエラーになる |
| 力密度法 | **力密度法** | 反復なしで解く |
| パネルを平らにする | **パネルの平面化** | 角を共有したまま動かす。許すずれに届かないときはエラーになる |
| 穴のあるメッシュを包む | **シュリンクラップ** | 解像度より細かい形は丸まる |
| CAD のフィレット・歯車・板金など | **SolidCraft コマンド** | SolidCraft が必要（[SOLIDCRAFT_LINK.md](SOLIDCRAFT_LINK.md)） |

Kangaroo の自由なゴールの組み合わせや、曲げ・衝突を含む計算の代わりにはならない。

## 5. ファイルの移植はグラフと形状を分ける

| 入出力 | 判定 | 使い方・制約 |
| --- | --- | --- |
| .morph | 実装済み | NODES の編集可能な作品。元の GH 定義は別に保存 |
| .morphpart | 実装済み | NODES の部品形式。GH Cluster ファイルと同じではない |
| .gh（バイナリ） | 未対応 | GH 側で GHX として保存してから調査 |
| .ghx 構造検査・移行レポート | 実装済み | inspect-ghx / migration-ghx。元 XML や未対応部品情報を保持するレポート。スクリプト実行・自動置換はしない |
| .ghx から .morph 変換 | 部分対応 | Number Slider、Construct Point、特定 GUID の Add / Subtract / Multiply が候補。許可された構造・型・配線だけ。非対応設定・外部部品等で変換全体を拒否 |
| .gh / .ghx への書き戻し | 未対応 | GH に戻せる編集定義として扱わない |
| STL / OBJ / 3MF | 実装済み | 形状メッシュの読み込みと書き出し経路。元のパラメトリックグラフ・厳密曲面には戻らない。属性・単位は形式ごとに確認 |
| PLY | 部分対応 | メッシュ書き出し経路あり。通常メッシュ入力の形式一覧にはない |
| 3DM | 部分対応 | メッシュ入力、別経路の厳密 B-rep 読込、3DM 出力。Rhino の任意のオブジェクト・曲面・属性を保証しない |
| STEP | 部分対応 | 厳密形状の別の入出力経路。対応形状の制約、トポロジー・単位・寸法の確認が必要 |
| IGES / IGS | 部分対応 | STEP 用の入出力経路が拡張子で IGES に分岐する。B-rep に対応するが部分読込を拒否し、面だけのファイルなどは非対応の場合がある |
| G-code | 部分対応 | G-code ノードの結果を書き出す経路がある。GH 定義や造形メッシュの互換形式ではなく、実機プリンタの対応・安全性は別途確認 |
| FBX / glTF 等の全 CAD/CG 形式 | 未確認 | 今回の通常メッシュ入出力経路の確認対象外。登録・拡張子だけで対応とは判断しない |

### GHX を試す

Windows のターミナルから nodes-cli を使用できる状態で、元の GHX のコピーを
使う。以下の出力ファイルは既存の重要なファイルを避けて新しい名前にする。

```text
nodes-cli inspect-ghx original.ghx inspection.json
nodes-cli migration-ghx original.ghx migration.json
nodes-cli convert-ghx original.ghx migrated.morph
nodes-cli evaluate migrated.morph
```

1. レポートの未対応コンポーネント、未解決ワイヤ、外部ライブラリ、警告を確認。
2. `structural_conversion_succeeded` は構造変換の成功で、数値互換ではない。
3. 変換できない箇所は手動再構成する。候補名だけで互換と思わない。
4. 変換が成功しても枝・点・境界寸法・面向きなどを元の GH 側と比較する。

動作確認用の既存素材: [scalar-point.ghx](../examples/interop/scalar-point.ghx)。
この素材の期待点は (7, 2, 3)（[src/ghx.rs L1033-L1051](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/ghx.rs#L1033-L1051)、
[グラフ相互運用の説明](GRAPH_INTEROPERABILITY.md)）。本書の作成時に CLI
で実行した結果ではない。

根拠: [src/ghx.rs L346-L353](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/ghx.rs#L346-L353)、[src/ghx.rs L719-L804](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/ghx.rs#L719-L804)、
[src/ghx.rs L903-L933](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/ghx.rs#L903-L933)（限定的な二つの Slider の MergeTree 変換も存在）、
[src/bin/nodes-cli.rs L598-L618](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/bin/nodes-cli.rs#L598-L618)、
[GHX 移行レポート仕様](development/GHX_MIGRATION_REPORT.md)。
形状入出力: [src/import.rs L60-L104](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/import.rs#L60-L104)、
[src/stl_export_ui.rs L314-L317](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/stl_export_ui.rs#L314-L317)、[src/file_picker.rs L94-L122](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/file_picker.rs#L94-L122)、
[src/app.rs L982-L1020](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L982-L1035)、[3DM 平面 NURBS 読込](development/3DM_PLANAR_NURBS_IMPORT.md)、
[入出力詳細](IO_NOTES.md)、[IGES 入出力分岐](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/nurbs_nodes.rs#L1542-L1649)、[カーネルの IGES 読込](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/kernel_bridge.rs#L1983-L2004)、[IGES fixture](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/tests/kernel_iges_surface_references.rs#L4)。同じ拡張子でも読み込み・書き出しの双方で対応範囲を確認する。

## 6. 移行のチェックリスト

- 元の .gh/.ghx と Rhino の形状データを保管する。作業はコピーで行う。
- GH 側で入力値、単位、パス、枝ごとの項目数、出力別の値、期待寸法を控える。
- まず数値、点、単純形状などの小さい部分グラフを通常版で再構成する。
- 多出力、可変入力、Null、外部プラグインを使う箇所は切り分ける。
- .morph を別名保存、開き直し、入力を変え、期待した部分だけが更新されるか確認する。
- メッシュ交換では三角形化・単位・座標・面の向き、厳密 CAD 交換では境界・面・
  体積・トポロジーを比較する。エラーがあるときは形状を黙って近似しない。

## 7. 検証証跡と再現方法

以下は基準 SHA でソース・テストの存在と契約を照合した記録。
この執筆環境から Windows GUI、Rust テスト、Grasshopper は実行していない。
各テストの成功件数は記載しない。実測・実機比較とソース調査を区別する。

| 照合対象 | 基準 SHA の既存テスト・コード | 確認内容 |
| --- | --- | --- |
| GUI 検索とショートカット | [src/app.rs L5779](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L5779)、[src/app.rs L6835](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L6835) | ノード追加と操作検索の区別、日英語句 |
| Tree 基本と照合 | [tests/data_tree_tests.rs L41](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/tests/data_tree_tests.rs#L41)、[tests/data_tree_tests.rs L198](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/tests/data_tree_tests.rs#L198)、[tests/data_tree_tests.rs L225](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/tests/data_tree_tests.rs#L225) | 枝・空枝・Longest/Shortest/Cross の期待値 |
| XYZ / Dispatch | [tests/vector_xyz_ports.rs L22](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/tests/vector_xyz_ports.rs#L22)、[tests/dispatch_named_ports.rs L27](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/tests/dispatch_named_ports.rs#L27)、[tests/multi_output_evaluation_regressions.rs L59](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/tests/multi_output_evaluation_regressions.rs#L59) | 保存・独立した出力・側選択との区別 |
| GHX | [src/ghx.rs L1033-L1081](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/ghx.rs#L1033-L1081)、[src/ghx.rs L1129-L1173](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/ghx.rs#L1129-L1173) | 点、算術、未知部品、非対応配線の拒否 |

リポジトリのルートで再現する例（未実行）。

```text
cargo test --locked --test data_tree_tests
cargo test --locked --test vector_xyz_ports
cargo test --locked --test dispatch_named_ports
cargo test --locked --test multi_output_evaluation_regressions
cargo test --locked --test split_tree_graph
cargo test --locked ghx::
cargo test --locked --bin NODES node_search_keeps_ctrl_k_and_command_palette_uses_ctrl_shift_p
```

基準 main の [Check 48285624337](https://github.com/07egta/NODES/actions/runs/48285624337)
は調査時 pending。PR head の Check は PR 本文で別途追跡する。
後続の main に更新する際は、リンク先の実装、入力ポート、CI、実機操作を再照合し、
新機能が存在するというだけで GH 全互換へ格上げしない。
