# Ω042: 公差指定の曲面メッシュ化

Base: e0ba6a0db6947954963824bd88fcb2312ec690fe (main, 2026-11-29 JST).

## 着手時の監査・調整

- AGENTS.md / CONTRIBUTING.md / Cargo.toml / NODE_COVERAGE.md / ROADMAP.md / STATUS.md / ARCHITECTURE.md を確認。
- src/polygon_triangulation.rs は単純凹多角形の耳切り法、交差・非平面・退化の拒否と面積・向きのテストを既に持つ。穴付き領域は未対応。#99 の穴埋め・位相、#215 の GH Mesh ノード、#216 の GH 曲面ノード、#167 の GPU 表示と重複しない。
- src/surface_kernel.rs の固定格子は knot 線、周期 seam、球極点の共有を既に実装。既存デフォルトを変えない。明示的 SurfaceMesh に opt-in の適応モードを設ける。
- SolidCraft 統合 #48 と docs/SOLIDCRAFT_CHANGES.md、kernel_bridge::display_mesh、crates/sc-geom/src/tess.rs を確認。B-rep 側には共有 3D 境界標本を持つ TessPlan があり、本 PR は別の Surface 型の単一パッチを対象とする。vendor と共有モデルは変更しない。
- ローカル環境には Rust/Cargo がなく、git clone は DNS で失敗。GitHub API 経由で保全し、通常の CI を使う。サブエージェント未使用。main への push/merge はしない。

## 資料と採用理由

- Rhino 8 Mesh: https://docs.mcneel.com/rhino/8/help/en-us/commands/mesh.htm — 距離と法線角の品質制御、refinement、seam の公開挙動を参考にする。NODES の標本誤差は異なる定義で、Rhino 8/9、GH1/2 互換を意味しない。
- McNeel NURBS overview: https://developer.rhino3d.com/guides/opennurbs/nurbs-geometry-overview/ — knot の重複と連続性。既存の正規化 knot 線を初期格子に含める。
- 数学: 三角形の線形補間と解析面評価の対応 UV 標本距離、面法線と解析法線の内積。tensor grid の行・列全体に refinement を伝搬し、T-junction を作らない。標本誤差であり連続 Hausdorff 上界ではない。

## 完了基準と制約

第一段階: 単一パッチの公差 opt-in、有限値・キャンセル・上限、面向き、密度と偏差、周期 seam・球極点、既存デフォルト互換。独立した解析 fixture を追加。一般トリム、穴付き CDT、別パッチ間の境界共有、厳密最大偏差証明、実機性能は別段階。
