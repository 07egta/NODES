# Ω072 Class-A 解析 — 作業記録

基点: ab17547975373da0faecff34fb2eb3cfb9d5b12a (main, 2026-11-29 JST)。2026-11-29 再構成: 元PRの記録を main e234f51 上で再掲。実装・スクリプトは含まない（元PRも文書のみ）。 数値報告ノードの実装と検証は本PRに含まれない。担当: ChatGPT。1テーマのドラフトPR。
- #48 は統合済み（SolidCraft MIT OR Apache-2.0）。#139、#142 は closed/unmerged。#218 は曲面境界の G0/G1/G2 を担当中。#220 は公差付き tessellation を担当中。
- main の ExactCurvatureComb、ExactZebra、ExactDraftAnalysis、ExactContinuity、SurfaceGaussian/Mean/PrincipalCurvatures を確認。Zebra は溶接された表示メッシュの頂点法線の等照線であり、視点依存の環境反射や精密な継ぎ目判定ではない。
- 今回は抜き勾配の表示と数値報告を同じ三角形分類に統一。既定 +Z/絶対値/厳密な閾値未満を維持。符号付き・任意引抜き方向は明示選択。数値レポートは新しい末尾の NodeKind とし、既存ID・port key・schema は維持する。registry の追加は本PRの1種類だけ。別担当の追加と統合時に調整。
- 比較仕様: [Rhino 8 DraftAngleAnalysis](https://docs.mcneel.com/rhino/8/help/en-us/commands/draftangleanalysis.htm)（方向、閾値、表示メッシュ密度）、[Rhino 8 CurvatureGraph](https://docs.mcneel.com/rhino/8/help/en-us/commands/curvature.htm)、[Rhino 8 Zebra](https://docs.mcneel.com/rhino/8/help/en-us/commands/zebra.htm)、[Rhino 9 features](https://www.rhino3d.com/9/new/)（静的/動的反射と数値付き辺解析）。コードや図版の転用なし。
- 独立数学: 単位法線 n と単位引抜き方向 d の内積から符号付き角 asin(clamp(n·d,-1,1))。判定は sin(閾値) と比較。三角形の面積は外積の長さの半分。表示メッシュの近似値であり真の曲面上の極値や金型離型可否の保証ではない。
- ローカル: git ls-remote はDNS失敗、cargo/rustc はPATHに存在しない。Rust品質ゲートと実GUIは未検証。CIはドラフトPRで確認する。GitHub上の古いSTATUS/NODE_COVERAGEを現行mainの実測値と混同しない。
