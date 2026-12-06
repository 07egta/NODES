# Rhino 9 互換の証拠台帳（Tier 別）

Issue: [#261](https://github.com/07egta/NODES/issues/261)（Rhino 連携の全体）、[#407](https://github.com/07egta/NODES/issues/407)（B-rep トリム面の求積・修復）

この文書は、NODES を Rhino 9 へ上位互換にする目標に対して、**どこまで証拠があるか** を Tier ごとに記録する台帳です。新しい機能の説明や完了の宣言ではありません。証拠がない項目は「未証明」と書き、推測で埋めません。

- 作成日: 2026-12-06（改訂: PR の状態を 2026-12-06T11:34:44Z に再確認）
- 基準: `origin/main` の `3a7cb03def91dc96e87f0d9924814fd5ca3280cf`（この台帳の作成時点）
- 更新方法: 状態は GitHub の Issue / PR の現在の状態で確認し直してから書き換える。PR の状態が変わったら、この表を先に直す。

## 用語と証拠の扱い

| 状態 | 意味 |
|---|---|
| merged | `main` に統合済み |
| PR open | PR が開いている（未統合）。PR 本文・コメントに記載された結果であり、この台帳の作成者は再実行していない |
| prototype | PR になっていないローカル試作。配布も統合もしていない |
| unsupported | 未対応。NODES が読まない、または書かない |
| not measured | 未計測 |

**Rhino 9 の証拠** は、特に断りがない限り次を指します。

- Rhino 9 のビルド: `Rhino.exe` のファイルバージョン `9.0.26300.09401`、`RhinoApp.Version` `9.0.26300.9401`（評価版ライセンス）
- 方法: 専用の設定スキームで起動し、Rhino プロセス内の RhinoCommon スクリプトで検査した結果
- GUI の手動確認や画面表示の確認は **行っていない**
- Rhino 8 の本体は起動していない。「Rhino 8 互換（archive 80）」のファイルは、Rhino 9 の書き出し API に互換バージョン 8 を指定して作ったもの

**Rhino 9 のビルド番号の表記ゆれ:** 上記の 2 つ（`09401` と `9401`）は同じビルドです。

## Tier 一覧

| Tier | 項目 | 状態（main / PR） | Rhino 9 の証拠 | 残るギャップ |
|---|---|---|---|---|
| T1 | archive 90 の読み込み | unsupported（main）。診断 PR #852（Open、Ready）、codec vendoring PR #883（Draft） | 書き出しは確認済み。main の NODES は読み込みを拒否 | cadmpeg 0.6.12 に V9 テーブルが未登録。#883 は未統合 |
| T2 | archive 80 の平面 B-rep 読み込み | main は拒否。PR #853（Open、Ready） | Rhino 9 が書いた箱・シートを確認 | #853 は未統合。曲面は対象外 |
| T3 | NODES → Rhino の平面 B-rep 書き出しの妥当性 | main の箱は Rhino 9 で無効。PR #854（Draft）で修正 | main 出力の箱は無効。#854 修正版の箱は有効（報告）。シートの Rhino 確認はなし | #854 は箱 1 件の報告。未統合 |
| T4 | 複数ボディ | main は 1 体まで。PR #848（Draft、統合保留） | Rhino 側の検証なし | Rhino 検証なし。読み戻し順は入力順と異なる |
| T5 | 穴・ISO トリム | PR open（#883、Draft）。main 未対応 | 穴付き平面（1 穴）を、試作 codec で Rhino 9 が有効と判定 | main 未対応。#883 は未統合。1 穴の平面のみ |
| T6 | 平面トリムの作業フロー | merged（#846、面積）。PR open（#878 面積重心、Ready。#879 Draft） | 求積・重心は NODES 側の計算。Rhino 照合は T3・T5 の範囲のみ | 曲面のトリム面積・重心は未対応（#407 は Open） |
| T7 | 曲面・NURBS | unsupported | なし | 全面未対応 |
| T8 | 速度比較 | not measured | なし | 計測なし。#894 は NODES 内部の改善で、Rhino との比較ではない |

---

## T1: archive 90 の読み込み

**状態:** unsupported（main）。診断文言のみを変える PR #852（Open、Ready）が開いている。codec を vendoring して archive 90 の空の V9 テーブルだけを受理する PR #883（Draft）も開いているが、どちらも main には統合されていない。

**証拠（Rhino 9）**

- Rhino 9 が archive 90 で書いた 10×20×30 mm の箱（閉、6 面、12 稜、8 頂点、面積 2200 mm²、体積 6000 mm³）とシート（20×15 mm の開いた平面）は、Rhino 9 が読み戻して同じ値になる（ローカル検証レポート A）。
- main の NODES（cadmpeg 0.6.12）は、この 2 つを **コンテナの段階で拒否する**。箱は `expected table or EOF at offset 2527`、シートは offset 2531 （ローカル検証レポート A）。
- PR #852 の記述では、拒否されるオフセットのチャンクは `TCODE_SECTION_STYLE_TABLE`（`0x10000027`）。続く `0x10000028`・`0x10000029` も V9 専用で、cadmpeg 0.6.12 の `table_rank` に登録されていない。#852 の記述では、最新の cadmpeg-codec-rhino 0.7.0 も同じ未登録である（PR の記述に基づく。この台帳では再確認していない）。
- PR #852 は、vendored codec が返す非空の V9 テーブル・終端マーカー欠落のエラーも、同じ案内の対象として認識するよう更新された（verified_sha `0125c9b7`、PR の記述に基づく）。
- PR #883（Draft）: cadmpeg-codec-rhino 0.6.12 を vendoring し、4 ファイルのパッチで archive 90 の **空の** V9 テーブルだけを受理する。15 件のテストを含む。Rhino は PR 内で起動していない（PR の記述に基づく）。
- ローカル検証レポート C では、codec を scratch で一時的に修正した場合（`src/container.rs` の変更）、archive 90 の箱とシートが decode でき、strict モードで拒否されなかった。異常系（非空の V9 テーブル、終端マーカーなし、順序違い、archive 80 に V9 テーブルがある場合）は想定どおり拒否された。**この検証で Rhino は起動していない。** この scratch の修正が #883 のパッチと同じ内容かは、この台帳では確認していない。

**残るギャップ**

- main の NODES は archive 90 を読めない。#852 は診断文言のみで、受理条件は変えない。
- #883 は Draft で、未統合。
- #883 のパッチで decode した結果を Rhino が検証したものはない。
- 「Rhino 9 が書いた archive 90 を NODES が読める」と言える証拠は、まだない。

---

## T2: archive 80 の平面 B-rep 読み込み

**状態:** main は拒否する。修正は PR #853（Open、Ready）。

**証拠（Rhino 9）**

- Rhino 9 が archive 80 で書いた箱（6 面、12 稜、閉、2200 mm²、6000 mm³）とシート（1 面、4 稜、開、300 mm²）を、Rhino 9 が読み戻して同じ値になる（ローカル検証レポート A）。
- main では、この archive 80 の箱とシートのコンテナは読めるが、B-rep が「平面でない面（曲面・NURBS）を含みます」として拒否される（ローカル検証レポート A）。原因は、Rhino が平面を次数 1 の `NurbsSurface` として保存すること（NODES の読み込みは `PlaneSurface` だけを受け付けていた）。
- PR #853 は、次数 1・非周期・2×2 以上・正の重み・制御点が同一平面上にある面だけを平面として受理する。近似的に反った面は拒否する（0.01 mm の反りで、ボディ全体を拒否するテストあり）。#853 の本文では、Rhino 9 が書いた archive 80 の箱・シート、Rhino が書いた archive 70 の対照データを読むテストが通っているとされる（PR の記述による）。

**残るギャップ**

- #853 は未統合。main の読み込みはまだ拒否する。
- 確認したのは archive 80 だけ。archive 90 は T1 の通り未対応。
- 曲面・NURBS の面、曲線の稜線、複数シェル、配置付きボディは対象外。
- Rhino 8 の本体で書いたファイルは確認していない。

---

## T3: NODES → Rhino の平面 B-rep 書き出しの妥当性

**状態:** main の書き出しは、Rhino で **無効** と判定される。修正は PR #854（Draft）。main で「Rhino で開ける」とは言えない。

**証拠（Rhino 9）**

- main の書き出し（archive 70）の箱（NODES 出力、6 面、12 稜、8 頂点、体積の設計値 6000 mm³）を Rhino 9 で開くと、次のとおり（ローカル検証レポート A）。
  - `IsValid`: false（ログ: `ON_Brep.m_T[0] 2d curve is not inside surface domain.`）
  - 面積: 6.0 mm²（期待 2200）、体積: 20.0 mm³（期待 6000）
  - 各面のサーフェスは `[-1,1]×[-1,1]` 固定で、トリムが曲面のパラメータ範囲の外にある
- Rhino 自身が書いた archive 70 の対照データは正常（面積 2200、体積 6000）。
- PR #854 の本文の記録では、同じ書き出し経路を修正し、面ごとに実際の範囲を持つ NURBS 平面（次数 1、2×2）で書いたところ、Rhino 9 で `IsValid` true、閉、2200 mm²、6000 mm³、6/12/8 となった。これは箱 1 件の報告で、ローカル検証レポートには含まれていない。

**残るギャップ**

- #854 は未統合。Draft。
- 箱の Rhino 確認は #854 の 1 件だけ。
- シート: #854 は NODES 内でシートを読み戻すテストを持つが、**Rhino でシートを検査した記録はない**。NODES 出力のシートを Rhino 9 で開いて確認することが未了。
- 角柱、複数面の形状、穴のある面も #854 の Rhino 記録にない。
- main の読み込み（T2）が #853 に依存するため、NODES 自身で修正後のファイルを再読み込みする確認は、#853 の統合後になる。
- 「NODES が書いたファイルを Rhino が正しく扱う」ことを一般に言える証拠は、#854 の箱 1 件まで。

---

## T4: 複数ボディ

**状態:** main は 1 ファイルに B-rep を 1 体だけ書き、2 体目以降は警告して省略する。PR #848（Draft）が複数体の書き出しを扱うが、Rhino 9 の問題（T3）を理由に **統合保留** とされている。

**証拠**

- Rhino 9 での確認はない。
- PR #848 の記録（Rhino 以外、NODES 内部の検証）: 箱とシートの 2 体、同一形状 32 体を書き出して、NODES のデコーダで全部読み戻せた。
- PR #848 の記録: cadmpeg の `finalize` は、読み戻したボディを入力順ではなく、アーカイブのオブジェクト ID 順に並べ替える。順序を保つには依存側か読み込み側の変更が必要。
- PR #848 の記録: 集合上限（B-rep 1024 体、要素 100 万、走査量 800 万、メッシュ 4096 件、64 MiB）を追加。上限値の妥当性の証明はない。

**残るギャップ**

- Rhino 9 での確認は未実施。
- #848 は統合保留で、「統合前に T3 の修正を優先する」と記録されている。
- 読み戻し順は ID 順になる（入力順は保たれない）。

---

## T5: 穴・ISO トリム

**状態:** PR open（#883、Draft）。codec 側の vendoring パッチを含むが、未統合。main の書き出しは、穴のある平面を扱えない（T3 の範囲）。

**証拠（Rhino 9）**

- ローカル検証レポート B: 20×20 mm の外周、10×10 mm の穴（内側ループ）の平面（面 1、稜 8、ループ 2、面積 300 mm²）を、試作 codec で書いた archive 70 として、Rhino 9 で **修復操作なし** に検査した。`IsValid` true、`IsValidWithLog` の結果は問題なし（ログなし）。
  - トリムの ISO 列は `[4,5,6,3,1,2,1,2]`。以前のブロッカー（`ON_Brep.m_T[4].m_iso` の不一致）は解消。
  - 同じファイルを Rhino 9 で archive 80 に保存し直すと、有効性と測定値（面積 300.00000000000006、UV の穴の符号付き面積 −100）が保たれる。
  - 直線の pcurve 版と NURBS の pcurve 版の両方で、同じ結果。
- #261 のコメント（追試）も、同じ穴付き平面が修復なしで有効と報告している。
- PR #883（Draft）の記述では、同じ ISO のフラグ（`[4,5,6,3,1,2,1,2]` を含む）を書き出す 15 件のテストを含む。PR 内で Rhino は起動していない（PR の記述に基づく）。

**残るギャップ**

- #883 は未統合。
- 検証は 1 穴の正方形平面だけ。複数の穴、曲面の穴、複数面の形状は未検証。
- main の NODES は、この穴付き平面を書き出せない（T3・T4 の範囲）。
- ローカル検証レポート C の組み合わせ（T1 の修正と ISO の修正）は、decode のテストのみで、Rhino の検証はしていない（Rhino は起動していない）。

---

## T6: 平面トリムの作業フロー

**状態:** merged（#846、平面トリムの面積）。PR open: #878（開いた平面 B-rep の面積重心、Open・Ready）、#879（Draft）。

**証拠**

- #846 の内容: 面の境界が直線と円弧だけで、機械精度の範囲で認定できる平面トリムの面積を、閉形式（符号付き面積）で合計する。自由曲線、曲面、開いた・自己交差・非連結・入れ子・交差する境界、作業上限、キャンセルは、既存の `ExactArea`（テッセレーション）に戻す。
- #407 のコメント: 100×100 mm の平面に半径 10 mm の円穴がある場合は 10,000 − 100π mm²。Linux と Windows の CI は成功（#846 の統合候補時点）。
- PR #878（Open、Ready）: 直線・円弧の境界で認定できる、開いた平面 B-rep の面積重心を解析的に計算する。37 件の回帰テスト。Linux と Windows の CI は成功（PR の記述に基づく）。
- PR #879（Draft）: Rhino 実ファイルのシートトリムと箱の計測を、NODES の中でグラフとして検証する。Rhino 自体で照合したものではない。
- 参考（Rhino の値）: 20×20 mm の穴付き平面（T5）の Rhino 9 の面積は 300 mm²。これは試作 codec の結果であり、#846 の NODES 側計算と照合したものではない。

**残るギャップ**

- Rhino 9 で、NODES の出力に対する #846 の面積・#878 の重心を照合した証拠はない。
- 曲面のトリム面積と重心は未対応（#407 のコメントによる）。
- #407 の残り（修復の既存ノードへの接続、面と面のフィレット）は Open。
- 「平面トリムのワークフローが Rhino で同じ結果になる」とは、まだ言えない。

---

## T7: 曲面・NURBS（未対応）

**状態:** unsupported。

**現状**

- main の読み込み（#795）は、NURBS 面、曲面、複数シェル、配置付きボディを日本語の警告で拒否する。
- main の書き出し（#793、IO_NOTES）は、曲面・NURBS を含む B-rep を省略する。メッシュへは変換しない。
- #846 の面積認定は、曲面のトリムを対象外にする。
- #853 は次数 1 の平面キャリアだけを受理する。曲面は対象外。
- #407 の本文: 自由曲面どうしの稜線フィレットと大きな半径変化は未対応。

**Rhino 9 の証拠:** なし。

**残るギャップ:** 全面。

---

## T8: 速度比較

**状態:** not measured。

- この台帳の参照元（Issue・PR・ローカル検証レポート）のいずれにも、Rhino 9 と NODES の処理時間の計測値はない。
- PR #894（Draft）は NODES 内部のビューポート法線の再構築を速める PR で、Rhino との比較ではない。
- PR #848 の「集合上限」は安全のための上限であり、性能の値ではない。
- 速度について、NODES が Rhino より速いとも遅いとも言えない。

---

## 参照元

- Issue [#261](https://github.com/07egta/NODES/issues/261)（コメント）、[#407](https://github.com/07egta/NODES/issues/407)（コメント）
- PR [#793](https://github.com/07egta/NODES/pull/793)（merged）、[#795](https://github.com/07egta/NODES/pull/795)（merged）、[#800](https://github.com/07egta/NODES/pull/800)（merged）、[#846](https://github.com/07egta/NODES/pull/846)（merged）
- PR [#848](https://github.com/07egta/NODES/pull/848)（Draft・保留）、[#852](https://github.com/07egta/NODES/pull/852)（Open・Ready）、[#853](https://github.com/07egta/NODES/pull/853)（Open・Ready）、[#854](https://github.com/07egta/NODES/pull/854)（Draft）
- PR [#878](https://github.com/07egta/NODES/pull/878)（Open・Ready）、[#879](https://github.com/07egta/NODES/pull/879)（Draft）、[#883](https://github.com/07egta/NODES/pull/883)（Draft）、[#894](https://github.com/07egta/NODES/pull/894)（Draft）
- ローカル検証レポート（読み取りのみ。ファイルの場所はこの文書に書かない）
  - A: Rhino 9 ネイティブ互換プローブ（2026-12-06）
  - B: 穴付き平面の ISO 再確認（2026-12-06）
  - C: archive 90 と ISO の組み合わせ codec 試行（2026-12-06）

## 更新ルール

- 証拠の欄には、確認した Rhino のビルド、方法（API か GUI か）、対象（ファイルの種類と寸法）を必ず書く。
- PR の結果は「PR の記述による」と書く。この台帳で再実行していないものを、確認済みとして書かない。
- 状態が変わったら（PR の統合、クローズ、Draft の解除）、表と本文の両方を直す。

```nodes-coordination
{
  "version": 1,
  "mission": "RHINO9-INTEROP",
  "task": "rhino9-compat-ledger",
  "base_sha": "3a7cb03def91dc96e87f0d9924814fd5ca3280cf",
  "priority": "P2",
  "state": "review",
  "issues": [261, 407],
  "depends_on": [],
  "scope": ["docs/development/RHINO9_COMPATIBILITY.md", "docs/IO_NOTES.md"],
  "checked_at": "2026-12-06T11:34:44Z",
  "verified_sha": null,
  "handoff": "docs のみ。コード変更なし。PR #852・#853・#854・#848・#878・#879・#883・#894 の状態は 2026-12-06 に再確認。#853・#854 の統合後に T2・T3 を、#883 の統合後に T1・T5 を、#848 の再開後に T4 を、#878 の統合後に T6 を更新する。速度比較は未計測のまま。"
}
```
