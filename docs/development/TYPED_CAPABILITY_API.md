# 能力カタログと型付き操作 API v2（#1033）

## 対応範囲

`nodes::graph_api::capabilities` は既存の安全 Graph API v1、annotations、
multi_port と既存 CLI の STL 出力を再利用する追加レイヤー。旧
`nodes-cli catalog/build/apply/export-stl` と .morph 保存形式は変更しない。
MCP transport、個別演算、評価器、GUI は変更しない。

基準 main: db4e2d07ffa13e790e50d19e52a29ba082d2fdcd（初回実装 b6adb9e から更新）。
#809（読み取り専用 MCP）、#943（隔離 revision 付き MCP）、#945（型付き計画）
の変更ファイル・概要を確認し、それらの実装は取り込まない。
#1042 は通常グラフのネイティブ複数入出力、#1063 は共通 CAD コマンド
レジストリを担当する。この PR は両契約の統合先を明示するが先取りしない。

## 発見

```sh
nodes-cli capabilities
```

標準出力は既存の CLI JSON envelope（cli_version / api_version / ok / result）。
result.catalog.capability_version は 2、既存 Graph API は 1。カタログは
NodeKind::all / spec / node_access / multi_port::declared_outputs から毎回生成。
実行可能なノードだけでなく、ブロックされたノード、旧ライブラリ alias も列挙する。
カタログの列挙は実行権限ではない。

- kind: NodeKind の既存 snake_case serde ID。
- inputs: 安定した入力キー（現行モデルの文字列 ID）、ラベル、型、アクセス、
  数値入力の default/minimum/maximum/integer、step、単位と確認状況。
- outputs: 既存 PortId（primary=0、XYZ と Dispatch の ID は既存定義）、
  型、ラベル、単位、通常 v1 で実行可能か、試験形式で宣言されるか。
- unit_status=not_declared / unit=null は **単位不明**。無次元と同一ではない。
  InputSpec に単位フィールドがないため確認済みの基本形状・角度のみ記載。
  他ノードの単位を推測で補わない。
- accepted_source_types は実登録された出力型を DataType::accepts で絞った
  型互換候補。権限、ノード状態、型変換後の値、循環、実評価の成功は別途検証する。
  native_v1_operations はノード（add/move/remove/group/ungroup）と入力
  （connect/disconnect/set/reset）ごとの静的な適格性を表す。既存の許可ポリシー、
  数値既定値の有無、既定ノードの構造検証を使用し、ホストの認可を代替しない。
  limits にはリクエストバイト数、合計編集数、ポート編集数、ノード数、
  グループ名バイト数を公開する。CAD の Schema enum とコマンド ID は
  同じシリアライズ済み CadCommand を利用する。
- native_max_connections と experimental_max_connections は現行の 1。
  #1042 後に実グラフの PortRef/順序付き fan-in 契約を利用する。
- schemas.graph / schemas.ports / schemas.cad は JSON Schema Draft 2020-12。
  graph の追加可能な kind enum は allowlist と既定ノードの安全な構築・
  検証結果から動的生成される。untrusted_graph_allowed はポリシーの判定、
  native_v1_addable は既定状態からの追加可否。既定の script 等で拒否される
  場合は native_v1_add_unavailable_reason=default_node_rejected。
- settings は通常の入力ポートと区別した既存数値設定。__data_matching、
  __tree_port:<input>、__wire:<input> の選択肢を既存 validate_parameter
  で検証し、numeric_schema.enum に公開する。__wire は表示専用。
  default_branch_matching は既存の ordinal / legacy path 方針。
  Graph API v1 の set をそのまま使い、reset は従来どおり数値入力のみ。
  例: {"op":"set","node":"1","input":"__tree_port:a","value":1}。
  設定の公開は実行権限を付与しない。

## 通常グラフの編集

```sh
nodes-cli capability-apply input.morph edits.json output.morph --timeout-ms 5000
```

```json
{
  "capability_version": 2,
  "graph": {
    "api_version": 1,
    "edits": [
      {"op":"add","alias":"size","kind":"number","position":[0,0]},
      {"op":"set","node":"size","input":"value","value":25},
      {"op":"add","alias":"solid","kind":"box","position":[200,0]},
      {"op":"connect","from":"size","to":"solid","input":"width"}
    ]
  },
  "groups": [
    {"op":"add","name":"寸法制御","nodes":["size","solid"]}
  ]
}
```

