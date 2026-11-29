# Ω012 — 解析曲線精度・担当記録

着手: 2026-11-29 JST。基準 main: `e0ba6a0db6947954963824bd88fcb2312ec690fe`。
担当: ChatGPT (GPT-6.2)。専用ブランチ: `omega100/012-analytic-curve-precision`。
AGENTS.md、CONTRIBUTING.md、Cargo.toml、NODE_COVERAGE.md、ROADMAP.md、STATUS、ARCHITECTURE、曲線実装、既存テスト、関連PRを確認。

## 現状と分担
- src/curve_geometry.rs: 線・折れ線は一次NURBS、円・円弧・楕円は有理二次NURBS、ヘリックス/線形半径スパイラルは解析式。表示分割は独立。
- src/curve_nodes.rs: CNR円・3点円/弧は3D。XY円弧・楕円・スパイラルは既存ポートを維持。既存Polygon/Helixも実装あり。
- 放物線・双曲線専用生成、開始接線指定、任意平面の全定義方式、GHの角度区間/複数出力互換は未完。
- PR #48 は統合済み。既存NURBSとSolidCraft bridgeを利用し、新規依存なし。
- #213 (点/平面)、#212/#214/#215 (共有registry)、#153 (曲線交差) と競合を避ける。今回は registry・保存schema・交差・公差方針を変更せず既存曲線経路の精度を優先。
- Issue #210 の版付きGH独立期待値はまだ入手していない。GH VERIFIED は宣言しない。

## 公開資料（2026-11-29調査）
- https://docs.mcneel.com/rhino/8/help/en-us/commands/arc.htm : Rhino 8 の中心/3点/接線/傾斜平面などの定義方式と近似との区別。
- https://docs.mcneel.com/rhino/8/help/en-us/seealso/sak_curve.htm : Rhino 8 の二次曲線、放物線、双曲線、らせんの分類。
- https://docs.mcneel.com/rhino/8/help/en-us/commands/circle.htm : 半径、直径、3点、法線等の入力方式。
- https://docs.mcneel.com/rhino/8/help/en-us/commands/helix.htm : 巻数とピッチ、軸、向き。現行NODESの入力仕様と同一とはみなさない。
- https://developer.rhino3d.com/guides/opennurbs/nurbs-geometry-overview/ : 次数1/2、重みを含むNURBSの数学的表現。ノットの保存表現の差に注意。
- https://grasshopperdocs.com/components/grasshoppercurve/arc.html と https://grasshopperdocs.com/components/grasshoppercurve/ellipse.html : GH1 (非公式索引) の平面/角度区間/複数出力との差分。
- https://www.rhino3d.com/docs/grasshopper2/specs/ : GH2公式索引（取得時1419件、保存済みinventory版は9.3.26329.6001）。GH1とは分けて扱い、未確認コンポーネント詳細はUNKNOWN。
- https://www.rhino3d.com/9/new/ : Rhino 9公開機能概要。具体的なGH2評価挙動の証明には使わない。
- https://www.math.umd.edu/~wmg/Marsh.pdf : D. Marsh, Applied Geometry for Computer Graphics and CAD, Lemma 7.23 の円弧の二次有理Bezier表現（数学式のみ参照）。実装コードは独立。
 
## 実装単位
1. 円弧の大きな開始角で小さい掃引が消える現象と、軸積/3点円のスケール依存性を検証し、既存の有理NURBS基底で修正。
2. 既存ノード経路の半径のゼロ/負値、3D、逆方向、閉曲線、接線、単位スケールを回帰試験に追加。
3. 放物線・双曲線の有理/多項式表現、開始接線指定等は既存registry担当と調整して次の実装単位へ。
 
## 検証環境
コンテナに cargo/rustc がなく、直接GitHub git接続も名前解決不可。認証済みGitHubコネクタを使用。ローカルRust品質ゲート/実GUIは未実施。mainのcommit statusは空、取得可能なPR-triggered workflow runsも空だったため最新main CI結果は断定しない。ドラフトPRのCIでCONTRIBUTINGのゲートを確認する。
