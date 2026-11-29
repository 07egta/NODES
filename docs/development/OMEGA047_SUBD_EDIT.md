# Ω047 — SubD 編集（段階1）
 
- 着手基準 main: e0ba6a0db6947954963824bd88fcb2312ec690fe
- 担当: ChatGPT GPT-6.2。Rustのみ、依存追加なし。main直接push・mergeなし。
- 関連: #48 と #67 はマージ済み。#146 のブラシ・ソフト選択もマージ済みのため再実装しない。#139 は閉鎖・未マージ。Ω046 は別担当、ケージ型/細分契約は変更しない。
- 現行の `Cage::extrude_face` と `EditOp::Extrude` は個別面の逐次押し出し。既存 JSON の再生順・頂点番号を変えない。
- 今回は独立の領域押し出し操作を追加する。選択面の共有辺に内部側壁を作らず、境界頂点を複製して内部点は移動する。折り目を新旧の実在辺へ写す。入力/出力の位相を検査する。T-spline の暗黙変換は拒否する。
- 参照（操作仕様のみ、コード・文言のコピーなし）:
  - Rhino 8 ExtrudeSubD: https://docs.mcneel.com/rhino/8/help/en-us/commands/extrudesubd.htm （頂点法線方向の押し出し）
  - Houdini Poly Extrude 2.0: https://www.sidefx.com/docs/houdini/nodes/sop/polyextrude.html （連結面と個別面を区別）
  - Rhino 8 Bridge: https://docs.mcneel.com/rhino/8/help/en-us/commands/bridge.htm （同数の境界辺を要求。異数の対応は別途設計）
  - Rhino 8 Inset: https://docs.mcneel.com/rhino/8/help/en-us/commands/inset.htm （group/single を区別）
- 全 Rhino 9 / GH 互換を宣言しない。自己交差の一般保証・厳密 B-rep は別課題。Bridge/Knife/Inset/Bevel/Fill/Spin Edge/edge loop は未着手。
- ローカル: GitHubへの直接ネットワーク接続不可、cargoなし。GitHub connectorによるコミットとPR CIで検証する。GUI/実機性能未検証。