Rust: parse_graph_request / apply_graph。既存 Graph API v1 の
add/connect/set/disconnect/reset/move/remove を同じ制約で実行した後、
groups の add/ungroup を順に実行。ungroup は既存 annotations::ungroup と同じく
指定ノードを含む全グループを解除し、ノードは削除しない。
グループ ID は現行保存モデルにないため配列インデックスを安定 ID として公開しない。
未知メンバー、重複メンバー、空グループ、不正名、上限超過は拒否。
途中失敗時は元グラフに一切反映しない。CLI は評価成功後に既存の保存処理を呼ぶ。
返却 node_ids は JS の整数丸めを避けるため decimal string。

## 明示ポートの配線（試験形式専用）

```sh
nodes-cli port-edit tagged-input.morph port-edits.json tagged-output.morph
```

```json
{
  "capability_version": 2,
  "edits": [
    {"to":"1","input":"a","expected":null,"next":{"node":"0","port":1}}
  ]
}
```

Rust: parse_port_request / apply_port_wires。
既存 PortProject の比較交換 replace_input_wire を利用。
expected/next の null は未接続/解除を明示し、省略は拒否。
未知ポート、未知ノード、型不適合、循環、古い expected、同一入力への
重複操作を拒否。ID は既存 PortId、node は正規化済み u64 十進文字列。
このコマンドは構造検証と tagged 形式の別ファイル保存のみを行い、
評価はしない（evaluation_performed=false）。通常 v1 ファイルへの暗黙変換、
ordered fan-in、通常グラフの複数出力を提供しない。既存
PortEvaluator::evaluate_safe での評価が必要な場合はライブラリから利用する。

## CAD コマンド

```sh
nodes-cli cad input.morph command.json output.stl
```

```json
{"capability_version":2,"command":"export_stl"}
```

CadRequest / CadCommand をデシリアライズして既存 CLI export_stl を呼び出す。
従来どおり Output ノードの非空メッシュ、評価成功、パス分離、STL の mm 単位を
検証。JSON 内にパスや任意コマンドを受け付けない。パスは明示的なローカル
CLI 引数のみ。#1063 の共通レジストリと #1062/#1052 の独立オブジェクト
ID が未統合なので、独立オブジェクト編集や GUI 操作を実行可能と偽らない。
export_stl はグラフ由来形状の出力であり、直接 CAD モデリングとは別。

## Schema と実行の境界

構造 Schema は宣言済みキー、型、必須項目、未知フィールド、版、配列上限を規定。
個々のノードの数値範囲はカタログ inputs.numeric_schema を使用する。
グラフ依存の型・循環・ノード ID の存在、許可ポリシー、別名の一意性、
u64 範囲、UTF-8 バイト長、合計編集上限、IEEE 浮動小数点の表現、評価成功等は
実行 API で追加検証する。Schema 合格だけで実行の成功を保証しない。
JSON リクエストは 1 MiB 上限。CLI/ライブラリ以外の transport 側の認証・
権限・revision は各担当で保持する。

