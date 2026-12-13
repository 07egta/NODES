# 実用設計グラフ互換性・継続評価（日本語）
 
## 位置づけ・調査
対象 main: `3fcf10c7d256823d7da57dfde5fd212e77a98422`。2026-12-07 JST。
[PR #197](https://github.com/07egta/NODES/pull/197)（統合済み）の
[PROJECT REALITY](../../examples/reality/README.md) 15作例、既存の
`tests/example_edit_workflows.rs`（カタログ・再構築・編集・保存・再読込・STL往復）と
`tests/integrated_workflows.rs`（全examplesの評価・キャッシュ）を調査。
[#801](https://github.com/07egta/NODES/pull/801) のCPUプレビュー計測とは別に、
エンジン評価の設計寸法・出力個数・独立した数値期待値を固定する。
[#405](https://github.com/07egta/NODES/issues/405) は曲線/曲面ノード、
[#259](https://github.com/07egta/NODES/issues/259) は精密NURBS/B-rep、
[#407](https://github.com/07egta/NODES/issues/407) はトリム求積/修復/フィレットの課題。
これらの実装は本PRで変更しない。

新しい製品機能や登録ノードは0、共通CI変更0、既存examples変更0。
既存examplesの全件登録ゲートと衝突しないよう、
編集可能な派生 `.morph` は [tests/fixtures/practical_design](../../tests/fixtures/practical_design/)
に配置する。GUIのファイルを開く操作でも使用できる候補だが、実GUI未検証。
元グラフを1設計パラメータだけ変えた静的派生であり、新規アルゴリズムではない。
`manifest.json` が元ファイル、ノード数、出力ID/型、期待値、変更前後、制限の原本。

## 定量的な契約（事前期待値、測定結果ではない）

| ケース | ノード数 | 設計変更 | 出力の期待 | 追加の独立契約 |
|---|---:|---|---|---|
| facade | 5 | amplitude: 6 → 8 | Mesh 54 | 診断記録 |
| voronoi | 5 | radius: 0.55 → 0.7 | Mesh 非空 | 診断記録 |
| curved_panel | 3 | rise: 25 → 32 | Surface 1 | 法線長 18 mm |
| loft | 6 | step: 20 → 24 | Mesh 1 | Z寸法 120 mm、閉位相 |
| lattice | 3 | radius: 0.65 → 0.8 | Mesh 16 | 診断記録 |
| sculpture | 5 | angle: 80 → 105 | Mesh 1 | Z寸法 120 mm、閉位相 |
| furniture | 7 | dz: 25 → 23 | Mesh 5 | 診断記録 |
| mechanical | 6 | x: 10 → 12 | Mesh 1 | 20 × 24 × 12 mm、体積 5760 mm³、閉位相 |
| print_ring | 3 | major: 10.5 → 12 | Mesh 1 | 29 × 29 × 5 mm、閉位相 |
| tpms | 2 | height: 24 → 28 | Mesh 1 | 診断記録 |
| gear | 3 | teeth: 24 → 26 | Mesh 1 | Z寸法 6 mm、閉位相 |

全11ケース・計48ノードインスタンス（静的JSON件数）。メッシュ10、数学曲面1。
閉位相を必須とした5ケースはメッシュの開辺・非多様体・不整合向き・重複・縮退を
既存監査APIで検査する。その他は診断値を記録し、接触を成功した接合と扱わない。
全メッシュで有限座標・有効三角形インデックス・非空出力を独立に検査する。
寸法は参照された頂点の min/max から算出し、公差は
1e-6 mm + 1e-8 × |期待値|（体積値の場合は同じ式の mm³）。
精密切削試験片は (32−12) × 24 × 12 = 5760 mm³ の解析値を
B-rep Volume とメッシュ符号付き体積に照合する。
リングは外径 2×(12+2.5)=29 mm、厚さ 2×2.5=5 mm。
内径19 mmは設計値であって、現試験が直接測った値ではない。
ロフトは6断面、間隔24 mmなので120 mm。彫刻は押出120 mm、歯車は歯幅6 mm。
外装の54個と格子の16個は nx×ny、棚は3段+2側板の5部品。
Voronoiはセル数の同値を仮定せず非空のみ要求する。
法線長18 mmは端点間距離で検証し、法線の向きや曲面の厳密一致までは主張しない。

## 実行方法
リポジトリのルートで実行する。既存の依存とロックファイルだけを使う。

```sh
cargo test --locked --test practical_design_contracts -- --nocapture
cargo test --locked --test example_edit_workflows reality_ -- --nocapture
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
```

個別テストは cold → warm → 実ファイル保存 → 新規評価器で再読込 →
設計値の変更 → 元に戻す、を実行する。保存前後の Project と全出力の同値、
キャッシュの stale 再利用がないこと、元の設計に復元できることを必須とする。
失敗はpanic/終了コードに残し、無効な作例をスキップしない。
`PRACTICAL_PHASE` と `PRACTICAL_GEOMETRY` を失敗時も参照できる。
`PRACTICAL_RESULT` は全アサーションを通過したケースのみ1件出力する。
合格数は11を分母にし、未実行・中断・失敗を合格に含めない。

計測専用に各ケースを別プロセスで実行。ビルド・OS・アーキテクチャ・CPU・RAM・
コミットSHA・電源設定を記録し、同条件で3回以上計測、中央値と範囲を比較する。
cold/warm/reload/edit/restoreの実評価時間(ms)とファイルサイズ(bytes)をJSONに記録。
速度の合格しきい値はハードウェア依存のため未設定。

Linux:
```sh
export NODES_PRACTICAL_MEASURE_PEAK=1
for c in facade voronoi curved_panel loft lattice sculpture furniture mechanical print_ring tpms gear; do
  cargo test --release --locked --test practical_design_contracts "$c" -- --exact --nocapture
done
```

Windows PowerShell:
```powershell
$env:NODES_PRACTICAL_MEASURE_PEAK = "1"
$cases = "facade","voronoi","curved_panel","loft","lattice","sculpture","furniture","mechanical","print_ring","tpms","gear"
foreach ($case in $cases) {
    cargo test --release --locked --test practical_design_contracts $case -- --exact --nocapture
    if ($LASTEXITCODE -ne 0) { Write-Warning "$case failed (exit $LASTEXITCODE)" }
}
```

メモリは Linux の /proc/self/status VmHWM(kB→bytes) または Windows の
Get-Process PeakWorkingSet64(bytes) によるテストプロセス全体のピーク。
既定では無効。1ケース/プロセスでのみ比較すること。起動時・形状監査・複数の
結果保持を含み、単一ノードのヒープ量・GUIピークとは異なる。
取得不可時は null（0ではない）。他OSは未対応。Windows PowerShellがない環境もnull。
テスト全件を並列実行した時のピークを個別ケースの測定値にしない。

## GUIでの使用
NODESの「開く」で派生 .morph を選び、manifest の edit_node と parameter に
対応する数値を変更。例: mechanical の B-rep 移動 Xを12→10 mmにして、
出力の重なり幅と体積が変わることを確認。作例ファイルの上書きは避け、
別名保存してアプリを閉じ、再読込する。リングや棚は設計模型であり、
STL出力後にスライサーで寸法・向き・支持・壁厚・材料条件を必ず別検証する。
数学曲面をSTLにする際は明示的なメッシュ化が必要。
Voronoiと家具は接触/重複を含み得るため、接合済みの製造モデルとしない。

## 現時点の定量レポート（未実行）
- 構造監査：11/11 JSONを解析し、各ノードIDの一意性と入力参照先、変更対象が保存済み非配線パラメータであることを確認。
- ランタイム：11ケース中 **0実行 / 0成功 / 0失敗 / 11未検証**。
- 数値・閉位相・保存再評価・速度・メモリ：実測なし。数値は上表の事前契約のみ。
- fmt、Rustビルド、Clippy、CI：この作業環境では未実行。Rustコンパイラなし、GitHubへの直接clone不可。
- Rhino/Grasshopper実機：0/11比較、GUI・GH1/GH2・実機印刷・3MF・公差実測は未実施。
  同一寸法/単位/許容誤差/データマッチング/メッシュ設定を揃えたGH/Rhino基準グラフ
  と比較するまでは互換率も性能優位性も算出しない。

### 不足機能・Issue候補（未再現、既存Issueとの重複確認が必要）
| 観測範囲・再現手順 | 期待 | 状態 |
|---|---|---|
| Voronoi: `voronoi.morph` の populate→voronoi2d→cylinder_wrap→pipe の4ノード（Outputは表示用）。隣接セルの共有境界を対象に診断 | 二重管や交差を持たない一体シェルへの接合。接合/自己交差の独立検査 | #259、既知の設計制約。失敗未再現。セル数を減らして最小化してから起票 |
| 精密トリム: 既存 `tests/trim_regions_workflow.rs` と `tests/certified_curved_trim_workflow.rs` を基に、穴1個のトリム面→Area | 解析値から穴面積を引いた値に許容誤差内で一致、表現も厳密 | #407（既存）。この環境では再現未実施 |
| 曲面パネル: `curved_panel.morph` の NurbsPanel→SurfaceNormalLine（2ノード） | 既存法線の長さ・向きをRhinoの同じUV位置と比較、Surface Frames等も別途検証 | #405（既存）。GH比較未実施 |
| 棚: `furniture.morph` の2つの配列と結合 | 部品ごとの寸法、接触面、干渉、接合の区別 | #259関連候補。模型でありBoolean済みではない |

実際のエラーが出た場合は、該当テスト名・SHA・phase・node ID・原文エラー・
最小化した別名 .morph・期待値と測定値をIssueへ添える。ランタイムを実行していないので
未再現の不具合を起票済み/確認済みとしない。既存Issueを閉じない。
