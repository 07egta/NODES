# Issue #1329: 単位・次元付きパラメーターの段階移行

基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。

## 設計・互換性

既存 `parameters` の単位・式・Number binding を拡張する。基底は mm, rad,
s, kg。角度は誤接続検出のため独立次元として扱う。N は kg·m/s² なので
内部スケールは 1000。面積、体積は長さスケールの二乗、三乗。既存
`Scalar/Mm/Cm/M/Inch/Rad/Deg` の JSON 名と値を変更しない。単位なしの
入力・既存 GH 式・既存グラフの Number と .morph v1 に変更なし。
名前付きパラメーターテーブル v1 は既存データを読めるが、新しい単位を
含むテーブルは旧実装が拒否する。旧実装への無損失逆移行は未対応。

単位付き直接入力は `2cm*3cm`、`1in2`、`2kg*3m/(2s)^2`、
`90degree`、`1radian`、`500ms`、`1kN` 等。既存 `2cm^2` は
従来通り (2cm)^2。単位の指数は各基底 ±32、次元付きべき指数は
整数定数 ±16。裸の数値/式は編集対象の従来単位として扱う。
名前付き式は従来通り $name による明示参照で最大4種類。
有限数・単位変換時の overflow と非ゼロ→ゼロ underflow を拒否。
すべての演算が正しく丸められるという保証ではない。

接続で同じ次元でも単位が違う場合は数値が違うので明示変換が必要。
`check_wire_units` の Unspecified は scalar ではない。
`connect_numeric_with_units` は両端の明示単位と数値型を確認し、失敗時に
既存接続を変えない。 `ParameterTable::audit_bound_connections` は
明示 binding または呼び出し側の入力単位表に対して既存の直接配線を
監査する。参照名が存在しない binding、宣言次元の不一致、古いノード
参照を拒否する。両端の単位が揃わない場合は Unspecified と報告する。
監査は宣言を対象とし、式の値の成功までは保証しない。
`apply_to_graph_checked` は既知の不適合を拒否し、旧単位なし入力は
継続利用可能。未指定の出力は推測しない。

## 既存 PR の差分監査

- #100 (merged) が名前付き parameter の基盤。既存式・binding を利用。
- #938 (open) の document_precision は document length/tolerance の別担当。
  parameters.rs の宣言追加と子モジュールを尊重。一般の変換ヘルパーは
  同 PR と調整し、本 PR では既存 ResolvedParameter::in_unit を利用する。
- #859 (open) は expr.rs の条件式等。本 PR の変更箇所は opt-in literal
  suffix parser の型と生成のみ。一般式の挙動は変更しない。
- #1117/#1130/#1448 は PortRef・評価・保存を担当し、#871 は GH の
  角度等、#1132/#1171 は CAD 精密操作、#1422 は STEP の単位往復。
  これらのモデル、codec、UI、数学ノードを再実装しない。

## 検証と未完了

`cargo test --locked --test dimensional_parameters_1329` は独立期待値、
旧JSON、既存作品の v1 decode/encode/decode、数値ビット、明示配線の
拒否/原子性と未知単位を対象とする。通常 Check workflow の Linux と
Windows で all-targets を実行する。CI の実測結果は Draft PR に追記。

この段階は opt-in API。一般 Graph/Value、任意のノード演算、Data Tree
/複数出力、GHX、UI の自動単位伝播と入力単位の永続化は未実装。
無根拠な型推定を避けるため、後続は #1042/#1043/#1045 の統合後に
各ポートの明示メタデータ・伝播・既存作品 migration を調整する。
