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
