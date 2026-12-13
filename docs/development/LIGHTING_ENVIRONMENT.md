# 照明環境 / Lighting environment

Base: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`; refs #1067, #273 (partial, do not close).
The current viewport is CPU per-vertex shading with a software depth buffer or
egui triangle painter. It has no public multi-light, HDRI or physically based
lighting API. This PR connects a small validated settings API to the existing
surface-color path; there is no shader, material, camera, raster or physics change.

## 操作と対応範囲

3D表示設定の「照明環境」を開き、主光源1灯を選ぶ。
標準モード（白・強度1・EV0）は従来のコード経路を使用する。
方向光・太陽はワールド座標固定、点光源・スポットは頂点単位の簡易近似。
色と強度は直接光のみ、露出は通常面の明るさに適用する。
選択・張り出し・ワイヤー、曲線、点、造形台の表示は従来のまま。

| 設定 | プレビュー |
|---|---|
| 標準・方向光 | 実際のCPU簡易シェーディング |
| 太陽方向 | 手動指定。仰角0以下では直接光なし。日時自動追従なし |
| 点・スポット | 距離と円錐角の近似。影や遮蔽なし |
| 面光源 | 位置・向き・幅・高さ・色・強度を保持。標準照明で代替し、EVのみ反映 |
| HDRI | 参照名・回転・強度を保持。読み込み・環境反射・IBLなし |
| 露出 | 2^EV の表示倍率。測光・トーンマッピング・物理単位なし |

座標は既存 SolarDirection ノードと同じ ENU（+X東、+Y北、+Z上）。
方位は北から時計回り、仰角はXY平面から。方向光と太陽は光源側を
向くベクトル、スポットと面光源は光の進行方向。点／スポットの距離は
mm、半減距離 r で係数 1/(1+(d/r)^2)、スポットは内外半角の cosine
間で smoothstep。半角が等しい場合は硬い境界。光源位置と頂点が
一致する場合は直接光を加えない。色は sRGB チャンネルの相対係数で、
線形色管理・物理的照度の代替ではない。既存の影に似た床面表示は
変更しない（光源に追従する影ではない）。

設定はセッション内のみ。JSONのコピー・貼付で共有・再現できる。
.morphの形式、プロジェクトの保存／読み込みは変更しない。JSONは
version=1、最大32 KiB、未知フィールドと非有限値・範囲外・不正半角を
拒否する。HDRI参照は単なる文字列で、ファイルやネットワークへのアクセスはない。
検証を通った設定だけを適用し、失敗時は以前の設定を保持する。

## Scope / validation

- `src/lighting.rs`: typed settings, validation, standalone JSON, immutable preview adapter.
- `src/viewport/lighting_controls.rs`: Japanese controls, capability disclosure, transactional apply.
- `src/viewport.rs`: existing CPU surface-color call site, projection cache revision and regression.
- `src/lib.rs`: one module registration.
- Tests cover legacy/area/HDRI fallback, ENU, sun below horizon, color/EV,
  falloff, spot rejection, coincident point, invalid input, exact JSON roundtrip,
  transactional settings and actual raster/painter colors, diagnostic colors and cache/picking.
- Related open PR patches #1017/#1018/#941/#933/#975/#925/#922/#959/#617/#924/#702
  touch viewport; #866 changes raster only. Shared-file hunks need integration review.
  No dependency on unmerged PRs.
- No local Rust compiler, Cargo, rustfmt or direct GitHub clone available in this
  session. Tests authored, not executed locally; exact CI, Windows visual QA,
  large-mesh performance and physical-renderer parity remain unverified.
