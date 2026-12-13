# Gumball direct edit

Base: `3fcf10c7d256823d7da57dfde5fd212e77a98422`.

Scope: dedicated interaction state and viewport overlay, with existing Move / Rotate / ScaleXyz graph nodes for non-destructive editing. No change to snapping, history, renderer, transform algorithms or saved schema. Select one visible, evaluated node; reject stale results and unsupported exact shape types rather than tessellating silently. A terminal Output may be reconnected to a new transform chain; other nodes get a new downstream branch. Existing upstream nodes and unrelated wires remain unchanged.

Reviewed the Gumball issue searches (no exact matches), and open viewport PRs #925, #924, #922, #898, #697, #702, #617 and app history #919. Shared integration files are not exclusive; keep hooks narrowly scoped and review conflicts before integration. Local Rust toolchain and native GUI are unavailable; record CI results separately.

## 操作方法

1. 3Dプレビューの「Gumball」を有効にし、現在の評価結果にある点・曲線・メッシュのノードを1つ選択。必要なら「選択ノード」に切り替える。
2. 移動・回転・伸縮、X/Y/ZまたはXY/YZ/ZX（移動と伸縮）、均等（伸縮）を選び、黄色のハンドル・回転リングをドラッグするか数値を入力して「適用」。視線と重なる操作は数値入力を使う。
3. 「座標系・ピボット」ではワールド座標と手動定義のローカル座標（X→Y→ZのEuler角、度）、外接中心または任意のピボットを選ぶ。ピボットは表示サンプルから求めた中心で、厳密な重心ではない。
4. ドラッグ中は最大384本のサンプル線分を黄色で表示し、グラフは変更しない。確定時に既存変換ノードの列を追加する。終端Outputを選んだ場合はその入力のみ付け替える。他の場合は下流分岐を追加し、その結果を選択する。中間ノードは3D表示を無効にし、上流ノードと無関係な配線は保持する。
5. Escape、焦点喪失、選択・評価世代・カメラの変化、パネル非表示でドラッグを取り消す。確定操作は既存EditTrackerに渡す。

## 対応範囲と制限

- 親Issue: [#263](https://github.com/07egta/NODES/issues/263)。変換ハンドルに限定し、逆解による寸法・半径・上流パラメータ推定、複数選択、サブオブジェクト編集、厳密B-rep/曲面/SubDの直接変換は未対応。ローカル軸は自動推定しない。非対応の値は変換せず拒否する。
- 透視投影はピボット位置の局所線形近似。視線に近い軸・平面はドラッグを拒否する。数値入力は既存変換ノードの範囲（移動±100000、回転±3600°、倍率0.01〜100）に従う。回転・伸縮時のピボット移動にも範囲制約が適用される。スナップ計算はPR #933、履歴内部はPR #951等の別担当。
- 既存のプレビュー描画とピッキングのアルゴリズムは変更せず、入力捕捉とオーバーレイ描画のフックのみを追加する。

## 検証（未実行）

専用モジュールの回帰テストは、軸・平面拘束、ローカル座標、ピボット保存、無効数値・恒等変換、終端Outputへの非破壊変換、途中失敗時のID復元、既存評価器でのローカル回転、混在データ拒否、画面上の退化拘束を扱う。egui生イベントによるドラッグ中のグラフ不変、リリース位置での確定、フォーカス喪失・古い評価世代での取消、クリックのみで確定しないテストを追加した。

ローカルRustコンパイラ・rustfmt・cargo・GUIは使用不能。以下は実行手順であり、成功記録ではない。

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --bin NODES viewport::gumball::tests --locked
cargo test --all-targets --locked
```

Windows高DPI実操作と保存再読込・Undo/Redoの実GUI確認は統合前に必要。PR #925/#924/#922/#898/#933/#919/#951との共有箇所は統合差分を確認すること。
