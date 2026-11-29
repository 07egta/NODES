# Ω029 曲面連続性・Class-A — 作業記録

基準 main: e0ba6a0db6947954963824bd88fcb2312ec690fe (2026-11-29 JST)。
担当: ChatGPT (単独)。共有型・NodeKind・port key・保存形式は変更しない。

## 現状と分担

- #48 はマージ済み。SolidCraft 0.26.0 の MIT OR Apache-2.0 カーネルを再利用。
- #139 (feat/nurbs-3) は closed/unmerged。既存の曲面 Blend/Match の提案はそのまま再登録しない。#216 は open、#139 の範囲を除外している。
- main の sc-kernel には bridge/blend_between/match_surface/seam_diagnostics がある。NODES の ExactContinuity は曲線、ExactZebra は表示メッシュ由来の isophote。既存の SurfaceJet2 と解析曲面/NURBS の二階微分を利用する。
- 第一増分: native Surface の明示的に対応付けた境界に対する G0/G1/G2 数値診断。任意トリム B-rep・自動対応・Blend/Match 生成・UI ノード登録は別の増分。既存の共有 registry 競合を避ける。
- main の CI 46223150981 は着手時 in_progress。成功扱いしない。

## 公開資料と比較条件

- [Rhino 8 BlendSrf](https://docs.mcneel.com/rhino/8/help/en-us/commands/blendsrf.htm): 両端の独立した連続性指定と形状制御が比較対象。実装コードは使用しない。
- [Rhino 8 MatchSrf](https://docs.mcneel.com/rhino/8mac/help/en-us/commands/matchsrf.htm): 変更側の非トリム境界、相手側のトリム境界、連続性・反対端保持が比較対象。
- [Rhino 8 Zebra](https://docs.mcneel.com/rhino/8/help/en-us/commands/zebra.htm) と [CurvatureGraph](https://docs.mcneel.com/rhino/8/help/en-us/commands/curvature.htm): 視覚診断と数値診断を分ける。
- [Rhino 9 新機能](https://www.rhino3d.com/9/new/): 全稜線の位置・接線・曲率連続性の表示/数値評価。8 の機能と区別する。
- [NURBS 概説](https://developer.rhino3d.com/guides/opennurbs/nurbs-geometry-overview/): 数学的表現の参考。
- 数学: 第一基本形式で直交規格化した第二基本形式を空間の対称テンソルへ埋め込む。二面の法線符号を合わせた上で差の Frobenius ノルムを取る。単一主曲率や横断方向だけで G2 を判定しない。サンプリング結果であり、全境界の証明ではない。

## 検証方針

平面と二次曲面の G1、平面と三次曲面の G2、異なる次数・逆方向・位置ずれ・非有限許容差・キャンセルを独立の解析期待値で試験する。正規化 UV を線形に対応させる限定診断なので非線形パラメータ対応・トリム・特異点は別扱い。Rhino 実行比較なしのため互換 VERIFIED としない。

環境: rustc/cargo が PATH に無く、git ls-remote は DNS 解決失敗。GitHub connector で保存し、ドラフトのまま CI とレビューを要求する。
