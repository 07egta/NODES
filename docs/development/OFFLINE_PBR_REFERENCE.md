# #1255 オフライン PBR 参照レンダラー

基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。関連 [#1255](https://github.com/07egta/NODES/issues/1255)。

## 着手時監査

- [#1085](https://github.com/07egta/NODES/pull/1085): 未マージ。照明設定、既存 preview の限定照明。面光源/HDRI は設定のみ。
- [#1086](https://github.com/07egta/NODES/pull/1086): 未マージ。PBR パラメータ/割当/テクスチャ参照。実描画なし。
- [#1098](https://github.com/07egta/NODES/pull/1098): 未マージ。タイル PNG・線形 AA・透過・CPU depth rasterizer。PBR なし。
- main の `visual_color`、`graph_api`、`model::Mesh`、`persistence::save_bytes_atomic`、既存 PNG codec を再利用する。未マージの PR にコンパイル依存しない。
- 通常ビューポート、GPU 移行、共有材質ライブラリ、タイル画像出力、.morph、幾何カーネルは変更しない。参照レンダラーを専用 Rust CLI に限定する。

初期計画: 有限な入力・解像度・サンプル・交差試行の上限、協調中止、線形照明/露出/sRGB、直接 GGX、遮蔽、限定反射/間接光、透明背景、独立画素 oracle。未実装の機能は診断・制限として記録する。未検証でありマージしない。
