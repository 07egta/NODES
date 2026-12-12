# 数値演算・Grasshopper互換性監査

監査日時: 2026-12-08 JST  
基準SHA: 29305e2b9b9015ac1143966cab004438eed03623

## 対象

- 基本演算: Add / Subtract / Multiply / Divide / Modulo / Power
- 標準Mathノード: MathSquareRoot / MathLn / MathLog10
- 数学ノード: Root / Logarithm
- 対象は有限binary64スカラー値。GrasshopperのGeneric Dataに対する点・ベクトル等の型オーバーロードや複素数はこの監査の対象外。

## 実装監査

| 対象 | 実装位置 | 確認した契約 |
|---|---|---|
| Add / Subtract / Multiply / Divide / Modulo / Power | src/engine.rs の個別ノード分岐 | 有限数値入力を要求し、ゼロ除算・ゼロ除数の剰余・不正な実数べき乗・非有限結果をエラーにする |
| MathSquareRoot / MathLn / MathLog10 | src/gh_gaps.rs | 平方根は負数を拒否、対数は真数が正であることを要求し、出力が有限か検査 |
| Root / Logarithm | src/math_nodes.rs | Rootは正整数次数と実数領域を検査、Logarithmは真数>0、底>0かつ底!=1を検査し、出力が有限か検査 |
| 入力値 | src/model.rs の Value::number | NaN / +Infinity / -Infinity を数値入力として受け付けない |

このPRでは共通評価器・engine.rs・Value型・Data Tree・SIMDバッチ経路を変更しない。演算の既存挙動を独立したグラフテストで固定し、担当ノードの入力UI範囲だけを修正する。

## 修正

MathLn / MathLog10 / Logarithm の底入力は、実行時には正数である必要がある一方、UIの最小値が 1e-9 だったため、それより小さい有効な正数を入力範囲から除外していた。最小値を0に変更し、厳密な定義域（0より大きいこと、底が1でないこと）はノード実装で引き続き検証する。0を有効な対数入力にしたわけではない。

## 数値境界の結果

- +0 / -0 による除算・剰余はエラー。
- NaN / +Infinity / -Infinity は入力として拒否。ベイク境界で拒否されない場合も、数値変換時に演算へ渡さない。
- 加算・減算・乗算・除算・累乗および二乗・三乗のオーバーフローはエラー。有限の正常値へ置き換えない。
- 負の底の小数乗、0の負の指数、負数の偶数根、真数<=0、対数の底<=0または底=1はエラー。
- IEEE-754のアンダーフローによる0は有限な表現結果として保持する。オーバーフローと混同しない。
- Moduloは現行NODES仕様どおり 0 <= r < |B| のユークリッド剰余。4つの符号組合せをテストする。Grasshopperの公開コンポーネント説明は「A/Bの余り」とするだけで負数時の符号規則を明記していないため、この点のGH1実機一致は未認証。確認なしにC# remainder等へ変更しない。

## 既存PRとの調整

- #871: gh_gaps.rs / math_nodes.rs の角度単位・ベクトル・三角形計算。今回の対数仕様ハンクとは別範囲。
- #974: engine.rs / math_nodes.rs のdense SIMD経路。今回はengine.rs・batch.rsを変更せず、math_nodes.rsのLogarithm仕様のみを別ハンクで修正。
- #722: engine.rsのModulo上限丸め・gh_gaps2.rsの整数商など。今回は既存の上限境界修正を複製せず、通常値の全符号組合せを検査。
- #480: Math Blurのオーバーフロー対策。対象外。
- #594: 累積積のゼロprefix復旧。対象外。

これらのPRの未マージ差分に依存しない。mainへマージしない。

## 独立テスト

tests/numeric_arithmetic_contract.rs は以下をグラフまたはノードの公開run_item経路から検証する。

- 加減乗除・累乗の期待値、負の剰余の4符号組合せと剰余範囲
- +0 / -0 の除算・剰余
- NaN / ±Infinity 入力
- Add / Subtract / Multiply / Divide / Power のオーバーフロー
- 負の底の小数乗、0の負の指数
- 平方根、自然対数、常用対数の定義域
- 最小正subnormalでの対数
- Rootの奇数根・偶数根とLogarithmの任意底
- 対数ノードのUI最小値が0になっていること

## 公開参照と制約

- Grasshopper Maths component index: https://grasshopperdocs.com/addons/grasshopper-maths.html
- Modulus: https://grasshopperdocs.com/components/grasshoppermaths/modulus.html
- Power: https://grasshopperdocs.com/components/grasshoppermaths/power.html
- Square Root: https://grasshopperdocs.com/components/grasshoppermaths/squareRoot.html
- Subtraction: https://grasshopperdocs.com/components/grasshoppermaths/subtraction.html
- Rhino Developer Guide, numeric operations: https://developer.rhino3d.com/en/guides/grasshopper/gh-algorithms-and-data-structures/algorithms-data/

公開カタログは演算の入出力・基本定義を示すが、NaN/Infinity時のGrasshopper UIエラー表現や負数剰余の符号規則を規定していない。GH1実機がないため、それらの互換性を実測済みとは主張しない。CIの結果とRhino/Grasshopper実機照合はPR上で別途確認する。
