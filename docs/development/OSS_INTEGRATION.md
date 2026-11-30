# OSS 統合ビルド

ベースは `26af825db1a56be66b3b8743bd04ea445cc72b05`。独立した機能PRを同じ Rust ワークスペースで検査するためのブランチ。

| 機能 | 実装 |
| --- | --- |
| 精密カーネル | main の SolidCraft 幾何、solidcore/SMLib 由来の UV 投影改善 #308 |
| スプライン | Monstertruck の局所基底を既存の truck に適用 #287 |
| メッシュブーリアン | manifold-rust の和・差・積 #352 |
| 3DM メッシュ読み込み | cadmpeg、openNURBS の公式サンプル #350 |
| ベクトル加算 | wgpu と CPU 照合、同梱 CLI 経由 #349 |
| 剛体球の軌道 | Rapier と Parry の衝突計算 #351 |

共有のノード登録とテストの並びを統合し、単一の Cargo.lock を生成した。Windows / Linux の `Check` がこの統合リビジョンを検査する。各PRは個別のレビュー単位。
