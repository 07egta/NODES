# Params カテゴリの互換性改善

基準 main: `3fcf10c7d256823d7da57dfde5fd212e77a98422`。Issue #405 は曲線・曲面の課題なので、この PR では閉じない。

## 作業範囲
- 既存の整数・スライダー・数値一覧・点入力の境界条件、既存の値型で表現できる型付き入力と数値選択。
- 共通 Data Tree、値型、検索、キャンバス、GHX、幾何カーネルは変更しない。
- #723 の Mesh 演算修正と #686 の文字列型/Panel を尊重する。共有ファイルの Mesh 部分は編集しない。
- GH 実機との比較、Rust のビルドと CI は未実施。公開仕様からの期待値と実測を区別する。

公開資料: [McNeel: Algorithms and Data](https://developer.rhino3d.com/en/guides/grasshopper/gh-algorithms-and-data-structures/algorithms-data/)、[Grasshopper Params](https://grasshopperdocs.com/addons/grasshopper-params.html)。
