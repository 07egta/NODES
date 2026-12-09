# 直線押し出しの独立回帰検証

基準 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`（2026-12-09）。
この文書の表はソースから導いた期待値で、Rust を実行した測定値ではない。

## 仕様と期待値

| 経路 | 開曲線 | XY平行の閉曲線 | 傾斜した閉曲線 | 負高さ | 零高さ |
|---|---|---|---|---|---|
| Extrude（Mesh） | 拒否 | 蓋付きメッシュ | 拒否 | グラフ入力範囲で拒否 | グラフ入力範囲で拒否 |
| SurfaceExtrude（Surface） | Z方向の開いた側面 | 蓋なし側面 | Z方向の蓋なし側面 | グラフ入力範囲で拒否 | グラフ入力範囲で拒否 |
| ExactExtrude（Brep） | 拒否 | 閉じたnative B-rep | 断面法線方向の閉じたnative B-rep | 対応（反対向き） | カーネル橋渡しで拒否 |

- `Extrude`: `src/model.rs` 2167行付近（高さ 0.1〜2000）、`src/engine.rs` 2033行付近（XY平行、閉断面、蓋）。
- `SurfaceExtrude`: `src/surface_nodes.rs` 338、602行付近（高さ 0.001〜1e6、世界Z方向、蓋なし）。内部アダプターに直接負高さを渡すと負Z側へ押し出すが、通常のグラフ評価では拒否される。零高さの直接呼び出しは退化メッシュとして拒否されることをfixtureで確認する。
- `ExactExtrude`: `src/nurbs_nodes.rs` 176、1033行付近、`src/kernel_bridge.rs` 992行付近。閉じた平面断面、法線（可能なら+Z向き）、符号付き高さ。ノードは穴の入力を公開しない。
- 3経路とも任意方向ベクトル入力はない。傾斜平面法線による斜め押し出しは、XY平面の断面を任意ベクトルで押し出す機能とは異なる。
- [McNeel Rhino 8 ExtrudeCrv 公開仕様](https://docs.mcneel.com/rhino/8/help/en-us/commands/extrudecrv.htm): 曲線を直線方向に掃引して曲面を作る。閉じた平面曲線に Solid を指定すれば両端を塞げる。方向指定もある。NODESの三つの型および入力制限と区別する。Grasshopper実機比較・Rhino実機比較は未実施。零長さの拒否はNODESの退化形状契約であり、Rhinoのコマンド入力「0」と同義ではない。

## 独立した寸法オラクル（mm、mm³）

| fixture | 範囲 min → max | 体積 |
|---|---|---|
| XY長方形12×8、高さ5 | (0,0,0) → (12,8,5) | 480 |
| XY長方形、負高さ-5（B-rep） | (0,0,-5) → (12,8,0) | 480 |
| 傾斜長方形5×6、法線(-4/5,0,3/5)、高さ10 | (-8,0,0) → (3,6,10) | 300 |
| 同じ断面、高さ-10 | (0,0,-6) → (11,6,4) | 300 |
| 傾斜断面、SurfaceExtrude高さ5 | (0,0,0) → (3,6,9) | 開面なので定義しない |
| 開直線12、SurfaceExtrude高さ5 | (0,0,0) → (12,0,5) | 開面なので定義しない |

メッシュ閉鎖は辺が2面から逆向きに共有されることと正の符号付き体積を照合。
Surfaceの蓋なしは境界辺の存在と曲面評価による変位を照合。
B-repでは native shell、表示メッシュの水密性、寸法、体積を別々に照合する。
体積は橋渡しAPIの報告値（内部でプレビューへフォールバックする場合がある）であり、全ての面の厳密性を証明しない。

## 再現

```powershell
cargo test --locked --test extrude_regression_fixture -- --nocapture
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
```

既存 Check は維持。別のWindows workflowで PR head を明示的に checkout し、実SHA一致後に専用fixtureを実行する。
ローカル環境に Rust/Cargo/rustfmt がなく、直接cloneもDNS失敗。コンパイル、テスト、fmt、Clippy、Windows実行は未検証。最新結果はPR本文のSHA別記録を参照。成功していない結果を合格扱いしない。
変更範囲はfixture、専用workflow、本文書のみ。Sweep、Loft、Boolean、B-rep基盤および製品実装は変更しない。関連PR #516/#606（SubD）、#2051（Revolve）、#1494（PCB）、#1133（通常CAD）の実変更ファイルを確認し、このfixtureと同じファイルがないことを確認。検索で発見されなかったPRが存在する可能性は残る。