## 検証

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --bin nodes-cli --locked
python tests/capability_schema_check.py target/debug/nodes-cli
```

Python の独立 Schema 検証スクリプトは jsonschema（Draft202012Validator）を
別途導入した環境で実行する。Rust の追加テストは許可リスト・登録網羅性、
数値境界・失敗時 rollback、XYZ の明示配線、未知ポート、古い expected、
未知 JSON キー、全登録 kind の実際の追加可否と schema enum の一致、予約設定の
有効・無効値および rollback を検証する。CI/ローカル Rust 検証は未実行の状態で引き渡す。

## 未統合依存の契約テスト（2026-12-07）

- #1042 / #1117: `PortGraph::replace_inputs_batch` は canonical input key
  と既存 PortRef の順序付き expected/next 配列を同じ変更前状態で照合し、
  完成候補全体を検証する。単一 endpoint の試験形式に配列を混ぜない。
  native_multi_port.available=false を維持し、独立 Schema/CLI fixture で
  配列を拒否し、未知 u32 出力 ID の拒否と入力ファイルの不変性も確認する。
  統合後は実 PortGraph の型・順序・原子性を使用する。
- #1063 / #1106 / #1124 / #1169: CommandKind::ALL/id/steps と
  Step::unit/selection_requirement/validate_arg が共通レジストリの契約候補。
  現時点では direct_object_registry.available=false。cad.line、cad.box、
  cad.move_brep を STL アダプターで誤実行しないことを独立 Schema/CLI
  fixture で検証する。正式統合後はレジストリから自動生成し、ホスト側の
  revision/preview/confirm と選択条件を尊重する。
- 独立 CLI fixture で disconnect/reset/move/remove/ungroup の保存結果も
  検証する。これらは既存 Graph API/annotations の呼び出しであり、
  ネイティブ PortGraph や直接 CAD 実装の重複ではない。

残件: 全ノード単位の正式メタデータ、全ての本来の多出力と native #1042、
#1063 共通 CAD レジストリ・独立オブジェクト操作、#1049/#1068 統合試験。
#1033 を完了扱いにしない。

## 複数出力カタログの追加契約（#1033）

現行の `multi_port::declared_outputs` が宣言する全種類を対象とする。
通常 v1 の Result（ID 0）を維持し、Point 型の結果を持つ全ノードでは
X/Y/Z（ID 1/2/3）、SetDispatch では A/B（ID 1/2）を列挙する。
`index` は現行宣言順のゼロ始まり位置であり、ID とは別の属性。
各出力の `description`、`role`、`experimental_delivery` と、
ノードの `output_count`、`dynamic_outputs=false`、
`output_declaration=fixed_by_node_kind` を追加する。出力数は種類で固定。
secondary は試験形式で接続または要求された場合に既存アダプターで評価される。
A/B は legacy side の入力とは独立するが、baked Dispatch の単一結果から
復元できない（experimental_requires_unbaked_source=true）。
通常 v1 の出力許可は従来の policy を保持する。
Point の mm は維持し、ベクトルの成分や他の未確認単位を mm と推測しない。

公開 GH1 資料との出力シグネチャ差は `grasshopper_outputs` に記録する。
- [Construct Point](https://grasshopperdocs.com/components/grasshoppervector/constructPoint.html)
  は Point のみ。NODES の XYZ は
  [Deconstruct](https://grasshopperdocs.com/components/grasshoppervector/deconstruct.html)
  に相当する追加投影であり、同一コンポーネントではない。
- [Vector XYZ](https://grasshopperdocs.com/components/grasshoppervector/vectorXYZ.html)
  は Vector/Length。NODES は Point 型の tuple と XYZ を持つが Length ポートはない。
  [Deconstruct Vector](https://grasshopperdocs.com/components/grasshoppervector/deconstructVector.html)
  の XYZ と構造上関連するに留まる。
- [Dispatch](https://grasshopperdocs.com/components/grasshoppersets/dispatch.html)
  は List A/B。NODES は追加の legacy Result と tagged 専用 A/B を持つ。
- その他の Point 型結果のノードは投影の存在と GH 同等性を区別する。
  unreviewed_projection は個別 GH 対応未確認。not_reviewed も未確認を意味する。
  GH1 実機、GH2、Data Tree 完全互換を主張しない。

#1042/#1043/#1046/#1047 の未統合ポート（例えば grouped Sort List、
曲線・曲面評価、動的 Cluster）は宣言に追加しない。統合後に同じ
実レジストリを使って公開する。追加テストは全登録 kind の宣言順・ID・型・
ラベル、単位状態、固定出力数、実 CLI JSON と既存 PortEvaluator の
Point/ConstructVector/Dispatch の独立数値 fixture を照合する。
既存 Check の全ターゲット Rust テストで実行される。

## 登録メタデータの追加監査（#1324 連携）

#1324 の `src/help.rs` と既存登録仕様を参照し、入力型が Number の場合のみ
明示的な括弧付き単位と限定された確認済みの単位を公開する。deg/rad/mm のほか、
1 は無次元倍率、count は個数、index は選択番号を表す。未記載は null のまま。
Degrees/Radians の主出力は変換後の単位、ベクトルの XYZ は引き続き不明とする。
形状出力の mm は座標系の規約であり、数値スカラー型を意味しない。
入力と出力の type_label_ja、登録済み keywords を追加する。Cluster の入力は
定義依存の予約枠であり、固定された実インスタンスの端子とは限らない。
evaluation_guaranteed=false は登録や静的適格性が実評価の成功を保証しないことを示す。

CAD コマンドの列挙は CadCommand::ALL の網羅 match から生成する。
実装済み export_stl のみ、CLI 引数（JSON 本体とは別）、出力型と形式、既定値、
出力ノード条件、パス制約、造形可能性未検証を公開。#1063 の直接 CAD コマンド
登録機構と実行経路は未統合なので available=false を維持する。
GUI のパレット操作や #1324 のヘルプ UI は変更しない。Graph API の権限も変更しない。

独立 Rust テストで全 kind の名称・説明・キー・型・アクセス・数値既定値・範囲・
ステップを登録 spec と照合し、代表単位・Cluster・CAD の可否を確認する。
既存 Python fixture では実 CLI の STL 形式、単位、造形可能性の非保証と、
同一入力/要求パス・異なる拡張子の拒否を照合する。Python は既存開発テストのみ。
テストは対象 head の CI 確認まで未検証と扱う。
