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

## 実装と確認状態（2026-11-29）

- PR #220、branch `omega100/042-adaptive-surface-mesh`。実装・回帰 fixture の最終コミット `25a281ebf004c58d934047a8ea2af8d76f0481ef`。距離公差と法線角度を既存 SurfaceMesh に末尾 port として追加。いずれも既定値 0、両方 0 は従来の固定分割。正値で適応モード。旧ノード ID・既存 port key・保存 schema・依存は変更なし。旧版アプリで新しい port を持つファイルを読めることは未保証。
- 各三角形の辺中点 3、重心 1、内部 3 の対応 UV 標本で距離を測る。内部で面法線と曲面法線の角度を調べ、角度公差を無効にしても反転/90度の面は再分割、特異法線はエラー。標本は曲率変化に間接的に反応するが主曲率による厳密境界ではない。
- U/V の区間全体に二分割を伝搬するので単一パッチ内に T-junction はない。球の極点、解析周期面、既存の閉じた NURBS U seam の index を共有。最大256区間/軸、200万曲面評価、キャンセル確認。収束不能を成功扱いしない。過剰な分割伝搬による性能低下は今後の改善点。
- SurfaceValue の通常プレビューは従来の固定格子、明示メッシュ出力のみ公差を指定する。STL等の後段の実機検証は未実施。
- Rust 回帰5件と手動タイミング試験1件を追加: 球/トーラスの水密な index 位相、面向き、球面重心の解析距離と面積、有理円筒の開境界と seam、パネルの独立多項式、内部 knot 折れ目、旧 port 既定値/保存復元/プレビュー不変、キャンセル/無効値/上限。Rust 実行は未確認。

## 独立した解析面による参考計算

Python 3.13.5 / NumPy 2.3.5 / Linux x86_64, AMD EPYC 9V74 のコンテナで解析面を別実装して計算した。NODES Rust 実装のテストやベンチマークではない。開始格子は 4×4、各セルを同じ対角線で二分し、同じ7標本と区間伝搬で反復。球半径10、トーラス大半径12・小半径3、パネル幅20・奥行12・中央制御点高さ20。パネルの独立式は x=20(u-0.5), y=12(v-0.5), z=80u(1-u)v(1-v)。球の独立距離は三角形重心と原点の距離から、パネルの独立距離は各三角形上の8分割重心座標格子から求めた。

| fixture | 距離公差 | 角度° | U×V区間 | 三角形数 | 標本偏差 | 標本法線角° | 解析独立偏差 | 面積相対誤差 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 球 | 1 | 30 | 8×8 | 112 | 0.932891166 | 15.115785 | 0.829676128 | -6.843% |
| 球 | 0.1 | 12 | 32×32 | 1984 | 0.060116972 | 3.773207 | 0.053439971 | -0.441% |
| トーラス | 0.2 | 15 | 32×28 | 1792 | 0.086524298 | 7.545185 | — | -0.599% |
| パネル | 0.5 | 無効 | 8×8 | 128 | 0.274658203 | 24.0905 | 0.274658203 | — |
| パネル | 0.05 | 無効 | 26×26 | 1352 | 0.042800903 | 7.03817 | 0.042800903 | — |

球の 0.1 公差例: Python の全反復で 19,040 誤差標本、単発参考計測4.653ms（Rust速度ではない）。標本法線角は角度無効の参考計算でも計算した。後続の反転検査追加の前に実施したが、上表の形状・標本ではいずれも最終法線角90°未満。連続曲面上の真の最大偏差、自己交差、製造可能性を保証しない。

## 次の作業

- SolidCraft の既存 `crates/sc-kernel/src/tess/cdt.rs` は spade の制約付き Delaunay、`Fill` の厳格モード、領域分類を既に持つ。 `tess/mod.rs` と `crates/sc-geom/src/tess.rs` の共有境界・面分割経路を再利用する。新たな CDT や依存を導入しない。 `src/polygon_triangulation.rs` の穴付き公開経路への接続は未着手。既存 `Region2::triangulate` の slab 表示結果を厳密な indexed 境界保持と混同しない。公開仕様参考: https://www.cs.cmu.edu/~jrs/jrspapers.html
- 一般 NURBS 極点・トリム、別パッチ間の共通辺標本と公差達成、鋭い局所曲率の取りこぼしに対する証明可能な誤差評価、異方性細分化、CLI/GUI 操作、製造出力の水密性・自己交差、Rhino/GH 版付き oracle は残る。
- branch checkout 後 `cargo fmt --all -- --check`、`cargo check --all-targets --locked`、`cargo clippy --all-targets --locked -- -D warnings`、`cargo test --all-targets --locked`、`cargo build --release --bins --locked`。重点: `cargo test --test surface_kernel_tests --locked`、測定: `cargo test --release --test surface_kernel_tests benchmark_adaptive_surface_density_and_sampled_deviation --locked -- --ignored --nocapture --test-threads=1`。同一 SHA で Windows/Linux の結果を記録する。
- 作業環境に Rust/Cargo が存在せず git DNS も不通。上記 Rust ゲートと実 GUI は未実行。コミットの Actions/status API から実行結果を取得できていない。CI 確認前は draft を維持、未検証マージ禁止。
