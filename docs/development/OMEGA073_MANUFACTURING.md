# Ω073 製造診断 — 肉厚の保守的な推定

着手基準: e0ba6a0db6947954963824bd88fcb2312ec690fe (2026-11-29 JST)。AGENTS、CONTRIBUTING、Cargo、NODE_COVERAGE、ROADMAP、STATUS、ARCHITECTURE、SolidCraft変更記録、PR #48、open PR一覧・main CIを確認。#99 は位相・島分離、#215 はGH Mesh登録を担当するため共有registry、mesh_fabrication、保存schemaを触らない。既存 MeshThicknessSample / MeshSelfContact と overhang、audit、SolidCraft TriangleSet を再利用対象として監査。現時点で完全な干渉・包含・薄肉保証はない。

第一単位: src/mesh_geometry_checks.rs の既存ノード経路の肉厚推定を改善する。近接する最初の交差を無視して遠方の出口を選ぶ問題、同距離の入/出交差の面順依存、絶対座標による重心の丸めを調べる。入力/出力/portは変更しない。許容差付近の不確かさはエラーで報告し、真の最小肉厚を保証しない。退化・薄板・殻・反転・サンプル数・並進・順序のfixtureを追加する。後続: SolidCraft mesh_distanceの距離と接触/包含の区別、自己交差の隣接面、製造条件別閾値、曲率の連携は別単位。

## 公開資料（仕様・数式のみ、コードはコピーしない）

- Rhino 8 ThicknessAnalysis: https://docs.mcneel.com/rhino/8/help/en-us/commands/thicknessanalysis.htm — 固体の解析メッシュにおける標本距離。独立面間の距離とは別。NODESは面中心の内向き法線方向の距離であり同等性は未検証。
- Rhino 8 Clash: https://docs.mcneel.com/rhino/8/help/en-us/commands/clash.htm — 二集合の閾値付き干渉候補、システム公差と結果を区別。後続の設計参考。
- Rhino 8 Check: https://docs.mcneel.com/rhino/8/help/en-us/commands/check.htm — 位相診断と形状不良の区別。
- Rhino 8 DraftAngleAnalysis: https://docs.mcneel.com/rhino/8/help/en-us/commands/draftangleanalysis.htm — 方向とメッシュ密度による分析。FDMオーバーハングと同一視しない。
- Möller & Trumbore (1997), https://doi.org/10.1080/10867651.1997.10487468 — レイと三角形の重心座標による交差の数学。既存レイ式の誤差と境界条件を検討。第三者実装の採用なし。
- Rhino 9 の同等性およびGH版別の期待値は未検証。

## 検証環境

GitHub接続の読み書きは利用可能。ローカルgit cloneはDNS解決失敗、PATH上にcargo/rustcなし。現行main Check 46223150981 は確認時点で進行中。Rust実行・GUI・実印刷は未検証。CI成功までdraft、マージしない。AI生成: ChatGPT。
