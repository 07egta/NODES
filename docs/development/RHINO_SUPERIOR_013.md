# Ω013 — NURBS 曲線数値基盤

基準: `e0ba6a0db6947954963824bd88fcb2312ec690fe` (main, 2026-11-29 JST)。
担当: curve_geometry.rs と既存 curve_geometry_tests.rs の数値基盤。AI: ChatGPT。
#48 は統合済み、#139 は閉鎖・未マージ、#153 は交差の保守的除外で別担当。
確認した open PR の変更ファイルに曲線基盤の重複なし。main の PR 起点 CI は取得結果なし。
AGENTS、CONTRIBUTING、Cargo.toml、NODE_COVERAGE、ROADMAP、STATUS、ARCHITECTURE、CURVE_ENGINE、SOLIDCRAFT_CHANGES を参照。
SolidCraft の既存 Bézier 分解・bridge は変更しない。新依存、保存 schema、registry、port key の変更なし。

## 調査
- https://developer.rhino3d.com/guides/opennurbs/nurbs-geometry-overview/ (2020): 曲線の定義・多重度・完全ノットベクトルと Rhino の短縮表現の差。
- https://pages.mtu.edu/~shene/COURSES/cs3621/NOTES/ : B-spline/NURBS の数学的説明。独立実装を維持。
- https://docs.mcneel.com/rhino/8/help/en-us/commands/reparameterize.htm : Rhino 8 の再パラメータ化は形状を変えない。NODES の正規化評価と区別する。
GH1/GH2 の外部 oracle、Rhino 9 実機は未取得。互換 VERIFIED とはしない。

## 目的
正規化曲線評価の導関数が native parameter の単位変更で壊れる問題と、非 clamped knot の幅が f64 を超える場合の補間係数を修正する。native knot 表現、既存周期・円錐曲線・Bézier 分解は保持。
環境に Rust/Cargo と GitHub への直接 clone がないため、GitHub connector で逐次保存し draft PR の CI で検証する。未検証マージ禁止。
