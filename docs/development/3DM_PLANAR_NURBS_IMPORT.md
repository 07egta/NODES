# Rhino 由来の平面 NURBS 面を 3DM から読み込む

Rhino は平面 B-rep の面を `PlaneSurface` ではなく **degree 1 の `NurbsSurface`** として保存する。
このため既存の平面 B-rep 読み込みは `平面でない面（曲面・NURBS）を含みます` で拒否していた。
本変更は、**制御点が同一平面上にあり、実際に平面と証明できる degree 1 NURBS 面だけ**を
既存の平面再構成（`PlanarBodyInput` → `PlanarBodyInput::into_body`）へ渡す。

## 受け入れる条件

面のキャリアが次のいずれか。

- 解析的な `PlaneSurface`（従来どおり）。
- `NurbsSurface` で、次をすべて満たすもの。
  - u・v とも degree 1。
  - u・v とも非周期。
  - 制御点が 2×2 以上で、`Pu × Pv` が退化しない（線・点ではない）。
  - 有理の場合はすべての重みが正（凸包の内側に収まることの条件）。
  - 全制御点が 1 枚の平面から `1e-9 × スケール` 以内。

degree 1 の正重み NURBS 面は制御点の凸包の内側に必ず収まるため、制御点が同一平面なら
面全体もその平面に一致する。わずかに反った「near-planar」な面はこの閾値で拒否する。
面の向きは `Pu × Pv`・`normal_reversed`・`Face::sense` から決め、閉ソリッドは既存の
`Body::new` が外向きに揃える。

## 拒否するもの（従来どおり）

- degree 2 以上の NURBS 面、周期面、非正の有理重み、反った面。
- 直線でない稜線（曲線・スプライン）。直線は解析 `Line` と、両端が稜線の端点に一致する
  2 極の degree 1 NURBS のみ。
- 複数シェル、配置付きボディ、面以外の線・点を含むシェル、ブロック。
- 曲面 B-rep。表示メッシュへの置き換えはしない。

## 検証用フィクスチャ

`tests/fixtures/rhino/` に Rhino 9 が mm で書き出したバイナリをそのまま置く。Rhino 実行環境は
テストに不要。

| file | archive | sha256 |
|---|---|---|
| `box_rhino8_a80.3dm` | 80 | `3F44542F79A087E342B3BE4D191E087A8EC663CB26A62808C4B399FF21BF5B91` |
| `sheet_rhino8_a80.3dm` | 80 | `87490249A7A6C03D9EFC12DCFDDAF3C66520550BA9C47B5214613C84ABC7C7C1` |
| `control_rhino_box_a70.3dm` | 70 | `4BE91BA9B54877E958F6CAB4EAD4FDC630DB11170656C7605C64DE80C6E771A5` |

箱は 10×20×30 mm（面積 2200 mm²・体積 6000 mm³・6 面 12 稜線）、シートは 20×15 mm
（面積 300 mm²・開シート）で、いずれも mm。`tests/import_3dm_brep_tests.rs` が公開 API で
読み込みを確認する。反った near-plane 面は `src/import/rhino_brep.rs` の単体テストで、
ネイティブ箱の 1 制御点を 0.01 mm 持ち上げて**ボディ全体が拒否される**ことを確認する。

## 範囲外

- Rhino 9 の archive 90 コンテナ（cadmpeg 0.6.12 が未対応。別課題）。
- 曲面・自由曲面 B-rep は [3DM_CURVED_NURBS_IMPORT.md](3DM_CURVED_NURBS_IMPORT.md) で対応した。
  複数シェルとブロックは引き続き未対応。
- 3DM 書き出し側の平面サーフェス表現（別ブランチで対応）。
