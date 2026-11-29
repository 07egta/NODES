# Ω055 曲面パネル・UV 模様転写

基準 main: `e0ba6a0db6947954963824bd88fcb2312ec690fe` (2026-11-29 JST)。main の Check 46223150981 は着手時進行中。既存 PR #216（GH Curve/Surface 追加）および #218（曲面境界診断）との共有 registry 競合は統合担当が確認する。panel / mapping / panelization の Issue/PR 検索では該当なし（検索漏れの可能性あり）。独立担当は UV 曲線転写、三角/四角パネル輪郭、局所面積倍率・軸角度の診断。共有型・保存schema・既存IDは変更しない。SolidCraft 統合 #48 と docs/SOLIDCRAFT_CHANGES.md の方針を確認し、今回は既存 Surface の正規化 UV 評価を再利用する。新しい依存なし。

## 調査と比較条件
- [Rhino 8 FlowAlongSrf](https://docs.mcneel.com/rhino/8/help/ja-jp/commands/flowalongsrf.htm): UV パラメータの偏りで伸縮が生じ、トリムと構造保持で挙動が異なる。今回の XY→UV 折れ線近似は一般3D変形・再フィット・構造保持ではない。
- [Rhino 8 command reference](https://docs.mcneel.com/rhino/8/help/en-us/commandlist/command_list.htm): 操作範囲の比較起点。Rhino 9 / GH1 / GH2 の数値互換は未確認。
- [First fundamental form, UCI lecture notes](https://www.math.uci.edu/~shoos/teaching/147A/Lecture/147A.pdf): 面積密度 |Su×Sv| と接線の内積から角度を求める数学的定義。コードの転用なし。
- src/generative/panels.rs はメッシュ三角形の縮小輪郭、src/generative.rs の TriPanels/HexPanels は平面格子、src/surface_nodes.rs の DivideSurface は UV 点格子。曲面上の模様・輪郭・局所歪みは別機能。

## 作業開始
固定標本数の近似として実装し、周期軸の明示的な巻き戻し、球極の縮退、非周期範囲外、出力上限、キャンセルを検査する。局所微分診断は面積の積分や製造可能性の証明ではない。測地距離均等化・六角タイルの自動境界裁断・穴トリム・厚みは後続。Rust/cargo は現在のローカル環境に存在せず、git clone も DNS 不可。GitHub connector で作業を保全し、CI 未成功のままマージしない。
