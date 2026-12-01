# Ω043 — メッシュ交差・Boolean（第一段階）

- 基点 main: `e0ba6a0db6947954963824bd88fcb2312ec690fe`（2026-11-29 JST 着手時）。
- Issue [#27](https://github.com/07egta/NODES/issues/27)。[#215](https://github.com/07egta/NODES/pull/215) の平面断面・レイ交差、[#99](https://github.com/07egta/NODES/pull/99) と Ω041 の位相/属性とは重複させない。既存 NodeKind ID・port key・保存スキーマは維持し、原子ノードは列挙末尾へ追加。
- [#48](https://github.com/07egta/NODES/pull/48) と [SolidCraft 再利用記録](../SOLIDCRAFT_CHANGES.md) を確認。MIT OR Apache-2.0 の既存 `polybool::faceted_boolean` は第1オペランドに B-rep を要求し、一般 Mesh→Mesh の直接呼び出しではない。さらに `mesh_body` は閉殻ごとに外向き化するため、入れ子の空洞を無条件に通してはならない。今回カーネルの共有契約は変更しない。
- 第一段階: 既存 `MeshSelfContact` の近似 SAT 判定・共有頂点除外を維持し、単軸スイープの候補予算枯渇を解消する二分 AABB BVH。異なる2メッシュの接触ペア数にも同じ基盤を再利用する。自己接触でゼロ件は閉性・内外・自己交差不存在の証明ではない。開いたメッシュも接触診断のみ対象とする。
- 次段階: 隣接面の異常な重なり、頑健な3D orientation、交差点/線分と共面面積、分割/再構成、入れ子の内外判定、Booleanの体積・閉性・許容差検証、原子ノード接続。接触判定だけをBooleanと呼ばない。
- 参考（公開仕様・数学のみ、他実装のソースは不使用）:
  - [Rhino 8 Mesh Boolean commands](https://docs.mcneel.com/rhino/8/help/en-us/commands/meshboolean_commands.htm) — 和差積・分割の操作契約。
  - Rhino 9/GH1/GH2 の実機比較は未実施。
  - [Guigue & Devillers, Fast and Robust Triangle-Triangle Overlap Test Using Orientation Predicates, JGT 8(1), 2003](https://doi.org/10.1080/10867651.2003.10487580) — 将来の頑健な狭域判定の根拠。
  - [Shewchuk, Adaptive Precision Floating-Point Arithmetic and Fast Robust Predicates](https://www.cs.cmu.edu/~quake/robust.html) — 3D orientation の厳密符号評価の参考。既存 NODES robust_geometry は平面向け。
- 検証環境: ローカル cargo/rustc は見つからず、直接 Git は DNS 失敗。許可された GitHub API 経由で作業し、CI 未確認のまま main へマージしない。着手時 main CI [46223150981](https://github.com/07egta/NODES/actions/runs/46223150981) は進行中。AI: ChatGPT GPT-6.2。

## 実装チェックポイント

- `c0e12b8` BVH・交差ペア、`c5790e0` 候補探索改善/回帰、`2827e52` 平面分割、`f2c7dc9` ノード/ヘルプ/保存回帰、`e94ae27` 整形修正。
- MeshContactPairs: 近似 SAT、2メッシュ、点・辺・共面接触を含む三角形ペア数。BVH探索上限3200万、狭域400万、上限時はエラー。自己接触の既存ノードでも利用。3200枚の長い非接触三角形では旧単軸全候補5,118,400ペア。新方式の期待値0（計測時間ではない）。
- MeshSplitPlane: 任意法線、共有辺上の交点の統一、向きを維持する分割。非空の正/負側順、側選択0/1/2。閉メッシュの単一単純輪郭のみ蓋生成。開いたメッシュ・複数輪郭は蓋なしのみ。80,000入力面、各側250,000頂点、断面2048頂点上限。距離1e-8以内の頂点を含む切断は拒否。蓋付きは閉性、向き、正体積、近似非隣接接触、体積保存（相対1e-8）を確認するが、隣接面の自己交差や殻包含を完全には証明しない。
- テスト追加9件（BVH 4、切断4、グラフ保存/カタログ1）。体積期待値2/6、薄板各0.0004、開面面積1.125/0.875、Box既定サイズ40の切断48000/16000。未実行の期待値を結果と混同しない。
- CI [46224707168](https://github.com/07egta/NODES/actions/runs/46224707168) と [46224801889](https://github.com/07egta/NODES/actions/runs/46224801889) は Linux fmt 失敗。取得した rustfmt 差分を修正。後続の check/clippy/test/build および Windows・GUI・GH 比較・時間測定は未確認。ドラフト維持。
- 再開: PR #224 の最新 SHA と CI を確認し、`cargo fmt --all -- --check`、`cargo check --all-targets --locked`、`cargo clippy --all-targets --locked -- -D warnings`、`cargo test --all-targets --locked`、`cargo build --release --locked`、Windows実機起動と切断ノード保存/再読込を実施。一般Boolean・メッシュによる切断・厳密交差線は残課題。

## 第二段階: 直交閉メッシュ Boolean

- `c03424a` 直交カーネル、`c20af24` 和・差・積の3ノードと回帰試験。斜面を含む任意三角形メッシュのBooleanとは別機能。既存SolidCraftのB-rep用faceted_booleanを無理に呼ばず、共有カーネルのAPIを維持する。
- 入力を軸に平行な三角形のみの、非空かつ閉じた一貫したメッシュに限定。座標平面を変えない座標圧縮と3方向の有向走査で材料セルを分類する。既存 `robust_geometry::orient2d` の認証符号、内部対角線の半開規則、殻の深さ0/1、3方向の一致、入力の有向体積とセル体積の一致を使う。一般的な3D自己交差の証明ではない。
- 各軸64座標面、全16,384セル、各入力20,000面、各方向の面訪問200万上限。隣接座標差1e-8以下は拒否。入力座標をスナップせず、格子の外境界を共有頂点で三角形分割。閉性/向き/体積差（相対1e-8）を検査。点・辺だけでつながる非多様体結果はエラー。体積のない積・完全な差は空リスト。座標圧縮で出力の面分割は変わり、UV・材質・属性保持は対象外。
- ノード: MeshOrthogonalUnion / MeshOrthogonalDifference / MeshOrthogonalIntersection。既存ID/ポートを保ち末尾追加。ユーザー向け日本語説明、graph API、実行経路を接続した。GUI実行は未確認。
- 追加期待値: 2立方体の和15、差7、積1。面接触の和16、辺・点接触の和エラー、内側2角の空洞56、再合成64、分離部品72、薄板積0.0004。回帰4件（幾何3、グラフ1）を追加、合計13件の通常テスト。別途 opt-in 2件。
- 独立計算（2026-11-29、ChatGPTのJS数値検算、Rust実行ではない）: 辺長2の箱を各軸-3〜3の整数で平行移動した343組、和差積1,029ケース。解析積体積とセル境界の辺接続・頂点ファン接続を比較し不一致0、非多様体の想定拒否44。Rustに同一条件のopt-in試験を追加。JSの結果をRust合格に置き換えない。
- 計測再開コマンド: `cargo test --release --locked --test mesh_repair_regressions orthogonal_boolean_box_oracle_stress -- --ignored --nocapture`、`cargo test --release --locked --lib bvh_sliver_stress -- --ignored --nocapture`。後者は3,200/32,000枚、接触候補0を確認し、BVH構築込みの時間と探索数を出力。CI通常テストはignoredを実行しない。SHA・rustc・CPU・OSと併せて記録すること。時間の実測値はまだない。
- mainが `ab17547975373da0faecff34fb2eb3cfb9d5b12a` に進んだことを確認（基点から3コミット、Ω095のdocs/testのみ）。今回変更ファイルの重複なし。最終merge前に最新mainとのCIと担当調整が必要。
- 残課題: 一般の三角形交差点/交差線・共面領域の厳密構成、曲面/斜面を含む面の分割と縫合、任意meshで切るBoolean、断面の穴・複数輪郭の蓋、隣接面の自己交差判定。Rhino/GH互換は未検証。
- 第二段階CI [46225026306](https://github.com/07egta/NODES/actions/runs/46225026306) は Linux fmt で失敗（engineのmatch armとグラフテストの改行）。ログ通りに修正した。修正後のゲート合格は未確認。

## 第三段階: 認証3D述語と厳密三角形接触

- `755ef37` はCI [46225187297](https://github.com/07egta/NODES/actions/runs/46225187297) のrustfmt差分2箇所を修正。
- `6176d5d` でmain `c5692ebdcc1f103685b76e97345651e6630872b2` を取り込み、#214のMaths 31ノードを保持してΩ043のノードをその後ろに追加。force pushせず、mainへの直接pushなし。競合解消時点のPRはmergeable、mainとの差分は本担当のみ。
- `ad1c6c2` の orient3d は外向き区間フィルターと既存の厳密整数累積器（24項、4因子目は1）を用いる。有限binary64の det(b-a,c-a,d-a) の符号を判定し、正はabcの向き付き正側。数学的根拠は上記Shewchukの公開論文、既存NODESのorient2d/incircle2d。同じ入力座標の符号であり、測定値の精度や交点座標を保証しない。
- `62556ea` と `5f28c39` は、正負の面側判定、辺と三角形の向き符号、共面時の正確な2D線分/包含を組み合わせた三角形接触判定。BVHの厳密モードはAABBを公差拡張せず、25万候補を上限として未判定エラーにする。通常mesh validatorを通る開メッシュも対象。既存近似接触・自己接触の挙動を保つ。新規 `MeshExactContactPairs` のnode spec/eval/graph API/catalog/help/icon/保存回帰を接続し通算6ノード。交差座標・面の構築や隣接面の異常自己接触は未対応。
- JS独立検算: LCG seed109、64-bit state、乗数6364136223846793005、加算1、座標-4..4。共面/共有頂点/共有辺/一般の4種類、12,000組中非退化11,529（交差8,654、非交差2,875、共面2,692）・退化471。整数SAT不一致0、入力入替・頂点順の不一致0。別のBigInt検算: seed0x123456789abcd、同乗数、加算1442695040888963407、有限binary64のビット列4,096組（うち零行列式1,024）。共通2^-1074単位の整数化後、展開式と直接平行移動行列式を比較、不一致0。どちらもRustコード実行の代替ではない。
- 新規Rust通常回帰6件（3D符号2、三角形接触3、graph1）、累計19件+opt-in 2件。CI [46227375662](https://github.com/07egta/NODES/actions/runs/46227375662) はLinux fmtの3箇所で失敗。ログに従って整形修正を適用。後続ゲートは未実行。最新SHAのPR CIを再確認し、完了するまでdraftのまま。
