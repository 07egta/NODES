# RHINO SUPERIOR Ω017 — 曲線 Offset / Fillet / Chamfer / Blend

- 担当: Ω017 (ChatGPT / GPT-6.2). Base: `e0ba6a0db6947954963824bd88fcb2312ec690fe`.
- 対象: `src/curve_nodes.rs` と既存曲線回帰試験。まず既存 CurveOffsetPreview を安全化し、共有 NodeKind・port key・保存 schema は変更しない。
- 関連: #7 (精密曲線), #48 (SolidCraft integration), #140 (B-rep intersections), #153 (NURBS intersection research), #156 (mesh offset). これらの立体処理を変更しない。着手時の open PR 検索に同名の Ω017 は無し。Ω013/015/016 等が curve_geometry を変更する場合は統合時に調整する。
- main の Check: https://github.com/07egta/NODES/actions/runs/46223150981 (着手時 in_progress)。現環境には Rust/Cargo がなく、直接 git 接続も DNS 失敗。許可された GitHub API で draft PR に保存し、CIで確認する。

## 公開仕様・数学の調査
| 資料（挙動・数学のみ、実装コードは取得しない） | 採用理由 |
|---|---|
| https://docs.mcneel.com/rhino/8/help/en-us/commands/offset.htm | Rhino 8: 平面、符号、Sharp/Round/Smooth/Chamfer/None、Trim、許容差、複数輪郭を区別 |
| https://docs.mcneel.com/rhino/8/help/en-us/commands/fillet.htm | Rhino 8: 指定半径の接円弧、接触点での切断・延長 |
| https://docs.mcneel.com/rhino/8/help/en-us/commands/chamfer.htm | Rhino 8: 交点からの二つの距離で面取り |
| https://docs.mcneel.com/rhino/8/help/en-us/commands/blendcrv.htm | Rhino 8: 位置・接線・曲率等の端点連続性 |
| https://doc.cgal.org/6.2/Straight_skeleton_2/classCGAL_1_1Straight__skeleton__builder__2.html | 公開数学的説明のみ。辺の消滅・反射頂点の衝突・輪郭分裂の区別。CGAL実装・依存は使用しない。 |

Rhino 9 / GH1 / GH2 の版別 oracle は未取得。以下の期待値は独立数学 fixture であり、互換 VERIFIED ではない。

## 現状と優先順
- CurveOffsetPreview は XY 平行面で表示点列に対して隣接単位左法線 n1,n2 を使い、d*(n1+n2)/(1+n1·n2) のマイター接合を計算。一般NURBSオフセットではなく、自己交差と消滅を未検査。符号正=進行方向左、負=右を維持する。
- `crates/sc-sketch/src/{offset,offset_topology,freeform_offset}.rs` の既存 SolidCraft 0.26.0 (MIT OR Apache-2.0、melt3D 7f18150) は Sketch entity/association の API と凸境界/誤差認証を持つ。NODES の CurveGeometry とデータ契約が異なるため、今回の局所安全修正で複製・改変しない。将来、形状変換と tolerance/cancellation を証明するアダプターを検討。
- `crates/sc-kernel/src/curvecorner.rs` はソリッドの面間ブレンドで、平面曲線フィレットとは異なる。
- P0: ゼロ距離、有限値、短辺/反転、自己接触/交差を扱う。トポロジ変化は誤った輪郭を返すのでなく明示エラー。既存プレビューノードは厳密曲線として出力しない。
- P1: 単純な線・円弧を精密表現でオフセット。Round/Chamfer 等の接合、凸/凹・内外、切断を独立 fixture で確認。
- P2: 多輪郭・穴・分裂、可変幅、一般 NURBS の誤差証明。
- P3: 線分/曲線フィレット・面取り、G1/G2 ブレンド、端点接線/曲率の数値比較。登録・実行・保存/UI/CLI は他担当と調整。
