# Ω059 物理シミュレーション・形状探索

着手: 2026-11-29 JST。基点 `e0ba6a0db6947954963824bd88fcb2312ec690fe`。担当 ChatGPT。

## 範囲

- #82 の静的ばね緩和・逆吊り・膜・布、#95 の XPBD、#162 の静的メッシュ CCD は main に統合済み。#48 の SolidCraft 幾何カーネル統合も確認。今回は幾何カーネルや既存ノード登録・保存形式を変更しない。
- #168 は GPU 物理の別担当。CPU XPBD の距離拘束診断と独立参照解による回帰を優先。既存 `step` API を保持し、固定点・床・キャンセルの契約を尊重する。
- 参照: Macklin, Müller, Chentanez, XPBD (2016), https://doi.org/10.1145/2994258.2994272 （コンプライアンスと拘束残差の数理）。Houdini Vellum 17.0 以降の https://www.sidefx.com/docs/houdini/nodes/sop/vellumsolver.html （反復と時間刻み、衝突の分離）。Grasshopper 開発者ガイド https://developer.rhino3d.com/guides/grasshopper/ （ノード契約。GH1/2 の数値同等性の証拠ではない）。独立実装、新規依存なし。
- 検証: 固定点間矛盾、ばねの暗黙時間積分の参照解、床、キャンセルと再開、時間刻み依存。GUI/CLI 接続や膜の追加検証は別段階。非物理的な設計用緩和とは区別する。
- 現環境: GitHub connector 経由で編集可能、ローカルの git ネットワーク接続不可、cargo/rustc 不在。CI で品質ゲートを確認するまで draft のまま。実機 GUI、速度、GH 互換は未検証。
