# 開発・検証フィードバック

ここでは、NODES の動作確認結果と次に試すことを記録します。記載する SHA は検証対象で、この開発ブランチへの取り込みを意味しません。

## 2026-12-01（日本時間）

- **確認時点の main:** [84dd1e3](https://github.com/07egta/NODES/commit/84dd1e3c776d577db7c0e5619b3cf833eddafb10)。点群の間引き・法線推定・偏差計算などがマージ済み。この SHA の配布物や対話操作はここでは未検証。
- **一つ前の更新で確認できた動作:** [a4b3c5e](https://github.com/07egta/NODES/commit/a4b3c5e8a30c5424ef09cb898dacc02961c80d28) の [Linux 配布物](https://github.com/07egta/NODES/actions/runs/46603593597) をダウンロードし、ハッシュとビルド情報を照合。同梱 CLI で、一辺 4 mm の四隅から四角形メッシュ（4 頂点、2 三角形）を生成し、保存後に再評価した。四つの頂点法線はすべて上向きになり、頂点の並びを逆にするとすべて下向きになった。
- **直近で検証済みの Windows 試用版:** [700d8b7 の ZIP](https://github.com/07egta/NODES/actions/runs/46564588827/artifacts/15451528903)。同 SHA の Windows CI は 1,289 件成功・0 件失敗・18 件スキップ。ZIP のハッシュ、同梱バイナリの x64 形式、CI 上の同梱 CLI 動作を確認。Windows での GUI 起動・操作や実機印刷はこの証拠に含まれない。
- **次の確認:** 新しい main の Windows 配布物を SHA まで照合し、利用可能な Windows 環境で初回描画を確認する。その後、編集 → 再計算 → 保存 → 再起動 → 再読込 → 書き出しを別に確認する。

### 20:20 JST: XY の2円の交点

- [ドラフト PR #377](https://github.com/07egta/NODES/pull/377)、検証したソースは `cc41025fdbf92a885e597ba9c18ac1294d63a774`。半径差が大きく接していない2円で、交点が出る症状を修正。近接する別々の中心を同一点扱いしない。
- 修正版 Linux CLI の新規作成・保存・再評価で6ケースを確認。交わらない内側・外側は0点、実際の接点は1点、中心がごく近くても別々なら2点。ライブラリテストは414件成功、0件失敗、5件無視。
- [正式 CI](https://github.com/07egta/NODES/actions/runs/46633793256) は実行中。main には未統合。次は Linux・Windows の必要チェックで同じ変更を検証する。

### 22:00 JST: 面・曲線編集と出力の再現試験

- 確認した main は [41f2913](https://github.com/07egta/NODES/commit/41f2913d273c4ed10f800e67fbaa78abaf57e550)。以前の [Windows 試用版](https://github.com/07egta/NODES/actions/runs/46637646179/artifacts/15488045888) は `5b23e05f189af991841247a527c7a0d17858ce46`。Windows CI は 1,370 成功、0 失敗、21 無視。ZIP の 1,015 ファイルを照合したが、Windows 実機の GUI・印刷は未検証。起動時の DLL エラーと診断方法を [#383](https://github.com/07egta/NODES/pull/383) へまとめた。
- [#378](https://github.com/07egta/NODES/pull/378) は Bake の JSON 読込量を制限し、不要な Mesh の複製を減らした。ローカルで 421 ライブラリ・19 統合テスト成功。[#379](https://github.com/07egta/NODES/pull/379) は Timer の小数刻み境界を修正。実 CLI で `0.3 / 0.1` のステップが 2 → 3 に戻ることを確認。
- [#380](https://github.com/07egta/NODES/pull/380) は STL へ記録される座標でトポロジーを判定。当初の Clippy エラーをテスト側のみ修正。遠方の 0.002 mm の隙間に起因する結合を実 CLI で検出。[#381](https://github.com/07egta/NODES/pull/381) は Path Mapper が先に一致するルールだけを適用。アプリにリンクした 35 件が成功。
- [#382](https://github.com/07egta/NODES/pull/382) は原点から離すだけで離れた曲線が G2 と誤判定される問題を修正。NURBS の 34 件成功、1 件無視、実 CLI で原点付近と約 100 m 離した例を評価。
- [#384](https://github.com/07egta/NODES/pull/384) は GPU CLI で利用した API・デバイス種別・ドライバーを表示。CLI 16 件、診断表示 1 件成功。6 万ベクトルで Mesa ソフトウェアと CPU の一致を確認。物理 GPU は未検証。
- いずれもこの時点では main 未統合。次はブランチと最新 main の組み合わせで必須 CI が成功した差分から統合し、最新 Windows 配布物を照合する。

### 23:15 JST: Rhino / Grasshopper の操作と互換性

- [#382](https://github.com/07egta/NODES/pull/382) の曲線連続性修正は、Linux・Windows を通過した候補と実際のマージのツリーが一致。現行 main は [f809ac4](https://github.com/07egta/NODES/commit/f809ac40c2d20e0ad4792c55ef619621ca3da1de)。この main の配布 CI は別に実行中。
- 一つ前の [41f2913 Windows 試用版](https://github.com/07egta/NODES/actions/runs/46647348764/artifacts/15493865835) は 1,375 件成功、0 件失敗、21 件無視。ZIP 内 1,015 ファイルの長さとハッシュ、展開後の CLI を確認。Windows 実機での UI、Intel Arc、印刷は未検証。
- [#391](https://github.com/07egta/NODES/pull/391) は Rhino 8 の操作を参考に、Ctrl/Cmd＋縦ホイールで画面中央を保つ。通常ホイールのカーソル基準はそのまま。実 egui の入力テスト 13 件成功。[#390](https://github.com/07egta/NODES/pull/390) は Space でパンした後やウィンドウ切替時に検索が誤って開く症状を修正。実 egui 54 件成功、1 件無視。
- [#393](https://github.com/07egta/NODES/pull/393) では配線中央を Shift＋クリックして枝と値をページ表示。通常クリックの中継点は維持。実アプリのキャンバステスト 21 件成功。33 番目の空の枝に到達でき、再計算中は旧値を表示しない。さらに入力イベントの Shift 状態を使う修正を検証中。
- [#392](https://github.com/07egta/NODES/pull/392) は限られた GHX で元の配線順を保持。合成した2つの入力ファイルを読み、足し算の結果 `[12, 15]` と `[15, 12]` の差を保存・再読込後も確認。実アプリのグラフ 3 件、CLI 16 件成功（独立した別修正を含むローカルビルド）。Rhino で保存した実ファイル・binary GH と一般の GHX は未検証。
- [#394](https://github.com/07egta/NODES/pull/394) は等間隔曲線分割の終点／継ぎ目重複を修正。実アプリ 4 件成功。[#395](https://github.com/07egta/NODES/pull/395) は `数値スライダー` と `numeric` の検索順位を改善。実検索テスト 50 件成功、1 件無視。これらのドラフトと #390–393 は main 未統合。

## 2026-12-02（日本時間）

### 00:10 台: Issue の再現・修正

- 確認時点の main は [0245102](https://github.com/07egta/NODES/commit/02451027e5486a117b9fbd40abd11d93f94f44e2)。数値スライダー検索の #395 と画面中央基準ズームの #391 が統合済み。[この main のビルド](https://github.com/07egta/NODES/actions/runs/46675315009) は確認時点で実行中。
- [#393](https://github.com/07egta/NODES/pull/393)（`d5c3053`）で [Issue #34](https://github.com/07egta/NODES/issues/34) の右クリックメニューを修正。実際の egui 入力で配線から約 70 px 離れたメニューまで移動して固定でき、切断が選択した線だけに効くことを確認。ヘッドレス 23 件成功。[Linux・Windows の正式チェック](https://github.com/07egta/NODES/actions/runs/46676120714) と Windows 実機の操作は別途確認。
- [#413](https://github.com/07egta/NODES/pull/413)（`b0ee886`）で [Issue #31](https://github.com/07egta/NODES/issues/31) の原因ノードと下流の表示を区別。実際の egui と評価処理を使った絞り込みテストは 25 件成功。実機での画面と現行 main に対する正式チェックは未確認。
- [#415](https://github.com/07egta/NODES/pull/415)（`58b8b6c`）は初回案内から作品例を開ける。ヘッドレス 5 件成功。既定値表示は別に検証中。[#416](https://github.com/07egta/NODES/pull/416)（`9b969b4`）は限定した名前の 3MF モデルをパッケージ内から読み込む。Linux の実アプリ依存で 7 件、一般入力回帰 26 件成功（独立した STEP 差分も含むローカルビルド）。これらのドラフトはまだ main に入っていない。
- 次は対象 SHA の Linux・Windows チェックと Issue の画面条件を確認する。無線入力は既存 #374 を再利用し、同じ修正を新規 PR に分けない。

### 01:30 台: 配線の確認・壊れやすい入力の回帰テスト

- `main` に [配線から値を見る #393](https://github.com/07egta/NODES/pull/393)、[内部の開始モデル名が異なる 3MF #416](https://github.com/07egta/NODES/pull/416)、[ほぼ垂直な平面の傾きを保つ #418](https://github.com/07egta/NODES/pull/418) が入った。確認した SHA は `6d9ccfe`。新しい SHA の両 OS 配布物は未確認。
- #393 の [旧候補 `10a01ac` の公式 Linux ビルド](https://github.com/07egta/NODES/actions/runs/46676120714) を実際に開き、配線と出力端子で 3 枝・11 要素、枝ごとの数と先頭値を確認。右クリックメニューへカーソルを移して固定し、配線から離れても表示が残った。試した UI の該当ソースはマージ版と同じだが、最新 main の Windows 実機では未確認。永続化した操作回帰テストは [#441](https://github.com/07egta/NODES/pull/441)、ローカル 22 件成功。Issue #34 は未完了。
- [#413](https://github.com/07egta/NODES/pull/413) と [#415](https://github.com/07egta/NODES/pull/415) は旧候補で両 OS の CI に成功。旧 Linux ビルドを実際に開き、原因ノードと下流の表示差、原因と対処のツールチップ、初回ガイド、作品例の読み込みと既定値の見え方を確認。新しい PR ヘッドの検証は別に実行中。
- [#430](https://github.com/07egta/NODES/pull/430) は無線ノードで Bake の固定値を保つ。再現 4 件、既存統合 23 件、堅牢性 7 件成功（既存の無視テストを除く）。[#428](https://github.com/07egta/NODES/pull/428) の枝ごとの順序照合は関連 40 件、[#438](https://github.com/07egta/NODES/pull/438) の空の編集枝は実グラフの保存・再読込を含め 38 件成功。これらはローカル検証で、正式 CI と Issue の完了条件は未達。
- [#427](https://github.com/07egta/NODES/pull/427) は連番書き出し先の上書きを確認（25 件）、[#435](https://github.com/07egta/NODES/pull/435) はパッケージ CLI が入力自体を上書きする指定を拒否（22 件）。[#433](https://github.com/07egta/NODES/pull/433) は STEP・IGES のドロップで既存作品を残したまま形状を取り込む（13 件）。ドラフトごとの狭い検証で、最新版の Windows 操作は未確認。

### 02:00 台: STEP 文字互換と配線の Windows 証拠

- 確認した main は [`7f23458`](https://github.com/07egta/NODES/commit/7f23458f6e5ae74e9ba893a6235be4fad9378bae)。曲線上の距離から接線を取る [#426](https://github.com/07egta/NODES/pull/426) が統合済み。この main の [正式チェック](https://github.com/07egta/NODES/actions/runs/46697957991) は確認時点で開始待ち。
- [#454](https://github.com/07egta/NODES/pull/454)（`f47dc70`）は旧式 STEP の文字コード指定を文字列単位で読む。固定した依存関係で実カーネルをビルドし、9 ページと 5 件の対照例をインポート。部品名を復元し、全例が閉じた 30 mm³ の立体と確認。別の構文ハーネスは 6 件成功。main 未統合、正式 CI・Windows は未確認。
- [Issue #34](https://github.com/07egta/NODES/issues/34) の対象だった配線の値確認について、[#393 の旧 Windows 検証パッケージ](https://github.com/07egta/NODES/actions/runs/46676120714/artifacts/15509058367) を照合。候補 `10a01ac` の Windows 自動テストは 1,411 件成功、0 件失敗、21 件無視。ZIP 内 1,016 件のマニフェストが一致し、該当 UI 2 ファイルは確認時点の main と同じ。最新 main の実機操作とは別なので、Issue は開いたまま。
- 次は最新 main の Linux・Windows 成果物を照合し、[#413](https://github.com/07egta/NODES/pull/413) と [#430](https://github.com/07egta/NODES/pull/430) の現在の候補が正式検証を通ったか確認する。

### 02:26 JST: エラー表示の統合と実データでの回帰検証

- [Issue #31](https://github.com/07egta/NODES/issues/31) の [PR #413](https://github.com/07egta/NODES/pull/413) は [`43952d6`](https://github.com/07egta/NODES/commit/43952d6e6b257e1ff741469b61a27b3663289d83) に統合済み。実際の統合と同じ画面ソースを使った egui 検証では 101 件成功、0 件失敗、3 件無視。原因と下流エラーを見分けながら、独立した配線を Shift で固定できる。再計算待ちでは旧値を表示しない。
- [マージ後の正式 CI](https://github.com/07egta/NODES/actions/runs/46702952245) は確認時点で開始待ち。[旧候補の Windows ZIP](https://github.com/07egta/NODES/actions/runs/46688657383/artifacts/15515507791) は 1,454 テスト成功、0 失敗、21 無視。1,016 ファイルを照合済みだが最新 main とは別。Issue #31・#34・#72 は開いたまま。
- [#459](https://github.com/07egta/NODES/pull/459) は面が欠けていた多角形 STEP を修正。実カーネルで 2 通りの面の向きが閉じた 6 面・30 mm³ に読み込まれ、誤った向きは引き続き拒否された。[#460](https://github.com/07egta/NODES/pull/460) はケージのマウス解放時の選択が正しくなり、実入力 8 件成功。[#461](https://github.com/07egta/NODES/pull/461) は未使用の遠方頂点に左右される面積・重心を修正し、比較テスト 11 件成功。3 件はドラフト、最新 Windows は検証待ち。

### 03:45 JST: 無線ノードの編集とスケッチ

- [#430](https://github.com/07egta/NODES/pull/430) は [main `0daa5ca`](https://github.com/07egta/NODES/commit/0daa5ca7f6d2b50374174928c18faee625b2bf1d) に統合済み。現在の関連コードで 27 件成功・0 件失敗・1 件スキップ。実際の日本語チャンネル名で接続・再計算・保存・再読込を確認した。ただし、既存配線の後で名前を変えると循環ができ保存できなくなる別経路を再現したため、[Issue #72](https://github.com/07egta/NODES/issues/72) は未完了。名前変更がグラフを壊さないように修正を進める。
- [#441](https://github.com/07egta/NODES/pull/441) の配線右クリックの操作回帰テストも main に統合済み。現行 [正式 CI](https://github.com/07egta/NODES/actions/runs/46714524273) の Linux・Windows 両方の最新成果物は未確認。旧候補の成果物を最新 main の結果とは扱わない。
- [#493](https://github.com/07egta/NODES/pull/493)（`2c475278087625c0c566112e9e113135d8789a2e`）は小さな円との交点を修正し、実際のスケッチ API で両側の交点を選択できた。[#494](https://github.com/07egta/NODES/pull/494)（`f0754828a4b8d24733bd90e3a832d7380ce91089`）はコンパイル不能だった既存スケッチ単体テストを、製品コードを変えずに復旧。Linux のロック済み依存で 129 件成功・0 件失敗・従来のスキップ 1 件。どちらもドラフト、Windows は未確認。

### 04:05 JST: 無線ノード編集の保存保護と分割 3MF

- [Issue #72](https://github.com/07egta/NODES/issues/72) の名前変更 [#499](https://github.com/07egta/NODES/pull/499)（`aaffeba`）と削除 [#502](https://github.com/07egta/NODES/pull/502)（`800f64c`）は、循環を作る操作だけ拒否し、元の名前・配線・選択を保つ。名前変更は実際の egui 操作と保存を含む 61 件成功。削除は実メニューからの選択と保存保護を含む 108 件成功（[#498](https://github.com/07egta/NODES/pull/498) と同時検証）。各候補で正規のライブラリソースをビルドし、デスクトップソースの型検査と統合テスト 27 件成功。部品化・貼り付け・固定解除・保存にすでにある拒否経路も追加で 5 件確認済み。どちらもドラフトで、Issue は閉じない。
- [#503](https://github.com/07egta/NODES/pull/503)（`2f9ab8d`）は分割 3MF の色をまとめて書き出したときと一致させる。10 部品の色と再読込形状が一致、関連テスト 2 件と書き出し回帰 7 件成功。別の 3MF 読込ライブラリでも 10 件開けた。プリンタや Windows 実機は未検証。
- 確認した main は [`0daa5ca`](https://github.com/07egta/NODES/commit/0daa5ca7f6d2b50374174928c18faee625b2bf1d)。[正式 Check](https://github.com/07egta/NODES/actions/runs/46714524273) は確認時点で Linux の実行機割り当て待ち。未開始はテスト失敗ではなく、別の候補の Windows ZIP は現行 main の動作証明ではない。

### 04:30 JST: 配線全体の値と無線エラーの原因

- [#522](https://github.com/07egta/NODES/pull/522)（`c1ad91a`）は配線の中央以外でも値をプレビューする。曲線の4分の1、中点、空の枝、配線外で表示しないことを、実際の egui ポインタ入力で確認。単独33件・[#498](https://github.com/07egta/NODES/pull/498) 併用36件成功、いずれも失敗0。クリック、中継点、固定は引き続き中央だけ。[Issue #34](https://github.com/07egta/NODES/issues/34) は開いたまま。
- [#518](https://github.com/07egta/NODES/pull/518)（`38be4cb`）は無線受信側を誤って原因として描かず、送信元をたどって元のエラーと対処を示す。通常の配線、固定、無効、重複、未接続の振る舞いは維持。実際の表示を含む104件と統合テスト27件が成功。[Issue #31](https://github.com/07egta/NODES/issues/31) は開いたまま。
- 現行 main `0daa5ca` の[正式 Linux CI](https://github.com/07egta/NODES/actions/runs/46714524273)が待機を抜け、厳密な Clippy を通ってテストに進んだことを確認。この時点で現行 Windows 配布物と上のドラフトの正式結果は未確認。

### 04:43 JST: 現行 main の Linux 配布物

- [正式 Check 46714524273](https://github.com/07egta/NODES/actions/runs/46714524273) の現行 main `0daa5ca7f6d2b50374174928c18faee625b2bf1d` は、Linux の厳密な Clippy とテストを通過。テストは1,503件成功・失敗0・23件スキップ。
- [Linux x64 配布物](https://github.com/07egta/NODES/actions/runs/46714524273/artifacts/15532656054)を取得し、BUILD-INFO の SHA、アーカイブ SHA-256 `15941251bc166a98206a4d70208a70944da16e040b0a60338c870164340eae25` を確認。同梱 CLI で円形配列と麻の葉を検証・計算し、CPU ベクトル加算の一致を確認。入力とパッケージは上書きしていない。
- この時点で Windows ジョブは開始待ち。実デスクトップの操作やダウンロード物の Windows 実機起動は未確認。ドラフトの変更はこの main パッケージに含まれない。

### 05:03 JST: 保存ショートカットと IGES の指定範囲

- [#538](https://github.com/07egta/NODES/pull/538)（`785e0aa`）では同じフレームの文字入力を反映してから Ctrl/Cmd+S で保存する。実際のタイトル編集・ファイル書き込み・再読込を含む Linux ネイティブデスクトップテスト181件成功・失敗0・4件スキップ。別名保存は従来どおりダイアログを出す。Windows 実機は未確認。
- [#533](https://github.com/07egta/NODES/pull/533)（`1a1f619`）は IGES の双一次面で指定した60 mm²の範囲を、支持面全体200 mm²に広げない。実カーネルの公開APIテスト5件成功。高次の制限付き自然境界は、誤った拡張ではなく未対応として報告する。
- [#499 の Linux 候補](https://github.com/07egta/NODES/actions/runs/46720167445/artifacts/15531742810)は CI 1,505件成功・失敗0・23件スキップ。配布物を取得し、埋め込み SHA と同梱 CLI を確認。Windows CI は開始済みだが結果・配布物は未確認。上記の候補はまだ main 未統合。

### 05:28 JST: 配線の検証と操作・読み込みの回帰修正

- 配線プレビュー [#522](https://github.com/07egta/NODES/pull/522) の正式 Linux 配布物（`4dd80c04310feab98e634e26d87ab8cd9014eb72`、SHA-256 `ea62053ddcb20e4d714bfa0c2a75bc1def3ec9715c21a6c61ed3e842321e1188`）を取得し、同梱 CLI で #34 用プロジェクトの出力が3枝・11項目になることを確認。Windows CI は実行中。画面上でのホバーとピン留めの確認は別途必要。
- [#546](https://github.com/07egta/NODES/pull/546)（`76f29cc`）では短い折れ線でも両端点を保持する。保存プロジェクトを使った回帰テスト2件成功。[#545](https://github.com/07egta/NODES/pull/545)（`736fbe2`）では Sift が小数ラベルを勝手に丸めない。保存グラフテスト1件と既存 Data Tree テスト21件成功。
- [#544](https://github.com/07egta/NODES/pull/544)（`ded9b7f`）ではオプションの面選択付き3MFを読み込み、形状・単位・配置を保つ。アプリの回帰テスト3件成功。必須・未知・不正な拡張は引き続き拒否する。
- キーボードでファイルを開く [#548](https://github.com/07egta/NODES/pull/548)（`c1b0a40`）はネイティブ Linux デスクトップテスト183件成功・失敗0・4件スキップ。値ビューでページ切替後に先頭枝を表示する [#549](https://github.com/07egta/NODES/pull/549)（`d11b9ae`）は182件成功・失敗0・4件スキップ。いずれもドラフトで、main への統合と実画面・Windows 確認は未実施。

### 05:45 JST: Windows 配布物と形状・操作の検証

- 無線チャンネル名の編集 #499 の [Windows 配布物](https://github.com/07egta/NODES/actions/runs/46720167445/artifacts/15536798334) を確認。ZIP SHA-256 は `c31cac54f8ec059d09bcd151224aa36e100f918d48a4280fb05310cad04cb387`。同梱のビルド情報は `e888fa752a69089141740f00a973ee823829dde6`、アプリと CLI はともに x64 Windows 用。CI は Windows 1,502件、Linux 1,505件成功、失敗0。Windows 実画面の操作は未確認で、main 未統合。
- [#551](https://github.com/07egta/NODES/pull/551) はグループをゆっくりドラッグしたときに開始直後の移動が失われる問題を修正。Linux デスクトップ版のネイティブテスト182件成功・失敗0・4件スキップ。
- [#552](https://github.com/07egta/NODES/pull/552) は長い線の隣の小さい円弧がオフセット再計算で半径半分になる問題を修正。実スケッチライブラリの回帰2件成功。接線と非交差の挙動を維持。上の修正はドラフトで main 未統合。
- [#424](https://github.com/07egta/NODES/issues/424) の計測では、現行 main の Linux CLI で半径約71,378 mmの厳密球を含む保存グラフを再生し、球ノードが4.46秒を使って2.5秒の停止目標を超える事例を確認した。花器ノード単体に同じ遅延は見られない。テッセレーションを含むため、原因全体の解決や精度低下を伴う設定変更は行っていない。

### 05:56 JST: 配線プレビューと固定の Linux 実画面

- [#522](https://github.com/07egta/NODES/pull/522) のマージ候補 `4dd80c04310feab98e634e26d87ab8cd9014eb72` の正式 Linux 配布物を起動（アーカイブ SHA-256 `ea62053ddcb20e4d714bfa0c2a75bc1def3ec9715c21a6c61ed3e842321e1188`、実行ファイル SHA-256 `e963cbf5d127198f303871af7f6f6023ce3921ac9953cd538b9f7c3df3ebdf45`）。テスト用グラフは数列とリスト分割の3ノード。
- マウスを配線の中央から外れた位置に置いて [3枝・11項目の確認](qa/2026-12-02-issue34/wire-hover.jpg)。右クリックして [固定項目にカーソルを移してもメニューが消えない](qa/2026-12-02-issue34/wire-menu.jpg) こと、操作後は [カーソルを離しても表示が残る](qa/2026-12-02-issue34/wire-pinned.jpg) ことを確認。Windows の画面操作、main への取り込みは別の確認。

### 06:12 JST: #522 の main 統合と出力端子の確認

- [#522](https://github.com/07egta/NODES/pull/522) を [main の `98841d3`](https://github.com/07egta/NODES/commit/98841d37cf2dfa6874e552c7d07de56d8ad4efbe) に統合。合成 SHA `4dd80c0` と反映後のソースツリーは同一。Linux 1,505件、Windows 1,502件成功、両方とも失敗0。検証済みのWindows ZIPは [15537479375](https://github.com/07egta/NODES/actions/runs/46727254879/artifacts/15537479375)。
- 同じ Linux 配布物で、未接続の出力端子上にマウスを置き [6枝・11項目と先頭サンプル](qa/2026-12-02-issue34/output-hover.jpg) を表示。右クリックの固定を選択し、マウスを離しても [枝を展開して値を見られる](qa/2026-12-02-issue34/output-pinned.jpg) ことを確認。配線・出力の両方で確認完了。Windows の実画面操作は未確認。

### 07:22 JST: 無線と形状読み込みの検証

- [現行 main](https://github.com/07egta/NODES/commit/98841d37cf2dfa6874e552c7d07de56d8ad4efbe) の [Linux x64 ZIP](https://github.com/07egta/NODES/actions/runs/46745165897/artifacts/15543335797) を照合。Linux は1,505件成功・失敗0・23件スキップ。Windows もテストは通過したが、現行 main の Windows ZIP は確認時点では生成中。
- [#31](https://github.com/07egta/NODES/issues/31) は #518 と #524 を現行 main に組み合わせたローカル Linux 版（ツリー 52103eae1bd37380e907afd16800714fe28be54a）を起動。無線と260段の中継を通った足し算を灰色で表示し、マウスを置くと実際のゼロ除算を示す。画面操作の回帰107件成功・失敗0・3件スキップ。[#524 の旧土台 Windows ZIP](https://github.com/07egta/NODES/actions/runs/46728274129/artifacts/15545374942) は1,502件成功、ZIPと同梱の SHA を照合済み。最新 main を取り込んだ版は [新しい Check](https://github.com/07egta/NODES/actions/runs/46758197028) 待ち。未統合。
- [#72](https://github.com/07egta/NODES/issues/72) は #499 と #502 を現行 main に組み合わせた Linux 版（ツリー 004c109cb1069565613c60e2c638deac8ce43e0c）で検証。重複した送信側を削除すると循環するケースでは、日本語で拒否してノードと配線を保持。経路を外してから同じ操作を行うと削除できた。名前の変更は画面ライブラリのテスト5件成功。実ウィンドウへのキーボード入力と最新土台の Windows 実画面は未確認。
- [#588](https://github.com/07egta/NODES/pull/588) と [#595](https://github.com/07egta/NODES/pull/595) でバイナリ STL の退化面と旧改行を含む ASCII STL を修正。アプリの読み込みテスト34件成功。[#603](https://github.com/07egta/NODES/pull/603) は IGES の MI・KM・MIL・UIN をミリと解釈しない。8ファイルの寸法・体積を Open CASCADE で照合し、対象の変換テスト18件成功。すべてドラフト。
- 次は #448・#499・#524 の最新土台で実行される Check を照合し、#518 と #502 も現行 main での条件を満たしてから順に統合する。未確認の項目が残る Issue は閉じない。

### 07:33 JST: 現行 main の Windows 試用版を確認

- [main `98841d3` の Windows x64 ZIP](https://github.com/07egta/NODES/actions/runs/46745165897/artifacts/15545977632) は Windows CI で 1,502 件成功、0 件失敗、23 件スキップ。同梱の `BUILD-INFO.txt` は `98841d37cf2dfa6874e552c7d07de56d8ad4efbe`。ZIP の全 1,016 項目の整合性と、GUI・CLI 両方の x64 PE32+ 形式を照合。ZIP SHA-256: `10583b0213872a35f4e343eb107138ec0d804b40c35a8d8a0c8ab272e3bc1945`。Windows 実機の操作や Intel Arc は未検証。
- [#518](https://github.com/07egta/NODES/pull/518) は旧土台で Linux・Windows CI が成功し、旧 Windows ZIP も照合。新しい土台の先端 `38f2ad88dab38bef6b54ae0bbaa80e218e60292c` は [Check](https://github.com/07egta/NODES/actions/runs/46760698746) 待ち。未統合。次は #31 と #72 の修正を、取り込む候補そのものの CI と実操作で確認する。

### 07:53 JST: 保存済みグラフと 3D ビューの回帰

- [#618](https://github.com/07egta/NODES/pull/618) は、固定したクラスタを保存して開き直しても二つのデータ枝を維持。固定解除すると入力の変更が反映される。[#619](https://github.com/07egta/NODES/pull/619) は、0.001 mm 離れたメッシュの辺を、三角形の並びに左右されず距離で選ぶ。main `98841d3` にこの2件だけを合わせたソースツリー `882db964e34aad4f29d0f74716be1187bdd88bf1` で、実アプリの Rust ライブラリをビルドして保存グラフ回帰2件成功・失敗0。
- [#617](https://github.com/07egta/NODES/pull/617) はマウスを離した位置で 3D ビューの対象を選ぶ。1フレームに複数のボタン解放が混在する場合は従来の位置解決を維持。対象 egui テスト4件成功。3件ともドラフトで、GitHub の Linux・Windows チェックは未完了。

### 08:18 JST: 最近点の同距離判定と統合確認

- [#448](https://github.com/07egta/NODES/pull/448) は、同距離の点で入力順が守られない例を保存済みグラフで再現。現行の修正先端は `7aeda461a7b4b592715134625937efd9d2cd40f1`。同距離では先頭を選び、異なる距離は極端な座標範囲でも区別する。main `f730fae` に合わせたローカルソースで Data Tree 条件と保存・再読込の45件成功。厳密な距離の比較用517例も成功。さらに後の main 変更はアプリと別のメッシュ処理に限られることを確認したが、[正式 Check](https://github.com/07egta/NODES/actions/runs/46768353009) は未完了のため保留を維持。
- [#450](https://github.com/07egta/NODES/pull/450) の未接続初期値の表示、[#482](https://github.com/07egta/NODES/pull/482) の Shift+Tab、[#484](https://github.com/07egta/NODES/pull/484) の SubD 反転と [#488](https://github.com/07egta/NODES/pull/488) のレイ方向拡大時の安定性は main への反映を確認。新しい main の Windows 実機・配布物は未確認。次は #448 の正確な候補の正式チェックと、#31/#72 の未完了の受け入れ条件を確認する。

### 08:26 JST: 3MF の検証用ファイルを復元

- [#621](https://github.com/07egta/NODES/pull/621) が参照していた7個のテスト用3MFを、その既存ドラフトに復元。先端は `2f65a878c5a5b321d96d06e181096ed2c54c704d`。変更は7ファイルの追加のみ。ZIP の整合性を個別に照合し、対象のネイティブテストは2件成功。パーサーとテストソースは変更なし。[正式 Check](https://github.com/07egta/NODES/actions/runs/46769072353) は未完了。マージはしていない。
- main では、[#457](https://github.com/07egta/NODES/pull/457) のノード棚からのドラッグ位置、[#477](https://github.com/07egta/NODES/pull/477) のズーム開始前の視点移動、[#478](https://github.com/07egta/NODES/pull/478) の書き出し先が存在しない場合のスライサー起動防止が反映済み。確認した main `c22b091` の [Check](https://github.com/07egta/NODES/actions/runs/46769318319) は確認時点で Linux 待ち。新しい Windows 配布物は未確認。
- [#448](https://github.com/07egta/NODES/pull/448) は正式 CI の古い土台での結果を流用せず、正確な候補の検証がそろうまで保留を継続。

### 08:36 JST: スライダーとエラー表示の検証

- [#520](https://github.com/07egta/NODES/pull/520) の先端 `482aff38` を main `f70b0c2` と合わせ、Canvas とインスペクターの数値入力をネイティブで再検証。20件成功。押したままポインターを止めてもスライダーの値が変わらず、直接入力や元に戻す操作も通った。ローカル候補ツリーは `79e15e32808d2a8b9e0f07a210556ce8ebcbb376`。[正式 Check](https://github.com/07egta/NODES/actions/runs/46770169848) は確認時点で未完了、マージはしていない。
- [#31](https://github.com/07egta/NODES/issues/31) の [#518](https://github.com/07egta/NODES/pull/518) と [#524](https://github.com/07egta/NODES/pull/524) を同じ main に合わせたローカルツリー `f9c26c587b6159ea71ab0376e26627915167a848` は、現在の Canvas を使った画面テスト113件成功、失敗0、手動3件は未実行。256段を超える中継の先にある元の計算エラーまでたどるテストも成功。両ドラフトは未統合、Windows 実機では未確認。
- main `861e4ed` の [Check](https://github.com/07egta/NODES/actions/runs/46770663507) は確認時点で待機中。次は最新 main と各PRの正確な組み合わせに対する正式チェックを確認してから、保護された手順で統合する。

### 15:08 JST: スライダー修正を最新 main に合わせて再検証へ

- [#520](https://github.com/07egta/NODES/pull/520) は旧候補の [Check](https://github.com/07egta/NODES/actions/runs/46770169848) で Linux・Windows とも成功。現行 main `369a2d1f73873fd555f6a9f6abc5d5ed9384e100` と競合なしで合わせ、元の PR ブランチだけを `aa64eb74986be57e43520e7beadb476f53b6d2b1` に fast-forward。統合候補のツリーは `722b239a8a9efa8dc05155bef03581bc775e313f`。新しい組み合わせの正式チェックを待つ。main には未統合。
- [#498](https://github.com/07egta/NODES/pull/498) では、Shift クリックとキャンセルされた後続ドラッグが同じ描画フレームに入ると選択が外れる問題を再現した。候補では移動距離で後者を除外。旧候補に追加した実際の Canvas 回帰は修正前に失敗、修正後の Canvas テストは42件成功、手動2件は未実行。現行 main および #520 とのローカル合成に競合なし。追加修正は未公開。
- main の [#712](https://github.com/07egta/NODES/pull/712) は再メッシュの過大な計算を早めに拒否する。main と同じソースツリーの [Check](https://github.com/07egta/NODES/actions/runs/46785598834) は Linux・Windows とも成功。同梱 Linux CLI で 1 mm の立方体を辺長目標 0.5 mm で処理し66面を生成、100000 mm は日本語エラーを確認した。内部予算は近傍行の大きさを合算する目安で、実際の比較回数や処理時間の絶対上限ではない。main の [別途 Check](https://github.com/07egta/NODES/actions/runs/46813595222) は確認時点で Linux 成功、Windows は未確認。
- [#448](https://github.com/07egta/NODES/pull/448) の [旧候補 Check](https://github.com/07egta/NODES/actions/runs/46768353009) は両 OS 成功。同梱 Linux CLI で同距離の最近点が最初の点を選ぶことを確認したが、現行 main とは異なるため保留継続。[#610](https://github.com/07egta/NODES/pull/610) は #458 とテスト追記位置でのみ競合。両テストを残すローカル差分が現行 main に適用できたが、正式チェックは未完了。

### 15:13 JST: Shift 選択の回帰修正を既存 PR に反映

- [#498](https://github.com/07egta/NODES/pull/498) の新しい先端は `4772f32a3b08f642014b06fbd527a15732896dae`、統合候補のツリーは `4551c163312136c9719dd4196810c97540e064d5`。現行候補と同じ Canvas を使ったネイティブテストで、修正前は選択が2件から1件になる問題を再現、修正後は44件成功、失敗0、手動2件は未実行。テスト用に既存のコアをリンクし、デスクトップ全体や Windows 実機は未検証。整形チェックは成功。[正式 Check](https://github.com/07egta/NODES/actions/runs/46822881743) は実行中。
- [#520 の最新候補 Check](https://github.com/07egta/NODES/actions/runs/46822264483) も開始。両PRとも main にはまだ統合していない。

### 15:27 JST: 最近点を統合後に検証し、数値検索の修正候補を測定

- [#448](https://github.com/07egta/NODES/pull/448) は `fe47bd00dc830e4e75511c643ebcf280b898a021` に統合済み。厳密な点比較517例成功。512候補×256問い合わせを31回ずつ比較した局所測定では、通常の点で中央値 0.4282 → 0.6089 ms。アプリ全体の速度ではない。旧ベースの両 OS テスト成功と統合後の CI は別扱い。
- 数値の最近値が丸めで同距離に見える場合を直す未公開候補は、独立した厳密比較21,228例と停止テストを通過。別測定で統合版 0.402〜0.424 ms に対し候補 0.218〜0.222 ms（各31回、3セット）。点検索は変更しない。Windows・アプリ全体・正式 CI は未確認。
- [#498](https://github.com/07egta/NODES/pull/498) は初回 GitHub Check が Clippy 指摘で失敗。並行更新 `d3ce5356e7f3356a896acb6c6c5915c83c948cb9` の Canvas と検証した候補のファイル SHA が一致し、44件の画面テストと整形に成功。[再 Check](https://github.com/07egta/NODES/actions/runs/46824087041) は Clippy を通過したが、確認時点の main `44b06f16a82aaf7e6213040231aefba0f37266af` より前のベース。#498・#520 ともまだ未統合。
- 最新 main で [#485](https://github.com/07egta/NODES/pull/485) が STEP 参照のプレビュー品質別キャッシュを統合。そのテストと既存の #458 を残した [#610](https://github.com/07egta/NODES/pull/610) のローカル候補は整形済み。#610 は未公開で、CI を重ねずに順番を待つ。

### 15:34 JST: 最近値の丸め誤判定を再現する保存グラフを追加

- [#714](https://github.com/07egta/NODES/pull/714) をドラフト公開。先端 `7f61877a249becd5155800dc410a75c2473ceb09`、ベース `7c45d69a3f63a4badf0b57c79b0d18d5109a23dd`、ツリー `13e92ed2cdbd051bbbf5b58fa0964182a4b09fc3`。既存Linux CLIで保存グラフの候補 `[-1, 1]` と目標 `2^-55` が誤って添字0・値−1を返すことを確認。保存グラフから実際に得た入力に候補のRust演算を当てるテストで添字1・値+1。正式な全体評価の回帰も同梱。[Check](https://github.com/07egta/NODES/actions/runs/46825701796) は進行中。
- 点の検索を速くする別候補は保留。実際に保存して開き直した2種類のグラフから同じ入力を取り、各31回×5セットで比較。通常の点では約24%短縮したが、距離が近いケースは約15%遅くなった。#714 に含めず、両ケースを次の比較基準にする。
- [#610](https://github.com/07egta/NODES/pull/610) の #485/#458 のテストを保持する競合解消候補は、同ベースのツリー `684fdc8b450cc56609d30f8e9727f1e048207091`。変更はパーサーと既存テストの2ファイルのみ。未公開、正式 CI 未確認。

### 15:43 JST: STEP の競合を解消し、診断ショートカットを実画面テスト

- [#610](https://github.com/07egta/NODES/pull/610) の既存ドラフトを `2d49f5e3674602043f643cf5c71a2c16aea0826d` に更新。共通 STEP テストに #610 の検証を加え、配置とプレビュー品質の既存検証は残した。関連ローカル検証9件成功。[Check](https://github.com/07egta/NODES/actions/runs/46826683776) は実行中。main は別のマージで進んでおり、現行の統合可否は正式検証待ち。
- エラー件数を押して「診断 → 入力とエラー」を開く未公開候補。既存のフィルターを解除し、閉じた詳細を開いて先頭の原因を表示する。実際の診断ウィンドウを使う専用ローカルテストが1件成功。別の小さなマウス・キーボード操作テストは5件成功。デスクトップ全体と Windows 実機は未検証。
- #712 の高い接続次数を持つメッシュ向け未公開候補は、24,000面の負荷例で縮約段階 17.53 → 12.14 ms（31組）を確認。通常の立方体はほぼ同じ。4件のネイティブ同等性テストは成功。再メッシュ全体や Windows の速度ではなく、投影処理の回数制限は別課題。

### 15:58 JST: ミニマップに重なる出力メニューを修正

- [#715](https://github.com/07egta/NODES/pull/715) をドラフト公開。先端 `aab4c5a3fd72fbc82ed39a7fa26c6aecee0fbc9f`、ベース `8c25627a870495e88ac302af37403794f02264b4`。出力メニューの上にカーソルを動かすと、ミニマップに重なる部分でメニューが消えていた。開いているメニューを維持し、値のプローブを固定できるようにした。ミニマップの下に隠れた出力からは新しいメニューを開かない。実際の Canvas の局所テストは修正前1/2、修正後2/2。正式 [Check](https://github.com/07egta/NODES/actions/runs/46828778275) は実行中、未統合。
- 複数出力は、試験用の保存形式で Point の X/Y/Z を保存・再読込して同じ配線と値を得るテストが7件成功。評価時の二重処理を除いた未公開候補は、257ノード・512配線の保存グラフで同じ結果を保ち、ウォーム評価時間を約23〜28%短縮（31組×3回）。標準デスクトップで全出力ポートに対応したわけではない。

### 16:04 JST: ねじれ修正を既存 PR に反映し、形状と配線を追加検証

- [#668](https://github.com/07egta/NODES/pull/668) の既存ドラフトを `bb56ab5550fe6a98ff51b3f5d77da16f3c76a2c3` に更新。NURBSの3階導関数を解析的に評価し、滑らかでない内部ノットに差分近似をまたがせない。元PRのUV入れ替えと #616/#613 の既存検証を維持。曲線13件・曲面1件と整形チェック成功。[正式 Check](https://github.com/07egta/NODES/actions/runs/46829557608) は実行中、未統合。
- 直交メッシュBooleanの未公開候補は、保存グラフのSTLでも形状と体積を照合した。10 mm角の立方体を5 mm重ねた結果は和1500・積500・差500 mm³。2 mm角を内側から引く差は992 mm³で、外側と空洞の2境界を確認。一般B-repの性能を意味しない。
- 複数出力は、同じPointからXとZを読み、XのみYへつなぎ直して102/119→107/119。補助ノードを使う現行形式でUndo/Redo、再読込後の両値を確認した。試験用ポート形式の直接GUI編集には、永続化とUndoの配線識別がまだ必要。

### 16:14 JST: 同じ形状を返す直交メッシュ Boolean を高速化

- [#718](https://github.com/07egta/NODES/pull/718) のドラフト `ab50226651f1399cc77bfe6f645cb8dd365c5195`。軸に平行なメッシュで、従来の境界判定では確実に対象外になる面の走査を省く。大きい面を候補に編入している途中の停止検証を追加し、上限値は変えない。ローカル10/10。18パターンで頂点・面・体積が一致し、別の寸法付き4ケースは前回と同じ結果。256部品の各13組で処理時間17〜26%短縮、小入力は約1%以内。[正式Check](https://github.com/07egta/NODES/actions/runs/46830913085) は実行中。任意形状やB-repの高速化ではない。
- [#520](https://github.com/07egta/NODES/pull/520) のスライダー修正が main `e39a7b2583a1f14e751c96b746a780a4acda148a` に入った。古い組み合わせのWindows Check成功と、現行mainの検証は別。
- 遠く離れたB-repの候補は、内側の空洞を引く向きを保ち、異なる面数の4シェルを保存して開き直しても順序と符号が一致。不完全な細分化時には従来へ戻る追加対策を加え、実カーネルのローカル検証中。未公開。

### 16:24 JST: 遠く離れた B-rep の体積測定と最近値の偏りを修正

- [#720](https://github.com/07egta/NODES/pull/720) をドラフト公開。先端 `224c5ca78e0795541a311947b624e2a304b546f7`。遠くに離れた閉じたシェルを、各シェルに近い基準点で積分してから合算する。実形状の同じ細分化を使った局所検証で、体積 0.0716835943 → 0.0312500000009 mm³（真値0.03125）、負の空洞シェルも確認。実カーネルと新設の外部APIテストは型検査成功、全体実行・Windowsは未確認。[正式 Check](https://github.com/07egta/NODES/actions/runs/46832051439) 進行中。細分化の解像度ごとに面を混ぜる境界ケースは追加検証する。
- [#714](https://github.com/07egta/NODES/pull/714) の既存ドラフトを `47cb05bcf72c54bd027feb9b2b3ff82e82d3c516` に更新。左右対称の数値に限って正確な中点0を直接使い、真の同距離では先頭を保持。従来ドラフトとの同一入力比較で、左右対称の負荷例 4.94〜5.59 → 0.44〜0.48 ms、通常の入力は約0.22 msで同程度。21,228件の厳密比較、符号付き0と極端値、キャンセル制御を確認。点検索は変えていない。[正式 Check](https://github.com/07egta/NODES/actions/runs/46832202693) 進行中。
- [#498](https://github.com/07egta/NODES/pull/498) が main `16b6221f5d4fe70912318077887802ddcb6ec5ef` に統合済み。新しいmainのWindows実機結果までは示さない。

### 16:33 JST: 保存を壊す入力を防ぎ、B-rep 測定の追加検証

- [#721](https://github.com/07egta/NODES/pull/721) をドラフト公開。先端 `7a9cea791aa2a8945c56cb7e073b2cd9c06d57d9`、ベース `f1b9f3066db6f959417515cc43070953cfced44c`。Gコードの開始・終了欄で保存上限8,192バイトを超えた貼付を反映せず、以前の文章を保持する。正確に上限の文章は保存・再読込できた。実操作3件＋保存・再読込1件成功。[正式 Check](https://github.com/07egta/NODES/actions/runs/46833457740) は実行中。プリンタ動作やWindows実機は未検証。
- [#720](https://github.com/07egta/NODES/pull/720) の追加候補は、異なる分割精度から選ばれた面を使うときにも、シェル単位の法線の残差を検査する。人工の境界ケースで残差2.138%を再現し、従来の積分へ戻ることを確認。候補の本体と外部テストの型検査成功。最初の正式Checkが終わるまで先端は変えない。
- 円形の貫通穴の分解計測では、9回の中央値は全体63.92 ms、Boolean本体9.49 ms、細分化44.45 ms。以前のリンク済みカーネルを使った特定形状の測定で、現行全体やWindowsの高速化結果ではない。

### 16:43 JST: STEPの配置識別と距離許容差を現行 main で合わせる

- [#610](https://github.com/07egta/NODES/pull/610) の旧候補はLinux/Windowsの両方で成功。旧候補のWindowsは [15581265508](https://github.com/07egta/NODES/actions/runs/46826683776/artifacts/15581265508) で、現行mainではない。既存ドラフトを `165ea5614647775b8b03885657aeb425e4ce830c` に進め、`f1b9f3066db6f959417515cc43070953cfced44c` の角度・距離許容差の区別と、#610の部品配置識別を両方残した。実カーネルの型検査と配置ヘルパー8件は成功。[正式 Check](https://github.com/07egta/NODES/actions/runs/46834831231) 実行中、ドラフトのまま。
- [#720](https://github.com/07egta/NODES/pull/720) の先頭候補はLinuxの全ターゲット試験を通過。2件の公開API回帰試験も対象。包装とWindowsは未完了のため、異なる精度の面を選ぶ場合の追加修正は先端に入れず別候補として保持した。
- 正確なB-rep表示の構造化プランは、円形穴で三角形の構成と近似誤差が変わるため置き換えない。別の同一メッシュを保つキャッシュ案も、治具上の17組で実効差が認められず保留。次は変形なしに処理を区別して計測する。

### 16:55 JST: 座標出力の空枝と出力メニューを最新 main で検証へ

- [#504](https://github.com/07egta/NODES/pull/504) の既存ドラフトを `c725b9f30ccdc8178c0f0f68077a133785faa98f` に更新。点を無効にして入力側の枝が0個になったとき、X/Y/Z出力は架空の空枝を作らない。既存の保存テストと旧2件を残し、実際の無効→保存・再読込→再有効ケースを追加。局所ネイティブ3/3。[正式 Check](https://github.com/07egta/NODES/actions/runs/46836626944) は現行ベース `f1b9f3066db6f959417515cc43070953cfced44c` で実行中、未統合。
- [#715](https://github.com/07egta/NODES/pull/715) の旧候補はLinux/Windowsの正式Check・配布物とも成功。最新の選択操作修正を含むmainに合わせ `aefd6f55060b151903996b8a61d0db4bf25c901c` へ更新。[新候補 Check](https://github.com/07egta/NODES/actions/runs/46836529778) は実行中。旧ZIPは新候補の結果ではない。
- B-rep表示の内訳測定では、特定のドリル穴治具で交差曲線6本の評価67.03 ms、共有辺の準備全体67.36 ms。UVや三角形分割より優先して調べる。計測は1治具であり、実アプリやWindowsの高速化結果ではない。

### 17:02 JST: 直交 Boolean の現行確認と、正確表示の独立した高速化実験

- [#718](https://github.com/07egta/NODES/pull/718) の旧候補で Linux と Windows の正式 Check とパッケージ検証が成功。旧 Windows ZIP は [15582402495](https://github.com/07egta/NODES/actions/runs/46830913085/artifacts/15582402495)。メッシュ処理本体を変えず現行 main `f1b9f3066db6f959417515cc43070953cfced44c` に合わせ、既存ドラフトを `9145efc12e0874ca6f654f7409fe21c8caa6d566` へ更新。[新候補 Check](https://github.com/07egta/NODES/actions/runs/46837560581) 実行中、未統合。
- 別のB-rep表示の局所実験では、交差曲線の固定サンプルの再計算を避けた。用意済みの9面の穴あけ治具で9組、生成時間中央値90.24→12.47 ms。頂点・接続順・法線・UV・辺座標がビット一致。4スレッドでキャッシュ1表上限、0、通常上限を別に検証し、従来処理へ戻る場合も一致。未公開のベンダー実験で、8面のアプリ内保存グラフ・書き出し・Windowsは未確認。
- [#720](https://github.com/07egta/NODES/pull/720) の現在のLinuxログでは空洞の差引きと遠隔シェルの両公開API試験名を合格として確認した。Windowsの正式テストは実行中なので、追加候補への切替は保留。

### 17:14 JST: NURBS の保存グラフ検証、ポイント出力のキーボード操作

- [#668](https://github.com/07egta/NODES/pull/668) の旧候補は Linux・Windows の Check が成功。正確な旧 Linux 配布物 `e097407799367d45a7e75d70ebd816e59d228345` を使って保存グラフを検証。非滑らかな節点の両側でねじれは0、節点そのものは理由を表示して拒否。非対称な NURBS パネルで UV を入れ替えた3点の座標差は最大 `1.78e-15`。8変更ファイルは同じまま、現行 main に合わせて既存ドラフトを `705180c9bf3386823c859dd817901ae3b091c65d` に更新。[最新ベースの Check](https://github.com/07egta/NODES/actions/runs/46839095544) は実行中、未統合。
- 先の9面治具向け表示キャッシュを、実際の8面の保存プロジェクトで検証。元と同じプレビュー・STLだがキャッシュ対象の辺は0本で、このプロジェクトを高速化しないため採用しない。Boolean 本体と表示変換を別々に測定中。
- Point出力メニューの私的候補で、Tab がノード検索ではなくメニュー内を移動するよう修正。日本語メニューの実操作再生で、Tab→Enter が X ノードを1個作成し、Escape は編集せず閉じることを確認（修正前0/1、修正後1/1）。画面内への配置は別の7件で確認。Windows実機・公開・統合はまだ。

### 17:25 JST: 最新 main の Windows 試用版と B-rep 体積修正

- 最新 main `f1b9f3066db6f959417515cc43070953cfced44c` の正式 [Windows ZIP](https://github.com/07egta/NODES/actions/runs/46833231155/artifacts/15584770963) を入手し、SHA-256・展開検査・コミット・x64 の両実行ファイルを確認。Windows 全ターゲット 1,640成功、失敗0、23除外。Windows CI が展開後のCLIも実行。現物ZIP収録の「ねじれの花器・診断」は同じコミットの Linux 配布CLIで半径32→36、角110→120へ編集し、別名保存・再読込・評価・STL書き出しを確認。4,800三角形、開いた辺なし、元ファイル未変更。Windows実機GUI・造形は別途。
- [#720](https://github.com/07egta/NODES/pull/720) は旧候補のLinux/Windows実行・配布検証が成功。選択面が異なる細かさで混在しても、閉じた各殻の計算が不安定になる場合は従来法に戻すよう補強した。実際の別レベル面の回帰、空洞の符号、1%前後の局所判定を検証し、既存ドラフトを `03bc4ded2eb7c81780e0785acbad407b9e612f14` へ更新。[現行 Check](https://github.com/07egta/NODES/actions/runs/46840771625) は実行中で未統合。
- 接線と断面軸の別候補をLinuxで検証。37ノードの実ファイルを保存・再読込して、曲線を反転した場合を含めて接線と両軸を解析値と比較。既存の依存ライブラリを再利用した検証で、公式 CI・Windows ではない。 #668 への重複変更はせず、別の候補として保留。

### 17:35 JST: 最近傍の現行確認、曲線長の防御、座標出力の保存試作

- [#714](https://github.com/07egta/NODES/pull/714) は旧候補の両OS Checkと配布検証が成功。公式の旧Linux候補と現行mainのCLIで保存グラフを比較。微小な正の入力で、現行の誤答（番号0、値−1）から正答（番号1、値+1）になり、入力0の真の同距離では先頭を保持。3ファイルの内容を変えず、現行 main に合わせて既存ドラフト `a4a62e41019c666312b9522eae1634130992fa9f` を検証中。[現行 Check](https://github.com/07egta/NODES/actions/runs/46842103920)、未統合。
- 現行配布CLIの保存グラフで、重みが極端なNURBSの120 mmの線が20 mmになり、前向き10 mm点も誤る問題を再現。端点間距離を下回る推定長を日本語エラーにする候補を検証（13件成功）。通常の重み、閉曲線、反転・トリム、遠い位置の丸め誤差も検証した。正しい弧長を求める追加対策、正式CI・公開は未完了。
- Point の X/Y/Z を別々に接続する試作で、明示的な別形式への保存・再読込、再接続と元の状態の保持を8件で確認。元のファイルはバイト不変。古い版で新形式を開けないことも確認しており、自動移行はしない。GUIへの組み込みや公開はまだ。

### 18:07 JST: STEP 参照名を main に統合

- [#610](https://github.com/07egta/NODES/pull/610) が既存の自動マージで `091646ae017901bba3160ec328e38382691bdf66` として統合。部品名が空なら STEP の参照記号を使い、明記された名前・配置・形状はそのまま。マージ前の正確なテストツリーと一致。[Check](https://github.com/07egta/NODES/actions/runs/46834831231) はLinux 1,654成功、Windows 1,642成功、両方とも失敗0。
- その後 [#499](https://github.com/07egta/NODES/pull/499)、[#502](https://github.com/07egta/NODES/pull/502)、[#518](https://github.com/07egta/NODES/pull/518) の無線リンク保存・エラー表示と、[#538](https://github.com/07egta/NODES/pull/538) の同フレーム入力を含める保存修正も統合。新しい main と一致するWindows配布物は未確認。
- [#721](https://github.com/07egta/NODES/pull/721) の旧ベースLinux候補を実際に起動し、日本語の文章欄まで確認。長文貼り付け後の警告はまだ実画面で証明できていないため、ドラフトのまま。

### 18:23 JST: NURBS と直交メッシュ Boolean を最新 main で再検証

- [#668](https://github.com/07egta/NODES/pull/668) の旧ベースの Linux・Windows Check は成功。最新 main に併合し、追加された MeshSupportColumns と精密曲面の保存・UV処理を残したまま、既存ドラフトを `10704d16602efb4c8baf16f924fd5149c1944eb6` へ更新。局所ネイティブ曲線13/13・曲面3/3。UV入れ替えの接線・法線と精密曲面データの保存形式の往復を検証。[現行 Check](https://github.com/07egta/NODES/actions/runs/46850310421) 実行中、未統合。
- [#718](https://github.com/07egta/NODES/pull/718) の変更対象は直交メッシュBooleanのみ。旧ベース両OS成功後、処理の1ファイルは変えずに最新mainに合わせ `e94c9a33b1d2b8cab0856a8d396222f0a8efd601` に更新。[現行 Check](https://github.com/07egta/NODES/actions/runs/46848663409) 実行中。一般B-repの高速化としては扱わない。

### 18:52 JST: UV の実ファイルと、点・最近傍・体積の再検証

- [#668 の正確なLinux候補](https://github.com/07egta/NODES/actions/runs/46850310421/artifacts/15589547951) で、117ノードの実ファイルを保存・再読込。3寸法スケールの位置・接線・法線の解析値計108件が通り、再読込の出力は完全一致。Windowsの候補テストは実行中、未統合。
- [#720](https://github.com/07egta/NODES/pull/720) は体積・重心計算本体を変えず、既存の回帰ファイルへ2ケースを移し、現行 main の Check 46851981646 で検証中。[#504](https://github.com/07egta/NODES/pull/504) の既存候補を現行 main に合わせて再検証中。両版の配布CLIで、点無効時に X/Y/Z が架空の空枝を返さなくなり、有効時の 2/7/19 は変わらないことを確認した。いずれも未統合。
- [#714](https://github.com/07egta/NODES/pull/714) は、新しいリスト操作を残す形で現行mainに合わせた。旧候補と現行mainの保存ファイルで、最近傍の丸め同値の問題が現行には残り、旧候補で直ることを再確認。最新候補の正式検証はこれから。

### 19:13 JST: 直交メッシュ Boolean を統合、ミニマップ上のメニューを実画面で確認

- [#718](https://github.com/07egta/NODES/pull/718) は通常の自動マージで `cc11849954b08862ee21913230a731e8c288205a`。マージのツリー・親が両OS成功の候補と一致。ハッシュ確認済みの実Linux配布CLIを交互に20組比較し、軸に平行な256個の箱を使う和演算ノードの中央値は11.52→9.85 ms（組ごとの中央値で14.26%短縮）。4例でSTLはバイト一致、空の積は正常な空のまま。1箱の時間は改善せず、一般 B-rep や Windows の測定ではない。
- [#715](https://github.com/07egta/NODES/pull/715) は旧公式Linux版の実マウス操作で、メニューが地図上に重なっても値17.2500を固定でき、地図に隠れた出力からは開かないことを確認。[重なったメニュー](https://github.com/07egta/NODES/blob/e538170eac5b45ed41fbf2927c0650107f6f7858/docs/qa/2026-12-02-715-overlap-linux.jpg) · [固定結果](https://github.com/07egta/NODES/blob/e538170eac5b45ed41fbf2927c0650107f6f7858/docs/qa/2026-12-02-715-pinned-linux.jpg)。現行mainとのCanvas末尾テスト登録の競合のみを整理し、新候補の正式検証待ち。画像は新候補やWindows実機の証拠ではない。

### 19:24 JST: 複数出力の空枝と精密曲面の非対称ノットを確認

- [#504 の Linux 候補](https://github.com/07egta/NODES/actions/runs/46853690638/artifacts/15592666128) `028427e24b8947a6d39d750c8735d64cf3eb0d8e` を、修正前の配布 CLI と実際の保存ファイルで比較。無効な Point の X/Y/Z に架空の空枝が各1本出ていたが0本になり、意図した空枝はパス `{8;2}` のまま残る。通常の座標出力と、値がある枝と空枝を混ぜた場合も確認。保存・再読込済み。
- [#668 の Linux 候補](https://github.com/07egta/NODES/actions/runs/46850310421/artifacts/15589547951) `e94ebe1021b4f5ee4e6d6ab17fa7350a0f2cbda8` で、Uに1つ、Vに2つのノットを入れた曲面を、転置後に軸を逆にして同じ位置にノットを入れた曲面と比較。3寸法スケールで端点とノット周辺の位置・接線・法線360項目が解析解と許容誤差内で一致し、保存・再読込で同じ出力を得た。閉曲面や一般のトリム、Windows実機は別検証。
- 両PRとも未統合で、検証した候補は `dc9c67745b2ba287cf67e5462689315705868c01` ベース。Windows CIを完走させてから、直交 Boolean 修正後の main との組み合わせを検証する。現行mainベースの [#715](https://github.com/07egta/NODES/pull/715) は [Check](https://github.com/07egta/NODES/actions/runs/46859024988) 待ち。

### 19:37 JST: 離れて配置した B-rep の体積と重心

- [#720 の公式 Linux 候補](https://github.com/07egta/NODES/actions/runs/46851981646/artifacts/15590538402) `cdb39d9438362b6ab5cd79d53e980e4f6d435f00` を、修正前の Linux 配布 CLI と比較。傾きと高さの異なる2つの小さい閉立体を各軸で原点から ±32,768 mm に置くと、和の解析体積は0.046875 mm³。修正前は0.04576127324 mm³・重心誤差573.57 mm、修正候補は0.046875000000405 mm³・重心誤差0.000000098 mm。どちらも閉じた12面、保存と再読込後も各版の評価結果は同じだった。この具体例の精度であり、高速化ではない。
- 旧候補の Linux・Windows は質量回帰11件ずつ成功。直交 Boolean 修正後の main へ既存ドラフトを更新（`2cc6db782a6ee6b4bdf2a76e28375c4fa5c1a7ea`、[新 Check](https://github.com/07egta/NODES/actions/runs/46862025399)）。±65,536 mm の別ケースでは両版の表示メッシュの体積判定が和を拒否。同じ原因を再現する局所修正を検証中で、main 未統合。
- [#668](https://github.com/07egta/NODES/pull/668) に旧公式 Linux 候補の実画面を添付。日本語の棚から U/V の入れ替えを追加し、配線・保存後に再読込。現行候補と Windows 実機は別の確認。

### 19:56 JST: 複数出力の配線変更と再計算

- [#504](https://github.com/07egta/NODES/pull/504) の前候補は [Linux・Windows 両方成功](https://github.com/07egta/NODES/actions/runs/46853690638)。Linux配布CLIで、2つの枝を持つ Axis 入力がある場合も、無効な Point による架空の枝は2→0本。独立した Y の値13、未接続・ゼロ除算の診断は維持。既存ドラフトを現行 main に合わせ、候補 `a05acfeb7b95062f54442671c3231149ab2a7991` の [新 Check](https://github.com/07egta/NODES/actions/runs/46865310910) を開始。main未統合。
- 別の複数出力の試作では、ある軸を外しても他の軸の内部識別子を動かさない。128本のY側がある同一保存グラフの切替で全出力の値を照合し、再計算257→1件。Linuxの単一コア固定・9組の交互測定の中央値は2.259→1.395 ms/評価。既存の凍結ノード配線互換と組み合わせた局所テスト9/9。未公開の試作で、GUI全体・Windows・一般のモデルの速度ではない。

### 20:03 JST: 直交メッシュ Boolean 改善入りの Windows 試用版

- [現行 main `cc11849954b08862ee21913230a731e8c288205a` の Windows x64 ZIP](https://github.com/07egta/NODES/actions/runs/46857117781/artifacts/15596576359) を実物で確認。Windows CI 1,717件成功、失敗0、無視23。公開値とZIPのSHA-256が一致し、内部1,017件のCRC、ビルド情報、2本の実行ファイルのx64形式を照合した。直交メッシュBooleanの改善入り。Windows実機の対話操作は未検証。

### 20:17 JST: ミニマップ上でも出力メニューを操作できる修正を統合

- [#715](https://github.com/07egta/NODES/pull/715) が通常の自動マージで [`23c775fd6993d68af7fdb7af6054f7a0e8467e61`](https://github.com/07egta/NODES/commit/23c775fd6993d68af7fdb7af6054f7a0e8467e61) に入った。マージの親とツリーが [Linux・Windows成功の候補](https://github.com/07egta/NODES/actions/runs/46859024988) と一致。[Linuxの実画面](https://github.com/07egta/NODES/blob/23c775fd6993d68af7fdb7af6054f7a0e8467e61/docs/qa/2026-12-02-715-pinned-linux.jpg)は旧公式候補で同じ操作処理を確認したもの。20:03 JSTに案内したWindows ZIPはこのマージ前。
- [#668](https://github.com/07egta/NODES/pull/668) は前候補 `791e67b` の両OSが成功。今回のmainのGUI3ファイルだけを取り込み、NURBS側8ファイルは変更なし。候補 `99bc91abd567f26d17727029e00a6d53e5326258` の [新しいCheck](https://github.com/07egta/NODES/actions/runs/46869771370) は別に検証中。まだ未統合。

### 20:27 JST: B-repの再検証とSTLの座標診断

- [#720](https://github.com/07egta/NODES/pull/720) の前候補 `0e827c5` は [Linux・Windows成功](https://github.com/07egta/NODES/actions/runs/46862025399)。最新mainの画面修正を取り込み、B-repの変更2ファイルはそのまま。候補 `a9c269bfa87f4dacd81bfa548443f2a00b86191a` の [新Check](https://github.com/07egta/NODES/actions/runs/46871344630) は別に検証中、未統合。
- STLの検証用試作では、ファイルに実際に書く頂点の範囲・XYZ各軸の最大丸め量を追加で測定。従来の書き出しデータと報告は変えず、原点付近・遠方・精度不足での保存拒否・一時ファイル作成後の失敗を含む局所テスト3件が成功。未公開で、造形の保証や新しい保存制限ではない。

### 20:46 JST: ねじれの正規化ノットを検証

- [#668 現行 Linux 候補](https://github.com/07egta/NODES/actions/runs/46869771370/artifacts/15598866499) で曲面360項目とねじれ40項目を解析式と照合し、保存・再読込でも出力が同じことを確認。有理曲線は次数4の非一定重みを使い、拡大・遠方移動・逆向きも確認した。
- 別の実ファイルで、正規化の往復が内部ノットの手前・先に丸められ、本来未定義の点で片側の値が出ることを再現。局所修正は15件成功。区別できないノットを拒否し、トリム端は内側を使う。未公開で、現行のWindows CI完走後に修正候補の実アプリを別に検証する。未統合。

### 20:56 JST: 複数出力の空枝修正を最新mainで再検証

- [#504](https://github.com/07egta/NODES/pull/504) の前候補 `a05acfe` は [Linux・Windows 成功](https://github.com/07egta/NODES/actions/runs/46865310910)。最新mainの画面修正を取り込み、評価器と保存回帰の2ファイルはそのまま。現行候補 `5475a281b97c78bba2ac163124a392aa1501276b` の [新Check](https://github.com/07egta/NODES/actions/runs/46876104818) は別に検証中。未統合。

### 21:07 JST: 短いNURBS区間と離れたB-repの検証

- [#668](https://github.com/07egta/NODES/pull/668): 正規化位置の修正だけでは、正しく挿入したノットでも短い区間の丸めで解析的ねじれを拒否する例が残った。単一内部ノットの等重み三次に限り、ノットの再挿入が制御点をビット単位で再現する場合だけ、元の曲線の導関数で判定する修正を用意。独立したRustテスト17件成功。6つのノット区間で正逆3,060点を解析式と比較し、微小な折れの510例はすべて拒否。修正済み配布物とホストCIは未検証。
- [#720 現行Linux候補](https://github.com/07egta/NODES/actions/runs/46871344630/artifacts/15600371117) `a9c269bfa87f4dacd81bfa548443f2a00b86191a` と main `23c775fd6993d68af7fdb7af6054f7a0e8467e61` の同一4グラフを評価。65,536 mm離れた2殻のネイティブ重心誤差が 0.000559 mm から 0.0000000512 mm に低下。連結形状の計測値は変更なし、全4件のSTLは候補とmainで同一。各16対のLinux計測でBoolean速度の明確な改善は未確認。Windows確認待ち、未統合。
- [#504](https://github.com/07egta/NODES/pull/504) 後の [#470](https://github.com/07egta/NODES/pull/470) を読み取り検証。合成で同じテストが重複せず、現行候補の保存テスト前半も保持された。#504の統合後に実際のmainで再確認する。

### 21:19 JST: 現行 Windows 配布物と SolidCraft Form の移植

- main `23c775fd6993d68af7fdb7af6054f7a0e8467e61` の [Windows x64 ZIP](https://github.com/07egta/NODES/actions/runs/46869555856/artifacts/15602617485) を検証。Windows 1,719件・Linux 1,723件成功、両方失敗0件。Windows ZIPのチェックサムと1,019ファイルの一覧を照合。Windows実機GUIは未検証で、下記のForm機能はこのZIPに未収録。
- SolidCraft `ca720fa791dbd50fbadcda6916574ae11872b529` の [Forms辺ループ実装](https://github.com/tangency-labs/solidcraft/blob/ca720fa791dbd50fbadcda6916574ae11872b529/crates/ui-egui/src/forms_prototype/selection.rs#L110-L148) をMITの条件でNODESの既存ケージ編集に移植。形や保存形式は変更せず、選んだ辺から曖昧な分岐までを選択。ライセンス原本・出典を保存。局所テスト4件成功、78辺の選択結果が元実装と一致。本体確認中、未統合。
- [#668](https://github.com/07egta/NODES/pull/668) 現行候補 `2bb9c5316dacc6bad4b83779e224a13394ca0c79` を同じドラフトへ保存。独立レビューで、直線をノット挿入した場合に微小な丸め誤差で有限のねじれを返す例が見つかった。曲率を判定できない場合に拒否する別修正は独立局所18件成功。現行候補自体は未解決のため、統合しない。

### 21:36 JST: SolidCraftの実行比較とケージ選択

- [#726](https://github.com/07egta/NODES/pull/726) にFormsの実コードを取り込んだ辺ループ選択を保存。head `f22d468812723041f12019934a7a892afaef2c0e`、[必須Check](https://github.com/07egta/NODES/actions/runs/46881225982) は確認中。Linux実行本体とWindowsは未検証のためドラフト。エラー時の無効理由、狭幅、マウスとInspector内のTab/Enterは独立egui試験4件に成功。上流形状変更後に古い選択番号が別の辺を指す事例も確認し、別の局所修正を試験中。
- [SolidCraft現行CIビルド](https://github.com/tangency-labs/solidcraft/actions/runs/46872933609) `ca720fa791dbd50fbadcda6916574ae11872b529` で円筒の貫通・側面・接触・微小隙間を実際に評価。4条件とも閉じた1殻で、解析体積との誤差は 8e−13 mm³ 未満。NODESの同一寸法は閉じた形を保ち、全体体積の誤差は最大約0.089 mm³。現行NODESの測定は細分したメッシュに基づく。この比較は測定精度、速度や既定カーネルの交換可否は判断しない。

### 21:46 JST: 同一Linuxでの円筒カット計測

- NODES候補 `a9c269bfa87f4dacd81bfa548443f2a00b86191a` の `diagnose` と SolidCraft現行 `ca720fa791dbd50fbadcda6916574ae11872b529` の `run --results --timings` を、同じLinux・4 CPUアフィニティで交互に10回ずつ実行。コマンド全体（中央値）の NODES／SolidCraft は貫通穴 288.90／75.39 ms、側面カット 213.22／75.51 ms、接触 163.23／66.73 ms、微小隙間 169.08／46.32 ms。1 CPUでも同じ4形状で傾向を確認。両者の検証・表示メッシュ・出力の実装は異なるため、カーネル単体速度やWindowsの改善率ではない。
- [#668 Linux配布候補](https://github.com/07egta/NODES/actions/runs/46878583937/artifacts/15602318999) で正規化ノット2か所の拒否を確認。同じCLIで平面変曲点の約 −2,048 mm⁻¹ という誤値も順逆とも再現したため、後続の曲率分解能修正が検証できるまでドラフトを維持。

### 21:57 JST: 曲面の接触検証とmain追従

- [#720](https://github.com/07egta/NODES/pull/720) が通常の自動統合で main `077a6e761316828d0bc479b8b4400d91f6ab311d` に入った。実コミットの親順・ツリーは両OS成功候補と一致。新しいmain本体は [Check 46883897366](https://github.com/07egta/NODES/actions/runs/46883897366) で別に確認中。
- [#504](https://github.com/07egta/NODES/pull/504) の旧候補はWindows 1,722件・Linux 1,726件成功。新mainと合成した現行ドラフト候補 `ac2210b598458a77566a936ed3b98bd3d6fcd3bc` は [Check 46885600652](https://github.com/07egta/NODES/actions/runs/46885600652) 実行中。評価器と保存テストの差分は変更していない。
- 半径9 mmの球からトーラスの空洞を切る試験で、0.00098 mmの壁が残る例はNODESとSolidCraftの双方で閉じた2殻になった。正確な点接触例ではNODES現行候補は35秒以内に結果を返さず、SolidCraftは閉じた結果を返したが、STEPを独立に検査すると内外境界が頂点を1つ共有していた。このため、体積や一般的な閉鎖判定だけでカーネル変換を自動採用しない。

### 22:07 JST: 実NODES箱のSolidCore形式変換を検証

- 現行main `077a6e7` の実カーネルから10 mm角の閉じた箱の形状を抽出し、固定した [solidcore-record](https://github.com/tangency-labs/solidcore/tree/b921c02a7735c8aeb68e5339fa3b355170574601/crates/solidcore-record) でv5へ変換。局所Rust検証4件成功。入出力の形状は、[実SolidCraft CIビルド](https://github.com/tangency-labs/solidcraft/actions/runs/46872933609) が別に作った箱と頂点8・辺12・面ループ6・外向き方向が一致。境界の世界座標120点を双方で検査。両アプリが別々に作った箱の体積は1,000 mm³、表面積600 mm²。変換した箱をSolidCore本体で再構築した結果ではない。一般曲面、穴、製品への反映は未確認。
- 質量特性の再計算を減らす局所候補を、実 `077a6e7` カーネルの箱と平行移動した円柱で試験。同じ6読取りで測定呼出し6→1、体積・面積・重心の値はビット一致。取消時に結果を保存しないことも確認。アプリ全体またはBooleanの速度改善ではなく、未統合。

### 22:18 JST: 実NODES円柱をSolidCoreで読込み・測定

- 固定した [SolidCore Linux CI](https://github.com/tangency-labs/solidcore/actions/runs/46873055434) の公開検証ツールで、実NODESから変換した10 mm箱と、半径5 mm・高さ10 mmの円柱を、通常の検査付き入力（`trusted=false`）で復元。体積はそれぞれ1,000／785.3981633974 mm³。円柱は1体・4面・6辺・4頂点、再出力・再読込み後のLevel 2検査も成功。壊れた辺参照と、円柱の非正の有理重みは拒否された。この検証ツールでは体積のみ。任意の曲面、面積・速度、製品への組み込みは未確認。
- [#504 現行Linux候補](https://github.com/07egta/NODES/actions/runs/46885600652/artifacts/15607367352) では、表示の有無に加え、実ノードで枝パスの番号も確認。無効時に架空の `{0}` を生成せず、意図的な空枝 `{8;2}` と混合枝 `{2;3}`・`{5}` を保持。無効化・再有効化の各保存ファイルを別プロセスで開き、24個の出力内容が一致。最新Windows確認待ち。

### 22:28 JST: 現行Windows配布物と空洞付き形状の検証

- `077a6e7` の [Windows x64版](https://github.com/07egta/NODES/actions/runs/46883897366/artifacts/15607514645) は1,721件成功・失敗0件、アーカイブのCRC・1,019ファイルのハッシュ・ビルド番号を照合。#720入り。Windows実機GUI、SolidCoreの製品統合はこの配布物では未確認／未実施。
- 実NODESの別々の箱を合わせた2殻（隙間2 mm）、および10 mm箱から4 mm箱を切り抜いた2殻（最小壁厚3 mm）を、[固定SolidCore検証ツール](https://github.com/tangency-labs/solidcore/actions/runs/46873055434) へ `trusted=false` で入力。体積は2,000／936 mm³、再出力・再読込みのLevel 2検査も成功。空洞の領域参照を欠く入力は拒否。対象形状限定で、接触や任意の入れ子は対象外。
- [#668](https://github.com/07egta/NODES/pull/668) と [#726](https://github.com/07egta/NODES/pull/726) を検証済みの現行mainへ前進更新。新候補はそれぞれ `89f8af3…` と `6cc3e11…`。既知ガードを含むが、両OSの新CI待ちのドラフト。

### 22:30 回の検証（12/2 JST）

- **Boolean:** main `077a6e7` を基準に、明確に離れた箱の差・積だけを境界から早期判定する修正候補を作成。差は元の立体と履歴を保持し、積は空。接触・極小ギャップ・重なり・曲面・和は従来経路。実カーネルの 24 結果で体積・面積・構造・履歴が旧版と一致し、回帰テスト 2/2。交互実行の後半 3 回では、Linux 非最適化カーネルの差の中央値が 12.2–13.4 ms から 0.149–0.167 ms。アプリ配布版や曲面の高速化を示す数値ではない。差分 SHA-256 `14766079ef0ddec3f642d51643e94bf1d6c61b9d4cec031185282474fa429a87`。まだ main 未反映。
- **NURBS:** 正しい端点が 100 mm と −20 mm の重み付き直線を、現行 CLI が 20.000000012 mm と報告する問題を再現。修正候補は端点間の距離すら満たさない弧長結果を拒否し、誤った逆引き結果を返さない。局所 13/13、通常例 1,800 件は旧版と同じ。正しい長さを再計算する修正ではなく、全曲線の保証でもない。差分 SHA-256 `001c5a5396da8d4736592c5e5f6a68d4df9d12ab89aa7b699338dc3ea16991e7`。まだ main 未反映。
- **SolidCraft / SolidCore:** [#726](https://github.com/07egta/NODES/pull/726) の実際の Forms コード流用版 `6cc3e11` は、修正後と同一ソースの egui 回帰 19/19。配布版 Windows GUI は未確認。別の Rust 試作で、箱と密閉空洞付き箱だけを対象に SolidCore へ渡す曲面上の境界データを照合し、上流構造検査を通過する逆順の境界データを拒否（5/5）。円筒側面も、4 本の有理半円は全区間で一致し、2 本の軸方向の継ぎ目はモデル上 2×10⁻¹⁵ mm 未満と証明。SolidCore の配布版切り替えは未実施。
- **統合:** [#504](https://github.com/07egta/NODES/pull/504) の現在候補 `ac2210b5` は Linux 1,728 件通過、Windows の Test all targets 成功・配布用ビルド中。 [#668](https://github.com/07egta/NODES/pull/668) と #726 の現在候補は Linux テスト中。次は全 CI と対象配布物を確認してから、通常の手順で統合する。

### 22:40 回の検証（12/2 JST）

- **曲線:** [#668 の現行公式 Linux 版 `89f8af3e`](https://github.com/07egta/NODES/actions/runs/46890574002/artifacts/15609892601) で3作品を再実行。旧候補で誤った −2,048 mm⁻¹ を出した平面変曲点は順逆とも拒否、対照は順逆とも 0.499999966 mm⁻¹。保存して再読込した出力は完全一致。正規化ノットの拒否も期待どおり。Windows CI 待ち、まだマージなし。
- **Boolean:** 箱の履歴ラベルだけではなく、現物の6平面と各直線辺が正確に一致するときだけ近道を使うよう候補を絞った。2 mm 離れた箱の差は、同じ最適化設定・同じ CPU の Linux カーネル単体で中央値 10.89–11.34 ms → 0.0276–0.0309 ms（4対、各20測定）。24件の形状照合では、体積・面積・正確な境界レコード・辺と面の履歴まで一致。局所テスト 2/2。Windows アプリ全体や接触・曲面の高速化を示すものではなく、main 未反映。

### 22:50 回の検証（12/2 JST）

- **複数出力:** [#504](https://github.com/07egta/NODES/pull/504) の現行候補 `ac2210b5` は [公式 CI](https://github.com/07egta/NODES/actions/runs/46885600652) で Linux 1,728件・Windows 1,724件成功、失敗0件。[候補の Windows ZIP](https://github.com/07egta/NODES/actions/runs/46885600652/artifacts/15611283159) の CRC、全1,019 ファイルの SHA と同梱コミットを照合。架空の空枝だけを消し、意図的な空枝と、保存・再読込した実データは維持。ドラフトを解除したが、[通常の統合処理](https://github.com/07egta/NODES/actions/runs/46895948923) は一度保留した。main への直接書き込みや保護の変更は行っていない。
- **既存モデル:** #470 の後続検証用に、従来形式で固定済みノードにつながったままの配線を含む作品を追加。現行候補の本物の CLI で、上流値を変えて保存・再読込しても固定値77と下流結果87を維持。固定先への新規配線は拒否し、保存先を上書きしなかった。これは従来形式の実証で、#470 の試験的な複数出力API自体の配布版検証ではない。

### 23:00 回の検証（12/2 JST）

- **SolidCore 実流用の試作:** NODES が実際に生成した箱を、外部コマンドや中間 JSON を必要としない Rust の変換で SolidCore の型へ橋渡し。変換の局所テスト 14/14。別途、公式カーネル検証器で安全側のインポートを実行し、平行移動した箱・大きく離れた座標の小箱・薄板で期待体積と再読込を確認。さらに、変換した箱2つを SolidCore で実際に差・積・和にかけ、体積はそれぞれ 288・288・864 mm³（許容差 10⁻⁸ mm³）、再読込後も妥当。対象は確認済みの軸平行な箱だけ。検証器での結果で、まだ NODES の配布版・既定カーネルには組み込んでいない。
- **統合:** [#504](https://github.com/07egta/NODES/pull/504) に正確な Windows 候補の検証記録を追記。Ready かつ現在の競合なしを確認したが、通常の統合処理は実行時点の判定で再度保留。[処理記録](https://github.com/07egta/NODES/actions/runs/46897777408)。チェックの手動再実行や保護の変更はせず、次の通常処理を待つ。

### 23:10 回の検証（12/2 JST）

- **SolidCore から NODES に戻す検証:** 前回の実際の差・積の出力を SolidCore のネイティブ形式で取得。両方で、外向きの6面、12本の辺、面上で境界を表す24本の曲線を照合した。認定した形だけ既存 NODES カーネルで再構築し、現行の Boolean と12本の辺の座標、体積288 mm³・表面積312 mm²が一致。既存カーネルの形式で保存・再読込しても一致。面ID、履歴、表示属性を引き継ぐ機能ではなく、配布版未反映。和の形状と体積は確認済みだが、伸びた辺の区間が既存の面上曲線の記録範囲を外れるため、今回の厳格な戻し判定からは除外した。
- **Forms 操作:** [#726](https://github.com/07egta/NODES/pull/726) の同じコードで、辺ループの選択・解除ではグラフを書き換えず、実際にドラッグして離したときだけ移動を1回反映することを確認（局所 22/22）。日本語の練習作品は公式 Linux CLI で別名保存・再読込して、名前・注釈・配線・形状を含む全データが一致。デスクトップ実機操作は未確認。Windows はテスト後の配布用ビルド中。

### 23:20 回の検証（12/2 JST）

- **マージ:** [#504](https://github.com/07egta/NODES/pull/504) は既存の自動マージで [main `8bb61fd`](https://github.com/07egta/NODES/commit/8bb61fd27bb98a3790482874e0c573ff74754b08) に統合。親順とファイルツリーが検証候補と一致。[main の新 Check](https://github.com/07egta/NODES/actions/runs/46901793420) は実行中。[#470](https://github.com/07egta/NODES/pull/470) は実際の main を取り込んで競合を解消し、現行候補で再検証へ。既存形式の固定配線と、保存済みの空枝の検証は両方残している。
- **Forms:** [#726 旧候補 `6cc3e11`](https://github.com/07egta/NODES/actions/runs/46891364547) は Windows 1,728件・Linux 1,732件成功、失敗0件。Windows ZIP 全1,020ファイルのハッシュを検証済み。最新mainを取り込み、新候補はドラフトのまま再検証する。新mainの配布物やWindows GUI動作の確認ではない。
- **SolidCore:** 和の結果で別々だった「直線の解析パラメーター」と「保存された境界曲線のパラメーター」を、上流ソースどおりに変換して照合。箱の和も、旧NODES側へ形だけ戻して現行の演算結果と12本の辺の位置・体積864 mm³・面積552 mm²が一致し、保存・再読込も一致。別の公式V5出力で24本の面上境界を確認。対象は今回の軸平行な箱のみ。ID・履歴・表示属性を引き継ぐ機能ではなく、既定カーネルも未変更。別途、差・積だけの読取専用の比較試作は12/12。

### 23:30 回の検証（12/2 JST）

- **曲線:** [#668 旧候補 `89f8af3e`](https://github.com/07egta/NODES/actions/runs/46890574002) は Windows 1,732件成功・失敗0件。Windows候補ZIPの全1,019ファイルのハッシュを照合。旧mainの検証終了後、[#504 後のmainを取り込んだ新候補](https://github.com/07egta/NODES/actions/runs/46903924335) を作成した。空枝の修正と曲面処理の追加が両方残っている。まだドラフトで、最新候補の確認を待つ。
- **SolidCore変換コスト:** 箱2つの型変換・境界データ検証は、Linuxの独立カーネル試験で中央値0.155〜0.161 ms（3試行、各128測定）。一方、同じ箱の旧カーネル体積・面積を毎回二重に測ると3.15〜3.37 ms。これは変換と検証の各工程の測定で、SolidCoreのBoolean実行やアプリ全体の速度比較ではない。中断・古い状態の結果を書き込まない読取専用の比較試作は17/17。既定のボディや保存ファイルは変更していない。

### 23:40 回の検証（12/2 JST）

- **統合済み main の実ファイル:** [公式 Linux `8bb61fd`](https://github.com/07egta/NODES/actions/runs/46901793420/artifacts/15617747437) は1,728件成功・失敗0件。ZIPのSHA、CRC、同梱コミットを照合した実物で、XYZの有効・無効・再有効を保存して別プロセスで再読込。各24ノードの値と枝が完全一致。入力なしの出力と意図的な空枝は区別されたまま。さらに離れた立体とつながった立体を含む4作品で、以前確認した体積・重心、および書き出したSTLの全バイトが一致。元ファイルは変更なし。Windowsの新main配布物はまだ確認待ち。
- **次の安全策:** 旧形式で「固定」した入力の控えだけがある場合、複数ポート版で単に固定を解除すると配線が復元されない。控えを暗黙に捨てず、明示して復元するときも今のX/Y/Zなどの配線を上書きしない原案を作成。方法を抽出した局所テスト3/3で、本体テストは未実施。すでに検証中のPRは変更していない。

### 23:50 回の検証（12/2 JST）

- **複数ポート:** [#470 の現行候補 `ace7565` の公式 Linux](https://github.com/07egta/NODES/actions/runs/46902747873/artifacts/15616263701) を実際に照合。Linux 1,730件通過（別枠の性能試験8件を除く）、失敗0件。固定したノードへの後付け配線の拒否と、旧ファイルの既存配線を維持するv2テストが実行され成功。さらに公式CLIでは従来形式の固定値77・下流87を保存し直しても維持し、固定先への新しい配線の拒否で保存先を上書きしなかった。このCLIは従来形式の証拠で、v2編集の証拠は上記CI。Windowsは確認待ち。
- **Forms:** [#726の現行候補 `11ea384` の公式 Linux](https://github.com/07egta/NODES/actions/runs/46902777571/artifacts/15619226796) は1,735件・失敗0件。日本語の練習作品を実物CLIで別名保存・再読込し、名前・注釈・配線・形状がすべて一致。別の試作でLight表示の辺ループだけを濃い琥珀色にし、既存の太い線とDark表示の色を維持。eguiの描画データで局所27件通過（旧色は新しい1件のみ不合格）。実機画面の確認ではなく、試作は現行候補に未反映。

### 00:00 回の検証（12/3 JST）

- **曲線と枝の組み合わせ:** [#668 の現行候補 `180c8a1` の公式 Linux 配布物](https://github.com/07egta/NODES/actions/runs/46903924335/artifacts/15619118977) を照合。Linux 1,739件成功、失敗0件。実物CLIで曲率・ねじれの3作品を再実行し、平面変曲点の誤った値を拒否することを確認。別の作品では、無効な接線の理由をX/Y出力が隠さず、入力なしの枝と意味のある空枝を区別。保存・再読込した3作品の各12出力が一致し、元ファイルはそのまま。Windows含む最新の全CIを待つ。
- **別の数値不具合:** 重みが偏った、数学的には一点だけのNURBSが、微小な偽の弧長と接線を返すケースを再現。丸めなしで同次座標の比を比較し、厳密に一点と証明できた単一区間だけを弧長0・接線なしとする候補を作成。局所12/12、演算24,000例を独立の有理数照合で検証。実際に短い曲線と、表示上だけ同じ座標に見える別曲線は旧経路のまま。候補はまだ本体・配布版に未反映。

### 00:10 回の検証（12/3 JST）

- **Windows 配布物:** [main `8bb61fd` の Windows x64 ZIP](https://github.com/07egta/NODES/actions/runs/46901793420/artifacts/15621217320) を照合済み。Windows 1,724件、Linux 1,728件成功、失敗0件。同梱コミット、ZIPのCRC、全1,019ファイルのハッシュ、同梱CLIのCI起動を確認。外側のZIPと中の `NODES-windows.zip` を展開して `NODES.exe` を開く。Windows実機のGUI、Intel Arc、プリンターは未確認。Formsの辺ループはこの配布物に含まれない。
- **一点のNURBS:** 弧長0の試作が、保存時に許容されても計算段階で拒否すべき範囲外パラメーターを隠さないように修正。公式CLIで範囲外の固定済み曲線を含む2作品を確認し、計算エラーでも保存先を上書きしないことを再現。試作の局所13/13、範囲外の扱いは旧コードと一致。実際に短い曲線をゼロ扱いする変更ではなく、まだ本体未反映。

### 00:20 回の検証（12/3 JST）

- **SolidCraft Forms を実際に移植:** [#726](https://github.com/07egta/NODES/pull/726) の候補 `11ea384` は、SolidCraft Forms の辺ループ選択の実コードを MIT で取り込み、日本語の SubD ケージ編集に追加。軸の分割数を変えたとき古い選択で別の辺を編集しないことも含め、[現行候補のCI](https://github.com/07egta/NODES/actions/runs/46902777571) は Windows 1,731件、Linux 1,735件成功、失敗0件。[Windows試用ZIP](https://github.com/07egta/NODES/actions/runs/46902777571/artifacts/15624066186) のコミット、CRC、全1,020ファイルのハッシュ、同梱MITライセンスを照合。ドラフトを解除し、GitHubの通常のマージ判定へ。Windows実機GUIおよびmainへの統合はこの時点で未確認。SolidCoreのカーネルはこのPRに含まれない。

### 00:30 回の検証（12/3 JST）

- **固定したノードへの配線:** [#470](https://github.com/07egta/NODES/pull/470) が通常の自動マージで [main `ef712e0`](https://github.com/07egta/NODES/commit/ef712e08822b7d53432ad3e54d5d1240054a8289) に統合。複数出力の試験形式で新しい配線を固定先に足す操作を拒否し、旧ファイルの既存配線は維持する。マージ前の候補と実際のmainで親順・ファイルツリー一致。候補は Windows 1,726件・Linux 1,730件成功、失敗0件。[候補のWindows ZIP](https://github.com/07egta/NODES/actions/runs/46902747873/artifacts/15624022096) 全1,019ファイル照合済み。[実際のmain固有の配布物のCI](https://github.com/07egta/NODES/actions/runs/46914673025) は確認待ち。
- **SolidCraft Forms:** [#726](https://github.com/07egta/NODES/pull/726) に新mainを取り込み、変更の重なりがなく、MIT同梱を含む差分5ファイルが前の試用版と同じことを確認。[新しい組み合わせのCheck](https://github.com/07egta/NODES/actions/runs/46915708433) を実行中。旧試用版は新mainの検証結果ではない。実eguiで、フォーカス済みのInspectorからはTab/Enterで「辺ループを選択」を実行できたが、通常のボタンをマウスでクリックしただけではフォーカスが残らず、Tabでノード検索が開くことを確認。短い日本語ガイドはその違いとマウスで選ぶ手順を記載する案を準備（未反映）。

### 00:40 回の検証（12/3 JST）

- **曲線:** [#668 の更新前候補 `180c8a1` の Windows試用ZIP](https://github.com/07egta/NODES/actions/runs/46903924335/artifacts/15625690422) は1,735件成功、失敗0件。同梱コミットと全1,019ファイルを照合。[#470後のmainを取り込んだ新候補 `c2f1a99`](https://github.com/07egta/NODES/actions/runs/46917672478) は元の10ファイルの差分を維持し、再検証開始。旧試用ZIPは最新mainとの組み合わせではない。
- **Booleanの精度比較:** 公式Linux `8bb61fd` と公式SolidCraft `ca720fa` に同じ円柱の差を13条件で実行。0.0009766 mmだけ重なる場合、解析上は体積が約0.000688 mm³減る。NODESは形状を切り欠いた一方、測定値が約0.01666 mm³増えた。保存・再読込して同じ結果。検証したSolidCraftはこの条件で解析値に一致した。一方、0.00001526 mmの重なりではSolidCraftは演算エラーを3回再現し、NODESは切り欠きなしで成功扱い。0.000003815 mmでは両者とも形状が変わらなかった。この結果は対象2円柱の演算・測定に限り、速度比較ではない。NODESの測定は細かさの異なる三角形分割を使う。演算で切り欠きを残せるかと、正しい体積差を表示できるかは別々に改善する。

### 00:50 回の検証（12/3 JST）

- **統合済みmainのLinux実物:** [`ef712e0` の公式配布物](https://github.com/07egta/NODES/actions/runs/46914673025/artifacts/15627835503) は1,730件成功、失敗0件。ZIPのCRCと同梱コミットを確認。実物CLIで旧形式作品を保存・再読込し、元の数値を5→12に編集しても固定値77と下流値87、既存配線は維持。禁止された新規配線では元作品と既存の保存先を変更しなかった。これは旧形式CLIと試験形式のCIテストの結果で、デスクトップの複数出力編集は別。CLIの実行ファイルは前mainとSHAが一致したため、前回の円柱比較に使ったCLIと同じ。Windowsの新mainはテスト中。
- **複数出力の試作:** 一時的にX出力を要求しただけで既存のZ出力に割り当てる内部IDが変わる問題に対し、元のグラフが同じなら各出力のIDを維持する候補を作成。内部IDの割り当て3試験（2,048組の要求の組み合わせを含む）が成功。保存形式は不変。アプリ全体のキャッシュ・速度は未測定、配布版には未反映。

### 01:00 回の検証（12/3 JST）

- **Formsの最新組み合わせ:** [#726 `1d7bb11` の公式Linux](https://github.com/07egta/NODES/actions/runs/46915708433/artifacts/15627390840) は1,737件成功、失敗0件。実物CLIで「辺ループ練習.morph」を日本語名の別ファイルに保存・再読込し、元作品を変更せず、2つのケージの制御点40個・面32枚を含む内容が一致。Windowsはテスト中。これは保存と評価の確認で、GUI操作とは別。
- **配線の検証速度（試作）:** 複数出力の一時IDで末尾に欠番ができても、欠番のない先頭部分は添字で直接引く候補。グラフ検証関数だけを取り出し、4,096ノードと末尾の128出力を模した測定では1.82〜2.08倍。密なグラフでは0.95〜1.03倍、完全に疎なグラフでは0.93〜1.03倍で、後者に遅い測定もあった。並び順・循環・無効IDの判定は検査したケースで同じ。実アプリの評価速度ではなく未統合。

### 01:10 回の検証（12/3 JST）

- **曲線の最新組み合わせ:** [#668 `c2f1a99` の公式Linux](https://github.com/07egta/NODES/actions/runs/46917672478/artifacts/15629705282) は1,741件成功、失敗0件。実物CLIで日本語の診断を含む3作品を検証。不定なねじれ率だけを拒否し、近くの有効な曲線では逆向きでも約0.5 mm⁻¹。保存・再読込で値は一致し、元作品を変更しなかった。Windowsはテスト中。
- **Gコード編集で別作品の下書きを引き継ぐ問題（試作）:** 同じ番号のノード・同じ保存済み文章を持つ作品へ編集中に切り替えると、前作品の未保存文が表示され、その後フォーカスを外すと新しい作品側へ適用されるのを実eguiで再現。作品を開く・新規作成する・復旧する際に下書きと入力欄の識別を切り替える案を作成。局所2/4→4/4（同じ作品内の適用と8,192バイトの上限も維持）。実機GUIやプリンターは未検証、[#721](https://github.com/07egta/NODES/pull/721)・mainとも未変更。

### 01:20 回の検証（12/3 JST）

- **最新mainのWindows配布物:** [`ef712e0` のWindows x64試用ZIP](https://github.com/07egta/NODES/actions/runs/46914673025/artifacts/15631171418)。Windows 1,726件、Linux 1,730件成功、失敗0件。外側と内側のZIPのCRC、同梱コミット、全1,019ファイルのハッシュ、展開したCLIのCI起動を確認。Windows実機のGUI、Intel Arc、プリンターは未確認。Formsの辺ループはこのZIPに含まれない。
- **Gコードの作品分離:** 実物CLIのオフライン差分確認で、同じ開始Gコードを持つ2作品を通常の作品として読めることを確認。旧エディタに対応する保存結果では、後の作品のノード0のスクリプトにだけ差分が発生。候補で保持される文章では差分0件。CLIは文章を実行しておらず、エディタの実操作は前回の局所試験と別。

### 01:40 回の検証（12/3 JST）

- **SolidCraft Formsをmainへ統合:** [#726](https://github.com/07egta/NODES/pull/726) が[通常の自動マージ](https://github.com/07egta/NODES/actions/runs/46926877192)で [main `5489d43`](https://github.com/07egta/NODES/commit/5489d43f346f3435ba40c13e0c0a3bcb6fa78d04) に入った。MITの上流実コードを使い、SubDケージの辺を1本選んで「辺ループを選択」でまとめて選べる。マージ前とマージ後の親順とファイルツリーは一致。Windows 1,733件、Linux 1,737件成功、失敗0件。[同じコードのWindows候補ZIP](https://github.com/07egta/NODES/actions/runs/46915708433/artifacts/15631089368) 全1,020ファイルとMITライセンスを確認済み。main名義のビルド、Windows実機のGUI、SolidCore本体の組み込みは未確認または未実施。Light表示の色・新しいキーボード案・日本語ガイド案はこのマージに含まれない。

### 01:50 回の検証（12/3 JST）

- **曲線:** [#668](https://github.com/07egta/NODES/pull/668) の旧mainベース `c2f1a99` は Windows 1,737件・Linux 1,741件成功、失敗0件。[旧候補Windows ZIP](https://github.com/07egta/NODES/actions/runs/46917672478/artifacts/15632273408) 全1,019ファイルを照合。Formsを含む最新mainを取り込み、10ファイルの曲線側差分を変えずに候補 `93126d9` へ更新。旧候補の検証だけでマージせず、最新の検証を待つ。
- **Gコード:** [#721](https://github.com/07egta/NODES/pull/721) に、8,192バイトの上限、別作品・Undo/Redoでの下書き分離、新規・終了の直前に有効な下書きを旧作品で保存確認する処理をまとめた。最新mainとの差分は2ファイルのみ。局所7件と、実eguiのクリック・ウィンドウ終了イベント再生5件で検証（同じ作品で戻る、保存して進む、上限超過・古い下書きは適用しない）。ドラフト候補 `c073e86`。本体の最新CI待ち、プリンターは未検証。

### 02:00 回の検証（12/3 JST）

- **Forms統合後の実物:** [main `5489d43` のLinux配布物](https://github.com/07egta/NODES/actions/runs/46927023540/artifacts/15634425240) は1,737件成功、失敗0件。同梱コミットとZIPのCRCを照合。実物CLIで日本語の練習作品を別名保存・再読込し、元作品を変更せず、2つのケージとも制御点40個・面32枚を維持。Windowsの本体CIは実行中。GUI実機とは別。
- **Gコード編集の追加検証:** アプリのUndoで同じノードに別の保存済み文章が戻ったあと、入力欄のUndoで古い文章が復活してしまう例を局所で再現。作品内の変更前後を比較し、文章が変わった入力欄だけのUndo履歴を消す候補で7/8→8/8。関係のない入力欄はそのまま。現在の[#721](https://github.com/07egta/NODES/pull/721)にはまだ含めず、本体CIと分けている。

### 02:10 回の検証（12/3 JST）

- **Gコードの候補を更新:** [#721の初回CI](https://github.com/07egta/NODES/actions/runs/46931521972) は、ビューポート試験が以前のUndoの呼び出し方を使っていたためコンパイルで停止。試験に既存の入力コンテキストを渡す修正と、前回再現した「作品のUndo後に入力欄のUndoが古い文章を戻す」問題の修正を同じドラフトに反映。最新mainとの差分は4ファイル、局所実egui 8/8・書式確認済み。新しい候補 `93084fe` は全ターゲットの再検証待ち。Windows成功やマージは未確認。

### 02:30 回の検証（12/3 JST）

- **Formsが入ったmainのWindows配布物:** [`5489d43` のWindows x64試用ZIP](https://github.com/07egta/NODES/actions/runs/46927023540/artifacts/15636865341)。Windows 1,733件、Linux 1,737件成功、失敗0件。両ZIPのCRC、同梱コミット、全1,020ファイル、上流MITライセンスを照合。外側のZIPと中の `NODES-windows.zip` を展開して `NODES.exe` を起動。Windows実機GUI・Intel Arc・プリンターは未確認。円柱の輪と平面の列を試せる日本語の練習作品も作成し、公式Linux CLIで両方の保存・再読込を確認した。
- **Gコードの回帰検証:** 作品のUndoで復元した文章を入力欄のUndoが上書きしないテストを用意。既存の4件と合わせ、実eguiの局所試験5/5。これはテスト案で、[#721](https://github.com/07egta/NODES/pull/721) 自体の新しい全CIの成功を示すものではない。

### 02:40 回の検証（12/3 JST）

- **曲線:** [#668 `93126d9` の最新Linux配布物](https://github.com/07egta/NODES/actions/runs/46930525095/artifacts/15635690151) のコミットとZIPを照合。実物CLIの3作品で、不定なねじれだけを拒否し、有効な約0.5 mm⁻¹の曲線は正逆とも保存・再読込後も同じ。Windowsは配布用ビルド中。
- **Gコード:** [#721](https://github.com/07egta/NODES/pull/721) に同一ID・同種ノードの復元後に入力欄のUndoを押す回帰テストを追加。テストだけの変更で、保存・実行処理は前候補と同じ。局所実eguiで正常版は成功、保存済み文章の一致確認だけを外すと失敗することを独立に確認。最新の全CIは未確認で、ドラフトを維持。

### 02:50 回の検証（12/3 JST）

- **曲線の最新候補が両OSで通過:** [#668 `93126d9` Windows試用ZIP](https://github.com/07egta/NODES/actions/runs/46930525095/artifacts/15637181620) を照合。Windows 1,744件、Linux 1,748件成功、失敗0件（参考用の性能試験を除く）。両ZIPのCRC、同梱コミット、全1,020ファイルを照合し、最新mainとの差分を変えずにドラフトを解除。通常マージの判定待ちで、まだmainには入っていない。Windows実機GUIは未確認。
- **Formsの操作配置（試作）:** 「辺ループを選択」を選択数のすぐ下へ移す候補。局所実eguiでコンパクト設定欄の操作が3行分近くなり、同じクリックで選択だけが変わること、別のモードでも後ろの操作のフォーカスIDがずれないこと、ドラッグ中は無効のままを確認（3/3）。本体や配布版には未反映。

### 03:00 回の検証（12/3 JST）

- **#668のマージ待ち:** [最新候補のCheck](https://github.com/07egta/NODES/actions/runs/46930525095) を直接確認するとLinux・Windowsとも成功。一方、[通常の自動マージ](https://github.com/07egta/NODES/actions/runs/46934892559) は、対象ブランチで絞った一覧からCheckを確認できず、統合を保留した。mainは `5489d43` のまま。別経路で強制マージせず、通常の再判定を待つ。ローカルでは候補一覧が食い違うときの確認方法を6ケースで検証（未反映）。別PR、進行中の新テスト、別試行、期限切れZIP、違うmainはいずれも成功扱いしない。

### 03:10 回の検証（12/3 JST）

- **誤った弧長への対策:** [新しいドラフト #727](https://github.com/07egta/NODES/pull/727)。実際は約24 mmの往復曲線が約12 mmと返る保存作品を再現し、確実な距離の下限より短い結果を成功扱いしない修正を追加。長さを下限値で置き換えたり、曲線の形やパラメータを変えたりはしない。局所Rust 11/11。実際の保存作品を読む回帰試験も追加したが、修正後の本体Linux/Windowsは未検証。#668のねじれ率修正とは別で、mainや既存のマージ設定は変更していない。

### 03:20 回の検証（12/3 JST）

- **弧長ガード:** [#727の初回Check](https://github.com/07egta/NODES/actions/runs/46937675952) が最新mainと組み合わせた候補で始まり、Linuxの全ターゲット試験を実行中。まだ成功・配布・マージの判定はしない。
- **#668:** [次の自動マージ](https://github.com/07egta/NODES/actions/runs/46937845040) では、判定時点の状態確認で再び保留。保留のログが出た時点では、この自動マージ自身のチェックが同じPRで実行中だったことを照合した。現在は競合なしだが、このチェックが直接の原因とまでは断定せず、通常判定を維持する。

### 04:08 回の検証（12/3 JST）

- **NURBSの弧長:** [#727の公式Linux配布候補 `f571d29`](https://github.com/07egta/NODES/actions/runs/46937675952/artifacts/15640143394) を照合し、保存済みの6ケースを再生。約24 mmを約12 mm、120 mmを約20 mmと誤るケースで、誤った結果だけを拒否し、等重みの対照は維持。終点を0.01 mmずらすと既存候補の範囲外（約23.989954 mmを約11.99 mmと誤る）。その差分を別候補で修正し局所Rust 14/14。配布候補のWindowsはビルド中で、追加差分は未公開。
- **B-rep:** main `5489d43` の実物CLIでは、半径5 mm・高さ10 mmの閉じた円柱2個を131,072 mm離すと、個別に測った体積の合計約1,570.62 mm³に対して、結合体をほぼ0と誤測定した。原本保存・再読込で再現。シェルの寸法に基づく対策を検証中。
- **編集画面の候補（main未反映）:** 点の出力を右クリックしてX/Y/Zを個別配線できる座標ノードを作る案。既存のファイル形式で3本の配線・保存・再読込をCLIで確認し、新しいメニューは局所egui 3/3。標準・マウス・トラックパッドそれぞれの実際のジェスチャーに3Dビューの日本語ヘルプを合わせる別案は、同梱フォントを使った局所egui 2/2。いずれもWindows実機は未確認。

### 04:24 回の検証（12/3 JST）

- **mainに統合:** [ねじれ率と曲面のU/V入れ替え #668](https://github.com/07egta/NODES/pull/668) が[通常の自動マージ](https://github.com/07egta/NODES/actions/runs/46949678836)で `924e009` に入った。[Linux・Windowsの試験を通った候補](https://github.com/07egta/NODES/actions/runs/46930525095)とソースのツリー・親の両方が完全一致。統合後の[本体CI](https://github.com/07egta/NODES/actions/runs/46949885429)は実行中。Windows実機GUIは別途未検証。
- **B-repの製品回帰:** [#728](https://github.com/07egta/NODES/pull/728) を現行mainと組み合わせ、通常のCIで動くCLIテストを追加（head `31bbdfa`、候補 `07a9d00`）。保存した円柱作品を開き、別ファイルへ保存・再読込した後、体積が個別測定の合計と一致することを検査。旧配布CLIがその体積検査で落ちることまで確認。修正側の本体CIは未確認のためドラフトを継続。
- **保留中の検証:** 弧長 [#727](https://github.com/07egta/NODES/pull/727) は旧mainとの組み合わせで公式Linux・Windows成功、新mainとの局所Rustは20/20だが新しい公式CIは未確認。日本語の3Dビュー案内をGコード修正と組み合わせた局所egui試験は変更前後とも15/15、X/Y/Z配線候補はアプリ全体の型検査まで成功。どちらも本体での操作とWindows実機は未確認。

### 04:33 回の検証（12/3 JST）

- **NURBSの弧長:** 終点が0.01 mm離れ、約23.989954 mmを約11.99 mmと誤る保存例を [#727](https://github.com/07egta/NODES/pull/727) の検査対象に追加した（head `de50ac1`、現行mainとの候補 `9be9311`）。中間点と両端の距離を別々に評価するので、端点が一致する必要はない。弧長を推測で置き換えず、矛盾した結果だけ拒否する。ねじれ率を含む局所Rust 23/23、旧候補の公式Windows CLIを含む配布物の全1,020ファイルも照合済み。新候補の公式CIは未確認。旧候補の成功を新候補の成功とは扱わない。
- **B-rep:** [#728の公式Check](https://github.com/07egta/NODES/actions/runs/46951313835) はhead `31bbdfa`／候補 `07a9d00` と一致し、整形・型検査・Clippyを通過。Linuxが保存・再読込を含む製品テスト中。WindowsはLinux成功後に始まるため未結果。
- **座標配線と操作案内の検証（未反映）:** 既存ファイル形式で、深さの異なる枝・空枝を含む座標の3配線を公式Linux CLIで保存・再読込。全12ノードの出力と空枝を維持した。誤って数値が混じる場合は失敗した枝を明示する。3Dビューの試作は日本語フォントで幅とDPIを変えた63条件で文字の途中切れなし。必要幅がないときは短縮または非表示とし、Windows実機は未確認。

### 04:46 回の検証（12/3 JST）

- **B-repの実物:** [#728の候補 `07a9d00` の公式Linux配布物](https://github.com/07egta/NODES/actions/runs/46951313835/artifacts/15644698979) のSHA-256・ZIP CRC・同梱コミットを照合。公式ログは1,757成功、失敗0、23スキップ（性能確認の少数テストを含む）。円柱間隔16・512・4096・131072 mmの4作品を評価・別名保存・再読込し、出力と原本を照合。間隔16は既存結果を維持、他3件は個別体積の合計に一致。131072 mmではほぼ0から1,570.619081 mm³へ。Windowsは検証中で、main未統合。
- **B-repの次の精度課題:** 大小円柱（半径5と0.1 mm）の保存作品では、同じ配布候補で合計との差が約+0.07980 mm³残る。閉じたシェルを個別寸法で測り、空洞を引く局所試作では6例で個別の合計と一致した。製品化の前に計算費用・別形状・保存再読込を確認する。tiny形状の表示メッシュ拒否は別問題で、この試作は取り除かない。
- **別の進展:** [#727の最新Linux Check](https://github.com/07egta/NODES/actions/runs/46953012488) は整形・型検査・Clippyを通過し製品テスト中。日本語の長いグループ名が隣のノードに重なる件は既存名を変えず枠内に省略する局所試作で50条件を確認。どちらもWindows実機・main反映は未確認。

### 04:54 回の検証（12/3 JST）

- **NURBSの実物:** [最新 #727 Linux配布候補 `9be9311`](https://github.com/07egta/NODES/actions/runs/46953012488/artifacts/15645977812) のZIP・ハッシュ・同梱コミットを照合し、実CLIで8件を再生。旧版が約24 mmを約12 mmと誤る、終点が少し離れた3作品でも、誤った値を出さずその理由を表示した。正常な曲線は弧長12 mm、中間点6 mm、保存・再読込後も結果不変。公式Linux 1,762成功・失敗0・23スキップ。Windows実行中、main未統合。
- **別のB-rep精度候補の守備範囲:** 大小の閉シェルを別々に測る局所試作は、半径0.5 mmの円柱を含む組み合わせの測定中央値718→269 ms、半径0.1 mmで693→224 ms（同じ1 Linux CPU、各24測定、全アプリではない）。一方、内側に曲面の空洞がある場合は個別測定の誤差が打ち消し合わず、解析上の正値から遠ざかる例を発見。空洞を含む組み合わせは従来候補の経路を維持する対策を検証中。この追加の試作は未公開。既存 [#728](https://github.com/07egta/NODES/pull/728) は変更せずWindowsの結果を待つ。

### 05:04 回の検証（12/3 JST）

- **追加のB-rep試作は採用保留。** 速かった初版は、空洞のない大小円柱やトーラスでも解析値から離れる場合があった。例えば大小円柱の体積誤差は #728 の約0.00884 mm³に対し約0.08864 mm³。空洞を含む形状では従来の測定を維持し、最大の三角形誤差をこれまでより粗くしない試作に切り替えると、円柱・トーラス等の正体積12例で #728 と同等以上、薄肉空洞3例は同じ測定結果。ただし同じLinux CPUでの局所測定は659→679 ms、724→709 msで、明確な速度向上は確認できない。この試作は取り込まず、#728の内容は変更しない。
- **独立ソケットの試作:** 固定中はZの配線を保存したまま計算から除き、固定解除で循環するなら、作品を変えずに拒否。循環を解消すれば同じZに戻る。保存・再読込を含む局所4/4。旧v2読み込みとの互換に注意が必要で、製品GUIとWindowsでは未検証。

### 05:14 回の検証（12/3 JST）

- **接線付近のBooleanを実物で検証:** 同じ形状の穴径だけを変え、現行mainと同じ公式Linux CLIで接線・隙間・13段階の食い込みを検査。今回の例では微小な3条件が未切削と同じ結果、0.000061〜0.0078125 mmの食い込みを含む7条件は閉じた6面の結果でも体積を逆に大きく表示した。円の交わりの解析式を80桁計算と照合。三角形を非常に細かくする検査では符号が戻る例もあったが、精度が単調に改善せず、単純に細かくする修正は採用していない。#728は離れたシェルの別問題に限定。
- **複数出力の互換性:** 固定中の配線を計算から外す試作は既存の普通の作品を読める一方、新しく可能になる循環を旧版は開けず、固定状態の一部の旧作品を試作が拒むことも確認。既存ファイルを壊さない移行手順を作るまで、保存形式を変える修正は未公開。

### 05:23 回の検証（12/3 JST）

- **現行mainのWindows試用版** [`924e009`](https://github.com/07egta/NODES/actions/runs/46949885429/artifacts/15648429258)：公式Windowsで1,744件成功・失敗0・23スキップ。同梱CLIの起動試験も通過。内側のZIPの公表SHA-256とCRC、マニフェスト全1,020ファイル、両実行ファイルのAMD64形式を独立に照合した。GitHub上のZIPを展開し、中の `NODES-windows.zip` を展開して使う。Windows実機GUIは未検証。
- **試用例:** らせん半径10 mm、巻き数2で高さ40→80 mmにすると、2つの評価点のねじれ率がともに約0.028903→0.045302 mm⁻¹。幅80×奥行40の曲面で元の(U,V)=(0.2,0.75)と、入れ替え後の(0.75,0.2)が同じ座標になる。公式Linuxと同一の実行内容で保存・再読込を照合。試用版には [B-repの #728](https://github.com/07egta/NODES/pull/728) と [弧長の #727](https://github.com/07egta/NODES/pull/727) は未統合。両ドラフトのWindows全ターゲット試験は成功、配布用ビルド・ZIP確認は進行中。

### 05:33 回の検証（12/3 JST）

- **B-rep #728 の両OS合格:** [公式Check](https://github.com/07egta/NODES/actions/runs/46951313835) で候補 `07a9d00` のLinux・Windowsが成功。Windows 1,745成功・失敗0・23スキップ。保存・再読込の実回帰も成功。[Windows配布候補](https://github.com/07egta/NODES/actions/runs/46951313835/artifacts/15650211649) の公開ZIPハッシュ・CRC・1,020ファイルのマニフェスト・AMD64形式を照合。候補の正確な親・ツリー、保留やレビュー待ちなしを確認し、#728のみReady。現時点はまだmain未統合、通常の自動マージを待つ。Windows実機GUIは未検証。
- **再現できる例を確認:** 間隔を16/512/131072 mmに変える日本語のモデルを、旧mainと公式Linux候補でそれぞれ編集・保存・再読込。16は既存の近似値を維持、512と131072では修正版の2つの体積表示が約1,570.619 mm³で一致。元作品は未変更。
- **順序:** 弧長 [#727](https://github.com/07egta/NODES/pull/727) は上記と別ドラフト。B-repが統合された後は、新しいmainと組み合わせた候補で改めて確認する。先取りの統合や不要な試験再実行はしない。

- **05:34追記:** [通常の自動マージ](https://github.com/07egta/NODES/actions/runs/46964426518)で #728 を `2c03c44` に統合。統合後のツリーと親が検証済み `07a9d00` と一致した。上記Windows ZIPは統合前の候補をビルドしたもので、統合後のmainをビルドしたZIPとは区別する。#727の旧候補も両OS合格・Windows 1,750成功・失敗0だが、#728の統合でmainが進んだため、新しい組み合わせの配布物・試験が必要。ドラフトを維持。

### 05:43 回の検証（12/3 JST）

- **両修正を入れた候補を確認中:** B-repが統合された [main `2c03c44` の公式Check](https://github.com/07egta/NODES/actions/runs/46964663119) を確認。[#727](https://github.com/07egta/NODES/pull/727) をそのmainと合成し、弧長の既存3ファイルだけが変わる新候補 `df72a84` で [公式Check](https://github.com/07egta/NODES/actions/runs/46966424769) を開始した。古いWindows合格を新候補の結果には使わず、ドラフトを維持する。統合後は弧長とB-repの両方を同じ配布物で検証する。
- **Boolean速度の比較方法:** 同一ホスト・CPU・release設定の配布物を使い、出力一致を確認してから、差分ノード・グラフ全体・CLI全体を別々に計測する準備をした。同じ実行ファイル同士の少数比較でも見かけの差が出るため、速度改善は順番を交互にして十分な回数を測ってから判断する。今回の予備検証は高速化の実証ではない。

### 05:53 回の検証（12/3 JST）

- [B-rep入りmain](https://github.com/07egta/NODES/actions/runs/46964663119) と [弧長 #727 の現行候補](https://github.com/07egta/NODES/actions/runs/46966424769) は、どちらもLinuxの型検査・Clippyを通過し、全ターゲット試験を実行中。再実行や追加のPR公開なし。
- **弧長を実際に求める別の試作:** 保存された制御点が厳密に一直線上にあり、条件を満たす有理二次NURBSでは、旧版が約11.99 mmと返した例の長さを `23.98995424279755 mm` と求め、距離指定点も計算した。局所Rust 21/21。一直線から外れる点を補正して受け入れず、判定できない場合も旧方式で推測しない。まだ製品版には未接続で、#727の誤値の拒否とは別の変更。

### 06:04 回の検証（12/3 JST）

- **同じ配布候補で弧長と体積を確認:** [#727の最新公式Linux `df72a84`](https://github.com/07egta/NODES/actions/runs/46966424769/artifacts/15652199103) を実物で照合し、弧長8件とB-rep4件を同じCLIで再生した。弧長の誤値7件は所定の理由で拒否、正常な曲線は保存・再読込で同じ結果。B-repは組み合わせ体の体積・重心と4件の保存・再読込を確認。元作品は変更なし。Linuxログ合計1,763成功・失敗0・23スキップ。Windowsは実行中、ドラフト維持。
- **別の試作・再現:** 弧長・距離指定点・真の中点の3入口を実装に近い形でつないだ局所Rust 21/21。製品接続・全体ビルドは未実施。接線付近の円柱差分は、工具の向きだけ変えて再計算すると閉じたSTLでも体積差の符号が変わることを確認。既に生成したSTLを回すだけではこの差は出ない。#728の分離シェル修正とは別件で、精度の根拠に閉じていることだけを使わない。

### 06:16 回の検証（12/3 JST）

- **限定した弧長の実計算:** 先の試作を実装に近い構成にし、弧長・距離指定点・真の中点の型検査を通過。曲線の向きを逆にしても真の中点は同じで、丸め済み弧長の半分を距離として渡す場合は結果が最小単位だけ異なる例を別テストにした。端点は従来の座標表現を維持。使うRustライブラリは既存の固定バージョンで、ロック済みパッケージ数は441のまま。製品での実行・Windows・配布は未確認。
- **GUIの誤操作を防ぐ候補:** 以前の作品で開いた座標の右クリックメニューが、同じIDを持つ別の作品に残り、そこでノードを追加してしまう例を局所eguiで再現。作品を切り替えたときに古いメニューだけ閉じる修正候補で2/2。通常の右クリック操作は保持。製品版未反映。

### 06:24 回の検証（12/3 JST）

- **限定弧長試作の全ターゲット型検査:** 製品ソースに試作を組み込んだローカル検証用ツリーで、Rustのロックを変えずLinuxの全ターゲット型検査を完了。JSONで距離と中点の微小な違いが失われないことも確認。実際のCLIのビルド・保存試験はまだ途中で、この試作は未公開・未統合。
- **GUI・保存の追加検査:** 古い座標メニューを閉じる修正は局所eguiで5/5、未修正2/5。UndoだけでなくRedoでも古いメニューを無効にする必要があった。Gコードの候補では、混在UTF-8の8,192バイトは保存・再読込で一致し、8,193バイトでは元ファイルが変わらないことを局所検証。どちらも製品・Windows実機では未検証。

### 06:34 回の検証（12/3 JST）

- **保存時の丸めを追加検証:** 既存の曲線固定形式で、ほぼ一直線の内部座標が保存・再読込で1ビット変わり、厳密に一直線と判定される例を再現。これは新しい計算が点を補正したのではなく、旧形式の丸めによる。前後で表現の曖昧さを検査して既存経路へ戻す局所案は、その反例を拒否し、既知の直線4例は維持した。ただし過去の全作品の保証にはならないため、限定弧長試作はまだ未公開。
- **配布状況:** [mainのCheck](https://github.com/07egta/NODES/actions/runs/46964663119) と [#727](https://github.com/07egta/NODES/actions/runs/46966424769) はWindowsのテストを終え、配布用ビルド中。WindowsのZIP・展開後の確認までは未完了。追加の再実行や統合作業はしていない。

### 06:46 回の検証（12/3 JST）

- **B-rep修正入りの本流配布:** [main の Windows 試用版](https://github.com/07egta/NODES/actions/runs/46964663119/artifacts/15657793970) は自動テスト1,745成功・失敗0・23スキップ。ZIPと1,020件のファイル、同梱CLI、分離した円柱を保存・再読込する回帰テストを確認。実機GUI・Intel Arcでの確認は別。
- **[#727 の誤弧長拒否](https://github.com/07egta/NODES/pull/727):** 同じ候補ソースのLinux・Windows公式CIと配布物を確認し、ドラフトを解除。通常のマージ待ちで、まだmainには入っていない。
- **別の限定弧長試作:** 実際のローカルCLIで、弧長・中点・距離指定とB-repの合計13作品を検証。固定曲線の保存時に丸めが生じる4例では、初版試作が従来拒否する入力を受け入れた。隣接する数値まで比較して保存表現の曖昧な入力を従来経路に戻す修正と、結果直前の中止確認を組み込み、局所Rust 17/17。修正版の実CLI確認は進行中で、未公開。
- **複数出力のGUI:** 日本語のXYZメニューを小画面、表示倍率100～200%の6条件で局所検証。クリックと、メニューを開いた後のキーボード操作の両方で、座標を取り出す3ノードが一度ずつ追加された。WindowsのIMEやアプリ全体、ネイティブの複数端子は未検証。

### 06:56 回の検証（12/3 JST）

- **Booleanの精度と表示を切り分け:** 球R5から同軸の円柱r3を引いた実作品は、原点とX＝65,536 mmで体積・再読込が一致（差は約0.00000000027 mm³）。工具半径を4.875 mmにすると公式CLIは表示予算で拒否するが、同じ形状を局所カーネルで検査するとB-rep自体は閉じ、解析体積5.74459 mm³に対し5.74632 mm³。表示メッシュに片側2個の小さな開口を確認。解像度を変えただけの10候補はいずれも既存の閉鎖・体積基準を同時に満たさず、上限は緩めていない。
- **GUIのキーボード操作:** 既存の局所eguiでは出力端子にフォーカスできても座標メニューが開かなかった。Shift+F10からEnterで開いて追加する試作は小画面6条件で成功。入力欄にフォーカス中、複数選択、キーの押しっぱなしなど9条件で誤作動なし。Windows実機とアプリ全体のショートカット競合は検証前。

### 07:04 回の検証（12/3 JST）

- **Boolean表示の修正候補:** 元のB-rep面と共有境界から表示だけを再メッシュ化する経路を追加。球R5から円柱r4.875を引くケースは、原点とX＝±65,536 mmのすべてで閉じた9,560三角形になり、表示体積は元B-rep測定値から0.68%以内。元B-repの体積は変更なし。すでに成功する形の表示と、停止・開いた形を拒否する条件も局所Rustで確認。従来の表示予算は維持。実際の保存作品で旧版が失敗する回帰テストを追加したが、新しい実行ファイルとWindowsでの確認はまだ。
- **限定弧長の保存試験:** 現在の固定曲線形式を通す局所Rust試験では、弱い端点重みの15,360条件を評価。厳密計算に入った6,336条件の内部座標と結果は保存・再読込で同じビット列。丸めで直線扱いになりかける48条件は従来経路を維持。修正版CLIのビルド中。
- **座標操作の流れ:** 日本語の作品内検索でPointを選択し、Escで検索を閉じ、Shift+F10・EnterでXYZを追加する流れを実ソースを使った局所UIで確認。Undo／Redoを含む小画面6条件で成功。メニューを開いた後に別のダイアログが出た際はキャンセルする処理も検証し、全体の画面・Windows実機は未検証。

### 07:27 回の検証（12/3 JST）

- **限定弧長試作をLinuxの実行ファイルで検証:** 17件成功。曲線の弧長・中点・距離指定の保存と再読込、B-rep体積4例、保存丸めで直線に見える4例の拒否を確認。古い試作では同じ4例を誤って受理した。未公開の検証用ビルドで、Windowsやmainは変更なし。
- **XYZのGUIをアプリ全体で検証:** Ctrl+Fで日本語名のPointを選び、Esc、Shift+F10、Enterで、座標ノード3個を一度のUndoで戻せる形で追加。メニューを開いてから別のダイアログが出た場合は追加しない。LinuxのアプリUIテスト2件と、既存のミニマップ・右クリック回帰2件が成功。Windows実機、配布版は未検証。
- **Booleanの慎重な表示経路:** 平坦化での穴埋めも再試行も使わない版を局所Rustで実行。元のB-repバイトを維持したまま3つの座標でプレビューが閉じ、原点ではfloat32化後も閉鎖を確認。実際の作品をCLIで開く・保存する・STLに出す検証は別途実行中。速度改善の測定とは別。

### 07:37 回の検証（12/3 JST）

- **Booleanの余分な処理を除く [ドラフト #729](https://github.com/07egta/NODES/pull/729):** 閉シェル確認だけに必要だった汎用診断を、既存のネイティブ位相判定に置換。検証用の同条件LinuxビルドはBoolean6件と関連処理9件で結果・保存と再読込・対象STLが一致。円柱の貫通穴の組比較で、差分ノードは中央値295→28 ms、グラフ全体467→201 ms（別の回も約290→27、461→199 ms）。同一バイナリ比較24組とA/B各24組×2で確認。配布版、Windows、一般の速度を示す数値ではない。正式CI中。
- **曲面を埋めない表示修正:** Linuxの検証用CLIで、原点とX＝±65,536 mmの作品を評価し、保存して開き直しても体積と表示が維持されることを確認。原点で実際に出力したSTLは、float32化後も閉じ、体積は元B-repから1%以内。#729とは別の修正で、未公開。
- **GUIの入力切り替え:** Shift+F10で開いたXYZメニューを続けてマウスで選ぶと閉じてしまう問題を修正。実アプリのヘッドレスUIで、キーボード・マウス・Esc・ダイアログを含む新規4件と既存2件が成功。未統合。弧長の保存丸め4例と、既存ファイルを上書きしない条件も試験コードに追加し、Linuxの検証用実行ファイルで確認。

### 07:47 回の検証（12/3 JST）

- **[#727](https://github.com/07egta/NODES/pull/727) をmainに統合。** 通常キューが取り込み、Linux・Windowsで事前検証した候補と統合先のソースが完全に一致。本流の配布ビルドは実行中。
- **[Gコード #721](https://github.com/07egta/NODES/pull/721) を新しいmainに合わせた。** 元の4ファイルだけの差分を維持し、正式CIを開始。別のCtrl+S改善はこのPRに混ぜていない。#729の配布版検証も実行中。
- **XYZメニューの案内と誤追加防止。** ショートカット一覧と点の出力に操作を表示。確定と別作品ドロップ、またはウィンドウを閉じる要求が同じフレームでも、座標ノードを誤追加しない。Linuxの実アプリUIで新規6件・既存2件が成功。Windows実機は未検証。
- **曲面表示の追加の作業量制限。** 厳密プレビュー用の辺のサンプリングを、上限に達する前に止める候補を実装。球の貫通穴で元のB-rep・閉じた表示・原点のfloat32閉鎖を維持。辺の追加処理の上限であり、面全体の処理時間を保証するものではない。配布版には未反映。

### 15:17 回の検証（12/3 JST）

- **main の配布確認:** `7209b0a` の正式CIで Linux 1,755件、Windows 1,751件が成功、両方失敗0・無効23。Linuxの別枠で再実行された計測8件は数に入れていない。[Windows試用版](https://github.com/07egta/NODES/actions/runs/46986808261/artifacts/15666994573) の外側チェックサム、内側ZIP、マニフェスト1,020件、実行ファイルの種類を確認。Windows実機の操作は未検証。
- **[#729](https://github.com/07egta/NODES/pull/729) の正式Linux配布候補で再計測:** `7209b0a` と同ベースの候補 `6ebaa6b` を同一CPUに固定し、円柱の同軸貫通穴1例で、グラフ中央値382.7→158.0 msと386.2→160.9 ms。A/A 24組とA/B 24組×2の交互順。別にBoolean6例と近接処理9例の出力が一致。フィレットは順番以外のSTL情報が一致。本例の速さで、他形状・Windows・mainの速度ではない。
- **[#721](https://github.com/07egta/NODES/pull/721) の保存修正:** 候補 `e475257` の Linux 1,760件・Windows 1,756件、両方失敗0。正式配布物も照合してReadyに移行。キューのイベント起動で処理前に失敗したため、通常キューの再開待ち。保護は変更していない。
- **[#730](https://github.com/07egta/NODES/pull/730) のXYZ操作:** 旧来のファイルで使える座標ノード3個を一括追加。正式な両OSで新規8件と既存3件が通過。#721と合わせたLinuxの作業用ビルドも19件成功、統合版の正式CIは未実行。#721が入った後、新しいmainで検証し直す。

### 15:28 回の検証（12/3 JST）

- **球殻を作るBooleanの表示修正を [ドラフト #731](https://github.com/07egta/NODES/pull/731) に保存。** 同じ作品で正式Linux版は表示メッシュの上限エラー。修正版 `dc30b33` の作業用Linuxビルドは、元のB-repを保ったまま原点とX=±65,536 mmで保存・再読込後も表示と体積を確認。原点の実出力STLはすべての辺で向きと閉鎖を確認。別に面と辺の予算、SSIパラメータ維持など核テスト5件成功。正式CI中。
- **NURBS等弧長分割:** 限定した弱い重みの有理二次曲線で、丸めた弧長を割らず、正確な分数から分割点を取る候補。保存作品の2等分中点が往復とも同じ値で、再読込と閉曲線の終点省略を検証。Linuxの作業用検証で核と実行試験が通過、配布前。間隔指定分割は対象外。
- **複数出力の試作:** 保存・再読込したZ配線を変えずにXだけを表示するとZの下流が再計算される問題を、実行時だけの安定した端子IDで修正。元のファイルと既存の下流結果は不変。別プロジェクトの大きいIDとの衝突の回避も検証。デスクトップでのネイティブ複数端子は未対応。

### 15:38 回の検証（12/3 JST）

- **Gコード保存 [#721](https://github.com/07egta/NODES/pull/721) をmainへ統合。** 通常キューによる `736c5cf` のソースは、Linux・Windowsで正式にテストした候補と一致。新しいmainのCI実行中。XYZ #730 と Boolean速度 #729 はこのmainに合わせ、正式CIを開始。#731はテスト記法のClippy指摘を直し、新たなチェックでClippyを通過、実行テスト中。
- **横に1 mm曲がる弱い重みの有理二次曲線。** 現行版では120 mmの端点間距離を下回る推定値を拒否する保存作品。試作は区間を分割して長さの上下を確認し、120.029984207 mmを返した。上下幅は約0.0000000060 mm。Linuxの実行ファイルで逆向き・保存・再読込を確認。適用範囲はこの型の弧長だけで、距離から点を取る機能やWindows実機の検証ではない。
- **[格子点への吸着 #676](https://github.com/07egta/NODES/issues/676)。** 背景の格子表示と別に「吸着 ON/OFF」をキャンバスへ表示する試作。実アプリの入力テストで、クリックとCtrl+Shift+Gの状態が一致し、背景の格子を隠したままドラッグ解除で格子点へ吸着することを確認。PR化前。その他の設定・操作は課題を開いたままにする。

### 15:48 回の検証（12/3 JST）

- **[複数出力 #202](https://github.com/07egta/NODES/issues/202):** 1個の振り分けノードに実験用A/Bを設け、保存済みv2作品をLinuxのCLIで読み取り。別々の下流に配線したA/Bの値・枝の順・空の枝、片側だけの再配線、保存ファイル不変、無効な端子・循環・タイムアウト・スクリプト拒否を検証。実行テスト2件成功。従来v1の単一出力は変更なし。GUI、正式配布版、Grasshopper完全互換ではない。
- **B-repの体積を区間で示す試作:** 現在の形状から条件を満たす、閉じた一様押し出しだけを判定。穴をわずかに広げたときの約0.000754 mm³の差で区間が重ならないことと、別途回転・STEP再読込した形状が解析値を含むことを確認。Linuxの核テスト7件成功。従来の体積測定を置き換えず、曲面や開いた形状は未対応のまま。
- **[格子点への吸着 #676](https://github.com/07egta/NODES/issues/676):** 吸着表示の幅を固定。850×820と1200×820、Easy/Advancedの4条件で、ウィンドウが安定した後のON/OFF操作でキャンバス位置が飛ばないことを検証。フォーカスしたLinuxアプリテスト14件成功。実機・GUI配布前。

### 15:59 回の検証（12/3 JST）

- **極端に狭いノット区間でのNURBS弧長バグ:** `736c5cf` の正式Linux版で、1段階しか離れていないノットの保存作品は約147兆 mm／逆向きは約144兆 mmを返した。試作は元の制御点と重みから長さをはさみ、向きによらず約120.029984207 mm。1・2・16・32段階の間隔、保存・再読込、証明できない別件の拒否と既存ファイルの保全をLinuxの実行ファイルで検証（6件成功）。限定した二次の全区間の測長だけで、距離から位置を取る機能やWindowsの配布には未反映。
- **[複数出力 #202](https://github.com/07egta/NODES/issues/202) の読み取り専用画面:** A/Bの独立した接続先を表示し、操作したときだけ安全な評価を実行。Linux実アプリのUIテストでA=[1,3]、B=[2,4]を確認。v1とv2の元ファイルは両方とも不変。既存キャンバスでの編集や配布には未反映。
- **正式CI:** `736c5cf` のLinux 1,760件成功。#730はLinux 1,768件成功、#731は1,761件成功、いずれも失敗0。各正式ZIPをソース番号・チェックサムで照合。3件ともWindowsは進行中。

### 16:08 回の検証（12/3 JST）

- **[NURBS弧長の安全策 #732](https://github.com/07egta/NODES/pull/732) をドラフト公開。** 誤った巨大な値を返す幅の狭い全ノット区間を、積分前に拒否。依存追加なし。別の調査では、64段階幅でも逆向きだけ約1.56兆 mmを成功として返す例があり、制御多角形を使う独立の上限チェックで拒否できることを確認。正しい値を算出する試作とは分離している。
- **[Boolean速度 #729](https://github.com/07egta/NODES/pull/729) の再計測。** 最新main `736c5cf` と正式Linux候補 `2918c8c` を同じCPUで比較。円柱貫通穴のグラフ中央値412.1→173.2 ms、再試行403.2→168.0 ms。別に6件のBooleanと9件の関連処理で、再読込・結果等の一致を確認。この作品での測定で、Windowsや一般のBoolean速度ではない。
- **独立出力と吸着の操作試験。** `side` に実際に配線した数値を切り替え、一つの旧出力だけが変わることを確認。A/Bと双方の接続先は値・枝・キャッシュを維持した。Linuxの実行テスト3件成功。また吸着ONでもCtrlを押してノードを離すとその操作だけ吸着を解除。マウスイベントとフレームの最終状態が異なる場合も解除時の状態を使用。Linuxの実アプリ重点14件成功。どちらも試作で未統合。

### 16:23 回の検証（12/3 JST）

- **[#729](https://github.com/07egta/NODES/pull/729) の偏心円柱での検証。** 同じ正式Linux版 `736c5cf` と `2918c8c` で、横から一部切る例の全グラフ中央値が 334.7→124.0 ms、再試行 323.7→122.5 ms。離した例は 245.7→109.5 / 242.3→111.4 ms、接する例は 260.7→113.4 / 233.3→108.7 ms。各例 A/A 12組、交互順のA/B 12組×2。評価結果と3例のSTLは新旧で同一。Windowsや他形状の速度・精度を保証するものではない。
- **[複数出力 #202](https://github.com/07egta/NODES/issues/202) の試作画面。** 計算結果の到着と「中止」の確定が同じフレームでも、中止が優先されるよう修正。実際のポインタ操作で修正前の失敗と修正後の成功を確認。枝の表示では極端な値を短い指数表記にし、丸めず元のビット値まで復元できることを確認。Linuxの対象アプリテスト4件成功、未統合。
- #729・#730・#731のWindows全ターゲットテストは通過。配布ビルド中のため、対象ZIPとソースの一致を確認してから統合へ進める。

### 16:36 回の検証（12/3 JST）

- **[XYZ一括取り出し #730](https://github.com/07egta/NODES/pull/730) を main に統合。** 通常キューの統合 `0eaae23` は Linux・Windows で検証済みの候補と全ソースが一致。新しい main の[配布チェック](https://github.com/07egta/NODES/actions/runs/47059120919) は進行中。
- **ひとつ前の main `736c5cf` の[Windows ZIP](https://github.com/07egta/NODES/actions/runs/47050207184/artifacts/15696860010) を照合。** Windows 自動テスト 1,756 件成功、0 失敗・23 スキップ。同梱1,020ファイル、ソース番号、Windows x64バイナリ、CI上の展開済みCLIを確認。これはXYZ統合前の版で、実機のGUIは未検証。
- **[#729](https://github.com/07egta/NODES/pull/729) は旧ベースで両OS通過後、新mainへ追従。** 変更2ファイルの内容は維持。旧候補のWindowsは1,758件成功、失敗0でZIPを照合。新しい[正式CI](https://github.com/07egta/NODES/actions/runs/47059330112) を開始、未統合。
- **精度・互換の追加検証。** [#732](https://github.com/07egta/NODES/pull/732) の旧ベースの正式Linux版で弧長の過大値を拒否し、上書きを防ぐ3件を再実行して成功。[#731](https://github.com/07egta/NODES/pull/731) の関連試作は細い穴つき球をSTEPへ書き出して再読込。閉じたB-repとして戻り、表示修復なしのB-repを使う対照と体積・範囲が一致。追加試験はLinuxの作業用ビルドに限る。
- **複数出力の試作で、一方の線だけを外して保存・再読込。** 他方と従来出力の値は不変で、すでにつなぎ替えた線の誤削除も拒否。対象ライブラリ6件成功。既存エディタへの統合前。

### 16:45 回の検証（12/3 JST）

- **接触していない箱のBooleanを省略する試作。** 軸に沿った閉じた箱同士で隙間を確認できる場合のみ、従来のサンプリングを省略。作業用の同条件Linuxカーネル比較では、離れた10 mm角の箱を切る中央値が 2.45→0.032 ms、再試行は 2.59→0.034 ms。遠方へ移動した例も改善。接触・微小な隙間・重なり・曲面は対象外。7例で結果が一致し、立体がある例の保存データもバイト一致。この数値はCAD全体やWindowsの速度ではなく、未公開の試作。
- **[複数出力 #202](https://github.com/07egta/NODES/issues/202) の配線確認。** 同名の接続先でも、A/Bのどの端子からどのノード・入力へつながるかを表示。マウスとキーボードで選択を確認し、表示だけでは計算・編集・保存をしないことをLinuxの対象UIテスト7件で検証。通常のキャンバスには未反映。
- **統合の続き。** [#729](https://github.com/07egta/NODES/pull/729) の新しい候補 `de11ce4` と現行main `0eaae23` は正式検証を進行中。[#731](https://github.com/07egta/NODES/pull/731) のSTEP試験は専用テストとして準備し、初回の作業用テストを通過。統合時に対象ソースで再検証する。

### 16:55 回の検証（12/3 JST）

- **離れた箱のBooleanを、アプリのCLIでも比較。** main `0eaae23` のソース1,716ファイルを照合し、同じLinuxビルド条件でカーネルの差だけを比較。工具が当たらない差分を12回つないだ作品は、グラフの中央値が 50.9→19.5 ms と 50.9→19.6 ms。A/A 24組と交互順のA/B 24組×2。離れた例、接触、ごく小さい隙間、重なりの4作品で、保存・再読込したプロジェクトと書き出したSTLが新旧で一致。閉じた12三角形、向き、体積を別の試験で確認。作業用ビルドの結果で、Windows実機や一般形状の測定ではない。
- **丸め誤差の余裕を検証。** 箱の 3/32 mm の隙間は原点では短縮の対象になり、極端に離れた座標では従来の処理に戻る。より広い 1/8 mm の隙間は同じ座標でも条件を満たす。核テスト2件成功。テスト用の座標で、デスクトップの通常入力範囲ではない。
- **複数出力の読み取り専用画面。** 560×400、同じ長い日本語名の2ノードでも、A/Bと接続先ID・入力名は省略せず表示。「選択を解除」の後は元の接続先へキーボードフォーカスを戻す。実アプリの画面テスト8件成功。未統合。

### 17:05 回の検証（12/3 JST）

- **B-rep体積の増減を区間で確認する試作。** 一様に押し出した対応形状だけを測る `compare-prisms` を追加。20×20×10 mmの穴あき箱を使い、わずかな半径変更による体積減少と逆順での増加を、理論値を含む区間として確認。区間が重なれば増減は判定しない。接する円柱を少し重ねると従来計測が約0.016657 mm³の増加を返す例も再現したが、この試作は同例を対象外とし、数値を返さない。保存作品の再読込・非変更を含む4件成功。未統合、従来計測は変更していない。
- **読み取り専用の複数出力画面。** 長い名前ではタイトルよりA/B・ノードIDを先に表示。560×400でも配線を選ぶ前や解除した後に両方の出力を見分けられることを確認。対象UIテスト8件成功。
- **[#729](https://github.com/07egta/NODES/pull/729) の現行ベース。** `de11ce4` のLinux 1,770件成功、失敗0・スキップ23。正式CLIのバイトは前回計測版と一致。現行正式Linux版でBoolean6例と関連処理9例を照合し、フィレットのみSTLの三角形順が異なるが向きと内容は一致。Windows正式検証は進行中。

### 17:17 回の検証（12/3 JST）

- **現行main Windowsの失敗箇所を特定し、[修正 #734](https://github.com/07egta/NODES/pull/734) を提出。** [Check 47059120919](https://github.com/07egta/NODES/actions/runs/47059120919) の失敗は、弧長を評価する前の一時フォルダー名の衝突（Windows OS 183）。元の弧長テスト・値の条件・製品コードは変更せず、同じ時刻でも別のフォルダーを排他的に作成する。固定時刻、既存パス、8並列の回帰を含め3件成功。現行正式Linux CLIで20回繰り返し失敗0。候補 `491b8e9` の[正式Check](https://github.com/07egta/NODES/actions/runs/47064606583) は進行中。#729は統合せず、先に配布ビルドの詰まりを解く。
- **[#732](https://github.com/07egta/NODES/pull/732) の旧ベース候補を照合。** Linux 1,763件、Windows 1,759件、どちらも失敗0・無視23。弧長の3回帰を確認し、Windows ZIPの1,020ファイルと候補のソースを照合。これは現行mainのZIPではない。別のショートノット試験にも同じ一時フォルダー対策を準備、ローカル4件成功。
- **3D プレビューの視点を探しやすくする試作。** 詳細設定を閉じたまま上・前・横・斜めへ切替。Linuxの実アプリのヘッドレス操作で、幅360・560の画面でマウスとキーボードを確認。作品の内容やノード選択を変えない。未統合。

### 17:25 回の検証（12/3 JST）

- **B-repの体積範囲を「値を見る」から確認する試作。** 通常の体積は「概算」と表示。専用ボタンで対応する形状だけを測定し、箱では真の1,000 mm³を含む区間、球では「対象外」を表示した。別の形状に移ると古い範囲を表示しない。Linuxの値表示・実UIテスト11件成功。元の作品や従来の体積計算は変更しない。未統合。
- **細長い形状の視点切替でカメラがめり込む問題を防ぐ試作。** 安全な透視視点から切り替える際、新しい角度で近づきすぎるときだけ必要な分ズームを引く。注視点を維持し、正投影・余裕のある視点・既に意図的に寄った視点には適用しない。実際のプレビュー入力とカメラを使い、ビューポート20件成功。未統合。
- **Windowsの統合順は維持。** [一時フォルダー衝突修正 #734](https://github.com/07egta/NODES/pull/734) はLinux自動検証が進行中。[Boolean #729](https://github.com/07egta/NODES/pull/729) は同じmainでWindowsの全ターゲットテストを終え、配布ビルド中。#734の確認を優先し、#729を先に統合していない。

### 17:35 回の検証（12/3 JST）

- **[Boolean高速化 #729](https://github.com/07egta/NODES/pull/729) の正式Windows配布候補を照合。** 現行 `0eaae23` 上の候補 `de11ce4` はLinux 1,770件・Windows 1,766件成功、両方失敗0・スキップ23。フィレットの保存・再読込試験も成功。[Windows ZIP](https://github.com/07egta/NODES/actions/runs/47059330112/artifacts/15699373967) のソース番号、内外チェックサム、1,020ファイル、同梱x64バイナリ、CIでの展開後CLIを確認。実機は未検証。先に [#734](https://github.com/07egta/NODES/pull/734) の検証・統合を進めるため#729はドラフトのまま。
- **同じ一覧のB-rep同士で体積差を表示する試作。** 「値を見る」で確認済みの範囲を基準にすると、もう一つの対応形状の差（現在−基準）を区間で表示。0を含めば増減は判定せず、対象外には数値を出さない。別の一覧を開くと基準を解除。CLIとUIで丸めの安全策を共通化し、Linuxで計算3件・CLI4件・画面と既存機能39件が成功。未統合。

### 17:47 回の検証（12/3 JST）

- **狭いノット区間の逆向きNURBS弧長が回復する試作。** 64段階幅の保存作品では、以前の候補が約1.56兆 mmを誤って返した。制御多角形を使う上限確認と、対応する有理二次曲線の別計算を組み合わせ、120.02998420723887 mmを返し、保存・再読込でも同じ数値を確認。関連CLIテスト7件成功。Linuxの作業用ビルドの限定例で、一般の弧長を保証したり既存PRをマージしたりしていない。
- **B-repを並べるだけでは概算体積を計算しない。** 従来の概算はボタンで同じ方法を実行し、確認済みの体積範囲と区別。6形状の一覧・プレビューを同一条件のLinuxヘッドレスUIで比較。24回ずつ順を入れ替えた2組で、一覧UI処理の中央値 161.7→0.154 ms と149.4→0.128 ms。新しい描画でカーネルのメッシュ処理計測が全回0。描画実機のFPSや一般作品の速度ではない。範囲の基準が古い計算から復活しないことも検証。対象16件成功、未統合。
- **[#734](https://github.com/07egta/NODES/pull/734) の正式Linux版を照合。** 候補 `491b8e9` は1,769件成功・失敗0・スキップ23。公式ZIPのソースと同梱CLIを照合し、新旧3つの対象試験を再実行して成功。Windowsは進行中。

### 17:57 回の検証（12/3 JST）

- **NURBS弧長の前回の修正候補を84条件で確認。** 同じ有理二次曲線に対し、ノット間隔14通り、順・逆、元位置・剛体変換・1/4縮尺で比較。正式Linux版（修正前）は誤った数値24件、拒否60件。作業用Linux版は全84件で独立した多倍長数値積分との絶対差が 0.000000001 mm 未満。64段階幅の6条件は保存・再読込でもビット一致。この曲線族の結果で、一般のNURBS精度を保証するものではない。
- **B-rep値ビューの操作を対象に結び付けた。** 10 mm立方体の「概算体積」を押してから、同じ位置に出る別出力の20 mm立方体に切り替えると旧方式では別の形を計っていた。修正後は開始せず、改めてクリックすれば 8,000 mm³。同じ形状を共有していても別のノードや計算版に基準を持ち越さない。LinuxのUIテスト17件成功。Formsの辺ループは無効時の理由を日本語で表示する別の修正を加え、100/150/200%表示とEnterを含む10件成功。
- **複数出力の試作。** 保存ファイルを開き直して別の点のZ配線を追加・編集したとき、既存X側の値が保たれ、再計算も発生しないテストを追加（旧版は余分な再計算で失敗、修正版成功）。デスクトップのネイティブ多出力は別作業。
- **[Boolean #729](https://github.com/07egta/NODES/pull/729)** の公式同一ベースLinux版で、接触境界を含む追加25モデルの評価結果が同じだった。今回の変更は未統合。先に [#734](https://github.com/07egta/NODES/pull/734) のWindows CIを確認する。

### 18:08 回の検証（12/3 JST）

- **STEPの再読み込みで開いた表示メッシュを修正。** 細い穴を持つ球のBoolean結果をSTEPに出すと形状本体は正常に復元されたが、通常の表示メッシュに隙間が生じた。原点とX±65,536 mmの3件で再現。対応する小さな閉じた形状だけ、面を変えずに表示を細かく作り直し、閉じ方・体積・境界を検証。修正後は3件とも閉じた表示で、厳密形状のバイトは変更なし。従来のSTEP・IGES関連16件も通過。作業用Linuxビルド、本流には未統合。
- **Formsと値ビュー。** 「辺」をクリック後、Tab 3回で「辺ループを選択」に移動し、Enterで一度だけ実行。右側・別ウィンドウの値ビューは、出力を切り替えた際に以前の形状の操作を持ち越さない。マウス押下中に選択が一往復する場合、Enterと切替が同じフレームの場合も確認。Formsと組み合わせたLinux UIテスト28件成功、Windows実機未検証。
- **複数出力の実験フォーマット。** Zを使う加算結果を81に固定し、保存・再読込後に上流のZを変更しても81のまま、解除すると本来の69に更新することを現行ライブラリで確認。既存デスクトップのネイティブ多出力実装ではない。NURBSの84条件も実CLI回帰テストへ追加、関連8件成功。
- **[#734](https://github.com/07egta/NODES/pull/734)** の正式Windows全ターゲットテスト工程は成功。配布ビルドが終わるまでドラフトのまま。

### 18:18 回の検証（12/3 JST）

- **狭いノット区間のNURBS弧長を、対応する二次曲線でも修正。** 保存されたノットや制御点を変えず、弧長の計算だけを0〜1の区間で行う。以前の候補が返した17.744270 mmは17.691494711 mmに。3曲線×8区間×順逆の48条件で独立積分との差は最大約1.8×10⁻¹¹ mm。別の極端な重みを含む126条件では、対応外の40条件は引き続き拒否し、誤った数値を返したものはなかった（判定許容差は max(1e-8 mm, 値の1e-7)）。既存を含むCLI回帰9件成功。逆算機能は対象外。
- **STEP組立の表示補修に予算ガード。** 全部品の通常表示を確保してから任意の補修を行い、三角形・頂点どちらかの上限を超える場合は元の表示を保持。厳密形状を変えない検証、原点・±65,536 mmでの閉じた表示、既存STEP/IGESも含め22件成功。別試作で面・稜線数の再計算を省き、64箱の複合体（384面・768稜線）と固定した箱の実ファイル再読込で値が一致した。
- **操作と配線の修正。** Formsで日本語IME処理と同時のEnterを辺ループ等に渡さず、後続の通常Enterとマウスは動作（11件、Linuxの合成入力）。実験用v2では点と型付き配線を同時に削除し、別ノードの固定値は保持。保存・再読込とスナップショット復元で元のZ値まで確認（6件）。
- **[Boolean #729](https://github.com/07egta/NODES/pull/729)** の同一ベース公式Linux版で、箱12条件と曲面空洞2条件を追加比較し同じ評価。極小すき間の空洞は短い実行制限でタイムアウト差が出たが、両方の計算完了後は一致。今回の修正は未統合。

### 18:58 までの検証（12/3 JST）

- **[#734](https://github.com/07egta/NODES/pull/734) をmainへ統合。** Windows並列テスト用のフォルダー衝突を修正。候補のLinux 1,769件、Windows 1,765件が成功し、両方失敗0・スキップ23。Windows ZIPはソース、チェックサム、1,020ファイルを独立照合。実機の起動・IMEは未検証。
- **[Boolean高速化 #729](https://github.com/07egta/NODES/pull/729) を新mainで再検証。** 正式Linux 1,771件成功、失敗0・スキップ23。新mainと候補の配布CLIはいずれも前回の測定に使った版とバイト一致。フィレットの保存・再読込回帰も成功。Windowsはテスト中。別の薄い切り込みで従来体積が増加と出る問題を確認し、円弧形状が前提を満たす場合向けの区間計算を独立計算72条件で照合。実形状の適用判定は未接続で、体積結果は未変更。
- **[Forms #735](https://github.com/07egta/NODES/pull/735) をドラフト公開。** Tabの操作順と辺ループの案内を改善し、日本語変換中のEnterで操作が発火しないことをLinux UI 11件で確認。別の作業版では、出力切替で古い数値コピーが成立せず、点の負のゼロ・最小の非ゼロ値・最大有限値がビット単位でコピーできた。大きなデータのホバーも表示を4枝に絞り、32,768枝のLinux組版で中央値1.32–1.46→0.017 ms。フレーム全体の速度ではない。
- **STEPと分割。** 開いた面のSTEP書き出しを拒否し、有効な既存ファイルを上書きしないことを保存入口で確認。対応する二次NURBSでは等弧長・指定長さの分割点を返し、順逆、閉曲線の継ぎ目、保存・再読込を含むCLI 11件が成功。実験中の型付き配線は、同じ接続の再設定で保存順を変えず、古い操作が別出力の配線を上書きしない。これらは未統合。

### 19:18 回の検証（12/3 JST）

- **現行mainの[正式Windows ZIP](https://github.com/07egta/NODES/actions/runs/47076268461/artifacts/15706409192) を照合。** Linux・Windows CIが成功し、Windows配布のソースと1,020ファイルを確認。STEPの試作はこの版に入っていない。
- **開いたSTEP面の往復を作業版で検証。** 開いた面は閉じたソリッドと別のSTEP表現で書き出す。箱から1面を外した5面・500 mm²のシートは、NODES再読込・固定保存・元STEPなしの再読込でも開いたまま。Open CASCADEでも有効な5面・立体0個と確認。閉じた箱との混在は11面・立体1個として読めた。壊れたリストや、一部を紛失したファイルは引き続き拒否。アプリ入口、既存STEP/IGESを含む22件成功、未統合。
- **値ビューの説明を整理。** 概算の体積には誤差範囲が付かず、確かな範囲は対応形状だけで使えると表示。球で概算は表示、体積範囲は対象外になることを確認。操作案内も「値を見る」に統一した。LinuxのUI関連22件成功。
- **試作の型付き配線履歴。** 別の編集セッション、Undoで元に戻った後の古い操作、保存上限を超えた操作を拒否し、無効操作はRedoを消さない。履歴の条件を実データで検証。現行デスクトップのUndoとは別。

### 19:38 回の検証（12/3 JST）

- **[Boolean高速化 #729](https://github.com/07egta/NODES/pull/729) をmainへ統合。** [候補CI](https://github.com/07egta/NODES/actions/runs/47076457417) はLinux 1,771件・Windows 1,767件が成功、失敗0。Windows ZIPの1,020ファイルを照合し、検証候補と統合後のソースツリーが一致することを確認。Linux配布版で円柱を貫通させる一例はグラフ全体の中央値が約407→171 ms。測定した出力は同じ。微小な重なりの体積誤差は別件で、Windows実機での速度は未検証。
- **[Undo・保存の修正 #736](https://github.com/07egta/NODES/pull/736) をドラフト公開。** 同じフレームのUndo・保存でディスクに古い内容が残る問題を直し、再読込、直前のバックアップ、同じパスを開き直す場合もテスト。正式CIが実行中。
- **STEP・複数出力は作業版で検証。** 明示的に表裏を指定した開いた面を、向きを保ってSTEP再読込できた。複数出力の読み取り専用ビューアは、表示上限でも接続済みの端子を優先し、16,383ノードで未接続出力のために計算を拒否しないことを確認。いずれもmainには未統合。

### 20:35 回の検証（12/3 JST）

- **[Undoと保存 #736](https://github.com/07egta/NODES/pull/736) をmainへ統合。** Undoと保存が同じ入力フレームに入っても、戻した内容を書き込み、前の状態をバックアップに残す。再読込と同じパスの作品切替もテストした。統合したソースと同じ候補の正式CIはLinux 1,772件・Windows 1,768件成功、両方で失敗0・無視23。Windows ZIPの1,020ファイルを独立照合。統合後のmain名義の配布物は別CIで検証中。
- **[STEPの開いた面 #737](https://github.com/07egta/NODES/pull/737)** は正式Linux 1,780件成功。シートの表裏、円筒面や穴あき面、閉じた立体との混在、壊れた読み込みの拒否を確認。Windowsは検証中。全周の円筒面を別CADが一面で書き出す場合も、別の作業版で往復に成功。後者はまだPRに含まない。
- **[表示と印刷可否 #738](https://github.com/07egta/NODES/pull/738)** では表示メッシュの概算と、実際に印刷できるかを区別。書き出し対象外の大きな形状が同じ画面にあるときも、造形台の判定対象を明示する。GUI 17件の作業版確認後、正式CIを実行中。

## 2026-12-04（日本時間）

### 21:22 時点の検証

- **[統合 #779](https://github.com/07egta/NODES/pull/779):** 対応するNURBSの長さ、原点から離れた位置での微小なBoolean交差、点・ベクトルの試験形式での複数出力、日本語の画面案内をmainへ統合。[main 199679b の Check](https://github.com/07egta/NODES/actions/runs/47328124662) はLinux 1,911件成功、0件失敗、23件無視。同梱CLIの起動とカタログも確認。main名義のWindowsは検証中。[#779のWindows試用版](https://github.com/07egta/NODES/actions/runs/47318416739/artifacts/15836824980) は同じソースツリーを使用し、Windows CI 1,907件成功、失敗0。実機GUI・Intel Arcは未確認。
- **[逆順入力の交差 #781](https://github.com/07egta/NODES/pull/781):** 原点から離れた2配置の候補で丸いカッターを先につないでも閉じた5面の交差が残り、順方向と同じ体積が保存・再読込後も保たれた。接触・隙間の12ケースは引き続き拒否。旧基点の [候補 60043625](https://github.com/07egta/NODES/actions/runs/47322939897) はLinux 1,912件、Windows 1,908件成功、失敗0。Windows ZIPの1,022ファイルと同梱CLIを照合。現行mainを基点にした [候補 817f6dd](https://github.com/07egta/NODES/actions/runs/47332509836) を別途検証中。原点付近の逆順は未修正。
- **[STEPの案内 #765](https://github.com/07egta/NODES/pull/765):** ファイル内の部品名が単位矛盾の文言を含んでも、単位変更を誤って案内しないよう判定を限定。正常な立体が一部に残るファイルも、別の立体の単位が矛盾する場合は読み込み全体を拒否するテストを追加。[現候補 c300cc8](https://github.com/07egta/NODES/actions/runs/47333488041) の検証待ち。main未反映。

## 2026-12-05（日本時間）

### 00:30 時点の検証

- **[逆順入力の交差 #781](https://github.com/07egta/NODES/pull/781):** mainの統合コミット `30f970d` と[候補CI](https://github.com/07egta/NODES/actions/runs/47332509836) のソースツリーを照合。同じソース内容の候補でLinux 1,912件・Windows 1,908件が成功、失敗0。公式Linuxバイナリの追加検証では遠い座標で逆順交差が残り、接触・すき間は引き続き拒否。原点付近で逆順が空になる別条件は未修正。
- **[複数面シェル #791](https://github.com/07egta/NODES/pull/791):** `f3132ec` 名義のLinux配布CLIで、上面と右上の面取りだけを指定して保存・再読込・STL書き出しすると、指定面に隣接する +X/+Y の外壁が約49,990 mm²から各26.76 mm²に減るのを確認。0.025 mm厚で体積は約27,498.76 mm³、意図した開口なら約29,996.98 mm³。面番号を直接使う修正候補 `e52facfc` は[CI](https://github.com/07egta/NODES/actions/runs/47364898258)で検証中。未統合。
- **[配線を保存せずに閉じる操作 #786](https://github.com/07egta/NODES/pull/786):** `f3132ec` 基準の[候補CI](https://github.com/07egta/NODES/actions/runs/47361977556)でLinux 1,960件成功・失敗0、確認の回帰2件も成功。Windowsと最新main基準の検証は別。実機GUI・日本語IMEは未検証。

### 04:50 時点の検証（12/5 JST）

- **[複数面シェル #791](https://github.com/07egta/NODES/pull/791) をmainへ統合。** [統合コミット de16860](https://github.com/07egta/NODES/commit/de1686034fefaf34c959a2759cdadfeec921c182) と[候補CI](https://github.com/07egta/NODES/actions/runs/47402178780) のソースツリーは一致。CIはWindows 2,014件、Linux 2,018件が成功、いずれも失敗0・無視23。[同じソースツリーのWindows試用版](https://github.com/07egta/NODES/actions/runs/47402178780/artifacts/15883345178) は元のコミットと1,026ファイルのハッシュを照合した。
- **薄い面取りの追加試験。** 旧mainで隣の外壁が約49,990 mm²から約26.76 mm²に縮んだ16ケースを修正版Linux同梱CLIで試し、隣の壁が残ることを確認。下側の8ケースでは保存・再読込とSTLの閉じ方を検証した。開口が残らない厚さでは拒否し、既存の保存先を書き換えない。Windows実機のGUI・IME、プリンターでの造形、曲面一般は未検証。

### 06:00 時点の検証（12/5 JST）

- **[相互トリム #794](https://github.com/07egta/NODES/pull/794) をmainへ統合。** 交差が浅く切断位置を確定できないとき、切っていない面を成功として返さず、日本語で理由を示す。[候補CI](https://github.com/07egta/NODES/actions/runs/47412908260) と[統合コミット 5a3ba42](https://github.com/07egta/NODES/commit/5a3ba42716eca6ee67b29aa9a5d7769f002e5292) のソースツリーは一致。Windows 2,015件、Linux 2,019件が成功、失敗0。[同じソースツリーのWindows試用版](https://github.com/07egta/NODES/actions/runs/47412908260/artifacts/15888647801) の1,026ファイルを照合した。
- **Linux同梱CLIで9ケースを追加確認。** 通常の分割と有効な接触の4ケースは、保存・再読込後も面積と開いた面を保持。浅すぎる交差、残らない側の指定、小さな正のすき間の5ケースは拒否し、失敗した保存操作で既存ファイルを上書きしない。曲面全般とWindows実機GUIは未検証。

### 07:10 時点の検証（12/5 JST）

- **[STEPの読み込み案内 #765](https://github.com/07egta/NODES/pull/765) をmainへ統合。** 本当に単位指定が矛盾している場合だけ、元CADで単位を確認して再書き出しするよう日本語で案内する。別エラーの部品名に矛盾に関する文言があっても誤案内しない。[候補CI](https://github.com/07egta/NODES/actions/runs/47424698595) と[統合コミット bc63d74](https://github.com/07egta/NODES/commit/bc63d7455551628077b8a14c3470e5381c6ca786) のソースツリーは一致。Linux 2,024件、Windows 2,020件が成功、失敗0・無視23。[同じソースのWindows試用版](https://github.com/07egta/NODES/actions/runs/47424698595/artifacts/15893981003) を1,026ファイルまで照合した。CLIのSTEP入力は意図的に制限される。Windows実機GUIは未検証。

### 08:10 時点の検証（12/5 JST）

- **[試験版配線エディタの終了確認 #786](https://github.com/07egta/NODES/pull/786) をmainへ統合。** 未保存の配線がある状態で閉じる操作は確認を出す。保存コピーに失敗した場合は編集を残し、配線の切断を確定しようとした同じ操作フレームで閉じる要求が届いた場合も検証した。[候補CI](https://github.com/07egta/NODES/actions/runs/47435997836) のLinux 2,026件・Windows 2,022件が成功、失敗0。統合コミット `399110e` と候補のソースツリーは一致。[同じソースのWindows試用版](https://github.com/07egta/NODES/actions/runs/47435997836/artifacts/15896999787) の1,026ファイルを照合。通常のキャンバスの編集機能とは別で、実機GUIとIMEは未検証。

### 09:20 時点の検証（12/5 JST）

- **[曲線長テストの一時フォルダー競合修正 #799](https://github.com/07egta/NODES/pull/799) をmainへ統合。** Windows CI が計算前に同名のフォルダーで失敗することがあった。並行して同じ時刻で作成しても試験先を分け、既存ファイルを保つ回帰テストを追加した。曲線計算や許容誤差は未変更。[候補CI](https://github.com/07egta/NODES/actions/runs/47444859056) と[統合コミット `53e5c9a`](https://github.com/07egta/NODES/commit/53e5c9a47afafa3349f781a8a8bd2937b0d7b7af) のソースツリーは同一。Linux 2,027件、Windows 2,023件成功、失敗0・無視23。[同一ソースのWindows ZIP](https://github.com/07egta/NODES/actions/runs/47444859056/artifacts/15903296126) はSHA-256、コミット、1,026ファイルのCRC、x64実行形式を確認。実機GUI、IMEは未検証。次はmainの統合後CIと、通常キャンバスで閉じる確認がコマンドパレットより優先されることを検証する。

### 10:20 時点の検証（12/5 JST）

- [統合後のmainのCI](https://github.com/07egta/NODES/actions/runs/47453808851) もLinux 2,027件、Windows 2,023件に合格、失敗0。[mainのWindows ZIP](https://github.com/07egta/NODES/actions/runs/47453808851/artifacts/15906810087) のSHA-256、コミット、1,026ファイルのCRC、x64実行形式を照合した。Linux同梱CLIでは、高い重み差を持つ曲線の長さが逆向きと再読込で同一となり、未対応の弧長の中点計算は保存済みファイルを上書きせず拒否された。
- **原点に置いた円柱の体積を同じLinux配布版で再測定。** 半径5 mm・高さ10 mmでは解析値785.3981633974483 mm³に対し、785.3095405426548 mm³を表示。半径1 mm・高さ2 mm、半径2 mm・高さ4 mmも同方向のずれがあり、3件とも再読込前後の値は一致した。現行mainのベースラインのみ。[#752](https://github.com/07egta/NODES/pull/752) の原点近くの精度改善は、現行mainとの組み合わせで未検証。遠い位置の微小Booleanと接触・隙間の拒否が退行しないことを、同じ候補で検証する。

### 10:40 時点の検証（12/5 JST）

- **[閉じる確認のキー操作 #802](https://github.com/07egta/NODES/pull/802) をmainへ統合。** 通常の編集画面で作品に未保存の変更があるとき、コマンドパレットが前に出たままでも閉じる確認が優先される。表示済みのパレット、同じ操作フレームの Ctrl+Shift+P、元の作品ファイルが変わらないことをeguiテストで確認した。[候補CI](https://github.com/07egta/NODES/actions/runs/47456050882) と[統合コミット `3c6fd6c`](https://github.com/07egta/NODES/commit/3c6fd6cb7da294e9d334f7e76f23924d1ad5be79) は同じソースツリー。Linux 2,028件、Windows 2,024件成功、失敗0・無視23。[Windows試用版](https://github.com/07egta/NODES/actions/runs/47456050882/artifacts/15908500479) はSHA-256、コミット、1,026ファイルのCRC、x64実行形式を照合した。Windows実機とIMEは未検証。次は円柱体積改善の候補で現行mainとの組み合わせを検証する。

### 11:30 時点の検証（12/5 JST）

- **[円柱体積の改善 #811](https://github.com/07egta/NODES/pull/811) のLinux候補を実測。** [候補CI](https://github.com/07egta/NODES/actions/runs/47464817899) の合成コミット `f2e6cc22fb290b9efb40430af6e5760561d5de0a` で、半径5 mm・高さ10 mmの原点円柱は785.3981633974088 mm³。理論値との差は現行mainの約0.0886 mm³から約4×10⁻¹¹ mm³になった。ほか2サイズも改善。3例とも保存・再読込で値が変わらず、元ファイルは未変更。Linux 2,029件成功、失敗0・無視23。Windowsは検証中で未統合。
- **偏心カットでは体積差が残る。** 半径1 mmの工具を(3, 3, −1) mmへ移動した貫通カットは、理論756.361954844484 mm³に対し、現行main 756.3420237321643 mm³、候補756.3420237321648 mm³。いずれも再読込後も同じ値。これは円柱自体の改善で、Boolean後の測定精度が改善した証拠ではない。次は通常CIに含まれないカーネル専用テストを実行対象にする。

### 13:10 時点の検証（12/5 JST）

- **[円柱の体積修正 #811](https://github.com/07egta/NODES/pull/811) をmainへ統合。** [最終候補CI](https://github.com/07egta/NODES/actions/runs/47471767399) と[統合コミット `b2c30f4`](https://github.com/07egta/NODES/commit/b2c30f4158cfa26886f510cc048c4b7b2d4c7b08) のソースツリーは同一。Linux 2,033件、Windows 2,029件成功、失敗0・無視23。反転後の面の向き・履歴・保存再読込、同じ貫通カットでの旧新比較、STEP再読込後の閉じた形状を両OSで確認した。STEP再読込後の体積精度までは確認していない。
- [Windows試用版](https://github.com/07egta/NODES/actions/runs/47471767399/artifacts/15913883716) はSHA-256、ビルドのコミット、1,026ファイルのCRC、x64実行形式を照合。偏心カット後の約0.020 mm³の誤差、Windows実機の操作・IMEは未解決・未検証。次は原点から65,536 mm離れた極小有理曲線で再現した接線方向のずれを修正する。

### 13:50 時点の検証（12/5 JST）

- **[有理NURBSの接線修正 #812](https://github.com/07egta/NODES/pull/812) をLinux配布版で比較。** 原点から65,536 mmの位置にある約0.93 nmの差分を含む極端なケースで、mainの接線は理論の45°から約0.112°ずれた。修正候補は比較した4ケースすべてで45°と一致し、逆向き、保存・再読込、元ファイルの不変性を確認した。許容座標範囲外の3ケースは両版で従来どおり拒否。[候補CI](https://github.com/07egta/NODES/actions/runs/47478153295) はLinux 2,035件成功、失敗0・無視23。Windowsは検証中で未統合。変更は接線の方向計算に限定し、弧長や分割は対象外。
- **[プレビュー警告 #813](https://github.com/07egta/NODES/pull/813)** は、簡略表示中に不正な面や座標の除外が隠れる問題の修正案。回帰テストを追加し、CI待ち。

### 14:30 時点の検証（12/5 JST）

- **[有理NURBSの接線修正 #812](https://github.com/07egta/NODES/pull/812) をmainへ統合。** [統合コミット `f357269`](https://github.com/07egta/NODES/commit/f357269f473b5889cf7508155cb88b95216a256d) と[候補CI](https://github.com/07egta/NODES/actions/runs/47478153295) は同じソースツリー。Linux 2,035件、Windows 2,031件成功、失敗0・無視23。原点から離れた極小曲線の接線、途中のノットを端点にして切り出した曲線の右側微分を回帰テストで確認。[Windows試用版](https://github.com/07egta/NODES/actions/runs/47478153295/artifacts/15916494345) のSHA-256、ビルドのコミット、1,026ファイルのCRC、x64実行形式を照合。Windows実機でのGUI操作は未検証。

### 15:10 時点の検証（12/5 JST）

- **[移動した円柱の体積修正 #814](https://github.com/07egta/NODES/pull/814) を配布版で比較。** 半径5 mm・高さ10 mmの離れた円柱ペアを±512 mm、±16,384 mm、−65,536/+512 mm、−128/+512 mmへ移動。合計体積の理論値 (500π) mm³との差は、統合済みmainの約0.177 mm³から、[Linux候補](https://github.com/07egta/NODES/actions/runs/47485052139/artifacts/15918588515) では全4例で4×10⁻¹⁰ mm³未満になった。元から精度の高い±65,536 mmの値は不変。計8条件で元ファイル・保存再読込・閉じた形状と面数を確認。近接・接触・重なりの3例は合計体積が従来どおりで、Booleanの精度改善ではない。
- [候補CI](https://github.com/07egta/NODES/actions/runs/47485052139) はLinux 2,036件成功、失敗0・無視23。既存の円柱反転・貫通カットの回帰テストも合格。Windows検証中で未統合。

### 15:30 時点の検証（12/5 JST）

- **[3Dプレビューの警告修正 #813](https://github.com/07egta/NODES/pull/813) をmainへ統合。** 表示上限で点や面を間引くときにも、不正な面や座標を除外したことが画面に表示される。6,001点と範囲外1点を使い、実際のビューポートの描画データに両方の説明を含む警告が出ることを確認。[統合コミット `13feb8d`](https://github.com/07egta/NODES/commit/13feb8dea22bb7672fd6128d9fd39fc5dc874f61) と[候補CI](https://github.com/07egta/NODES/actions/runs/47484353106) は同一ソースツリー。Linux 2,036件・Windows 2,032件成功、失敗0・無視23。[Windows試用版](https://github.com/07egta/NODES/actions/runs/47484353106/artifacts/15918983633) はSHA-256、ビルドのコミット、1,026ファイルのCRC、x64実行形式を照合。Windows実機での文字表示やIMEは未検証。

### 16:33 時点の検証（12/5 JST）

- **[離れた円柱の体積修正 #814](https://github.com/07egta/NODES/pull/814) をmainに統合。** [統合コミット `d5666e7`](https://github.com/07egta/NODES/commit/d5666e7c09ac0727244a83fe386387f0d8858343) と[候補CI](https://github.com/07egta/NODES/actions/runs/47489366822) は同一ソースツリー。Linux 2,037件・Windows 2,033件成功、失敗0・無視23。最新mainとのLinux配布版でも、離れた円柱ペアの4条件で誤差を約0.177 mm³から4×10⁻¹⁰ mm³未満に改善。全8条件で保存・再読込、閉鎖、面数を確認。近接・接触・重なりの合計体積は従来どおりで、Booleanの精度改善ではない。[Windows試用版](https://github.com/07egta/NODES/actions/runs/47489366822/artifacts/15921940919) はSHA-256、ビルドのコミット、1,026ファイルのCRC、x64実行形式を照合した。

### 17:03 時点の検証（12/5 JST）

- **[閉じたB-repの体積計算 #816](https://github.com/07egta/NODES/pull/816)** は、閉じた形状の体積を厳密な上下限で保証できる場合に限り、三角形分割を省く。[main `d5666e7`](https://github.com/07egta/NODES/actions/runs/47494606085/artifacts/15922446946) と[候補 `22b307c`](https://github.com/07egta/NODES/actions/runs/47494746195/artifacts/15922239530) のLinux配布版を、各24組・順序交互・単一CPU/Rayon 1で比較。離れた円柱2本の体積ノードは中央値130.9 ms → 5.0 ms、体積中心のグラフ全体は326.8 ms → 60.8 ms。重心・診断も含むグラフ全体は326.7 ms → 194.8 ms。後者では最初の重心計算が三角形分割を引き受けるため、重心ノード単体の時間は増えた。重なる形状の体積は従来経路のまま80.3 ms → 79.3 msで、Boolean演算自体の高速化ではない。
- 両版の3条件で体積・形状プレビュー・重心・診断値が一致し、保存・再読込後も元ファイルと出力は不変。[候補CI](https://github.com/07egta/NODES/actions/runs/47494746195) はLinux 2,039件成功・失敗0・無視23。Windows検証中、main未統合。[3MFメタデータ修正 #815](https://github.com/07egta/NODES/pull/815) も最新候補のLinux 2,040件成功、Windows検証中。両PRはWindowsと現在のmainに対する検証がそろってから統合する。

### 17:15 時点の追加検証（12/5 JST）

- [体積計算の候補 #816](https://github.com/07egta/NODES/pull/816) のLinux配布版 `22b307c` とmain `d5666e7` を、線で接する円柱2本でも比較。両版とも閉じた10面の形状、体積 1570.5705839402808 mm³、重心・診断値は同一で、保存・再読込後も不変。理論値との差約−0.226 mm³は従来から残る。24組の交互測定ではグラフ全体の中央値359 ms → 237 ms。ただし合体ノード単体は候補で約7.5 ms遅く、実行順を変えた比較でも同程度だった。体積計算の改善であり、合体ノードの差は現在のmainに組み直した後に再計測する。

### 17:23 時点の検証（12/5 JST）

- **[円盤の相互トリム修正 #817](https://github.com/07egta/NODES/pull/817)** を提出。現行Linux配布版 `d5666e7` で半径5 mmの円盤同士を勾配2⁻²¹で交差させると、成功扱いなのに両方とも面積約78.532 mm²のまま。原点から移動した4条件でも確認し、原点と最大移動では保存・再読込後も再現。原点の勾配2⁻¹⁰では正しく半分になることを対照で確認した。
- 修正案は、境界頂点の位置だけで交差を証明できる平面同士に限り、浅すぎて切れないときに日本語で知らせる。候補 `466c8d4` の[CI](https://github.com/07egta/NODES/actions/runs/47498684884) は実行中、main未統合。離れた原点でそれより大きい角度でも切断に失敗する別のケースは、この修正の対象外。

### 17:25 時点の検証（12/5 JST）

- **[3MF読み込み修正 #815](https://github.com/07egta/NODES/pull/815) をmainに統合。** [統合コミット `3bb7e29`](https://github.com/07egta/NODES/commit/3bb7e293647e298724041726ae5e49d35111dfc4) と[候補CI](https://github.com/07egta/NODES/actions/runs/47494670029) は同じソースツリー。任意のCoreメタデータを許可しつつ取り込まず、頂点・面・変換・向きは従来のまま。Linux 2,040件、Windows 2,036件成功・失敗0・無視23。両OSで3MF回帰を確認。[Windows試用版](https://github.com/07egta/NODES/actions/runs/47494670029/artifacts/15924315006) のSHA-256、ビルドのコミット、1,026ファイルのCRC、x64実行形式を確認した。Windows実機GUIは未検証。

### 18:01 時点の検証（12/5 JST）

- [相互トリム #817](https://github.com/07egta/NODES/pull/817) の[最新候補 `3cd48d7` のLinux配布版](https://github.com/07egta/NODES/actions/runs/47499865104/artifacts/15924917994) を検証。円盤の座標と角度を変えた25条件のうち、切断されないのに成功していた5条件では日本語の理由を表示するようになった。正常な18条件の出力と従来の別エラー2件は不変。原点・移動先で保存したファイルを再読込して同じ診断を確認し、原点の正常な切断も維持した。Linux 2,042件成功・失敗0・無視23。Windows検証中、main未統合。
- [複数面シェル #818](https://github.com/07egta/NODES/pull/818) を準備。実際のmainの配布版で、面取りした形状を遠くに置くと空洞の組み立てだけが失敗することを再現。対照で局所座標で作った空洞を移動して差し引くと、原点・正方向・負方向の3条件すべてで閉じた18面、体積は理論値との差約0.0000011 mm³以内だった。これは対照グラフの結果で、候補 `e121bd6` の[CI](https://github.com/07egta/NODES/actions/runs/47501966884) は実行中。

### 18:04 時点の検証（12/5 JST）

- [体積計算 #816](https://github.com/07egta/NODES/pull/816) を[最新main `3bb7e29`](https://github.com/07egta/NODES/actions/runs/47498976189/artifacts/15924820867) と[候補 `483d914`](https://github.com/07egta/NODES/actions/runs/47500332069/artifacts/15925350757) で再測定。Linux単一CPU・各24組の交互順。離れた円柱の体積ノードの中央値126.7 ms → 5.0 ms、グラフ全体301.9 ms → 58.0 ms。重心・診断を含む例は327.1 ms → 197.3 ms。離れた形状・近い形状・重なり・接触の4条件で、形状と数値は保存・再読込後も完全一致。
- 接触ケースの合体ノード単体では候補が対ごとの中央値で約6.7 ms遅く、測定順を反転した比較でも約7.2 ms。重なりケースの約12.3 msの差は、候補と基準の順を反転した再測定では約−0.4 msとなり、再現しなかった。グラフ全体は短縮したが、合体自体の高速化ではなく、差の原因も未確定。[候補CI](https://github.com/07egta/NODES/actions/runs/47500332069) のLinux 2,042件成功、失敗0・無視23。Windows検証中、main未統合。

### 18:31 時点の検証（12/5 JST）

- **[複数面シェル #818](https://github.com/07egta/NODES/pull/818)** の[Linux配布候補 `2f5b108`](https://github.com/07egta/NODES/actions/runs/47502191778/artifacts/15925348563) で、原点付近・正方向・負方向の座標と面番号順2通り、計6条件を確認。現行mainで失敗した遠方4条件すべてで閉じた18面ができ、約0.37849 mm²の内側の面取りも残る。体積は理論値29,997.04234244 mm³との差が最大約0.0000034 mm³。保存・再読込後も値と形状のプレビューが一致し、元ファイルは不変。Linux 2,041件成功、失敗0・無視23。Windows検証待ちでmain未統合。実機での出力は未検証。

### 18:32 時点の検証（12/5 JST）

- **[相互トリム #817](https://github.com/07egta/NODES/pull/817) をmainに統合。** [統合コミット `34765ef`](https://github.com/07egta/NODES/commit/34765ef333a753422239fc451b984698d3bb859e) と[候補CI](https://github.com/07egta/NODES/actions/runs/47499865104) のソースツリーは同じ。Linux 2,042件・Windows 2,038件成功、失敗0・無視23。直線境界の既存テスト、曲線境界の円盤、保存・再読込後の相互トリムが両OSで成功。浅すぎる交差を誤って成功扱いせず、理由を日本語で知らせる。[Windows試用版](https://github.com/07egta/NODES/actions/runs/47499865104/artifacts/15925819341) はSHA-256、ビルドのコミット、1,026ファイルのCRC、x64実行形式を確認。Windows実機のGUIは未検証。次は新mainで体積計算と複数面シェルを再検証する。

### 18:52 時点の追加検証（12/5 JST）

- [複数面シェル #818](https://github.com/07egta/NODES/pull/818) のWindowsテスト段階は成功し、配布版ビルド中。Linux配布版で厚み12通り×位置・面番号順6通りの72条件を比較。成功は基準の30件から候補の42件に増え、以前成功していた条件はすべて成功した。0.03 / 0.049 mmの薄い形状で立体の検証に失敗する既存例は残り、不正な結果は返していない。以前のmainを基にした候補なので、統合前に最新mainで再検証する。

### 19:05 時点の検証（12/5 JST）

- [体積計算 #816](https://github.com/07egta/NODES/pull/816) の[最新main `34765ef`](https://github.com/07egta/NODES/actions/runs/47504702218/artifacts/15926492218) と[候補 `ea8fa74`](https://github.com/07egta/NODES/actions/runs/47505502516/artifacts/15927087125) を再測定。離れた円柱の体積ノードの中央値126.6 ms → 4.9 ms、グラフ全体305.1 ms → 58.9 ms。重心・診断を含む例は330.3 ms → 194.8 ms。4条件で保存して開き直した後も形状と数値が一致した。体積や重心のノードも含む接触グラフでは、48組の追加比較で合体ノードの時間が候補で中央値約8.2 ms長かった。一方、同じ形を合体までの4ノードだけにした追加比較（各48組・順序反転と同一版対照あり）では、差は中央値−0.4 msと+0.7 msで、明確な遅れは再現しなかった。合体自体の高速化ではなく、グラフごとの測定差の原因は未特定。Linux 2,044件成功、失敗0・無視23。Windows検証中。
- [複数面シェル #818](https://github.com/07egta/NODES/pull/818) の前候補はLinux 2,041件・Windows 2,037件成功。[Windows試用版](https://github.com/07egta/NODES/actions/runs/47502191778/artifacts/15927193082) のSHA-256、ビルドコミット、1,026ファイルのCRC、x64実行形式を照合。旧Linux配布版の追加比較では、0.033 mmで内側の小さな面取りが残り、0.035 / 0.045 mmでは内側だけが消え、0.055 mmでは開口が残らないと表示された。新mainに組み直した[候補CI](https://github.com/07egta/NODES/actions/runs/47507171381) は実行中。まだ未統合・実機未検証。

### 19:24 時点の検証（12/5 JST）

- [main `34765ef`](https://github.com/07egta/NODES/commit/34765ef333a753422239fc451b984698d3bb859e) の [Check](https://github.com/07egta/NODES/actions/runs/47504702218) が完了。Linux 2,042件・Windows 2,038件成功、失敗0、無視は両OSとも23件。[Windows x64 試用版](https://github.com/07egta/NODES/actions/runs/47504702218/artifacts/15926824493) はSHA-256、ビルドコミット、1,026ファイルのCRCと両実行ファイルのx64形式を照合した。Windows実機のGUI・IMEは未検証。
- [複数面シェル #818](https://github.com/07egta/NODES/pull/818) は現mainと合わせた [Linux候補 `bba3f01`](https://github.com/07egta/NODES/actions/runs/47507171381/artifacts/15927423458) のCIで2,043件成功・失敗0・無視23。配布版で原点付近と遠い正負の座標、開ける面IDの2順序を比較。以前失敗した4条件を含む6条件で閉じた18面の立体を得て、保存・再読込後も形状と体積が一致。厚みを振った24条件でも、面取りが残る場合・内側だけ消える場合・開口がなくなるため拒否する場合を区別できた。Windowsと統合はまだ。

### 19:35 時点の検証（12/5 JST）

- [曲線に沿う変形 #820](https://github.com/07egta/NODES/pull/820) は[署名済みLinux候補 `570ed29`](https://github.com/07egta/NODES/actions/runs/47508297640/artifacts/15928765837)を使い、24条件を保存・再読込まで比較。現mainの7件のずれは解消したが、従来は正しかった0.3倍の曲線の中点で新たに0.383 mmずれた（23/24件）。CIの既存テストは成功しているが、この条件を直して再検証するまで統合しない。
- [体積 #816](https://github.com/07egta/NODES/pull/816) は形状の異なる円柱を原点から離して配置し、閉じた立体1、2、8、9個で現mainと候補を比較。4条件すべて形状と体積が一致し、保存・再読込でも同じ結果。1、2、8個は解析値との差が 6 × 10⁻¹⁰ mm³未満。9個は厳密計算の対象外で旧方式のまま、この例の誤差は両方とも約1.44 mm³。Windowsの配布版はビルド中。

### 19:41 の統合（12/5 JST）

- [体積 #816](https://github.com/07egta/NODES/pull/816) を [main `ef1aafe`](https://github.com/07egta/NODES/commit/ef1aafed80bafff761bd5b985ef970dd330ba23c) に統合。署名済みmainの内容は検証した候補 `ea8fa74` と一致。[候補CI](https://github.com/07egta/NODES/actions/runs/47505502516) はLinux 2,044件・Windows 2,040件成功、失敗0、無視は両OSとも23件。[Windows x64試用版](https://github.com/07egta/NODES/actions/runs/47505502516/artifacts/15928730920) はSHA-256、ビルドコミット、1,026ファイルのCRCとx64実行形式を照合。Windows実機のGUI・IMEは未検証。
- 離れた2本の円柱では体積ノードの中央値126.6 → 4.9 ms、全体305.1 → 58.9 ms。合体そのものの高速化ではない。接触を含む複合グラフでは合体ノードだけ中央値約8.2 ms長い例もあったが、合体までに絞った比較では明確な遅れを再現しなかった。閉じた形状のみで、厳密に証明できない形の従来の体積測定は残した。
- [同一内容のmain CI](https://github.com/07egta/NODES/actions/runs/47510674034) が開始。複数面シェルは新mainと合わせた候補で改めて検証する。

### 19:45 の追加検証（12/5 JST）

- [GHX #821](https://github.com/07egta/NODES/pull/821) をドラフトに保存。出力数0と明記した部品のIDを配線元として誤認する不具合を現mainの実行版で再現した。既存の単独パラメータと明示された複数ポートの判定は変えず、切れた配線だけを未解決として扱う修正と回帰テストを追加。[候補CI](https://github.com/07egta/NODES/actions/runs/47510852278) 実行中、未統合。
- [複数面シェル #818](https://github.com/07egta/NODES/pull/818) の[旧ベースLinux候補](https://github.com/07egta/NODES/actions/runs/47507171381/artifacts/15927423458) で、100 × 100 × 50 mmの形状も追加確認。遠い座標で厚み0.049 / 0.0495 mmの2条件は、以前は消えていた内側の小さな面取りが残り、体積が解析値とそれぞれ約0.000000045 mm³以内で一致した。極薄の開口で拒否する条件も維持。旧ベースの証拠なので、新mainとの組み合わせ、Windows実機、印刷は未検証。

### 19:57 の追加検証（12/5 JST）

- mainと同じ内容の[配布版 `ea8fa74`](https://github.com/07egta/NODES/actions/runs/47505502516/artifacts/15927087125) で、10 mm角の立方体の和・積・差を54条件で確認。原点と遠い2か所、両入力順、0.015625 mmの重なり・面接触・分離で、体積・表面積・重心を解析値と比較した。体積の最大差は約0.00000000012 mm³。立体ができる42条件は保存・再読込後も同じ結果。積が空になる12条件は、空の立体や保存ファイルを残さず拒否した。今回の箱の条件だけの検証。
- 円盤のトリムを84件の有効な条件で確認。角度が極小で安全に処理できない21件はエラー。切断できる大きさの角度では55件が成功し、遠い座標で失敗する8件は、原点付近で面を作ってから同じ位置へ移動すると成功した。許容差を広げずに面の作り方を変える修正候補を用意済み。修正後のRustビルド・実行は未検証。
- [複数面シェル #818](https://github.com/07egta/NODES/pull/818) の旧ベース候補はWindowsのテスト段階を通過、配布版ビルド中。新mainとの組み合わせは別に検証してから統合する。

### 20:06 の検証と再検証開始（12/5 JST）

- [複数面シェル #818](https://github.com/07egta/NODES/pull/818) の旧ベース候補 `bba3f01` はLinux 2,043件・Windows 2,039件成功、失敗0・無視23。[Windows試用版](https://github.com/07egta/NODES/actions/runs/47507171381/artifacts/15929313585) はSHA-256、ビルドコミット、1,026ファイルのCRC、x64実行形式を照合。体積高速化が入ったmainと組み合わせ直し、[新候補 `5bd9c64` のCI](https://github.com/07egta/NODES/actions/runs/47512387084) を開始。統合とWindows実機は未確認。
- [main `ef1aafe` のLinux配布版](https://github.com/07egta/NODES/actions/runs/47510674034/artifacts/15929445656) は2,044件成功、失敗0・無視23。SHA-256とビルドコミットを照合し、CLIは統合前に測定した同一内容の候補とバイト単位で一致。mainのWindows CIは実行中。
- [配線検索 #626](https://github.com/07egta/NODES/issues/626) では数値をリルート点に通すと、静的な「任意型」により「曲線長」へつなげる構造になっていた。現行CLIでこの組み合わせが曲線型エラーになることを再現。検索と追加で同じ上流の型判定を使う修正案を保存し、コンパイル・GUI確認はこれから。

### 20:15 の GHX 候補検証（12/5 JST）

- [GHX #821](https://github.com/07egta/NODES/pull/821) の[署名済みLinux候補 `ec55791`](https://github.com/07egta/NODES/actions/runs/47510852278/artifacts/15928759713) を照合。CIは2,045件成功、失敗0・無視23。配布版で、出力数0の部品を指す切れた配線が未解決になることを確認。出力のない部品に入る**有効な配線**は残る。実在するポートと単独スライダーの接続、保存・再読込結果は変わらず、対象外の変換で既存の保存先も上書きしなかった。
- 出力数の記載自体がない形式の扱いは変更していない。複数出力を通常のNODESプロジェクトへ変換する機能は追加していない。Windows検証中、未統合。

### 20:24 の配線検索とCPU検証（12/5 JST）

- [配線検索 #822](https://github.com/07egta/NODES/pull/822) をドラフトに保存。配線の候補表示と追加時でリルート点の上流型を同じように確認する。8接続まではたどり、9接続以上・未接続・循環などで型を確定できないときは従来の判定に戻す。[新候補CI](https://github.com/07egta/NODES/actions/runs/47514087934) 実行中、未統合。
- [現行mainのLinux版](https://github.com/07egta/NODES/actions/runs/47510674034/artifacts/15929445656) で、ベクトル加算のCPU経路を確認。丸めの境界、相殺、符号付きゼロ、極小値を含む6成分が期待ビットと一致し、オーバーフローと長さ不一致の入力は拒否した。GPUは起動しておらず、Intel Arc実機や速度の証拠ではない。

### 20:27 のシェル候補検証（12/5 JST）

- [複数面シェル #818](https://github.com/07egta/NODES/pull/818) を、体積高速化が入ったmainと合わせた[署名済みLinux配布候補 `5bd9c64`](https://github.com/07egta/NODES/actions/runs/47512387084/artifacts/15929733981) で検証。SHA-256、CRC、ビルドコミット、実行形式を照合した。Linux 2,045件成功・失敗0・無視23。遠方の薄い面取り、厚みを変えたときの面の残り方、保存・再読込を再確認。
- 同一平面上に分割された面を開く・残す追加検証では、輪郭の向き・面の指定順・原点からの距離を変えた32条件が成功。分割面の片側だけを開く8条件は、この形状では不正な形を返さず拒否した。最大体積差は約0.000000007 mm³未満、代表8条件は保存・再読込で同じ結果。Windows検証中で未統合。別々の部品を結合してからシェル化する操作の修正や印刷の証明は含まない。

### 20:36 の GHX 統合（12/5 JST）

- [GHX #821](https://github.com/07egta/NODES/pull/821) を [main `a0e4445`](https://github.com/07egta/NODES/commit/a0e44453ccabd2c1cf2a828fa01e7f0af2ab8164) に統合。mainの署名・内容が検証済み候補 `ec55791` と一致。[候補CI](https://github.com/07egta/NODES/actions/runs/47510852278) はLinux 2,045件・Windows 2,041件、失敗0・無視23。[同じ内容のWindows x64試用版](https://github.com/07egta/NODES/actions/runs/47510852278/artifacts/15930578830) はSHA-256・ビルドコミット・1,026ファイルのCRC・x64実行形式を照合。
- 出力がない部品に向かう正常な配線は残り、その部品を配線元とする切れたリンクだけ未解決と表示する。既存の正しいファイルは検証した保存・再読込結果が一致。一般的なGHX複数出力やRhino実機の互換性はこの修正の対象外。
- 新mainの [Check](https://github.com/07egta/NODES/actions/runs/47515347839) を開始。シェルと配線検索は、現在走っている候補の証拠を保存し、新mainとの組み合わせを再検証するまで統合しない。

### 21:11 のシェルと配線検索（12/5 JST）

- [シェル #818](https://github.com/07egta/NODES/pull/818) の[更新前の組み合わせのWindows x64版](https://github.com/07egta/NODES/actions/runs/47512387084/artifacts/15931418759)を照合。テストは2,041件成功、失敗0・無視23。薄い面取りを残す回帰テストが通り、配布版は1,026ファイルのCRCとビルドコミット、実行形式を検証した。最新mainと組み合わせた[新CI](https://github.com/07egta/NODES/actions/runs/47518268357)を開始。未統合。
- [配線検索 #822](https://github.com/07egta/NODES/pull/822) の最新mainと組み合わせた[Linux x64版](https://github.com/07egta/NODES/actions/runs/47515812468/artifacts/15931407479)を照合。2,046件成功、失敗0・無視23。リルート点の型で候補を絞る回帰テストが通り、Windowsは検証中。通常の画面操作やWindows実機での確認はしていない。

### 21:31 の配線検索統合（12/5 JST）

- [配線検索 #822](https://github.com/07egta/NODES/pull/822) を [main `5b4f34f`](https://github.com/07egta/NODES/commit/5b4f34f67ae60971c54d215398c9d956b361605f) に統合。署名と検証済み候補の内容が一致。Linux 2,046件・Windows 2,042件成功、失敗0・無視23。[同じ内容のWindows試用版](https://github.com/07egta/NODES/actions/runs/47515812468/artifacts/15932835598)はSHA-256、ビルドコミット、1,026ファイルのCRCとx64実行形式を確認。新mainの[Check](https://github.com/07egta/NODES/actions/runs/47520122824)を開始。
- 修正は空白に配線を落としたときの検索・追加が対象。既存入力ポートへの直接操作は別のため含めない。手動GUI・Windows実機の確認は未実施。[シェル #818](https://github.com/07egta/NODES/pull/818)は統合していない。

### 22:11 のシェルと直接配線（12/5 JST）

- [シェル #818](https://github.com/07egta/NODES/pull/818) は最新mainと組み合わせた[Linux版](https://github.com/07egta/NODES/actions/runs/47521021422/artifacts/15933819350)を照合。CIは2,047件成功、失敗0・無視23。20×30×40 mmの直方体で、開く2面の全15組、厚み3通り、原点付近と遠方の2通りを確認。現行main・候補とも90条件で閉じた形状と理論体積を満たし、候補の最大体積差は約0.000000006 mm³未満。代表4条件は保存・再読込でも一致。別途、薄い面取りと分割面の検証も通過。Windows検証中、未統合。印刷や実機の証明ではない。
- [直接配線 #823](https://github.com/07egta/NODES/pull/823) をドラフトに追加。誤った型で接続済みの入力を上書きしない修正。[CI](https://github.com/07egta/NODES/actions/runs/47521886572)でドラッグ、クリック、再読込を検証中。

### 22:51 のシェル修正統合（12/5 JST）

- [シェル #818](https://github.com/07egta/NODES/pull/818) を [main `a4270f6`](https://github.com/07egta/NODES/commit/a4270f67dcdf5025c395b1d05bdf29fc5e085e53) に統合。検証済み候補とソースが一致。Linux 2,047件・Windows 2,043件成功、失敗0・無視23。[同じ内容のWindows試用版](https://github.com/07egta/NODES/actions/runs/47521021422/artifacts/15935089529)はSHA-256、ビルドコミット、1,026ファイルのCRCとx64実行形式を照合。薄い面取りを残す回帰テスト、直方体90条件、分割面と保存・再読込を確認。新mainの[Check](https://github.com/07egta/NODES/actions/runs/47527286147)を開始。
- [直接配線 #823](https://github.com/07egta/NODES/pull/823) は更新前の構成でLinux 2,047件・Windows 2,043件成功。ドラッグ・クリックの自動テストも通過したが、シェルが入った新mainと再検証するため未統合。手動GUI・Windows実機・印刷は未確認。

### 23:22 の厚み入力とSTL（12/5 JST）

- [厚み入力 #824](https://github.com/07egta/NODES/pull/824) の[署名済みLinux候補](https://github.com/07egta/NODES/actions/runs/47528113253/artifacts/15937022885)で2,048件成功、失敗0・無視23。同じ枝に2 mmと7 mmを渡すと、順番によらず先頭値の黙認をやめ、「枝を分ける」と案内する。別々の枝なら2つの閉じた形が出て、枝を番号で選び、保存して開き直しても各体積が一致した。不正な入力が既存の保存先を上書きしないことも確認。Windows検証中、未統合。
- シェル統合後mainのLinux配布版で、原点から離れた薄い面取りの3条件をSTLとして検証。遠い座標のままでは丸めで面が潰れるため、既存の警告で書き出しを止め、保存先は変わらない。シェル化後に原点付近へ戻してから出力すると、3条件とも境界辺や向きの不一致のないファイルになった。これはSTLの検査で、極薄の壁を実機で印刷できることを示すものではない。

### 23:51 の直接配線統合（12/5 JST）

- [直接配線 #823](https://github.com/07egta/NODES/pull/823) を [main `e42e296`](https://github.com/07egta/NODES/commit/e42e2963f2fe9d5b41f4c5bdd6391bf9ac640b52) に統合。検証済み候補とソース一致。Linux 2,048件・Windows 2,044件成功、失敗0・無視23。ドラッグとクリック両方で、型の合わないリルートによる上書きを拒否し、元の曲線長5 mmが保存・再読込後も残ることを自動テストで確認。正しいリルートへの付け替えは可能。
- [同じソースのWindows試用版](https://github.com/07egta/NODES/actions/runs/47527312389/artifacts/15937099199)はSHA-256、ビルドコミット、1,026ファイルのCRCとx64実行形式を確認。[新mainのCheck](https://github.com/07egta/NODES/actions/runs/47532817927)を開始。手動GUIやWindows実機での確認は未実施。[厚み修正 #824](https://github.com/07egta/NODES/pull/824)は統合していない。

### 00:51 の厚み入力修正統合（12/6 JST）

- [厚み入力 #824](https://github.com/07egta/NODES/pull/824) を [main `304a4b2`](https://github.com/07egta/NODES/commit/304a4b279c3088bd1da4df18077abccfe439c4fb) に統合。検証済み候補とソース一致。[Check](https://github.com/07egta/NODES/actions/runs/47533719789) は Linux 2,049件、Windows 2,045件成功、失敗0・無視23。同じ枝の厚み2値を両順序で拒否し、既存ファイルを上書きしないことを確認。枝を分けた2値は、保存・再読込後も 2,816 mm³ と 6,986 mm³ の閉じた形状に対応した。直方体90条件でも既存の結果が変わらないことを確認。
- [mainと同じソースのWindows試用版](https://github.com/07egta/NODES/actions/runs/47533719789/artifacts/15940605804)はSHA-256、ビルドコミット、1,026ファイルのCRCとx64実行形式を照合。[新mainのCheck](https://github.com/07egta/NODES/actions/runs/47538547451)を開始。Windows実機・手動GUI・印刷は未確認。

### 02:11 の複数領域トリム修正統合（12/6 JST）

- [複数領域トリム #844](https://github.com/07egta/NODES/pull/844) を [main `5e47c3e`](https://github.com/07egta/NODES/commit/5e47c3e2385a0333c37c879ac1d605a3c55f1d34) に統合。検証済み候補とソース一致。[Check](https://github.com/07egta/NODES/actions/runs/47540535844) は Linux 2,050件、Windows 2,046件成功、失敗0・無視23。同じ枝の複数ツールや面番号を先頭だけ使う代わりに拒否し、「枝を分ける」と案内。残す点は引き続き複数指定できる。
- 公式Linux候補で50ケースを検証。22件の結果と保存・再読込は従来どおり、曖昧な22件は明示的に拒否して保存先を保護、既存の6件の拒否も維持。枝ごとの35／65 mm²と、別機能のシェル90条件も確認。[mainと同じソースのWindows試用版](https://github.com/07egta/NODES/actions/runs/47540535844/artifacts/15942924165)はSHA-256、ビルドコミット、1,026ファイルのCRCとx64実行形式を検証済み。[新mainのCheck](https://github.com/07egta/NODES/actions/runs/47546326233)を開始。Windows実機・手動GUIは未確認。

### 03:32 のビューポート矩形選択（12/6 JST）

- [矩形選択 #798](https://github.com/07egta/NODES/pull/798) が [main `36a3800`](https://github.com/07egta/NODES/commit/36a38007b4dd56dc5da1b13c6b7afb1f74940b84) に統合。検証済み候補とソースが一致。[Check](https://github.com/07egta/NODES/actions/runs/47546909998) は Linux 2,065件、Windows 2,061件成功、失敗0・無視23。空白からAlt＋左ドラッグ。左→右は完全に含む形、右→左は枠に触れる形。Shiftで追加、Ctrlで除外する。
- [mainと同じソースのWindows試用版](https://github.com/07egta/NODES/actions/runs/47546909998/artifacts/15946846366)のSHA-256、ビルドコミット、1,026ファイルのCRCとx64実行形式を確認。[新mainのCheck](https://github.com/07egta/NODES/actions/runs/47553305255)を開始。手動GUIやWindows実機は未確認。プレスからドラッグ開始までのプレビュー更新を扱う[後続修正 #849](https://github.com/07egta/NODES/pull/849)は検証中。

### 04:32 の 3DM 読み込みと統合検証（12/6 JST）

- [3DM 読み込み #800](https://github.com/07egta/NODES/pull/800) が [main `b1704ce`](https://github.com/07egta/NODES/commit/b1704ce00d75d3e31793069548b9f33fcbccc579) に統合された。平面 B-rep の読み込み量に上限を設け、途中キャンセルに対応。[同じソースの統合前 Check](https://github.com/07egta/NODES/actions/runs/47553357681) は Linux 2,070 件、Windows 2,066 件成功、失敗 0・無視 23。Linux・Windows の配布ファイルの SHA-256 とビルドコミットを照合。[統合後 Check](https://github.com/07egta/NODES/actions/runs/47559302164) は検証中。Rhino 実機での互換確認ではない。
- [矩形選択の後続修正 #849](https://github.com/07egta/NODES/pull/849) は前の main で Linux 2,068 件、Windows 2,064 件成功。変更が `src/viewport.rs` だけであることを確認し、新しい main と組み合わせた [Check](https://github.com/07egta/NODES/actions/runs/47560164357) を開始。未統合。
- [平面 B-rep 面積 #846](https://github.com/07egta/NODES/pull/846) の最新候補で、円弧トリムの 32 ケースと楕円の 18 ケースを再検証。円弧トリムは 8 ケースが従来の近似に戻るため、前の候補の精度を引き継いだとはみなさない。変更は未統合。

### 05:41 の Windows 検証とプレビュー計測（12/6 JST）

- [計測用テスト #801](https://github.com/07egta/NODES/pull/801) が [main `5f56ddb`](https://github.com/07egta/NODES/commit/5f56ddbd0d8b0b312d64d358d88edf48d1c6217f) に入った。付属作品の編集から CPU プレビュー完了までを計測する手動ベンチマークで、アプリ本体の高速化ではない。[main の Check](https://github.com/07egta/NODES/actions/runs/47564469653) は Linux 2,070 件成功、失敗 0・無視 24。Windows は検証中。
- 前の main `b1704ce` と組み合わせた [矩形選択の修正 #849](https://github.com/07egta/NODES/pull/849) は Linux 2,073 件・Windows 2,069 件、[テスト用フォルダーの重複修正 #850](https://github.com/07egta/NODES/pull/850) は Linux 2,071 件・Windows 2,067 件成功。いずれも失敗 0・無視 23。両候補の Windows ZIP のハッシュとビルドコミットを照合した。いずれも未統合で、[矩形選択](https://github.com/07egta/NODES/actions/runs/47566823161) と [テスト用フォルダー](https://github.com/07egta/NODES/actions/runs/47566819377) は最新 main で再検証中。実機操作は未確認。

### 06:22 のメッシュ診断高速化（12/6 JST）

- [メッシュ診断の高速化 #845](https://github.com/07egta/NODES/pull/845) が [main `38b8668`](https://github.com/07egta/NODES/commit/38b866832f455cb993afeadf94d3789de03cc1c0) に統合。[統合と同じソースの Check](https://github.com/07egta/NODES/actions/runs/47564506106) は Linux 2,072 件、Windows 2,068 件成功、失敗 0・無視 24。統合直前の Linux と [Windows の配布 ZIP](https://github.com/07egta/NODES/actions/runs/47564506106/artifacts/15953443984) を照合済み。[統合後 Check](https://github.com/07egta/NODES/actions/runs/47570212431) は実行中。
- 同じ Linux 配布バイナリー間で、9,557・9,558・16,384・16,385 面の全辺分離メッシュを各 24 ペア測定。診断ノード単体のペア中央値は約 14〜19% 短縮。独立した 39 条件で、診断結果・保存再読込、拒否時のファイル保護を確認。Windows やアプリ全体の計測ではなく、総メモリー上限の証明でもない。

### 07:31 の平面 B-rep 面積計算（12/6 JST）

- [平面 B-rep の面積 #846](https://github.com/07egta/NODES/pull/846) が [main `af2d85f`](https://github.com/07egta/NODES/commit/af2d85fc6caf7b76498c4990163743be5843915c) に統合。直線と円弧からなる平面で、境界条件を満たす場合に解析式を使う。[統合と同じソースの Check](https://github.com/07egta/NODES/actions/runs/47570271039) は Linux 2,089 件、Windows 2,085 件成功、失敗 0・無視 24。[Windows 試用版](https://github.com/07egta/NODES/actions/runs/47570271039/artifacts/15956415303) のハッシュ、ビルドコミット、ファイルを照合。[統合後 Check](https://github.com/07egta/NODES/actions/runs/47576493450) は検証中。
- 円弧で切った 32 条件のうち 24 条件で旧 main より面積誤差が減り、最大誤差は約 0.00464 → 0.000528 mm²。8 条件は従来の近似を維持し、楕円 18 条件の値も従来どおり。極薄トリムで逆側を残す別問題は未修正。NURBS 面全般や物理 Windows 操作の検証ではない。

### 2026-12-06 08:51 JST: Windows 座標テストの一時フォルダー分離

- [#850](https://github.com/07egta/NODES/pull/850) を `7f3cf2e` に統合。一時名の重複で Windows の座標操作テストが開始前に落ちる問題を修正。製品コードは変更なし。
- 同一ソースの事前CIは Linux 2,090件、Windows 2,086件合格・失敗0件。名前が衝突しても、既存フォルダーは再利用・削除しない回帰テストを確認。
- [同一ソースの事前Windows版](https://github.com/07egta/NODES/actions/runs/47579197137/artifacts/15960150708) を検証済み。mainの配布物やWindows実機での評価とは区別する。
- [#847](https://github.com/07egta/NODES/pull/847) と [#849](https://github.com/07egta/NODES/pull/849) は新しいmainで再検証中。まだ未統合。

### 2026-12-06 10:01 JST: 複数面シェルの面番号入力

- [#847](https://github.com/07egta/NODES/pull/847) を `5dd9395` に統合。「複数面シェル」の面番号リストに接続する数値欄を、仮の0〜0範囲で縛らない。厚みは単一入力のまま扱い、面番号に小数を入れた場合は従来どおり拒否。
- 同一ソースの事前CIは Linux 2,092件・Windows 2,088件合格、失敗0件。面番号0〜5を保存・再読込で確認し、別の721ノードのカタログは不変。[同一ソースの事前Windows版](https://github.com/07egta/NODES/actions/runs/47584639566/artifacts/15962660592)。
- 新しいmainの配布版は再ビルド中。Windows実機での入力機器・IMEの検証は含まない。

### 2026-12-06 11:11 JST: 3Dビューの矩形選択の開始位置

- [#849](https://github.com/07egta/NODES/pull/849) を `dbef99b` に統合。Alt＋ドラッグの開始は実際に押した時点の投影で判定し、プレビュー更新後に古い押下から矩形選択が始まらないようにした。点を押した場合はカメラ操作のまま。
- 同一ソースの事前CIは Linux 2,095件・Windows 2,091件合格、失敗0件。投影更新と古いプレビューに関する3回帰テストを両OSで確認。[同一ソースの事前Windows版](https://github.com/07egta/NODES/actions/runs/47590877059/artifacts/15965185028)。
- 新しいmainの配布版は再ビルド中。Windows実機での入力機器・IMEの検証は含まない。

### 2026-12-06 12:41 JST: ウィンドウ切り替え中の矩形選択を取り消す

- [#861](https://github.com/07egta/NODES/pull/861) を `1b4d8ec` に統合。3Dビューの選択中にフォーカスを失ってすぐ戻る場合も、ボタンを離したときに古い矩形選択を確定しない。通常のドラッグは押した位置から始まる。
- [同一ソースの事前CI](https://github.com/07egta/NODES/actions/runs/47598590195) は Linux 2,097件、Windows 2,093件合格、失敗0件・無視24件。両OSでフォーカス復帰と通常ドラッグの回帰テストを確認。[事前Windows試用版](https://github.com/07egta/NODES/actions/runs/47598590195/artifacts/15968457155) も検証。[統合後のCI](https://github.com/07egta/NODES/actions/runs/47604484741) は実行中。実機操作は未検証。

### 2026-12-06 13:50 JST: 細い円弧領域の面積精度

- [#851](https://github.com/07egta/NODES/pull/851) を `e80abc7` に統合。境界の誤差を抑えられる細い円弧領域では解析計算を使い、証明できない場合は既存の近似を使う。トリム操作そのものは変更なし。
- 半径16 mmの軸に沿った8条件で、面積の最大誤差は約0.00067346→1.69e-10 mm²。保存・再読込も確認。傾けた同半径16条件では12改善、遠方の4は従来どおり。楕円18条件、半径64 mmの既存トリム拒否8条件は不変。
- [同一ソースの事前CI](https://github.com/07egta/NODES/actions/runs/47605306457) Linux 2,098件・Windows 2,094件合格、失敗0件・無視24件。[事前Windows版](https://github.com/07egta/NODES/actions/runs/47605306457/artifacts/15971045343) を検証済み。Windows実機や一般の曲面精度を保証する結果ではない。

### 2026-12-06 15:20 JST: 2次NURBSの等間隔分割を高速化

- [#863](https://github.com/07egta/NODES/pull/863) を `4769462` に統合。推定した点を従来と同じ数値積分で両側から確認し、従来相当の区間まで絞れない場合は元の二分法を使う。弧長表や他の次数は変更しない。
- Linuxで四分円を512分割した代表条件は中央値12.37→1.91 ms（24組の交互測定、1 CPUコア）。四分円と放物線の解析比較、および保存・再読込を確認。四分円の検査点の最大位置誤差は約3.11e-11 mm。
- [同一ソースの事前CI](https://github.com/07egta/NODES/actions/runs/47611821712) はLinux 2,099件、Windows 2,095件合格、失敗0件・無視24件。[事前Windows版](https://github.com/07egta/NODES/actions/runs/47611821712/artifacts/15973662586) のアーカイブを検証。[統合後のCI](https://github.com/07egta/NODES/actions/runs/47617416051) は実行中。Windows実機の性能測定は未実施。

### 2026-12-06 16:10 JST: 差演算の空結果を追加検証

- [#862](https://github.com/07egta/NODES/pull/862) を `b62f5c3` に統合。差演算の再試行が空を返したとき、工具から明らかにはみ出す対象の頂点を見つけた場合は、その結果を採用しない。任意形状の包含を証明するものではない。
- [同一ソースの事前CI](https://github.com/07egta/NODES/actions/runs/47617447116) はLinux 2,100件・Windows 2,096件合格、失敗0件・無視24件。[事前Windows版](https://github.com/07egta/NODES/actions/runs/47617447116/artifacts/15976056010) を検証。別の20条件では、通常の差演算と保存・再読込の結果が変更前と一致した。
- 微小な角が平行移動で消える別件は[#874](https://github.com/07egta/NODES/pull/874)で検証中。[統合後のCI](https://github.com/07egta/NODES/actions/runs/47621546448)は実行中。Windows実機では未確認。

### 2026-12-06 17:10 JST: 差演算で微小な四隅を保持

- [#874](https://github.com/07egta/NODES/pull/874) を `3a7cb03` に統合。ワールド座標で微小な断面を押し出せない限定条件で、ローカル座標で作り直してから配置する。閉じた形状と体積を検証し、部分的な結果は返さない。
- 10 mm角の箱と半径7.07 mmの円筒で、Z方向に±2 mmおよび+2048 mm移しても四隅が残り、保存・再読込とSTL出力を確認。完全に覆う対照は従来どおり空。一般の自由曲面・任意方向・実機印刷の検証ではない。
- [同一ソースの事前CI](https://github.com/07egta/NODES/actions/runs/47621567875) はLinux 2,101件、Windows 2,097件合格、失敗0件・無視24件。[事前Windows版](https://github.com/07egta/NODES/actions/runs/47621567875/artifacts/15977911053) のアーカイブを確認。

### 2026-12-06 18:30 JST: 複数出力の接続先をページ送り

- [#876](https://github.com/07egta/NODES/pull/876)を `adc79d4` に統合。試験版の出力ポート検査では、7件目以降の接続先も6件ずつページ送りで選べる。別の出力の追跡先は保持し、既存ファイルは変更しない。
- 複数出力で片側の受け側だけを無効にしても、接続とデータを区別できることを、保存・再読込の回帰テストで確認。通常キャンバスの複数端子を追加する変更ではない。
- [同一ソースの事前CI](https://github.com/07egta/NODES/actions/runs/47627474796)はLinux 2,102件、Windows 2,098件合格、失敗0件・無視24件。[事前Windows版](https://github.com/07egta/NODES/actions/runs/47627474796/artifacts/15980920433)のアーカイブを確認。実機GUIでは未確認。
- 19:30 JST追記：[統合後のCI](https://github.com/07egta/NODES/actions/runs/47633517994)で `adc79d4` は Linux 2,102件、Windows 2,098件合格（失敗0件・無視24件）。両OSでページ送りと保存・再読込の回帰を確認。[mainのWindows版](https://github.com/07egta/NODES/actions/runs/47633517994/artifacts/15983001403)はハッシュ、ビルドコミット、1,026ファイルの整合性とx64形式を検証。物理WindowsでのGUI操作は未検証。

### 2026-12-06 19:40 JST: ツリー分割の可変深さと配線の中継点診断

- [#881](https://github.com/07egta/NODES/pull/881) を `19d5c47` に統合。ツリーのパスマスクは `GH1:` を付けた場合だけ `*` が0段以上、`?` が1段に対応する。従来のマスクは不変で、保存・再読込後も枝番号と明示的な空の枝が維持される。
- 配線の中継点にカーソルを合わせると上流エラーの原因ノードを表示。更新中や無効時に古いエラーを出さないことを回帰テストで確認。
- [同一ソースの事前CI](https://github.com/07egta/NODES/actions/runs/47633566732)はLinux 2,105件・Windows 2,101件合格、失敗0件・無視24件。[事前Windows版](https://github.com/07egta/NODES/actions/runs/47633566732/artifacts/15983087644)はハッシュと内容を照合。[統合後Check](https://github.com/07egta/NODES/actions/runs/47639719101)は実行中。Windows実機のGUI操作は未確認。
- 20:40 JST追記：[統合後Check](https://github.com/07egta/NODES/actions/runs/47639719101)で `19d5c47` はLinux 2,105件、Windows 2,101件合格（失敗0件・無視24件）。[mainのWindows版](https://github.com/07egta/NODES/actions/runs/47639719101/artifacts/15985383074)は1,026ファイルの整合性・ハッシュ・ビルドコミット・x64形式を確認。Linux版CLIの追加監査も35件合格、破損入力8件は想定どおり拒否。Windows実機のGUI操作は別途。

### 2026-12-06 20:55 JST: 数値の途中で改行されたSTEPの読み込み

- [#882](https://github.com/07egta/NODES/pull/882) を `cafaff0` に統合。通常の構文解析で失敗したときだけ、対象サイズ内で数値中の改行・タブ等を取り除いて再試行する。引用文字やコメント、通常の半角スペースは変えない。再解析でも失敗する場合は元のエラーを返す。
- 回帰テストでは開いた円筒の側面を閉じず、閉じた2×3×5 mmの箱は6面・30 mm³のまま読み込む。半角スペース入りの対照は拒否。CLIの外部ファイル制限は変更なし。
- [同一ソースの事前CI](https://github.com/07egta/NODES/actions/runs/47641557237)はLinux 2,107件、Windows 2,103件合格（失敗0件・無視24件）。[事前Windows版](https://github.com/07egta/NODES/actions/runs/47641557237/artifacts/15986231376)のハッシュと内容を照合。[統合後CI](https://github.com/07egta/NODES/actions/runs/47646315978)は実行中。Windows実機の操作は未確認。

### 2026-12-06 21:40 JST: 円筒貫通穴の精度と処理時間を分けて計測

- [main `cafaff0` のLinux配布版](https://github.com/07egta/NODES/actions/runs/47646315978/artifacts/15986159441)で、半径10 mm・高さ12 mmの円筒に貫通穴をあける5条件を検証。同軸と偏心、最小肉厚1/64 mmを含む。5件とも閉じたB-repとして評価され、保存して別プロセスから開き直しても結果は同じ。
- 代表の肉厚0.25 mmでは解析体積186.1393647252 mm³に対して186.1559894292 mm³を返し、絶対誤差は約0.01662 mm³。独立のOpenCASCADEで体積・重心と穴が開いていることを照合。NODESと他カーネルの実行速度を直接比較した結果ではない。
- 各条件11回・Rayon 1スレッドの診断で、差演算ノードの中央値は20.7〜21.7 ms、後段の体積計算ノードは93.4〜106.2 ms。この形状では差演算自体より体積計算が時間を使っている。既存の解析体積経路は4面の形状が対象で、この6面の結果は対象外。次は穴のある断面に対する誤差保証を検討する。コード変更・Windows実機検証はなし。

### 2026-12-06 21:47 JST: STEP修正の統合後検証

- [統合後Check](https://github.com/07egta/NODES/actions/runs/47646315978)で `cafaff0` は Linux 2,107件・Windows 2,103件合格、失敗0件・無視24件。両OSで、改行入りSTEPを読み込んでも開いた円筒を閉じず、閉じた箱の体積を維持することを確認。
- [mainのWindows配布物](https://github.com/07egta/NODES/actions/runs/47646315978/artifacts/15988550915)は SHA-256、1,026ファイルの整合性、ビルドコミット、両実行ファイルのx64形式を別途照合済み。Windows実機のGUIは未検証。

### 2026-12-06 21:50 JST: 極小肉厚と入力の再パラメータ化を検証

- `cafaff0` のLinux配布版で、円筒の内側に開けた穴と外周の間に約0.000003815 mmの肉厚を残す対照を検証。B-repの上下端面では内側の輪郭を外す操作が成功する一方、書き出したSTLは閉じた連結メッシュのまま穴が外周につながる側のトポロジーになった。約0.000977 mmを残した対照では穴を維持した。B-repの面構造とSTLを区別し、単に水密と判定するだけではこの差を検出できないことを確認。
- [#900](https://github.com/07egta/NODES/pull/900) は入力設定5をReverseと誤表示する問題の修正案。別途、0〜1への再パラメータ化で、ノット区間が0〜1でないNURBSの評価が失敗し、切り詰めたNURBSでは元の端点を失うことを、同じLinux配布版で再現。表示修正とデータの不具合は別で、評価・保存・再読込まで確認してから統合する。

### 2026-12-06 22:01 JST: 開いた平面の面積重心

- [#899](https://github.com/07egta/NODES/pull/899) を `61685b6` に統合。[#878](https://github.com/07egta/NODES/pull/878) の履歴を保持し、重複してマージはしていない。境界を確認できる直線・円弧の平面で面積重心を返す。閉じた形状の重心は体積基準のままで、閉殻なのに表示用メッシュが閉じない場合は面積重心を代用せず拒否する。
- [同一ソースの事前CI](https://github.com/07egta/NODES/actions/runs/47646428799)で Linux 2,118件・Windows 2,114件合格、失敗0件・無視24件。[事前Windows配布物](https://github.com/07egta/NODES/actions/runs/47646428799/artifacts/15989185004)は SHA-256、1,026ファイルの整合性、ビルドコミットと両実行ファイルのx64形式を独立に照合。
- 外部ファイルのない編集用サンプルで、12×8 mm の開いた面の面積96 mm²・重心 (20, 0, 0) mm と箱の体積240 mm³・重心 (0, 0, 5) mm が保存・再読込で同じことを、候補の公式Linux版で確認。[統合後Check](https://github.com/07egta/NODES/actions/runs/47652557869)は開始済み。曲面一般とWindows実機GUIは未検証。

### 2026-12-06 22:53 JST: 面積重心修正の統合後検証

- [統合後Check](https://github.com/07egta/NODES/actions/runs/47652557869)で `61685b6` は Linux 2,118件・Windows 2,114件合格、失敗0件・無視24件。開いた面を保存・再読込しても重心が解析値に一致し、閉殻の表示メッシュに問題があるときに面積重心を誤って返さないことを両OSで確認。
- [mainのWindows配布物](https://github.com/07egta/NODES/actions/runs/47652557869/artifacts/15990534354)は SHA-256、1,026ファイルの整合性、ビルドコミットと両実行ファイルのx64形式を照合。[mainのLinux配布物](https://github.com/07egta/NODES/actions/runs/47652557869/artifacts/15989438109)でも、面積と重心を21条件で測定し、保存・再読込後の一致を確認。Windows実機のGUIは未検証。

### 2026-12-06 23:04 JST: Rhino 9の読み込みエラーを案内

- [#901](https://github.com/07egta/NODES/pull/901) を `e2f17e3` に統合。[#852](https://github.com/07egta/NODES/pull/852) の履歴は保持し、重複マージはしていない。既知のV9専用テーブルで読み込みが止まるときは、元ファイルを変えずにRhino 8互換で別名保存する手順を示す。受理条件・依存ライブラリは変えていない。
- [同一ソースの事前CI](https://github.com/07egta/NODES/actions/runs/47652712647)で Linux 2,128件・Windows 2,124件合格、失敗0件・無視25件。[事前Windows配布物](https://github.com/07egta/NODES/actions/runs/47652712647/artifacts/15991039677)のSHA-256、1,026ファイルの整合性、ビルドコミット、両実行ファイルのx64形式を別途照合。
- 公式候補のLinuxアプリでは、メッシュと精密B-repの両方で14条件を確認。該当する6条件だけ互換コピーを案内し、既知のタグが別チャンク内にある場合など8条件では従来のエラーを維持。Rhino実機の互換性や、互換形式での全形状読み込みを保証するものではない。

### 2026-12-07 00:07 JST: Rhino 9読み込み案内の統合後検証

- [mainのCheck](https://github.com/07egta/NODES/actions/runs/47658653195)で、`e2f17e3` は Linux 2,128件・Windows 2,124件合格、失敗0件・無視25件。Rhinoの読み込み案内を扱う対象テストは10件合格。Rhino 9実ファイルを使うテストは未実施。
- [mainのWindows配布物](https://github.com/07egta/NODES/actions/runs/47658653195/artifacts/15994660594)はSHA-256、1,026ファイルの整合性、ビルドコミット、両実行ファイルのx64形式を別に確認。[mainのLinux配布物](https://github.com/07egta/NODES/actions/runs/47658653195/artifacts/15991924068)で14条件を再確認し、6条件だけ互換コピーを案内、残り8条件は従来のエラーを維持。元ファイルは変えていない。Windows実機GUIやRhino実機での対応範囲は未検証。

### 2026-12-07 01:12 JST: NURBSの再パラメータ化と保存・再読込を検証

- [#902](https://github.com/07egta/NODES/pull/902) を `402a250` に統合。切り詰めた曲線の有効範囲を0〜1に移しても、元の端点と曲線形状を保つ。入力設定の表示修正 [#900](https://github.com/07egta/NODES/pull/900) も履歴ごと含み、別途マージしていない。
- [mainのCheck](https://github.com/07egta/NODES/actions/runs/47665077297)で、Linux 2,139件・Windows 2,135件合格（失敗0件・無視25件）。[mainのWindows配布物](https://github.com/07egta/NODES/actions/runs/47665077297/artifacts/15997155661)はSHA-256、1,026ファイルの整合性、ビルドコミット、両実行ファイルのx64形式を照合。
- [mainのLinux配布物](https://github.com/07egta/NODES/actions/runs/47665077297/artifacts/15994683771)で8種類の手順を再実行。曲線の逆向き・再パラメータ化の繰り返し、遠いパラメータ範囲でのプレビュー、保存・再読込を確認した。変換を正確に表現できない入力は拒否する。Windows実機でのGUI操作は未検証。

### 2026-12-07 02:15 JST: B-repの値表示を変更し、明示的な体積計算は維持

- [#903](https://github.com/07egta/NODES/pull/903) を `479a946` に統合。値ビューや配線上の表示で体積を毎回計算せず、厳密B-repの位相と表示メッシュの状態を区別する。開いた面と、閉じたB-repだが表示メッシュが水密でない場合は別の表示にした。
- [mainのCheck](https://github.com/07egta/NODES/actions/runs/47672006629)で Linux 2,141件・Windows 2,137件合格（失敗0件・無視25件）。[mainのWindows配布物](https://github.com/07egta/NODES/actions/runs/47672006629/artifacts/15998924767)はSHA-256、1,026ファイルの整合性、ビルドコミットと両実行ファイルのx64形式を別に照合。
- [mainのLinux配布物](https://github.com/07egta/NODES/actions/runs/47672006629/artifacts/15996919263)で、開いた平面の面積300 mm²、閉じた箱の体積6,000 mm³を明示的なノードで確認。保存・再読込で同じ値になり、開いた平面に対する体積計算は拒否された。Windows実機の操作速度と、印刷可否は未検証。

### 2026-12-09 01:14 JST: Grasshopper移行レポートの配布物を検証

- [#1100](https://github.com/07egta/NODES/pull/1100) の旧ベース合成コミット `f20f16d344a4412e75f1b242d7733aa4072d8ef3` は、[公式 Check](https://github.com/07egta/NODES/actions/runs/48039152288) で Linux 2,223 件、Windows 2,219 件が合格（両方とも失敗0件、無視27件）。GHX移行レポートの対象7テストは両OSで合格。
- [同じコミットのLinux配布物](https://github.com/07egta/NODES/actions/runs/48039152288/artifacts/16163766455)のSHA-256とビルド情報を照合し、CLIで別途7件を確認。2本のサンプルで配線順と変換後の値を保存・再読込まで確認。未知の部品と解決できない配線は実行せずにレポートへ残り、不正XMLでは既存のレポートを上書きしない。
- 現行mainは `b6e148016e1a7a6c5827b76f21647addb8bc2685`。この組み合わせの必須CIは未確認で、#1100は未マージ。次は最新mainとの合成候補を両OSで検証する。バイナリ形式の .gh と一般的なGrasshopper互換、Windows実機のGUIは未検証。

### 2026-12-09 01:55 JST: Windows Serverの通常起動を確認

- [#1906の専用CI](https://github.com/07egta/NODES/actions/runs/48087610167)で、PR HEAD `320de44244897e82162c530f99818e2b7e7065f7` の通常GUIをデバッグビルド。Windows Server 2022で設定フォルダーがない場合と空の場合の2条件を試した。
- [生ログ付き成果物](https://github.com/07egta/NODES/actions/runs/48087610167/artifacts/16189578977)のSHA-256と対象SHAを照合。両条件で `egui_glow requires opengl 2.0+` が記録され、ウィンドウ表示前に終了コード1で停止。設定ファイルは作られず、正常終了は確認できなかった。
- 主開発ブランチ `b6e148016e1a7a6c5827b76f21647addb8bc2685` の配布ZIPに対するWindows 11実機試験とは別。ソフトウェア描画指定も未試験。次回はOpenGL 2.0以上が利用できる隔離Windows環境で、同一ソース・通常起動・ウィンドウ表示と終了を確認する。今回はマージなし。

### 2026-12-09 02:25 JST: 逆向きの有理直線で弧長から求めた点がずれる

- [mainの公式Linux配布物](https://github.com/07egta/NODES/actions/runs/48045626221/artifacts/16166726410) `b6e148016e1a7a6c5827b76f21647addb8bc2685` のCLIで、次数1、重み比が1兆対1の直線を検証。X=3,000,000 mmからX=0 mmの向きに750,000 mm進んだ点は、解析値X=2,250,000 mmに対してX=2,250,008.3731223512 mm。保存して開き直しても同じ。逆向きの3 mmの対照例でも差があり、等重みの対照例では正しい位置を返した。
- [#1766](https://github.com/07egta/NODES/pull/1766) のパラメータ逆算とは別に、弧長から点を求める場合は直線区間の両端から直接計算する候補を用意した。独立した数値モデルで1,400条件を照合。Rust候補・Windowsでは未実行、mainにも未反映。次は既存の [#1002](https://github.com/07egta/NODES/pull/1002) と差分を調整し、逆向き・区間の継ぎ目・保存／再読込を両OSで検証する。

### 2026-12-09 02:34 JST: 離れた閉シェルの重心を検証

- [#1804](https://github.com/07egta/NODES/pull/1804) の現行mainとの合成コミット `387e5082ea6a705a01bf7850a92ec939c9e7d6c2` は、[公式Check](https://github.com/07egta/NODES/actions/runs/48060877226) のLinuxで2,222件合格、失敗0件、無視27件。追加の性能診断8件も合格。Windowsは待機中。
- [候補のLinux配布物](https://github.com/07egta/NODES/actions/runs/48060877226/artifacts/16182848725)と現行main `b6e148016e1a7a6c5827b76f21647addb8bc2685` を使い、離れた大小2つの閉じた直方体のB-rep和集合を両方で60条件ずつ検証。現行版で重心の微小成分がずれた24条件を候補では解消し、全60条件で解析値に一致。体積と閉じた位相は両版で同じ。保存して開き直しても同じ値だった。
- 試したのは平面の直方体で、曲面全般やWindows実機、性能向上を確認したものではない。通常CIにこのケースを加えるためのテスト候補を用意した。元のPRはドラフトのまま、mainへは未反映。

### 2026-12-09 02:44 JST: 曲線と平面の交点の桁落ちを検証

- [#1773の公式Check](https://github.com/07egta/NODES/actions/runs/48060367484)で、合成コミット `4d080a12d4c0175819e42b64294dcea9a8709f6d` はLinux 2,227件・Windows 2,223件が合格（両方とも失敗0件、無視27件）。[Linux配布物](https://github.com/07egta/NODES/actions/runs/48060367484/artifacts/16172089510)のSHA-256とビルド情報を照合し、端点近くの交差を独立した12条件で再確認。曲線を逆にたどると横方向の値を失う6条件が、候補では解析値と一致した。
- 別の、離れた座標同士を足し引きする交差72条件では、main `b6e148016e1a7a6c5827b76f21647addb8bc2685` と同候補の両方で横方向の微小な差が失われた。保存して開き直した後も同じ。差分の丸め残りを別に計算する対策は、独立した演算モデルの144条件で成立。Rustの追加修正は未実行・未反映。次は交差点の回帰テストを追加候補のSHAで両OS確認する。対象は点列の交差のみで、連続曲線の厳密な交点や接点は検証対象外。

### 2026-12-09 03:03 JST: 輪郭の内外判定を短い辺で検証

- [mainの公式Linux配布物](https://github.com/07egta/NODES/actions/runs/48045626221/artifacts/16166726410) `b6e148016e1a7a6c5827b76f21647addb8bc2685` で、短い斜辺を持つ閉じたポリラインに対し、境界上・内側・外側の判定を288条件で検証。128条件で解析値と不一致。正逆の順序、継ぎ目、明示的な閉じ方、座標の平行移動を変え、保存して開き直しても結果は同じだった。
- [#1286](https://github.com/07egta/NODES/pull/1286) の短辺対応だけでは、大きな座標に戻したときに境界までの差が消え、内側・外側が境界扱いになる場合が残る。距離と横方向の交差判定をともに相対座標で計算する候補は、独立した演算検証で対象288条件と別の格子31,104条件が解析値に一致。Rustの追加修正とWindows実機は未検証、mainには未反映。次は現行mainとの候補で既存回帰テストと追加ケースを実行する。

### 2026-12-09 03:13 JST: B-rep移植APIとブーリアン候補を検証

- [#916のCheck](https://github.com/07egta/NODES/actions/runs/48085602792)で、現行mainとの合成コミット `d9bb6c3725cbb35c27abe34e678e6b0c090762f1` はLinux 2,222件、Windows 2,218件合格（失敗0件、無視27件）。[WindowsのZIP](https://github.com/07egta/NODES/actions/runs/48085602792/artifacts/16195939130)に含まれる1,033ファイルをハッシュで照合し、CIの展開後CLIも通った。既存の3DM取込テストは合格したが、新しい変換APIのカーネル専用6件は通常ジョブの実行ログにない。GitHub上で03:11 JSTに `8afcd9fab05a724004c516ae4b878f4e8c43515e` としてmainへ統合されたことを確認。変換APIの専用テストと統合後CIは未確認。
- [#986のCheck](https://github.com/07egta/NODES/actions/runs/48060774674)で、現行mainとの合成コミット `b37eacc344ae0e9ec91cac2fc0322f46d795343a` はLinux 2,222件、Windows 2,218件合格（失敗0件、無視27件）。[候補のLinux配布物](https://github.com/07egta/NODES/actions/runs/48060774674/artifacts/16176724413)とmainで、内部の穴・貫通穴・半分重なる切削・接触のみ・離れた切削を各2か所で比較。10条件とも保存／再読込後の体積、閉じた位相、STLのバイト列が一致した。アプリでの処理速度や、各ケースが高速化処理を通ったことは未計測。ドラフトのまま、mainには未反映。

### 2026-12-09 03:26 JST: 数値演算まとめの累積積を検証

- [#1905の公式Linux配布物](https://github.com/07egta/NODES/actions/runs/48087352903/artifacts/16197987492) `d1e3b28f7b75124fe0a7d1c94064aecaa77c779f` は統合前のmain `b6e1480` がベース。[通常Check](https://github.com/07egta/NODES/actions/runs/48087352903) はLinux 2,243件合格、失敗0件、無視27件。
- 同じ配布物で累積積を20条件試し、極小値4条件で単独の乗算と累積積の結果が最下位ビットだけ異なることを確認。符号・順序を反転しても、保存後に開き直しても再現した。従来版と単独の乗算はすべて解析値に一致。修正候補には4条件を追加したが、まだ候補のRust実行と最新mainの確認は済んでいない。このままマージできる状態ではない。

### 2026-12-09 03:34 JST: UV反転の保存座標を検証

- [#989](https://github.com/07egta/NODES/pull/989) の反転式から作った曲面と元の曲面を、[旧mainの公式Linux版](https://github.com/07egta/NODES/actions/runs/48045626221/artifacts/16166726410)で評価。大きな座標の平面では原点の丸めで反転前と対応点がずれ、NURBSの検証例では節点を2回反転した表現で対応点が約0.00146 mmずれた。7条件で保存後にも同じ結果を確認。反転ノード自体を旧mainで実行したわけではない。
- 足し算の丸め残りまで確認する案は、別の数値モデル24,000条件で不正確な結果を受理しなかった。一方、0〜1の10進節点19個の試験では厳密に反転できたのは13個。一般の反転でそのまま使うと拒否が増えるので、正確に保存できる方式か、近似であることを明示する使い分けを先に検討する。Rust候補は未実行、mainに未反映。

### 2026-12-09 03:43 JST: 移植用B-repで未使用の線・点を検査

- [#916](https://github.com/07egta/NODES/pull/916) が入った `8afcd9f` のコードでは、面の境界からボディを組み立てる。元データに、境界に使われていない線やエッジに属さない点があっても、従来の構造検査は通るため、受け入れた形状からそれらが落ちる可能性がある。
- 新しい移植APIに限り、失われる要素を日本語で示して取り込みを中止する修正候補を作成。既存のキャッシュ読み込みは変更しない。通常の開いた面、筒の継ぎ目、独立した線・点などの固定5例と、集合比較の別モデル12,000例が一致した。Rustでの実行とmain反映は未完。次は `cargo test --locked --test portable_brep_membership` を実行する。

### 2026-12-09 03:53 JST: 最新mainのLinux配布を展開して確認

- [Check 48127140072](https://github.com/07egta/NODES/actions/runs/48127140072) の `8afcd9f` はLinuxの通常テスト2,222件合格・失敗0・27件スキップ。[Linux x64開発版](https://github.com/07egta/NODES/actions/runs/48127140072/artifacts/16200961825) のSHA-256と中身1,032ファイルを独立に確認し、展開したCLIで日本語・空白を含むパスを使って箱を保存・再読込・STL出力できた。出力先がフォルダーのときは、もとの作品や既存ファイルを変更せずに中止した。
- 旧main版と比べて変わった配布ファイルはビルド情報と更新履歴のみ。アプリ本体とCLIは同一で、新しいB-rep APIを画面から使えるという意味ではない。Windowsは同じCheckで検証中。実機GUIや正式リリースの確認ではない。

### 2026-12-09 04:05 JST: NURBSの接続判定とBooleanの測定

- [最新mainのLinux版](https://github.com/07egta/NODES/actions/runs/48127140072/artifacts/16200961825) で、重複節点に接する切り出しを4条件で検証。接線は揃うが曲率が異なる接続がG2と判定され、直線同士がG1になる例もあった。保存・再読込と逆向きでも再現。[#1288](https://github.com/07egta/NODES/pull/1288) 向けに、切り出した側の制御点だけで直線を厳密に確認する候補を作成。別の数値モデル7,200例と固定7例で照合済み、Rustの実行・統合は未完。
- [#986](https://github.com/07egta/NODES/pull/986) の旧ベース候補と最新mainを同じLinux環境で比較。箱と円柱の小さな6条件（各12対）では、切断ノードの時間差はばらつきの範囲。12個の箱の疎な切断では対ごとの中央値が約8%短かったが、遅くなる回もあり、アプリ全体の高速化は未確認。複合2条件は閉じた形状・保存再読込後の体積・STLが両版で一致した。

### 2026-12-09 04:16 JST: 曲線の停止点とIGESの自動境界

- [#1288](https://github.com/07egta/NODES/pull/1288) 向けの直線判定案を再検証。丸めで停止点に小さな速度が生じ、滑らかな接続と誤判定し得る反例が見つかった。修正案では節点の内側を向く接線を制御点から確かめ、停止点と、極小でも実際に速度がある点を分ける。別モデルで方向6,100組と節点3,360条件を検証。Rustビルドと統合は未実施。
- IGESの自動境界では、ノットが端で固定されていない曲面に対して、端の制御点列を縁として使うと正しい境界から外れる。16条件で独立したOpenCASCADEの面積と照合し、未対応の自動境界だけを明示的に拒否する案を準備。[#515](https://github.com/07egta/NODES/pull/515) の参照番号の修正とは別で、NODES上の取り込みや新しいIGES対応はまだ確認していない。

### 2026-12-09 04:25 JST: IGES曲面の有効範囲を保つ変換を検証

- 外側のノットを含むIGES曲面を、その有効な範囲だけの曲面へ変換する案を作成。396曲面の2,196点を有理数モデルで比較し、曲面上の位置がすべて一致した。同じ式の倍精度試験では大きな座標で最大約0.00000000745 mmの差。代表2例の変換済みIGESをOpenCASCADEで読み込み、各1面・240 mm²を確認。NODESの取り込みには未接続で、Rustビルドも未実施。
- [#1288](https://github.com/07egta/NODES/pull/1288) の接線判定は、重複した内部ノットでも、順方向・逆方向それぞれで使う側を独立モデルで確認した。停止点と、極小でも進む向きがある点を区別する回帰テストを追加。上流のドラフトとmainは変更していない。

### 2026-12-09 04:35 JST: 最新mainのWindows配布とIGES変換候補

- [Check 48127140072](https://github.com/07egta/NODES/actions/runs/48127140072) の `8afcd9f` はWindowsで2,218件、Linuxで2,222件が合格（各0件失敗・27件スキップ）。[Windows x64開発版](https://github.com/07egta/NODES/actions/runs/48127140072/artifacts/16206561306) の1,033ファイルを独立に照合し、CIで展開後のCLI起動も確認。未署名で、Windows 11実機の画面操作は未確認。旧版と比較した両実行ファイルの差分はCOFFとデバッグ情報のみで、画面に新機能が加わったことを示す配布ではない。
- IGESで有効範囲だけの制御点列を作り、曲面と自動境界を同じ制御点から出力する候補を用意。対象は境界が未指定で、穴がなく、全有効範囲を使う面。独立したOpenCASCADEで、代表2例をIGESからSTEPへ移して再読込し、1面・240 mm²と外接寸法が一致した。NODESの候補はRustビルド・実行ともに未確認。

### 2026-12-09 04:45 JST: STEPの数値範囲とメッシュの最近点

- 外側ノットを除いた曲面でも、パラメータが大きな値に偏っていると、STEPの読み込み後に外接寸法がずれる例を確認。直接書いたSTEPをOpenCASCADEで検証し、ずれた2例はノットを形状を変えずに移動・拡大して正常化すると、面積・外接寸法とも期待値に戻った。NODES候補にはノットの値を丸めず変換できる場合だけ処理する条件を追加。別のコンパイル済み数値モデルで10,000条件を確認し、候補のRustビルドは未実施。
- [#619](https://github.com/07egta/NODES/pull/619) 関連で、[最新mainのLinux版](https://github.com/07egta/NODES/actions/runs/48127140072/artifacts/16200961825) に薄い2面を入力。遠方からの最近点で、面の並び順によって別の面や誤った辺を選ぶ現象を6条件で再現し、保存・再読込後も確認した。近距離の対照4条件は合格。対応する回帰テストを用意したが、候補の実行は未確認。

### 2026-12-09 04:55 JST: IGESの部分領域と曲線の停止点

- IGESの曲面全体ではなく、ファイルが指定した矩形の範囲だけを切り出す候補を作成。480曲面の2,880点を切り出し前後で比較し、有理数モデルではすべて一致。外部のOpenCASCADEで、傾いた有理曲面を含む5例のSTEPが期待した面積・外接寸法になることを確認。穴のある面や領域内で不連続な曲面は対象外で、NODESのRust候補は未ビルド。
- [#1288](https://github.com/07egta/NODES/pull/1288) 向けに、一次・二次の直線状NURBSで、ノットとノットの間にある停止点も判定する候補を作成。最新mainのLinux版は、正確には停止している点を滑らかとする例を正逆2方向で再現した。整数演算の別モデル7,200条件と停止点の前後12条件で接線方向を照合済み。候補のRust実行とマージは未確認。

### 2026-12-09 05:05 JST: 二次・三次の部分曲面と接線判定の高速化候補

- IGESで端がクランプされた二次・三次曲面にも、指定した矩形だけを取り込む候補を追加。独立したOpenCASCADEで6例のSTEPを読み込み、外接寸法と適応積分の面積を照合した。固定の積分では同じ面でも測定値がずれる例があったため、NODES向けの回帰テストは外接寸法で形を確認する。Rust候補は未実行。
- [#1288](https://github.com/07egta/NODES/pull/1288) の厳密な接線判定で、値がゼロと分かる項を省略した。Cで作った独立モデルでは、特定のクランプ済み二次曲線で中央値1.03→0.65 μs、一般のノット列の対照ではほぼ同じ。NODES本体の速度は未測定。最新mainは不均一ノットの停止点とそのすぐ前後をすべて「速さが0」と判定したが、正確には前後の4条件で向きがあることも確認した。

### 2026-12-09 05:15 JST: メッシュ最近点の修正PRを検証に回す

- [#619](https://github.com/07egta/NODES/pull/619) を最新mainに合わせ、既存ブランチの履歴を残して競合を解消。薄い2面の並び順、近距離、真の同距離を保存・再読込後に調べる回帰テストを追加した。元の5条件と新しい10条件は独立した数値モデルで期待値に一致。Rustの実行結果は[新しいCI](https://github.com/07egta/NODES/actions/runs/48151005972)を確認する。mainには未統合。
- [#515](https://github.com/07egta/NODES/pull/515) も更新候補を準備。既存の曲線テストを残しながら、独立した曲面の番号が別の数値と偶然一致しても消えないようにする。整数座標と小数座標の2ファイルをOpenCASCADEで読み、外部対照ではどちらも1面、200 mm²と確認した。候補のRust実行・ブランチ更新は未実施。

### 2026-12-09 05:25 JST: メッシュの最近点を作る計算の検証

- [現行mainのLinux版](https://github.com/07egta/NODES/actions/runs/48127140072/artifacts/16200961825) で、同じ平面上の整数座標の三角形2枚に同じ点を投影。真の最近点は同じだが、片方だけ約 1.67 × 10⁻¹¹ mm ずれ、保存・再読込後にも同じ結果だった。[#619](https://github.com/07egta/NODES/pull/619) が扱う候補同士の比較ではなく、候補点そのものを作る計算の別問題。
- 桁落ちが大きい場合に投影を補正する候補を作成。独立したCの数値モデルでは再現6条件すべてで期待値に一致。別の4,096条件を有理数と比較したところ、改善3,826・同じ257・わずかに悪化13。これは一般の精度保証ではなく、Rust候補の実行と性能検証はまだ。

### 2026-12-09 05:35 JST: IGES修正の検証開始、数値回帰で統合を保留

- [#619](https://github.com/07egta/NODES/pull/619) は[最新CI](https://github.com/07egta/NODES/actions/runs/48151005972)でLinuxのテスト・ビルドが合格。Windowsを確認中。[#515](https://github.com/07egta/NODES/pull/515) も既存テストを残して競合を解消し、整数座標が曲面の識別番号と一致するIGESファイルの回帰テストを追加。[新しいCI](https://github.com/07egta/NODES/actions/runs/48154893336)を開始した。どちらも未統合。
- [#1905](https://github.com/07egta/NODES/pull/1905) は、CIが通った候補で黄金比の極小値が正解より1ビットずれる例を、正負と保存・再読込で再現。前回見つけた累積積の例とは別。修正まで自動マージ対象から外した。整数演算で一度だけ丸める候補はRustのビルド待ち。
- [#1288](https://github.com/07egta/NODES/pull/1288) 向けに、三次Bézier区間の正確な停止点と、その直前・直後を区別する候補を追加。独立したCモデルと有理数の計算を1,800条件で照合。現行版では停止点を滑らかとする例を再読込後にも確認した。三次でも一般の不均一ノット列は対象外で、Rust候補は未実行。

### 2026-12-09 05:44 JST: Linux実行版で最近点の修正を確認

- [#619の署名済みLinux候補](https://github.com/07egta/NODES/actions/runs/48151005972/artifacts/16212074115) を展開し、同梱CLIで2作品を実行。現行mainでは最近点の15条件中7条件が誤り、候補は15条件すべて一致した。両版とも再保存・再読込して同じ結果だった。候補のLinux全対象テストも2,224件合格。Windowsの検証とmainへの統合は別途確認する。
- 候補点同士の比較とは別に、三角形の内部へ候補点を投影する計算を調査。丸め境界や最小の座標値で、今回の候補でも残る誤差を再現した。整数で投影座標を求める候補を作成し、独立モデルで4,212条件を有理数と照合。Rust未実行で、通常経路にもまだ接続していない。
- 同じ候補のLinuxデスクトップ実行ファイルで、既存レポートを指定した起動診断が、先に残っていた通常起動エラーのログを上書きする現象を再現。前の診断レポートは変化なし。ログを分ける候補とテストを作ったが、Windowsでの再現と修正の実行は未確認。

### 2026-12-09 05:54 JST: 数学PRの修正候補を検証に回す

- [#1905](https://github.com/07egta/NODES/pull/1905) に黄金比と累積積の極小値の丸めを直す候補を追加。通常の積計算はそのまま、極小になったときだけ丸め前の情報を保持し、丸めを判定できない場合は整数で再計算する。符号付きゼロと最初に通常範囲へ戻る境界の回帰テストを追加した。CIの整形と関数の組み込み忘れを修正し、[最新版を再検証中](https://github.com/07egta/NODES/actions/runs/48159668027)。自動マージ停止は維持。独立したCモデルの23,853条件は有理数と一致したが、Rustの結果は未確認。
- [#515](https://github.com/07egta/NODES/pull/515) はIGESの回帰を含むLinux全対象テスト2,223件が合格。配布ビルドも成功し、Windowsの確認を開始。[#619](https://github.com/07egta/NODES/pull/619) はWindowsの全対象テスト中。どちらも未マージ。

### 2026-12-09 06:05 JST: Windowsテスト通過と残る最近点の差

- [#619](https://github.com/07egta/NODES/pull/619) のWindows全対象テストが合格。配布用のビルドを実行中で、まだmainに統合していない。[#1905](https://github.com/07egta/NODES/pull/1905) は丸め式を書き換えても値が変わらない標準関数を使い、[最新版](https://github.com/07egta/NODES/actions/runs/48160519433)のコード検査が合格。Linuxテスト中で自動マージ停止を維持。
- 三角形の辺上にある最近点は、候補の座標を正しく丸めても、丸めた座標だけで距離を比べると別の辺を選ぶ例があった。実行版では端点とごく小さな座標にも誤りがあり、保存・再読込後も再現した。距離は分数のまま比較し、座標は最後に丸める候補を作成。独立モデルで投影と距離を2,603条件照合した。Rustの実行と通常処理への組み込みは未実施。

### 2026-12-09 06:16 JST: NURBSドラフト更新と数学テストの入力修正

- [#1288](https://github.com/07egta/NODES/pull/1288) に、停止点とその直前・直後を区別する接線判定や、同一曲線の継ぎ目で丸めだけが作る隙間を除く候補を追加した。継ぎ目を実際にずらした場合や、端のパラメータが異なる場合は隙間を残す。整形の指摘を反映して[再検証中](https://github.com/07egta/NODES/actions/runs/48163099725)。ドラフトのまま。
- [#1905](https://github.com/07egta/NODES/pull/1905) は累積積の追加単体テストが合格。黄金比の回帰テストは入力ノードの範囲制限で止まったため、入力を小さな整数に分けて合成する保存作品へ差し替えた。旧2版で8入力すべてを保存・再読込でき、目的の値が届くことを確認。[修正版CI](https://github.com/07egta/NODES/actions/runs/48162767742) は実行中で、自動マージ停止は維持。
- [#619](https://github.com/07egta/NODES/pull/619) と [#515](https://github.com/07egta/NODES/pull/515) の両OSの全対象テストが合格。どちらもWindowsの配布ビルド実行中で、まだmainには未統合。

### 2026-12-09 06:22（日本時間）

- [#619](https://github.com/07egta/NODES/pull/619) を署名済み [main `f57f983`](https://github.com/07egta/NODES/commit/f57f983aaaa313d7993197d5fd9e6092d5ab4c47) に統合。メッシュから離れた点でも近い辺の取り違えを防ぐ。[統合前の厳密な候補CI](https://github.com/07egta/NODES/actions/runs/48151005972) は Linux 2,224 件・Windows 2,220 件が合格、失敗はともに 0 件。候補と統合コミットのファイル構成は同一で、Windows ZIP の再読込・展開後 CLI の起動も確認済み。[統合後の main CI](https://github.com/07egta/NODES/actions/runs/48163803563) は実行中。
- IGES の [#515](https://github.com/07egta/NODES/pull/515) は旧 main で Linux・Windows の全対象テストに合格。新 main と組み合わせた候補は再検証する。旧候補の結果だけでマージしない。

### 2026-12-09 06:34（日本時間）

- [#595](https://github.com/07egta/NODES/pull/595) の競合を修正。ASCII STL の CR・LF・CRLF を扱う処理と回帰テストを現行 main に合わせた。OBJ の読み込みは変更していない。独立したレコード分割の比較 29,524 件が一致し、同じ四面体を読み込む条件 11 件と不正入力 2 件も確認。[現行 main との候補CI](https://github.com/07egta/NODES/actions/runs/48166305434) は実行中、未マージ。
- [#1905](https://github.com/07egta/NODES/pull/1905) の丸め誤差修正は、[旧 main との候補](https://github.com/07egta/NODES/actions/runs/48162767742) で Linux の全対象テストが成功。Windows と現行 main の検証が残っているため、マージ保留は維持。

### 2026-12-09 06:44（日本時間）

- [#1905](https://github.com/07egta/NODES/pull/1905) の[旧 main ベースのLinux配布物](https://github.com/07egta/NODES/actions/runs/48162767742/artifacts/16220514619)を検証。全対象テスト2,246件が成功、失敗0件。CLIで3作品を保存・再読込し、黄金比や累積積を含む77個の数値が期待値とビット単位で一致した。Windowsと現行 main の再検証を行うため、マージ保留は維持。
- [#515](https://github.com/07egta/NODES/pull/515) の[現行 main との候補](https://github.com/07egta/NODES/actions/runs/48164864837)はLinuxの全対象テストに合格。配布ビルドとWindows検証はまだ完了していない。

### 2026-12-09 07:04（日本時間）

- [#585](https://github.com/07egta/NODES/pull/585) の競合を解消。メッシュ面のごく浅い傾きを0°や180°に丸めてしまうケースを、現行 main の配布CLIで保存・再読込後も再現。#619の回帰テストを残したまま傾きの修正とテストを更新し、[現行 main とのCI](https://github.com/07egta/NODES/actions/runs/48171880771)を開始。未マージ。
- [#595](https://github.com/07egta/NODES/pull/595) は[現行 main とのCI](https://github.com/07egta/NODES/actions/runs/48166305434)のLinuxで全対象2,226件が成功。改行別の形状一致と行番号の回帰も通過。Windowsは実行中。

### 2026-12-09 07:13（日本時間）

- [#1905](https://github.com/07egta/NODES/pull/1905) の旧mainベースの[Linux配布CLI](https://github.com/07egta/NODES/actions/runs/48162767742/artifacts/16220514619)で20作品を保存・再読込。入力値が両版で一致する条件で、累積積の560出力が候補版ではすべて期待ビットと一致。現行mainで同じ確認を行うと203出力に差があった。旧mainベースのWindows全対象テストも通過したが、配布ビルドと現行mainの再検証が残るためマージ保留を維持。
- [#515](https://github.com/07egta/NODES/pull/515) の[現行mainとの候補](https://github.com/07egta/NODES/actions/runs/48164864837)はWindows全対象テストも通過。配布ビルド・展開後の確認は未完了で、未マージ。

### 2026-12-09 07:24（日本時間）

- [#515](https://github.com/07egta/NODES/pull/515) を [main `0026bde`](https://github.com/07egta/NODES/commit/0026bdeb0f12f2f3a119e5687a5c318912f27807) に統合。IGESの点の整数座標を曲面への参照と誤認して曲面が抜ける不具合を修正。[統合前の厳密な候補CI](https://github.com/07egta/NODES/actions/runs/48164864837) はLinux 2,225件・Windows 2,221件が成功し、Windows ZIPの1,033ファイルと展開後CLIを確認。統合コミットのコード内容は検証候補と一致し、[統合後の検証](https://github.com/07egta/NODES/actions/runs/48175516891) も開始。
- [#1905](https://github.com/07egta/NODES/pull/1905) は旧mainでLinux・WindowsのCIに合格し、Windows配布物の構成とハッシュを確認。数値修正を変えずに新mainと組み合わせ、[再検証](https://github.com/07egta/NODES/actions/runs/48175938854) を開始した。新候補の検証が終わるまでマージ保留。

### 2026-12-09 07:33（日本時間）

- [#595](https://github.com/07egta/NODES/pull/595) は[旧mainの候補CI](https://github.com/07egta/NODES/actions/runs/48166305434)でLinux 2,226件・Windows 2,222件が合格。Windows配布ZIPの1,033ファイルと展開後CLIまで確認した。同じ修正を現行 `0026bde` に合わせ、[新しい候補CI](https://github.com/07egta/NODES/actions/runs/48177289689)を開始。未マージ。
- NURBSの [Draft #1288](https://github.com/07egta/NODES/pull/1288) は[旧mainとの候補CI](https://github.com/07egta/NODES/actions/runs/48163099725) で両OSに合格。Windowsの曲線連続性テスト21件、配布ZIPと展開後CLIも確認。Draftは維持し、別々の曲線が許容差付近にあるときの判定は引き続き検証する。

### 2026-12-09 07:44 JST — 長い配線のエラー原因表示を現 main に追従（#524）

- 既存 Ready PR [#524](https://github.com/07egta/NODES/pull/524) の `src/melt.rs` の競合を解消。256 段の上限を作品内のノード数で制限する追跡に替え、深い経路だけ ID を索引化。現 main の名前付き無線接続で実際の原因をたどる処理を残し、260 段を越える配線・壊れた循環・無線接続経由の復旧テストを追加。
- 現 main `0026bdeb`、PR 先端 `b2667121`、GitHub 署名候補 `2d073880`、候補ツリー `2654bab1`。差分は `src/melt.rs` のみ。旧両 OS 合格とは別に [現候補 Check 48179229599](https://github.com/07egta/NODES/actions/runs/48179229599) を開始。未マージ。
- 走査の独立モデル 6,080 ケースで参照実装と一致。旧 main `f57f983` の配布 CLI でも 31〜513 段の正常・エラー計 32 回で評価器の原因は正しかった。いずれも新しい GUI の動作確認ではない。Linux・Windows の新候補 CI を待つ。
- 追記: 最初の現候補は新規テスト 2 箇所の整形で停止し、Windows は未実行。ランナーの差分どおりに整形した `e80eac27`（署名候補 `6884474b`、ツリー `c50085ad`）を同じ PR に反映し、[Check 48179672511](https://github.com/07egta/NODES/actions/runs/48179672511) を開始。動作変更はなく、両 OS の結果はまだ出ていない。

### 2026-12-09 07:52 JST — 数式の貼り付けで途中までの式を確定しない（#586）

- [PR #586](https://github.com/07egta/NODES/pull/586) の競合を解消し、現 main の複数行スクリプト保護と部品パネルのテストを残した。256 文字を超える数式は旧値を保持し、全角入力でも警告する。差分は `src/script_ui.rs` のみ。
- 現 main `0026bdeb`、PR 先端 `a56621e8`、GitHub 署名候補 `7f9c433b`、ツリー `5fa81da4`。[現候補 Check 48180895760](https://github.com/07egta/NODES/actions/runs/48180895760) を開始。旧候補では半角・全角・訂正後の適用の3テストがLinux・Windowsそれぞれで通過したが、現候補の合格ではない。
- 固定した入力処理のモデルでは、6,468 ケースを確認。3,600 件の超過は旧値を保持し、範囲内 2,868 件は適用可能。GUI、Windows の日本語 IME、現候補の両 OS は未確認。未マージ。

### 2026-12-09 07:55 JST — NURBS継ぎ目の退行を検出（#1288、Draft維持）

- 正確に同じ位置の三次NURBS曲線の継ぎ目6例。Linuxの現main `0026bdeb` と旧main `8afcd9fa` は全例で距離0・G2、[Draft #1288](https://github.com/07egta/NODES/pull/1288) の旧資格候補 `dacce6de` は全例で約0.000001032 mm・非連続の判定。現mainと候補は保存・再読込後も同じ結果。1.25 mm離れた対照では両者とも正しく非連続。
- 次回は節点で寄与しない制御点を除外し、実際に寄与する区間だけで完全一致を判定する案と、通常の区間内では最後の制御点を含むことの対照を検証する。Draftのままで未統合。

### 2026-12-09 08:04 JST — 四辺曲面の向きとオフセットの符号を検証

- [PR #524](https://github.com/07egta/NODES/pull/524) の現候補はLinux全ターゲット合格、配布版生成中。[PR #595](https://github.com/07egta/NODES/pull/595) は現候補Linuxで2,227件合格・失敗0、対象のASCII STL 2件も合格。両PRともWindows検証完了前で未マージ。
- [PR #558](https://github.com/07egta/NODES/pull/558)：現main `0026bdeb` のCLIで、端が正しくつながった境界線16通りのうち8通りが入力の向きだけで拒否された。成功8通りは保存・再読込で同じ座標、実際の隙間がある別の16通りは拒否を確認。既存PRの競合修正を手元に用意し、新しいCIは起動していない。
- [PR #587](https://github.com/07egta/NODES/pull/587)：主曲率 +2⁵⁴ と −1/32 mm⁻¹ の曲面で、旧計算は負側曲率を0にする。独立したOCCT検証で −32 mm が局所的な折り返しの境目、−40 mm で接線が逆向きになることを確認。修正案は手元の算術検証のみで、NODES本体では未検証・未統合。

### 2026-12-09 08:12 JST — 浅いメッシュ面の傾きを最新mainで再検証（#585）

- 旧main `f57f983` 上の署名候補 `237d9c91` は、[Check 48171880771](https://github.com/07egta/NODES/actions/runs/48171880771) で Linux 2,226件・Windows 2,222件合格、いずれも失敗0。Windows配布ZIPは中の1,033ファイル、ビルド情報、SHA-256を独立確認済み。CIでは展開したCLIも実行した。Windows実機GUIや署名入りの公開版ではない。
- 別の36例をLinux配布CLIで検証。二方向の微小な傾き、4方向への回転、平行移動、表裏の向き、通常角度を含む。旧main `0026bdeb` は24例で解析値と不一致、旧候補は全36例一致し、実ファイルの保存・再読込後も一致。Windows実機での数値比較ではない。
- 文書のみ更新された現main `b34fa3f5` に、同じ2ファイルの修正を重複なく追従。先端 `e289a404`、署名候補 `9f886302`、ツリー `0f9cc2f9`。[新しいCheck 48184131346](https://github.com/07egta/NODES/actions/runs/48184131346) を開始。現候補の両OS合格前なので未マージ。

### 2026-12-09 08:24 JST — 反転した四辺曲面を最新mainで再検証（#558）

- [PR #558](https://github.com/07egta/NODES/pull/558) の旧署名候補 `65e61144` と旧main `0026bdeb` を、四辺すべてが途中で曲がる同じ作品で比較。旧mainは正しい向き16通りのうち8通りを拒否、旧候補は16通り・各25座標すべてが解析値と一致し、保存・再読込後も一致した。実際に隙間のある対照16通りは両方とも拒否し、既存出力を保持した。
- 本体と既存回帰テストの競合を現main `2460886` に合わせて解消。先端 `6f246fdf`、署名候補 `b1e9c249`、ツリー `7f6cf749`。[新規Check 48186204664](https://github.com/07egta/NODES/actions/runs/48186204664) を開始。現候補の両OS合格前なので未マージ。
- 数式入力の [#586](https://github.com/07egta/NODES/pull/586) は旧候補Linuxで2,228件合格・失敗0、全角を含む回帰テスト3件通過。現mainのCheckは[#1903](https://github.com/07egta/NODES/pull/1903)の新しい待機方式で前回のmain実行に続く。実行中だったPRのCIは重ねて起動していない。

### 2026-12-09 08:33 JST — 旧候補の両OS配布検証とファイル保存の対照

- [PR #1905](https://github.com/07egta/NODES/pull/1905) の旧main `0026bdeb` 上の署名候補 `811d8695` は、[Check 48175938854](https://github.com/07egta/NODES/actions/runs/48175938854) でLinux 2,249件・Windows 2,245件合格、失敗0。Windows配布ZIPの1,033ファイルとビルド情報を独立確認。Windowsで実行したのはCI内の回帰テストと配布CLIの起動確認で、同一の数値110項目の実機比較は未実施。最新mainの合格ではなく、保留ラベルを維持。
- [PR #585](https://github.com/07egta/NODES/pull/585) の `b34fa3f5` 上の候補 `9f886302` はLinux 2,227件合格・失敗0。配布CLIで平行移動・両面の向きを含む36例が解析値と一致し、保存・再読込でも維持。Windows検証中で、現main `2460886` の合格ではない。
- `b34fa3f5` のLinux版で、日本語と空白を含む経路から作品を再読込し、同じSTL（11,808面）を出力できた。既存の通常ファイルへの上書きは成功。出力先がフォルダ、または親フォルダがない場合はエラーとなり、原本・既存出力・フォルダ内の原稿は変わらなかった。WindowsやGUIの保存操作を検証したものではない。

### 2026-12-09 08:35 JST — ASCII STLの旧候補が両OS合格、新mainで再検証（#595）

- [PR #595](https://github.com/07egta/NODES/pull/595) の署名候補 `2b427ae1` は、[チェック](https://github.com/07egta/NODES/actions/runs/48177289689) でLinux 2,227件、Windows 2,223件合格・失敗0。改行種類と行番号・構造の回帰テストが両OSで合格。Windows ZIPとビルド情報、1,033ファイルの整合性も独立確認。
- 自動キューは旧候補を「現行mainを含まない」と保留。同じ2ファイルを現main `2460886` に追従し、先端 `beead9ac`、署名候補 `b2346d69`、ツリー `00300c56` の [Check 48187853031](https://github.com/07egta/NODES/actions/runs/48187853031) を開始。新候補が両OSで合格するまで未マージ。

### 2026-12-09 08:44 JST — 閉じていないメッシュの体積重心を検証（#599）

- 旧main `b34fa3f5` と[PR #599](https://github.com/07egta/NODES/pull/599) の旧署名候補 `6cea8e5d` の配布CLIで28例を比較。旧mainは穴・向き不一致・非多様体を含む不正入力16例にも重心を返した。旧候補は不正20例を拒否し、閉じた8例（空洞・全体の向き反転・平行移動を含む）は保存・再読込後も解析値と一致。拒否時に入力と既存出力は変更しなかった。
- 現main `2460886` 用と [#585](https://github.com/07egta/NODES/pull/585) を含む場合の両方で、対象2ファイルの統合差分を手元に作成済み。#585の傾き修正・既存テストを保つ。変更ファイルが重なるため #599 はまだ更新・マージせず、新しい両OSの検証も始めていない。

### 2026-12-09 08:50 JST — 四辺曲面 #558 の現行候補を Linux で実行

- main `2460886f`・PR head `6f246fdf` の署名済み結合 `b1e9c24992814c5c347349ceba0d410ad5eda470`、[Check 48186204664](https://github.com/07egta/NODES/actions/runs/48186204664)。Linux 通常テスト 2,227 件合格、0 件失敗、27 件無視。別枠の参考試験 8 件も合格。Windows はテスト中のため未マージ。
- [Linux 成果物 16230606958](https://github.com/07egta/NODES/actions/runs/48186204664/artifacts/16230606958) の公開 SHA-256・同梱 BUILD-INFO を検証し、実際の CLI で湾曲境界16通り×25点と保存・再読込、および実際に隙間がある16通りの拒否を確認。
- さらに許容差 0.125 のちょうど・直下・直上、向き16通り、平行移動2通りを独立検証。境界内64例は保存・再読込後も一致し、境界外32例は日本語エラーで拒否。元ファイル・既存出力を保護し、作業用ファイルを残さないことも確認。4辺から作るサンプル曲面の検証で、厳密曲面全般や Windows 実機の証明ではない。

### 2026-12-09 08:54 JST — エラー原因表示 #524 を現行 main で再検証

- [#524](https://github.com/07egta/NODES/pull/524) と [#586](https://github.com/07egta/NODES/pull/586) は旧ベース `0026bdeb` の [Check 48179672511](https://github.com/07egta/NODES/actions/runs/48179672511)・[48180895760](https://github.com/07egta/NODES/actions/runs/48180895760) で、それぞれ Linux 2,228 件・Windows 2,224 件合格、0 件失敗、27 件無視。Linux 参考試験も各 8 件合格。両候補の固有回帰試験 3 件ずつと、展開後 Windows CLI を確認。Windows ZIP は独立検証で各 1,033 ファイル一致。旧候補・未署名 Windows アプリであり、Windows 11 実機 UI や日本語 IME は検証外。
- 保護キューが両PRを「候補が最新でない」と保留。先に #524 のみ現行 main `2460886f` へ追従。差分は `src/melt.rs` 1ファイル。PR head `3fd7e243`、署名済み結合 `8898141778dbb13988a2057751f4e58e5bbec0ff` の [Check 48190969205](https://github.com/07egta/NODES/actions/runs/48190969205) 開始。main は変更なし。#586 の差分は別ファイルで、次に現行候補へ更新できることを確認したが、まだブランチは更新していない。

### 2026-12-09 09:00 JST — 数式入力 #586 の再検証と STL 修正の組み合わせ

- [#586](https://github.com/07egta/NODES/pull/586) は旧候補の両OS合格と、保護キューの旧ベース保留を再確認してから現行 main `2460886f` へ追従。差分は `src/script_ui.rs` のみ。PR head `d7c5075e`、署名済み結合 `6eb7827898e9a579992556ac5927ad855c963617` の [Check 48192079977](https://github.com/07egta/NODES/actions/runs/48192079977) を開始。mainはまだ更新していない。
- 改行対応 [#595](https://github.com/07egta/NODES/pull/595) は現行結合 `b2346d69` の [Check 48187853031](https://github.com/07egta/NODES/actions/runs/48187853031) で Linux 2,227 件合格、0 件失敗、27 件無視。別枠 8 件も合格。Linux 成果物はチェックサムと同梱コミット表示を照合。CLI はインポート非対応なので、CLI の起動をインポート検証には数えていない。Windows は実行中。
- 接触する別パーツの溶接を防ぐ #541 と、面積ゼロのバイナリ面が頂点に影響するのを防ぐ #588 を、#595 と共存できるようローカルで再構成。ASCII 16 例・バイナリ 40 例は独立モデルで確認し、Rust の追加試験案も用意した。ネイティブ実行・PRの更新はせず、#595 の結果を先に待つ。

### 2026-12-09 09:10 JST — Windows ZIP と面の傾きの境界条件を検証

- 直前 main `b34fa3f5` の [Check 48183093700](https://github.com/07egta/NODES/actions/runs/48183093700) は Linux 2,225 件、Windows 2,221 件合格。各 0 失敗、27 無視、Linux の参考試験は別枠 8 件。Windows ZIP の1,033ファイル、コミットとロックファイルの一致、展開後CLIの公式スモークを確認。Windows実機UIは未検証。現行 main `2460886f` の [Check 48184232282](https://github.com/07egta/NODES/actions/runs/48184232282) は先行ジョブ完了後に開始。
- [#585](https://github.com/07egta/NODES/pull/585) の旧ベース候補 `9f886302` の実際のLinux版で、複数面の傾き7例を検証。直前mainでは浅い面の3例が0度または180度に丸められ、候補は7例一致。枝ごとの件数は3・0・4で順序を保持し、保存・再読込後も一致。Windowsはビルド中で、PRブランチは更新していない。
- 別の既存境界バグも両ビルドで再現。メッシュ作成が許す最小の外積長ちょうどでは、表向き・裏向きの水平三角形がどちらも90度になる。直下は作成拒否、直上は0度・180度と正しい。面の傾きノードだけ作成側と同じ境界に揃える修正と再読込の回帰試験を準備した。まだコンパイル・公開・マージはしていない。

### 2026-12-09 09:20 JST — 四辺曲面 #558 を main に統合

- [#558](https://github.com/07egta/NODES/pull/558) を保護キューが `4b5b1fc5` へ統合。テスト済み候補 `b1e9c249` と署名済み main のファイル内容は完全に一致。Linux 2,227 件、Windows 2,223 件合格、各 0 件失敗、27 件無視。Windows ZIP 1,033 ファイルを独立照合し、公式の展開後 CLI スモークも合格。統合後の [Check 48195283586](https://github.com/07egta/NODES/actions/runs/48195283586) は待機中。
- [#585](https://github.com/07egta/NODES/pull/585) の旧候補 `9f886302` も Linux 2,227 件・Windows 2,223 件と ZIP 1,033 ファイルに合格。直前 main `2460886f` に追従して [再テスト 48195209561](https://github.com/07egta/NODES/actions/runs/48195209561) を開始した後、#558 が main に入った。#524・#585・#586・#595 の変更箇所は #558 と重ならないことを確認したが、新しい組み合わせは未検証。未完のチェックは中断していない。
- [#524](https://github.com/07egta/NODES/pull/524) の `2460886f` ベース Linux 成果物では、原因2件を持つ長い配線を16条件で診断。片方だけ直してまだ失敗するケースは8件とも既存の出力を変更せず、両方直すと4件とも保存・再読込できた。これは CLI の評価診断であり、GUI のツールチップを操作した結果ではない。

### 2026-12-09 09:30 JST — GHX の接続順と未対応の後続ノードを実行版で確認

- 現行 main `4b5b1fc5` とファイル内容が同じ Linux 成果物 `b1e9c249` で、合成 GHX の加算ノード1入力へ別々のスライダー2本をつなぐ限定対応を確認。入力A/B、接続順、XML上の並びを変えた8例で、値17・8の出力順が保存・再読込後も一致。
- 重複接続・3本接続・両入力に複数本・未対応のパラメータ型・加算の後続接続の5例は、GHXの情報を診断結果に保持しつつ変換を拒否。元ファイルと既存の変換先を保護した。最後のケースはNODES上で後続の加算を手でつないだ4例では正しく計算され、再読込後も保持。GHX変換の制限であり、Grasshopper実機との完全互換やGHXの再出力を検証したわけではない。
- [#586](https://github.com/07egta/NODES/pull/586) の直前ベース候補はLinux 2,228件と数式ペースト3試験に合格。成果物の識別情報とCLI起動も照合したが、実機IMEは未確認。Windows検証中で今回の追加マージはまだない。

### 2026-12-09 09:40 JST — 四辺曲面の負荷比較と STL の同一性

- [#558](https://github.com/07egta/NODES/pull/558) 前の正確な Linux ビルド `2460886f` と、統合後 main `4b5b1fc5` と同内容の候補ビルド `b1e9c249` を比較。湾曲した4辺の曲面を48件・144件、各31×31の格子で計算。144件の単一コアCLI中央値は旧165 ms、新170 ms、新版で境界の向きを混在させた場合166 ms。実プロセスのピークRSS中央値は順に66.54・65.57・65.48 MiB。この試験の結果で、GUIやWindowsの速度、長時間使用時のメモリを主張しない。
- 両サイズでそれぞれ144点・432点が独立式に一致し、再読込でも同じ。さらに1枚の湾曲面を保存・再読込して、境界の16通りすべてをSTLに出力。三角形2,592枚と開いた外周144辺を持ち、16本のSTLはバイト単位で同じ。閉じたソリッドや印刷適性は確認していない。
- 今回は追加マージなし。STL改行の [#595](https://github.com/07egta/NODES/pull/595) は旧ベースのWindowsテストに通過し、配布版のビルドを待っている。現行mainとの変更箇所が重ならないことを確認し、再検証用の差分だけ準備。ブランチは変えていない。

### 2026-12-09 09:46 JST — STL 改行修正 #595 を現行 main に追従

- [#595](https://github.com/07egta/NODES/pull/595) の旧候補 `b2346d69` は [Check 48187853031](https://github.com/07egta/NODES/actions/runs/48187853031) で Linux 2,227 件、Windows 2,223 件合格、0 件失敗。Windows ZIPを独立に照合し1,033ファイルが一致。公式の展開後CLIも合格。Windows 11実機UIは未検証。
- 保護キューが「候補が最新でない」と保留したため、PRを現行 main `4b5b1fc5` に追従。差分はSTL読み込みとその回帰試験の2ファイル。新しい署名済み候補 `eac1e1e32c773a30a1497d98d98d8ba2d30a1bc6` の [Check 48199020445](https://github.com/07egta/NODES/actions/runs/48199020445) は実行中。mainは変更していない。

### 2026-12-09 09:50 JST — エラー原因表示 #524 を現行 main に追従、頂点法線の境界を再現

- [#524](https://github.com/07egta/NODES/pull/524) の旧候補 `88981417` は [Check 48190969205](https://github.com/07egta/NODES/actions/runs/48190969205) でLinux 2,228件・Windows 2,224件合格。長い接続、循環、復旧の3つの回帰試験も両OSで合格し、WindowsのZIP 1,033ファイルを独立照合。公式の展開後CLIも合格。Windowsの実機UI検証とは別。
- 保護キューが旧ベースを理由に保留したため、現行main `4b5b1fc5` に追従。変更は `src/melt.rs` のみ。署名済み候補 `1ea6200469701f12facba29db7150b7072d675b5` の [Check 48199909450](https://github.com/07egta/NODES/actions/runs/48199909450) を開始。mainは変更していない。
- [#585](https://github.com/07egta/NODES/pull/585) の直前main候補の実行版で、作成可能な最小面積の三角形を水平・垂直、表裏で検証。面法線は正しいのに頂点法線が全てゼロになることを再現した。反対向きの面が本当に打ち消し合う共有頂点はゼロのまま、それ以外の頂点と面の傾きを直す差分と回帰試験を準備。未コンパイルで、進行中のPRは変更していない。

### 2026-12-09 10:00 JST — 数式入力 #586 の再検証とメッシュ順序の実測

- [#586](https://github.com/07egta/NODES/pull/586) の旧候補 `6eb78278` は [Check 48192079977](https://github.com/07egta/NODES/actions/runs/48192079977) でLinux 2,228件・Windows 2,224件、各0失敗。数式の長い貼り付けを安全に扱う3試験も合格。Windows ZIP 1,033ファイルを独立照合。保護キューの旧ベース保留を確認後、`src/script_ui.rs` だけを現行main `4b5b1fc5` へ追従させ、新候補の [Check 48201264778](https://github.com/07egta/NODES/actions/runs/48201264778) を開始。mainは未変更。直前main `2460886f` も両OS・ZIP合格、現行mainの新ビルドはLinuxを開始した。
- [#1913](https://github.com/07egta/NODES/issues/1913) 向けに、現行mainと同じ内容のLinux実行版で既存Rustの面順最適化を試験。8,064面・96,768面で、向きを含む三角形の集合は同一だが、STL内の順序が変わる。大きい例はFIFO16のモデル値が1面あたり3→0.9603。2面に1面残す説明用のモデルでは、二つの領域への割り当てが48,384対0から24,192対24,192へ変化した。この間引きは実際の画面・選択・GPU速度の測定ではない。通常の描画はCPUで深度画像を作る経路があるため、先に画面・選択・メモリを測り、外部ライブラリ追加や無条件の面順変更はしていない。

### 2026-12-09 10:10 JST — 移動したB-repの体積と現行STL候補を検証

- main `4b5b1fc5` と同じ内容のLinux実行版 `b1e9c249`で、回転・移動した押し出し立体36例の和・差・積を試験。32例は閉じた立体として保存・再読込でき、体積は解析値から最大0.000001 mm³未満の差。離れた立体の積4例は空として拒否し、既存の出力先と元ファイルを変更しなかった。印刷やWindows実機の証明ではない。
- X方向に65,536 mm移した6例では、直接演算した最大体積誤差は約5.09×10⁻⁶ mm³。両方の立体を原点付近に移して演算し、結果を元の位置に戻すと最大約2.14×10⁻¹⁰ mm³だった。両方の結果が閉じていることと保存・再読込も確認。6例の実測であり、一般的な精度保証や自動補正ではない。
- [#595](https://github.com/07egta/NODES/pull/595) の現行候補 `eac1e1e3` は [Check 48199020445](https://github.com/07egta/NODES/actions/runs/48199020445) でLinux 2,229件合格、0件失敗、27件無視、別枠8件も合格。Linux成果物をチェックサム・同梱コミット表示・CLI起動で照合。CLIからはSTL取り込みを実行できない。Windows検証中で、追加マージやブランチ更新はしていない。

### 2026-12-09 10:20 JST — メッシュ傾斜の現行候補と、閉じたメッシュ重心の座標精度

- [#585](https://github.com/07egta/NODES/pull/585) は旧候補 `0f24a195` の Linux 2,227・Windows 2,223 成功（失敗0、各27除外）。Windows ZIP は展開配布物1,033ファイルの整合性と抽出CLIを確認。保護された統合が古い候補を保留したため、PR枝だけを更新し、署名付き現行候補 `c4c79038` で [Check](https://github.com/07egta/NODES/actions/runs/48204191640) を開始。main へのマージはまだ。
- 現行 `4b5b1fc5` と過去の #599 候補で、各30件の閉じたメッシュを実バイナリの保存・再読み込み付きで比較。形状に使わない遠い頂点が先頭だと重心がずれ、さらに遠い入力では誤ってゼロ体積として拒否。離れた2つの同体積の閉じた部品で片方だけの重心を返す例も再現。対応候補は各部品を別の原点で積分し、向き付き体積を合成。数値モデル30件と内殻は検証済み、Rust のビルドと現行候補での回帰確認は未実施。#599 の閉じた形状チェックとは分けて統合する。

### 2026-12-09 10:30 JST — 現行版で閉じたメッシュの重心を確認する手順

- 署名付き現行 `4b5b1fc5` の Linux CLI を使用。未使用頂点は「未使用頂点削除」→「体積の重心」。離れた複数部品は「メッシュを部品ごとに分ける」、各部品の「メッシュ符号付き体積」と「体積の重心」から各座標の加重平均を計算する。極端に遠い座標では「点」の範囲制限に代えて、X/Y/Z を結合し「数値リストを点へ変換 (123)」。78評価・保存・再読込／安全拒否の対照で、回避策が成功した34件の最大座標距離誤差は 8.43e-8 mm。内殻の負体積を維持し、合計が0の場合は既存出力を壊さず拒否。交差する部品の物理的な和集合の重心を保証する回避策ではない。Rust 内部修正はまだ未ビルド・未マージ。
- ASCII STL の [#541](https://github.com/07egta/NODES/pull/541) とバイナリ STL の [#588](https://github.com/07egta/NODES/pull/588) は現行の [#595](https://github.com/07egta/NODES/pull/595) 候補 `eac1e1e3` に対し、両順序で重複しない取込コードの合成を現行ツリーで確認。まだ両PRに書き込まず、#595 のWindows・保護付きマージ完了待ち。合成差分のRustテストは未実施。

### 2026-12-09 10:40 JST — 遠いNURBS面の最近点とSTL候補の検証

- [#595](https://github.com/07egta/NODES/pull/595) の現行候補 `eac1e1e3` は Windows 全ターゲットのテストを通過。配布用のアプリ/CLIのビルドとZIP確認は別で、まだマージしていない。
- 署名付き現行 Linux `4b5b1fc5` で、平行四辺形の同じ形を重みの異なるNURBS面で表し、最近点とUVを独立の解析値と照合。原点付近を含む72組を実評価・保存・再読込し、対象座標の上限を越えた48組は元と出力先を変えずに拒否。移動した48組の最大誤差は約0.000122 mm。原点付近の実評価を座標だけ戻す対照では48組すべて基準値と一致。探索時だけ局所点を使い、最後に世界座標へ戻すRust案を用意。既存の探索手順・節点・許容差を維持し、関連する四つのDraftと手元で適用・逆適用を確認済み。Rustビルド・現行候補としてのCIは未実施。

### 2026-12-09 10:50 JST — 曲面最近点の節点区間の丸めを切り分け

- 現行 Linux `4b5b1fc5` で、半径5 mmの有理4分の1円筒曲面に対する最近点・UVを、解析値と照合。通常の節点で96組，片側の節点区間だけを狭くした対照80組を実行し、保存・再読込で同じ値になることを確認。区間が31/33/1024刻みしか表現できないとき、最近点の最大ずれは約0.0424/0.0827/0.00125 mm。狭い区間の60組ではUVがいずれも最も近い刻みにそろった。空間の原点の移動とは別の問題。
- 両軸とも単一区間の一次・二次の曲面に限定し、対応済みの正規化座標で丸めずに探すRust案と円筒の回帰を用意。通常区間や複数区間の分岐は変更しない。Rustのビルドは未実施。 [#595](https://github.com/07egta/NODES/pull/595) ではWindows配布ZIPの作成段階まで進んだ。

追記（10:53 JST）: [#595](https://github.com/07egta/NODES/pull/595) は保護されたワークフローで `59e818c1` としてmainにマージされた。署名と、テスト済み候補 `eac1e1e3` と同一のソースツリーを確認。Linux 2,229・Windows 2,225成功（失敗0、各27除外）、Windows ZIPの1,033ファイルを照合し抽出CLIもCIで成功。新しいmainの別実行と、他PRの新mainへの再確認は今後。

### 2026-12-09 11:00 JST — エラー原因表示の再検証とUVの配線

- [#524](https://github.com/07egta/NODES/pull/524) の旧候補 `1ea62004` は Linux 2,230件・Windows 2,226件、失敗0。配布ZIPの1,033ファイルと展開後CLIを確認。`59e818c1` の保護された一覧が旧候補を保留したため、対象PRのブランチだけを更新。新候補 `6a6305fa` の [CI](https://github.com/07egta/NODES/actions/runs/48209749692) を開始し、まだmainに入れていない。
- 曲面最近点のU・Vを既存の順序付き2要素から別々に取り出し、曲面評価へ配線。32例で保存・再読込と問い合わせ点の変更後も2値を維持し、別ノードの最近点と再評価した点が最大約1.1e-15 mm以内で一致。既存形式を変えないためのRust回帰案は未ビルド。別の2区間NURBS曲線の対照では、表現可能な最良点を直接評価できるにもかかわらず、最近点探索が約0.40 mmずれる例を再現。曲面側の節点丸めとは分けて検証する。

### 2026-12-09 11:10 JST — 数式の再検証と複数曲面のUV配線

- [#586](https://github.com/07egta/NODES/pull/586) の旧候補 `3a647c77` は全ターゲットで Linux 2,230・Windows 2,226合格、失敗0。上限を超えた貼り付けと元の数式保持を含む3テスト、Windows ZIP 1,033ファイル、展開後CLIを確認。保護された再照合が旧候補を保留したため、PRのブランチだけを更新して新しい `7f77ce4e` の[再CI](https://github.com/07egta/NODES/actions/runs/48210958566)を開始。mainには未反映。
- 疎なデータツリーに曲面を複数入れた32例で、既存UVの出力順序（U,V,U,V…）と空の枝を検証。UVを「リスト分割」で2個ずつ、曲面を「枝を分ける」で1枚ずつにすると保存・再読込後も対応が保たれ、曲面を再評価した点は「最近点」と一致。テストしたのは現mainと同一ツリーのLinux配布CLIで、独立した複数出力ポートを実装したわけではない。

### 2026-12-09 11:20 JST — 傾斜修正の再CIと曲面最近点の再利用

- [#585](https://github.com/07egta/NODES/pull/585) の旧候補 `c4c79038` は Linux 2,229件・Windows 2,225件合格、失敗0。浅い傾斜の保存・再読込テストとWindows配布ZIP 1,033ファイルの照合を確認。旧候補を保留した再照合に従いPRブランチだけを更新し、新候補 `a93eb332` で[再CI](https://github.com/07egta/NODES/actions/runs/48212432280)を開始。まだmainには未反映。
- 「曲面の最近点」と「最近点のUV」を個別に計算せず、既存ノードでUVを曲面評価に配線し直す。現行mainと同一ソースツリーのLinux CLI・1スレッド・各21回の新規プロセスの対比較で、48枝の評価中央値が39.13→23.61 ms、プロセス全体は66.68→50.90 ms。別の実グラフで全48点の距離の合計が約2.38e-14 mm、保存・再読込後も一致。コードの高速化やGUIキャッシュの計測ではなく、既存機能だけを使う配線の時短。

### 2026-12-09 11:30 JST — ASCII STLの部品分離とブーリアンの接触条件

- [#541](https://github.com/07egta/NODES/pull/541) の競合を解消し、#595 の CR・CRLF 対応を保ったまま、別々の ASCII STL 部品をまたいで頂点を結合しない変更を対象ブランチに反映。変更はインポーターと回帰テストの2ファイル。現行 main `59e818c1` とブランチ `b6834bab` の署名付き候補 `a6fc0e49` の [CI](https://github.com/07egta/NODES/actions/runs/48213882985) が開始。旧候補の両OS成功は新候補の合格とは分け、まだ main に統合しない。
- 現行 main の公式 Linux CLI で、軸に平行な2立体について面・辺・点の接触、正負の間隔、入力順、座標移動を180例検証。成功した152例は閉じた B-rep、体積誤差の最大は約 1.17e-10 mm³ で、保存・再読込後の値も一致。24例の積は重なる体積がなく、辺だけで接する和の4例も安全に拒否された。辺だけで接する入力への現行メッセージは曲線の確認へ誘導するので、別部品のまま扱うか重なりを作る案内に限定した Rust 差分と回帰を準備した。修正案は未ビルド、GUI・実機印刷の検証ではない。

### 2026-12-09 11:40 JST — 内部空洞のブーリアン計測と曲線の端点

- 現行 main `59e818c1` の公式 Linux CLI で、別々の直方体の工具を順に引く方法と、2個ずつ組み合わせて最後にまとめて引く方法を比較。20個の離れた内部空洞の例は評価中央値 203.28→114.28 ms、プロセス全体は209.06→118.83 ms（1コア・各17回）。一方、8個や12個の貫通穴では順に引く方が速く、単純な左からの結合はさらに遅い場合があった。保存・再読込した9個のSTLは360点の内外判定と87個の向き付きシェル体積を照合。検証対象の直方体配置での配線比較で、カーネル自体の変更や実機印刷検証ではない。
- [#612](https://github.com/07egta/NODES/pull/612) の[過去の公式 Linux 配布物](https://github.com/07egta/NODES/actions/runs/46771065728/artifacts/15566329723)で、開いた部分円弧（反転を含む）と閉じた円を実際に保存・再読込。曲線の中間ノードに厳密に0または1を指定した36例は元の曲線を保持し、それ以外の72例は現 main の結果と同じ。競合を解消する2ファイルの差分を手元で確認したが、現 main と組み合わせたCIはまだ開始していない。先行するPRの検証を優先し、過去の配布物を現行候補の合格とは扱わない。

### 2026-12-09 11:50 JST — B-repの体積計算を共有

- 現行 main `59e818c1` の公式 Linux CLI で、4個の貫通穴を持つ円柱の体積を64箇所で使うグラフを比較。各箇所で測り直す配線と、1個の「B-repの体積」の出力を共有する配線では、評価中央値が782.13→507.24 ms（1コア、15組）。保存・再読込後も全64値が一致した。この曲面例の体積測定は両配線とも理論値より約0.14 mm³小さく、配線変更は精度改善ではない。
- アプリ側でも同じ形状で正常に測れた体積だけを再利用するRust差分と回帰を準備した。失敗・表示メッシュへの代替計算は覚えず、開いた面の扱いは変えない。未ビルドなので、上の時間はこの差分の効果ではなく既存機能の配線比較。先行PRの検証が終わるまでmainには反映しない。

### 2026-12-09 12:00 JST — B-repミラーの出力とSTLの閉じ方

- 現行 main `59e818c1` の公式 Linux CLI で、X・Y反転、原点付近と平面に沿って65,536 mm離した位置、元を残す設定の有無を含む32例を保存・再読込・STL出力まで照合。辺だけで触れる2形状は結合されず、書き出したSTLの共有辺を4枚の三角形が使った（閉じた1部品ではない）。わずかに重ねた場合は1形状、体積47.8125 mm³で理論値と一致。ヘルプを実際の動作に合わせ、和の計算をキャンセルしたときだけ中断を返す修正案を用意。Rustの修正とテストは未ビルドで、GUIや造形可否は断定しない。
- 現行 main の[検証](https://github.com/07egta/NODES/actions/runs/48208592716)は Linux 2,229・Windows 2,225件合格、失敗0。Windowsの[開発用ZIP](https://github.com/07egta/NODES/actions/runs/48208592716/artifacts/16242029459)は1,033ファイルを照合し、CIの展開後CLIも成功。[#541](https://github.com/07egta/NODES/pull/541) は現行候補のLinuxで2,232件・失敗0、[公式Linux配布物](https://github.com/07egta/NODES/actions/runs/48213882985/artifacts/16243756796)を実行した独立40例でも別々のASCII STL部品を保てた。#541のWindowsは実行中、まだマージしていない。

### 2026-12-09 12:10 JST — 数式の貼り付け修正をmainに統合

- [#586](https://github.com/07egta/NODES/pull/586) は12:08:55 JSTに検証を経てmainへマージ。書式の上限を超える貼り付けは途中までの式として反映せず、適用済みの式を保持する。上限ちょうどまで直すと再適用できる。署名済みmain `246cb41b` は両OSで合格した候補 `7f77ce4e` と同一ツリー。[候補のCI](https://github.com/07egta/NODES/actions/runs/48210958566) はLinux 2,232・Windows 2,228件合格、失敗0。数式回帰3件、[Windows ZIP](https://github.com/07egta/NODES/actions/runs/48210958566/artifacts/16244641361)の1,033ファイルとCIの展開後CLIを照合。ZIPのビルド元は候補SHAで、[マージ後SHAのCI](https://github.com/07egta/NODES/actions/runs/48218650232)およびWindows 11実機の日本語入力とは別。
- [#524](https://github.com/07egta/NODES/pull/524) はまだマージしない。旧mainと旧統合候補の公式Linux CLIはバイナリが同じで、1～8,192段の中継を使った回帰比較では、どちらも元のエラーを扱い、失敗時は元ファイルと保存先を保つ。分母を直すと再読込後に終端の答えも復旧する。CLIの確認で、デスクトップのホバー表示改善や新しいmainとの結合検証を代用しない。

### 2026-12-09 12:20 JST — 浅い面の傾斜を再検証、円形配列の終端を明確化

- [#585](https://github.com/07egta/NODES/pull/585) は旧候補 `a93eb332` の Linux 2,231・Windows 2,227件合格、失敗0。[Windows ZIP](https://github.com/07egta/NODES/actions/runs/48212432280/artifacts/16244237900) 1,033ファイルを再照合し、CIの展開後CLIも成功。新しい main `246cb41b` に合わせてPRブランチだけを更新し、候補 `f4af6a77` の[再CI](https://github.com/07egta/NODES/actions/runs/48220321448)を開始。まだマージしていない。旧候補の合格を新候補に引き継いだとは扱わない。
- B-rep 円形配列は±360°に0.000000001°未満まで近い角度を全周扱いし、始点側の部品を重ねない。実際のLinux CLIで33例を保存・再読込。たとえば半径256 mmで4個、359.9999999995°と指定すると、最後は終端近くでなく約270°に置かれる。終端を厳密に置きたい18例では、最後だけ半角のB-rep配列を2回行って各回の2番目を選び、残りに加える既存配線を検証した。ほぼ全周なら最初と最後がほぼ重なるので、印刷や結合を保証しない。挙動は変更せず、ヘルプと回帰のRust案を準備（未ビルド）。

### 2026-12-09 12:30 JST — 別々のB-rep部品を平面で切る

- 独立した直方体を先に結合したB-repでは、残る体積があるのに「平面で切る」「任意の平面で切る」が空だと報告する例を確認。水平面の両側、法線反転、原点付近と座標移動後で再現。切断面に2部品の面がちょうど重なる対照では12例が成功した。失敗したネイティブ保存では元ファイルも保存先も変更されない。
- 検証した直方体に限り、片側を覆う大きさ既知の箱と、結合**前**の各部品を別々に交差させ、最後に残る部品を結合する配線では16例すべてで閉鎖・体積・重心が理論値と一致。保存・再読込後も再現した。結合後に大きな箱で一括交差する方法は同じ16例で失敗した。未ビルドのRust案は「空」を断定せず個別処理を案内するメッセージだけで、切断アルゴリズムの修正ではない。

### 2026-12-09 12:40 JST — ASCII STL部品分離の再CIと切断面の検証

- [#541](https://github.com/07egta/NODES/pull/541) の旧候補 `a6fc0e49` はLinux 2,232・Windows 2,228件、失敗0。ASCII STLの部品分離など3件の回帰と、[Windows ZIP](https://github.com/07egta/NODES/actions/runs/48213882985/artifacts/16246990446) 1,033ファイルの照合、展開後CLIが成功。新main `246cb41b` 上の再照合で旧候補が保留されたので、既存PRブランチのみ更新し、署名付き候補 `0497123d` で[再CI](https://github.com/07egta/NODES/actions/runs/48222740066)開始。まだマージしていない。これはASCIIの部品分離であり、バイナリSTLの頂点結合は別。
- 現行main `246cb41b` と明記された[新しい公式Linux配布物](https://github.com/07egta/NODES/actions/runs/48218650232/artifacts/16245682084)を取得し、SHA・ビルド元・Cargo.lock・CLI起動を確認。前回の「部品ごとに交差してから結合」する16例をこの配布版で保存・再読込・STL出力まで確認し、STLの面の向きと体積、平面上の切断面積が理論値と一致。これは検証した直方体の配線であり、任意形状の切断や造形可能性の保証ではない。

## 2026-12-09 12:48 JST — 現行 main で #524 / #585 の Linux 配布物を確認

- 現行 main は `246cb41b64ea4f1fc496ae1f59d12a03e84dfe3d`（#586 統合済み）。#524 の署名付き候補 `ca320da9f3aec89cdf8cd0f6f0c6d78242910d51` は [Check 48219599747](https://github.com/07egta/NODES/actions/runs/48219599747) の Linux で 2,235 成功・0 失敗・27 保留（別枠の情報用 8 件を除く）。#585 の候補 `f4af6a77692fc01c24bada983ff45423f210725a` は [Check 48220321448](https://github.com/07egta/NODES/actions/runs/48220321448) の Linux で 2,234 成功・0 失敗・27 保留（同上）。両方の配布物を再取得し、SHA-256・コミットスタンプ・Cargo.lock・CLI の help と 723 ノードのカタログを独立確認。Windows は両方とも検証中で、まだマージしていない。
- #585 の Linux CLI で閉じたくさび形など 4 条件の保存・再読込を検証。元の 0°／180° への丸めを再現し、候補では浅い面の約 0.0000001193° と逆向きの約 179.9999998807° が計算値に一致した。開いたメッシュの重心の妥当性は別の #599。#524 は CLI が現行 main とバイト単位で同一で、UI の実操作を確認したものではない。
- main 向け未マージ 864 件のスナップショット（ドラフト 817、非ドラフト 47）。非ドラフトのうち、現行 main 上で検証中は #524／#541／#585 の 3 件。40 件は既存の競合、2 件は GitHub の判定待ち、残る競合なしの 2 件は明示的なマージ不可。まず進行中の 3 件について現行の両 OS の検証を待ち、通常の手順で統合対象か再判定する。

## 2026-12-09 15:34 JST — #585 を main に統合、#524 を最新 main で検証

- [#585](https://github.com/07egta/NODES/pull/585) 微小な面の傾斜修正を通常の統合で反映。署名付き実 main `d48a403a96950fe09721ed95eb97b1b8fda67093` は検証済み候補 `f4af6a77692fc01c24bada983ff45423f210725a` と同一ツリー・同じ順序の両親。[マージ後 Check 48228663964](https://github.com/07egta/NODES/actions/runs/48228663964) Linux 2,234・Windows 2,230 成功、両方失敗 0・保留 27（別枠 Linux 情報用 8 件）。実 Linux 配布物から、0°に潰れていた約 0.0000001193° が保存・再読込後も一致。[実 Windows ZIP](https://github.com/07egta/NODES/actions/runs/48228663964/artifacts/16252765119) の内外ハッシュ、1,033 ファイル、完全スタンプ、Cargo.lock と CI 展開後 CLI を確認。Windows 11 GUI・署名は未検証。
- [#524](https://github.com/07egta/NODES/pull/524) の旧署名候補 `ca320da9` は Linux 2,235・Windows 2,231 成功、失敗 0・保留 27。旧候補の Windows ZIP 1,033 ファイル・完全スタンプ・Cargo.lock を独立照合。正式な再照合が旧ベースを保留したため、通常のブランチ更新で現 main に同期。新 head `40b9d5269911be33600af8015f0fa877c52eeded`、署名付き候補 `a6a345d945cd48e492c12792225d630de365009f`。[Check 48244518097](https://github.com/07egta/NODES/actions/runs/48244518097) を開始、未マージ。
- [#541](https://github.com/07egta/NODES/pull/541) の旧署名候補 `0497123d` も Linux 2,235・Windows 2,231、両方のインポート回帰 39/39、独立した実 Linux 確認 40/40。GitHub は main が進んだため再検証を要求。#524 と重ならない順番で進める。Draft と明示的に保留された PR は対象外。
- 実 main Linux で、斜めの平面と離れた直方体 2 個を独立計算で突合。先に結合すると 16 条件中 13 件で偽の「残る部分がない」。部品ごとに切断、または既知の外形内で傾けた箱と個別に積を取ってから結合する両方式は各 16/16、保存・再読込後の STL 計 32 件で切断面の向き・二重辺・体積と断面積を確認。曲面や一般形状・印刷は未保証。直線・平面で構成され、平面が部品間の隙間を通る限定ケース用のカーネル差分と回帰テストはローカルに保持（Rust 未実行、main 未反映）。

## 2026-12-09 15:45 JST — 現行 main の曲線分割・試験配線・3MF を検証

- 実 main `d48a403a96950fe09721ed95eb97b1b8fda67093` の Linux 配布物を再取得し、SHA-256・コミット・Cargo.lock・CLI を照合。[#524 最新ベースの Check 48244518097](https://github.com/07egta/NODES/actions/runs/48244518097) は Linux 全テスト実行中。#541 は旧候補だけが合格、並行して別のマージをかけず現行検証を待つ。
- 「弦の長さで分割」: 半径 4 mm の正確な円弧で、原点からずれた極端に狭いパラメーター範囲だと 3 点が 2 点になり、別の 1 mm 間隔の試験では分割点が円弧の内側に最大約 0.119315 mm ずれた。20 条件の実ファイルを保存・再読込。入力「曲線」の再パラメーター化だけで、試した 4 条件の出力が正規化した基準と一致し、元の曲線・保存データは変更なし。一般のトリム曲線や周期曲線では未検証。アルゴリズム自体の修正は未反映。
- 同梱の試験配線 v2 は通常オープンを正しく拒否するが、`--edit-ports` への案内が表示されない。通常形式で X/Z を明示的な成分ノードに置き換えた検証用ファイルでは 102/219、Z の配線を X に差し替えた後は 102/202 が保存・再読込で一致。疎な枝 {3;5}/{10;7}/{10;9} と空枝を維持し、X/Y/Z から作った直方体の体積も 266/2,431/1,113,121 mm³ と一致。タグ付き v2 に限る案内差分をローカルで準備（未ビルド、配線表示やファイル形式は変更なし）。
- 3MF Core の実読込 5 件で、同一リソースを離して置いたファイル・辺だけで接するファイル・別色リソース・平坦化したファイルを比較。辺で接する 3 ケースは頂点を共有しない同じ 16 頂点／24 面、同じ位置の頂点 2 点。現行の読込結果は形状のみで、色や元の部品識別子は保存されない。GUI・純正 3MF 書出し・スライサーの検証ではない。

## 2026-12-09 15:53 JST — 円弧の弦分割を局所正規化で再検証

- 現行 `d48a403a` の CLI で、弦分割の「曲線」入力だけを再パラメータ化する検証を既存 4 例から 16 例に拡大。20 ケース（16 変換、4 変換なし）× 2 距離すべてで、保存・再読込後に通常範囲の分割結果とビット単位で一致。原因で 3 点が 2 点になっていた 12 条件が回復。元の曲線・方向・ノットと他の直接評価は同じ。折れ線サンプリングの通常精度を戻すもので、厳密な弦位置の証明ではない。
- 対象を全区間の非周期・二次・単一スパンに限定し、時計がサンプル間隔より粗い場合に限り、弦分割ノード内で一時的に正規化する Rust 差分と回帰テストを用意。一般のトリム・複数スパン・他ノードは従来通り。#612 の既存 2 ファイル差分と別々の順序で適用し、結果が一致。未コンパイル・未公開。
- メッシュ体積の独立試験では、閉じた空洞と離れた逆向き部品が同じ符号和を返すことを確認。閉じていてエッジが正しくても、空洞か実体かは別の判定が必要。#524 は現行候補の検証結果を待ち、#541 は旧候補の合格を新しい main の合格として扱わない。
- 別の個数分割ノードでは、狭い範囲を誤って分けるのではなく精度不足として拒否する。部分曲線の入力で先に元の全区間を再パラメータ化した 6 例は、下流の点・評価・接線とも、最初から通常範囲で作った曲線の結果と保存・再読込後に一致。既に切り出した区間への再パラメータ化は保持できるノット精度によって拒否する。

## 2026-12-09 16:05 JST — #524 の現行 Linux 合格と 3MF の互換条件

- [#524の現行Check 48244518097](https://github.com/07egta/NODES/actions/runs/48244518097) の署名付き候補 `a6a345d945cd48e492c12792225d630de365009f` は Linux 2,237 件合格・失敗0・保留27（情報用別枠8）。原因特定の回帰3件も成功。[Linux配布物](https://github.com/07egta/NODES/actions/runs/48244518097/artifacts/16258360610) のハッシュ、1,032 ファイル、完全コミット、Cargo.lock を照合。CLI のバイトは現行 main と一致、デスクトップ実行ファイルは別。Windows検証は開始済みで、まだマージしていない。
- 5種の同一 3MF 形状で ZIP32／ZIP64 と任意の Production UUID の有無を切り分けた20例を、実 main `d48a403a` のデスクトップ読込で確認。ZIP64 は UUID を除いても非対応、ZIP32 では任意 UUID があると未対応、UUID なしの ZIP32 は5件とも読めた。別の厳格な 3MF 読取では形状・配置・材料割当が全条件で一致。形状を変えない通常書出しの違いで、破損とは限らない。[Production仕様](https://github.com/3MFConsortium/spec_production/blob/master/3MF%20Production%20Extension.md) のうち、同一モデル内の任意 ID だけを読む際に無視する差分と、ZIP64 を具体的に案内する差分をローカルで準備。ZIP64、別モデル参照、必須拡張への対応は加えず、Rust未実行。
- 弦分割のローカル案に、再サンプリングで開閉判定が変わる場合は元の処理を保つ条件を追加。513 ULP の実例でも生のサンプルが 513 点中418点に重なることが分かったため、現在の案は粗い時計の限定修正で、折れ線の全サンプルや厳密曲線上の精度は保証しない。

## 2026-12-09 16:15 JST — #524 の配布物とメッシュ重心の再現

- [#524の現行Check](https://github.com/07egta/NODES/actions/runs/48244518097) の実 Linux 配布版 `a6a345d` と現行 main `d48a403a` の両方で、中継点1・255・256・257・1,024・8,192個の作品を実行。CLIの原因は一貫して元の計算ノードで、失敗時は元ファイルと既存の出力を保護。修正して保存し直すと最終値10を両方で確認。これはヘッドレス検証で、マウスのツールチップや Windows GUI は未確認。Windows CI の完了後に通常のマージ条件を判定し、#541 を続ける。
- 現行版で、閉じた小さな斜めのメッシュは体積が正しくても、未使用頂点や離れたシェルの順序で重心だけが大きくずれる場合があった。5例を保存・再読込し4件で再現。独立した部品なら、現行の「メッシュを部品ごとに分ける」から「体積の重心」へつなぐと、回避4例の部品別の値が解析値と一致。空洞を独立した実体として扱う手順ではない。
- 重心の修正案は、閉じた向きの整ったメッシュを前提に、符号を維持しながらシェルごとに原点を置く。独立数値モデルで上記5例の重心が解析値と一致し、#599 のトポロジー検査と合わせた差分も準備。Rust未実行・main未反映。体積・外寸が同じだけでは妥当性を保証できないことも、メッシュ簡略化で開境界1本・非多様体辺2本が残る実例で確認した。

## 2026-12-09 16:24 JST — 簡略化の閉じ方を検査、重心の遠方誤差を再確認

- [#524の現行Check](https://github.com/07egta/NODES/actions/runs/48244518097) は Linux 合格済み。Windows は 16:03 JST から全テスト、現時点で配布ZIPなし。統合せず検証を続ける。
- 「メッシュの簡略化」で、もともと閉じた面が開く場合に格子を小さくするよう案内して止める差分を用意。頂点の対応・面数が変わらなければ検査を追加せず、まず結果を検査して外れたときだけ元を確認。現行版で格子 1／0.375 mm を8条件保存・再読込し、元が閉じて結果が崩れた2条件だけを止める想定。元から開いたメッシュは対象外。パッチのRust実行・負荷測定は未実施。開境界がないことは、寸法・体積・印刷可否の保証ではない。
- 重心の差分を再点検し、離れた不等体積の部品では、シェルごとの符号付き体積を先に集計し、配置の積の丸め残差も加えるよう変更。独立数値モデルで14例の解析値・ゼロ近傍の拒否を照合。極端に薄い空洞ではなお約0.000006 mmの誤差が残った。簡略化の差分との適用順2通りで同じソースを得た。両方ともRust未実行、main未反映。

## 2026-12-09 16:33 JST — #524 の Windows テスト合格、STL の面方向を検証

- [#524の現行Check 48244518097](https://github.com/07egta/NODES/actions/runs/48244518097) で、署名付き `a6a345d945cd48e492c12792225d630de365009f` の Windows 全テスト段階が 16:28:56 JST に合格。デスクトップ・CLI をビルド中。ZIP・展開後のネイティブ CLI・統合結果はまだ未確認。
- 現行のバイナリ STL は、f32 に丸めた結果が面積ゼロなら書出しを止めるが、面積が残って反対を向く面は書き出す場合がある。実 Linux 9 例を確認し、1 ULP 差の例を含む確実な逆向き 2 例だけを追加で止める区間計算を独立検証。原点近くに移した対照例、正向き・直交の面、OBJ は対象外。丸め後の符号を証明できない面をすべて検出するものではなく、トポロジー・印刷可否とも別。保存前に止める Rust 差分と原ファイル保護テストを準備。未ビルド、main 未反映。
- #541 の旧署名候補を、LF・CRLF・混在＋末尾改行なしの ASCII STL など6条件で再読込確認。別名で宣言した本当に離れた3部品を旧候補は3部品として維持し、同じ宣言内は従来どおり。旧ベースの実物による追加確認で、現行mainとのCIはまだ行っていない。

### 2026-12-09 16:43 JST — 長い配線の原因表示を main に統合
- #524 は通常の統合経路で main `81d759c0149ca1969e0fa13d98c2c6f274322ab2` に反映。検証候補 `a6a345d945cd48e492c12792225d630de365009f` と、実際の統合コミットのツリー・親コミットが一致。
- Check 48244518097：Linux 2,237件・Windows 2,233件合格、両方とも失敗0。Windows ZIPの1,033ファイル、ハッシュ、元のコミットを照合し、展開後のCLIをCIで確認。Windows 11の画面操作は未検証。統合後のCheckは48254298414。
- 次は #541。ASCII STLで別々に宣言した部品の分離を、最新 main と組み合わせて再検証する。旧環境の合格を最新環境の合格とはみなさない。
- #1914 は未統合。CPUのNURBS評価で、原点を移してから戻す計算が一部の小さな座標・接線成分を丸め落とす可能性を数値モデルで確認。通常の曲面・B-rep四例は両方の実行ファイルで保存・再読込・STL出力が一致し、問題の内部サンプルはまだ実行バイナリで未再現。

### 2026-12-09 17:03 JST — STL の再出力と曲面法線の検証
- #541 の旧検証版では、接した二つの直方体を別々に宣言した ASCII STL から2部品として読めた。ただし1本のバイナリ STL に出すと、出力ノードを2個にしても再読込時は1部品に結合した。部品ごとに別ファイルへ出力すると、再読込後も24・60 mm³の各部品を保持した。#541 は未統合。
- #1914 の旧 Linux 成果物で #560 を再検証。零長の重複区間、4.77×10⁻⁷ mm の短い辺、長い辺が続く曲線を保存・再読込し、両方向で指定間隔の5点を回収した。主ブランチとの再検証は別扱い。
- #528 の数値モデルでは、接線成分の誤差が減っても、向き付き法線の誤差が増える有理曲面があった。法線まで改善を確認できる場合だけ切り替える狭い修正案と回帰テストを用意した。Rust 実行・表示速度・最新 main での動作は未検証。

### 2026-12-09 17:23 JST — 統合後の Linux とメッシュ監査の検証
- main `81d759c0149ca1969e0fa13d98c2c6f274322ab2` の Check 48254298414 再試行で、Linux 2,237件合格・失敗0。実際の統合コミットを刻印した成果物 16261363571 を照合し、最大8,192個の中継を含むグラフの診断・保存・再読込を確認した。Windowsは別検証中。
- 同じメッシュを体積と材料重量の両方につないだとき、1回の評価内だけ閉鎖・面方向の監査結果を共有する修正案を用意した。別メッシュと別評価では共有せず、計算が中断された結果も保存しない。旧動作の保存・再読込を統合後のLinux版で確認。修正案自体のRustビルド、実時間、メモリは未検証。

### 2026-12-09 17:32 JST — ASCII STL の統合準備
- #541 を最新 main `81d759c0` に合わせて非強制更新。検証候補 `b6469912b4344394e897492fad1f9990d37044ac` は、mainとの差分が取り込み処理と回帰テストの2ファイルだけ。Check 48261720105を起動し、未マージ。
- #1914 は旧ベースの Check 48251063906 で Linux 2,256件・Windows 2,252件合格、失敗0。Windows ZIPの1,033ファイルと展開後CLIを確認した。旧ベースの合格を最新 main に流用せず、手動レビューと曲面法線の精度確認を残す。

### 2026-12-09 18:03 JST — 統合後のWindowsとSTL再読込
- 現行 main `81d759c0` の Check 48254298414 は Linux 2,237件・Windows 2,233件合格、失敗0。成果物 16264838924 のコミット・1,033ファイル・ハッシュを照合し、展開後のCLIをCIで確認した。実行ファイルは未署名、Windows 11のGUIは未検証。
- #541の現行候補 b6469912 はLinux 2,240件合格、失敗0。公式成果物 16265682322 で、辺が接するASCII STLの別部品を再読込し、2つの閉じた部品とそれぞれの体積を確認した。Windowsは検証中、未マージ。
- バイナリSTLで、有効な生座標から溶接後に退化して破棄される面が、後続の頂点座標に影響する例を現行版と #588 の旧検証版で確認した。#588の生座標での退化面除外とは別に、面を残すと確定してから頂点を登録する修正案を用意。未ビルド。

### 2026-12-09 18:10 JST — 保存・再読込で再現した幾何の境界
- 正式配布の現行 Linux `81d759c0` で、二つの箱の微小な重なりを独立に検算。交差の体積が実際に `2^-14 mm³` ある例を積演算が「空」と判定し、別の `2^-26 mm³` の例で差演算が削るべき角を残したまま成功扱いにした。後者は再読込後の B-rep 頂点とメッシュ体積でも確認。和が同じ例で正しく動いても、積・差の保証ではない。正常対照と実際のゼロ接触を分け、検証用データを保存。
- 同版で、狭いパラメータ範囲を持つ有理半円の「部分曲線」を重ねると、順方向で元の区間始点より約 5.06 mm 外に出た。保存・再読込でも再現。元のノット位置を保てるこの試験曲線に限り、入力を「曲線のパラメータを0〜1に」で正規化すると順逆両方向が解析値に約 `2.52e-15 mm` 以内で一致した。修正を統合したわけではない。
- 閉じた箱を二つ重ねた試験では、メッシュ診断が全項目 0 でも体積は符号付き和の 60 mm³、合体後の実体積は 48 mm³。重心 X も 4.2 と 4.0 mm に分かれた。現行版と旧ベースの #599 を再読込で比較し、正しい空洞の引き算は維持。#599 の効果は開いた形状等の拒否で、自己交差や重なりの検出ではない。
- 統合状況は変更なし。[#541 の正確な検証](https://github.com/07egta/NODES/actions/runs/48261720105) は Linux 合格、Windows の全テスト実行中。六担当で再現と次の候補を分担。新しい検証の重複起動や未検証のマージはしていない。

### 2026-12-09 18:20 JST — 3MF の既存対応を残す統合準備
- [#621](https://github.com/07egta/NODES/pull/621) は古いブランチをそのまま入れると、現行版で読める任意メタデータ付き 3MF を読み込めなくなる。現行 `81d759c0` と旧候補 `3a658aba` を公式 Linux アプリで 12 件比較。現行はメタデータのみ、旧候補は未使用の補助リソースのみを受理し、両方入りはどちらも拒否した。正常対照は両版で 8 頂点・8 面、8,000 mm³。ビルド対象のサポートと壊れた補助リソースは読み込み全体を拒否した。
- 現行のメタデータ対応と三角形グループ対応、既存テストを残したまま、未使用の補助リソースだけを扱う競合解消案を分離。両方入りの正例と、補助リソースを実際に使う負例も準備した。現行ベースに対するソース差分検証までで、PRへの反映とビルドは未実施。
- [#541 の現行ベース検証](https://github.com/07egta/NODES/actions/runs/48261720105) は Windows の全テスト工程を通過し、アプリと CLI のビルド中。ZIP 検証・マージはまだ。

### 2026-12-09 18:35 JST — ASCII STL の部品分離をmainに統合
- [#541](https://github.com/07egta/NODES/pull/541) を通常の保護された経路でマージ。main `7d44a8f7` のツリーと親コミットは合格した候補 `b6469912` と一致。[Check](https://github.com/07egta/NODES/actions/runs/48261720105) は Linux 2,240件、Windows 2,236件が合格・失敗0。接するソリッドを別の閉部品として保持し、単一ソリッドとバイナリの従来の挙動も回帰確認済み。候補の [Windows ZIP](https://github.com/07egta/NODES/actions/runs/48261720105/artifacts/16268440414) は内外ハッシュ、1,033ファイル、展開後のCLIを確認。マージ後の配布版は別途検証中で、実機Windows 11の画面は未確認。
- [#588](https://github.com/07egta/NODES/pull/588) の作業ブランチを、新しいmainに合わせて非強制更新。差分はバイナリSTLの退化面を溶接前に除く処理と専用テストの2ファイルだけ。候補の合格・マージはまだ。
- [#713](https://github.com/07egta/NODES/pull/713) の旧公式候補を実行し、極小係数に同じ倍率を掛けた平面方程式で、同じ平面なのに求めた原点が変わる例を確認。再読込でも `(-0.5, -0.5, 0)` が約 `(-0.7071, -0.7071, 0)` になる。既存ノードの順序を維持した統合案と限定修正・テストをローカルで用意。現行版への公開・Rust検証は未実施。

### 2026-12-09 18:40 JST — STLの書き出し座標と空洞の重心
- マージ済みと同じソースツリーのLinux候補 `b6469912` で、原点から遠いL字部品を実際に書き出して再読込。世界座標のSTLは、閉じた形状のまま体積が約11.1%小さくなった。書き出し用のコピーだけを原点近くへ移してからSTL化すると、この作例では頂点位置・閉形状・体積を保持。組み立て位置が必要なら、元へ戻す移動量を別に記録して再読込後に適用する。STLの標準形式にはその移動量を保存する項目がない。
- 偏った薄い空洞を持つメッシュの重心を、同版で11件の保存・再読込を通して検証。表裏や面の接続に異常がなくても、極薄条件では二つの面群の順序だけで結果が変わる。既存の重心修正案と組み合わせる回帰テストを分離した。修正案は数値モデルまでで、Rustでの合格や印刷可否は未確認。
- [#541 マージ後のCheck](https://github.com/07egta/NODES/actions/runs/48272077053) と [#588 の最新ベースのCheck](https://github.com/07egta/NODES/actions/runs/48272378597) はそれぞれLinuxのテスト中。候補のZIPをマージ後の配布版とは扱わない。

### 2026-12-09 18:50 JST — リスト平滑化の再検証
- [#584](https://github.com/07egta/NODES/pull/584) の旧公式候補と、現行mainと同じソースツリーのLinux版を、別作例で12件比較。極大の有限値で現行版がエラーになる2例と、強さ0で負のゼロが失われる例を確認。旧候補はいずれも保存・再読込まで正しい一方、一定の極小値が0になる例は両方に残った。既存の加重平均・正規分布の修正を残す統合案と、この極小値だけの追加対策を分離。未公開・未ビルド。
- 遠い座標に置いた幅0.0029296875 mmの試験片は、用意したOBJ・mm指定の3MFをLinux版で読み戻すと頂点・体積を保持した。OBJの実書き出しには別作例のCI証拠があるが、この3MFは読込のみ。相手ソフトの単位設定や内部の丸めは別問題で、印刷保証ではない。
- [#541のマージ後ビルド](https://github.com/07egta/NODES/actions/runs/48272077053) と [#588](https://github.com/07egta/NODES/actions/runs/48272378597) はLinux全テスト工程が合格。どちらも配布用ビルド中で、Windowsの結果はまだ。

### 2026-12-09 19:00 JST — マージ後のLinux実物を検証
- [現行mainのLinux配布版](https://github.com/07egta/NODES/actions/runs/48272077053/artifacts/16270400122) で完全SHA `7d44a8f7`、アーカイブと実行ファイルのハッシュ、展開後のCLIを確認。全テスト2,240件合格、別診断8件合格。面全体で接する四面体を同じ名前の二つのASCII STLブロックに分けると、順序を入れ替えても体積1と2 mm³の別部品を保持。一つのブロックにまとめる対照は閉形状の体積計算を拒否した。
- [#588の最新候補のLinux検証](https://github.com/07egta/NODES/actions/runs/48272378597) は2,241件・別診断8件が合格。バイナリSTLの退化面を溶接前に除く回帰と、ASCII部品分離を両方確認。現行mainと#588のWindowsはそれぞれ検証中で、#588は未マージ。

### 2026-12-09 19:10 JST — 頂点だけでつながる面群の曲率を再検証
- [#593](https://github.com/07egta/NODES/pull/593) の対象を、閉じた二つの四面体まで広げて確認。同じ頂点番号だけを共有させると、現行版は形状診断で異常を見つけながら、その頂点に曲率として角度不足 `−π` を返した。旧候補はこの例を拒否し、頂点番号が独立した接触部品と、正しくつながった開いた折れ面は再読込でも計算できた。現行ベースと #599 の重心修正に重ねる差分を整理。未公開・未ビルド。
- [#588のLinux候補](https://github.com/07egta/NODES/actions/runs/48272378597) では、バイナリSTLに保存された面法線のヒントをゼロや逆向きにしても、頂点から計算した向き・体積を保持した。頂点座標を非有限値にした対照は拒否。現行mainと#588のWindows全テストは進行中で、#588は未マージ。

### 2026-12-09 19:20 JST — 累積積の丸めとWindows配布
- [#594](https://github.com/07egta/NODES/pull/594) の旧公式候補と現行Linux版を10件比較。現行版は、ごく小さい途中値が負の0に丸められると、その後に値が戻るべき例でも0のまま。旧候補は負の符号を保って復帰し、本当に0を掛けた場合と、計算範囲を超える途中値を区別した。既存のリスト平滑化修正と両立する統合案を保存。未公開・未ビルド。
- [現行mainのWindows全テスト工程](https://github.com/07egta/NODES/actions/runs/48272077053) が合格し、配布用ビルド中。[#588](https://github.com/07egta/NODES/actions/runs/48272378597) はWindowsの全テスト中で、未マージ。Windows ZIPの公開と展開後の確認はこれから。

### 2026-12-09 19:30 JST — 現行Windows版を検証
- [現行mainのWindows x64 ZIP](https://github.com/07egta/NODES/actions/runs/48272077053/artifacts/16270419650) を検証。配布元の完全SHAは `7d44a8f736e82c39f534561ed6067e5a94395474`、Windowsは2,236件合格・0件失敗・27件対象外。1,033ファイルのハッシュと展開後のCLIを確認した。未署名の開発版で、Windows 11の画面操作や実機描画は未検証。[#588](https://github.com/07egta/NODES/pull/588) も両OSの全テスト工程を通過、Windowsの配布工程は検証中。未マージ。
- [#599](https://github.com/07egta/NODES/pull/599) の重心検証。接する二部品の座標が同じでも、頂点番号を分けたときは体積39 mm³と理論重心を保持。頂点番号を一つ共有すると面のつながりが切れ、現行版はもっともらしい重心を返すが、旧候補は開いた殻とともに拒否した。現行ベースでの統合検証は次の工程。
- [#600](https://github.com/07egta/NODES/pull/600) の旧Linux候補と現行版を24件比較。現行版が極として扱う小さい非ゼロ角で、旧候補は余割・余接の正負と有限値を保存・再読込後も保持し、表現できない大きさだけを区別して拒否。現行の数値修正を残す差分を準備したが、最新ベースでのビルドは未実施。
- 現行Linux版の凹形状で、面接触と小さい正の隙間はUnion後もそれぞれ一部品・二部品と区別できた。一方、真の重なりが1/2048 mm³の例ではUnion・Differenceの体積が理論値と一致し、Intersectionだけが空と判定した。大きな重なりの対照は成功。未修正で、速度・印刷品質の結論ではない。

### 2026-12-09 19:44 JST — バイナリSTL修正をmainへ統合
- [#588](https://github.com/07egta/NODES/pull/588) を `dac48aa80d8bcca6874aae5bbde51c106a82bd45` にマージ。バイナリSTLの退化面を頂点の結合前に除き、残る面の座標が変わらないようにした。検証候補はLinux 2,241件、Windows 2,237件合格。ZIP内1,033ファイルと展開CLIを確認した候補と実マージは同じソースツリー。[実マージ後の配布ビルド](https://github.com/07egta/NODES/actions/runs/48284097326)は別途進行中。
- [#599](https://github.com/07egta/NODES/pull/599) の重心修正は、現行mainに合わせて既存ブランチを `4eb33e21` に更新。変えたのは実装と回帰テストの2ファイルのみ。[統合候補のCI](https://github.com/07egta/NODES/actions/runs/48284369550)を開始し、未マージ。
- [#609](https://github.com/07egta/NODES/pull/609) の現行版と旧候補を36件比較し、成功時の保存・再読込と、拒否時の既存ファイル保持を確認。旧候補は符号付きの極小値で丸めの1目盛ずれを解消し、倍率±1兆の範囲を維持。浮動小数点の黄金比を用いる仕様で、無理数としての全桁精度は保証しない。最新ベース用の差分を作成し、未ビルド。
- 凹形状のBooleanで、浅い重なりを見逃す切替点はこの作例では拡大・入力順・座標移動で変わらなかった。既存のサンプリングの検出数が5点から6点に変わる位置と一致。実際の分岐を計測するテスト案を用意し、許容差は変えていない。

### 2026-12-09 22:26 JST：#918 の Linux 検証と対象コミットの確認

- [#918 の Linux ジョブ](https://github.com/07egta/NODES/actions/runs/48297846360/job/148281879429) は、旧ベースの `b5822a1` で 2,297 件合格・失敗 0・除外 27。別枠の診断は 8 件合格。円柱・円錐・球・トーラスの 3DM 曲面読み込みテストを確認。曲面の 3DM 書き出しは引き続き対象外。
- 同じジョブの Linux 開発用 ZIP（16289301013）は SHA-256 と内部のビルド情報を照合し、CLI が起動することを確認した。実行したのは旧候補の Linux CLI で、GUI や Windows 11 の動作確認ではない。
- 現行の候補 `5aff937` は同じソースツリーだが、第 1 親が `ce63f51` で旧候補とは異なる。この結果を現行候補の合格扱いにはせず、現行候補の検証と曲線範囲・継ぎ目の回帰確認が済むまでマージしない。

### 2026-12-09 22:35 JST：#2073 の現行 Linux 候補を確認

- [Linux CI](https://github.com/07egta/NODES/actions/runs/48305229955/job/148307764174) は現行候補 `cd64e7b`（第 1 親 `ce63f51`）を実行し、2,318 件合格、失敗 0、除外 27。別枠の診断は 8 件合格。Linux ZIP（16289157146）の SHA-256、収録ファイルのビルド情報、CLI の起動を照合した。
- この ZIP の CLI で別名保存と再読み込みを行い、黄金比ノードで、符号付きの極小入力に対して期待値と最下位ビットがずれる例を再現。メッシュ断面では、箱の面に接する平面の法線を反転するだけで、閉じた輪郭が出たり消えたりする既存の問題も再現。面を横切る断面は両向きで確認できた。
- Windows は待機中。Linux の合格だけで上記の未収録ケースを合格にせず、候補はマージ保留。修正案はビルド・実機確認前で、リリースには含めていない。

### 2026-12-09 22:55 JST：離れたメッシュの体積重心

- [#2073 の実物の Linux CLI](https://github.com/07egta/NODES/actions/runs/48305229955/job/148307764174)（`cd64e7b`、配布物 16289157146）で、離れた閉じた箱をまとめたとき、体積は解析値に一致する一方で重心だけが大きくずれる例を確認。使われていない遠方の頂点で、正しい箱が「体積がほぼ 0」と拒否される例も確認した。
- 部品ごとの近い座標で体積と重心の計算をしてから集計する修正案を用意。11例の計算モデルで解析値に一致。入れ子の空洞を表す面の向きも保持する。製品の Rust テストや Windows はまだ未確認で、マージしていない。

### 2026-12-09 23:05 JST — メッシュ光線で別々の面が一つにまとまる問題
- [#1620](https://github.com/07egta/NODES/pull/1620) の未実行だった再現例を、検証済み Linux `cd64e7bad630d87e6f35a0b045e85087358da763` で実行。遠い始点からでは 0.25 mm 離れた二面が 1 点に減り、別名保存して再読込しても再現した。16 ケース中 11 ケースで期待より交点が少なかった。
- 別の面の交点は保持し、同じ辺・頂点から生じる丸め差だけをまとめる修正案。計算モデルは 16 ケースと共有辺 10,000 組で期待どおり。Rust/Windows 未検証。点の内外判定や Grasshopper 出力仕様は変更しない。関連する #950 と重ねる前に共有経路を確認し、既存 PR は未マージ。

### 2026-12-09 23:14 JST — 完全に平らな共有辺が選ばれる問題
- 検証済み Linux `cd64e7bad630d87e6f35a0b045e85087358da763` で、まったく同じ方向の面でもゼロでない折れ角が出て、「鋭い辺」のしきい値を 0° にすると誤選択されることを再現。ごく小さな折れを 0°、180° に近い折れを 180° と丸める逆パターンも、別名保存と再読込後まで確認した。
- 角度の求め方を正弦・余弦に統一する局所修正案。計算モデルでは 32 ケースの角度と辺の選択が期待どおり。角度を徐々に変えた 15 万組の比較では、計算式を途中で切り替える案で値が逆に動く例があり、統一案ではなかった。Rust と Windows は未検証。一般的な形状の公差やメッシュの扱いは変えない。

### 2026-12-09 23:24 JST — 辺をかすめただけの光線が内外判定を誤らせる
- 検証済み Linux `cd64e7bad630d87e6f35a0b045e85087358da763` で、閉じた箱の外にある点を内側と判定することを再現。光線が箱の辺に触れるだけの例、薄い箱の表裏が1回の交差扱いになる例、表面直前の交差が消える例を別々に確認。16 例中 10 例で、別名保存・再読込後も誤判定した。
- 辺・頂点をかすめる光線は別方向で調べ、異なる面の交差は個別に数える案。計算モデルでは元の 16 例と追加の箱 2,300 例が期待どおり。判断できない境界付近はエラーとし、Rust・Windows は未検証。

### 2026-12-09 23:35 JST — STEP の継ぎ目と平面の境界を区別
- [#2074](https://github.com/07egta/NODES/pull/2074) の現行 main 上の候補 `8bbeb424aa2bf0e79b994303e7260829c1839527` を確認。頂点に二度戻ることだけでは、周期曲面の継ぎ目なのか、平面で二つの輪郭が一点につながった形なのか判別できない。[Truck の面生成](https://docs.rs/truck-topology/0.6.0/src/truck_topology/face.rs.html#29-44) は別々の輪郭が頂点を共有する場合も同じエラーを返す。
- 既存 CI が拾うルート側に、正しい平面・周期チューブの取り込みと、平面の誤った輪郭の拒否を調べるテスト案を用意。実際の Rust 実行は未確認。カーネル単体テストには別途不足フィクスチャがあり、候補は未マージ。

### 2026-12-09 23:45 JST — 未選択の入力と 3D 選択ズーム
- [#562](https://github.com/07egta/NODES/pull/562) の未選択側未接続を Linux `cd64e7bad630d87e6f35a0b045e85087358da763` で再現。A・B の両方向で、使わない方の入力を要求した。両入力を有効な出力につないだ3対照例では、別名保存・再読込後も2枝（空の枝1つ）と値20が同じ。修正PRの現行候補はまだなく、未マージ。
- [#1017](https://github.com/07egta/NODES/pull/1017) の3D選択ズームと回転中心だけを現行 main に合わせた修正案。既存の全体表示は変更せず、0.001 mm の幅を縮める旧変更を除外。計算モデルで両投影2,000例を確認。Rust・GUIテストは未実行。

### 2026-12-09 23:56 JST — 最近点の短い区間と STL の書き出し精度
- 旧Linux版2種で、閉じた有理曲線の最近点検索が短いノット区間を見落とし、解析値では 0.25 mm のところ 1.0 mm を返す例を保存・再読込後まで確認。既存の探索結果を捨てず、サンプルのない区間だけを最大128点追加で調べる修正案を用意。この例は計算モデルで改善したが、任意の曲線で真の最近点を保証するものではなく、Rust は未検証。
- 別の薄い斜めソリッドでは、移動後も旧Linux版のB-rep頂点は解析値と一致した一方、閉じたバイナリSTLの体積は約5.07%小さくなった。この試験は書き出し精度と元形状の精度を区別するもので、現行配布版や一般的な体積損失率は未確認。

### 2026-12-10 00:06 JST — Linux テスト工程と STL の元ファイルを保つ回避策
- `main` `ce63f51c` の Linux 全対象テスト工程は通過。[#2072](https://github.com/07egta/NODES/pull/2072) は候補 `a0544f4d495cbc81a62258b0630503dc2122b917` で2,298件合格・0件失敗・27件対象外。実物のLinux ZIP `16300615766` を照合し、保存・再読込後に立方体のSTLも確認した。WindowsとSTEP専用の検証が残っており未マージ。
- 旧Linux版の薄い斜め形状2件で、元のプロジェクトを保ったまま、別名保存したコピーの形状だけを原点近くに移してSTLを書き出したところ、寸法・体積・閉じた形状を保てた。STLの絶対位置は変わる。この2件のOBJをNODESから直接書き出す操作や、Windows・実際の印刷は未検証。

### 2026-12-10 00:14 JST — main の実物 Linux ZIP と同梱ガイド
- `main` `ce63f51c848f4d91eea199396165a292f2e11f2d` のLinux検証は2,288件合格、失敗0件。実際のZIP `16297504745` を照合し、展開したCLIで保存・再読込と立方体のSTL書き出しを確認した。Windowsは未確認。
- このZIPと #2072 のZIPで、README の16の参照先は同梱され、6つはリポジトリにだけあった。同梱された日本語ガイドとCLI文書へのリンクを残し、6つだけを対応コミットのオンラインリンクと明示する案を作成。公式ZIPやワークフローは変更していない。

### 2026-12-10 00:24 JST — STLの報告値とファイルの寸法を照合
- 照合済み Linux ZIP（`main` `ce63f51c848f4d91eea199396165a292f2e11f2d`／[#2072](https://github.com/07egta/NODES/pull/2072) `a0544f4d495cbc81a62258b0630503dc2122b917`）で各3例を別名保存・再読込して確認。原点から離した薄い直方体で、CLIは体積 `0.0087890625 mm³` と報告したが、同じ操作で生成したSTLの12面から求めると `0.01171875 mm³`。どの面にも使われない頂点も報告の外形寸法だけを広げていた。原点付近の対照例は一致し、面が潰れる場合は既存ファイルを上書きしなかった。
- 書き出した頂点だけからSTLの寸法と符号付き体積を計算する修正案と回帰テストを作成。STLのファイル内容・保存形式は変えない。修正コードはRustで未実行、Windows未確認、mainへの反映なし。

### 2026-12-10 00:35 JST — STEPテストデータ18点の復元
- [#2075](https://github.com/07egta/NODES/pull/2075) をDraftで提出。main `ce63f51c` と #2072/#2073/#2074 の現行候補で参照される同一の18ファイルを、カーネル移植元と公開原本のGit blobに照合して復元した。コミット `bc6bf3edf03a8344305c419d024425188c7a43c6` はライセンス・出典を含む追加23ファイルのみ。テストコード、アプリ、配布物は変更なし。
- データ不足でテストをビルドできない問題への対処。カーネルのRustテストは未実行で、既知の失敗が直ったことやマージ完了を意味しない。
- 現行mainのLinux実ファイルでBooleanを40例確認。和・差は20例すべて期待どおり。交差の2例では、約0.000977 mm³の重なりがあるのに入力順によって空になった。逆順では解析値どおりの閉じた形状。修正案の検証とWindowsでの確認は未着手。

### 2026-12-10 00:44 JST — 5件マージ後のmainとWeaveの実測
- `main` は署名済み `c231d3d76b5c0d76d6397195c12e897f20812e26`。[#1713](https://github.com/07egta/NODES/pull/1713)／[#1733](https://github.com/07egta/NODES/pull/1733)／[#1734](https://github.com/07egta/NODES/pull/1734)／[#1755](https://github.com/07egta/NODES/pull/1755) のテスト4件と [#1706](https://github.com/07egta/NODES/pull/1706) のWeave変更が入った。[新しいmainのCheck](https://github.com/07egta/NODES/actions/runs/48339122104) の結果と配布物は未確認。
- 同一Linux機で、直前main `ce63f51c` と、Weaveソースが新mainと一致する旧 #1706 の実物 `783b3e70` を比較。35小例で全出力が一致。長い疎なパターンは保存・再読込後の件数・総和・7地点も一致し、各9回のノード処理時間中央値は2,048件で約11.0→0.30 ms、8,192件で約166.9→1.23 ms。特定の入力と2種類の実行物での測定であり、新しいmainそのもの・一般入力・Windowsの速度は未確認。
- #2072〜#2075 と #918 の検証対象は旧main上の候補。現在のmainの結果として扱わず、STEPの追加検証を残す。

### 2026-12-10 00:54 JST — STEP検証データの候補を新しいmainに再接続
- Draft [#2075](https://github.com/07egta/NODES/pull/2075) を `c231d3d` に合わせた。署名済み検証候補 `da18bad2fac3e6571ddc632710c30fdbd7d986e3` は新しいmainとの差分が同じテストデータ・出典・ライセンスの23ファイルのみ。[Check](https://github.com/07egta/NODES/actions/runs/48341646970) は待機中で、カーネルのSTEPテストは未実行。
- [#1905](https://github.com/07egta/NODES/pull/1905) のストリーム切替と新mainのWeaveを同じファイルに競合なく重ねられることを確認。実物の旧Linux版3種類で12例の保存・再読込を比較し、旧 [#562](https://github.com/07egta/NODES/pull/562) の修正版では選ばない側が未接続でも2,050要素を保持。選んだ側が未接続なら既存の保存先を上書きしない。新mainと統合PRの実行を証明するものではなく、動作を確認するための回帰テストを別途作成した。

### 2026-12-10 01:03 JST — STEPの検証データを二重に入れない
- [#2075](https://github.com/07egta/NODES/pull/2075) の元ファイル案と [#2076](https://github.com/07egta/NODES/pull/2076) のgzip案は、展開後の18点がすべて同じSHA-256だった。作業フォルダー上では1,169,755→239,156バイトだが、同じ18点だけを通常相当の設定でGitパックにした比較は234,671→208,632バイト。どちらも通常のアプリ配布物にSTEPデータは入らない。
- この規模なら、既存のテスト読込や依存関係を変えない元ファイル案を優先。gzip案を採るなら、出典のロッド径・穴径を[上流の記載](https://github.com/tangency-labs/solidcraft/blob/1c8bc698015bd6cd3194c3b1fdff1db7d6cf8570/tests/step-regressions/README.md)のφ40・φ8に修正し、データを変えずに1案に絞る。両案とも現行候補でのカーネル一式の実行は未確認。

### 2026-12-10 01:06 JST — #2073旧候補のWindows ZIPを照合
- [#2073の旧候補](https://github.com/07egta/NODES/actions/runs/48305229955/job/148334670981) `cd64e7bad630d87e6f35a0b045e85087358da763` でWindows 2,318件合格・0件失敗・27件対象外。ZIP `16305071951` を取得し、1,043ファイルの目録とハッシュ、ビルドのコミット、同梱の2つの実行ファイルを確認した。開発用成果物で、現行mainのCI、Windows 11でのGUI、個別のSTEPテストは未確認。未マージ。

### 2026-12-10 01:14 JST — 円弧の積分が誤って収束する例と切断面の重なり
- 旧main `ce63f51c` のLinux実物で、半径1 mmの滑らかな有理円弧の弧長0.000372 mmのずれを再現。前後の区間の誤差が打ち消し合う場合を見つけるため、条件に合う短い曲線だけ区間を4分割して再確認する案を作成。Cでの計算再現では相対誤差244 ppm→約1.36×10⁻¹³。健全な対照では数値を変えない。Rustは未ビルドで、全曲線の精度保証ではない。
- 同じ旧Linux実物で、幅4 mmの溝の天井に切断面を合わせると、上下ともプレビューの閉鎖チェックで拒否された。幅5 mm、または幅4 mmで切断面を上下にずらす対照は閉じた立体を返した。公開ノードでの再現で、カーネル単体テスト失敗の原因は未確定。

### 2026-12-10 01:25 JST — 凹四角形の面積を旧候補で再検証
- 斜めの凹四角形を16通り調べた。旧main `ce63f51c` では8通りで面が重なり、面積15 mm²を22.5 mm²と報告した。旧 [#2073](https://github.com/07egta/NODES/pull/2073) の実際のLinux成果物 `16289157146` では、保存・再読込後も16通りすべてが15 mm²で、面の向きも正しい。閉じた形状の表面積も解析値に一致。修正を [#572](https://github.com/07egta/NODES/pull/572) の範囲で現行mainに適用する差分を作ったが、Rustは未実行。旧候補の成功は現行main全体の合格ではない。
- 原点から遠ざけるだけで弧長計算が失敗した三次曲線について、形状を動かさず局所座標で速度を計算する案を作成。限定した入力のC計算では、旧計算で失敗した6例も原点付近と同じ結果。対象外は従来どおりで、Rustでの実行と汎用性は未確認。

### 2026-12-10 01:33 JST — #572の競合解消案と、穴の開いたメッシュの重心検査
- [#572](https://github.com/07egta/NODES/pull/572) の実装とテストを現行main `c231d3d7` に移す差分を作った。競合はテストのimportだけで、既存の光線・内外判定テストは保持。旧Linux候補 `cd64e7ba` の実ファイルでは、元PRの凹四角形8通りすべての面の向きが正しく、標準例は面積10→6 mm²。凸・非平面の対角線と光線・内外判定7例は旧mainと一致し、保存・再読込とSTLも確認。今回の差分自体は未ビルド・未マージ。
- 同じ候補では、3辺が開いたメッシュの体積重心を正しく拒否した。閉じた空洞の符号付き体積・重心は従来どおりで、重なった部品の物理的な和を保証するものではない。現行mainのCIは待機中で、直前の `ce63f51c` のWindowsテストは開始済み。

### 2026-12-10 01:44 JST — 共通部分が元の厚みを返す例を確認
- 旧main `ce63f51c` と旧 [#2073](https://github.com/07egta/NODES/pull/2073) `cd64e7ba` のLinux実物で、押し出し立体の共通部分を各60通り調べた。各6通りで、閉じた形状でも上下に0.000244140625 mmずつ余分に残り、正しい体積95.98828125 mm³に対して96 mm³を返した。保存・再読込でも同じ。断面と高さの範囲をそれぞれ別の立体から決める限定修正案を用意した。同じ断面の別条件は未解決で、候補はRust未ビルド・未マージ。
- 偏心した丸穴の別試験では、閉鎖チェックが正常でも、半径0.375 mmの穴の体積が解析値よりB-rep測定で0.017%、表示用メッシュで2.84%小さかった。寸法精度の測定と、閉じているかの確認は分けて扱う。

### 2026-12-10 01:54 JST — 同じ断面では短い側を残す案と数値ノードの再検証
- 旧Linux実物2つで各32通りを検証。三角柱の断面が厳密に同じでも、入力順によって長い方が残る例を各2件確認した。輪郭の頂点列と上下端を比較して、厳密に内側の場合だけ元の短い立体を残す修正案を作成。同じ外寸でも断面が鏡像の対照は、旧実物でも正しい新規形状を返した。修正案はRust未ビルド・未マージ。
- [#714](https://github.com/07egta/NODES/pull/714) の保存済み作例を両方のLinux実物で比較。最も近い数を選ぶ処理で、旧mainは微小な差のある10例のうち2例で誤選択、修正を含む旧 [#2073](https://github.com/07egta/NODES/pull/2073) は10例すべて正しく、厳密な同点では先頭を保持した。旧成果物の確認で、現行mainのCIとレビューは未完了。

### 2026-12-10 02:04 JST — 円の押し出しは表示の分割数に依存しない
- 旧main `ce63f51c` と旧 [#2073](https://github.com/07egta/NODES/pull/2073) `cd64e7ba` のLinuxで、半径5 mmの円を各32通り押し出した。表示の分割数4と64で、体積と表面積の測定値は同じ。明示的に4分割の折れ線へ変換すると、押し出し体積は円柱の約196.33 mm³から125 mm³へ変わった。一部は保存・再読込でも確認。現行main向けの回帰テストを作成したが、Rustは未実行。
- 押し出し方向は元の処理どおり、水平・今回の斜め断面では断面を反転しても同じ側、正確に鉛直な断面では曲線の向きを反転すると反対側だった。円柱の形の保持と、曲面の面積・体積の近似測定は別に評価した。直前mainのWindowsはテスト段階からビルドへ進み、ZIPはまだ未確認。

### 2026-12-10 02:14 JST — 高さの符号と押し出し方向を確認
- 旧Linux実物2つで、円の断面6姿勢・両方向・高さの正負を各24通り検証。正の高さは法線の+Z成分が正の側へ、鉛直な断面では曲線の向きに沿った側へ押し出され、負では逆になる。鉛直を挟んでわずかに傾けた対照でも方向を確認し、一部は保存・再読込も実行した。「押し出して立体」の説明にこの規則を加える差分を作成。形の計算は変更していない。
- [直前mainのCheck](https://github.com/07egta/NODES/actions/runs/48285624337) と [現行mainのCheck](https://github.com/07egta/NODES/actions/runs/48339122104) はワークフロー上同じ実行枠を使い、mainの実行中ジョブは次のpushで打ち切らない設定。直前mainのWindowsはビルド中、現行Checkはジョブ未開始。新しいZIP・マージは未確認。

### 2026-12-10 02:23 JST — 直前mainのWindows ZIPを検証
- [直前main `ce63f51c` のWindows Check](https://github.com/07egta/NODES/actions/runs/48285624337/job/148406403105) は2,288件合格・失敗0件・対象外27件。開発用ZIP `16311838507` の内外のSHA-256と、1,043ファイルの目録・ハッシュを照合した。同梱 `examples/01.morph` は、同じコミットのLinux CLIで読み込みと評価に成功。正式リリースやWindows 11実機の画面検証ではない。[現行main `c231d3d7` のCheck](https://github.com/07egta/NODES/actions/runs/48339122104) はLinuxジョブが順番待ち。
- [#503](https://github.com/07egta/NODES/pull/503) の分割3MFの配色修正は、現行mainで既存テストを残すように差分を調整した。[#1911](https://github.com/07egta/NODES/pull/1911) の上書き保護と両順で組み合わせ、同じファイルになることを確認。ここでのRustビルド・色やスライサーの動作確認は未実行で、マージはしていない。

### 2026-12-10 02:34 JST — 同梱作例のSTLと、円の法線の極限例
- 直前main `ce63f51c` のWindows ZIPに同梱された花器を、同じコミットのLinux CLIで実際にSTLへ書き出した。11,808面、高さ104 mmで開いた辺は0。無変更で別名保存してから再び書き出してもバイト一致した。スライサーや実機印刷の検証ではない。
- 2つのOutputノードの順序だけを変える例では、`diff-content` は設計内容の差なし、STLは同じ三角形でも並びとハッシュが変わった。旧Linuxビルド2つで再現し、書き出し結果の照合は実ファイル同士で行う説明を準備した。
- 極端に小さいがゼロではない法線で半径5 mmの円を作ると、旧Linuxでは円が指定平面から最大約3.54 mm外れた。保存・再読込後も入力は正しく保持され、円の方向を正規化する処理で修正する案を作成。Rustでの修正版の実行はまだ。現行mainのCIは順番待ちで、新規マージなし。

### 2026-12-10 02:43 JST — STLの丸めで面が逆向きになる例を再現
- 旧Linux実物2つで、原点から65,536 mm離れた小さな四面体をバイナリSTLにすると、面がつぶれず閉じたままでも1面が逆向きになり、実ファイルの符号付き体積が正から負に変わった。原点近くと遠方の余裕ある形状は正常。保存前に元の面と丸め後の面の向きを比較し、反転した場合は既存ファイルを触らず拒否する差分を作成した。Rustでは未実行。
- 極小法線の円の修正案は、丸めを伴う割り算の代わりに、各成分を正確な2のべき乗で拡大する版も作成した。平面・半径に加え、基準軸が切り替わる境界の対照を数値モデルで確認。現行mainのCIは順番待ちで、新規マージなし。

### 2026-12-10 02:53 JST — 閉じた立体と表示用メッシュのエラーを区別
- 旧Linux実物2つで、極薄の楕円を押し出したとき、B-repの位相は閉じていても表示用メッシュは閉じず、体積ノードが「穴をふさぐ」と案内する例を再現した。本当に開いた1面でも同じ案内だった。両者を区別する修正案と対照テストを作成した。体積の計算法は変えておらず、修正版のRustは未実行。
- 楕円の点の評価は保存・再読込後も一致。別の細い楕円（長半径5 mm、短半径1/1024 mm）は形を評価できても弧長が収束せず、さらに細い対照では弧長を計算できた。現時点では弧長の修正とは分けて記録した。現行mainのCIは順番待ち、新規マージなし。

### 2026-12-10 03:05 JST — 既存 #961 の接線修正を別条件で確認
- 旧Linuxの `ce63f51` では大きなノット区間の折れ線で点は評価できたが、接線は不要な二階微分のオーバーフローで40/40件拒否。既存 [#961](https://github.com/07egta/NODES/pull/961) の旧CI実物 `e72d18b` では通常40件・大区間40件とも期待した向き（逆向き・トリム込み）、保存・再読込16件と、本当に一階微分を表現できない対照2件の拒否を確認。
- #961 はDraftで、以前の土台から分岐し接線以外の変更も含む。現行 `c231d3d` へ接線だけ移す差分を手元に保存。再ビルド・レビュー待ちのため、新規PRやマージはなし。
- 短半径1/1024 mmの楕円は積分の分割深さで止まる。旧Linux4条件では計測用に8区間へ分けた弧長を足すと、基準値との差は最大約5.62e−12 mm。元の曲線は変えない。別の旧Linux計測では箱のB-repブーリアン132回、寸法・位相の独立12条件は期待どおり。離れた箱の交差判定ノードが約0.11 msでも、CLI全体は約26 ms。アプリ全体の高速化を示す値ではない。

### 2026-12-10 03:15 JST — 旧統合候補のLinux実物と、離れた直方体の和
- [#1905旧統合候補](https://github.com/07egta/NODES/actions/runs/48338420943) の `fc29293b` は Linux 2,309件＋診断8件合格、失敗0。実際のアーカイブを照合し、Stream Filterの正常入力3条件で2,050項目が保存・再読込後も一致、選択側未接続は元の保存先を変えず拒否。剰余も境界3条件・通常4条件が再読込後まで一致、ゼロ除算は拒否した。
- 剰余だけの既存 [#534](https://github.com/07egta/NODES/pull/534) は変更2ファイルを現行mainに切り分けたが未ビルド。#1905のWindowsは順番待ち。旧候補の結果で現行 `c231d3d` を合格扱いせず、新規マージなし。
- 旧Linuxで離れた直方体の和12条件を検証。逆順・遠方配置でも2つの閉じた部品、個別体積1,989と140 mm³、保存・再読込後のSTLは一致。明確に離れた通常の直方体だけ既存の結合処理に早く渡す差分を作成。接触・装飾付きは従来経路。新しいRustのビルドと同条件の速度比較は未実施。

### 2026-12-10 03:25 JST — 微小な共通部分の取りこぼしと診断からの表示
- 旧Linux `ce63f51` と #1905旧候補 `fc29293b` で回転角柱の積演算を計48条件確認。ある微小な重なり（体積1/262144 mm³）は箱を先にすると空、逆順なら閉じた結果。原点と平行移動先で再現。さらに薄い例は両順とも空。真に離れた・辺で接した対照も空で、空判定を一律には変えられない。
- 診断が対象ノードを覆うときのため「診断を閉じて表示」を追加する差分を手元に作成。通常の移動リンクはそのまま、操作したボタンのキーボードフォーカスだけ解除する。古い診断で移動しないテストも追加。Rustのビルド・実GUIは未検証。
- 現行mainのLinuxと #1905旧候補のWindowsは順番待ち。確認済み条件の違いを区別し、新規マージはなし。

### 2026-12-10 03:36 JST — 直方体の微小な共通部分に限定した修正案
- 旧Linux2版で、追加した重なり幅の境界例8回も正の体積なのに両順で空。断面から求めた面の法線の大きさが旧処理の判定値を下回る境界と一致するが、内部の分岐は実測していない。
- 直線だけでできた2つの直方体に限り、断面の三角形を整数演算で別に確かめてから、既知の面に載せて立体を作る差分を手元に保存。一般の許容差や空判定は変えない。断面モデルは1,600例の厳密な有理数計算と照合。修正後のRustは未ビルドで、現行mainのCIは待機、新規マージなし。

### 2026-12-10 03:46 JST — 縦長楕円の弧長と積演算の入力検証
- 旧Linux2版で縦長楕円24件の点座標と保存・再読込を確認。極細の16件だけ弧長が収束せず、通常の8件は成功。元の制御点とノットが完全に一致し、既存計算が深度上限で止まる場合だけ、四半区間の弧長を既存の区間演算で囲う差分を作成した。成功済みの値や弧長から点を探す処理は変えない。Rust未ビルド。
- 微小な積演算の修正案は、元の頂点と各面を作る3点を投影前に検査し、面から外れた境界や内向きの面を拒否する版に更新。数学モデル18項目で照合。実カーネルの検証は未実施、現行mainのCIは引き続き待機。新規マージなし。

### 2026-12-10 03:55 JST — 固定ノードに残った入力配線の検査
- 試験版のタグ付きグラフで、固定済みノードにライブ配線が残っている保存データを読み書きの共通検査で拒否する差分を作成。復元用に保存した入力や、固定した点から出るX/Zはそのまま。通常版v1の扱いは変更しない。旧Linux2版で固定点8件を保存・再読込し、復元情報と出力を照合した。試験版の差分はRust未ビルド。
- 微小な積演算の差分は、面を構成する頂点だけでなく、境界線の向きも表面に一致することを要求する版に更新。頂点が同じまま向きだけを裏返す対照を含む96項目を数学モデルで確認。実カーネルは未検証、現行mainのCIは待機、新規マージなし。

### 2026-12-10 04:05 JST — 診断タブの検索状態を分離
- 「入力とエラー」と「処理時間」で検索語・ページ・スクロールを別々に保つ差分を作成。検索語を編集した側だけ先頭に戻し、もう一方の検索語やページは保持する。画面の切り替えで隠れた検索欄のフォーカスだけを外す。既存の詳細表示・重大度フィルターとも差分を分けた。Rustビルド・実GUI未検証。
- 旧Linuxでは比較コマンドの出力先を閉じると、比較できた場合でもJSONなしで終了コード1になることを確認。案内はまず標準出力のJSONを直接確認する形に修正。積演算には3軸それぞれの検証用テストを追加したが未実行。現行mainのCIは順番待ち、新規マージなし。

### 2026-12-10 04:14 JST — 溝の天井近くで平面分割を検証
- [#2077](https://github.com/07egta/NODES/issues/2077) の公開ノード相当を旧Linux `ce63f51c` で32条件確認。溝の天井から上下に1/8192 mmずらした対照は両側とも閉じ、さらに近い1/131072 mmでは下へずらすと両側成功、上へずらすと下側だけ表示用メッシュの検査で拒否された。
- 保存・再読込8条件では、成功5件は計測した体積・頂点高さ・トポロジーが再読込後も一致し、拒否3件は既存の保存先を変更しなかった。上側の成功結果でも、指定面が天井から1/16777216 mm離れた例では最下点が丸め誤差の範囲で元の天井高さに一致した。これは旧バイナリの結果で、現行版のカーネル単体試験ではない。
- 溝の面を残したまま分割して体積と切断面の高さを検査するRustテストを手元に追加。未ビルド。現行mainのCIは待機中で、新規マージなし。

### 2026-12-10 04:24 JST — 軸に平行な別の支持面を動かさない修正案
- [#2077](https://github.com/07egta/NODES/issues/2077) の旧Linux実行を、完成した溝付き立体をZ方向に64 mmと65,536 mm移動した24条件で確認。元の位置と同じく16件で閉じた結果、8件で表示メッシュの検査が拒否。どちらの位置でも、指定した切断面がごくわずかに上にあるのに既存の溝の高さまで残る場合があった。
- 軸に平行な面に限り、保存された高さが別なら同一面を動かす補助処理の対象から外す差分を作成。一般の許容差は変更せず、数値モデル150条件を照合した。Rust未ビルドで、旧版の実測エラーが直るかは未確認。現行mainのCIは待機中、新規マージなし。

### 2026-12-10 04:34 JST — 薄い直方体の切り残しが保存される問題
- 旧Linux `ce63f51c` の公開ノードで、溝のない40×20×2.5 mm直方体を24条件確認。上面から1/256 mm内側で切ると、本来3.125 mm³残る上側を「残る部分なし」とし、下側は切る前と同じ2,000 mm³のまま。Z方向に65,536 mm移動しても再現。上面と一致・外側の対照は正しく判定した。
- 保存・再読込4条件では、下側の寸法と過大な体積が再読込後も残り、上側の拒否では既存の保存先を上書きしなかった。正確な軸平行直方体と確認でき、内部で切ったのに片側が欠けた場合は、誤った結果を返さない差分を手元に作った。両側の形状を正しく生成する修正ではなく、Rustは未ビルド。現行mainのCIは待機中で新規マージなし。

### 2026-12-10 04:43 JST — 欠けた直方体の上下を作り直す試作
- 軸に沿う直方体を水平に切り、従来処理で片方が欠けた場合だけ、両側を厳密な境界で作り直す差分を手元に作成。元の辺と、新しく作る切断面の周りの辺を区別して由来を記録し、両側とも境界と由来を確認できない場合は結果を返さない。従来処理で両側が返る場合や、支持面が不確かな形状には適用しない。
- 有理数モデル45条件と、既存の分割・回帰テスト差分との適用順12通りを照合した。これはRustの実行結果ではなく、実際の分割、画面表示、保存・再読込は未検証。現行mainのCIは待機中で、新規マージなし。

### 2026-12-10 04:54 JST — Stream Filterの未接続と接続エラーを区別
- 旧Linux3版で、接続されたゲートが保存値と逆のA/Bを選ぶ24条件を照合。[#562](https://github.com/07egta/NODES/pull/562) と旧[#1905](https://github.com/07egta/NODES/pull/1905) 候補では、選ばなかった入力が未接続なら処理を継続。接続済みで上流にゼロ除算があると、選ばない側でもエラーは伝わった。成功10件は空の枝を含め再読込でも一致。失敗14件は既存の保存先を変更しなかった。
- 未選択側の上流エラーにだけ「使わない入力なら配線を外す」案内を出す差分と、ゲート切替・切断後の回復を確認するテストを手元に作成。評価の順序やエラーの扱いは変更しない。Rust未ビルド、現行mainのCI待ち、新規マージなし。

### 2026-12-10 05:03 JST — 小さい形状を見失わないカメラ差分
- [#1017](https://github.com/07egta/NODES/pull/1017) の選択ズーム・回転中心の差分を現行main `c231d3d7` の3ファイルにだけ整合。先に入った[#959](https://github.com/07egta/NODES/pull/959) のサブミリ表示を保持し、1 mmの既定幅は表示できる広がりがゼロのときだけ使う。現行の表示切替とグリッドのテストは変更しない。
- 横長・縦長画面と2投影を含む数値モデル216条件で、従来の全体表示と新しい計算の値を照合。小さい選択範囲と全体表示の倍率が揃う回帰テストも追加した。Rustビルド・実GUIは未確認。現行mainのCIは待機中で、新規マージなし。

### 2026-12-10 15:44 JST — 9件のマージ後の現行mainを両OSで確認
- `c231d3d7` 以降に #599/#918/#1732/#1804/#1977/#1738/#1758/#1258/#733 がmainへ統合済み。現行 `cd928d08` の[通常Check](https://github.com/07egta/NODES/actions/runs/48432094258) はLinux・Windowsとも2,331件成功、失敗0件、30件スキップ。キャッシュの速度比較は未実行。Ready 38件は25件が競合で候補なし、13件が旧mainの候補だった。今回手動マージは行っていない。
- 現行Linuxの実アーカイブ #16369170070 はSHA-256・コミット刻印・Cargo.lockを照合。開いた面・逆向きの一面・非多様体の重心6条件は拒否して別名保存先を保持し、閉じた形4条件は全体を逆向きにした場合も保存・再読込で重心と空の枝を維持した。現行Windowsの実ZIP #16371475415 と別の単一展開アーカイブ #16371360758 は1,047ファイルが一致。Windows 11のGUI・IME・実機は未検証。旧#1905のWindows合格は旧候補のままで未マージ。

### 2026-12-10 15:55 JST — 入出力の統合PRを現行mainで検証開始
- [#2072](https://github.com/07egta/NODES/pull/2072) の既存ブランチに現行main `cd928d08` を取り込み、先端を `589be989` に更新。PR側20ファイルの内容が同じで、現行main側の追加変更も残ることを照合した。GitHubが作成した署名付きの合成候補 `f6c6c620` は両方を親に持つ。[通常Check](https://github.com/07egta/NODES/actions/runs/48491185635) のLinuxが開始。Windowsと結果待ちで、mainは未変更。
- 現行Linuxの「平面で切る」で、40×20×2.5 mmの直方体を上下どちらかの面から1/256 mmだけ内側で切ると、薄片6条件が空と判定され、反対側6条件では切る前の体積のまま保存・再読込できてしまった。中央・1/4 mm・面への接触・外側の対照42条件は期待どおり。上下両方を確認する修正案を手元に保存した。修正案のRustビルドは未実行。
- [#733](https://github.com/07egta/NODES/pull/733) は現行Linux CLIで17条件を新規に保存・再読込し、各STL出力が同一。微小ケージを遠方に置いたままではSTLの座標精度不足を検出して既存ファイルを保持した。Windows実機GUIや印刷適性の検証ではない。

### 2026-12-10 16:04 JST — 後続の統合から重複を分離
- [#2072](https://github.com/07egta/NODES/pull/2072) の[通常Check](https://github.com/07egta/NODES/actions/runs/48491185635) はLinuxのfmt・Clippyを通過し、全ターゲットテスト中。Windowsは未開始。同期時の自動マージ起動はジョブ開始前に失敗したが、通常Checkとは別。mainへの追加マージなし。
- [#2073](https://github.com/07egta/NODES/pull/2073) と #2072 の重複7ファイルは #2072 側に残す構成にした。別の4ファイルを現行mainと照合し、テキスト上の競合が出ない合成でも容積重心の同名テストモジュールが二重になることを確認。mainのテストを残し、未統合の頂点曲率テストだけ加える差分を手元に保存。まだビルド・公開していない。
- [#2074](https://github.com/07egta/NODES/pull/2074) は[旧候補のCI](https://github.com/07egta/NODES/actions/runs/48324521648)でSTEPのシーム関連12件中6件が失敗。現行mainの同じ12件は成功。テキスト上は #2072 と競合しなくても、未認証の形状まで検証を迂回するため保留。
- 現行Linux CLIで、薄い板・非対称な空洞・原点から離れた複合B-repの28条件を独立した体積式で照合。すべて保存・再読込で一致し、最大誤差は重心 `8.00e-11 mm`、体積 `3.79e-11 mm³`。これはCLIの形状テストで、GUIや一般の加工精度は未検証。

### 2026-12-10 16:19 JST — #2072のLinux検証完了、Windows開始
- [#2072の通常Check](https://github.com/07egta/NODES/actions/runs/48491185635) のLinuxは、現行mainとの合成候補 `f6c6c620` を実際にチェックアウト。全ターゲット2,341件成功、失敗0件、30件スキップ。別枠の評価器診断8件も成功。実配布候補 #16375003977 のSHA-256、コミット刻印、Cargo.lockを照合し、展開したCLIのヘルプを実行した。Windowsジョブが開始したが結果待ちで、mainは未変更。
- #2073が含む剰余処理を符号と大きさを変えた48条件で確認。現行Linuxの8条件で仕様上含まれない上限値を返した。旧#2073の実CLIは48件とも期待値と一致し、該当条件は保存・再読込でも一致。重複を除いた新候補は未ビルド。
- 現行Linuxでは、Graftノードと入力ポート側のGraftを含む7つの保存・再読込状態で399の枝を照合。失敗する操作4件では原本と既存の保存先を保持した。別プロセスでの確認であり、キャッシュの速度測定ではない。

### 2026-12-10 16:26 JST — 円筒カットの計測とSTEP単体テストの準備
- 現行Linuxと[#2072](https://github.com/07egta/NODES/pull/2072) のLinux候補で、箱に円筒を通す・縁を切る・接触する・離れる5条件を比較。両版とも保存・再読込後の体積と閉鎖状態は一致。切削3条件の解析値との差は0.0020〜0.0052 mm³、接触と離れている場合は差なし。各条件7測定の演算ノード中央値はおおむね15〜22 msで、ばらつきが重なるため高速化とは判断していない。
- 差演算後にネイティブ形状が同一の場合だけ、演算結果の来歴を残したまま検証済み表示メッシュを再利用するパッチを手元に作成。適用と逆適用は確認した。Rustビルド、実際の再利用、高速化は未検証。
- [#2076](https://github.com/07egta/NODES/pull/2076) の18個のSTEPデータ参照を #2072 の候補に重ね、配置軸・方向ベクトルの追加テスト5件の内容を保持。カーネル単体テストの前提を揃える差分で、まだビルド・公開していない。
- #2072と現行LinuxのCLIは4つの保存・再読込ケースでバイナリSTLがバイト一致。閉じた部品の寸法と体積も確認した。Windowsは全ターゲットテスト中で、追加マージなし。

### 2026-12-10 16:34 JST — 円筒カットの体積を倍率・位置を変えて比較
- 箱を円筒で切る5条件を、倍率3種と配置2種の30条件で確認。現行Linuxと #2072 のLinux候補は同じ閉じた形状・体積を返した。独立したOpen CASCADEの体積は円弧から算出した体積と最大約 `1.05e-9 mm³` 差。NODESの穴あけ体積には基準倍率で約 `0.00522 mm³`、8倍拡大で約 `2.67 mm³` の差が残った。これは別実装との比較で、全形状の誤差上限ではない。
- 「B-rep の体積」と診断の説明に、形状によって体積は近似値であり表示の弦誤差とは別だと記す差分を作成。数値計算や保存形式は変更していない。適用・逆適用を確認し、Rustビルドは未実施。
- [#2072のWindows CI](https://github.com/07egta/NODES/actions/runs/48491185635) は全ターゲットテスト中。結果が揃うまでマージしない。

### 2026-12-10 16:45 JST — 離れた工具の差演算とGHXの保存を検証
- #2072のLinux候補で、箱に当たらない円筒工具を1・4・8・16回つないでも、保存・再読込後の形状と体積は同じ。16回の差演算ノード時間の合計は中央値約248 ms（新規CLI起動で7測定）。箱と工具のXY範囲が確実に離れる場合だけ、メッシュ化せず正しい来歴付きの元形状を返す差分を作成。区間演算のモデル288条件は確認済み。Rustビルドも高速化も未検証。
- GHXのスカラーグラフ2例は現行Linux・候補とも、名前と配線を保ったまま変換・編集・保存できた。未対応の疎な枝、複数値、未知ノードなど7例は、既存の保存先を変更せず変換を拒否。元のXMLと接続は参照用レポートに残る。Grasshopperでの動作互換を確認したわけではない。
- #2076のSTEP原本から円盤と100穴プレートを選び、独立したOpen CASCADEで寸法・体積を照合。損傷ロッドは読み込めたが境界の自己交差で妥当性検査に失敗。NODESの修復成功とは扱わない。[#2072のWindows CI](https://github.com/07egta/NODES/actions/runs/48491185635) は全体テスト中で、追加マージなし。

### 2026-12-10 16:55 JST — 穴付き板の切断とSTLの丸め誤差
- [#2072](https://github.com/07egta/NODES/pull/2072) のLinux候補で穴付き板の切断を20条件確認。8条件はエラーで既存の保存先を保持し、12条件は保存・再読込できた。そのうち6条件は切断されていなかった。Zを65,536 mm移すと、0.125 mm内側の切断でも再現。結果の頂点が残す側の外にあり、それを確認できた場合に拒否する差分を手元に作成した。カーネルの分割を直すものではなく、Rustビルドも未実施。
- Linuxの現行版と候補で、離れた位置に置いた薄い部品のバイナリSTL出力を比較。座標の丸めで面が潰れた3例は書き込みを拒否。一方、閉じたSTLでも厚さ0.0078125 mmが0.00390625 mmになった例があり、CLIが示した入力寸法とは異なった。形の閉鎖と寸法の保持は別に確認する必要がある。
- #2076のSTEPデータ18件の参照・展開後ハッシュを再現し、破損・途中切れ・参照ずれを検出する検証手順を保存。カーネル単体CIは未実行。[#2072のWindows](https://github.com/07egta/NODES/actions/runs/48491185635) は全ターゲットテスト成功後、配布用アプリをビルド中。mainへの追加マージはない。

### 2026-12-10 17:01 JST — #2072をmainへ統合
- [#2072](https://github.com/07egta/NODES/pull/2072) は17:00:46 JSTに自動マージ。署名付きmain `5ac440be` の親2つとツリーは、Linux・Windowsで検証した統合候補 `f6c6c620` と一致。今回一緒にマージ済みになった個別PRは #459、#471、#503、#529、#555、#556、#575、#621 の8件。既存の4件は再計上しない。
- [統合前のCheck](https://github.com/07egta/NODES/actions/runs/48491185635) は両OSで各2,341件成功・失敗0件・30件スキップ。Windows配布ZIPと別のステージZIPの1,047ファイルをSHA-256で照合し、展開したCLIの起動もCIで成功した。Windows 11のGUI・IMEや正式リリースは未確認。[統合後のmain検証](https://github.com/07egta/NODES/actions/runs/48500642675) は別途進行中。
- #2073の残りと #2076のSTEPフィクスチャは、このmainを基準に条件を確認してから進める。通常Checkの成功は、まだカーネルの単体テスト成功を意味しない。

### 2026-12-10 17:15 JST — 遠方の水平切断とSTEP候補の確認
- main `5ac440be` と同じツリーの [Linux候補 `f6c6c620`](https://github.com/07egta/NODES/actions/runs/48491185635) で80条件を評価し、保存・再読込を確認。11条件は拒否して保存先を保持。保存できた69条件のうち9条件で、残す側と反対に頂点があった。穴の底と切断面が重なる一例では、期待約780.37 mm³に対して約1,029.66 mm³。Zを動かさずXYだけ平行移動しても再現した。
- 同じ水平面を使い、既存の「任意平面で切る」で基準点のXYだけを板の近くに置くと、比較した6件すべてで反対側の頂点がなくなり、期待体積と照合できた。水平専用ノードの基準点を遠方の場合だけ形状に寄せるRust差分と回帰テストを手元に作成。差分は未ビルド・未マージ。Windows実機は未検証。
- [#2076](https://github.com/07egta/NODES/pull/2076) の最新署名付き候補 `94d3cfb5` は現mainを親に持ち、レビューした24ファイルとSTEP圧縮データ18件が一致。旧候補の成功は引き継がず、現候補の検証を待つ。[現mainのCheck](https://github.com/07egta/NODES/actions/runs/48500642675) は確認時点でLinuxテスト中、追加マージなし。

### 2026-12-10 17:25 JST — 開発ブランチの統合と複数部品の切断
- GitHubで [#805](https://github.com/07egta/NODES/pull/805)（無効な印刷寸法）、[#1017](https://github.com/07egta/NODES/pull/1017)（選択ズーム・回転中心）、[#1687](https://github.com/07egta/NODES/pull/1687)（曲面の最近点ノードの入力検証）、[#1968](https://github.com/07egta/NODES/pull/1968)（固定入力への接続拒否表示）が順にmainへ統合された。最後に確認した署名付き統合コミットは `1cd585e9`。以前のPRチェックはこのツリーの検証ではない。[この統合後のCheck](https://github.com/07egta/NODES/actions/runs/48504225820) は確認時点で未完了。
- #1017統合後のソースで、#959のサブミリ形状の正の表示範囲と点だけの1 mmフォールバック、両方のテストが残ることを確認。新しい操作のWindows 11実機確認は未実施。#2076のSTEPフィクスチャ候補はまだ `5ac440be` が親のため、最新mainの検証には使わない。
- [Linux候補 `f6c6c620`](https://github.com/07egta/NODES/actions/runs/48491185635) で離れた2部品を結合してから水平切断。30条件中24は保存せず拒否、6は切らずに保存。XY基準点を近づけるだけでは、この複数部品ケースを直せなかった。それぞれを近い基準点で**先に切ってから結合**すると、別の8条件すべてで3,800 mm³を保存・再読込でき、切る側と反対の頂点なし。再現用Rustテストは未ビルドで、本体変更とマージは未実施。

### 2026-12-10 17:35 JST — Flowの統合とLinux配布物の検証
- [#1970](https://github.com/07egta/NODES/pull/1970) の Data Tree の枝・要素順テスト、[#820](https://github.com/07egta/NODES/pull/820) の Flow の中間点で向きが変わる修正が統合された。確認した main は署名付き `45899d58`。[このmainのCheck](https://github.com/07egta/NODES/actions/runs/48505003671) は待機中。#2076の候補 `68cd51de` は署名済みだが親は `da777638` で、新しいmain向けではない。
- 入出力修正直後の `5ac440be` は [Linux Check](https://github.com/07egta/NODES/actions/runs/48500642675) で2,341件成功・0件失敗・30件スキップ、診断8件成功。[配布アーカイブ](https://github.com/07egta/NODES/actions/runs/48500642675/artifacts/16382126979) のSHA-256、ビルド情報、実行ファイルを確認。これは現行 `45899d58` の配布物ではない。Windowsは実行中。
- そのLinux版で、空洞付きの箱を16条件で切断し、保存・再読込とSTL出力を確認。中央を切ると体積は期待値224 mm³に一致し、断面の空洞部と外壁部の点検も通った。離れた部品を別々に切る対策を、空洞を作る内側シェルにそのまま適用しない。また、入れ子の部品、公開入力順、日本語名、改行形式を変えた共有パッケージ12条件は、展開後に元の部品ファイルとバイト一致。部品の評価やGUIは未検証。

### 2026-12-10 17:45 JST — Flowの同一レールと部品配置の保存
- 入出力修正直後のLinux版 `5ac440be` でFlowの16条件を保存・再読込した。直角に曲がるレールの中間点6条件で約0.383 mmずれる、[#820](https://github.com/07egta/NODES/pull/820) より前の挙動を確認。さらに長さの累積丸めでごく短い末端が同一レールでもずれる例と、十分長い末端ではずれない対照を確認。同じ順序・座標のレールの場合だけ組み直さないRust差分を用意。異なるレールの補間と既存の入力制限は変えない。最新mainや修正差分の実行は未確認。
- 部品の読み込みでは、すでに配置上限のノード数に達している場合、配置エラーでも部品定義が残る経路をソースで確認。配置に失敗したら今回追加した定義だけ取り消す差分とテストを用意。Rust・GUI未実行で、本体とmainは未変更。
- [#2074](https://github.com/07egta/NODES/pull/2074) の過去のLinux検証は周期面シーム12件中6件失敗。頂点を再訪するだけでは正しい継ぎ目とは限らず、既存の拒否条件を保つ必要がある。現行main `45899d58` のCI、#2076最新基準の候補、入出力修正直後のWindows検証はまだ確定していない。

### 2026-12-10 18:04 JST — #2073の競合解消とWindows試用ZIP
- [#2073](https://github.com/07egta/NODES/pull/2073) の既存ブランチを `42435e38` に更新。mainにある入出力7ファイルは変更せず、残る21ファイルだけを反映し、既存の配線テストとメッシュ体積重心テストを保持。現main `45899d58` と新headを親とする署名付き候補 `d435fbb6` のツリーが、作成した差分と一致した。[候補のCheck](https://github.com/07egta/NODES/actions/runs/48509671142) と [現mainのCheck](https://github.com/07egta/NODES/actions/runs/48505003671) は別途進行中。マージはまだ行っていない。
- 入出力修正直後の実コミット `5ac440be` は [Windows・Linux Check](https://github.com/07egta/NODES/actions/runs/48500642675) で各2,341件成功・失敗0・30件スキップ。Windowsは追加の配布検査24件成功。同じソース名の2種類のWindowsアーカイブの1,047ファイルを照合し、CIで展開後の同梱CLIのヘルプとカタログ起動を確認。[試用ZIP](https://github.com/07egta/NODES/actions/runs/48500642675/artifacts/16384034628) はGitHubログインが必要。正式リリース・署名済み配布・Windows 11の画面操作検証ではない。
- 旧候補 `f6c6c620` と実マージ `5ac440be` のWindowsアーカイブを比較。内側の1,048ファイル中1,044件一致。異なるのはビルド情報、マニフェスト、2個の実行ファイルで、実行ファイルのコード領域は一致し、差はタイムスタンプとデバッグ識別情報に限られた。現行 `45899d58` の検証の代わりにはしない。

### 2026-12-10 18:16 JST — 任意平面の基準点とSTEP候補のLinux試験
- 入出力修正直後のLinux版 `5ac440be` で、同じ切断面上の基準点だけを変え、X・Y・Z法線と斜めの切断64条件を保存・再読込まで確認。部品近くの32件は期待した体積・残す側に一致。遠い32件では6件が正しく、12件が保存せず拒否、14件は切られていない形が保存された。軸と一致する法線の場合だけ、切断座標と向きを一切変えずに基準点を部品へ寄せるRust差分を用意。斜めの自動修正やRustビルドは未実施。
- [#2076のLinuxチェック](https://github.com/07egta/NODES/actions/runs/48504829660) は署名付き候補 `68cd51de` で2,364件成功・失敗0、診断8件成功。[Linux配布ZIP](https://github.com/07egta/NODES/actions/runs/48504829660/artifacts/16386926185) のハッシュと同梱CLIを照合。候補の親は古い `da777638` で、現行main向けの検証ではない。また、このCheckはカーネル単体テストを代用しない。#2073は別の統合候補で検証中。
- 同じ `68cd51de` のCLIで曲面の最近点を18条件比較。円柱と円錐台の継ぎ目近くで、最近点の座標は正しいのにUVから復元した点がそれぞれ約0.314／0.377 mmずれた。既存の[#1001](https://github.com/07egta/NODES/pull/1001)の改善範囲であり、重複するPRは作らない。

### 2026-12-10 18:24 JST — #2073と現mainのLinux検証
- [#2073](https://github.com/07egta/NODES/pull/2073) の最新main向け署名付き候補 `d435fbb6` は [Linux Check](https://github.com/07egta/NODES/actions/runs/48509671142) で2,390件成功・失敗0・30件スキップ、診断8件成功。実際にそのSHAをチェックアウトしたログ、[候補名付きアーカイブ](https://github.com/07egta/NODES/actions/runs/48509671142/artifacts/16386707331)のハッシュと同梱CLI起動を照合。Windowsは同じCheckで実行中。マージは未実施。
- 実際の現main `45899d58` も別の [Linux Check](https://github.com/07egta/NODES/actions/runs/48505003671) で2,365件成功・失敗0・30件スキップ、診断8件成功。[現mainのアーカイブ](https://github.com/07egta/NODES/actions/runs/48505003671/artifacts/16387258028)もハッシュ、ビルド情報、同梱CLI起動を確認。Windowsは実行中。確認時にmain向けの公開中PRは935件（Draft 906、Draftでないもの29）。候補なしの競合が17件、署名付き候補12件のうち最新mainと正しく組み合わせた候補は#2073だけ。古い候補や保留中のPRは統合していない。
- [#820](https://github.com/07egta/NODES/pull/820) を含む `d435fbb6` の実際のLinux CLIで、直角レールのFlowを旧 `5ac440be` と比較。曲線は期待値あり12件が6→12件成功、三角形メッシュは頂点・面・面積の12件が0→12件成功。保存・再読込後も同じ。人工的な非常に長いレールの末端丸めは別問題として残る。Windows GUI、Grasshopper全体の互換性、性能はこの試験の対象外。
- 任意平面の基準点64条件は `d435fbb6` でも旧版と同じ結果で、遠い点の既知の失敗は#2073と別のまま。周期STEPはOpen CASCADEで縫合した継ぎ目の逆向き2使用と、別の境界2本を持つ未縫合面を区別できた。STEP読み込み時の補修と元トポロジーの正しさは区別し、[#2074](https://github.com/07egta/NODES/pull/2074) の緩和や統合は行っていない。

### 2026-12-10 18:35 JST — 有限値の平滑化とストリーム切り替え
- 実際の現main `45899d58` と [#2073の候補 `d435fbb6`](https://github.com/07egta/NODES/actions/runs/48509671142) のLinux CLIで同じ保存作品を比較。「数列を平滑化」で、入力が有限でも隣接する `2^1023` 同士を先に加算するため、強さ0、0.5、1のすべてで計算エラー。普通の値と正負の大きい値が打ち消し合う対照は保存・再読込とも正常。競合中の [#584](https://github.com/07egta/NODES/pull/584) を基に、従来の有限結果はそのまま、あふれた場合だけ中点と補間で計算し直す差分を用意。[#480](https://github.com/07egta/NODES/pull/480) と二重に取り込まず、強さ0の符号付きゼロと中止判定も保持。修正Rustは未ビルド。
- 「ストリームの切り替え」は、ゲート0・1のどちらでも選んでいない側が未配線だと保存できないことを両Linux版の16条件で確認。両側を接続した対照ではゲート変更が保存・再読込後も反映された。既存 [#562](https://github.com/07egta/NODES/pull/562) に沿う差分を用意。選ばれていない未配線だけを許す狭い修正で、接続済みの上流計算までは省略しない。mainと公開PRは未変更。
- コマンドパレットは現行版にあり、Ctrl+Shift+Pとノード検索の区別や日英検索もLinuxのCIで確認済み。[#700](https://github.com/07egta/NODES/pull/700) の旧実装全体ではなく、パレット上で未対応の上・正面・右・斜めだけを既存の3Dツールバー操作につなぐ差分を用意。Windows等の画面での実行は未確認。
- #2073、現main、#2076の旧候補のWindowsテストは確認時点で継続中。なお、#2073には #741 と、競合扱いの旧PR #486・#532・#534・#564・#572・#593・#600・#609 のコミットがすでに含まれているが、この時点では現mainに未反映。別々の統合は行わない。

### 2026-12-10 18:45 JST — 斜め切断の検証とWindowsテスト通過
- [#2073のCheck](https://github.com/07egta/NODES/actions/runs/48509671142) は、候補 `d435fbb6` のWindows全ターゲットテスト工程が成功し、WindowsアプリとCLIの配布用ビルドへ進んだ。Windowsテスト件数・同梱CLI・ZIPの照合はまだ。現mainは `45899d58` のまま。
- その候補の実際のLinux版で、法線の成分がちょうど0の軸だけ基準点を移す斜め切断を144件検証。X・Y・Zのどれが0か、同じ傾きと異なる傾き、二つの位置、切断面の両側を比較。箱の近くの点48件と頂点付近の点48件は、期待体積・閉じた形状・残す側が保存と再読込で一致。遠い点48件のうち24件は保存できず、24件は切断前の形状を保存した。入力・正規化後とも法線成分が0の軸だけ自動補正する差分を用意し、旧版の軸平行専用案を置き換えた。法線成分がすべて非ゼロの面、複雑な形状一般、修正Rustのビルドはこの結果の対象外。
- B-repの頂点は通常の作品で8点を含む一つの出力。候補のLinux版で枝を逆順にすると同じパスが別の頂点を指す一方、配線は同じで、保存・開き直し後も10ノードの評価は一致した。枝の番号は固定の出力ポートIDではなく、実験中の複数出力形式の検証でもない。
- 現mainのLinux配布物を、ネットワークを使えない別の場所へ移して確認。明示したパスから同梱例3件を再読込でき、花器の半径32→36 mm変更を別名保存・再読込してSTL出力まで通った。Windowsの初回起動やメニューからの例題表示は未検証。

### 2026-12-10 18:54 JST — 最近傍の順序とSTEPフィクスチャの整理
- 署名付き [#2073候補のLinux版](https://github.com/07egta/NODES/actions/runs/48509671142) で「近い順に複数の点」を20条件比較。極小距離の二乗が両方0に丸められる場合と、普通の長さでも丸めで同距離に見える場合を含む6条件で、遠い点が先に出た。真の同距離では入力順が保たれる。単にノルムを置き換えるとまだ同値になるため、曖昧な比較だけ既存の厳密比較を使う [#567](https://github.com/07egta/NODES/pull/567) 向け差分を用意。元のノード型と保存形式は変えない。修正Rustのビルドは未実施。
- 同じ斜めの切断面で、箱の基準点からの距離だけを変える288条件を保存・再読込まで確認。箱の対角線8倍までの試験条件は全件正しく、16倍で誤りや拒否が出始め、64倍以上で試した条件はすべて失敗。先の「4倍を超えたときに、法線成分が0の軸だけ寄せる」修正案を変える根拠はこの試験では出なかった。別の円柱では法線3成分が非ゼロの切断に成功したが、報告体積の合計は解析値より約0.011%小さく、測定と形状のどちらが原因かは未特定。
- [#2075](https://github.com/07egta/NODES/pull/2075) の生STEPと [#2076](https://github.com/07egta/NODES/pull/2076) の圧縮STEPは、展開した18件が同じ。約931 KB小さい圧縮版一つに絞り、円柱ワーク径の出典訂正と元のCC0・MIT文を付ける差分を準備。通常のCIはSTEPカーネル単体テストを実行しないため、専用2件が通るまでは保留。
- #2073に加え、[現mainのCheck](https://github.com/07egta/NODES/actions/runs/48505003671) もWindowsテスト工程を通過し、別々に配布用ビルドを実行中。どちらもこの時点ではWindows ZIP未照合。マージはまだ行っていない。

### 2026-12-10 18:56 JST — #2073を統合
- [#2073](https://github.com/07egta/NODES/pull/2073) の署名付き候補 `d435fbb6` は、[同じCheck](https://github.com/07egta/NODES/actions/runs/48509671142) のLinuxとWindowsでそれぞれ2,390件成功、失敗0、30件スキップ。Windowsは別途配布検査24件も成功し、展開後のCLIが起動した。候補の[試用ZIP](https://github.com/07egta/NODES/actions/runs/48509671142/artifacts/16390919839)と候補名つきアーカイブの1,048ファイルを照合。Windows Server 2022 CIの開発版で、署名済み実行ファイル、Windows 11の画面操作、正式リリースの検証ではない。
- 18:56:09 JSTに[通常の自動マージ](https://github.com/07egta/NODES/actions/runs/48519604539)でmainへ統合。署名付きmain `44bb9ade869c5fc17ec26960effac019f05644d8` の両親とツリーが検証した候補と一致。関連の #486・#532・#534・#564・#572・#593・#600・#609・#722・#723・#741 もGitHub上でマージ済みを確認した。[マージ後のmain Check](https://github.com/07egta/NODES/actions/runs/48519711551) は別に起動され、結果と成果物はまだ。この進展で他のDraftや未検証PRが自動的に合格したことにはならない。

### 2026-12-10 19:05 JST — ブーリアンの測定と次の候補の準備
- [マージ後のmain Check](https://github.com/07egta/NODES/actions/runs/48519711551) は、前のmainの実行をキャンセルしない設定のため、確認時点で待機中。検証済みの候補版から独立した結果として扱う。[#584](https://github.com/07egta/NODES/pull/584) の平滑化修正は、新mainの既存テストを残し、対象3ファイルだけを重ねる場合のツリーを照合。まだ公開・ビルド・マージはしていない。
- 統合したソースと同じツリーの [`d435fbb6` Linux版](https://github.com/07egta/NODES/actions/runs/48509671142) で、同サイズの直方体についてブーリアン12条件を確認。重なる差は250 mm³、接触と分離で差は1000 mm³、和は重なると1250 mm³、それ以外は2000 mm³。重ならない積は「結果が空」として拒否。成功した条件を各13回・順序を混ぜて再計測。ノード時間の中央値は、重なる差13.9 ms、少し離れた差8.8 ms、遠く離れた差2.8 ms。少し離れた和42.7 ms。単一Linux環境での比較用の基準で、改善版やWindowsの速度測定ではない。
- 同じLinux候補で、数値変更と配線変更を別々に保存して開き直し、影響を受ける枝だけが期待値に変わり、独立した枝が変わらないことを確認。別プロセスなので、キャッシュ再利用や高速化は未検証。値ビューアは1ページに枝32本・項目100件ずつで、全角ページ番号と枝ごとの項目移動は候補の両OSの自動テストで成功。「最大500行」としていた日本語ガイドの訂正案を用意した。Windows 11の実機入力は未確認。
- [#2076](https://github.com/07egta/NODES/pull/2076) は新mainの既存テストを保持してSTEPの変更だけを重ね、出典・ライセンスを直す場合のツリーを別途照合した。旧候補のWindowsテスト工程は通過したが、最新main基準でもカーネル単体試験の実行でもないため、まだマージしていない。

### 2026-12-10 19:15 JST — 円弧終点と対称トリムの検証
- 統合済みソースと同じツリーの [`d435fbb6` Linux版](https://github.com/07egta/NODES/actions/runs/48509671142) で、円弧の弧長・点・単位接線を尺度や座標、表示分割を変えて24条件確認。半径約0.00024 mmの円弧を原点から約7.3万 mm離した場合を含め、保存・再読込できた。試した条件の弧長相対誤差は約 `9.9e-9` 以下、位置の差は約 `2.7e-11 mm` 以下。一般のNURBSでの保証ではない。
- ほぼ一周と一周ちょうどの円弧16条件では、理論式で求めた距離を終点として入力すると12件で「区間外」。その12件は、入力がアプリの計算した全長をわずかに超えていた。**同じ曲線の「曲線長」出力を「弧長で評価」の「長さ」につなぐ**と16件すべてで終点を保存・再読込できた。区間外を黙って丸めず、ノード内ヘルプでこの配線を案内する差分を用意。
- [#525](https://github.com/07egta/NODES/pull/525) の「極端な値を除く」を35条件で確認。奇数個のリストで割合1にすると中央も消えて失敗した4条件を再現。両端から同数ずつ削り、奇数では中央を残す既存PRの差分を現main向けに準備した。偶数の全削除エラーは変えない。修正後のRust実行は未確認。
- [新mainのCheck](https://github.com/07egta/NODES/actions/runs/48519711551) は待機を終えてLinuxを実行中。[#584](https://github.com/07egta/NODES/pull/584) の既存ブランチは、現mainの検証が済んでから一度だけ更新する。マージや追加CIはまだ行っていない。

### 2026-12-10 19:25 JST — STLの座標丸めと書き出し前の確認
- 統合済みソースと同じツリーの [`d435fbb6` Linux版](https://github.com/07egta/NODES/actions/runs/48509671142) で、直方体の重なり・面接触・辺接触・点接触・離隔を、原点付近と X=32,768 mm で比較。面接触では一体の閉じた形状になり、辺だけ接触した条件は表示メッシュの作成時に拒否された。辺でつながらない部品を、それだけで印刷できるとは扱っていない。
- 隙間 `1/1024 mm` は両位置で元のB-repに残る。遠い位置からバイナリSTLにすると座標が同じ値に丸められ、独立に読み直したSTLと書き出しレポートで、4本の非多様体辺を確認。同じ完成B-repを原点近くに平行移動して出すと、元作品を変更せずに2部品と隙間を保存できた。STLの閉鎖確認は実際の印刷成功を保証しない。
- 既存のGUI書き出し前チェックはモデル座標、ファイル側は丸め後の座標で検査していた。単一のバイナリSTLの事前チェックだけ、書き出しと同じ精度で判定する差分を用意。分割ファイルや他形式の扱いは変えず、GUIと修正Rustは未実行。
- 型付き点を普通の作品形式に保存する対照では、枝 `{0;1}` は存在しなくても順番1は `{1;0}` を選べる。正しい4条件は保存・再読込後に点と枝が一致し、誤った選択2条件は既存の保存先を壊さなかった。枝パス・枝の順番・ノードの出力口は別物。

### 2026-12-10 19:36 JST — 現行mainのLinux配布物とSTLの見落とし
- マージ後の署名付き `44bb9ade` の [Check](https://github.com/07egta/NODES/actions/runs/48519711551) で Linux の通常テスト2,390件と評価診断8件が成功、失敗0（通常テストの無視30件）。[同じコミットで生成した配布用ZIP](https://github.com/07egta/NODES/actions/runs/48519711551/artifacts/16394039479) のダイジェスト・内側のコミット表示・展開したCLIの起動を確認。Windowsジョブは開始済み。Windows 11実機のGUIを検証したわけではない。
- このLinux版で直方体2つの離隔を18条件、書き出したSTLを別の読み取り処理で確認。原点から約33 m離れた位置で約0.001 mmの隙間が丸めで消えた6条件のうち、4条件は「閉じている」かつ非多様体辺0のままだった。閉鎖判定は面の接触や残存すき間の検査ではない。また220 mmちょうどのモデルが、遠い座標で書き出すと約220.004 mmになった。対照の原点付近では220 mm。
- 単一のバイナリSTLに限り、実際に書き出す座標で閉鎖と寸法を調べ、座標の丸め量と未検査の項目を日本語で表示する差分を用意。ファイルに使われない頂点を寸法に含めず、分割STLと他形式の扱いは変更しない。差分は未ビルド、未公開。
- main向けのDraftでないPR19件には、現行mainで統合条件を満たした候補はなかった。[#584](https://github.com/07egta/NODES/pull/584) はWindows側の現行main検証後に既存ブランチだけを更新する。[#2076](https://github.com/07egta/NODES/pull/2076) の両OS成功は旧候補で、現行mainでの確認とは区別した。

### 2026-12-10 19:44 JST — 円柱の積と枝の転置を実機相当のCLIで確認
- [現行mainのLinux版](https://github.com/07egta/NODES/actions/runs/48519711551/artifacts/16394039479) で、平行な2本の直円柱の和・差・積を24条件で確認。18件は閉じた結果を保存・再読込でき、既知の体積との差は最大約0.014%。接線・離隔の積は4件とも空を報告した。同軸で6 mm重なる積だけは、原点付近と X=32,768 mm の2件で、CLIの3.5秒制限を過ぎても返らず、6秒で外から終了した。既存の保存先は変わっていない。
- 真に同軸の中実な直円柱どうしなら、短い半径とZの重なる区間で「厳密円柱」を直接作れる。例は半径4 mm、高さ6 mmを作りZに+2 mm。原点付近・遠方・異径など4条件で再読込の体積と書き出したSTLの上下端を確認。一般の曲面・中空形状への回避策ではない。積そのものは未修正。
- 「行列を転置」の型付き点7条件では、4条件で保存・再読込後も結果が一致し、長さ不ぞろい・空の行を混在・親パス違いの3条件は保存先を壊さず拒否した。別途、疎な枝番号は2回転置しても値の順番だけが戻り、元の枝番号が密な番号に置き換わる条件を確認。2回転置は枝番号の復元ではない。
- [#489](https://github.com/07egta/NODES/pull/489) と単一バイナリSTLの寸法差分は寸法取得1か所だけが競合。使用する頂点だけで配置し、単一STLはファイル座標の寸法を優先する組み合わせを確認。上限と丸め表示が同じに見える場合の超過量を表示する差分を用意した。Rust・GUIの実行は未検証。
- [#584](https://github.com/07egta/NODES/pull/584) の追加対照で、現行mainは負の巨大な有限値で平滑化エラー、強さ0で `-0.0` が `+0.0` になることを確認。#480の修正は重複、#594は別処理。Windowsの現mainテストは実行中で、ブランチ更新と追加マージはまだ行っていない。

### 2026-12-10 19:55 JST — 幅が狭いときのパネルと型付き点の照合
- [現行mainのWindows Check](https://github.com/07egta/NODES/actions/runs/48519711551/job/149081862456) の `Test all targets` が19:54:30に成功。配布用アプリとCLIをビルド中で、Windows ZIPと実機のGUIはまだ確認していない。[#584](https://github.com/07egta/NODES/pull/584) の既存ブランチは配布用ビルドの確認後に更新する。今回は追加マージなし。
- 画面幅が850 UIポイント未満で3Dを表示中、現行コードはライブラリを押してもパネルを出さない。ライブラリと3Dを一時的に切り替え、広げたら保存済み配置に戻す差分を用意。ツールバー、表示メニュー、コマンド、検索・診断からの表示を同じ状態で扱う。[#1843](https://github.com/07egta/NODES/pull/1843)の既存ドラフトにも、同じ処理を重複実装せず重ねられる形で確認した。状態モデル256条件と差分の適用・巻き戻しを確認。RustテストとGUI操作は未実施。
- [現行mainのLinux版](https://github.com/07egta/NODES/actions/runs/48519711551/artifacts/16394039479) の点ノードで、Xが3値、Yが2値、Zが未接続の定数なら、最長・最短・全組合せの結果は順に **3点・1点・6点**。Zにも3値つなぐと最短は2点。Zが未接続でも、その既定値1件が照合に参加する。22条件のうち21件は保存と別プロセスでの再読込が一致し、不正な照合設定1件は既存ファイルを変えなかった。通常の単一出力での検証で、複数出力の対応とは別。
- `Ctrl+Shift+E` と「すぐ書き出し」は現行コードでは検査画面を通らない。32ビット化で面が消える場合は書き込み前に止まるが、書き出し後の寸法超過だけでは止まらない。単一バイナリSTLの寸法が上限を超える場合だけ検査画面へ戻す案を確認した。意図して開いた面の出力や分割STLを一律に禁止しない。

### 2026-12-10 20:06 JST — 現行mainのWindows試用版と次のPR検証
- 署名付きmain `44bb9ade` の [Check](https://github.com/07egta/NODES/actions/runs/48519711551) は両OSで成功。通常テストはそれぞれ2,390件成功・失敗0・無視30件。[Windows試用ZIP](https://github.com/07egta/NODES/actions/runs/48519711551/artifacts/16398129692) と生成元を照合し、1,048ファイルのハッシュが一致することを確認。CIは展開したCLIの起動まで。Windows 11実機のGUI、IME、GPU、印刷は未検証。
- [#584](https://github.com/07egta/NODES/pull/584) の既存ブランチだけを現行mainに更新した（先端 `30b2b9de`）。差分は平滑化とテストの3ファイル。署名付き検証候補 `1486752a` の親とツリーを照合し、通常の [PR Check](https://github.com/07egta/NODES/actions/runs/48531808286) が開始。マージはまだ。旧候補の成功を新候補の検証に流用しない。
- 180 mmの箱をX=120〜300 mm付近に置くと、[現行Linux版](https://github.com/07egta/NODES/actions/runs/48519711551/artifacts/16394039479) のバイナリSTLは書き出し後に180.000015258789 mmになった。中心付近と丸めが変わらない対照は180 mm。分割を指定しないクイックSTLで、保存後の寸法が上限を超えるときだけ通常の検査画面へ戻す差分を用意。既存の保存先確認と「それでも書き出す…」は維持。Rust・GUI確認は未実施。
- 点のデータツリーで枝の末尾番号を詰める「枝の階層を縮める」を検証。6条件の保存・再読込で、結合した枝は配線順でなく元の枝の数値順に並び、別の空枝は残った。旧パス参照など3条件は保存先を変えず拒否した。通常の単一出力での検証。

### 2026-12-10 20:15 JST — PR試験の確認と枝の説明
- [#584の通常Check](https://github.com/07egta/NODES/actions/runs/48531808286) の対象は署名付き候補 `1486752a`。Linuxでソース照合を通過し、全ターゲットをテスト中。現行mainの実行物では、同符号の大きな値で平滑化に失敗しても保存先が変わらない5条件と、強さ0で負のゼロの符号だけが失われる1条件を確認した。修正候補のZIPで同条件を再検証できるようにした。現時点では修正後の合格・マージは未確認。
- [#525](https://github.com/07egta/NODES/pull/525) の奇数個の対称トリムは、#584のツリーに2ファイルだけ重ねられると確認。#584の検証・統合を待つ間はブランチを更新しない。
- [現行Linux版](https://github.com/07egta/NODES/actions/runs/48519711551/artifacts/16394039479) で点の枝を10条件保存・再読込した。同じパスを「データを結合」でつなぐと、Aの点が先でBが後。「データを編み合わせる」は入力別に枝を分け、Aに枝がなくてもBに付く先頭番号は1のまま。存在しなくなった枝の参照は保存先を変えずに拒否した。
- 「枝の階層を縮める」で結合される枝の数値順と、「最短」で未接続の既定値も1件と数えることを日本語のツールチップに追加する差分を用意。作品データ・計算処理は変えていない。狭い画面向けのパネル切替差分と両順序で適用できることを確認。修正のRustビルドと実機GUIは未検証。

### 2026-12-10 20:26 JST — Windows ZIPの互換性とキャンセル
- [現Windows試用ZIP](https://github.com/07egta/NODES/actions/runs/48519711551/artifacts/16398129692) は、小さな同梱文書まで1,048件すべてにZIP64ヘッダーを使っている。必要なサイズのときだけZIP64にする配布ツールの差分を用意し、Pythonの梱包・照合テスト合計26件に成功。既存の試用版と同じ1,048ファイルをローカルで再梱包し、ファイル名・内容・マニフェストが同じで、不要なZIP64ヘッダーがなくなることを確認。公式ZIPは未置換。Windows 11のエクスプローラーによる展開は未確認。
- 同軸円柱で時間制限の問題が出た「立体の積」について、裏側の演算が一度戻った時点で中断を確認し、次の再試行へ進まない差分を用意。1回の演算そのものを途中で止めるものではない。差分の適用・巻き戻しを確認し、中断後に候補を返さない回帰テストを追加した。Rustは未実行。
- [現Linux版](https://github.com/07egta/NODES/actions/runs/48519711551/artifacts/16394039479) のリスト項目・リストシフトを疎な枝で検証。折り返しは枝ごとに働き、空の枝は残る。折り返しなしの場合、3件の枝で有効な位置2でも、2件の枝に到達すると拒否される。8件の保存・再読込が一致し、5件の拒否は以前の保存先を変えなかった。
- 「最短」の説明を、数値欄がある未接続入力に限って1件と数えると明記し、選択中はホバーなしで読める差分を準備。配線した空枝は既定値に差し替わらない。
- [#584のCI](https://github.com/07egta/NODES/actions/runs/48531808286) はLinuxの全対象テストを終え、配布用アプリをビルド中。候補の配布ZIPと両OSの確認が済むまでは、追加マージやCIの再実行は行わない。

### 2026-12-10 20:35 JST — 平滑化の修正候補をLinuxで確認
- [#584](https://github.com/07egta/NODES/pull/584) の署名付き候補 `1486752a` はLinuxの通常テスト2,392件と評価診断8件に成功、失敗0。検証した[候補の配布用ZIP](https://github.com/07egta/NODES/actions/runs/48531808286/artifacts/16399674997) のコミット表示とCLIの起動を照合。以前失敗した巨大な同符号の値、強さ0の `-0.0`、空枝などを含む独立8条件は、保存・再読込後も期待値と一致した。Windows CIは開始済み。まだmainに入れていない。
- STEPの平面の開いた外周に限り、別部品の単位表記で端点補正の上限が変わらないよう、実際にその面が使う頂点だけで上限を計算する差分を用意した。mmとµmで書いた同寸法の隣接部品を含む5条件のモデルでは、主部品の上限はいずれも約0.01414 mm。曲面・複数境界・未知の形式は既存の経路を維持。Rustでの読み込み結果は未確認。
- 「要素を置換」と「要素を挿入」を現行版で検証。位置を2回指定すると、置換は最後の値を残し、挿入は両方を指定順に残す。空の枝と存在しない枝では結果が異なる条件があった。7条件の保存・再読込で同じ結果、4条件の意図した拒否で元の保存先は変化なし。
- 計算の更新中に以前の診断が残る場合、「前回のエラー」と明示する差分を用意。実際の中断が新しい計算失敗として表示される変更はしていない。GUI実機での確認は別。

### 2026-12-10 20:45 JST — トリムした曲線の延長方向
- [現行Linux版](https://github.com/07egta/NODES/actions/runs/48519711551/artifacts/16394039479) と [#584のLinux候補](https://github.com/07egta/NODES/actions/runs/48531808286/artifacts/16399674997) で「曲線を延長」を各6条件、保存・再読込まで照合。同じ位置で折れ曲がる3次NURBSをトリムしたとき、端点がちょうど曲がり目に重なると、除外した側の接線を使って90°ずれた。2 mm延ばした端点が約2.83 mmずれる。端点をトリム内側にわずかに戻した対照は、この例で誤差が約0.000012 mmだった。元の形状をそのまま保つ必要がある場合にはこの回避策を使わない。
- 延長ノードだけが残った側の接線を使う差分を用意した。全体の「曲線の接線」の既存仕様と保存形式は変更しない。曲線の次数1〜12のモデル288条件で端点方向の式を比較した。追加したRustテスト3件は未実行。 [#584](https://github.com/07egta/NODES/pull/584) のWindows全ターゲットテストは進行中で、まだmainに未反映。
- 疎な枝の「総当たり」は現行版で6条件を実際に保存・再読込。中間の空枝は0組のまま、枝自体がないと後ろの枝と組み合わさる。点と円のペア順も一致し、16,384組を超える入力の拒否では既存の保存先が変化しなかった。旧形式の別々の出力ノードを使った検証であり、1ノードの複数出力対応を示すものではない。

### 2026-12-10 20:56 JST — STEP読み込みの判定を現行版で再現
- [現行Linux版](https://github.com/07egta/NODES/actions/runs/48519711551/artifacts/16394039479) のデスクトップ版の検証機能で、STEPを6条件評価。辺の端点が約0.19 mmずれた主部品は、隣の部品をmmで記述すると読み込み拒否。隣の部品は実寸を変えずにµmへ書き換えただけなのに、同じ主部品が警告なしで通った。ずれのない対照は両方とも通った。差分は、単純な開いた平面でその面自体の幅から補正上限を決めるもの。修正後のRust実行とデスクトップ画面での見た目は未検証。
- [#525「極端な値を除く」](https://github.com/07egta/NODES/pull/525) の次の試験用に、奇数・偶数・空枝、最大割合の丸め境界、符号付きゼロを含む独立43条件を用意し、現行版と[#584のLinux候補](https://github.com/07egta/NODES/actions/runs/48531808286/artifacts/16399674997)で全件同じ結果を確認。27条件は保存・再読込に成功、16条件は元の保存先を変えずに拒否。そのうち6条件が#525で中央値を残す対象。#525の修正入りバイナリでは未実行で、順番に検証する。
- 「パスの番号を取り出す」は `{0;2}` が `{0;10}` より先。空の枝でも番号を1件返す一方、指定階層がない短い空枝1つがあれば拒否した。保存・再読込8条件、既存ファイルを保護した拒否3条件。短い枝のパス、階層、先頭／末尾の区別と深さを示す差分を準備。計算結果は変えず、実装は未ビルド。
- [#584のWindows](https://github.com/07egta/NODES/actions/runs/48531808286/job/149117039203) は全ターゲットテスト中。新しいWindows ZIPやmainへのマージは未確認。

### 2026-12-10 21:07 JST — Windowsテスト通過、表示メッシュと近傍検索
- [#584のWindows](https://github.com/07egta/NODES/actions/runs/48531808286/job/149117039203) は21:03 JSTに全ターゲットテスト成功。Linuxも成功済み。Windows配布用ビルド中で、候補のWindows ZIPとmainへの反映はまだ確認していない。
- [現行Linux版](https://github.com/07egta/NODES/actions/runs/48519711551/artifacts/16394039479) のデスクトップ版の検証で、500×500 mmの矩形を0.000004 mmと0.000012 mm押し出した。元のB-repはどちらも6面だが、表示用メッシュはそれぞれ4枚と12枚の三角形。薄い方の面積差は約0.008 mm²で、4側面の面積と一致した。STEPやGUIでの再現、どの工程で落ちるかは未確定。閉じた小規模な平面立体に限り、既存の絶対距離で頂点結合を再試行し、元の三角形をすべて保って閉じる場合にだけ採用する差分を準備。未ビルド。
- 現行版と#584のLinux候補で近い点の順位を20条件ずつ保存・再読込し、丸めによる6条件の誤順を再確認。[#567](https://github.com/07egta/NODES/pull/567) の検証用に、厳密な比較を保ったまま少数の上位候補だけを保持する差分を準備。70条件の独立モデルで全順位が一致し、4,096点から8点を選ぶ通常データの比較回数は43,821→4,253。逆順では候補が頻繁に入れ替わるため全体ソートへ戻す。モデル上の比較回数であり、Rustの実行時間は未測定。
- 枝順の逆転とGraftは、空枝を含むと実行順で末尾の枝と値が変わることを確認。実際の保存・再読込9条件と既存の保存先を保護した拒否3条件。長いパスの診断用に、別の「値を見る」ウィンドウで、前回の結果ではなく現在のエラー全文だけをコピーする差分も準備。GUI実機は未検証。

### 2026-12-10 21:19 JST — #584をmainにマージ
- [#584](https://github.com/07egta/NODES/pull/584) は21:18:14 JSTに通常の自動マージを通過。署名済みmain `991d6730` は両OSで検証した候補と同じツリー。両OSの通常テスト各2,392件成功、失敗0。[Windows試用ZIP](https://github.com/07egta/NODES/actions/runs/48531808286/artifacts/16404437155) は候補版で、1,048ファイルを別のステージ配布物と照合。実機確認ではない。[実際のmainの再検証](https://github.com/07egta/NODES/actions/runs/48544174564) は別に進行中。
- 別の三角柱の薄膜テストでも、実際のB-rep 5面・0.5 mm³は残りつつ、表示は2三角形に減って重複面を記録し、メッシュ体積が拒否された。厚い対照は表示8三角形、体積1.5 mm³。復元を試す前に元の全ての面の番号がメッシュ化直後に存在することを確認し、体積ゼロの重なったふたを除外する差分を用意。STEPの再現や修正版の実行は未確認。

### 2026-12-10 21:25 JST — 平らにつぶれた立体のSTL書き出し
- 500 mm角の直角三角形を0.000004 mm押し出した検証用モデルで、B-repには体積0.5 mm³があるのに、メッシュへ変換してSTLを書き出すと、厚みと体積が0、重複面1件のファイルを成功扱いで保存した。検証用の既存ファイルもその内容で置き換わった。旧main `44bb9ade` と[#584の検証候補](https://github.com/07egta/NODES/actions/runs/48531808286/artifacts/16399674997)で書き出しバイトまで一致。0.000012 mmの対照は8三角形、体積約1.5 mm³を保持。実際のユーザーファイルは変更していない。
- 正確なB-repが閉じた立体なのに、変換先が座標軸に沿う平面に完全につぶれていたら、B-repのメッシュ変換・書き出しを拒否し、STEPを案内する差分を準備。意図的に開いた面や既存の通常メッシュを一律に禁止しない。修正差分の適用・復元を確認したが、Rust実行はまだ。メッシュ復元の別案では面ごとの投影面積も照合し、全体の体積だけが一致する変形を区別する検証モデルを用意。
- 実際のmain `991d6730` から、[#525](https://github.com/07egta/NODES/pull/525) の統合候補を再計算。変更は対象2ファイルだけで#584の平滑化は保持。ブランチの更新は[mainの再検証](https://github.com/07egta/NODES/actions/runs/48544174564)を待つ。
- 枝の番号から線の終点を求める9条件を確認（保存・再読込7条件、既存ファイルを保護した拒否2条件）。案内側の先頭枝だけを除くと、Shortest/Longestのどちらでも同じ出力パスの終点がX=1から4へ移る。両側に同じ枝フィルターをかけると対応が保たれた。150×280 ptでエラー全文ボタンがスクロール後も使えるかを調べるUIテスト差分も準備した。実機検証は別。

### 2026-12-10 21:38 JST — 最新mainの切り替わりとSTLの斜め形状
- [#1978](https://github.com/07egta/NODES/pull/1978) が通常の履歴に追加され、最新の署名付きmainは `685336f6`。数値変換を監査するテスト1ファイルが増えた。[最新mainのCI](https://github.com/07egta/NODES/actions/runs/48547222834) は別の実行。ひとつ前の `991d6730` はLinux全ターゲットテストを通過したが、その結果を最新mainの結果として扱わない。[#525](https://github.com/07egta/NODES/pull/525) の2ファイルの差分は最新mainに合わせて再計算し、新しい監査テストを維持。ブランチは未更新。
- 極薄三角柱を3つの傾きで作ると、どの座標軸にも広がりがあるのに、メッシュに残る点は3つだけだった。旧候補は厚みを失ったSTLで検証用ファイルを置き換えた。座標軸だけでは検出できないため、閉じた立体で形状を作る点が4つ未満の場合も拒否する差分を準備。「パッチ（平面）」の開いた面は3条件で1三角形を正常に書き出し、意図的な開いた面は対象外。厚みのある斜め対照では既存のSTL精度チェックが元ファイルを守った。いずれもLinux候補での検証で、修正版の実行は未実施。
- STLで厚みを失った場合は、形状を回転したり作り直したりする代わりに、変換前のB-repを「STEP 書き出し」につなぐよう案内する差分を準備。「枝を分ける」と「リスト分割」の違いも、円の枝で保存・再読込7条件と拒否2条件を確認。空の子枝に値を入れたくない場合は「リスト分割」のサイズ1。案内文の更新は未ビルド。

### 2026-12-10 21:47 JST — 最新mainと書き出し経路の確認
- 21:37に[#2046](https://github.com/07egta/NODES/pull/2046)、21:42に[#866](https://github.com/07egta/NODES/pull/866) が追加され、署名付きmainは `a596a82c`。#866はCPUでの表示に使う深度バッファを再利用する変更。[最新mainのCheck](https://github.com/07egta/NODES/actions/runs/48548456044) は待機中。古いmain `991d6730` のWindowsテストとは区別している。#525の2ファイルの差分は、監査テストと新しい表示処理を保持して最新mainから再計算。ブランチは未更新。
- 配布確認では古いZIPを最新扱いしないよう、コミット表示、実行番号、チェックサムに加えて、今回加わった「パスマッパー」の説明書がZIPに含まれることを照合する手順を追加。現時点で最新ZIPはまだない。
- 閉じた立体が平らにつぶれた場合、ダイアログ経由に加え、内部から直接STL・OBJを書き出す経路もファイルに触る前に止める差分を準備。書き出し前の調査では引き続き元のメッシュを見られる。意図的な開いた面、元のB-repからのSTEP・IGES、3MF固有の閉じた形状の要件は変更しない。テスト差分は未ビルド。
- 「リストの長さをそろえる」は、元の枝が空なら長い方でも空のまま。実際の曲線で保存・再読込10条件と、未対応のNullを含む入力を拒否した2条件を確認。「リスト分割」が飛ばすのは既存の空の子枝だけで、空でない子枝は飛ばさないことも確認し、案内文の差分を修正。

### 2026-12-10 21:55 JST — 最新mainの待機と書き出しの対照確認
- [#1263](https://github.com/07egta/NODES/pull/1263) と [#1265](https://github.com/07egta/NODES/pull/1265) が `07egta` 名義で統合され、署名付きmainは `3df5f5ec`。ノードの無効化・再有効化と、パターンで項目を除く処理のテストが追加された。[最新mainのCheck](https://github.com/07egta/NODES/actions/runs/48550477287) はまだ待機中。旧main `991d6730` のLinuxは全ターゲット2,392件成功・失敗0件（別枠の性能診断8件も成功）で、Windowsはまだ実行中。新しいmainの結果とは区別する。
- [#525](https://github.com/07egta/NODES/pull/525) の競合解消は、追加されたテスト・文書を残したまま差分を用意済み。ブランチは未更新。配布検証には新しい3文書の照合とテスト名の検査を追加し、待機中や別コミットのZIPを通さない検証器のテスト7件が成功。
- 原点から離れた斜めの四角柱を保存・再読込。厚み0.001 mmと0.004 mmでは、元の立体は体積を保つがSTLで面がつぶれ、既存のチェックが書き出しを拒否。元のテスト用ファイルは2件とも保持された。0.03 mmでは12三角形を書き出せた。四角柱とは別に、変換前から表示用メッシュがつぶれている三角柱を守る差分は未ビルド。
- 点の枝を使い「枝をまとめる」「枝を分ける」のノードと入力端子の同じ操作を比較。Linux版で保存・再読込6条件と、まとめる前の枝を指定して拒否された1条件を確認。別につないだ入力は元の枝を保持した。Rhino実機での互換確認ではない。

### 2026-12-10 22:07 JST — ノード診断と枝の丸めを確認
- [#1715](https://github.com/07egta/NODES/pull/1715)、[#1165](https://github.com/07egta/NODES/pull/1165)、[#1867](https://github.com/07egta/NODES/pull/1867)、[#1966](https://github.com/07egta/NODES/pull/1966) が `07egta` 名義で統合され、署名付きmainは `54cc7c46`。複数出力の試験用評価経路に中断の確認箇所とキャッシュ再検証が加わった。通常GUIの複数出力対応や高速化を実機で確認したという意味ではない。ノード診断の詳細には、エラー原文と判明している入力の対処方法を表示する変更が入った。
- [新しいmainのCI](https://github.com/07egta/NODES/actions/runs/48552438973) は待機中。以前のmain `991d6730` のWindowsは22:02:56に全ターゲットテストの工程を通過し、配布版をビルド中。正確なWindowsテスト件数とZIPはまだ未確認。[#525](https://github.com/07egta/NODES/pull/525) は競合を解消した2ファイルの変更を確認済みだが、開始待ちのCIは以前のmainを対象としているため未統合。
- 「極端な値を除く」を過去のLinux版2本で、枝の構成を変えて各11条件確認。割合0.2は4件の枝では削除なし、5件の枝では両端から1件ずつ。短い偶数の枝から全件が除かれる条件では、既存ファイルを変えずに拒否した。最新候補で奇数の枝の中央が残るかを確かめる試験も準備した。誤って計算容量の問題と案内する表示に対し、割合を下げる案内と入力欄「取り除く割合」を表示する差分を別に準備。修正版は未ビルド。
- 同じ点の出力を曲線の2つの入力につなぎ、片方の枝だけを反転する条件を保存・再読込。過去のLinux版で成功6件と拒否5件を確認。元の点や別の接続は変わらず、同じ点の入力を複数の端子で使える。これは既存経路の確認で、今回追加された試験用評価経路とは別。

### 2026-12-10 22:16 JST — 互換性の参照ケースとWindowsテスト
- [#1000](https://github.com/07egta/NODES/pull/1000) が `07egta` 名義で統合され、署名付きmainは `a570bee7`。[最新のCheck](https://github.com/07egta/NODES/actions/runs/48553275633) はLinux開始待ち。旧main `991d6730` の[Windows開発版](https://github.com/07egta/NODES/actions/runs/48544174564) は全ターゲット2,392件成功、失敗0件、無視30件。独立したZIP再読込では1,048ファイル、取り出したCLIの起動と一覧表示も成功。最新mainやWindows 11実機の結果とは区別する。[#525](https://github.com/07egta/NODES/pull/525) は旧mainを対象にチェックを開始したところで、まだ未統合。
- 追加された互換性の参照ケースを、検証済みの旧Linux版2本で再走。26件の出力が保存・再読込後も一致し、ゼロ除算1件は期待どおり拒否。6件は未取得の参照、同時複数出力1件は旧CLIの対象外。従来の2ノードでA/Bを別々に取り出す対照では、同じ入力を使った3条件が保存・再読込で一致。Grasshopper実機の計測ではなく、互換率は未確定。
- 一辺20 mmの箱の稜線1本で、同距離・二距離・角度指定の面取りを原点と遠方で計14条件、保存・再読込。すべて閉じた7面で、体積は解析値と5×10⁻⁹ mm³以内で一致。基準面を反転すると頂点配置は変わるが体積は変わらず、角度指定と二距離指定の対応する形も一致した。曲面、複数稜線、最新Windows版まで確認したという意味ではない。

### 2026-12-10 22:25 JST — B-rep修復、中空化、書き出しの対照
- [#1023](https://github.com/07egta/NODES/pull/1023) と [#1224](https://github.com/07egta/NODES/pull/1224) が `07egta` 名義で統合され、署名付きmainは `2a4843eb`。後者はインチ・軸・配置への書き出し対照テストの追加。[最新Check](https://github.com/07egta/NODES/actions/runs/48555529402) は待機中。修復レポートや書き出し精度の最新実行結果ではない。[#525](https://github.com/07egta/NODES/pull/525) の旧main向けLinuxはテスト中。新しいmainへの統合条件はまだ満たしていない。
- 過去のLinux版2本で、箱・閉じた空洞・上を開けた殻を各2地点、許容差2条件で保存・再読込。計12条件で、修復の前後で体積・面数・STLのバイトが一致した。欠けた面は修復ノードでは埋まらず、既存ファイルを変えずに拒否。別ノードの「穴をふさぐ」は、この箱の平面1枚の対照2件で閉じた形を復元した。新しい修復レポートを以前の版で実行したわけではない。
- 「シェル」の「開ける面」を -2 にしても、対照の箱では閉じたままの中空化を拒否する。外箱10×20×30 mmから、内箱8×18×28 mmを完全に収めて差し引く別手順では、保存・再読込後も体積1,968 mm³・12面の閉じた形を得た。修復の許容差（mm）、欠けた面は作らない点、閉じた中空化を拒否した際の対処を明確にする差分を準備。差分は未ビルド。
- つぶれた閉じた立体のSTL・OBJ上書きを止める差分を更新し、新しいB-rep修復の処理を残したまま適用・取り消しできることを確認した。修正版の動作は今後のビルドで検証する。

### 2026-12-10 22:37 JST — 密閉した箱の中空化と3MF単位
- [#1242](https://github.com/07egta/NODES/pull/1242) と [#1243](https://github.com/07egta/NODES/pull/1243) が `07egta` 名義で統合され、署名付きmainは `799975d4`。メッシュ分解と、枝を持つ複数出力の試験が加わった。通常GUIで新しい出力が使えるという意味ではない。[最新Check](https://github.com/07egta/NODES/actions/runs/48557454929) は待機中。[#525](https://github.com/07egta/NODES/pull/525) の旧main向けLinuxは全ターゲットテスト工程を終え、配布版ビルドへ進んだが、最新mainに対しては未統合。
- 以前の2つのLinux版で、新しいメッシュ分解の対照4件を保存・再読込し、既存ノードの頂点順、面の添字、頂点法線と面法線が期待値と一致。四角形や元の色・法線は、今回の三角形への投影で失われる。Grasshopper実機や1ノードの4同時出力の検証ではない。
- 面を開けずに箱を中空化する処理を、辺と面が確認できる軸に平行な箱だけに絞って差分を作った。厚さで一軸でも空洞がつぶれる場合や、引き算の結果が二つの閉じた境界と想定体積を満たさない場合は拒否する設計。開ける面を指定する既存経路は残す。差分の適用・取り消しを確認したが、Rustでのビルドはまだ。
- 3MFは読み込み時にmmに換算される。さらに×25.4を押すと二重換算になるため、変えない場合は倍率1と伝える案内差分を準備。インチの公式テスト用データから、正しい寸法76.2×50.8×127 mmが、二重換算では1935.48×1290.32×3225.8 mmになることを独立計算で確認した。画面上の動作は未検証。

### 2026-12-10 22:46 JST — 中央値の修正候補をLinuxで実行
- [#525の旧main向けLinux](https://github.com/07egta/NODES/actions/runs/48550656056) は、署名付き候補 `d090b6a1` で全ターゲット2,416件成功・失敗0件・無視30件、別枠8件も成功。配布アーカイブのハッシュと中のコミットを照合し、実際のCLIで追加54条件を実行。40件が保存・再読込、14件は前のファイルを守って期待どおり拒否した。奇数の枝の中央は残る。偶数の枝から全件を除く設定は引き続き拒否。Windowsは待機中で、最新mainの検証ではないので未統合。
- [#1280](https://github.com/07egta/NODES/pull/1280) が `07egta` 名義で統合され、署名付きmainは `1442f3c6`。[最新Check](https://github.com/07egta/NODES/actions/runs/48559307206) は待機中。追加は平面から平面への変換・姿勢の対照テストで、実装変更ではない。並べ替えの別検証では、旧Linuxで点・曲線を値にした5条件が保存・再読込に成功し、長さが合わない5条件は元の出力先を守って拒否。
- 密閉中空化の差分は、結果の体積だけで空洞位置を判断するのをやめた。対応する箱で、元の外側境界と内側の反転した箱を直接組み合わせる。内外の位置と一つの材料塊をカーネルで確認する試験に加え、通常CIの対象に入る「開ける面=-2」の保存・再読込試験も追加した。現時点では差分の適用・取り消しまでで、Rustのビルドは未実施。

### 2026-12-10 22:57 JST — 弧長と等値曲線を保存・再読込
- [#1282](https://github.com/07egta/NODES/pull/1282) と [#1289](https://github.com/07egta/NODES/pull/1289) が `07egta` 名義で統合され、署名付きmainは `94328b06`。弧長の逆算と等値曲線の対照テストを追加した変更で、製品コードは変更していない。[最新Check](https://github.com/07egta/NODES/actions/runs/48561237972) は開始待ち。[#525](https://github.com/07egta/NODES/pull/525) は旧mainのLinux合格、Windowsは待機中。最新mainへのマージ条件はまだ満たしていない。
- 検証済み旧Linux版で、重み付き直線、異なるパラメータ幅を持つ円弧、速度ゼロで始まる曲線など16条件を保存・再読込。96点の弧長位置を独立した解析式と比べ、位置差は最大約2.13×10⁻¹¹ mm。切り詰め、向きの反転、遠方への移動を含む。同じ版で円錐台の等値曲線8条件も確認し、表示分割8と64で長さ・評価点が一致した。最新mainの実行結果ではない。
- 座標系を合わせる処理は、軸先の座標を直接入れると失敗せず違う位置に移る場合がある。X・Y方向には「軸先の座標から原点を引いた成分」をつなぐ案内差分を用意。旧Linux版で7件の保存・再読込と4件の拒否を確認した。直接変換と二段の変換で座標が同じでも、枝の選び方は違う場合がある。
- 箱だけの密閉中空化の差分に、元の色・保護を引き継ぐ処理と、内外12面の由来を確認する試験を追加。面ごとの属性や分割線を保持できない場合は拒否し、薄すぎる壁も作る前に止める。Rustビルドと最新アプリでの実行は未検証。

### 2026-12-10 23:08 JST — Data Damの途中終了と曲率・NURBSの保存
- [#1297](https://github.com/07egta/NODES/pull/1297) は `07egta` 名義のマージで `main` の `08852e32` に入った。実装変更ではなく3件の曲率テスト。[最新Check](https://github.com/07egta/NODES/actions/runs/48562170374) は待機中で、[#525](https://github.com/07egta/NODES/pull/525) のWindowsもまだ実行されていない。
- [#1150](https://github.com/07egta/NODES/pull/1150) の候補 `f0a71348` を読んだ結果、無効化を含む計算が新しい入力で取り消されても Data Dam の保持値は先に消える経路があった。既存の `do-not-merge` ラベルを追加して自動統合を止めた。取り消されなかった時だけ保持値を削除する差分と回帰テストを用意済み。Rustビルドと修正後のCIは未実施。
- 署名を照合した旧Linux版 `d090b6a1` で、曲率15件（420値）とNURBS 7件（196点）を保存・再読込。曲率の無次元化した値は最大差約6.7×10⁻¹⁶、点の最大差約3.8×10⁻¹⁵ mm。方向が定まらない平面・球面や、不正なノットなど9件は出力先を上書きせず拒否。最新main、Windows実機、Grasshopper実機の結果ではない。
- 箱の密閉中空化の差分は全体の透明度も保持するよう修正し、主曲率が同じ点への日本語案内も調整した。いずれも差分の適用・取り消しまででRust未ビルド。

### 2026-12-10 23:17 JST — Data Damの診断と旧版での読み込み確認
- [#1150](https://github.com/07egta/NODES/pull/1150) は保留継続。保持値を守る差分に、値の固定・削除の中断と容量ちょうど／超過の回帰テストを追加。切替入力にエラーがあるときに、まだ読んでいないデータ入力を原因に含める表示も切り分けた。既存候補 `f0a71348` に3ファイルを重ね、差分の適用・取り消しを確認。Rust未ビルドで、PR本体にはまだ反映していない。
- 同じ候補の画面と計算スレッドのやり取りをモデル化した。作品切替後に古い保持値が混ざる経路は18手までの77,615状態では出なかった。作品切替時の状態リセットだけを外す対照モデルでは混入を検出した。実画面の試験ではないので、検証時は別作品で同じノードIDを使って確認する。
- 旧Linux版 `d090b6a1` で6条件を保存・再読込し、非対応のファイル形式・Data Dam・Invert設定など9条件は既存ファイルを守って拒否した。対象は現行候補の形式を模した入力で、新版が保存した実ファイルではない。旧版の反転は `Equals(値, 0)` で代用できることも小さな対照で確認した。
- 有理NURBSに必要な点と完全ノットの個数を実際の入力に応じて案内する差分を準備した。[最新mainのCheck](https://github.com/07egta/NODES/actions/runs/48562170374) と [#525のWindows](https://github.com/07egta/NODES/actions/runs/48550656056) は待機中。新しいマージ、配布物ともなし。

### 2026-12-10 23:26 JST — 小さい法線で断面を作る
- 署名済み旧Linux版 `d090b6a1` で、水平・斜め、原点付近・遠方の箱を検証。通常の法線は16件を保存・再読込して解析値と一致。長さだけを小さくした非ゼロ法線は20件で「法線が0」と拒否し、既存ファイルは変えなかった。先に「単位化」をつなぐ回避策を5条件で確認。最新mainの該当ソースは旧版と同じだが、新しくビルドして実行した結果ではない。
- 従来通っていた場合の計算はそのままにし、失敗した場合だけ法線の最大成分を基準に正規化する差分を作成。ゼロの拒否は維持。別の演算モデルでは既存2,206ベクトルの結果をビット単位で維持し、新たに6,186を正常化した。Rustは未ビルド。接する面や辺の選び方を変える別差分とも独立。
- 旧Linuxで、偏ったUVでは平面の法線が正しく表示されても曲率が計算できない条件を確認。保存・再読込6件、拒否5件は既存の有効な作品を保護。別の同一ビルドで直方体の差演算を各7回測り、面接触は中央値約19 ms、隙間が大きい対照は約5〜6 ms。分岐自体や現行main・Windowsの性能は未確認。
- [#1150](https://github.com/07egta/NODES/pull/1150) は保留のまま。入力反転の「0→1、0以外→0」と変換後の入力範囲、旧版用の別名保存を案内する日本語差分を用意。[最新Check](https://github.com/07egta/NODES/actions/runs/48562170374) と [#525のWindows](https://github.com/07egta/NODES/actions/runs/48550656056) は開始待ち。新しいマージなし。

### 2026-12-10 23:36 JST — 切り詰めた曲線の接線とGPUの実行経路
- 署名済み旧Linux版 `d090b6a1` で、有理NURBSを角のノットで切ると端点の接線が切り捨てた側に出る90°の誤りを6回再現。曲線の点147箇所は解析値と一致。7件を保存・再読込し、不正入力3件は既存作品を保護した。該当する最新mainソースも同じ。端の内側で接線を取る方法は近似の回避策。
- 正確な端点では残した曲線の内側の導関数を使う差分と回帰テストを用意。切っていない曲線の途中の角や、弧長での評価は変更しない。適用確認まででRustは未ビルド。
- 旧Linuxの同じベクトル加算をCPUとソフトウェアwgpuで延べ9,356ベクトル照合し、符号付きゼロや微小値も独立した期待値に一致。16,384ベクトルを各7回、新規CLIプロセスで測った中央値はCPU 20.1 ms、ソフトウェアwgpu 146.8 ms。GPU実機やカーネル単体の時間ではない。wgpuが入力を一時領域にコピーした直後に元の作業用配列を手放す差分と、CPU準備とGPU計算を区別する案内を用意。実メモリ量・修正後の時間は未測定。[wgpu 27.0.1のQueue仕様](https://github.com/gfx-rs/wgpu/blob/v27.0.1/wgpu/src/api/queue.rs)。
- B-repの段付き貫通穴を加工順・位置違いで3件確認。閉じた形を維持し、体積誤差は約0.00253%、重心差は最大約0.000024 mm。STLから測った体積誤差は約0.142%で、別の値として扱う。[最新mainのCheck](https://github.com/07egta/NODES/actions/runs/48562170374) は待機中。[#525](https://github.com/07egta/NODES/pull/525) のWindowsも待機中。以前のmain `a570bee7` のLinuxは進行したが、現在版の証明ではない。新しいマージなし。

### 2026-12-10 23:46 JST — 曲率の側と遠距離の交点
- [以前のmain `a570bee7` のLinux](https://github.com/07egta/NODES/actions/runs/48553275633) は2,438件合格、失敗0、無視30、診断8件合格。アーカイブのハッシュ、内部のコミットと同梱文書を照合した。最新mainのCheckと[#525のWindows](https://github.com/07egta/NODES/actions/runs/48550656056) は待機中。マージ条件を満たした新規PRはない。
- 旧Linux版で、切り詰めたNURBSの接線だけでなく曲率も切り捨てた側から返ると確認。半径6の端で半径2に相当する曲率を返すなど10例。切り捨てた側が停留点だと正しい側まで拒否した。7件の保存・再読込、2件は有効な既存ファイルを保護。接線と曲率の差分を両順序で重ねて照合。Rust未ビルド。
- 遠距離のメッシュ交点は、別々の面でも距離の浮動小数点値が同じになる場合がある。旧Linuxの24件中16件で2点を1点にし、そのうち8件は距離の値そのものが同じだった。交点を面の頂点から復元して実座標で並べる差分を用意。数値モデルでは24件と追加1,172件を確認したが、製品側の実行ではない。内外判定・サポート生成は変更しない。
- 段付き貫通穴のSTEPはOpen CASCADEで実ファイルを生成し、FreeCADでも読み込みを確認。閉じた1ソリッド、単位、穴、段差が維持された。同じ系統のカーネルを使う2経路であり、NODESのSTEP往復確認ではない。通常グラフで振り分け結果を2つに取り出す手順と、試験用の名前付きポートとの違いも日本語ガイドの差分にまとめた。

### 2026-12-10 23:56 JST — STLの実寸法とフレームの向き
- 署名済み旧Linux版 `d090b6a1` のCLIで、8件を保存・再読込してから実際にSTLを書き出した。ファイル内の頂点を直接読み、レポートとは寸法6件・符号付き体積4件が不一致。未使用頂点がレポートだけに含まれる場合も再現。遠方の対照では体積 `100.1270065` に対しファイルは `100.2149887` mm³。表示中のモデルやレポートだけでなく、最終ファイルをスライサーで開いて寸法を確認する。
- STLのレポートを、実際に出す丸め済みの頂点から集計する差分を作成。プレビューとOBJの従来の集計、STLのファイル形式は変えない。既存の書き出し保護の差分とも両順序で適用できた。Rust未ビルド。
- 平滑な平面曲線でも、**垂直断面 X/Y 軸**は基準の切替で180°回る例がある。わずか約0.000002 mm離れた断面で、中心から2 mmの目印が約4 mm動いた。既知の固定方向から外積で軸を作ると、この平面の対照では約0.0000012 mmに収まった。独立した断面軸の仕様であり、接線の不具合とは別。7件保存し、停留点の1件は既存ファイルを守って拒否した。
- 2つの球状空洞をもつ別の対照では、接する場合と真に約0.000000030 mm離れた場合の両方で、旧LinuxのSTL上では内側の殻が1頂点を共有し、非多様体と出た。ネイティブB-repの隙間まで消えたとは未確認。新規マージなし。[最新main Check](https://github.com/07egta/NODES/actions/runs/48562170374)、[#525 Windows](https://github.com/07egta/NODES/actions/runs/48550656056) と [旧a570 Windows](https://github.com/07egta/NODES/actions/runs/48553275633) は待機中。

### 2026-12-11 00:07 JST — STL寸法をDraftで検証へ
- [Draft #2085](https://github.com/07egta/NODES/pull/2085) に **STLの寸法だけ**の修正を反映。書き出した f32 頂点から範囲を集め、使っていない頂点を除く。実ファイルを読み直す回帰テストを追加した。署名付き候補 `b0d7037b` は最新main `08852e32` と修正コミット `99525c75` の組み合わせ。[Check](https://github.com/07egta/NODES/actions/runs/48575942947) は待機中。ビルド成功・main反映はまだ。
- 体積の修正は含めていない。旧Linux版では、同じ閉じた四面体のSTLが**1バイトも違わない**のに、元が1メッシュなら `1/6 mm³`、同じ面を4メッシュに分けたら `0` と表示された。離れた四面体2個でも同じ挙動を再現。単に共通原点へ移す方法は遠方で桁落ちするため採用せず、実ファイルの座標から安定して集計する別差分を検討中。
- 細い円すい台を遠方に置く対照では、B-repは閉じたままでも、丸めたSTL座標で上面がつぶれて出力を拒否した。原点へ戻すと出力できたが、プレビューメッシュの粗さによる体積差は残る。元ファイルは上書きされず、現在mainとWindowsでの実行は未確認。

### 00:10 JST: 浅い差演算と STL の符号付き体積

- 過去の [Linux CI](https://github.com/07egta/NODES/actions/runs/48550656056) の候補 `d090b6a1da1d99447024c20cf4236398a2ad110a` で、16 × 14 × 12 mm の箱と半径 2 mm の球を差演算。意図的な非接触・接触は箱を保持。正の食い込み 1/64 mm でも 2 つの位置で箱がそのまま返った（期待差約 0.001530 mm³、実測差 0、ネイティブ 6 面のまま）。1/16 mm では両位置で約 0.02423 mm³ を除去。深い切り欠きの保存・再読込と元形状への復元も確認。
- 現行 main `08852e3281b891e9db670122c6ba2d7491d87060` とのカーネル差分は確認済みで、該当カーネル・ラッパー・ノード経路は同じ。ただし現行バイナリ未実行。回帰テストの差分を用意したが、Rust のビルドは未実施。次は差演算が未変更の形を返す分岐を診断し、非接触・接触・微小な切り欠きを別々に検証する。
- STL 体積は同じファイルの面の分割方法による差をなくすため、記録される f32 座標から符号付き和を正確に計算する差分を作成。整数モデル 320 組、丸め境界 108 件が独立した分数計算と一致。Rust 未ビルド、[寸法修正の Draft #2085](https://github.com/07egta/NODES/pull/2085) には含めていない。既存の本体と Draft の CI は待機中。main への変更なし。

### 00:20 JST: 浅い差演算を 6 方向で比較

- 過去の同一 Linux 実行物で、球で箱を削る向きを ±X・±Y・±Z に変えて 30 件検証。この試験では 1/32 mm まで全方向で未切削を成功として返し、3/64 mm 以上の試験では全方向で切削した。一般のしきい値ではない。理想形状のサンプル点がないのに切削したケースと、あるのに未切削のケースがあり、サンプル数だけを変更する根拠にはならない。
- 確認した現行ソースで、早い段階のサンプル判定と、数値演算失敗後のフォールバックを区別するテスト専用差分を用意。ソースへの適用・逆適用のみ確認し、Rustテストは未実施。次はその経路を実測してから修正し、非接触と正確な接触を壊さないことも確認する。

### 00:30 JST: 累積和の保存・再読込を Linux 実行物で検証

- [PR #505 の過去の Linux 実行物](https://github.com/07egta/NODES/actions/runs/48550522993/artifacts/16410853849) を取得し、SHA とビルド情報を照合。対象は合成コミット `86467e17cef024b05827548c5d5e9572639a9ba9`（旧 main `3df5f5ec` 上）。公式 CI は 2,417 件成功、0 件失敗、30 件無視と診断 8 件。Windows は待機中で、現行 main の検証を意味しない。
- 独立した精度テスト 9 パターンを実 CLI の保存・再読込で照合。累積和は比較版 `d090b6a1` で 3/9、修正版で 9/9 一致。計算範囲を超える途中経過は拒否し、既存保存先を保護した。現行 main は `08852e32` で、この PR は未統合。
- 浅い差演算は旧 Linux で 0.1 倍・等倍・10 倍を比較。相対的に浅いケースは全倍率で未切削を成功として返し、10 倍では深さ約 0.156 mm、体積約 1.53 mm³ が抜けた。一般の境界値ではない。

### 00:40 JST: Undo後のノード識別と浅い差演算の比較

- [#1150](https://github.com/07egta/NODES/pull/1150) の保留理由を追加検証。Undo後の中間状態を計算が飛ばすと、新しく貼り付けたノードが古い Data Dam の ID と保持値を引き継ぐ経路があった。Undo・Redoで同じ作品内の採番位置を戻さない局所差分を用意。既存の取消時に保持値を守る対策と両順で適用できた。RustテストとGUIは未実行、まだマージやPR更新はしていない。
- 旧Linuxの同じ箱・同じ深さ 1/64 mm で、球冠の期待削除量は約 0.001530 mm³、結果は 0。小さい直方体の工具では、球冠より少ない約 0.001526 mm³ を実際に削れた。接触・非接触の対照は正しく無変更。この試験の差は共通の体積下限だけでは説明できない。
- [#505](https://github.com/07egta/NODES/pull/505) の同じ旧Linux実行物で、空を含む 5 枝を入力順 2 通りで保存・再読込。枝ごとの累積値 13 個と合計 5 個が、どちらも独立した計算とビット単位で一致。現行mainおよびWindowsの代わりにはならない。

### 00:50 JST: 球工具の浅い差演算の回避と累積和の計算量

- 旧Linux実行物（`d090b6a1`）で、箱の外側だけ球工具を平面で切ってから差演算する回避策を検証。箱の面 X=8 mm、深さ 1/64 mm の例では、工具を X=8.125 mm、法線 +X、残す側 0 で先に切った結果、約 0.001522 mm³ を除去した（解析値 約 0.001530 mm³）。保存・再読込後も再現。位置を移した例と 0.1 倍・10 倍でも当該条件で切れた。一部の別条件では無変更・エラー・時間切れのため、一般の修正ではない。
- [#505 の過去の実行物](https://github.com/07egta/NODES/actions/runs/48550522993/artifacts/16410853849)で同じ 8,192 項目を比較。累積和ノードの中央値は旧比較版 0.96–1.03 ms、修正版 1.86–2.00 ms。全実行はばらつきが大きく、全体の速度差は未確認。整数・細かい二進分数が正確に収まる間だけ簡易積算する差分を準備し、独立モデルで 53,950 個の途中結果を照合。Rustビルド・高速化の実測・main反映は未実施。
- #1150 のローカル合成差分のテストで厳格なClippyに抵触し得る剰余比較を置換。現行 #1150 PR自体の変更やマージは行っていない。

### 01:00 JST: 非平面NURBSの角付近で最近点が止まるケース

- 解析的な最近点が一意に決まる非平面の双一次曲面で、旧Linuxの最近点・UVを45ケース確認。通常・境界の対照は一致した。距離差が非常に小さい特定の角付近では、返った位置が解析値から約 0.011 mm ずれ、曲面の構成方法3通り・別名保存後の再読込でも再現した。該当3ファイルのソースは現行mainと一致するが、現行バイナリでは未実行。
- 角付近で微小な改善だけを繰り返す場合に、実際に距離が下がる一歩だけを追加評価する差分を作った。解析した模型では108ケース中24ケースで位置差が改善。Rust未ビルドで、既存Draft #1294・#1779・#1782・#1794 と同じ部品に触れるため、重複PRは作らず、それぞれに適用できる共通回帰テストで比較する。
- 現行mainのCIは待機中。#2074 は旧ベースでWindowsビルド段階、まだ現行main向けの確認ではない。#700 の失敗2件は追加された旧検索が既存のショートカットを先に取り込むため。既存のテストと専用コマンド検索を維持する。マージなし。

### 01:10 JST: STEPの単体テスト用18ファイルを照合

- [#2074 の旧候補 `79ac8de6`](https://github.com/07egta/NODES/actions/runs/48551801170) は Linux・Windows ともに 2,427 成功、0 失敗、30 無視。Windows はパッケージの検査・CLI の確認も完了。このCIは `solidcraft-kernel` のライブラリテストを実行しておらず、現行 main の検証でもない。
- [#2076](https://github.com/07egta/NODES/pull/2076) の圧縮済み STEP 18 件は、すべて Git のファイルハッシュ、展開後のバイト数・SHA-256 がマニフェストと一致。現行 main `08852e32` 上で両PRの差分はどちらの順でも同じ25ファイルになった。テスト用ファイルを先にそろえ、次にカーネルの専用テストを回す。
- 頂点を1つ共有するだけの非周期Bスプライン輪郭を、正しい周期継ぎ目として許容しない負のテストを準備。閉じた面という宣言だけでなく、互いに逆方向で使われる同じ辺を要求する狭い差分も作ったが、Rustでは未実行。まだ公開・マージはしていない。

### 01:20 JST: 3MFの読み込みと書き出しの許容差を分離

- 旧 [Linux版 #505](https://github.com/07egta/NODES/actions/runs/48550522993) で、幅が 2⁻²² mm の四面体を 3MF から読み込むと、頂点4個・面4枚・体積 5/1,572,864 mm³ を保持。同じ座標と面の OBJ では頂点をまとめた結果、正しい面2枚が退化扱いになった。幅を8倍にした対照は両形式で読めた。現行 main `08852e32` の 3MF ライターにも同じ座標結合の判定があり、通常の書き出しを頂点番号で検証する差分と回帰テストを用意。閉じた面・正体積・上限の検証は残し、OBJ/STL と印刷向け検査は変更しない。新ライターの Rust テストとアプリ操作は未確認。部品分割は別経路で今回の対象外。
- 旧 Linux の Boolean 差演算では、箱と球を逆にしても 1/64 mm の重なりを削らず成功した。1/16 mm の対照は両順で切削でき、入力順だけでは説明できない。現行版の修正・時間短縮は未確認。
- 現行 main の [通常CI](https://github.com/07egta/NODES/actions/runs/48562170374) はジョブ開始前。Ready 28 件のうち現行 main 向け候補は保留中の [#1150](https://github.com/07egta/NODES/pull/1150) のみ。マージなし。次は既存CIを待ち、3MF の回帰テストで書き出しと再読込を照合する。

### 01:30 JST: 配布されたLinux実行ファイルでSTEPを比較

- [#2074 の旧候補 `79ac8de6` の Linux 配布物](https://github.com/07egta/NODES/actions/runs/48551801170/artifacts/16409619124) は SHA-256 と同梱ビルド情報が CI と一致。旧ベースの該当カーネルと同一の #505 Linux を対照に、同じ STEP を実際の読み込みノードで比較した。
- 旧版が輪郭エラーで拒否した円筒の曲面1枚は、候補版で読み込めた。出力は B-rep 1体・2面、面積は解析値 16.0221 mm² に対して ±0.35 mm² の検証を通過。700 mm 離れた2枚を同じ開いた殻に入れたテストと別々の殻にした対照は、候補版の厳密読み込みで警告になり、形状は返らなかった。通常の三角形・四面体は両版で通過。
- 1点だけ共有する非周期の輪郭は、旧版では輪郭エラー、候補版では開いた殻の警告まで進むが、通常アプリでは両方とも出力されない。適用範囲が広すぎるかを切り分けるため、正しい継ぎ目とこの反例をカーネル単体で次に確認する。現行 main の CI と Windows 上の操作は未確認、マージなし。

### 2026-12-13 20:30 JST: G3候補と共通CIの停止原因を切り分け

- [現行 main `b4b423ad` の通常CI](https://github.com/07egta/NODES/actions/runs/49094550863) と、[#2217の候補 `6a294368` の通常CI](https://github.com/07egta/NODES/actions/runs/49096864147) は、どちらも既存の `src/gltf_io.rs:135` の Clippy 指摘で停止。Linux のテストと Windows のジョブは未実行。直近の #2219・#2218・#2216 も同じ箇所。曲面機能の合否とは区別し、マージしていない。
- [Draft #2181](https://github.com/07egta/NODES/pull/2181) の2ファイルは #2217 と重複せず、同候補への差分適用結果は公開された #2181 のファイル内容と一致。Linux の Rust 1.100.1 で base64 の長さ0〜2の全バイト列と各種長さ、STL の固定長レコード座標を比較する独立テスト3件が成功。全アプリ・指定CIの Rust 1.100.0・Windows の結果ではない。[#2181の通常CI](https://github.com/07egta/NODES/actions/runs/49087728721) は Clippy を通過し Linux のテスト中。完了後に改めて現行 main 向け候補を確認する。

### 2026-12-13 20:40 JST: 曲面の修正候補を同じLinuxビルドで検証

- [Draft #2217](https://github.com/07egta/NODES/pull/2217) の `6a294368` に、左右対称の曲面編集、遠方座標のブレンド、NURBS重みの倍率で変わらないG3判定、および #2181 の共通CI修正をローカルで組み合わせた。対象ツリー `05bf5fa0dd9e8cf0f8aaf1096fbb77e72fd21b39`。Linux・Rust 1.100.1 でカーネルとNODESライブラリを再リンクし、対象7組・40件成功、失敗0。G1/G3 の順序、反転した辺、境界固定の編集と保存・再読込、G3を表せないときに誤った面を返さないことを含む。通常のCIやWindows実機での確認ではない。
- 編集した作例のクランプNURBS一枚を、メッシュにせずSTEPで書いて読み戻す別の試作で、制御点とノットが一致した。現時点では限定条件の試作で、アプリから全形式を保存できるわけではない。次は3Dで選択→プレビュー→確定・取り消しの操作と、部分的なトリム境界での精度を検証する。コードは未マージ。

### 2026-12-13 20:50 JST: 直接編集とSTEP交換を別々に確認

- [Draft #2217](https://github.com/07egta/NODES/pull/2217) 向けの曲面境界合わせUIを、Linuxのビューポート・eguiを使う限定テストで16件確認。変更面、基準面、辺、G0〜G3を指定し、プレビューから確定・取消ができる。確定前は作品を変更せず、確定後は1回のUndoで戻る。画面上の稜線を直接クリックする方式とWindows実機は未確認。ローカル統合ツリー `70794a03` はLinuxデスクトップ実行ファイルをリンクし、既存作例23・24と6次面の作例のヘッドレス検証3件に成功。実ウィンドウ操作の合格ではない。
- STEP試作の3ファイルは、NODESと別のOpen CASCADE 7.8.1でも、開いた1面・4辺として有効に読み込めた。重み・制御点・ノットが元のSTEPと一致し、各面289点の独立計算との座標差は最大約 `1.42e-14 mm`。この3例の比較であり、任意のトリム面や全CAD製品の互換性を示すものではない。対して曲がった有理NURBSの3DMは既存機能で読めたが、同じ形状の3DM書き出しは未対応だった。
- 同じ形の辺でもパラメーターの速度だけでG1合わせが拒否される問題を、20 mmのトリム済み稜線で再現。遠い側も曲線長の中点で方向を求め、ローカル統合Linux候補で対象16件が成功。現行 main の通常CIはglTFのClippyで停止、#2181は旧ベースでLinuxの全ターゲットを通過したがカーネルとWindowsが未完了。マージなし。

### 2026-12-13 21:00 JST: 曲面ダイアログを描画し、3DMの独立読込を確認

- 曲面作業のローカル統合ツリー `70794a0308ddbbff1602064f858964fbeb24b535` を基に、通常の `eframe::App::update` と実際のegui描画をLinuxのソフトウェアOpenGLで実行。実画面の合成ポインター入力から二面を選択し、G2プレビュー、確定、評価、編集モード終了、Ctrl+Z一回で元のグラフに完全復元まで通過。Windows実機や通常のウィンドウ操作は未検証。
- 3DM書き出しの独立試作は、平面化せず、射影が矩形の開いた有理2次曲面を1枚書き出した。曲面・平面・曲面編集後の3ファイルをMcNeel公式の[Rhino3dm 9.2](https://github.com/mcneel/rhino3dm)でも有効な開いた1面として確認。ノット、重み、曲率、周回向きと逆向きの2辺を保持。各面289点の独立評価との差は最大約 `3.66e-15 mm`、境界36点は最大約 `1.78e-15 mm`。Rust試作の4試験が成功し、穴と部分トリムは明示的に拒否。アプリの3DM書き出しには未統合。
- STEPは `NURBS シート化` を追加する別の暫定差分で、作品を保存・再読込しても制御点の編集が出力に残るところまでLinuxで検証（対象回帰29件成功）。従来の登録885種は不変。対象は条件を確認できた未トリム一枚のみ。現行 main `b4b423ad` の通常CIは未解決。#2181は旧ベースでカーネル試験を通過しLinuxビルド中、Windows未開始。今週のWindows実機確認やmainマージを示すものではない。

### 2026-12-13 21:10 JST: 3D稜線の選択と曲面3DMの書き出しをアプリで確認

- Linuxのオフスクリーン描画で実際のNODESメニューから曲面合わせを開き、2面の辺を別々に3Dで指定。共有する頂点では選択せず、辺中央は指定できた。元の作品を変更せずプレビューし、G2を確定・評価後、Ctrl+Zで元のグラフに戻した。150%で画面外の辺を選べた問題は専用ピッカー内で修正し、150%・200%の見切れと重なりを検証。操作案内を含む限定UIテストは252件成功・8件手動計測除外。Windows実機は未確認。
- ローカル統合 `bd25f5ef5c04abcc6738f2186a2f3205f9779527` のメニュー「3DM に書き出す（有理曲面・試験）」から、実際のファイル選択画面で日本語名に保存。出力3,958バイトは協調試験の曲面ファイルと完全一致し、[McNeelのRhino3dm](https://github.com/mcneel/rhino3dm)で重み付き4×3格子と4辺を持つ有効な開いた1面と確認。通常の3DMメニューは従来のまま。別のLinux試験34件では、対象曲面2枚・閉じた箱・三角メッシュが混在する出力と、未対応トリムなどの省略・旧ファイル保護を確認。対象は条件付きの未トリム曲面で、任意の自由曲面出力ではない。
- 公開STEP書き出し関数に中断済みの計算結果を渡すと既存ファイルを上書きできたため、ローカル別差分で中断を先に拒否。Linuxの対象回帰24件成功。通常のGUIは既に古い計算を拒否するため、GUIで同じ不具合が起きたわけではない。現行 main は `b4b423ad`。#2181は旧ベースでLinux全ターゲット4,924件・カーネル1,056件に合格後、リリースビルド中に時間切れ。Windows未実行、マージなし。

### 2026-12-13 21:20 JST: 面どうしの隙間を正しく測り、数値の意味を表示

- 面内方向に実際に0.5 mm離れた有理曲面を、曲面の範囲外まで延長して測ると「なめらか」と誤判定していた。許されるUV範囲で投影し直す修正を、ローカル統合ツリー `693eadca1fb5d5285875bc3fc8edbb387dda3b24` の実ノード ExactStitch → ExactSeamReport で確認。32ケースで修正前16件、修正後32件成功。最大の誤差は約 `3.18e-13 mm`。任意のトリムや曲面全面の保証ではない。
- 値を見る画面に「隙間があります」「測れなかった」などの日本語と単位を表示。値や既存グラフ形式は変更せず、複数結果は従来の生値表示を保つ。ツリー `2658566f2d71551a99d5e6b340963460759a1aef` のデスクトップ型検査と、実ノードの値を使ったLinuxの限定UI試験4件が成功。3D辺選択はTabで候補を移動し、EnterまたはSpaceで確定・Escで戻れる別差分を検証（限定UI253件成功・手動8件除外）。Windows実機の確認ではない。
- 同じ有理曲線でも極端に広いノット区間でG3の微分がゼロに丸められる問題を別候補で修正。正逆の試験と既存を含むLinux回帰34件成功。3次×3次の一部の未トリム曲面を3DMへ形状のまま書く別試作も、McNeel公式の読み取り実装で、重みとノットを保持したまま2例を確認。どちらもリリースやマージ前。
- glTFのClippy修正は #2223 で別途 main `bb2b6d0a09929bcfc2ace9955cd8dd2178c47b63` に反映済み。現行mainの通常Check `49108516450` はClippy成功、全ターゲット試験中。旧ベースのDraft #2181 は同じ修正を持ち、再実行・マージしない。曲面の変更はローカルで、#2152 の投影処理との調整と正式CIを待つ。

### 2026-12-13 21:40 JST: メイン画面のコンパクト表示と、曲面診断の複数出力

- 幅が狭いと作品名と「未保存」が消えていた。コンパクト表示では両方をステータスバーに移し、操作ボタンの位置を変えずに表示。ローカルツリー `12297a073aeb7d668724b01380b04166b24d8e71` のNODESをLinuxのオフスクリーン描画で動かし、800×540論理ピクセル・150%表示で修正前後を比較。Windows実機は未確認。
- 曲面の「連続性の解析」に、最大の隙間・最大の曲率差・測れなかった稜線数を、別々につなげる試験出力として追加。出力0の従来の10数値は維持。複数出力エディタは各出力の横に接続先または「未接続」を表示。実際の試験エディタで、二本を異なる入力へ配線し、コピー保存・閉じる・再読込の後に枝 {2;7} の二つの計算値が一致し、通常形式の原本と開始時の試験コピーに変更がないことを確認。試験形式v2であり、通常形式v1の自動変換ではない。
- 別の統合ツリー `b4ae92369707cdb751e39d9c5f6406ef861d210b` で、実際は不連続な有理曲面をG3と誤認しない修正、2次×3次・3次×2次の一部の曲面の3DM、曲面診断出力と既存の有理曲線の計算を合わせた。Linux対象14件成功とデスクトップ型検査。GUIでの任意曲面やWindows対応を示すものではない。現在のmain `bb2b6d0a` の正式Linux Checkは全ターゲット試験中で、これらの変更は未マージ。

### 2026-12-13 21:50 JST: 複数出力の入口とコンパクト表示

- ファイルメニューに「複数出力のコピーを作成…（試験）」と試験コピーを開く項目を追加。ローカルツリー `3f45dd4c0eb2ab608770f7535ef21b2323d64715` を実際のNODESとしてLinuxで動かし、800×540論理ピクセル、表示倍率150%でポインタ操作を検証。未保存の編集を試験コピーに残し、通常形式の原本のバイト列・パス・編集状態・履歴を維持。起動引数までは検証したが、別ウィンドウの起動は未確認。
- ノード棚の高さを約159から106ポイントに縮め、画面下のエラー表示から診断を開けるようにした。3D表示が空のときは案内が重ならない。ファイル操作のUI試験20/20、別の保存・再読込試験10/10。Windows実機は未確認。
- 別ツリー `9193894e9bbaf8095fef2decc99b99fd787bcb6b` でG0の隙間測定、短い区間のG3、複数出力を含むLinux対象8件成功。重みの偏った別の曲面にG3の誤判定が残り、切り分け中。main `bb2b6d0a` は通常Check [49108516450](https://github.com/07egta/NODES/actions/runs/49108516450)のLinux全ターゲット成功、カーネル試験中、Windows未開始。今回のUIと曲面変更は未マージ。

### 2026-12-13 22:00 JST: 日本語入力とパネル表示を修正

- ファイル名の不正な確定や日本語変換の取り消し後、最初の修正文字が消える不具合を修正。main `bb2b6d0a` のファイル選択を基にした [9026838](https://github.com/07egta/NODES/commit/9026838b021e154bb791023b0aabe302bf177e23) を開発ブランチへ保存。Linuxのファイル選択・テーマ限定テスト35件成功。Windows実機未確認、main未マージ、PR #1323 の別のフォーカス変更との統合を確認する。
- 詳細欄が長いノード名で横に広がる問題を修正。メニューのキー案内は割り当ての変更・無効化を反映し、操作自体はメニューから使える。ローカル統合ツリー `be07a228ceef89eb5846190dcce93d08649feadc` の関連テスト39件成功。詳細欄を開いたまま幅を変えるケースは別の追加差分で検証中。通常の画面は未マージ。
- 一致する有理曲面の辺を約1.79 mmの隙間と誤判定した例を局所的に修正。実カーネル `e7662efd1ceee22abc707e602ab033fbbb6e90c4` の対象6件成功。端点で測れない場合を安全に保ち、0.15625 mmの真の隙間は検出した。極端な座標やG3全体を保証しない。正式CI [49108516450](https://github.com/07egta/NODES/actions/runs/49108516450) はLinux全ターゲット成功、カーネル試験中、Windows未開始。

### 2026-12-13 22:10 JST: レイヤー管理を小画面に収める

- 長い階層レイヤー名でウィンドウが画面からはみ出す問題を修正。800×540論理ピクセルのLinuxで、最大128文字の名前、親の非表示とロック、末尾操作までのTab移動を検証。短い表示でもホバーやフォーカスでフルパスを確認できる。150%・200%、通常・高コントラストを含む関連テスト15件成功。[400f84b](https://github.com/07egta/NODES/commit/400f84bf8497b01db516ff772c3727bdfe3fb461) を開発ブランチに保存、main未マージ。
- 実アプリ右の詳細パネルは、数値入力欄を折り返すとポインタで336/250ポイントまで縮められた。150ポイントを指定すると約163ポイントに広がる再現が残るため、統合は保留。入力とフォーカスの #1323 も現行main上で二つの独立試験が落ち、先行する日本語修正とは分ける。
- main `bb2b6d0a` の [Check 49108516450](https://github.com/07egta/NODES/actions/runs/49108516450) はLinux全ターゲット4,954件、SolidCraftカーネル1,056件成功・失敗0。60分の上限で配布用ビルド中に打ち切り。配布物なし、Windowsはスキップ。未検証のPRをマージせず、同じ寒いキャッシュの実行を無闇に増やさない。

### 2026-12-13 22:20 JST: 詳細欄の幅・曲線評価・3DMの省略箇所

- 右の詳細欄で、数値欄がパネルを押し広げていた。長い数値は丸めず、収まりきらない場合は数値欄内で横スクロールする。実際のNODESで、共通属性を開いたまま336→250→150ポイントへ動かし、元の幅に戻せることを表示倍率150%と200%で確認。ローカルUIツリー `d0ca7141ac2fe913a1454cf770bb00db3d376d7e` の関連56件成功。Windows実機は未確認。
- 端点の間に浮動小数点で表せるネイティブ値がない有理2次円弧で、中点が始点に化ける不具合を修正。半径5 mmの例で (5,0) ではなく (3,4) と評価し、広い区間でも曲率0.2を保持。既存の短いノット区間での安全な拒否もCLIの4件すべてで確認。検証中の `4253b27b61abb53f73b961d46b4ee1497a3c364a` は、曲線・3DM・複数出力を含む対象26件成功。
- 実際に作品を開き、ファイルメニューから3DMへ出して、直方体1件を保存しつつ、対象外の円柱2件について「出力ツリー2・枝 {0;0} / {1;0}」を表示。元作品と3DMの内容は確認画面を閉じても変わらない。実オフスクリーン描画を実施、表示ソース `bccdc32656a91e2185abfafc6cdf015709aa7d11`。対象の有理曲面では境界をどの隅から数えても書き出せるが、任意トリムや曲面ソリッド全般の対応ではない。今回の変更はmain未マージ。
- 前回のLinux件数は、直接の全ターゲット試験4,942件と、そこから起動した子試験12件を合わせて4,954件。公式CIは前回と同じ配布ビルド時間切れのままで、Windows・配布物は未確認。

### 2026-12-13 22:30 JST: 書き出し確認、弧長の保存検証、曲面診断の停止

- 上書き確認では最初に「戻る」を選択し、Enterの長押しを上書き許可にしない。[1a5d3f9](https://github.com/07egta/NODES/commit/1a5d3f9be57ec40d84a063ecd0d96f3b50100ead) を開発ブランチに保存。Linuxの実アプリで150%・200%表示の入力を検証し、長押しとEscは既存3DMを変えず、選択後の新たなEnterだけが正しいファイルに書き出した。対象31件成功。main未マージ、実機Windows未確認。
- 有理2次曲線の弧長・中点・等分割について、通常作品を保存して開き直す経路と、複数出力用の試験形式を再読込する経路で検証。2本の曲線を枝 {2;7} / {10;0} に入れ、長さ、点、元のノット区間、下流計算が再読込前とビット単位で一致。対象4件、保存経路1件、旧CLIの拒否4件すべて成功。すべてのNURBSや通常版での任意の複数出力を保証しない。
- 曲面診断は途中結果を出さず中止へ。257点、開始5 ms後に停止要求するLinux実測の7回中央値で、4×4曲面は開始から終了まで196→15 ms、11×11では581→22 ms。止めないときの10数値はビット単位で一致。曲面・弧長の変更はローカルで未マージ。
- 22:36の優先変更を受け、ベクターアイコンと全体デザインを先に進める。アイコン、ツールバー、棚、配色、ブランドSVGを別担当にし、全体の配置と操作は実アプリで確認する。

### 2026-12-13 22:40 JST: ベクターアイコンと作業画面の刷新

- 6体のAstraで分担。オリジナルのN型ロゴ、ツールバー、精密曲面の輪郭、補助アイコンと棚を組み合わせた。棚の見出しを揃え、グレー基調・緑アクセントの標準テーマに調整。1600px幅のハイDPIを含む別の部品検証では、小さいアイコンの輪郭とフォーカスを比較した。編集用SVG 215点を整理。
- 実アプリの3D表示が狭いときは、寸法や体積を形状に重ねず「計測」の小窓から確認できる。既存の測定値・印刷可否の注意は維持。Linuxで800×540論理ピクセル、150%の実表示とパレット操作を描画し、ローカルツリー `a314a52bf1b2b9ee4162867ffc2d6dc55c18dca2` の関連80件成功。Windows実機は未確認。
- [#2227](https://github.com/07egta/NODES/pull/2227) の統合で署名付きmainが `060906a3a0f964df6c9c629524ab80ba811d9d88` に進んだ。上のデザインは旧系統からの検証用試作。変更された棚・ツールバー・断面表示などを維持して移植中。正式Check [49116897265](https://github.com/07egta/NODES/actions/runs/49116897265) と新しい依存関係での検証は未完了。デザイン実装は未マージ。

## 2026-12-13 23:07 JST — GUIの実画面確認とLinux Check停止要因の切り分け

- 現行main `5c124cf7a56d11cbfae8a4c4a82618973e0574f6` から [デザイン作業ブランチ](https://github.com/07egta/NODES/tree/design/nodes-ui-20261213) に3コミットを保存。最終 `350acf1402e463d4a3153793ce1694010fc40457`、tree `2940c9f1887989ed51af7fde30351f0ddd0cf544`。アプリ・配布ロゴの統一、曲面の切断法2種を含む76種の機能アイコン、グラファイトテーマ、狭い3Dビューの「操作」「計測」、最近開いた作品の別名パス・IME対策。既存PR #1014 と重なる選択表示は二重に積まない。#1664のドロップ処理は変更なし。
- 同じロック済みライブラリ上で実際のLinux Appを150%・200%の双方で起動。精密曲面パレット・計測・3D操作ガイドのクリックと、200%で「操作」が折り返さないことを確認。対象回帰80件成功・0失敗、実画面リプレイは2倍率とも成功。実行ファイル SHA-256 `d6fff84ae4f98d60faf289138c160a0ff15800178ab373ebb23bcce434c9fb4e`。Windows実機・正式配布・mainへの統合は未確認。
- [main Check 49117398675](https://github.com/07egta/NODES/actions/runs/49117398675) は Linuxの `clippy::needless_bool` で停止しWindowsはスキップ。判定を変えない1ファイル修正を [Draft #2232](https://github.com/07egta/NODES/pull/2232)、head `3eafcdae76d76786e9f922b3b4102b78b694bee6` に隔離。Linux CLI単体6件と従来版とのファイル種別比較5ケースが一致。[修正PRのCheck](https://github.com/07egta/NODES/actions/runs/49119284001) が実行中。次に正確な候補SHA・Linux/Windows・通常レビューを確認する。未検証のまま統合しない。

## 2026-12-13 23:18 JST — 形状に使える画面を広げ、日本語入力の誤操作を修正

- [デザイン作業ブランチ](https://github.com/07egta/NODES/tree/design/nodes-ui-20261213) を `265baf9979206abd6818533c916853dc9623197e`（tree `4cfda3f49eeb7577e5cabd453594681ae28e956a`）へ非強制更新。3D表示切替と各モードを1行にまとめ、キーボード選択・旧コマンドは維持。Linuxの同一 800×540論理pt・200%表示でプレビュー高 140→171描画px（約22%増）。コマンド一覧ではキーボード行を色に加えて縦線で表示。
- 最近の同名作品は短縮しても所属・保存先・合成文字を識別でき、IME確定キーで誤って開かない。複数出力の確認画面は全角ノード番号に対応し、IME取り消しで別のワイヤや結果に切り替わらない。既存ロック済み `unicode-segmentation 1.13.3` の直接参照のみ追加、新規パッケージや保存形式変更なし。
- 同じソースからビルドしたLinuxのヘッドレスEGL App（実行ファイル SHA-256 `b1af084a9529dc414cf645c1f15ec029efe3686569a7a4fa45568ad2c58a3b07`）で関連140件合格、失敗なし・手動ベンチ等3件除外。150%/200%で実際に計測・操作ガイドを開き、同名4作品から指定ファイルを再読込して既存ファイルが不変であることを確認。Windows実機やネイティブIME、mainへの統合は未確認。
- 先行 [#2231](https://github.com/07egta/NODES/pull/2231) と Draft #2232 が同一ベース・同一差分・同一合成tree `12827e8c` のため後者のみ閉鎖。前者の [Check 49119159693](https://github.com/07egta/NODES/actions/runs/49119159693) はLinuxのClippy通過、全ターゲットテスト実行中。Windowsおよび通常レビュー待ち。mainに直接変更していない。

## 2026-12-13 23:27 JST — ライトテーマと狭い画面での操作を改善

- [デザイン作業ブランチ](https://github.com/07egta/NODES/tree/design/nodes-ui-20261213) を `3b8982590d773d60fcc8b3b74d07284d9664895f`（tree `23508e57d13ff0ad24a566cf7633727c0a72ccc7`）へ非強制更新。ライトテーマの検索選択・ホバー行の文字コントラストを改善。狭い3Dビューで方位キューブと「操作」「計測」の重なり、改行、ポップアップの誤切替を解消し、空ビュー内の短い日本語案内は収まるときだけ表示する。
- 最近の作品はキーボードで移動すると現在の行を表示し、画面外の履歴消去はEnterでまず表示するだけ。複数出力の配線解除では対象のノード番号と出力をメニュー・結果に表示。ファイルの形式や配線解除の処理自体は不変。
- デザイン枝のLinuxヘッドレスEGL App（SHA-256 `b7c513270c33ab6f793f2d599a81037b660823ed40c99efc65b9bfdb25590acf`）、150%/200%で選択行と別名保存、同名作品の再読込、プレビューを実操作。関連120件合格・失敗なし・手動ベンチ等3件スキップ。Windows実機・統合は未確認。
- 23:26時点のmainは `ce6ad8789b8bf5ed8acf41a58b9ba8211ad10703`。[新しいmain Check 49121323145](https://github.com/07egta/NODES/actions/runs/49121323145) 待ち。#2231の旧合成候補は前main 5c124cf7 基準のため統合判定には使わない。新mainとの差はスケッチ、Data Tree、評価器、メッシュBooleanの対象で、上記UIの5ファイルには重複なし。上記UIテストはデザイン枝の証拠で、新mainに統合した検証ではない。

## 2026-12-13 23:40 JST — デザイン枝を現行mainに追随させて検証

- [デザイン作業ブランチ](https://github.com/07egta/NODES/tree/design/nodes-ui-20261213) を `ab4fb797266a08d350b95e29bdbd1b72bef2dee7`（tree `6755cccebd36acda047fd99fff1564f85ca6e014`）へ非強制更新。旧デザイン枝と `ce6ad878` の両方を親として保持。狭い3Dビューで中央の形状選択を維持し、形が空なら短い日本語案内を表示。長いIDの出力ボタンは全体を描画できるよう折り返し、履歴でポインターとキーボードを切り替える際の隠れた行への誤操作を防ぐ。
- `ce6ad878` 自体のロック済みLinuxライブラリ（SHA-256 `f87d5608baf7cbc4f9783b5b9db5dd0e77ba283dfdbb98691c85069e30c889d3`）に、上記treeのAppをリンクしてEGLで検証。実行ファイル `cc57a55bd1bfe8ea733c8f58a8197a2f362f0142457e0452a9e50af26356c06b`。150%/200%の操作8実行、関連120件合格・失敗なし、手動ベンチ等3件除外。Windows実機、通常のOS IME、mainへの統合は未確認。
- 現行mainの [Check 49121323145](https://github.com/07egta/NODES/actions/runs/49121323145) が同一Clippy警告で停止。既存[PR #2231](https://github.com/07egta/NODES/pull/2231) の差分を1ファイルのまま `ce6ad878` に非強制同期。head `c750978a`、合成 `cac25cd5`、tree `26cd1e43`。新しい[Check 49122268019](https://github.com/07egta/NODES/actions/runs/49122268019) は実行中。mainやワークフローへの書き込みなし。旧候補のCI判定は流用しない。

## 2026-12-13 23:49 JST — 視点を回した後の収まりとファイル選択を改善

- [デザイン作業ブランチ](https://github.com/07egta/NODES/tree/design/nodes-ui-20261213) は `ebc951aa298cfd476c8c7cb83142498b20cb9be3`、tree `679cde26962ce2a6bc818fcf13ea367efa73f942`。キューブの向きはリリース座標で決め、リリース後に同フレームでポインターが移動しても選択を変えない。細長い形状を斜めに回したときの表示範囲を保つ。ファイル選択では日本語名の違いと上書き先を表示し、表示範囲に入っていない項目はEnterで選ばない。
- ロック済み `ce6ad878` のライブラリをリンクしたLinuxヘッドレスEGL App（SHA-256 `9d48e062d1074a6f45d333ccd8e39d7301777e851de9a1ea1757a6358d709a7c`）。150%・200%のApp操作4実行、関連143件合格・失敗なし（ファイル選択27件と視点キューブ2件を含む）、手動計測等3件除外。OS実機IMEやWindowsでの結果ではなく、mainへの統合も未完了。
- [Windows配布監査の別枝](https://github.com/07egta/NODES/tree/fix/windows-redistribution-audit-20261213) は `41c0aeaf08baa57faf980bb4a55f5451777dcedb`、tree `49ef50307e5df674ce246395a57f11f7fd598935`。配布同梱の通知文と、配布前のシミュレーションに必要なメタデータ検証を修正。重複・大小文字違いの実行ファイルを拒否し、合成ZIPの試験合格。配布の権利・署名・実機は未確認、公開判定HOLD。通常のCI用ZIP・ワークフロー・mainを変更していない。
- [#2231 Check 49122268019](https://github.com/07egta/NODES/actions/runs/49122268019) はLinuxのClippy通過、全ターゲット試験実行中。Windows側と通常の統合条件は未確認。

## 2026-12-13 23:59 JST — キーボードの移動と誤操作対策

- [デザイン枝](https://github.com/07egta/NODES/tree/design/nodes-ui-20261213) `74308a4c27be96f597361a043aa6456d5228b7a1`（tree `ecf2eccd413c58e80db4dff2e5ef0d776975c704`）。コマンド検索からファイルツールへ移動し、フォーカスしたアイコンに日本語の操作名を表示。保存先の未確定入力やIME・押しっぱなしのEnterで保存を実行しない。複数指の操作で視点キューブが誤発火せず、画面外の配線先は表示してから新しいキー入力を求める。
- `ce6ad878` のライブラリを使ったLinuxヘッドレスEGL Appで150%/200%を確認。関連153件合格・0失敗・3件除外。main統合、実機Windows・OS IMEは未確認。[CI修正 #2231](https://github.com/07egta/NODES/pull/2231)はLinuxの全ターゲット試験中。

## 2026-12-14 00:09 JST — 画面外のノードと上書き先の誤操作を防止

- [デザイン枝](https://github.com/07egta/NODES/tree/design/nodes-ui-20261213) を `ae67fb3599fde2c655991d90e1ba91b180cc94d1`（tree `1b025ce1ccd573c6b48252c2a7f4051a6e0f8c6c`）に非強制更新。ノード棚はキーボードで移動先を表示し、画面外の項目にEnterを押してもまず表示するだけ。出力接続の検索を切り替えたら、古い結果へのスクロールを持ち越さない。上書き確認には実際に上書きされる保存先を表示し、見切れた確定ボタンをキーで押さない。
- `ce6ad878` のライブラリを使うLinuxヘッドレスEGL App、150%・200%の操作4実行、重複を除く関連153件合格・0失敗・手動計測等3件除外。Windows実機・OS IME・main統合は未確認。
- ライブラリ全体の仮想リストは別試作。縮小後の行クリックで意図しないノードが追加される検証結果があったため、本コミットから除外して再現条件を保存。
- [#2231 Check 49122268019](https://github.com/07egta/NODES/actions/runs/49122268019) はLinuxのClippyと全ターゲット試験に合格。SolidCraftカーネル試験中で、Windowsや統合の条件は未確認。

### 2026-12-14 00:18 JST: ノード一覧と、作品・配線を選ぶ操作
- デザイン枝の [2b3208fd](https://github.com/07egta/NODES/commit/2b3208fdf038e10536cd15129dbac624d77a1305) で「消去」ボタンの実測幅を確保し、検索で行が動いて別ノードに当たる問題を修正。表示付近だけ行の操作部品を作り、絞り込み中も種類でフォーカスを識別。スクロールで位置が変わったポインター解放や、隠れた操作への決定キーを拒否する。
- LinuxのAppで150%・200%の円追加と★を確認。独立した狭幅試験では926種類・1,852操作を両倍率でTab移動。420〜1,024ptの8条件で9〜15ノード行を構築。24件の古いポインター解放を拒否。アプリ全体のFPS測定ではない。
- 続く [b601c1f8](https://github.com/07egta/NODES/commit/b601c1f8f9eef833ea024e60f79811573550d717) では、未確定の場所から古い同名作品を開かず、場所確定後の次のEnterで日本語名の目的作品を開く。配線確認は小さい画面のTabでフォーカス先を表示し、同じノードへつながるA/B入力を確認できる。ベース `ce6ad878`、ツリー `89b5393033a351116d0d0c79886f5a3b36cdc740`、Linuxの対象試験184件合格・0失敗・3件除外、150%・200%のApp再現4実行合格。mainへの統合とWindows実機は未確認。
- [#2231 Check 49122268019](https://github.com/07egta/NODES/actions/runs/49122268019) はLinux全ターゲットまで合格。カーネル試験が継続中で、Windowsや保護ゲートは未確認。NURBSの折り返しは追加再現を得た。暫定ガードでは残る例があり、改良版は抽出試験80件、新しいネイティブ試験が必要。メインへの統合や曲面全体の保証はしていない。

### 2026-12-14 00:29 JST: 表示ツール・書き出し・曲面オフセット
- [デザイン 361a8041](https://github.com/07egta/NODES/commit/361a8041af468d8f02d0201705fa440ee012146a) でコンパクトな表示ボタンにオンの線と日本語の状態を追加。操作モードをまとめ「表示」の項目が狭い画面でも見えるようにし、再計算待ちや寸法変更後の古いSTLをスライサーに渡さない。ベース `ce6ad878`、ツリー `2e0287a96fd64d1b51ba0138844f4ca0fd45ae79`、Linuxの関連190件合格・3件除外、App操作は150%・200%の計6実行で合格。スライサー実機起動とWindows実機は未確認。
- [曲面オフセット fd774533](https://github.com/07egta/NODES/commit/fd774533667d91105727e8c2ccb59583444d3b47) は狭い曲率ピークを既存のトリムから追加で確認。2つの公開ノードで折り返す16条件を拒否、正常24条件を許可。曲面上の7,416検査点で誤差0.002057 mm未満（許容0.01 mm）。ネイティブ6件合格。全面保証ではなく、main未統合。
- [#2231](https://github.com/07egta/NODES/pull/2231) はLinuxカーネル試験まで合格し、配布用ビルド中。Windows未開始、保護条件を維持。

### 2026-12-14 00:38 JST: スイープのアイコン、誤操作・誤接続の防止
- [デザイン 4cbc0cc8](https://github.com/07egta/NODES/commit/4cbc0cc8abf4934002edfbe569514fa734423688) で1/2レールを線の本数で判別できるようにし、コマンド検索で古いポインター解放や取消後の実行を防止。同名の別ファイルに置き換わった書き出し先は再承認が必要。「表示ツールに移動」でフォーカスを移し、キー押しっぱなしでは操作しない。ツリー `8326eb7067cc9b5bfda8e55f6fb2669876e6c742`、Linuxの関連192件合格・3件除外、150%・200%のApp操作8実行。Windows実機・原子的なファイルロックは未確認。
- [GHX df7ac6d3](https://github.com/07egta/NODES/commit/df7ac6d358b5194375ee5045d113c57bece6903d) は空GUIDを出力元として解決しない。Linux実ライブラリで57件合格、McNeel原本が必要な1件を除外。保存・再読込後も正常な5接続の19桁IDと出力値を保持。main未統合。
- [#2231 Check 49122268019](https://github.com/07egta/NODES/actions/runs/49122268019) はLinux全ターゲット5,456件とカーネル1,063件の試験に合格後、配布ビルドが約60分の上限で中断。配布物なし、Windows実行なし、mainへの統合なし。曲面は別の面中央の折り返し4条件をネイティブで再現。トリム穴を誤判定しない判定方法を切り分けており、修正はまだ。

### 2026-12-14 00:49 JST: 面編集のSVG・保存前の保護・曲面中央の検査
- [デザイン 6a366853](https://github.com/07egta/NODES/commit/6a366853dbe52cea5d06e4ab7bfb563821fdc8e4) で面の除去と修復の輪郭を区別し、配線を閉じるときの取消と位置が動いたボタンを守る。計算エラーのノード数から診断を開け、IGES/STEPを実ファイルと同じ形式で通知。Linuxの対象試験202件と150%・200%のApp再現6実行に合格。局所試験であり全Typed群、Windows実機、main統合は未確認。
- [曲面中央 0fa324ec](https://github.com/07egta/NODES/commit/0fa324ec3a8d638ee36b8e16f5a1c54b32ff2d76) は全域と確かめられたテンソル面だけ最大24点追加。正逆向きとUV範囲を変えた20条件で折り返す8条件を拒否、正常12条件を維持し、穴のある面も別の対照で確認。ネイティブ11試験合格。任意の面の折り返しゼロを保証しない。
- [GHX f8037eb3](https://github.com/07egta/NODES/commit/f8037eb38e004c59928e520a3c41efa07204d502) で確認済み配線の適用から新たに生じる循環を保存前に拒否。既存データは変更されず、正しい5出力は再読込・再評価で一致。ネイティブ9件合格。#2231のCI、Windows、main統合は前回から変更なし。

### 2026-12-14 00:58 JST: 値の選択と集計、CAD入出力、曲面の公開ノード検証
- [デザイン eee41d13](https://github.com/07egta/NODES/commit/eee41d136c9f9c256f3b97ba5ed37d2535fb2f20) は「値を見る」の複数選択で対象を明示。同じ出力の集計は評価世代ごとに再利用し、10万要素の16回表示では再集計1回（アプリ全体の速度測定ではない）。3DM/3MFの場所欄は移動が確定してから使い、Undo前のメモ削除メニューは別メモに作用させない。オフセット面と厚みのSVGを区別。ツリー `f083abe880cc63b0687168b0a5a057d84e917040`、Linux対象229件合格・3件除外、150%・200%の実App操作4実行。Windows実機とmainは未確認。
- [曲面中央 0fa324ec](https://github.com/07egta/NODES/commit/0fa324ec3a8d638ee36b8e16f5a1c54b32ff2d76) を実ライブラリと両方の公開オフセットノードで追加検証。向き・パラメーター尺度を変え、折り返す16条件を拒否、正常28条件（実際にトリムして穴を作った面4条件を含む）を維持。50,724検査点で最大誤差0.002107 mm未満、許容0.01 mm。任意の面の保証ではない。#2231のCIとmainは前回報告から変更なし。

### 2026-12-14 01:08 JST: 表示中の値・グループを確実に操作する
- [デザイン f3ed42d8](https://github.com/07egta/NODES/commit/f3ed42d8ce15ad53e22df1e907d000d94815b865) は表示更新前のコピー操作を無効化し、Undo前のグループ操作と名前欄の履歴を新しい対象へ持ち越さない。グループ名の日本語入力にも対応し、フィレットと面取りのSVGを区別。ツリー `54811f9aae78c50626fad54c910741a92757511d`、Linux対象234件合格・3件除外、150%・200%で実App操作4実行。
- [タグ付き配線 e65e9b05](https://github.com/07egta/NODES/commit/e65e9b053fd9664acf2fe95b73f8c2981e5e238a) は重複した枝・値・項目を含むデータを直前の選択やUndo/Redoを消さず拒否。正常な5出力は実ライブラリで保存・再読込・再評価まで一致。11件合格。
- 同じ物理形状を別のUV座標で表したときだけ曲面の平面トリムが失敗するケースをネイティブで再現。原因箇所と修正は未確定。3DMの索引作成をファイル1回にする候補は限定試験25件合格、全ライブラリの再検証はこれから。#2231とmain、Windows実機は変更なし。

### 2026-12-14 01:18 JST｜STEPばらし表示、保存確認、テスト検証
- [デザイン枝 `38ea208d`](https://github.com/07egta/NODES/commit/38ea208d85291e74e0699f9f2352ffa0d4b8fa4a)：STEPの読み込みと書き出しに逆向きのSVG、検索に日本語のキー操作一覧、未保存の確認には次の操作と狭い画面の縦並び。保存・戻るの動作は維持。ツリー `09475c92ca3b7f6d77ddf81373b814e714500a13`。Linuxの実Appで対象111件合格・3件除外、150%/200%の2描画確認。Windows実機とmainは未対応。
- [#2231](https://github.com/07egta/NODES/pull/2231) はLinuxの配布ビルドが時間切れ、Windows未実行。ランダムテストの候補は55,680入力の生成結果がバイト単位で一致し、生成＋直列化だけの同一機ローカル測定248.929→8.778秒。テスト全体は390秒のローカル上限で中断したため、CI成功や評価処理の高速化とは見なさない。パッチは非公開。別の真偽演算テストでは、接触・重なり・貫通穴などの648条件で、各倍率／移動・演算順の体積と面の向き等が一致。
- 3DM索引の限定検証では混合Rhino 8形状で6→1回、64立体で64→1回、全108形状の測定値とトポロジーが一致。全アプリの候補版はメモリ不足で未検証。等価な曲面でトリムが失敗する件はホストのUV逆算が定義域外の解を選ぶところまで再現。次は有効領域の境界で分けて検証する。

### 2026-12-14 01:28 JST｜狭い作業画面とB-rep記号
- [デザイン枝 `9c504a46`](https://github.com/07egta/NODES/commit/9c504a464552171c1aae0c7ac0c61a6aa923c22d)：上部は左側の実寸に合わせて右のツールを配置し、下部は診断・状態を重ねない。格子・ミニマップは表示メニューでも操作可能。深い枝パスは全体を読める導線を残して折り返し。B-repの面の稜線番号・隣接面は別のSVG。ツリー `c3198c44b2a57eb8ff00da7aa98134137c34b9e0`。Linux実Appで対象142件合格・1件除外、150%・200%で操作確認4回。Windows実機とmainは未統合。
- [#2231](https://github.com/07egta/NODES/pull/2231) は依然として配布ビルドの時間切れで、Windows未実行。テスト候補は全55,680グラフの生成結果を維持したまま一部1,920グラフを評価。Booleanだけに偏った小区画の成功比率不足を全体の失敗と混同しない。長い区画は未完。CIの条件・ワークフローは未変更。
- 曲面トリム候補は、単一の閉ループが通常の矩形ホスト面にある場合に限ってUV逆算を定義域内に制限。独立試験2/2、2種類の座標表現で環・円盤側とも結果を確認。統合カーネル未検証、オフセットも別問題。3DMは同一UUIDの形状を含む正順・逆順の16体で同じ形状と順序を確認し、索引作成12→1回。メモリや実時間の改善は未確定。

### 2026-12-14 01:38 JST｜曲面トリムの修正、ロフトの統合判断
- [曲面トリム修正 `5ac10713`](https://github.com/07egta/NODES/commit/5ac10713b5e4f7a2cab208ca09beaf8ef72bb260)。形の同じ非線形チャートで、UVの候補が定義域外へ飛ぶと閉じた切断が失敗していた。認証済みの単純な全域面に限って有効域で求め直す。既存の切断・オフセット判定は維持。ツリー `175d1cec4e3033d77b0af02102147b54952f9d40`、Linux実カーネルの公開回帰1件、既存回帰10件、明示的な長時間検証1件が合格。mainとWindowsは未統合・未確認。
- [#2236](https://github.com/07egta/NODES/pull/2236) のメッシュロフトは、同じ巻き方向の異なる三角形断面で一方が反転し、2か所の自己交差が生じる。従来の解析値100 mm³に対し、変更後の25 mm³は自己交差した三角形の符号付き合計であり実体積ではない。PRの辺の向き・正体積チェックはこのケースを通してしまうため、統合しない。次は断面の巻きと対応を維持する場合を検証する。
- [#2231](https://github.com/07egta/NODES/pull/2231) に再起動はかけていない。別のローカル長時間ケースは109.207秒のうちSimFlockが109.205秒。型名がMeshSplitPartsでも、メッシュ演算が遅いわけではなかった。候補は独立の計算で1比較11.221→8.462秒、値と中断判定を維持。密集時の拒否は遅くなった。GrayScottの候補は限定比較で約4倍、全体の再ビルドは175秒の上限で未完了。どちらもCIの通過・アプリ全体の高速化とは扱わない。

### 2026-12-14 01:46 JST｜投影のSVGと無効ノード表示
- [デザイン枝 `52a059df`](https://github.com/07egta/NODES/commit/52a059df757836dcc317f1bae2a9e25fe4fd75c2)。直角に平面に落とす投影と方向指定の投影を別のSVGにした。「値を見る」は無効ノードと空データを区別し、同名でも番号が読める。狭い画面のツールバーとステータスバーの実アプリ回帰を追加。ツリー `8356555a6ad4c3112c27791adf440e6915faf5d7`、Linux実アプリ72件合格。Windows実機とmainは未確認。
- [#2236](https://github.com/07egta/NODES/pull/2236) はLinuxのClippy（既知の `nodes_ai_files/mod.rs:78`）で失敗、Windows未実行。別途ロフトの自己交差を再現済み。完全に同じ断面列でも「始点ずれ」と意図した90°のねじりは区別できないため、無条件に整列させず、既定の点順を維持する方向で検証。非公開の明示選択モデルで解析値100 mm³かつ自己交差なし。PRとCIは未変更。
- 次のUI候補：Ctrl+FでIME確定の全角数値を正しく検索し、曲線同士・曲線と面の交点を描き分ける。現在は限定試験までで、次の実アプリ検証を待つ。GrayScottとSimFlockの局所改善を含む実ライブラリはビルド済み、既存版との出力比較を実行中。実アプリやCIの高速化はまだ主張しない。

### 2026-12-14 01:57 JST｜SimFlockの再現テストと狭幅の操作性
- [SimFlockの改善枝 `dbc744b0`](https://github.com/07egta/NODES/commit/dbc744b0c0996b37597f022cb669dd42f6633858)：セル内の順序を保ったまま近傍探索を軽くした。時間切れになっていた実グラフがLinux実ノードで29.121秒（60秒判定内）、4,096点・98,304バイトが従来と一致。探索1億回ちょうど／上限超過と中断の独立検証も一致。ツリー `4da84cf12d441b39c0f06ac74483820221d40dbd`。これはローカルのケースで、ビルド条件の異なる旧計測との速度比、GitHub CI成功やmain統合は主張しない。
- [狭幅の棚 `1e103603`](https://github.com/07egta/NODES/commit/1e1036037c186f2f0e0e2ea1e599f54ecf4e57eb)：「投影」「交点」のような語尾を途中で割らない配置に調整。Linux実アプリ50件合格。続く[デザイン枝 `9b9ae55a`](https://github.com/07egta/NODES/commit/9b9ae55aa4bc13174b7bd82479e8f0b05ef57342)では、同名の接続元もIDで区別し、長い名前でも「切断」を押せる。通常CADの辞典は閲覧のみを明示、シェルと穴ふさぎのSVGを描き分けた。ツリー `7238445e91738fcfb34fc3c568163ab5b7192602`、Linux実アプリ63件合格。Windows実機・mainは未確認。
- [#2236](https://github.com/07egta/NODES/pull/2236) はロフトに加えて、閉じたパスのメッシュスイープでも従来0→変更候補4か所の自己交差を独立再現。局所フレームのねじれ分配が正しくても壁が交差するため、その部分だけの統合も保留。3DMは読込終盤のキャンセルを部分成功にする既存不具合を限定試験で再現・修正（候補31件合格）。通常の未対応形状警告と順序は維持、全体のビルドと公開は未実施。

### 2026-12-14 02:08 JST｜3DM中止とキーボードの誤操作を修正
- [3DM修正枝 `b6802d89`](https://github.com/07egta/NODES/commit/b6802d890a45d8bcb4f7be9cc2d5c29e9ac134fe)：最後のB-rep変換中にキャンセルされたとき、読めた形状だけを成功扱いにせず中止を返す。ツリー `52a5baebdd4ffede4d7073d833d03206d4dc0c32`。Linuxの実ライブラリと公開APIで平面2体・曲面1体を確認し、再試行も成功。限定試験31件、通常の未対応通知と並びは維持。
- [デザイン枝 `e6ff3600`](https://github.com/07egta/NODES/commit/e6ff360056702042cda1c7ba9bc3663f41074a1c)：コマンドパレットでは画面外の操作を最初のEnterで表示するだけにし、保存・別名保存・閉じるはフォーカスされたボタンを優先。試験版配線の検索は配線できない出力の宣言も表示。結合と編み合わせのSVGを描き分けた。ツリー `92af6f21cf1e70c4c0b678cce25cbd24e38b0a44`、Linux実アプリ40件合格・計測1件除外。main統合・Windows実機は未確認。
- [#2237](https://github.com/07egta/NODES/pull/2237) の曲線交差候補をLinux実ライブラリで独立照合。内接・近接円64条件で、参照から0.001 mmを超える余分な点は12→0、点数不一致は24→18条件。未解消例では1点の内接に3点、最近点でも約6.64×10⁻⁵ mm離れる。今回の条件では新しい点数悪化なし。Checkは既存Clippyで失敗しWindows未実行、統合しない。
- 曲面の連続トリムには別の残課題。非線形UVの同じ形状でz=1→2の2回目だけ拒否し、z=2→1と線形UVでの両順序は成功。既存の単一トリム修正はそのまま。次は2回目の輪郭の所属判定と閉輪郭の補間を、穴を誤って含めない条件で切り分ける。

### 2026-12-14 02:17 JST｜U/VのSVGとキーボード操作
- [デザイン枝 `b368e349`](https://github.com/07egta/NODES/commit/b368e349870550167d8d36bfba8607ff0058e9f1)。曲面のU区間を横線、V区間を縦線で表すオリジナルSVGに変更（端子数ではなく、主軸を示す）。Ctrl+Kではフォーカス中の候補や閉じるボタンが優先される。画面外の入力配線は最初のEnter/Spaceでは表示だけにし、押し直したときだけ切断する。Linux実アプリの関連テスト81件合格・1件除外。Windows実機とmainでは未確認。
- [3DM案内 `96c1ab12`](https://github.com/07egta/NODES/commit/96c1ab126584881ec7cf376a42c79074f2bee03a)。平面だけという古い記述を、一部の曲面・NURBSに対応し複数シェルに未対応、という案内に修正。既存の読込処理は変更なし。Linux実ライブラリで曲面の1立体を読み込み、関連実アプリテスト61件合格。
- 連続曲面トリムは、非線形UVの2回目で交線と閉輪郭は得られるが、母面側の所属判定で122/122点が既存の外周から外れると特定。試験限定の有界逆写像なら122/122点が入る。一方、1回目の閉じ継ぎ目にはXY投影で自己交差する例を独立に確認（厳密な3D交差は未確認）。所属判定だけの緩和はしない。
- [#2237](https://github.com/07egta/NODES/pull/2237) の前回18/64件は「理想の接円との点数差」で、すべてを重複とは断定できない。丸め後の解析円では二根になる例があるため、丸めで位置がずれない二進有理数のテストを分離した。新テストは解析値のみ確認、実カーネルでは未実行。[#2231](https://github.com/07egta/NODES/pull/2231) のClippy修正はLinux局所検証のみ成功。必須CIのリリースビルド時間切れは未解消で、再実行していない。

### 2026-12-14 02:27 JST｜狭い画面、曲面編集のSVG、接点の比較試験
- [ライブラリ検索 `32ea9551`](https://github.com/07egta/NODES/commit/32ea955107fcfb8d8174e2a45dea99c4e5ede25a)。日本語を一律10文字で切らず、実際の幅で省略。通常幅では「SDF 球の滑らかな差／積」を見分けられ、最狭幅でもキーボードのフォーカス名は全文。Linux実アプリ9件合格。
- [狭いキャンバス `767b6f43`](https://github.com/07egta/NODES/commit/767b6f43ccfa7a1eddc1423ed85b680c1d99bb30)。初回の「ノードを追加」「作品例を開く」は実際の表示幅に合わせ、横並び・縦並び・ラベル付きのフォーカスがあるアイコンへ切り替える。幅・テーマ・倍率45条件の両操作（マウスとEnter）および初回起動を含むLinux実アプリ6件合格。
- [SVGと診断 `2077fb65`](https://github.com/07egta/NODES/commit/2077fb65457b9b074276b224cac9aef0fddc684c)。隣の面も再構築する立体の面移動と、選択面を単独でオフセットする操作を、立体と1枚の面のSVGで区別。診断の「入力の詳細」に対象ノード番号を出し、フォーカス時にも読み分けられる。Linux実アプリ64件合格。上記3件はいずれもデザイン枝、mainおよびWindows実機では未確認。
- [#2237](https://github.com/07egta/NODES/pull/2237) を同じ二進有理数の入力18条件で、署名済みmainと候補の実ライブラリを比較。14条件は両方合格、オフセットした接円4条件は両方とも同じ余分な点（位置誤差 約0.00038 mm）。保存された864制御値も同じ。今回の4件は候補で生じた回帰ではなく既存不具合。必須CIの状態は不変なので統合しない。
- 連続トリムは別の試験枝で、閉じた輪郭の補間だけを見直す候補。実Truckを使った局所4件、解析用リング4個で節点・通過点を保持しXY投影の交差を解消。面の所属判定と2回目のトリムは別問題として残っており、実カーネルの長い回帰・統合は未実施。

### 2026-12-14 02:36 JST｜フィレットのSVG、誤削除防止、接点の診断
- [レイヤーと棚 `e6621faa`](https://github.com/07egta/NODES/commit/e6621faaed9a20c293160b49443aac9af5e46a22)。CADレイヤー管理をスクロールできるようにし、画面外の操作がフォーカスされたときに表示だけ行い、押し続けても置き換えない。「選択面／オフセット」のように末尾語を割らない。Linux実アプリ54件合格、Windows未確認。
- [操作性のデザイン枝 `5619d87f`](https://github.com/07egta/NODES/commit/5619d87fdaa346746f2cbd55786c53eb63567055)。G2フィレットと弦長フィレットは曲率の目印と両端を示す弦で分けた。F1で検索結果が0件なら別の言葉を案内。3Dビューの右クリックメニューをEscで閉じた同じフレーム、または画面の変更で対象ボタンがポインターから外れた後には削除等を実行しない。限定試験で誤った操作指示84→0、実アプリの関連65件合格。実ファイルを削除する検証はしていない。mainとWindowsは未確認。
- [#2237](https://github.com/07egta/NODES/pull/2237) の実ライブラリを局所計測。4件の余分な点は継ぎ目の外向き判定つきでも、残差 2.895〜2.927×10⁻¹¹ mm が従来の継ぎ目判定線 10⁻¹⁰ mm 未満のため採用されると確認。候補の一部を拒否する試作では、別の候補が同じ場所に残り、4件とも未解消。開閉曲線と角の36対照、間隔0.000336 mmの真の2交点は維持した。重複距離は広げず、残る候補を切り分ける。公開PRと必須CIは未変更。
- 曲面の閉輪郭だけの局所候補は、反復トリムで1回目8/8、2回目6/8（非線形UVの既知2件は依然拒否）、3,586の異なるスパンで節点と通過点を保持。すでに単純だったケースにも変更が1件あるので、実際に逆行する条件へ狭めてから再検証する。

### 2026-12-14 02:48 JST｜フィレットの見分け、計測のクリック、精度候補の保留
- [デザイン枝 `fa7e715f`](https://github.com/07egta/NODES/commit/fa7e715f880198a0b3e3314f2d9674643652fd05)。1本の稜線の端で半径を変える「可変フィレット」と、稜線ごとに半径を指定する「稜線別フィレット」を別のSVGにした。狭い棚の「フィレット」を単語途中で割らない。3D計測ではマウスを離した瞬間の位置と修飾キーを使い、その直後にポインターが別のスナップ点を通っても測定値がずれない。マウス／トラックパッドの実際の設定に案内も合わせた。Linux実アプリ52件合格。mainとWindows実機は未確認。
- 曲線交差の候補は、接円の新規18条件と対照36条件、既存7スイートの22テスト（1件除外）には合格した。一方、より広い追加試験では浅い角度の重み付き曲線の真の交点を落とすケースを確認した。前の試作は直交する交点も消したため、どちらも採用しない。接点に近いことだけで候補を捨てず、隣接区間で実際の交点が検証できる判定に絞る。公開PR・main・CI未変更。
- 3DMの入れ子通知は、親ノードと部品内番号を混同しない表示・絞り込みを試作し、同じ通知文字列を二重に保持しない差分を検証した。96の親ノード・96世代の軽量試験ではキャッシュに上限があること、古い通知が戻らないことを確認。全体ビルドでの統合確認と公開は未実施。

### 2026-12-14 02:58 JST｜3DMの部分読み込み通知と面取りUI
- [3DM改善枝 `d790918e`](https://github.com/07egta/NODES/commit/d790918ed2340b985e162822957809fe43aff5c5)。読み込めたB-repは保持し、省略件数を診断で通知する。直接読み込んだノードだけでなく、同じ部品を複数配置した場合も親ノードごとに表示する。ファイルパスや生の警告は診断へ渡さない。既存の評価APIと出力・枝順を維持。同名ファイルの差し替え、入れ子の配置、Graft→Flatten、209回目の中止確認で25データ出力があっても通知を出さないことを実ライブラリ3件で確認。Linux実Appの実ワーカー・診断・関連回帰40件合格・2件除外。mainとWindowsは未統合・未確認。
- [デザイン枝 `fb196990`](https://github.com/07egta/NODES/commit/fb196990451269974f2f5a4ccc59d0b0ff02536c)。角度指定面取りは角度弧、二距離面取りは2本の寸法線で区別し、狭い棚でも「面取り」を途中で割らない。CADの「全体表示」は、非表示のノード画面のズーム・位置を変更しない。Tabの「>」検索ではショートカット一覧の実際の表示名も受け付ける。Linux実App97件合格・2件除外。
- 曲線交差の出力を変えない診断案は、既存の点数・順序・座標ビットを維持した局所比較64件で確認。継ぎ目ヒントは本当に交差する点にも出るため、根の証明や自動削除には使わない。閉輪郭の区間付き補間判定も局所6件合格だが、ごく小さな不確かな逆行は残し、面の所属判定・全体カーネルは未統合。

### 2026-12-17 09:50 JST｜3MFの再読込上限と統合の確認

- [Draft #2281](https://github.com/07egta/NODES/pull/2281) `5646487b19bf88e2c7f181e4409fbddcb75d2abc`。通常4,096部品・色付き4,095部品の3MFを出力して再読込し、頂点・三角形数が一致。1部品超過は書き込み前に分割を案内。変更3ファイルのblobを照合し、Linux実アプリ統合26件が合格。別の検証枝では超過時に既存のファイルを保持し、一時ファイルも残さない回帰テストが合格。後者のテストは公開PRに未追加。
- [Draft #2280](https://github.com/07egta/NODES/pull/2280) `ffb03a60f3258597ef63eed2abcede223264ce5a`。LF・CRLF・タブ等を含む文字列でも値のプレビューを1行にする。元の値・文字数は維持。抽出Rust回帰1件と境界の独立検証2件合格。GUI実機未確認。
- main `f93ed85618167e61418785838eb4047b034923ec` と両Draftの正式Checkは共通のLinux Clippyエラーで停止。修正済みの [#2231](https://github.com/07egta/NODES/pull/2231) はリリースビルドが時間切れ。別条件の [#2278](https://github.com/07egta/NODES/pull/2278) ではLinuxビルド・テスト・配布物確認後のキャッシュ保存で中断。Windowsはすべて未実行。次は必須条件を変更せず、#2231の正式な両OS検証を通せる経路を確定する。マージなし。

### 2026-12-17 10:20 JST｜BOM付きSTEPのCLI往復

- [Draft #2282](https://github.com/07egta/NODES/pull/2282) `063206ec8f508a429e8c156e7bf298486aafaf50`。同じSTEPでも先頭にUTF-8 BOMが付くと旧Linux CLIでは拒否。先頭1個を許容し、文字列の内容・上限は維持。新しいCLIで日本語名を読み込み、保存後に入力ファイルを外して再出力し、BOMなしのSTEPをB-repとして再読込。二重BOMは書き込み前に拒否。Linuxのカーネル94件（3件除外）とCLI統合1件合格。テスト対象2ファイルのblobを公開コミットと照合。Windows必須CIは未確認、main未統合。
- 同じ既存Linuxカーネル実行ファイルで曲面B-repテスト4件を各3回再実行し全12件合格。段付きソリッドと接する円穴の切削では、閉じた1シェルと理論体積を照合。計測には準備・検証も含まれるため単独のBoolean速度とはしない。直交円柱の和・積は8秒の試行内に完了せず、成否を断定せず計測候補として残す。

### 2026-12-17 10:50 JST｜複数出力の再読込とCAD入力

- main `f93ed85618167e61418785838eb4047b034923ec` を基準に、ネイティブv3保存の試作でList Itemの出力ID・接続順・v2への戻しを確認。より広いLinuxテスト17件合格。実ファイルを閉じて開き直し、テスト用の入力を接続した評価系で、追加出力が範囲外でも主出力を返し、主出力だけの再要求でキャッシュを再利用した。通常エディタへの接続、実際の配線からの評価、配布は未実装。試験枝に保持。
- LinuxのCAD UIテスト20件合格。全角の数値・単位入力、IME変換中のEsc、CADモードでの形状選択表示と操作案内を確認。Windows実画面は未確認。円弧の継ぎ目付近で最近点が始点へ飛ぶ修正は別試験枝で幾何テスト361件合格・5件除外。
- [STEP #2282](https://github.com/07egta/NODES/pull/2282) の [必須Check](https://github.com/07egta/NODES/actions/runs/49949838127) もmain由来のLinux Clippyエラーで停止し、Windows未実行。マージなし。次は複数出力の容量超過を全体エラーとして扱い、個別ポートのキャッシュへ残さない検証を行う。

### 2026-12-17 11:30 JST｜実配線のList Itemと16ビットPLY

- 基準 `f93ed85618167e61418785838eb4047b034923ec` の試験枝で、実際に保存した「数値ノード → List Item」の配線を使い、作品を閉じて開いた後に再計算。主出力は正しく、範囲外の追加出力だけがエラーになり、同じ主出力はキャッシュから再利用された。Linuxのファイル・評価テスト9件合格。数値のみの独立した実験用経路であり、通常エディタ・任意のノード構成には未対応。型付きの容量超過と再要求の対照17件も別のLinux試験枝で合格。
- 16ビット面インデックスのPLYを読み込めるよう修正。65,536頂点・130,050三角形の外部生成ファイルを読み込み、書き出し後に再読込し、全頂点の数値ビットと面の順序が一致。Linuxの対象9件合格。[#2204](https://github.com/07egta/NODES/pull/2204) は同ファイルに変更を持つが、その時点の該当blobはmainと同じ。重複を避け、他のPLY変更と調整するまで試験枝に保持。Windows未確認。
- 必須Checkの状況は変わらず、マージなし。次は不正な出力宣言を実験用評価経路の入口で拒否する試験と、細長い面・潰れた面が混在するBVHの最近距離を全幾何テストで確認する。

### 2026-12-17 12:00 JST｜読み取り専用List Item CLIとBooleanの基準

- `f93ed85618167e61418785838eb4047b034923ec` を基準に、試験枝の読み取り専用コマンドで日本語名の保存作品を開いてList Itemを計算。追加出力だけが範囲外のときも主出力は結果に残り、元の作品と同じ場所に別ファイルを作らないことを確認。Linuxのファイル・CLIテスト12件合格。対象は限定した数値ノードとList Itemだけで、通常エディタ・Windows・mainは未反映。
- 同じmainのLinux開発ビルドで、1スレッド・毎回作り直しのBooleanを基準計測。直方体の和・差・積は閉じた形状で理論体積1,500/500/500 mm³と一致（各1回）。直交円柱の和・差・積は各8秒の枠で結果なし。計測は形状生成や検証も含むため、演算だけの時間や不具合の原因は未確定。次は積だけを再現し、形状生成／Boolean／閉形状確認／体積計算を別に記録する。必須CIとマージ状況は変わらず。

### 2026-12-17 12:20 JST｜List Itemの別ファイル保存とBooleanの遅延区間

- `f93ed85618167e61418785838eb4047b034923ec` を基準に、`port-list-offset-copy` をLinuxの実コマンドで検証。日本語名の入力作品から新規コピーを保存・再読込し、主出力と追加出力を確認。元作品・既存の保存先を上書きせず、余分なファイルも残らない。ファイル・CLIテスト13件合格。試験実装で、通常エディタ・Windows・mainへの反映は未実施。
- 直交する円柱の積は形状準備を約4.6 msで終え、Boolean処理に入った後、8秒の計測上限まで戻らなかった。直方体の積は閉形状で理論体積500 mm³に一致。打ち切りでも診断を回収する計測ツールをLinuxで検証し、次は内部工程を分けて測る。速度改善・形状不良の判定はまだ行わない。必須CIとマージに変化なし。

### 2026-12-17 12:40 JST｜読み取り専用の接続確認と円柱Booleanの基準

- Linuxの保存・接続テスト14件が合格。日本語名のv3作品を開き直し、List Itemの表示順（-1、i、+1）と複数接続の実際の順序を区別して取得できること、元ファイルが変わらないことを確認。別画面はビルド検証中で、通常エディタとWindowsは未確認。
- 同一Linux開発用バイナリで計測枠を40秒に広げると、直交円柱の積は閉じた8面で143.9803 mm³（理論144 mm³）。Booleanは20.208秒、その後の検算は別に9.375秒。交差計算57回の合計は11.821秒。試行順を変える検証は隔離し、体積だけでなく面・辺・頂点数と形状の由来も比較する。高速化の確証やmainへの反映はまだない。必須CI・マージは変化なし。

### 2026-12-17 13:00 JST｜円柱Booleanの分割順変更は不採用

- 同じLinux開発用バイナリ・1スレッドで各2組を交互計測。直交円柱の元の入力順は中央値16.366→5.847秒、閉形状・8面・体積・面と辺の由来が一致。順序を逆にすると従来6面／試作8面で、体積・由来・診断も変化。形状差を伴うため採用せず、通常の処理順と許容差を変更しない。箱の対照は構造一致だが、速度差の根拠にはしない。Windowsや製品全体の速度改善ではない。
- 次は交差候補の並び順を保ちつつ、端点2個ごとの小さな割り当てを固定長配列で除けるかを検証。独立した合成端点の比較で6万5,536出力のビットと順序が一致したが、実際のBoolean全体はまだ未測定。必須CI・mainのマージは変化なし。

### 2026-12-17 14:00 JST｜複数出力の確認画面と曲線計測

- 狭い540×360の確認画面で List Item から接続先を選び直し、安定した端子ID・接続順と元作品の非変更をLinuxのヘッドレステストで検証。実際のegui描画データからレビュー画像を生成。Windows実機、既定エディタ統合は未確認。
- 円弧の近似の桁落ち回帰は [Draft #2283](https://github.com/07egta/NODES/pull/2283)。Linuxの幾何363件合格、整形修正後の必須Checkは整形を通過し、mainと同じClippyエラーで停止。Windowsは未実行。
- Booleanの小さな配列変更は、4ケースで形状・体積・履歴を一致させたが、計測で高速化が得られず不採用。続く基準計測では、円柱の交差で曲線抽出・連結・フィットを測った合計約8.31秒のうち8.17秒がフィット。全体約17.27秒の一部であり、製品の改善値ではない。

### 2026-12-17 14:30 JST｜平行移動した円弧とSTEP読み込み失敗時の保存先

- [#2283](https://github.com/07egta/NODES/pull/2283) の整形済み候補を土台に、別作業で浅い円弧を局所座標で計算。修正前に半径1 mmが1.0000007020801795 mmになり、修正後は端点保持を含むLinux幾何365件合格。直線と円弧の混在について公開APIの追加検証を行うため、この変更は#2283やmainに入れていない。
- [#2282](https://github.com/07egta/NODES/pull/2282) と同じSTEP実装に追加テストを載せ、Linuxの実CLIが先頭BOMを2つ持つSTEPを拒否することを確認。上書き許可があっても既存プロジェクトと入力STEPは1バイトも変わらない。追加テストはローカルのみ。保存処理の途中障害やWindowsの保証ではない。
- 必須CI・マージ状況は変化なし。次は交差カーブ投影をBoolean処理の境界で分け、通常探索と代替探索を別に計測する。

### 2026-12-17 15:30 JST｜NURBS探索の重複計算を減らした試作

- 初期値なしの探索だけ、1回の格子走査内でU・Vの基底関数を各軸で再利用。走査順・距離の比較・同点時に先を選ぶ規則、初期値付き探索と反復処理はそのまま。保存や全体キャッシュを増やさない試作。
- Linuxの同一開発用設定、1スレッド、毎回新規の形状、交互に各2回。円柱の交差中央値17.597→6.714秒、逆順6.214→1.810秒。箱の重なりと非接触を含む4ケースで、計測値を除く結果（閉形状、体積、面・辺・頂点数、面と辺の履歴、診断）が一致。箱やWindows、アプリ全体の高速化を示すものではない。
- 基底の点評価・選択初期点をビット単位で確認する独立プローブと、未使用形状での検証が残る。コードは試験段階、main・必須CIの変更なし。

### 2026-12-17 16:04 JST｜曲面高速化の採用判定とPLY読み込み

- 15:30の試作は既存のジェネリックな呼び出し側をコンパイルできなくするため不採用。APIを変えない別案は、以前のジェネリック呼び出し、格子と初期点のビット一致、入れ子・途中中断後の復元をLinuxで検証。基準 `f93ed85618167e61418785838eb4047b034923ec` に対し、円柱・球・箱など8ケース（交互に各2組）の形状・体積・面と辺の履歴・診断が一致した。
- 別案の円柱交差は中央値16.811→15.929秒、逆順5.396→5.101秒。ただし探索範囲を指定したNURBSの対照は同じLinuxビルド設定の6組全てで遅く、中央値146.811→179.413ms（514問、各出力ビット一致）。通常の面評価も中央値16.115→17.610ms（131,072点）。副作用があるため、この別案も公開・採用しない。Windowsやアプリ全体の速度は未確認。
- 旧式CR改行のバイナリPLYと16ビット面番号を組み合わせ、先頭座標、診断、元ファイルを保持することをLinuxの結合テスト21件すべてで確認。[#2204](https://github.com/07egta/NODES/pull/2204) とファイル範囲が重なるため競合PRは作らず、main未反映。
- 次はブーリアンの空結果で、積の「体積のある重なり」と差の「入力順・BがAを覆っていないか」を日本語で案内する修正を、閉じた立体を使うLinuxテストで検証する。必須CI、mainへのマージは変化なし。

### 2026-12-17 16:22 JST｜ブーリアン結果の日本語案内と円弧の縮尺検証

- 比較基準 `f93ed85618167e61418785838eb4047b034923ec`。差でBがAを覆うと空になる場合は被覆と入力順を、積は体積のある共通部分を案内する。選択ノードの右ペインで2文目が落ちて一般案内になる不具合も修正。Data Treeの枝付きメッセージでも同じ案内を表示し、他のエラーの扱いは維持する。
- Linuxのアプリライブラリで重複を除き7テスト合格（実立体2件・エラー文5件）。ベースの案内抽出テストは失敗を再現。実際のeguiと同梱日本語フォントを使った狭幅240ポイントの部品テストで差3行、積2行、いずれも右端にはみ出さない。Windows実機・アプリ全画面は未確認。この差分はローカル保存で未反映。
- 別作業の円弧近似はLinuxの幾何ライブラリ367合格、0失敗、5手動計測などを除外。実際の直線・円弧の切り替えを、3縮尺×平行移動×曲線方向の12ケースで確認。直線側の端点を保持し、既存の絶対半径上限に従うことの検証であり、任意の縮尺や曲線全体の連続性を証明していない。[#2283](https://github.com/07egta/NODES/pull/2283) より後の別差分は依存解消まで保留。
- 必須CIとmainへのマージは変化なし。次は既存の一般APIを変更せず、同じ曲面上の複数照会で初期格子を明示的に再利用できるか、実装経路には入れず別のプローブで確認する。

### 2026-12-17 16:48 JST｜複数出力ビューの矢印キーと曲面探索の追加検証

- 読み取り専用の複数出力ビューで、左の行をクリックした後に下矢印を押しても選択できない問題をLinuxで再現。クリックで該当行にフォーカスを合わせ、上下で選択・スクロールを更新。42ノードのテストで画面外まで順方向・逆方向の移動、末尾で折り返さない、Escでフォーカス解除、マウスでの再選択、元の作品ファイル非変更を確認。Linuxのアプリ内テスト2件合格。既定エディタやWindowsは未確認。[#2205](https://github.com/07egta/NODES/pull/2205) との調整までローカルに保持。
- NURBS実装を変更しない独立プローブでは、2種の曲面で各257件の最近点探索がすべて収束し、格子初期点・探索結果がビット一致。外側の探索に初期値を新規に渡すと、未指定時には起きない代替計算に入ることをカウンターで確認。Boolean本体には未統合であり、製品の速度改善ではない。
- CAD座標が狭い表示で見切れる問題も実際のegui描画部品で再現。座標を別の全幅行に置く案は220/240/460ポイントで元の桁を表示でき、実アプリのテストを実行中。main・必須CIは変化なし。

### 2026-12-17 17:04 JST｜CAD精密座標と混在単位STEPの往復

- CADプロパティで長い日本語の属性名があると座標欄が見えなくなる表示をegui描画部品で再現。座標を別の全幅行に移し、属性欄は別に折り返す。Linuxのアプリ内テスト9件合格。短い属性名・長い属性名の双方で220/240/460ポイントの座標全桁が見え、作品と選択状態を変更しない。実際のメニューをマウスで開く追加のヘッドレスUIテストも320/540ポイントで合格。OSのスクリーンショットやWindows実機の結果ではない。
- 未変更の基準 `f93ed85618167e61418785838eb4047b034923ec` で、cm定義の箱とインチ定義の円柱を一つのSTEPに出力し、逆順でも再読込時の両方の閉じたソリッド、寸法・体積、長さ単位と不確かさのmm参照が一致した。Linuxの結合テスト1件合格。元単位のメタデータ保持や他社CADでの互換性ではなく、寸法を保つ往復の確認。
- 初期点探索の独立テストでは、2点に同じ最短距離がある曲面で先に走査した点を選び、照会点を左右へ微小に動かすと従来版と同じ点を選ぶ。Boolean内への組み込みなし。すべて検証またはローカル候補で、main・必須CIの状態は変化なし。

### 2026-12-17 17:13 JST｜CAD座標表示のDraft

- [Draft #2284](https://github.com/07egta/NODES/pull/2284)（head `54cc182b40e12827629ea36a7adaf928e89bc7b4`）。同じ実メニュー操作テストを基準に載せると完全な座標テキストがなく失敗。修正後は320/540ポイントで合格。その他のプロパティ9件を含めLinuxで10件合格。他のPRと変更ファイルが重なっていないことを確認し、表示欠落の修正だけを1コミットでDraftに保存。
- 対象HEADの必須Check [50007763553](https://github.com/07egta/NODES/actions/runs/50007763553) は開始を確認。Linux実機のウィンドウ撮影やWindowsでの動作確認、mainへの統合は未完了。

### 2026-12-17 17:22 JST｜必須チェックとBoolean中止・再試行

- [#2284](https://github.com/07egta/NODES/pull/2284) の必須Checkは整形合格後、現在のmainにもある `src/bin/nodes_ai_files/mod.rs:78` のClippy `needless_bool` でLinuxが停止。Windowsは未実行。Draftのまま、mainへの反映なし。
- Linuxで交差する円柱の数値計算試行が選ばれた時点に中止を通知し、正常結果を返さないことを確認。その後、同じ立体の再試行が新規実行と体積のビット、面・辺・頂点・殻の件数、面と辺の履歴、診断まで一致。手動実行する独立テスト1件合格、プロダクションの中止判定は変更せず。カーネル内部の途中動作や中止の応答時間を検証したものではない。
- 曲面探索の別実験では放物線の帯で解析解に対する誤差を測定。従来探索と格子を準備した試作のUVはビット一致し、解析解のU=0.375との差は約3.1×10⁻⁹。この結果は一つの曲面の直接探索で、Boolean本体の変更ではない。

### 2026-12-17 17:35 JST｜交差円柱の両曲面投影と複数出力のJSON往復

- 実装済みの両曲面投影の最初の2検索だけを、明示的に再利用する曲面格子に置き換えた隔離実験。円柱2本を使い、非有限値は検索前に拒否・最初の失敗では2番目を呼ばず、24ケースで両入力順の3D点とUVをビット一致させた。別の96点を各6組交互に測り、既存版107.714→実験9.388 ms（格子2枚の作成約0.956 msは別）。毎組の全座標・UVが一致。投影だけの開発用Linux実験で、Boolean全体の高速化・Windows実機・実装統合ではない。
- List Itemの成功した配線先の出力を個別にJSONへ変換し、疎な枝の順、空枝、負のゼロの符号、各レーンの値を保存・再読込して照合。Linuxの結合10件合格。v3の試験グラフと既存JSON処理を組み合わせたQAで、通常GUIやCLIへの新機能ではない。
- cm箱とinch円柱のSTEPで、出力順2通りとも `10⁻⁶ mm` の長さ不確かさ宣言を確認（Linux結合1件合格）。STEPの宣言値であって実物や再読込形状の絶対精度を保証するものではない。必須CIとmainの統合は変化なし。

### 2026-12-17 17:44 JST｜交差曲線の開閉・不成立と仮想DPI

- 交差円柱と放物線の帯×平面について、開いた曲線・閉じた曲線を組み立てる局所実験。実際の既存ライブラリが出す折れ線と50点すべてがビット一致し、同じ組み立て処理で各曲面のUV列も一致。閉曲線は先頭の投影結果を末尾に再利用。つぶれた線分は投影前、交差しない平行面は最初の投影段階で従来どおり拒否。実験はアプリやBoolean全体にはまだ未統合。
- [#2284](https://github.com/07egta/NODES/pull/2284) 相当の別のLinuxヘッドレス試験で、仮想125%（400×750 px）と150%（540×750 px）を設定して実際のメニューを開き、座標の全桁と横の描画範囲を確認。作品・選択は変更なし。Windows実機やメニュー全体の縦方向は未検証。
- 円弧・直線の近似は、端点が同じ場合と正の切り分け点がない後ろ向きの接線を拒否し、通常の直線は端点をそのまま返すことを含めLinuxで12件合格。関連差分はまだローカル。必須CI・mainへの統合は変化なし。

### 2026-12-17 18:09 JST｜メニュー縦スクロールとV3の保存・復元

- 400×320ポイントの短い表示で、オブジェクトが多いとCADメニュー末尾の一覧にたどり着けないことをLinuxヘッドレスの実メニューで再現。親メニューに高さ制限と縦スクロールを設けると、末尾の項目までスクロールしてクリックし、実際の検索欄を表示できた。従来の座標全桁テストも合格、作品と選択は非変更。ローカルのみ、[#2284](https://github.com/07egta/NODES/pull/2284) とmainは変更なし。
- 符号付き出力を増やし、V3の元ファイルを上書き保存して再読込するテストがLinuxで合格。既存の出力を、配線がなくても削除しないという契約を維持し、拒否時は元作品が変わらない。保存後は既存出力と新しい出力が同じ値で評価でき、旧版バックアップは保存前とバイト単位で一致。通常GUIやWindowsでの実機確認ではない。
- 円柱の交差曲線の局所試作で2〜32点の処理を準備込みで比較し、既存処理と座標・UVを一致させた。遅延準備案は不正・交差なしの早期終了で格子を作らなかった。別の実験ブランチでBoolean本体の比較を準備中であり、既定の製品に入れていない。

### 2026-12-17 18:17 JST｜交差円柱のBoolean全体を比較

- `f93ed85618167e61418785838eb4047b034923ec` を基準に、初期探索の格子を再利用するコードを交差演算に限って選べるローカル試作に組み込んだ。最初の投影に成功した対象曲面の組だけ格子を準備する。既定経路、交線の順序、二次探索の初期値、履歴の組み立ては維持した。
- Linuxで同じ試作バイナリの無効・有効を比較（1スレッド、入力は毎回新規、各2組）。交差円柱17.590→9.612秒、入力逆順5.649→4.660秒。従来バイナリも含め、円柱・球・箱・複合体など8ケースすべてで計測以外の結果（閉形状と面・辺・頂点・殻の構成、体積、履歴、診断）が一致。別の非計測トレースでは円柱2ケースのみ再利用に入り、残り6ケースは経路を変更しない対照。どの形状でも速くなるという計測ではない。
- 中止が格子の準備中に来た場合と、異なる交差角度での確認が残る。実験フラグ付きのローカル版のみで、main・必須CI・Windowsへの変更なし。

### 2026-12-17 18:23 JST｜格子の準備中に交差演算を停止

- ローカル試作に限り、初期探索に使う格子の準備中に1行ごとに中止を確認するよう変更。実際の円柱交差で最初の行を作った時点で別スレッドから中止し、部分結果を返さず `boolean cancelled` となった。再試行と新規実行の閉形状・構成・体積のビット列・履歴・診断が一致（Linux、専用テスト1件合格）。
- 2面目の最終行や再利用中の停止、およびWindows実機と停止までの時間は未検証。60°交差の別入力と、今回の中止確認を加えたバイナリでの速度を計測中。試作を既定に変更しておらず、必須CIとmainは変更なし。

### 2026-12-17 18:33 JST｜60°の曲面交差が近似に落ちる条件

- 半径3 mm、軸のなす角60°の円柱2本を、格子準備中の中止確認を加えた同じLinuxバイナリで比較（1スレッド・入力を毎回新規作成・各入力順で2組）。格子の再利用は非計測トレースで82回・逆順54回。各入力順内では高速化の有無で履歴、診断、体積、構成など計測以外がすべて一致した。
- どちらの入力順も既存経路が入力を微小変位する近似に落ちる。測定体積は166.27134097493263 / 166.27090085389946 mm³（理論値166.27687752661222）。閉形状と履歴が妥当でも、厳密経路の性能計測には採用しない。精度の調査用として、円柱の幾何を変えずにシーム位置だけ動かす比較を準備。製品既定、Windows、main、必須CIは変更なし。

### 2026-12-17 18:59 JST｜3MFの部品境界と、交差演算の中止箇所を追加検証

- Linuxで3MF往復テスト2件合格。入れ子から取り出した3メッシュを明示的に分けて書き出し、3個のビルド項目となり、再読込で座標・面インデックス・向きが一致。面で接する2立方体も16頂点・24三角形、部品間の共有インデックスなし、符号付き体積は各+1,000 mm³。元の入れ子構造・色・外部スライサーでの扱いは未検証。
- 円柱交差のローカル試作で中止テスト3件合格（初回格子の最初の行、2面目の最終行、格子の再利用直前）。いずれも部分形状を返さず、再試行時の形状・体積・履歴・診断が新規実行と一致。停止までの時間やWindows実機は未計測。
- 前版の安全試作を使った90°再計測は、同じLinuxバイナリの無効・有効で17.46→9.56秒（全非時間項目一致、各2組）。今回さらに中止箇所を増やした版は未計測。main・CI設定は変更なし。

### 2026-12-17 19:07 JST｜3MF読み込みの範囲を日本語で明記

- 3MFを選んだメッシュ読み込みノードの詳細欄に「3MFは形状のみ読み込みます。色・材質・印刷設定は引き継ぎません。」を表示する候補を実装。拡張子の大文字・小文字は問わず、ファイル内容から色の有無を判定したり、他形式に同じ警告を出したりしない。
- Linuxネイティブのアプリテスト5件合格。表示条件、既存の日本語ファイル名、欠損ファイルと選択取消の扱いを確認。Windowsでの描画・実機での取り込みは未確認。ローカルのみ、必須CIとmainは変更なし。

### 2026-12-17 19:36 JST｜外部差し替え後のV3作品を保護

- 複数出力を持つV3試験版で、開いた作品を別の有効なV3で外部差し替えしてから保存を試す回帰テストを追加。上書きを拒否し、新版のバイト列・未保存の編集を維持し、不要なバックアップも作らなかった。再読込後は新版の出力・上流依存値が計算でき、消えたポートは受付拒否（Linux 1件合格）。照合と書き込みの間の同時更新やWindowsは対象外。試験版のみでmain・CI設定は変更なし。

### 2026-12-17 19:42 JST｜短いCADメニューで属性欄と親メニューをスクロール

- Linuxヘッドレスの実メニュー（400×410ポイント、1オブジェクト、保存属性16件）で、カーソルを動かさずホイールを回すと、先に属性欄が動き、末尾に達した後で親メニューが動くことを確認。「オブジェクト」をクリックして一覧を開け、作品と選択は変更されなかった。関連7件合格。
- 最初のテストでは属性欄を表示する準備段階で止まったため、無関係な一覧を取り除いて再検証した。縦スクロールは引き続きローカル版。横幅修正の[#2284](https://github.com/07egta/NODES/pull/2284)、main、必須CIに変更なし。Windows実機は未確認。

### 2026-12-17 19:54 JST｜中止チェック追加後のBoolean試作を再計測

- 最終の中止チェックを入れた単一Linuxバイナリで、無効／有効を入力順を交互にして各2組比較。8ケースすべてで体積、形状構成、履歴、診断など非時間項目は一致。別のトレースで直交円柱は250回、入力逆順は30回、残り6件は0回の格子再利用だった。
- 直交円柱17.87→11.64秒、逆順5.62→5.12秒（カーネル中央値、各2組、ばらつきあり）。格子が動作しなかった対照には速度主張をしない。旧Boolean経路の比較であり、別API、Windows、製品既定での結果を保証しない。mainと必須CIは変更なし。

### 2026-12-17 20:02 JST｜3MFの読み込みパネルで案内の描画を確認

- Linuxヘッドレスで、実際の読み込みパネルに色付き／色なしの3MFを選んで案内を描画。双方の読み込み後の形状は同じで、STL・見つからない3MF・未選択では案内が出ない。作品と保存データは変更なし（専用テスト1件合格）。フォント全体のクリップやWindowsの見え方は未確認。既定製品・mainは変更なし。

### 2026-12-17 20:12 JST｜60°円柱の近似に至る箇所を切り分け

- Linuxの診断専用ビルドで、半径3 mm同士の60°交差は両入力順とも、最初の未変位の試行で下位ライブラリが形状を返さなかった。後段の履歴付けや体積チェックが初回を拒否したのではない。最終結果はいずれも片方を微小変位させた近似だった。
- 半径3／2 mmでは、両順とも最初の未変位の試行で閉形状を返し、履歴検証も成功。測定体積81.898055／81.897811 mm³に対し、独立に求めた理論値81.909964 mm³。径を変えると許容差も変わるため、同径側の失敗原因は未確定。診断は計測用ではなく、製品・main・Windowsへの反映なし。

### 2026-12-17 20:32 JST｜サイズが同じV3の外部差し替えを検証

- 同じバイト長で内容が異なる有効なV3に差し替えて、古い編集画面からの保存が拒否されることを確認した。外部ファイルと未保存の編集を保持し、新版を再読込できた。専用の空のビルド先から再構築したLinux試験版で対象1件合格。更新日時を合わせた場合や書き込み直前に発生する競合は未検証。製品コード、main、必須CIは変更なし。

### 2026-12-17 20:42 JST｜V3回帰テスト一式と、60°円柱の継ぎ目位置の比較

- 専用LinuxビルドのV3テスト16件すべて合格。外部差し替えからの上書き防止に加え、符号付きの複数出力と配線順、旧形式の移行、CLIの元データ非破壊を確認。複数出力の試験版であり、製品既定への反映ではない。
- 同径3 mmの60°円柱を、理論上の形状が変わらないようそれぞれ自身の軸まわりに回した。両入力順で初回の未変位試行が成功し、閉形状と履歴を確認。回す前は同じ診断用バイナリで両順とも近似処理が必要だった。ただし、回転で継ぎ目と数値表現、実際に選ばれる許容差が変わるため、継ぎ目単独の原因とは断定しない。診断のみで速度測定・Windows検証・main統合なし。

### 2026-12-17 20:57 JST｜NODESが書き出した3MFを別ライブラリで読取

- 面で接する10 mm立方体2個のNODES実出力（SHA-256 `60cf3937ec44c71550ea446c7e0f24fe28215aee354737b49b070240a023c3ee`）を、NODESとlib3mfの厳格モードで別々に読んだ。lib3mfは警告0件、単位mm、別々の部品ID、各8頂点・12面・符号付き体積+1,000 mm³、両方の面の向きと多様体判定を確認。接触面の4座標が両方の部品に残っている。
- 通常のフラットな形状ファイルとしての読取検証。スライサーでの配置固定、フィラメント割り当て、Windows、プリンター実機では未検証。製品コード、main、必須CIは変更なし。

### 2026-12-17 21:02 JST｜片側だけ回した60°円柱を比較

- 同径の60°交差で片方の円柱だけを自身の軸まわりに回した。X軸側のみ・斜め側のみをそれぞれ両入力順で試し、4ケースとも初回の未変位試行で閉形状と有効な履歴を得た。X軸側だけを回した2ケースの初回許容差は、失敗する元ケースと同じ約0.03358538 mm。少なくともこの組では許容差の差だけでは説明できない。
- 数値表現と継ぎ目を個別に分離したわけではない。診断専用Linux版の結果で、厳密API・速度・Windowsは別検証。mainとCI設定は変更なし。

### 2026-12-17 21:12 JST｜狭い読込パネルで3MF案内の全文を検証

- 色付き・色なし3MFの実ファイルを使い、幅240・460ポイントのLinuxヘッドレスの読込パネルで、案内文が省略されず各文字の描画範囲がクリップ内に収まることを0.5ポイントの丸め許容で確認。STL、存在しないファイル、未選択では表示せず、作品・保存ファイルは不変。専用テスト1件合格、Windowsの描画・製品への反映は未確認。

### 2026-12-17 21:21 JST｜許容差を固定した交差比較と厳密APIの結果

- Linux診断版で、元の60°・同径円柱と片側／両側を軸まわりに回した入力を、許容差約0.03358538 mmと0.00839634 mmの2水準、両入力順で比較。直接の下位処理16件で、元の入力は両水準・両順とも失敗。回した入力は粗い側で6/6、細かい側で5/6の閉じた候補が返った。細かい側の斜め円柱だけを回した順序1件は失敗し、許容差を小さくすれば一律に改善するわけではない。
- 別に実行した厳密APIでは、元の両順は変位に依存する近似を拒否して形状を返さず、X側だけ回した両順と半径3／2 mmの一順は、閉形状・サンプリング検査に合格。厳密解の証明ではなく、回転に伴う継ぎ目と数値表現の影響も分離していない。診断専用、速度・Windows・mainは変更なし。

### 2026-12-17 21:32 JST｜PLY読み込みの案内と複数出力の失敗範囲

- メッシュ読込ボタンの対応形式案内に、読めるのに載っていなかったPLYを追加。日本語名・大文字拡張子のASCII PLYから3頂点・1面を読み込む検証を加え、読込関連のLinuxテスト7件合格。パーサーや色・法線のサポートは変更していない。実ホバー描画は追加検証中。
- V3試験版で同じ副出力IDを持つ別の2ノードを作り、保存・再読込して同時に評価した。片方の副出力が失敗しても、もう片方の副出力と両方の主出力は成功し、正常な出力を再要求しても再計算されなかった。専用Linuxビルドで既存と合わせ17件合格。Windows・mainは未反映。

### 2026-12-17 21:42 JST｜PLY対応形式の案内を実パネルで確認

- main `f93ed85618167e61418785838eb4047b034923ec` を基点とする検証用差分。Linuxの460×320pt実UIで「ファイルを選ぶ」にポインターを置くと、待ち時間後にPLYを含む案内全文が描画されることを追加テスト1件で確認。ホバーのみでは選択画面を開かず、保存内容も変わらない。全文の描画領域・240pt幅・Windowsは未検証。読込関連7件の検証に加えた結果で、mainへの変更・マージなし。次はIGES保存をSTEPと誤表示する経路を検証する。

### 2026-12-17 21:45 JST｜60度で交差する異径円柱の断面ループ

- main `f93ed85618167e61418785838eb4047b034923ec` 基点のLinux診断。半径3 mm・2 mmの円柱を入力順2通りで厳格Booleanに通し、両方で閉じたシェル1個・面6・辺12・頂点8と、有効な形状由来情報を確認。両入力面に由来する8辺はネイティブの頂点IDで二つの閉ループをなす。頂点の座標を丸めて接続したものではない。
- 各辺129点を比較し、円柱面からの半径残差は最大0.000001 mm未満。解析曲線を角度512点でサンプルして出力の折れ線と比較した最大値は0.0018 mm未満（各ループ）。連続領域全体の誤差保証ではない。体積は順に81.8980554513と81.8978107012 mm³、解析参照は81.9099640867 mm³。製品コード・mainを変更せず、Windowsと一般形状への保証はなし。

### 2026-12-17 21:52 JST｜保存形式の通知と旧作品の配線保持

- main `f93ed85618167e61418785838eb4047b034923ec` を基点に、IGESを保存してもSTEPと表示される通知を修正。書き出しと通知で拡張子の判定を共有し、日本語ファイル名の大文字 `.IGS`・`.STP` に実際の箱を書き、各形式で閉じた1物体・体積・正しい通知とバイト数・グラフの不変を検証した。最小ウィンドウを最大拡大した寸法相当で、長い日本語ファイル名でも作品プロパティの「適用」を押せることを別途確認。Linuxテスト1件ずつ合格。OSのファイル選択やWindowsは未確認。
- 複数出力の試験版で既存V2ファイル2種に符号付き出力を加え、V3保存・再読込後に追加ノードだけを消してV2に戻した。元の配線順、JavaScriptの安全整数を超える既存ID、負のゼロ、V2読込時の元の対応範囲を保持。原本は変更せず、次のID番号だけが意図どおり前進。専用Linuxビルドで関連18件合格。製品・mainへの反映はまだ。

### 2026-12-17 21:55 JST｜曲面ブーリアンから作品再読込、STEP再書き出しへ

- main `f93ed85618167e61418785838eb4047b034923ec` 基点のLinuxで、60度で交差する半径3/2 mmの円柱の積を通常の製品経路で計算。STEP出力後に実作品を保存・再読込し、読込ノードで評価して書出ノードから再出力・再読込した。元のSTEPは不変、各段階で閉じた1シェル・6面・12辺・8頂点。公開エッジの折れ線と解析曲線各512点との片方向距離は最大0.00304 mm未満。連続的な距離保証ではない。
- 実ファイル2個は独立OCCT 7.8.1.1でも有効な1ソリッド。両方約81.908641 mm³（解析値81.909964 mm³）、同じ外形範囲。NODES内の再読込の体積測定は約81.897485 mm³で、測定方法の差をSTEP形状の劣化と断定しない。内部履歴の維持、全形状、Windowsは未確認。製品コード・mainの変更なし。

### 2026-12-17 22:01 JST｜同じSTEP形状の体積精度と計測コスト

- 上記の実STEP 2個を固定し、Linuxの同じ体積処理で細・中のメッシュ許容差だけを変更。理論値との差は基準0.012479、許容差1/2で0.006241、1/4で0.004125 mm³（2ファイルで同じ測定値）。基準は既定処理とビット一致、認証済みの厳密体積経路は不使用。形状を書き替えたりBooleanを再実行した結果ではない。
- 一方の実ファイルで各3回、順番を入れ替えた1スレッドの測定。読み込みを除く中央値は基準0.528秒、1/2で0.680秒、1/4で1.329秒。読み込みも含むプロセスのピーク常駐メモリ中央値は22,628 / 33,028 / 56,508 KiB。全形状の傾向や誤差保証ではなく、既定・製品・Windows・mainは変更なし。

### 2026-12-17 22:17 JST｜通常ファイルでない読込先の案内

- main `f93ed85618167e61418785838eb4047b034923ec` 基点。保存済み読込先が同名フォルダになると、存在チェックに通って警告が出ない問題を修正。Linuxの実パネルで日本語名 `.obj` を通常ファイル→同名フォルダ→通常ファイルに置き換え、選び直し案内と回復、グラフ・データ不変を検証。関連5件合格。権限エラーを「存在しない」と扱わず、読込処理・Windows・mainは変更なし。
- 独立OCCT 7.8.1.1で同じ曲面STEP 2個を読み、3Dエッジと読込後に復元された隣接面上の境界を129点ずつ比較。最大のサンプル残差は両方で約0.000765343 mm。許容差の宣言だけを `1e−6` から `1e−3` mmまで変更した別ファイルでも残差は変わらなかった。読込後の離散比較であって元のネイティブ形状の誤差保証ではない。元ファイルと製品の宣言値は変更なし。

### 2026-12-17 22:22 JST｜V3の読み取り専用案内と曲面の境界比較

- 複数出力の試験版で、有効なV3を通常編集画面の「開く」で選ぶと、読み取り専用ビューの開き方を案内するよう修正。同じ読み込み内容を検証し、壊れたV3は同じ案内にしない。通常V1の動作、未保存編集・履歴・原本を保持。Linuxの関連テスト6件合格。通常編集・ビューの自動起動・Windows・mainへの反映ではない。
- 前のSTEP 2個で、再構成されたUVを使わず3D境界点を基底面に最近点投影。各ファイル528点の投影に成功し、最大距離は同じ約0.000689847 mm。円柱の解析面に対する3D点の残差も同程度だった。読み込み後の結果の一部をUVのパラメータずれだけでは説明できないが、書き出し前の比較なしに発生箇所は断定しない。製品設定とmainは未変更。

### 2026-12-17 22:48 JST｜Booleanの高速化候補を初回だけに限定

- main `f93ed85618167e61418785838eb4047b034923ec` 基点のLinux試験。最初のずらしていない積の計算だけを切り替え、強制失敗の検証で第2の許容差、ずらす試行、細かい許容差の再試行すべてが従来経路へ入ることを確認。
- 実際の直交円柱を両方の入力順で検証。新経路では各順で事前計算を6組使用し、従来経路で0組。閉じた形状、体積のビット値、形状の構成数、結果の由来、診断は各入力順で従来経路と一致。切り替え・実形状のLinuxテスト各1件合格。合計実行時間を速度比較には使わず、独立プロセスで計測する。既定、Windows、mainは変更なし。

### 2026-12-17 22:57 JST｜Boolean初回限定案は既定にしない

- 同一ビルド・Linux・1スレッドで、4例×2方式×3回を新規プロセスで実行し、順番を入れ替えた。24回とも各例の形状構成、体積のビット値、由来、診断は同じ。結果を除いた中央値は、交差円柱 16.269→16.487 秒、逆順 5.281→5.620 秒。箱と非接触の高速対照は変動が大きく速度改善と解釈しない。
- この初回限定案では高速化が見られず、既定への導入は見送る。広い範囲を切り替えた別の試験とは別物で、数値は転用しない。Windows・全形状・旧ビルドとの負荷差は未評価。main・製品コードへの変更なし。

### 2026-12-17 23:02 JST｜STEP生成前の曲線フィットを切り分け

- main `f93ed85618167e61418785838eb4047b034923ec` を基点とするLinuxで、斜め円柱の8交線を元形状とSTEP出力用Bスプラインの双方で各257点評価。端点と隣接面の対応を確認した。円柱の解析面からの最大半径残差は元交線 `0.000000922 mm`、近似直後 `0.000765343 mm`。8辺すべてでサンプル残差が増えたため、この例ではファイルを生成する前の曲線近似が原因の一つと分かった。読取時の処理や体積の誤差への寄与は断定しない。連続曲線の誤差保証でもない。テスト1件合格、既定やmainはまだ未変更。

### 2026-12-17 23:10 JST｜STEP曲線の精度とファイル容量を比較

- フィット許容差だけを4段階に変え、同じ8辺で各1025点評価。最大サンプル残差は `0.000769551 / 0.000157371 / 0.000072152 / 0.000013440 mm`、実STEPは `304,983 / 473,438 / 620,998 / 976,845 bytes`。4ファイルともNODESおよび独立OCCT 7.8.1.1で閉じた1立体・6面・12辺・8頂点として読めた。直線12辺の箱はフィット前後の曲線でサンプル一致、Linuxの関連2件合格。
- サンプル残差の改善と引き換えに、制御点数とファイル容量が増える。OCCTとNODESの体積も別に記録したが、全形状や全点の保証、時間の一般化は行わない。製品の既定やmainは未変更。

### 2026-12-17 23:21 JST｜3DM・IGESの案内を実機能に合わせる

- main `f93ed85618167e61418785838eb4047b034923ec` 基点のLinux候補。3DM読込ノードで「曲面は未対応」と出ていた文言を、一部の曲面・NURBSを含む単一シェルのB-repに対応する内容へ変更。ホバー描画と、日本語名の実3DM円柱を曲面を持つ閉じたB-repとして読むことを確認。入門画面では曲面3DMの読み込み・書き出しを区別し、実装済みのIGES入出力を案内。
- 入力した読み込み先が存在しないときは「この作品」ではなく「読み込むファイル」と案内。欠けた日本語名からファイルが現れれば入力し直さず選択可能。関連Linuxテスト3件合格。対応形状の範囲や入出力処理は変更しておらず、OSダイアログ・Windows・mainは未反映。

### 2026-12-17 23:23 JST｜起動時に有効なV3を選んだ場合の案内

- 複数出力の試験版で、起動時のファイル指定にも有効なV3の読み取り専用案内を追加。壊れたV3は通常の失敗扱いのまま。どちらも別のウィンドウの自動起動やファイル変更はしない。既存の案内も、コンパクトな画面で「技術詳細」を押すまではコマンドを表示せず、押した後も実パスは表示しないことを確認。関連Linuxテスト2件合格。WindowsのExplorerやmainは未検証・未反映。

### 2026-12-17 23:42 JST｜斜めに切った円筒でもSTEPの境界精度を比較

- Linuxで、未加工の円筒は4設定でSTEPのジオメトリデータが同一。別の斜切り円筒では楕円境界の2つのネイティブ交線を検出し、同じ隣接面・頂点接続を保って曲線近似を比較。最大サンプル残差は通常約0.491 µm、許容差1/4で0.121 µm。ファイルは97,310→167,698バイト。独立OCCTでも両値に近い残差を確認。全4ファイルをNODESとOCCTそれぞれで読み直し、閉形状・1シェル・4面・6辺・4頂点を維持した。
- 半径の異なる交差円筒と今回の斜切り円筒の2例で、フィットを細かくするとサンプル境界残差は減り、容量は増えた。体積の一致度は形状や測定法により異なる。全点の保証や既定の変更ではなく、Windowsとmainは未反映。

### 2026-12-17 23:52 JST｜制御点を増やさない接線フィットの試験

- 二つの曲面交差で元交線の接線を使う方法を従来のフィットと比較。円筒交差8辺中3辺、斜切り円筒2辺中2辺で候補が成立。成立した5辺は制御点数が同じで、最大サンプル残差はいずれも低下。斜切り円筒では2辺の最大値が約0.500→0.0139 µm。円筒交差の元の最大誤差があった辺は成立しなかったので、モデル全体の最大値が下がるとは言えない。Linuxの診断1件合格。
- この試験は局所の曲線で、実際のSTEP書き出し・再読込とファイル容量はまだ比較していない。候補が不成立の辺は従来方式に戻す試験を準備。既定、main、Windowsは未変更。

### 2026-12-18 00:00 JST | フィット試作とショートカット
- main `f93ed85618167e61418785838eb4047b034923ec` を再確認。#2231 の必須 Check は Linux 取消・Windows 未実行のまま。#2278・#2283・#2284 に統合可能な状態変化なし。
- 「選択にズーム」のキーを変更・無効化するとき、ステータスと表示メニュー、ツールチップは現在のキー設定を読む。コマンド検索は固定表示を外し、ヘルプの説明には既定と明記した。実際のキー処理は変更なし。Linux `operation_status` 4/4（変更・無効・初期化、文字入力中優先）、`command_palette` 18/18 + opt-in 1件未実施。Windows、画面操作とmain統合は未検証。6担当が独立レビュー。
- 次の段階は、接線が使える辺だけ置き換えた試作を実ファイルに書き出し、NODESと独立OCCTで同じ境界、閉形状、誤差、体積、容量を測る。接線は解析既知の形状による試験専用で既定は未変更。

### 2026-12-18 00:10 JST | STEP曲線の往復比較
- main `f93ed85618167e61418785838eb4047b034923ec` と #2231/#2278/#2283/#2284 の統合条件に変化なし。必須CIの迂回や製品コードの反映は行っていない。6担当を並列で起動した。
- 接線を使える辺だけ置き換える試験専用の経路。実STEP 4ファイルをNODESで書き出して再読込（Linux 1/1）、別のOCCTでも両形状＋同一入力対照を再読込。すべて各1閉シェル・1ソリッド。楕円 2/2 辺で最大サンプル残差 0.0004999155→0.0000138828 mm、97,310→94,917 B。円筒交差 3/8 辺、制御点数同じ、304,983→303,388 B。残り5辺は従来法、全体最大0.000769551 mmは維持。OCCTで辺10件のサンプル悪化なし（判定幅 1e−7 mm）；曲線次数も同じ。
- この2例のみ。ファイル容量の差はテキスト表現で、制御点削減ではない。体積誤差の一般改善や全区間の上界、Windows確認は主張しない。既定の再構成は変更なし。次は解析面を知らず元トリムを参照する独立試験。

### 2026-12-18 00:20 JST | v3作品の案内
- main `f93ed85618167e61418785838eb4047b034923ec` と #2231/#2278/#2283/#2284 の必須CIに変化なし。６担当を並列起動。製品コード、CI、mainは変更していない。
- 複数出力を含む形式v3を通常モードで開けない場合、ZIP展開先のPowerShellから使う固定例を追加。実パスは書き込まず、自動実行なし。長い詳細を開いたときに440×320相当のヘッドレスクリックで「閉じる」が反応しない現象は、操作ボタンをスクロールより上に置いて解消。Linux `project_open_error` 7/7・`cold_open` 8/8。従来形式、通常エラー・元ファイルの保護も関連試験に含む。Windowsでの起動・クリップボードは未検証。
- 次は案内全文ではなく固定のコマンド例1行だけをコピー可能にする差分を試験する。STEPの盲検形状比較とBooleanの閾値診断を別々の試験で動かしている。

### 2026-12-18 00:30 JST | 未使用形状での再検証
- mainと対象4PRの必須状態に変化なし。６担当が並列に確認。GitHubで変更したのはこの記録だけ。
- 既知の面を使わず元の境界を比較した斜め円筒の追加形状では、6辺中2辺のみ採点でき、既存→接線試作の同期パラメータ差が2.053→9.075、2.317→2.487µm。改善条件を通過する辺は0。同期比較は曲線に沿ったパラメータのずれも含む。従来の書き出し設定を維持し、次は弦方向の位置を揃えて横方向の差を別に測る。
- 小さい円筒2本のBooleanで、約0.00447mmスケールの最初の2要求が同じ許容値1e-5mm、10倍では8.944e-5と2.236e-5mmに分かれた。両規模で注入したコールバックを8回観測し、Linuxの診断2件は成功。実ソルバーの結果や診断、票、予算の同一性を証明していないので重複削除・高速化は見送る。

### 2026-12-18 00:40 JST | モードとキー案内
- main `f93ed85618167e61418785838eb4047b034923ec`、#2231/#2278/#2283/#2284のHEADと必須状態は不変。6担当を並列起動。統合・CI操作・製品コードのプッシュなし。
- ステータスはノード追加の固定Tabと現在の追加キーを案内し、無効化時はTabだけ。通常CADではノードキーを案内しない。コマンド検索は起動キーの設定値のみ表示し、無効化時は省略。キー処理は変更なし。Linux `operation_status` 5/5、`command_palette` 19/19（別途1件未実施）。
- v3の詳細はPowerShell例文の1行だけをコピー可能。実ファイルのパスなし、自動実行なし。440×320の読込ダイアログでクリック・コピー・閉じるを確認。Linux `project_open_error` 7/7、`cold_open` 8/8。起動ダイアログ側の専用ボタンクリック、Windows実機は未確認。
- CAD専用の下部欄が隠れたノード選択を数える問題を、独立CADの読み取り専用パネルの有効な形状選択だけ数えるよう改める候補を作成。別の検証としてSTEPの弦進行を合わせる比較を実行中。

### 2026-12-18 00:50 JST | STEP境界の投影比較
- 6担当で並列確認。main `f93ed85618167e61418785838eb4047b034923ec`、対象4PRのHEAD・必須Checkに変化なし。統合・CI操作・製品プッシュなし。
- 弦方向の同じ位置で横方向の差を測り、指数的な点の進み方だけ異なる同形状、既知の小さなずれ、折り戻す曲線を区別する合成テストはLinux 1/1。別の斜め円筒の交差境界はLinux 1/1、評価できたのは6辺中1辺。その横方向のサンプル最大差0.000389935→0.000023520mm。4辺は接線構成、1辺は投影判定で不成立。全体の品質、連続した上界、STEP書き出し・再読込はこの試験では未確認で、既定は維持。
- この形状の解析円筒面に対する距離の独立比較と、CAD形状の選択ステータスのクリック検証を進めた。Booleanの表示再構成は、キャッシュを変更する前に自然な再構成を再現する検証だけを準備。

### 2026-12-18 01:00 JST | 実際の隣接面を使う検証
- main `f93ed85618167e61418785838eb4047b034923ec` と対象4PRの必須状態に変化なし。6担当が確認、統合・CI・製品コードのプッシュなし。
- 通常CADのステータスは独立CADのプロパティ欄で選んだ現存形状だけを表示。ノードモードの選択は別に維持。実際にチェックボックスをクリックし、描画と未選択・単一・複数を検証。Linux 6/6。3Dビューの独立CAD選択やWindows操作は対象外。
- 別形状の接線試作について円筒側面2つを仮定した比較は不成立。有限円筒には端面も関わるため、約1.054mmの差は精度悪化の証拠ではない。ネイティブの隣接面から対象を特定してから元トリム・両近似を同じ2面で測る試験を準備。既定は変更していない。

### 2026-12-18 01:20 JST | 隣接面での精度確認・表示メッシュ
- 6担当が並列に確認。main `f93ed85618167e61418785838eb4047b034923ec` および監視中4件のHEAD・必須Checkは変化なし。統合・CI操作・製品コードのプッシュなし。
- 別の円筒交差で測れた1辺の境界は、ネイティブ隣接面から円筒Aの側面と円筒Bの正側の端面だと確認した。両解析面からの最大サンプル距離は元境界約0.000000812mm、従来近似0.000322941mm、接線試作0.000018989mm。5辺は未採用。実STEPの第三形状の再読込は未確認で、次はこの1辺だけを置き換えて比較する。既定は維持。
- 同径の直交円筒で、入力を入れ替えてもBooleanの表示メッシュ再構成が実際に発生。閉じた表示、頂点・三角形の順序と値、元のネイティブ形状、取消時の停止をロック済みLinuxライブラリテスト1件で確認。高速化やキャッシュ変更は行っていない。

### 2026-12-18 01:30 JST | 一辺だけ置き換えたSTEP
- main `f93ed85618167e61418785838eb4047b034923ec` と対象4PRの必須状態に変化なし。6担当を並列起動。main・CI・製品コードの書き込みなし。
- 別形状の円筒側面と端面の境界1辺だけを置き換えた実STEP2ファイルをNODESと独立OCCTで再読込。Native Linux 1/1、OCCTは閉じた1ソリッド・1シェル、面7・辺15・頂点10で一致。差替辺のサンプル最大誤差0.000322941→0.000018989mm、端面平面は約1e−13mm、円盤外縁の最大超過約4.39e−9mmで変化なし。他14辺の比較ランドマーク差0。237,909→237,060B。体積値は読み手と測り方に依存し、一般的改善を主張しない。
- 最初のOCCT用分類は円筒タイプだけを期待して該当を見落とした。実STEPの側面はBスプライン表現だったため、独立に面の内部を検査して半径と軸を確認し、端面・両端点・複数の内部点と組み合わせて同じ辺を選んだ。他の辺の許容値は変えていない。連続した最大誤差、一般化、Windows、既定採用は未検証。
- v3閲覧の副出力2本の表示順と配線順、起動時の固定コマンドコピーを実ファイルで検証（Linux 10件成功）。元ファイルはバイト単位で一致。

### 2026-12-18 01:50 JST | モーダル表示と再利用条件
- main `f93ed85618167e61418785838eb4047b034923ec` と対象4PRのHEAD・必須状態は変化なし。6担当が並列に確認。main・CI・製品コードの書き込みなし。
- ファイルメニューから「作品プロパティ」を実際に開き、下部が編集中に変わり、キャンセルで通常表示に戻ることを確認。初回整列後の作品全体と保存ファイルを比較し変更なし。Linux project_properties 4/4。状態試験は7/7。
- 同径2円筒のBoolean表示再構成を両入力順で再現。メッシュ分割のみ、空キャッシュの対象許容値で約4.28〜10.67ms、別の許容値で約3.72〜5.11ms。同じ許容値の再利用では再メッシュ化の計上0。三角形と座標のビット等を照合。Linux 1/1。表示全体の速度を測った結果ではない。表示用の既存キャッシュを保持する候補を作成したが、比較は未実施。

### 2026-12-18 02:00 JST | 最近接判定とv3保存
- main `f93ed85618167e61418785838eb4047b034923ec` と対象4PRの必須状態は変化なし。6担当が確認。main・CI・製品コードの書き込みなし。
- 同じ薄型・退化三角形の60問い合わせに対し、公開最近接APIの距離・面IDの不一致38→0（Linuxネイティブ、基準は再現失敗・候補は1/1）。密なメッシュ32,768面×24,576問い合わせを8組で交互に測り、各面IDが期待値と一致。組の中央値は構築比1.034、検索比0.956だが検索比は起動順で0.924/0.986なので一般的な高速化とはしない。実アプリのファイル入力を通す独立PLY試験は準備のみ。
- 同じv3の編集セッション2つを順番に使うLinux統合試験1/1。古い保存を拒否して元ファイルとバックアップを維持。再読込後の保存で直前版を完全一致でバックアップし、両方を再読込して複数出力を再評価。並行同時書き込み、Windows実機は未確認。

### 2026-12-18 02:10 JST | 上書き確認と表示キャッシュ
- main `f93ed85618167e61418785838eb4047b034923ec` と対象4PRのHEAD・必須状態に変化なし。6担当が並列で確認。mainへの統合・CI操作・製品コードのプッシュなし。
- STL等の既存ファイルへ書き出す確認では、作品保存と同じく「名前を変える・戻る」を初期フォーカスにする。Enterで名前入力へ戻り既存バイトは不変。Linux file_picker 28/28、実Windowsでは未確認。
- Booleanの表示修復で既存メモを維持する候補は、同径直交円筒の両入力順で修復を実際に通過。旧方式のように空のメモから処理した場合と、閉じた表示、面インデックス、頂点のビット列、元の形状、取消結果が一致。Linuxライブラリ1/1。速度値は主張しない。次は空・事前計算済みを分け、表示修復全体の同条件比較を行う。

### 2026-12-18 02:30 JST | PLYを経由した再現
- main `f93ed85618167e61418785838eb4047b034923ec` と対象4PRのHEAD・必須状態に変化なし。6担当が並列に確認。main・CI・製品コードの書き込みなし。
- 実ファイル（倍精度ASCII PLY、日本語ファイル名・大文字拡張子）を通常の読み込み経由で開き、座標のビットと面順が一致することを確認。その形状を公開最近接APIに渡すと、基準コードは8問のうち細い面の距離4問で誤り、候補は0。面IDと通常面の対照は一致し、面積ゼロの別ファイルは従来どおり拒否。Linux統合試験は基準で再現、候補1/1成功。エディターのスナップ・Windows実機の修正証明ではない。
- 593×400ptの書き出し画面で拡張子エラー後も閉じられるかの試験と、Boolean表示の空・事前計算済みメモを分けた同条件比較を実行中。

### 2026-12-18 02:40 JST | 表示の速度を同条件で測る
- main `f93ed85618167e61418785838eb4047b034923ec` と対象4件のHEAD・必須状態に変化なし。6担当が並列に確認。main・CI・製品コードの書き込みなし。
- LinuxでBoolean表示の再構成のみを32回、旧方式と既存メモ維持候補で比較。元の立体を作る時間は含まず。空／事前計算済みを分け、入力を逆にし、各4組で測定順を交互にした。すべて閉じた表示、頂点・三角形の完全一致と元の立体の不変を確認。中央値（旧−候補）は元順の空+2.10ms／温+1.12ms、逆順の空−0.07ms／温+8.35ms。各レーンで候補が速かったのは2、2、2、3組。ばらつきが差より大きく、安定した高速化とは判断しない。この候補は既定に入れない。
- 狭い書き出しダイアログの試験は初回にテスト用コールバックの所有権エラー。製品動作の失敗ではないため、試験だけ修正して再実行とリメッシュ投影の再現を開始した。

### 2026-12-18 02:50 JST | リメッシュ投影と狭いダイアログ
- main `f93ed85618167e61418785838eb4047b034923ec` と4つの監視PRの必須状態は不変。6担当が確認。main・CI・製品コードへの書き込みなし。
- 実PLYを通常の読込で開き、リメッシュが呼ぶ投影格子へ渡すと、細い面の4点すべてで期待座標・距離と不一致。例：移動した10mm基準の形状で期待する距離1e−7mmに対し約0.833333mm。通常面・別の最近点関数は対照で正常。これは投影処理単体の再現で、リメッシュ後の全体形状を測ったものではない。細い有効面だけを別の安定な計算へ振り分け、通常面・他の呼び出しは維持する候補を検証中。
- 約593×400ptでSTL書き出し名の拡張子エラーを発生させ、実際にキャンセルをクリックでき、既存ファイルと件数が変わらないことを確認。Linux 1/1。製品動作はこの試験向けに追加改修していない。Windowsの表示や全文の見切れは未検証。

### 2026-12-18 03:00 JST | リメッシュ投影で4件から0件
- main `f93ed85618167e61418785838eb4047b034923ec` と監視4PRのHEAD・必須状態は不変。6担当が並列確認。main・CI・製品コードの書き込みなし。
- リメッシュが呼ぶ投影格子で、面積が正で細い面だけ安定な投影計算へ振り分けた。通常面、退化入力、他の投影利用箇所は従来経路。実PLYでの細い面4点の位置・距離誤りが候補で0。別の最近点経路と通常面は対照、元ファイルは不変。Linux統合1/1。原点から離れた面で丸めによる法線方向のわずかな値を、法線だけの64×機械イプシロン×試験高さで扱った。横方向・距離・通常面の条件は維持。製品の許容設定は変えていない。
- これはリメッシュ内部の投影の確認で、リメッシュ後の閉形状全体・Windows・速度は未検証。

### 2026-12-18 03:20 JST — 狭い画面の履歴と斜め切断
- 593×300pt、12件の「最近開いた作品」で最古の行に届かない問題を再現。候補では一覧だけをスクロール可能にし、12件目をクリックして正しいパスを返し、元ファイルを保持。Linux UI 10/10、Windows・親「ファイル」メニュー全体は未検証。
- 半径10mm・高さ30mmの円柱を斜めに二分する回帰テストを追加。原点と大きく平行移動した位置の計4片で、閉じた形状、切断履歴、期待体積を確認（Linux 1/1、片側体積約4711.864mm³、解析値4712.389mm³、辺サンプルの最大反対側偏差5.76e−8mm）。切断面の符号付き法線・面積は未確認。製品カーネルは変更なし。
- main `f93ed85618167e61418785838eb4047b034923ec`。[#2231](https://github.com/07egta/NODES/pull/2231) は必須CI未通過。ここでは単一開発ログのみ更新し、候補コードは手元に保存。

### 2026-12-18 03:30 JST — 通常形状のリメッシュ回帰
- 細い三角形への投影修正が通常形状に影響しないか、平行移動した立方体を通常のリメッシュ経路で2反復、修正前後それぞれで実行（Linux 各1/1）。両方で閉じた出力、頂点44・面84・体積1 mm³、座標のビット列と面順の照合用ハッシュ `30d7f1e923ba7152` が一致し、入力メッシュも保持。通常形状1件の対照であり、細い面の全工程やWindowsの検証ではない。
- main `f93ed85618167e61418785838eb4047b034923ec`・必須CIに変化なし。次は斜め切断面の向きと出力の再読み込み、および親メニューから手繰る履歴消去を実操作の入力で検証。

### 2026-12-18 03:50 JST — 斜め切断面の向き・保存後の再読込
- 円柱を斜めに切断した4片（原点・大きく平行移動した座標で両側）の外向き法線、閉じた形状、面数がネイティブ保存・再読込後も維持されることをLinuxの1試験で確認。履歴は再読込前に検証し、保存後の履歴は対象外。解析面積476.446115762mm²と比較し、細かい三角形分割で面積差は0.119–0.121mm²（約0.025%）。試験中の計測であり一般精度保証ではない。製品カーネル変更なし。
- 「ファイル」から履歴を開く実アプリ試験は、初回は履歴行の確認より先に止まった。子メニューをホバーで開く入力と描画記録を入れて再試験。消去の動作は未確認。main `f93ed85618167e61418785838eb4047b034923ec` と必須CIに変化なし。

### 2026-12-18 04:00 JST — ファイルメニューから履歴を消去
- 593×300ptの実アプリUIで「ファイル」→「最近開いた作品」を開き、ホイールで12件目まで到達。「履歴をすべて消去」はスクロール前後で位置が変わらず、クリックして開き直すと履歴だけが空になり、一時作品12ファイルの内容がすべて一致。Linux試験1/1。前回の失敗後に試験入力を合わせた追加検証で、今回の製品コード変更はない。Windowsは未検証。
- main `f93ed85618167e61418785838eb4047b034923ec` と必須CIに変化なし。斜交円柱Booleanの3ケースは独立実行用のビルド中。
- 04:05 JST追記：60°で斜交する有限円柱を、離れている・点接触・重なりの3ケースで両オペランド順を独立に実行（Linux 3/3）。離隔と接触は数値エラーでなく空を返し、重なりは閉形状・履歴を維持。測定体積0.540479656–0.540480644mm³。独立解析区間[0.540578999, 0.541100046]mm³の下限より約0.00010mm³小さいが、測定用の粗い試験幅内。既存処理の検証のみで高速化・Windows・一般精度を示さない。

### 2026-12-18 04:15 JST — 履歴ショートカットの表示と曲面の交線
- 「元に戻す／やり直す」の編集メニューとツールバーの案内を現在のキー設定から表示する修正候補。UndoをCtrl+Bに変更して旧表示が消えること、Redoを無効化してもメニューをクリックすると履歴が動くことを実アプリUIで確認。既定のRedoは2通り表示。Linux UI 1/1、関連部品3/3。候補は開発環境に保存、Windows・main未反映。
- 斜めに切った3断面ロフトは閉形状。切断面の4辺はすべてNURBSで、各辺は平面とBスプライン側面に隣接。12辺のうちSTEPフィット処理が対象とするネイティブ交線型は0本。フィット改善の正例に数えず、別途フィット対象外の対照例として使える。STEP往復は未実行。
- main `f93ed85618167e61418785838eb4047b034923ec`・必須CIに変化なし。

### 2026-12-18 04:24 JST — 斜めに切ったロフトのSTEP往復
- 切断面4辺が既存NURBSで、フィット対象の交線型が0本のロフトをSTEPへ出力。試験用フィット係数を40倍変えても、両ファイルのDATA部は完全一致（各38,689バイト）。NODESで再読込すると、どちらも警告なしの閉じた6面ソリッド、測定体積17,526.675556mm³。出力前との差は約0.0000047mm³。Linux 1/1。既存のNURBSを余計に作り替えない対照試験で、フィット改善の正例・他CAD・Windowsの検証ではない。
- 斜交円柱の同一B-repを3段階で三角形分割すると測定体積の差は縮小。ただし最細設定でも独立解析下限との差が約0.000098mm³残る。原因は断定せず既定値を維持。mainと必須CIに変更なし。
- 04:28 JST追記：V3の試験モードで、List Itemの副出力+1と−1を別々のAddにつなぎ、作品を保存して再読込。片方の値（17または9）と、もう片方のポートを示す範囲外エラーが入力に応じて入れ替わり、片側だけ要求すると他方は評価されない。既存の既定評価は未対応のまま、元ファイルの内容は変化なし。関連Linux試験20/20。通常エディタでの対応・Windows検証・mainへの反映はなし。

### 2026-12-18 04:33 JST — 本体とV3の回帰確認
- 現main `f93ed85618167e61418785838eb4047b034923ec` にUndo/Redo表示の4ファイル差分だけを重ねた構成で、実アプリUI 1/1と関連部品3/3を再確認。最近の作品メニュー等の変更は含まない。候補は手元のみ。[#2184](https://github.com/07egta/NODES/pull/2184)の同等ヘルパーと重複しうるため、統合時に調整。Windows・必須CIは未通過。
- V3試験モードは両側評価後、片側を再要求すると0ノード再計算で不要側を返さず、エラー側だけを再要求すると同じポートIDの診断を返した。AddのA未接続・A複数・主出力接続・B有線を拒否し、元作品も不変。Linux関連試験20/20。既定CLI・エディタは未変更。
- 04:35 JST追記：斜め切断ロフトの2出力はこの実行ではファイル全体も同一（SHA-256 `04451d3ecb67e7425305c42521559fcaa9b2044bcc222e5fcee5e4582dfbd4ba`）。OCCT 7.8.1.1で補修なしに、各1ソリッド・閉じた1シェル・6面・12辺・8頂点、有効形状を確認。両方ともOCCTの体積17,525.396814mm³、NODES測定は17,526.675556mm³（読者・計測法が異なるため、差を輸出誤差とは断定しない）。切断面4辺の解析壁との差は変換前とOCCT再読込後で同じ最大約1.18µm（パラメータ上の有限サンプル）。この残差はSTEP変換前にもあり、フィット変更では直らない。一般精度やWindowsは未検証。

### 2026-12-18 04:45 JST — 円柱Booleanの交線をネイティブで測定
- 斜交円柱の両入力順で、履歴上の面と実際の隣接面を照合し、それぞれ実交線2本を確認。計260点で円柱面からの最大ずれ約0.43nm、同じ高さでの解析交線との差は最大約2.47nm。測定点はすべて解析上の高さ範囲内。Linux試験1/1。連続曲線全体の保証ではなく、体積差の原因は未確定。製品コードと既定演算は変更なし。
- 04:47 JST追記：ノードの「再追加」に表示されるキーを実際の設定に合わせた。Ctrl+Bへの変更、キーなし表示、マウスで未接続のNumberを1個追加する操作を実アプリUIで確認（Linux 1/1）。Undo/Redo候補を重ねた構成であり、単独版とWindowsは未検証。
- V3読み取り専用画面に「未接続入力」を表示。保存・再読込後のAdd2個がそれぞれList Itemの+1と−1の正しい接続元IDを示し、Bだけを未接続と表示。元ファイルは不変、既存の配線順も維持（Linux 3/3）。評価や編集は追加していない。main・必須CIに変更なし。

### 2026-12-18 04:56 JST — STEPの細密化と読み込み互換性
- 斜交円柱の実交線2本を標準と40倍細かい試験設定でBスプライン化し、辺の端点・隣接関係を保持。有限サンプルの円柱面からの最大差は約67.2nm→0.98nm。ただしSTEPは105,558→486,378バイト。NODESはいずれも警告なしの閉じた2面を読み込んだが、OCCT 7.8.1.1では標準だけが有効な閉ソリッド。細かい方はSTEPファイルを読めても、1件のルートのうち形状への転送は0件。細密設定は採用しない。原因未確定、Windows未検証。
- 標準SHA-256 `e73498d66a02497dd0d2486b691c8297e52acdd8e28a06c1b9c8018cb0a4e04f`、細密 `53a62ce5aa84c07574d4b5ce8ad80649d66647bd056d0cffd29c0bf6939936a8`。対象形状・別読者を区別して検証。main・必須CI・製品既定値は変更なし。

### 2026-12-18 05:08 JST — STEPの曲線ノット出力を修正候補で検証
- OCCTが停止した曲線 #2691 を特定。STEP出力が近接した別々の内部ノットを1つにまとめ、三次曲線で多重度3＋3を不正な6にしていた。出力時に不正な多重度を検出した場合だけ、本当に同じ値のノットをまとめ直す修正候補を作成。制御点やネイティブ演算は変更しない。
- 同じ斜交円柱の4設定を変更前後で比較。標準と中間2設定のDATA部は変わらず、修正前に失敗した最細設定も修正候補ではNODESとOCCT 7.8.1.1の両方で閉じた2面ソリッドとして再読込できた。最細は486,398バイト、サンプル最大残差約0.98nm。Linux 1/1と独立読者。対象形状のみ、既定フィット値・Windows・mainは未変更。

### 2026-12-18 05:18 JST — ノット出力候補をDraftに保存
- [Draft #2285](https://github.com/07egta/NODES/pull/2285)、head `768f52565d47ee8d6050ce1b68d269aedba3521c`、base `f93ed85618167e61418785838eb4047b034923ec`、2ファイル。従来の近似グループが規定外の場合だけ正確なグループで出力し、なお不正なら拒否。小さい別ノットが文字列化で一致しないことも検証した。
- 現mainの隔離環境に重ねたLinux試験3/3：近い別ノット、端点付近と非クランプ曲線、元から不正な多重度の拒否。05:08の実モデル転送試験は先行候補で、今回のDraftは境界回帰試験で検証。DraftのWindows・必須CIは未確認。main、既定フィット値、ワークフローは変更なし。

### 2026-12-18 05:25 JST — #2285の整形と実モデル再確認
- [#2285](https://github.com/07egta/NODES/pull/2285)の初回必須CIはLinuxのフォーマット検査で失敗。テストファイルだけ整形し、現main上の候補で `cargo fmt --all -- --check` が通過した状態を `3c7c2476e7e76ade07e0339d9e91fbbe92a1b47d` として追記。新しい[必須CI](https://github.com/07egta/NODES/actions/runs/50149016491)は実行中。Draftのまま。
- PRと同じ書き出しコードに試験専用の係数切替だけを重ね、斜交円柱を4設定で再出力。NODESとOCCTの両方で全4設定が閉じた2面ソリッド。不正なノット多重度は0、標準と中間2設定のDATA部は前回と同一。最細ファイルは486,408バイト。既定のコード経路・係数は変更しない。Windowsは未検証。
- 05:28 JST追記：整形済みの正確なDraft headでのLinuxノット試験は3/3合格。[必須CI](https://github.com/07egta/NODES/actions/runs/50149016491)はフォーマットを通過した後、mainにもある `src/bin/nodes_ai_files/mod.rs:78` の `clippy::needless_bool` で停止。Windowsはスキップ。変更を別PRに混ぜず、このDraftは保留。

### 2026-12-18 05:38 JST — V3の数値入力と失敗後のキャッシュ
- 保存・再読込したV3の試験モードで8ケースを追加。AddのBは±100万を受理し、その直外の浮動小数点値は拒否。List Itemの上限16,384では、折り返しなしは各副出力に範囲外エラー、ありなら両方成功。小数の番号・折り返し設定は丸めず、評価全体で入力名付きエラーを返した。
- 評価が失敗しても、以前の成功結果を維持し、失敗中の計算だけをキャッシュに残さないことを確認。すべて元作品のバイト列は不変。Linuxの関連試験21/21、試験追加のみで既定CLI・エディタには変更なし。[#2285](https://github.com/07egta/NODES/pull/2285)とmainの必須CIに変化なし。

### 2026-12-18 05:45 JST— 有理曲線・曲面のSTEP
- 非有理曲線の[#2285](https://github.com/07egta/NODES/pull/2285)とは別。重みが異なる有理曲線を押し出した6面の試験形状。ノット間隔が広い対照は両リーダーで閉ソリッド。近接ノットでは、NODESは読み込むがOCCTはファイルを読めても形状へ転送できない。実際の有理辺2本（#55/#123）と、曲面のU方向（#119）に不正な多重度6が出ていた。
- 診断用にノットだけ復元すると、曲線のみでは5面の開いたシェル、曲面も復元するとOCCTで警告なしの閉じた6面に戻った。制御点・重みを変えない切り分けであり、製品修正の検証ではない。有理出力用の候補は別途検証中。#2285とmainは未変更。
- 05:49 JST追記：有理曲線と有理曲面の書き出しだけに修正を適用した検証環境で、近接ノットのSTEPを再出力。NODESとOCCTの両方で警告なしの閉じた6面を確認。対照ファイルはバイト単位で不変。Linux 1/1と独立読者。別の候補のまま、#2285・main・既定値へは反映していない。
- 上部「ノード」案内の追加試験はLinuxで既存6件合格、新規のカーソル検査1件が失敗。案内の改善は未確認として保留。

### 2026-12-18 05:55 JST — 選択中ノードの明示と固定Tab案内
- V3読み取り画面の詳細に選択中ノードの名前とIDを表示。同名のAddを切り替えても表示IDと+1／−1の接続先が一致し、Bの未接続表示・配線順・作品ファイルを保持。Linux 3/3。
- 実際の上部「ノード」ボタンを、同名のモード切替ではなく位置で識別して検証。Ctrl+KをCtrl+Jに変えると案内も変わり、解除後は固定のTabだけ表示。クリックで通常のノード追加が開く。Linux関連7/7。Windowsとmainは未反映。
- 有理STEPの先行候補を、OCCTと独立した有理Bスプライン評価で照合。狭いノット区間内で各曲線15点を比較し最大差約1.78e−15mm。これは保存済みSTEPの読込評価が一致したことの確認で、元の製造形状の精度保証ではない。#2285とは分離し、公開コード・CIに変更なし。
- 05:57 JST追記：軸が平行で外接箱だけが重なる円柱を検証。実形状に1mmの隙間があると、両入力順で交差は空、切り取りは元の形状IDと履歴を保持。少し重ねる対照では、両順で閉じたレンズ形状、測定体積29.609532mm³（解析値29.702186mm³）。Linux 2/2。既存処理に対する回帰試験で、高速化を計測したものではない。
- 同じ有理STEPの曲面についても狭いU区間内で各105点を比較し、OCCTと独立した有理テンソル評価の最大差は約1.78e−15mm。制御点・重み・U/Vノットの読み取りも一致。対象ファイルの再読込確認に限る。

### 2026-12-18 06:04 JST — 離隔した円柱で実際に作るメッシュを計測
- 外接箱は重なるが円柱間に1mmの隙間がある形状を、交差・切り取りそれぞれ両入力順で検証。冷状態では毎回2個のメッシュを要求・生成し、同じ物体で2回目は要求2個でも新規生成0個。精細化の追加要求はなく、既存の空／変更なしの判定で終了。Linux 1/1。生成回数の観察であり、速度の改善値ではない。
- アプリのB-rep値は既にメッシュ保持を使うため、新しいキャッシュを実装したわけではない。新たな事前離隔判定は、円柱全体と変換の安全性を確認できる場合のみ候補。#2285の必須CIとmainは変更なし。

### 2026-12-18 06:10 JST — 有理トーラスのSTEP往復
- [#2285](https://github.com/07egta/NODES/pull/2285) と同じ書き出しコードで、既存のCC0有理トーラスをSTEPに2回書き出し、NODESで再読込。Linuxの閉形状・体積・外形試験1/1。独立OCCTでも元ファイル・2世代の出力ともに有効な閉ソリッドを1件、体積約4,934.802171mm³を確認した。
- OCCTで元は辺3・頂点2、両出力は辺5・頂点4。初回に表現が変わるが、閉じた形状と体積は保持。ファイルやパラメータ表現の同一性を意味しない。既定値・mainに変更なし、Windows未検証。
- 06:19 JST追記：分離を保守的なXY包絡円で証明できる円柱の離隔1例で、試験専用の早期判定を追加。両順序・交差と切り取りで空／元形状ID・履歴を維持し、初回の新規メッシュ生成2→0、キャッシュ済みでは両方0。接触・重なりはこの判定を通さず、キャンセル時も結果を返さない。Linux 1/1。計測はこの1形状・試験専用コードに限定。製品では無効、一般的な高速化は未確認。

### 2026-12-18 06:24 JST — ノード辞典のキー案内と長い配線一覧
- main `f93ed85618167e61418785838eb4047b034923ec` ベースの作業差分で、辞典を Ctrl+H に変更した場合は実際の割り当てを表示し、キーを解除した場合と通常CADモードではキー表示なしでもメニューから開けるようにした。開いた辞典内の固定「F1」も除去。Linuxの関連GUI試験8/8、実画面のコンテキストヘルプとWindowsは追加検証が必要。
- V3読み取り専用画面を小さいウィンドウで検証。40本の符号付き出力配線で、実際のポインタ操作から末尾までスクロールし、保存時の配線順、未接続の wrap 入力、選択ノードの維持、元のファイルが変わらないことをLinuxで確認。関連4/4。表示順の試験では同じ文字列のツールチップを配線行として数えないようにした。
- 作業中の有理STEP候補の出力を独立したOCCT 7.8.1.1で確認。有理辺2本×隣接2面×65点で、3D辺と面上の対応点の最大差は近接ノット版で約6.1×10⁻¹⁰ mm。この区間の端点距離は3mm。特定のファイルにおける読込後の整合性であり、連続した全点や加工精度の保証ではない。
- 安全な統合候補は見つからず、`main` と製品の公開状態は変更なし。辞典の修正は作業ブランチ側で保留。

### 2026-12-18 06:34 JST — 短いノット区間でずれる発生源を確認
- STEP書き出し前のネイティブ有理三次曲線を独立した同次de Boor計算と照合。始端で約1.00mm、終端付近で約1.00mm、中間の短い区間の始点で約3.00mmずれる例を再現した。制御点を変えず、評価パラメータだけを16倍にすると照合結果は最大2.67×10⁻¹⁵mm以内。広い区間と正当な重複ノットは対照試験で一致。Linuxの原因切り分け2/2。
- 近いが別のノット間隔をゼロとして扱う処理と、近い別ノットを終端の重複に数える処理を切り分けた。STEPに保存された頂点がすでにずれていたため、この例ではOCCTやSTEPの数値丸めが原因ではない。形状が閉じているだけでは、この誤差を検出できない。
- 有限・正の重み・両端固定の三次曲線に限定した試験用の別評価器を実装。通常、短い始端／終端／中間、ULP近傍、逆数があふれるほど小さな区間を独立計算と照合し、対象外入力も確認。Linux 3/3。製品の評価経路・導関数・曲面計算・既定値は変更していない。
- 離隔判定の試験では、両円柱のZ回転後と片方だけ移動させた後の結果を確認。傾けて条件外になった形状、接触、重なり、安全幅未満では候補にせず、十分な隙間では候補になる。Linux 1/1、試験専用。#2285とmainの製品変更・マージなし。

### 2026-12-18 06:43 JST — 短い区間を含むSTEP往復と2か所のヘルプ
- 制御点を変えずに輪郭のパラメータ幅だけを16倍にした試験形状を出力し、NODESとOCCTで有効な閉じた6面形状を確認。旧条件で最初の短い区間の約98.5%が欠けた2本の有理辺は、試験版で先端から全区間を維持した。OCCTで各辺・隣接面65点ずつ確認し、辺と面の対応点の最大差は約7.8×10⁻¹⁶mm。Linuxのネイティブ試験1/1。
- 押し出し時に壁面のパラメータはネイティブ側ですでに0–1に正規化されていた。STEPで輪郭が0–16、壁面が0–1でも上記の実ファイルでは問題なく対応したが、NODES内部の壁面評価が直ったわけではない。パラメータの拡大はこの試験だけで、製品には入れていない。
- ノード上の「?」と右ペインの「?」を実画面で個別に検証。現在のキーを両方に表示し、割り当て解除後はキー表示を消す。右の「?」から選択中のノードの説明が開くことも確認。Linuxの関連画面試験9/9。検証中の作業差分であり、製品・Windows・mainには未反映。
- 06:47 JST追加：同じ短区間の輪郭を独立に積分した試験体積は約14.848002mm³。旧条件のOCCT読込は約13.848002mm³（約1mm³少ない）、対策試験版は約14.848002mm³。閉じた6面という判定だけではこの差を検出できなかった。別のネイティブ曲面生成試験では、U方向の端が正しい位置から1mm超ずれても生成処理が拒否しないことを確認。境界と曲面の対応を続けて検証する。

### 2026-12-18 06:54 JST — 面生成の端点ずれをU・V両方向で再現
- 短いノット区間を含む自作の曲面を、面の生成処理に直接入力。既存コードは、U・Vどちらでも、4辺のうち2辺で曲線端と対応する頂点が約1.003758mm離れている面を受理した。同じ制御点で試験用にパラメータだけ16倍にすると、4辺すべての端点差が0。面の複数点も独立した元の曲面と一致。Linuxの実装試験1/1。任意のモデルを16倍に変換する修正ではない。
- まず新規の全面パッチで、端点・頂点の実際の不一致を検出してエラーにする候補を検証中。既存のトリムや内部区間の精度まで直すものではない。
- V3の読み取り専用試験では、一覧をスクロールしても選択を維持し、別の同名ノードをクリックした後は矢印キーで保存時の並び順を移動でき、元ファイルが不変であることを確認（Linux 5/5）。コマンド検索のキー案内では、表示試験17件合格・計測1件除外。設定と既定値の表示は別に確認中。main未変更。
- 06:58 JST追加：[Draft #2286](https://github.com/07egta/NODES/pull/2286)に、不一致な端点を拒否する修正を保存。HEAD `cd777f399e71266a4e0e3c1f145cf4ccc0600e34`、対象は曲面生成の1ファイルのみ。意味上同じ整形前のLinux差分で端点2・Bridge13・Loft7・対象T-spline2、計24件合格。最終HEADの必須 [Check 50167544627](https://github.com/07egta/NODES/actions/runs/50167544627) は実行中、Windows未確認。短い区間で端点が一致する試験形状は通過し、不一致の場合だけを対象にする。内部の曲面精度は未修正、未マージ。

### 2026-12-18 07:04 JST — 保存した配線順のまま複数出力を再計算
- 試験用のV3プレビューで、List Itemのリスト入力に、保存順を保った複数の数値を渡せるようにした。元の [100,7,2] と、別ファイルに保存した逆順 [2,7,100] を再読込。両側の副出力と下流のAddの110／12が入れ替わり、主出力7は変わらなかった。片側だけの再計算は既存結果を再利用し、どちらの元ファイルも変更なし。Linux 23/23。1～32個の単独値に限定し、index/wrapは単一、通常のエディタとCLIには未反映。
- 実アプリ側のコマンド検索でキーを変更・解除すると表示が追従することを確認。既定の操作一覧では辞典のF1が重複しない。Linux 4/4（実アプリ1件、既定一覧3件）。実際のキーボードからの起動やWindowsを検証したものではない。
- 前回のSTEPデータを独立に解析し、輪郭のパラメータ幅を変える前後で、実際の曲面の次数・ノット・全制御点・重みが一致することを確認した。トリムを含む形状全体が同一という意味ではない。main未変更。

- 07:08 JST追加：離隔判定で早期終了できない2例（重なる円柱、片側が90°回って証明対象外の円柱）を同じ順序条件で比較。元処理と同じメッシュ生成・経路・結果を維持した（Linux 1/1）。判定単体の中央値はこの試験で、重なる例は約53µs、対象外の例は入力順で約1.3µsと20.4µs。全処理時間はばらつきの方が大きく、速度差は断定できない。試験専用で既定経路は変更なし。
- [#2286の必須CI](https://github.com/07egta/NODES/actions/runs/50167544627) は整形と全ターゲット検査に合格した後、mainと同じ既存のClippy警告で停止し、Windowsはスキップされた。ドラフトのまま。

### 2026-12-18 07:15 JST — 端点が正しくても内部でずれる面を再現
- [#2286](https://github.com/07egta/NODES/pull/2286) の端点チェックを通る自作形状で、短い内部区間の入り口に約3.002mmの不連続を再現。U/Vとも四隅と四辺の端点は一致していたが、ごく近い二つのパラメータで、境界曲線と面の内部が同じ方向にずれた。独立した有理ベジェ計算では点が飛ばず、試験用のパラメータ変更後もこの試験範囲で一致。Linuxの実形状試験1/1。
- 前回のSTEP往復で使った押し出し面を、出力前に同じ制御点のSolidCraft計算と照合。輪郭の16倍試験版と元版の双方で、側面の1点に約0.103mmの差が残った。広い区間の対照で差は丸め誤差の範囲。Linux 1/1。STEPで正しい面を読めたことと、NODES内部の評価が正しいことは別。
- 上記は指定した試験形状の結果。#2286は端点の不一致を防ぐドラフトで、内部精度の修正・Windowsの検証・mainへの統合は含まない。

### 2026-12-18 07:25 JST — Boolean判定の負担と短い曲面区間の対策を検証
- Booleanの投影判定を使えない形状を軽い事前検査で通常処理へ戻す試験を追加。重なる円柱の判定単体で中央値約85→1.1µs、傾いた円柱が後ろに来る例で約29→0.48µs。離隔を証明できる例は従来の完全な検査を維持。移動、回転、縮尺、しきい値の近くを含むLinux試験1/1。製品には未反映で、Boolean全体が速くなった測定ではない。
- 既存のSolidCraft評価器を独立した有理ベジェ計算と照合。短い区間内の点と1〜3階微分を両軸で確認し、区間の両端をまたぐ連続性とは分けて評価した。既存のT-splineベジェ分割でも、短い区間が消えず3区間を保持し、試験点と境界が一致。Linuxの該当試験2/2。製品の曲面生成に組み込んだわけではない。
- 空キャンバスの「ノードを追加」が、変更後のキーを表示し、未割当では固定のTabだけを案内するようにした。クリックから検索を開く動作を含むLinuxの関連28件合格、性能計測1件除外。通常のエディタへの配布とWindowsは未確認。

### 2026-12-18 07:33 JST — STEPで位置だけを移すと短い直線が消える例を再現
- 10×10×0.125mmの板を原点とx=1,000,000mmで書き出し。生のTruck STEPは両方とも6面・12辺・8頂点、12.5mm³。従来の公開STEP処理では、移動後のみ4本の厚さ方向の辺が消え、4つの側面ループが四辺から二辺になった。NODESの再読込は警告なしで閉じた6面を返したが、測定は約10.833mm³。OCCTもファイルを読み込めたが、不正な形状・8辺・4頂点・厚み0と判定。正常な立体の体積としては使えない。
- 換算の根拠は、書き出し前のファイル・両書き出し経路・公開ファイルの比較と、独立OCCT検証。通常の直線は異なる端点を保持し、同じ座標の端点だけを従来どおり整理する最小差分を検証中。曲線全般の遠方精度を直す変更ではない。
- V3の試験版では、同じNumberをリストの要素と選択番号の両方につないでも発生源を1回だけ計算し、両入力に使うことを確認。必要な副出力だけを取り直してキャッシュも再利用。保存・再読込の関連Linux25/25。通常エディタ・main未反映。
- 07:37 JST追加：短いノット区間を保つ既存のベジェ面生成で、U・V両方向とも実際に3面を向きのそろった1枚の開いたシェルにつないだ。共有する内部辺2本の向きは反対で、全辺の端点が一致。各面で測った点の差は最大約1.8×10⁻¹⁵mm、確認点の法線向きも一致。Linuxの実B-rep試験1/1。一般の1面生成を密かに3面に変えるものではなく、既存の面番号・局所UV・選択・書き出し互換は別途検証が必要。

### 12/18 07:43 JST: 薄板のSTEP直線辺を保持（Draft #2287）
- `b2326d4737f83f57bb7fde62d53c0570b3f5677b`（main `f93ed856`との差分は `step_out.rs` のみ）。解析済みの直線の両端が実際に一致するときだけ整理し、曲線の基準は変えない。
- Linux 対象4/4。補正後は原点・X+1,000,000 mmで12.5 mm³。独立OCCTで両公開出力は警告なし、6面/12辺/8頂点、厚さ0.125 mm、全軸境界と重心一致。旧版の遠方出力は縮退8辺/4頂点。Windows・必須CIの確認待ち、main未変更。
- 別のローカルV3検証25/25。リストとindexに繋いだ共通Numberを削除して保存・再読込すると両配線が消え、残り2値・既定indexで左右とも100。再計算ポート4→2→0、両元ファイルのバイト不変。既存エディタの既定動作は未変更。

### 12/18 07:53 JST: ポートの再宣言・起動案内の検証
- #2287 の必須 Check 50175681001 は同じ head の Linux で既存 `clippy::needless_bool`（`nodes_ai_files/mod.rs:78`）。Windowsはスキップ、Draft/main未変更。#2231 は同ファイルを修正する既存PRのため重複PRなし。
- ローカルV3統合 Linux 26/26。同一の評価器で出力を削除し、兄弟だけを評価して消えた出力のキャッシュを除き、同じID・値で戻すと当該出力と依存先だけ再計算（4→0→2→0ポート）。不正な依存の要求はキャッシュを書き換えない。
- 起動時に既存の形状ファイルを作品として開けなかった場合だけ「混合」でのドロップを案内。Linuxの実画面テストを含む8/8。別の警告中ドロップ対策は検証中。Windows未検証、アプリ既定版未反映。

### 12/18 08:01 JST: 短いノット区間を含む開いた曲面のSTEP往復
- 二方向の実験曲面を3枚に分割し、実装済みの縫合を使用。ネイティブ保存・再読込でバイト一致。公開STEP書き出し→NODES再読込で3面/10辺/8頂点、2本の共有辺を持つ開シェル。NODESの内点投影残差の最大値 1.25×10⁻⁸ mm（サンプルのみ）。
- 同一2ファイルを別カーネルOCCTで独立照合。各27内点、3面の面積、共有辺両側の曲線（各9点）、頂点、向きを検証。最大内点残差 9.16×10⁻¹⁶ mm、共有辺 1.79×10⁻¹⁵ mm。境界ボックスの余白と実頂点を分けて照合した。全域精度や製造精度の保証ではない。既定経路は未変更、Windows未検証。
- 起動警告中はファイルを背後の作品に入れないローカル修正。Linuxの実画面テスト1/1、Escで警告を閉じた次のフレームから作品・STLの取込と1三角形の評価を確認。main未変更。

### 12/18 08:13 JST: 起動時ドロップの分離検証・Boolean経路
- 起動警告の修正2ファイルだけを最新mainに重ね、Linuxの関連10/10（警告中ドロップと再開後の実メッシュ1、案内8、通常混合ドロップ1）。現行側の再現を独立確認中。候補は未公開、Windows未確認。
- Booleanの試験用3モードでLinux4/4。重なる円柱と傾けた円柱を両入力順で比較し、早期判定で見送った後の通常経路、結果、履歴が一致。指定境界公差のある入力では専用経路を通さない。既定経路・処理速度の改善は未確定。
- 複数出力の回帰27/27。同一の評価器で同名の入力線を並べ替え、12→21、下流112→121。変更ポートと下流だけ再計算、兄弟出力はキャッシュに残る。既定エディタ未変更。

### 12/18 08:14 JST: 起動警告の修正を公開ドラフトに保存
- 変更前mainで、警告中の仮作品へのSTL追加と、Escと同フレームでの作品置換を独立した2件として再現。修正後は対象2ファイルだけの構成でLinux 10/10。ドラフト [#2288](https://github.com/07egta/NODES/pull/2288) の head `3cb2eeec496db9316e71a2770686910662864f80`。必須CI・Windows確認待ち、main未変更。

### 12/18 08:21 JST: 原点から離れた角丸STEPの別の不具合
- #2287 の直線修正を含む正確な構成で、角丸R0.125 mmの板をZに1,000,000 mm移動。未加工のSTEPは原点・遠方とも正常だが、公開書き出しの整理で実在する曲線辺2本が消え、7面15辺10頂点→7面13辺8頂点。NODESは警告なしで開くが、OCCTは無効判定。曲線の修正は検証中。
- 別の実験では、厳格な縫合条件を通した短区間のU/V 2曲面も同じSTEPを生成し、NODES・独立OCCTで再確認。既定経路・アプリは未変更。
- #2288の必須Check 50181006379も変更範囲外の既存Clippyで停止。ローカル10/10、Windowsはスキップ、main未変更。

### 12/18 08:32 JST: 遠方の角丸を保持するSTEP修正
- [ドラフト #2289](https://github.com/07egta/NODES/pull/2289) head `c6e8abed7b67018fee3a668fe8388d746ac8634d`、直線修正 #2287 に重ねた単一差分。全制御点が実際に同じ場所に潰れている曲線だけを整理し、正常な短い曲線を残す。
- Linux対象8/8。1 km移動した角丸試験片を別のOCCTで再検証し、閉ソリッド・7面15辺10頂点、角丸2本、体積199.99329369 mm³。原点側公開STEPは修正前と同じ。Windows・main未反映。別のパース済み縮退曲線も検証中。
- 複数出力ローカル回帰28/28。保存・再読込した配線をエラーになる−1出力から正常な+1へ差し替え。元の出力のエラーは単独で確認でき、正常な出力を汚さない。エディタ既定版は未変更。

### 12/18 08:41 JST: 有理曲線の退化判定を追加検証
- #2289 の生産コードと同じローカル構成で、パースした有理曲線の補足試験1/1。端点と中点が同じ場合でも、途中が離れる曲線（1/4点で差）を保持。全制御点が一致した対照だけ整理。必須Check 50183759497は同一headの既存Clippyで停止、Windowsスキップ。
- 保存競合の確認画面から別名保存するローカル候補はLinux 5/5。編集を別ファイルに保存した場合だけ目的の作品を開き、キャンセルでは編集中の作品に留まる。元の2ファイルは変更なし。main未変更。
- V3のローカル回帰29/29。外部で出力線が壊されたファイルは再読込・上書きを拒否。元のバイトへ戻してから保留中の編集を保存でき、バックアップは壊れる前の元ファイルと一致。

### 12/18 08:45 JST: 6面の双三次曲面とCLIの出力順
- 符号付き・非単位の区間を持ち、両軸に曲率のある有理双三次曲面を別試験に追加。Linuxで6面/17辺/12頂点、共有辺7本を確認し、各面25点が独立計算とサンプル上で一致。従来試作U/Vも再テスト成功。面ごとのUVは元の面とは異なるため、既定経路や既存の面指定は変えていない。
- 実際のCLIで複数出力のある作品をコピーして負側を追加。従来のJSON出力順・ID・値は維持し、画面上の順序を別フィールドで提示するローカル候補を検証（統合29/29）。未対応の縮小は拒否し、元ファイルは変更しない。main未変更。

### 12/18 08:53 JST: 曲面を複製しない早期判定の対照
- 形状を変えず円柱側面のノットだけを増やす対照でLinux 1/1。255追加時、従来の事前判定の追加負担は包絡判定だけと比べ中央値+3.93/+3.86µs、曲面を複製しない試作は+1.99/+2.73µs（入力順の両方、温めた判定単体）。曲面位置・閉じた形状を保ち、同じ結論。通常操作全体の高速化ではなく、アプリ既定動作は未変更。
- CLIの部分エラー出力でも表示順と結果を同じノードID・出力IDで照合。−1だけ7、中央と+1は範囲外のケースで取り違えなし。Linuxローカル29/29、元ファイル未変更。

### 12/18 08:55 JST: 6面の曲面を別CADでSTEP検証
- 試作の双三次6面をSTEPに書き出し、独立したOCCTで開いた1シェル・6面17辺12頂点を確認。54点のトリム内サンプル、6面の面積、元の形に対する共有辺7本の位置、両側14箇所の面内曲線を検証した。内点の最大差は4.08×10⁻¹⁵ mm（測定点のみ）。
- NODESでは同じ6面を読み込めたが、初期値を指定しない最近点探索の1点が試験しきい値10⁻⁷ mmをわずかに超えたため、厳密なネイティブ試験は未完了。面の直接評価と探索の数値誤差を分けて確認する。元のUVを維持するという意味ではない。main・既定アプリ・Windows未反映。

### 12/18 09:03 JST: 保存競合後の入力操作とBoolean経路
- 保存競合後、実際の入力欄をクリックして元の名前を入れ、上書き確認を経ても競合元には書き込まないことを確認。同じ画面で「編集中の作品」を入力し、新しい `.morph` に編集を保存してから、予定していた作品へ移る。Linux 6/6。元ファイルは不変。自動フォーカスとWindows IMEは別の確認、main未変更。
- 曲面のコピーを省いた試作を含む4モードで、公開Boolean経路のLinux 3/3。分離・重なり・公差付きで従来の結果や通常経路を変えないことを確認。アプリ全体の速度や既定動作は未変更。

### 12/18 09:05 JST: 6面STEPの直接評価と点探索を分離
- NODESで同じSTEPを再読込し、各面の四隅から対応を検証した後、54点の直接評価が独立の元形状サンプルと一致。OCCTで検証済みのファイルと全バイト一致。Linuxの幾何検証1/1。
- 初期値なしの点探索は最大1.232×10⁻⁷ mm。少しずらした初期値からの再探索は最大5.813×10⁻¹¹ mm。この試験では形状側のずれを示さない。各面のUV・面番号の変換やWindows版の既定動作は未変更。

### 12/18 09:12 JST: キーボードでの別名保存とBoolean境界
- ローカルの保存対策で、確認画面からファイル名欄に自動でフォーカスし、欄をクリックせず日本語名で編集内容を保存して目的の作品を開けた。Linuxの保存確認7/7、および同じビルドで既存ファイル選択27/27。元ファイルを上書きしない。物理Windows/IMEは未検証。
- 接触、設定クリアランスより内外の2隙間を両入力順で確認。内側は通常経路、外側は完全な判定を経た場合だけ試験経路を使用し、従来の交差結果と一致。Linux 1/1。指定した隙間は試験値であり、カーネル精度を保証しない。main・既定動作は未変更。

### 2026-12-18 09:22 JST — 継ぎ目の一次・二次微分を分離

- Linux のカーネル試験1件合格。短いUV区間（尺度 2^-21）を持つ6面について、面内・継ぎ目の一次/二次/混合微分を解析式からの値に照合。滑らかな対照は共有点の法曲率差 0、接線は一致するが曲率の異なる対照は法曲率差 0.01041528101434 mm⁻¹ を保持。試験 tspline.rs SHA-256 `4a0d4438be050bc3e448fac979ffd8ac790dce43d8a9e8756f76d0a04ef3efb1`。
- 重みが両軸で変わる別対照を用意。独立した有理Bezier点評価で2対照それぞれ共有26制御点の一致、96点を確認。次は同じ対照をネイティブ面に通して微分を検証。上記は測った継ぎ目・方向の結果であり、全域のG2/G3、STEPでの微分保持、Windows実機や製品機能を保証しない。
- 検証元 main `f93ed85618167e61418785838eb4047b034923ec`。保護条件を満たすPRなし。mainおよび製品コードへの変更なし。

### 2026-12-18 09:26 JST — 半球殻の部分回転で位置依存のSTEP再読込を再現

- Linuxの再現試験1件。半径8/12 mmの半環を軸の周りに90°回し、元のネイティブ殻が閉じていることを確認。同一形状を原点付近と斜めに回転・移動した配置で出力。原点のNODES再読込は回転軸上の4面を「profile line on the axis」で落として開いた殻になり、移動後は閉じたと報告。Linuxの再現合格はこの不具合を直した意味ではない。
- 同じファイルを別実装のOCCTで再読込すると、どちらも有効な閉じた単一ソリッド。解析体積1273.392222255 mm³との差はそれぞれ5.8e-11／1.61e-8 mm³、両者とも面積0の回転面が4枚。ファイルSHA-256：原点 `84e5b3e37a38d49671717c34b2e896bdfc83295557d484e2e90f2fe60d7fba81`、移動 `04c4d42a3e72066e80242a92f8dd232efde74f3176c1a67bc4773e20307a9204`。短辺判定の変更対象は各6本だったが、旧実装が実際に削除したとは未確認。
- 対策候補：対象を部分回転の同心半環に限定し、動かない軸上の辺を二つのキャップで共有し、面積ゼロの側面を生成しない。main `f93ed85618167e61418785838eb4047b034923ec` ベースの候補で、両配置が閉じたまま再読込できるかを検証する。まだ修正未検証・未マージ。

### 2026-12-18 09:38 JST — 回転体の閉殻を回復、精度は保留

- main `f93ed85618167e61418785838eb4047b034923ec` ベースの修正候補。条件を満たす部分回転の同心半環だけ、軸上の2本を両端面で共有し、ゼロ面積の側面を作らない。Linuxの実行3件合格（原点・移動配置のSTEP往復、片軸辺の部分回転、ワッシャー・球）。NODES往復は両配置とも警告なし、4面・6辺・4頂点の閉殻。
- 同一出力をOCCTで確認：両配置とも有効な閉じた単一ソリッド、4面・6辺・4頂点で、ゼロ面積面なし。解析体積との差約0.004366 mm³で設定した1e-5 mm³を満たさない。原点の4本の子午線を各129点で照合すると、3D辺の球面半径残差は3.6e-15 mm以下だが、曲面上の2D境界の持ち上げ位置とは最大0.000313 mm離れる。Gauss-Kronrod積分の許容値を1e-11にしても原点の体積差は残った。次はSTEPの球面境界表現を比較。Windows未確認、製品コードは未公開・未マージ。
- 出力SHA-256：原点 `a199292c7a85df3e7e0fcaa9f8a406d0085d9320fd51b21f038ca71382ce768b`、移動 `b01c39e25a2326b8564ecdc2f53cf2ab90fe05de6d9d32ececf03b4d75c113bf`。

### 2026-12-18 09:44 JST — STEP球面境界の明示で差を再現、端子行の表示を修正

- 半環回転体の既存STEPをコピーし、3D曲線は変えず4本の境界に球面UV曲線を明示した検証ファイルを作成。OCCTで原点・移動後とも有効な4面・6辺・4頂点の閉じた立体。解析体積との差は1.51e-7／1.92e-7 mm³。点をずらした各辺1,024点で、3D辺と球面境界の差は最大1.28e-8 mm。既存エンティティの変更は4個の参照だけ。ネイティブ読込の簡易実行でも両配置とも警告なし、同じ面数・計測値だった。
- このSTEPは手で割り当てた検証専用。製品ライターはまだこの出力を生成しない。厳密対照は既存6–7 KBから95–96 KBに増えるため、そのまま採用せず生成条件と容量を絞る。正例SHA-256：原点 `1edc85fd07a4c31fdaeded30edb1d3863e0857b4b37ed32fa417e01b9c7824d6`、移動 `7f8cac522ff9138ce7e68ea47f1c22f8dfe0dc7b02f1744b59131fc17fc04503`。
- 実験中のV3端子確認画面では、接続数バッジのレイアウトが縦の空間を使いすぎ、狭い画面で後続の端子・配線が消える症状を再現。バッジを出力1行の高さに制限すると、同じLinuxの独立モジュール試験で3合格・3失敗から6合格へ（540×360・800×540の表示、保存ファイル不変を含む）。修正ソースSHA-256 `30bfefa30619148f6f80a184a5036b55a85ba639da98e1f9eb062bba6602a533`。フルアプリ・Windowsは未検証。main未変更。

### 2026-12-18 09:56 JST — Esc長押しの修正をDraft化、STEPのRust検証出力を圧縮

- [Draft #2290](https://github.com/07egta/NODES/pull/2290) `1556529c41a4e5ce640f1fedc08c11da187f5e9b`：日本語IME変換のEscを押し続けると、次のリピートで保存画面まで閉じる挙動を再現・修正。Escを離して押し直す動作と画面外クリックは維持。修正前の再現1件失敗、mainベースの修正後フルアプリLinux試験28件合格。変更は `src/file_picker.rs` のみ（blob `2919c5099f363de613a1e4f86f968f0d15814d0c`）。Windows実機IME・必須CI待ち。#2250のOSドロップ修正とは別。
- V3の端子確認画面をフルアプリのLinuxテストターゲットでも確認し、6件合格。狭い画面で接続数バッジが複数行分の空間を取って端子や配線が消える問題を修正。実験版の作業コピーのみ、Windows・配布版は未確認。
- 半環の回転は、原点で作って移動する場合に加え、最初から傾いた面と原点外の軸で正負どちらに回す場合も、Linuxで閉殻のまま再読込できた。従来の軸辺1本の部分回転と全回転の対照も合格。修正候補は未マージ。
- Rustの検証用出力で、球面UV境界を五次曲線へ圧縮し、4本すべてをまとめて書く試験4件合格。両STEPは約44–45 KBに縮小し、OCCTで閉じた4面・6辺・4頂点、体積誤差4.57e-10／2.77e-8 mm³。間引かない点でも境界を照合。対照として球面上の境界を1本だけ反対にしたファイルは、OCCTで閉じて見えても境界・体積の基準を満たさなかった。製品ライターへの組み込みは未完。mainは未変更。

### 2026-12-18 10:07 JST — 試験用ネイティブカーネルから直接STEPを出力

- 半環を90°回転して作った立体に限り、由来とSTEPの面・辺の対応を照合し、球面上の境界4本を同時に書く試験経路を追加。鏡映・せん断・極端な移動、出力予算を満たさない場合を拒否し、書けない場合は従来出力と同一のバイト列を返す。エクスポート・再読込・対照のLinuxカーネル試験4件合格。通常の書き出し、保存形式、mainは変更していない。
- 実際にカーネルから作ったSTEPは45,241／46,257バイト。OCCTで原点・移動後とも有効な閉じた4面・6辺・4頂点。体積の解析値との差4.57e-10／2.76e-8 mm³。境界の各1,024点で3D辺と曲面上の位置との差は最大4.07e-9 mm。試験用経路であり、任意の曲面・Windowsへの保証ではない。SHA-256：原点 `069c21d030e93f0fd87d473987db1a2c6c23bca4b41f39e6a8bdbe58fa4ced87`／移動 `cf024467c4f6a81569f611c325fbfad603b24dcee7951f92bee3fb23bff456fc`。
- V3実験版は長いノード名と広げたサイドバーを復元した場合を含め、Linuxアプリの端子確認試験7件合格。別試験で540/800 ptの接続数バッジが実際に省略されず1行で表示されることも確認。[Draft #2290](https://github.com/07egta/NODES/pull/2290)は変更外のCLI lintでCI停止、Windows未実行。マージなし。

### 2026-12-18 10:18 JST — 拘束スケッチからの試験STEP経路を検証

- 明示的に有効化したAPIのLinux実行テスト2件合格。公開APIから実際に書き出した負方向90°回転の原点、軸方向反転、斜め回転・移動の3ファイルをOCCTで確認。全て有効な4面・6辺・4頂点の閉殻で、外側と内側の面向き・端面法線・負側の重心が一致。体積誤差最大3.27e-8 mm³、各球面境界の1,024点の最大差4.08e-9 mm。容量を超える場合は球面境界を足さない標準STEPを返す。
- アプリ側は実際の拘束スケッチノードの文章を解き、元の線2本・弧2本を保ったまま試験STEPを作れることをLinuxで確認。作品に変更を加えず、スケッチ変更後の古い入力・取消・モード違いを拒否。スケッチ関連の回帰試験6件合格。保存ボタン・上書き確認の結合は別の候補で検証中。通常の回転／STEPノード・mainは未変更。

### 2026-12-18 10:25 JST — 試験STEPの逆向き輪郭と保存時の保護を確認

- 日本語のスケッチ文を実際に解き、左向き・Y軸上7 mm・半径5/13 mmの未使用輪郭を書き出し。独立のOCCT再読込で4面・6辺・4頂点の閉じた1立体となり、−Xから＋Zへの回転、端面法線、内外球面、体積・面積が理論値と一致。43,788 Bの検証ファイルSHA-256は `6ee9dd18e3ddfeb03dcf66408a2d1f2083bfcea8f1a891436abf1d8422079fb1`。体積差7.08e-10 mm³以下、球面境界の1,024点の最大差4.49e-9 mm。一方、内円弧の中心を1 mmずらした輪郭は解けても試験経路に入れないことを確認。これは狭い対応条件の比較で、一般曲面の精度を保証しない。
- Linuxのスケッチ試験7件とファイル選択試験28件が合格。古いスケッチでの上書きと誤った拡張子を拒否。試験専用のファイル選択は .step/.stp に限定し、通常のSTEP/IGESの選択は変えない。実際の保存ボタンを通す結合試験は進行中。Windows実機は未検証。
- 今回の比較元mainは `f93ed85618167e61418785838eb4047b034923ec`。必須CIが未通過のためマージなし。次は実際のボタン→取消→上書き確認の試験と、保存順序を保った複数出力の読み取り専用CLI。

### 2026-12-18 10:33 JST — 試験STEPの保存ボタンと配線順の読み取りCLI

- Linuxアプリの実際の拘束スケッチ画面から、試験STEPボタン・取消・上書き確認をマウスイベントで操作。取消や確認中に変わったスケッチでは既存ファイルを保持し、新しい確認では4つの明示境界を含むSTEPができ、作品のグラフはバイト単位で不変。専用選択画面の .step/.stp 限定と既存のSTEP/IGES選択を個別に確認。新規保存の競合保護を加えた次の候補は統合試験中。Windows実機は未検証。
- 保存配線の順番を使う別コマンド `port-evaluate-native-list-ordered` を試作。署名付きの3出力が [100,7,2] と [2,7,100] になる並べ替え、一部の出力だけ範囲外、時間予算ゼロ、旧コマンドの従来の制限、入力ファイルのバイト不変を検証。V3関連のLinux試験30件合格。実試験バイナリSHA-256 `8a7f8360db43334afe61eb582ae6f4161f5af65e7ffaea8481ba4545c29688c7`。時間予算はファイル読込の上限ではない。
- 通常STEPで半径8/12 mm・高さ7 mmの四分円環押し出しを再読込。独立OCCTでも正しい6面・12辺・8頂点で、体積差4.44e-12 mm³以下。円弧の3D支持面との差は8.00e-15 mm以下だった一方、再構築した円筒面上の境界と同じパラメータの差は最大8.91e-6 mm（各境界1,024点）。閉じた立体としては有効で、一般の精度やインポート失敗を意味しない。通常出力は変更していない。
- 比較元mainは `f93ed85618167e61418785838eb4047b034923ec`。必須CIの失敗・中断が継続し、マージなし。次は試験STEPの新規保存に別プロセスが同名ファイルを作る場合の統合試験。

### 2026-12-18 10:45 JST — STEPの競合保護、配線順の表示、日本語入力

- Linuxの試験STEP候補で、新規保存の途中に同名ファイルができる場合でも上書きしないことを注入試験で確認。上書きが許可された場合と新規を区別し、保存の競合保護と従来の復元を含めライブラリ9件合格。実アプリ操作3件が合格し、保存画面から実際に作ったファイルを警告なし・4面の閉じた形状として再読込。新規ファイルへのアプリ操作の追加試験は別候補で進行中。
- 読み取り専用のv3画面で複数のリスト入力に 「リスト 1/3」 のような表示を追加。保存・再読込した2つの作品で配線の逆順を確かめ、540/800論理ピクセルで番号が省略されず、対象外の入力や作品ファイルは変わらないことを確認。実際の描画モジュールのLinux試験9件合格。
- [Draft #2290](https://github.com/07egta/NODES/pull/2290)の上に、変換をEscで取り消すとファイル名欄のフォーカスが外れる現象をLinuxで再現し、修正を試作。マウスなしで次の日本語を入力でき、場所欄もフォーカスを維持。終了通知だけの取り消しで未確定文字を残さず、確定済み入力と既存の取消通知は変えない。Linuxのファイル選択試験31件合格。Windows実機未検証、PRの既存コードは未変更。
- 円筒境界の別試作はノット区間ごとの外向き区間演算をRustで実行。20分割で角度近似の長さ換算誤差上限3.20e-8 mm、半径方向の支持面誤差上限2.62e-13 mm、方向が途中で逆転しないことを確認。任意のSTEP形状を受け付けない検証用で、書き出し処理の保証ではない。外部で再読込した試験ファイルはSHA-256 `52b07ba68d56d74c7d25bdd9b179115464b79a671e6f8a5174e221aa3cf8a4e6`。通常出力は未変更。
- Booleanの方向付き試験は、同じ立体・同じ判定面で、許容値ゼロなら分離、許容値を増やすと分離を認めないことを、入力順と配置を変えて確認。実カーネル11件合格。固定方向の試験であり自動判定や高速化はまだ。有効な必須CIがそろわずmain `f93ed85618167e61418785838eb4047b034923ec` は未変更。

### 2026-12-18 10:56 JST — 円筒の継ぎ目、32本配線、IME取消の復元

- 円筒の参照軸を変え、周期境界をまたぐ実際のSTEPで4本の境界を検証。書き出した制御点にノットを再挿入し、元の曲線の左右それぞれの微分から求めた値と比較。丸め、半径方向と軸方向の差を合算した区間上限は3.20e-8 mm。OCCTの独立読込でも6面・12辺・8頂点で閉じ、境界の1,024点の最大差は2.65e-10 mm。27,921 B、SHA-256 `ac74a592b900303fa015e25ae3f62c1fd5a38774abce8545c67b870028149e2a`。16分割は標本上では正確に見えても上限を満たさず不採用。任意の曲面や通常の書き出しへの適用はまだ。
- 配線順表示のLinuxアプリ試験9件合格。追加の描画試験では、32本の入力を保存した作品を540×360論理ピクセルで開き、実際にスクロールして30〜32番と接続先を確認。別の入力は番号の対象外で、元ファイルはバイト単位で不変。追加試験込みのモジュール10件合格。
- 日本語変換の取消時、別欄をクリックすると未確定文字が残るケースと、選択中の名前が失われるケースをLinuxで再現し、局所修正で元の名前を復元。変換を明示的に確定した入力は維持し、保存先として選択済みのパスも復元。実際のファイル選択ウィジェットで34件合格。Windows実機、Undo履歴、現行PRへの統合は未検証。
- Booleanの試作は、実際の端面から5方向の候補を作り、分離は既存の区間証明が通る場合だけ採用。円と楕円の隙間では候補を自動で見つけ、接触、微小な重なり、せん断した形状の上下端での重なりは分離扱いにしない。Linuxの実カーネル12件合格。通常処理には未接続で、速度改善は未計測。
- 比較元mainは `f93ed85618167e61418785838eb4047b034923ec`。必須CI不足でマージなし。偏心スケッチを拒否する保存画面の実操作と、円筒STEPをRustから書き出す試験が次の検証。

### 2026-12-18 11:03 JST — Rustからの試験STEP出力と保存操作の検証

- Rustカーネルが作った四分円環の柱を、テスト専用の出力経路から直接STEPに書き出した。元の3D稜線を保ち、4本の円筒境界を明示。通常版7,941 Bに対し試験版37,310 B、測定点での境界差は最大2.65e-10 mm、区間上限は3.20e-8 mm。OCCTとNODESで閉じた立体、OCCTで6面・12辺・8頂点。SHA-256 `bdcbbcb448ed86466f67e4f2ec6c75bea38a7c55f155e5b1ef407050edcca2c5`。楕円筒、元の半径が違う形状、容量不足には適用せず、標準出力は変更しない。回転配置の追加試験は進行中。
- Linuxの実際の保存ボタンでは、偏心した輪郭を新しく選択して上書きを確定しても既存ファイルを保持。左向きの同心輪郭は意図した−X／＋Z側へ回転し、実際の保存ファイルを独立OCCTで閉殻・4面・6辺・4頂点として再読込。保存試験4件合格。書き出したファイルは直前の独立検証と同一SHA-256。
- 日本語入力の変換確定に使ったEnterを離さず繰り返すと保存先が選ばれる状態を、実際のファイル選択画面で再現。押し直しだけで保存先を選ぶ試作でLinux35件合格。実アプリのファイル書き込みまでを確認する別試験は進行中。読み取り専用の配線画面はクリックで接続相手へ移動でき、番号ラベル・キーボード操作・元ファイルを保持。実描画モジュール11件合格。
- 比較元mainは `f93ed85618167e61418785838eb4047b034923ec` のまま。必須CIの停止が続くためマージせず。Windows実機は未検証。

### 2026-12-18 11:16 JST — 円筒境界の軽量化と、配線・上書きのキー操作

- Rustの試験出力で境界曲線4本をそれぞれ101→63制御点に削減。実際に書き出す小数を外向き区間演算で再挿入して照合し、境界差の上限は3.20e-8 mm。原点は37,310→26,822 B、回転配置は37,325→26,837 B。Linuxカーネル2件合格、独立OCCTで両方とも6面・12辺・8頂点の閉じた立体と正しい向きを確認し、1,024点の境界差最大2.65e-10 mm。SHA-256は原点 `086ccab39202a3ad85378dc87a6d02fcdc2c20dc2d40b8865d727720fde9a069`、回転 `44a956f5f4641a777df945c95a7493a409aa0af330f4dd38e5b562d60c2f5408`。通常STEP出力は変更なし。周期境界をまたぐRust試作は検証待ち。
- 読み取り専用画面で、実際のTabとEnterで符号付きの配線をたどり、Tabで一覧に戻って矢印キーで移動できることを確認。作品ファイルはバイト単位で不変。描画モジュールのLinux試験12件合格。クリック時の画面と同じ操作系。
- 上書き確認の表示直後にEnterの長押しがBack扱いになる問題を再現。修正では、Tabで上書きボタンに移っても長押しは確定にならず、押し直した場合は確定操作を選べる。Linuxファイル選択37件合格。Windows専用の不完全パス拒否を追加し、Linuxのバックスラッシュ・コロンの扱いは維持した。Windows未実行、全アプリのコピー保存追加試験は未実行。
- 比較元main `f93ed85618167e61418785838eb4047b034923ec`。必須CIが通過しておらずマージなし。Booleanの実カーネルでの候補数・判定回数を測定中。速度の結論はまだ出していない。

### 2026-12-18 11:28 JST — 周期境界のSTEP、保存コマンド、Boolean候補の比較

- 円筒のUVが2πをまたぐRust試験出力（26,953 B、SHA-256 `7bd3d47602cce87f4bb1cd9d4e5d2d1226b118218cc5edd8a01dc30094ecd3d5`）。STEPそのものから4本×63制御点、C2、角度の単調性、蓋面の差1e-15 mmを独立確認。Linuxカーネル3/3、NODESとOCCTで正しい側の6面・12辺・8頂点の閉じた立体に再読込。境界差の試験中の上限3.20e-8 mm、独立サンプル最大2.65e-10 mm。通常出力は不変。別の角度範囲を無条件に受け入れるものではない。
- コマンド検索で「名前を付けて保存」は以降の保存先を変え、「コピーを保存」は変えないと選択前に表示。狭い画面のポインターと矢印キーで確認、Linux19件合格（計測用1件除外）。読み取り専用の配線は混在する39本の順序と、見切れ部分のクリックが無効であることを確認しLinux13/13。実アプリの日本語コピー上書き追加試験は保存完了の比較で1件失敗、正しいボタンと保存先を確認する診断を実行中。
- Booleanの候補判定は回数を計測したLinux試験12/12。強い分離は厳密判定1回、検証した重なり・接触・微小差は0回。計測用コードなしの別比較1/1で、重なり・接触等の追加コストは中央値66–81µs（31ブロック×64回、予熱済みの事前判定のみ）。採用基準を越えるケースがあり、既定値に入れない。実際のBoolean演算全体の速度・Windowsは未検証。
- 比較元main `f93ed85618167e61418785838eb4047b034923ec`。#2231の正確な先端はLinuxのClippyとテストに合格したが配布ビルド取消、Windowsは未実行。#2290も必須CI未通過。mainへの統合なし。

### 2026-12-18 11:38 JST — 未保存の編集を守る確認画面と、IGES検索

- 実アプリで、編集後に別作品をドロップして確認画面を開き、「保存せず進む」にフォーカスがあると、押し続けたEnterが編集内容を捨てる操作になり得ることを再現。修正候補では長押しを無視し、キーを離して押し直した場合のみ開く。日本語のコピー先を意図的にキーボード／マウスで選ぶ経路も実アプリで通り、元作品・編集状態を保持し、既存コピーの旧版をバックアップした。保存・確認関連Linux46/46。マウス側は実際にクリックを受けたボタンを検証し、前回の途中診断を更新。独立したmainベースで再検証中。
- 「IGES」「ＩＧＥＳ」「.igs」「アイジェス」から従来の書き出しコマンドへ到達できるよう修正。対象が選ばれていない間は実行しない。保存とコピーの説明も含む画面構成でLinux UI関連129件合格（計測用5件除外）。読み取り専用の配線を、フォーカス時にラベルではなくリンクとして扱う変更もLinux13/13。Windows／OSの読み上げは未検証。
- 円筒の周期境界テストを強化。代替角度範囲の4本すべてが一方の半平面に収まらないことを独立した3D曲線から確認し、補助曲線の追加だけを拒否。通常出力は閉じた立体として開ける。Linux3件合格。正常側のファイルは前回のSHA-256 `7bd3d47602cce87f4bb1cd9d4e5d2d1226b118218cc5edd8a01dc30094ecd3d5` とバイト一致。
- main `f93ed85618167e61418785838eb4047b034923ec` への統合なし。#2231の配布ビルドは約60分でキャンセルされ、Windowsの必須チェックも未実行。既定のリリース最適化や保護設定は変更していない。

### 2026-12-18 11:48 JST — 未保存確認のDraft PR、重なり判定、同名プロジェクト

- [Draft #2291](https://github.com/07egta/NODES/pull/2291) を作成。基準mainだけに再現テストを載せると期待どおり失敗し、最小の `src/app.rs` 修正で同じテストと関連17件がLinuxで合格。変更コミット `b880235243d8e26b26a517650131be2641fe2a62`、検証したファイルblob `8cc31d7c58d818fc4c23330834089dcfdfed4a53`。必須Check 50211361601は実行中、Windows結果は未確認、main未統合。
- Boolean試作は、簡易判定が分離候補を出すまで重い検証を延期。最終の厳密判定は同一で、12形状条件×2順の結果と証拠の値が一致し、Linuxの対象試験8件合格。重なり・接触・微小差に足す事前判定は予熱済み比較で中央値13〜28µs、従来試作より51〜113µs短縮。一部のブロック平均p95は仮予算外。演算全体は今後検証し、既定動作は変えない。
- 標準STEP出力でZ位置67,108,864.25 mmに置いた試験体を保存。NODESと独立OCCTでmm指定、蓋の間隔7 mm、6面・12辺・8頂点の閉じた立体を確認。試験用の補助曲線追加だけを拒否。実ファイルSHA-256 `d31ff0c26f9777ca0beaaef57993b9d4183076672dc22a3ec2cfa5cddcf27be9`。座標数値が同じでも長さ単位がµmの別対照を独立検査で拒否。
- 最近使った作品で同名ファイルにだけ必要なフォルダー名を添え、意図した方のファイルを開けることを確認（Linux UI11件）。読み取り専用配線画面で離れた接続先をたどると、一覧がその行までだけスクロールする。見えている行では動かさず、元ファイルとキーのフォーカスは保持（Linux13件）。これらは統合前の候補。Windows未検証。

### 2026-12-18 11:58 JST — Booleanの実行経路、再読込、既存CIエラーの切り分け

- PR #2291 の Check 50211361601 は、編集したファイルではなく既存の `src/bin/nodes_ai_files/mod.rs:78` のClippy警告でLinuxが失敗し、Windowsは未実行。#2231との差分を確認し、その既存の1ファイル修正と#2291を重ねたローカル比較では、Linuxの `cargo clippy --offline --locked --all-targets -- -D warnings` が合格。公開PRのCI・main統合とは別。
- 離れた円筒／楕円系の試験形状を、実際のCut/Intersectの両順で処理。試作の厳密判定で分離を確かめた場合、入力のメッシュ生成を4回から0回に削減し、結果・変更履歴は一致。接触と重なりは通常経路を維持し、既定の高速経路・読み込んだ許容差・キャンセルも確認。Linuxのネイティブ対象試験2件で、既定動作はまだ変えていない。
- 読み取り専用の配線画面を閉じ、実際の保存操作で符号付き出力の順序を変えてから再起動。新しい順序でたどれることと、閲覧中に原本・バックアップが変わらないことを確認（Linux14件）。最近使った作品は狭い画面で名前が見切れてもTabで保存場所を表示し、選択した作品だけをEnterで開く（Linux12件）。Windows未検証。
- 既存コピーの上書き承認中に、同じファイルサイズの別の版に変わっても承認が効くことを再現。既存のコピーを対象に、承認したバイト列と違えば処理を止める選択画面の候補はLinux38件合格。保存側の組み合わせを追加検証中。すべての外部プロセスに対する原子的な置換保証ではない。
- 遠方STEPの丸めを独立対照で調査。mm指定と閉じた形状を維持したまま、遠方で桁の間隔の半分未満の変化は丸められ、半分を超えると次の表現値になることを確認。元のSTEPから座標小数だけを変えたOCCT四対照で、Rustの変形処理自身の追加検証は未実行。

### 2026-12-18 12:08 JST — Booleanの実測、コピー上書きの承認、固定ノード表示

- 実際のBoolean呼び出しをLinuxで計測（16条件、各方式36回、計1,728回）。離れた円筒／楕円系の一例では、入力を入れ替えた両順で共通部分の冷間中央値が102.7〜104.5 msから0.20〜0.22 ms、差分は105.8〜108.9 msから2.38〜3.43 ms。接触・重なりの8条件は遅い側（p95）の暫定基準を満たさず、既存方式同士でも振れが大きい。全体への一般化も既定採用もしない。同じ既存方式同士を比べる対照付きの再計測を準備。
- 保存確認後にコピー先が同サイズの別版へ変わった場合、その承認で上書きしない。元作品と編集中の状態を維持し、正しく再承認した版はバックアップして保存。Linuxで既存の入力保護と組み合わせた関連48件、独立した現行mainベースでは関連34件合格。新規ファイルの作成競合や非協力的な外部プログラムに対する全体の原子的置換は別。公開未反映。
- 読み取り専用のV3画面で固定したList Itemは「ライブ入力なし」と表示。実在するプライマリ出力は引き続きたどれる（Linux15件）。操作ヘルプは現在のトラックパッド・マウス設定に合う説明を表示し、入力動作は変更しない（ヘルプと検索のLinux23件）。
- STEPの細かな丸めの追加試験：原点側の最初の条件で通常出力と閉じた形状の再読込に成功。試験用の補助曲線追加はこの変動条件で保守的に拒否した。通常出力と任意の補助曲線の結果を区別して試験を継続。mainに統合せず、Windowsの実機検証なし。

### 2026-12-18 12:18 JST — コピー上書きのDraft、入力ごとの配線順、STEPの丸め

- [Draft PR #2292](https://github.com/07egta/NODES/pull/2292) にコピー先の変更を検出する修正を保存。現行mainベースのLinux関連34件合格、別のテスト用コピーで破損・読み取り専用の既存コピーが上書き候補にならないことも確認。実コード3ファイルのコミット `b600a2163fea87edf54b45045dac300382fa5630`。必須Check 50215237644はLinuxの既存Clippyエラー `src/bin/nodes_ai_files/mod.rs:78` で停止し、Windows未実行。mainは未統合。
- 読み取り専用V3画面で、同じ入力につながる複数の配線の順序を表示。入力aとbは別々に番号を振り、1本だけの入力と既存のList Item用表示はそのまま（Linux16件）。診断画面では表示中のエラー原文をコピーでき、一部省略されている場合はその旨を表示。操作ヘルプと合わせ、現行mainベースのLinux実アプリ試験30件合格。一連の入力の意味や計算順そのものは変更していない。
- mm指定のSTEPを原点・遠方×2条件で実際に書き出し、NODESとOCCTで閉じた立体として再読込した。座標表現で高さが丸められた遠方条件でも、出力は変換直後の値と一致。原点の片方で補助曲線だけが追加されなかった原因は、円筒の基準方向に約1e−16のZ成分が含まれ、試作側が厳密にゼロを要求していたこと。標準出力で蓋や輪郭が失われたわけではない。
- Booleanの接触・重なりを、同じ方式を二組使う対照付きで追加実測（1,152回）。同じ方式自体でも遅い側のばらつきは約28〜141%だった。この環境の結果から試作の遅延増加は断定できず、既定採用も引き続き見送り。

### 2026-12-18 12:28 JST — 少ない点での事前判定と、操作盤のスクロール

- Boolean試作で、明らかに重なる例は先に少数の点で調べ、全候補方向が否定された場合だけ残りのサンプリングを省略。検証した通常・深い重なりと上下のせん断例の両順で、入力1個あたり248点から40点になり、厳密判定には入りませんでした。接触・狭い隙間・明確な分離の例は従来の詳細判定へ戻り、成立した分離証明の内容も一致。Linuxのネイティブ試験1件合格。処理時間の短縮や既定動作の変更はまだありません。
- 小さいウィンドウでは操作盤の末尾が届かなかったため、操作盤だけ縦スクロールを追加。実際の数値ノード30個の末尾を表示し、その行を並べ替えられることを確認（Linux23件）。読み取り専用配線ビューでも、見切れている接続先をTabで確認してからEnterでたどれる（Linux17件、元ファイル不変）。Windowsとmainには未反映。
- 新規のコピー先について、選択時は存在しなかったファイルに他の作品が先に置かれると、上書き確認なしで既存ファイルを置き換える経路を再現しました。そのケースでは旧ファイルのバックアップは残ります。承認済み上書きは変えず、新規作成専用経路に渡す修正を準備済み。実アプリでの修正側テストは未完了。
- 既存#2231のLinux CIは60分制限に達して停止。通常テスト約26分、別のカーネルテスト約17分の後、配布ビルドに残った約13分では完了せず、Windowsは未実行。設定・必須検査・リリース最適化は変更していません。#2291と#2292の必須CIも未通過で、マージなし。

### 2026-12-18 12:38 JST — 円筒STEPの補助曲線と、新規コピーの上書き防止

- 円筒の基準方向に約1e−16の軸方向成分が混ざっていたネイティブSTEPについて、真上を向く円筒軸と確認できる場合に限り、その軸に直交する平面へ投影して補助曲線を追加する試作。Linux6件合格。両検体とも元の3D曲線を残し、4本の境界に実際に補助曲線が接続。NODESとOCCTで閉じた立体として読め、標準STEP4検体は以前とバイト単位で同じ。既に対応できていた5/8検体は補助曲線を含む出力も既存試作と一致。独立OCCTサンプル最大2.64e−10 mm、Rustの試験境界の上界は3.20e−8 mm。傾いた軸・大きな軸方向成分は拒否。試験用の実装であり、任意のSTEPや既定出力に広げていない。
- 新規コピー先が、選択から保存までの間に別の作品に使われるケースを実アプリのテストで再現。修正側は既存の新規作成専用処理を通して上書きを拒否し、別作品・元作品・編集状態を保持してバックアップも勝手に作らない。Linuxのアプリ7件＋ファイル選択28件が合格。承認済み上書きを扱う#2292は変更せず、新規保存側の候補はまだ公開・統合していない。既存のファイルシステム制約は変えていない。
- レイヤー一覧とパネル全体を別々にスクロールできるようにし、狭い画面でも選択ノードを指定レイヤーへ移せることを確認（Linux10件）。読み取り専用配線画面では、Tabで画面外の配線へ移ったときに対象行を表示し、保存した28本を順に確認できた（Linux18件）。Windowsは未検証。

### 2026-12-18 12:48 JST — 頂点先行の事前判定比較、新規コピー先のリンク保護

- 事前判定の3方式（密な点列／端面の一部／頂点から先に判定）を、Linuxで9条件×2順、各方式30ブロック・1ブロック32回で比較し、分離証明の内容が一致することも確認。深い重なりの例では各立体24点で終了し、事前判定の中央値は約14.6〜14.7→3.4µs。端面まで必要な重なりでは端面方式が約4.2µs、頂点を先に足すと約6.5µs。接触・狭い隙間では従来より時間がかかるケースがあるため、常時頂点を先行する方式は採用しない。Boolean演算全体やWindowsの速度を表す数字ではない。
- 新規コピー先に途中で作られたシンボリックリンクをたどらず、リンク自体にもリンク先にも書き込まない。原本と編集状態を保持し、別名なら通常どおりコピーできることを確認。Linuxの実アプリ保存8件とファイル選択28件が合格。Windowsや新しいファイルシステムへの対応は主張しない。#2292の公開済み差分は変更していない。
- 必須CIの状態は未改善。既存のチェックを回避せず、mainには統合しなかった。

### 2026-12-18 12:58 JST — 日本語の式入力、パネルの実アプリ検証、CI監査

- 式エディターで日本語の変換確定と同時に入力したEnterが、式まで適用してしまうことを再現。変換中および長押しの繰り返しでは元の式を保ち、離して押し直した場合にだけ適用する候補を作成。修正前は実際のeguiイベントで誤適用し、修正後はLinuxの隔離テスト26件合格。通常の適用ボタンは残している。全アプリ・Windowsの入力は追加検証前。
- 操作盤とレイヤー管理のスクロール修正を、現行mainを土台にした同じアプリに重ねてLinux14件合格。途中で画面を縮めてもレイヤー管理の下部を操作でき、操作盤の最下段も表示できる。読み取り専用V3検査では未定義の入出力接続を表示せずエラーにすることを、正常な符号付き接続と比較して検証（Linux19件）。V3の既定ファイル形式や評価は変更しない。
- Boolean試験で、小さい点集合ですでに重なりが確認でき、有限の投影が保証できる方向だけ、詳細計算時に再確認しない候補を検証。Linuxネイティブ1件合格。接触では5方向中4方向を省き、成立した分離証明と厳密判定回数は従来と一致。速度計測前、既定動作不変。
- 非DraftのPR28件を各先端の必須Checkで照合。27件失敗、#2231はキャンセル、成功0件。#2291・#2292はDraftのまま。再実行・設定変更・マージなし。

### 13:00 日本時間：日本語の数式入力・複数出力と統合確認

- Expression の変換確定 Enter と押しっぱなしを適用から分離。[Draft #2293](https://github.com/07egta/NODES/pull/2293) の head は `39a96fff797d431c1381c1a1b817311b6fdc3244`、元の main は `f93ed85618167e61418785838eb4047b034923ec`。Linux の実アプリコードで関連 15/15（うち数式11件）。Windows実機IMEと必須CIは未確認。 
- V3 読み取り専用ビューア：別フォルダの同名作品を同時に開き、符号付きポートの配線順 (1/2, 2/2) を逆にしても、実際のクリックと再描画で混線しないこと、元ファイルのバイト不変を確認。Linux既存ライブラリ利用の検証31/31、実装変更なし。テストパッチ SHA256 `2025c0d07e4da6533f2aad85044192cd0bec7d1b2bab4ada93cb2eb7e8c2deb1`。
- Boolean の候補軸省略は、抽出した同一関数で 4,096 入力を比較し、残った1,824候補列の順序と浮動小数点のビットが一致。上限を外すと先行軸での拒否が後続軸にすり替わる対照も確認。パッチ SHA256 `cab75a5d0c948e27405b0be65b1438faa70fb8ee876c035a41d3a59b36943d07`。速度・本番採用の根拠ではない。
- 統合：28件の非Draftのうち必須Check成功0。#2231 は Clippy とテストを通過後、元のリリース構成のビルド中に60分でキャンセル。#2278 は別の最適化設定でビルド完了したがキャッシュ保存中に同じ時間制限に達し、いずれもWindowsは未実行。必須CIを省略せず、未マージ。

### 13:10 日本時間：ノード検索のキー操作、STEPの上面検証

- ノード検索で「消去」にフォーカスしても Enter でノードが追加される問題を修正。ボタンは自分の Enter で動作し、検索中の左右キーで不用意にフォーカスを移さない。Linux の実アプリコードで、消去、配線先の2番目の入力に接続して1回でUndo、Escape取消を含む関連30/30。パッチ `817118abe2eb235f57a154aa72b21825b22b064898dc5e3a8333cf59dc6764ef`。差分はローカル保持、Windows未検証。別の「値を見る」の数値・座標のキーボードコピーは、Linuxキャッシュ利用の関連38/38。ネイティブOSのクリップボードは未検証。
- STEP実回帰8/8。上面だけの微小平行移動・微小傾斜を加えても、一部は円筒境界の証明に適合するが、上面とリムの一致までは保証しない。独立した有理数検査は単体6/6、ファイル9/9・18リム。製品の既定値や全体精度は変更していない。角度ケースのテストソース SHA256 `690036159069b497cd9e55a8f141887eace3faf22462c773d1a35a72955290cd`。
- V3専用ビューアでv1/v2は書き換えず拒否。別ファイルのV3では主出力→符号付き出力の配線順を維持、Linux既存ライブラリ利用32/32。Boolean軸の試験は30種類の部分マスク全て、300対照で既知の候補順・符号ビット一致。抽出関数のLinuxテスト3/3で、製品速度の根拠ではない。
- 必須CI：main `f93ed85618167e61418785838eb4047b034923ec` は既存Clippyエラー。Draft #2293の[Check](https://github.com/07egta/NODES/actions/runs/50221727174) も同じ理由で止まり、Windowsは未実行。統合・ワークフロー変更なし。

### 13:20 日本時間：値のコピー、名前編集、複数出力

- 「値を見る」で数値・座標を Tab → Enter/Space またはクリックで丸め前の精度のままコピー。[Draft #2294](https://github.com/07egta/NODES/pull/2294) `ed0c3069e18b083df29981f0002f8a4483d2b816`。Linuxの実アプリ `data_view::` 28/28。既存の右クリック、短縮表示の行からの正確な値、ページ欄のIME・Enterで意図しないコピーが起きないことも検証。OSクリップボードとWindows実機は未確認。
- ノードの「名前を編集」を開くと入力欄にフォーカスし、IMEの変換を確定しても「確定」操作までは名前を変えない。キャンバス側の既存編集挙動を保つ修正と合わせLinux実アプリ14/14。現時点ではローカル差分で、公開ソース未変更。
- V3の保存で名前がUTF-8の上限を1バイト超える場合に、未保存の複数出力の配線とディスクの二世代を保持。名前だけ直して再保存・再読込でき、新旧で別々の出力順を維持。キャッシュ済みのV3ライブラリとCLIを使い統合テスト31/31。別のタグ付き評価器の副出力差し替えは3件を再計算・4件を再利用し、キャンセルは結果を公開しないことを検証。変更はテストのみ。
- Booleanの事前判定は候補軸の順・レベルのビット一致を全30部分マスクで再確認。同じLinuxバイナリの関連17成功・1無視。既定値・速度の主張なし。STEPの正の重みを持つ単一曲線の対照では、制御点からの粗い距離上限4に対し実際の最大は1。粗い上限が許容値より大きいだけでは拒否できない。
- 既存必須CIが通っておらずマージなし。mainは `f93ed85618167e61418785838eb4047b034923ec` のまま。Windows実機・配布は今回の確認範囲外。

### 13:30 日本時間：原点から遠い円錐曲線とBoolean事前判定

- 2Dの有理二次曲線を移動するだけで接線にずれが出る問題を再現。単位の四分円を正確に表現できる位置へ移した例で、接線のX成分は本来0だが、従来は約−4.77×10⁻⁷。導関数の計算前に制御点を局所座標へ移す候補で、4種類の重み、6か所、4階まで検証。Linuxの幾何テストは361成功・5無視。対象は2D曲線の微分で、3D全体の精度ではない。パッチ `e7892154434cf118f26beaea3769c33783f4e12e4e101bbdf664f43e789a7104`。製品ソース未公開。
- Boolean事前判定の候補では、点を集める際に有限性・範囲を同時に確認し、同じ点列の再走査を省く。実際の形状と大きな座標の対照でサンプルのビット一致を確認し、不正入力や安全限界外のときの拒否／通常判定を維持。Linuxで関連18成功・1無視。比較した性能は合成データ上の処理のみで、Boolean全体の高速化は未確認。既定値は変更なし。
- 値ビューアの [Draft #2294](https://github.com/07egta/NODES/pull/2294) は初回CIで新規テストにClippy警告が出たため、比較で不要なコピーをしないよう修正。新head `b9634158de3e745e793ff7b6aea0c9ba816c841a`、Linux実アプリ28/28。既存のmain側のClippy修正案 #2231 と組み合わせたローカル全ターゲット検証も合格したが、必須CI通過・Windows実機を意味しない。マージなし。
- 複数出力を差し替える途中の58種類のキャンセルを検証。部分結果を含む場合があるが、完了扱いにせず、再評価の結果は新規評価と一致した。V3では外部の空白変更だけでも競合として検出し、未保存編集と元のバイト列を守る対照を確認。

### 13:40 日本時間：円錐曲線の修正をDraft化、Booleanの実形状対照

- 2D有理二次曲線の導関数を局所座標で計算する修正を [Draft #2295](https://github.com/07egta/NODES/pull/2295) に反映。head `8a4b2538348f58f419fe903ec97c196881d2c3fa`。Linuxは幾何361成功・5無視、スケッチのオフセット22成功。既存lint対策 #2231 を局所的に重ねた全ターゲットのClippyも合格したが、PRには含めず、GitHub必須CI・Windowsは未確認。
- Boolean事前判定の実形状採取・範囲チェックを既存方式2回と候補方式1回で比較。実形状・両順序・範囲外を含む72計測ブロックで点列とマスクが一致。通常ペアで約9.33→8.09 µs、逆順約9.17→8.01 µsと候補の中央値は小さかったが、同じ既存方式同士の差が通常約0.97 µsあり、時間が伸びるブロックもあった。既定値は変えない。これは点の採取と範囲チェックの計測で、Boolean全体の速度ではない。報告JSON SHA256 `e688add37d5170a1c4001e78120769383a0def93d62acef81ff96896a4f55ef7`。
- 複数出力のプレビュー：キャンセル途中の出力に有効なメッシュが混じっても公開・Bake・書き出しには使わず、正常に完了した再試行で選べることを確認（Linux既存ライブラリ利用、6/6）。V3は日本語・空白を含む別名へ移動したときに古いパスを再作成せず、移動先からの再保存で新旧の出力順と専用バックアップを維持（Linux既存ライブラリ利用、1/1）。いずれもテストのみ。
- 必須CIは既存のLinux lintで停止。新しい統合候補なし。mainやワークフロー設定は変更していない。

### 13:50 日本時間：離れた箱の交差とSTEPの楕円トリム

- 確実に離れた箱の交差は結果が空なので、使われない稜線履歴の準備を飛ばす候補を検証。10mmの箱を2mm離したLinuxの同一バイナリ96測定ブロックで、交差の中央値は24.21→19.19µs、逆順23.83→18.89µs、平行移動23.15→18.30µs。同じ方式同士の中央値のばらつきは約0.8〜0.9µs。差演算の対照は35.04→35.05µsで、速度はほぼ不変。同一ソリッドID・既存の履歴は対照で維持。接触する箱は明確な隙間扱いにしない。別の環状角柱テストは未追跡の内部形状に履歴を必須と仮定して失敗したため、旧経路との比較を用意。マージ・既定値変更はしていない。計測JSON SHA256 `aa40308cd9b4fe1f3c67320e4c3a1452e1078abb019b8926032deb614073e6e2`。Boolean全般の速度ではない。
- STEPの細長い楕円で、許容差1nmに対して曲線まで0.5nmのトリム点を放射投影が拒否する例を再現。従来の投影で見つからない場合だけ、座標を合わせた2候補を検査し、実距離が元の許容差以内の点だけを採用する。単位・向きの違い、許容差外の点、面から浮いた点を含むLinuxのSTEP曲線10/10。ファイル全体のすべての形状に対応したという意味ではない。候補パッチ SHA256 `5c418e1849f926eebd94011e8a10947b6a9c295f08a2c236994bcd68463911df`。未公開。
- V2/V3の試験経路で、変更のない再保存が直前の異なる版をバックアップから消す問題を再現。読み込み時のバイト列・実ファイル・書き込み可否が一致する場合だけ再保存を省く候補がLinux分離検証5/5、統合試験中。外部変更の拒否を維持。複数出力の同名ノードでも選び直したノードの形状だけを書き出す検証はLinux7/7。
- Draft #2295の書式更新 head `6792f055e5d69752e1e0cdf1f053dd3f12b81123` は初回書式エラーを解消。再チェックはmain由来の既存lintで停止。Windows未実行、マージなし。

### 14:00 日本時間：STEP修正のDraft、V2/V3のバックアップ保持

- STEPの細長い楕円のトリム修正を [Draft #2296](https://github.com/07egta/NODES/pull/2296) に反映。head `e9f0d7ad218c2c9d8e632d53ab076702d8af6586`、対象2ファイルのみ。Linux STEP関連94成功・3無視。全ワークスペースのfmtと、既存lint対策を局所的に重ねたClippyが合格。Windows・必須CIは未確認。符号付きゼロ・軸反転の対照は受理。曲線上に許容差内の点があっても、2候補で見つけられない継ぎ目付近は従来どおり拒否する。許容差は増やしていない。
- V2・V3試験経路で、内容が全く同じ再保存なら直前の異なる版を残す修正。変更なしでも元のファイルが書き込み可能で読込時と同じ内容か確認し、外部変更や不正な保存先は拒否する。実装を含む統合4件と、同じビルドのライブラリ・CLIで実行したV3関連33件がLinuxで合格。分離検証では外部の空白だけの変更や同一内容のシンボリックリンクも拒否。通常のV1保存には変更なし。V3製品版・Windowsへの反映なし。
- 出力Bを空にした際、固定中の古い形状をBake・書き出しに使わず、別出力Aへ勝手に切り替えないことを確認。Linux既存ライブラリ利用8/8。実装・公開ソース変更なし。
- Booleanの実アプリ経路に近いカーネル比較で、環状角柱の早期Cutは変更前の経路と同じ結果を返し、交差範囲の走査を省いた。両者が履歴を返さない場合は「保持した」と主張しない。離れた箱ではCutとUnionの面・稜線IDを元の立体と照合し、同じ構造でも出所を交換すると失敗する対照を追加。接触ケースを含むLinux関連7/7。候補未公開、マージなし。

### 14:10 日本時間：Booleanの準備削減をDraft化、動きを減らす設定の検証

- [Draft #2297](https://github.com/07egta/NODES/pull/2297) の head `803e0ea5e536bf91cae3801f73f9e9d66bf43e68` は、確実に離れた箱の空交差で不要な履歴準備を省きます。差演算・和演算の元の面と稜線の識別子を照合し、触れる箱は空交差の近道から除外。Linuxの公開候補は関連12件合格（離れた箱・接触6、角柱の高速経路4、環状角柱2）。fmt と、既存lint修正をローカルで組み合わせた厳格Clippyも合格。別途同一バイナリで測った24.2→19.2µsは、離れた箱の空交差だけ。描画や他形状の速度は対象外。必須CI・Windowsは未確認、マージなし。
- コマンド検索と作品を開く画面で「動きを減らす」がオンなら、キーボードで選んだ項目をスクロールアニメーションなしで次の描画に表示。通常設定での動きは従来どおり。Linuxの実アプリ関連105成功・5無視、未公開。別の対照で、設定の再読み込み・日本語ファイルを修飾キー付きEnterでは開かないことも確認。
- V3読み取り専用ビューアでは、同名ノードの片方を削除しても残存配線は正しいIDを選び、削除済みIDだけを戻した壊れた入力はエラーとなる。Linux既存ライブラリ利用33/33。試験中の保存経路でも重複キーと未知項目を読み込み拒否し、失敗時に入力やバックアップのバイト列を保持した。
- STEPの楕円トリムの追加対照では、座標系の傾きや許容差の境界を含む、意図的に難しい120例で、現行の試験実装と探索を1回足す試作が許容差外72件をすべて拒否。複数の許容差内の点は見つけられない場合が残る。製品既定値・許容差に追加変更なし。

### 14:20 日本時間：動きを減らす設定のDraftと、STEPの継ぎ目対策

- 検索・ファイル選択の「動きを減らす」を [Draft #2298](https://github.com/07egta/NODES/pull/2298) に反映。`2a42b323583017936d860526a54309aa4b322f48`、Linux実アプリ関連105成功・5無視は設定を固定した検証。追加検証では、スクロール中に閉じて設定をオンにして開き直すと、以前のスクロール位置が後から戻る例を再現し、Draftにマージ不可として明記。設定ごとにスクロール状態を分ける修正を同じDraftの新しいhead `3b11635c1663cc0794dbd57285f754f2ed0f7553`に反映。Linux実アプリ107成功・5無視。設定の切り替え後に開き直すケースも検証した。Windows未確認。
- STEPの細長い楕円は、軸の近くで既存候補がすべて外れるときに限り、探索を1回補う。改善し、元の3D許容差を満たす点だけ採用。Linux実取り込み95成功・3無視。独立した難しい120対照では、許容差外72件をすべて拒否し、許容差内48件のうち32件を拾った。すべての最近点を求める方法ではなく、#2296にまだ反映していない。
- Booleanの差演算が結果を用意した直後にキャンセルしても、結果を返さず再試行で元の立体・履歴を取得することをLinux実カーネル1件で確認。#2297は通常テストとは別の回帰確認。必須CIはLinuxの既存 lint のため停止し、Windowsは実行されていない。

### 14:30 日本時間：楕円トリムの追加修正、箱の判定、画面と履歴の検証

- [Draft #2296](https://github.com/07egta/NODES/pull/2296) を `263ceee6761be90911ad2873bc34de9028dc5e8a` に更新。細長い楕円の軸付近で既存候補をすべて拒否した場合に限り、角度変化が最大 0.001 rad の候補を一度だけ試し、元より残差が減って既存の 3D 許容差を満たす場合だけ採用。実 STEP 取り込み関連 Linux 95 件成功・3 件無視、fmt と既存警告修正 #2231 をローカルだけで重ねた厳格 Clippy は通過。新しい [必須 Check](https://github.com/07egta/NODES/actions/runs/50233153630) は進行中。Windows・マージ未確認。
- 確実に離れた箱を判定する処理は、出自情報のない箱や一部欠けた箱を構造確認前に除外できる。Linuxの同一バイナリではこの判定だけが約 4.37 µs → 3.2 ns（各24ブロック）。有効な箱・円柱に測定ばらつきを超える改善は見られず、Boolean 演算全体・実製品・Windows の高速化は未測定。関連14件成功、分離した版の検証中。
- 試験版 V3 で、同名ノードの同名出力を一括で配線変更し、保存・再読込・再計算後も別々の結果と各主出力を保持する対照を Linux 1 件で確認。古い接続情報の一括変更は拒否。公開の保存経路は変更していない。
- ノード検索で Tab が画面外の結果に移って見えないまま追加できる例と、別々の窓で追加・削除した最近の作品履歴が巻き戻る例を再現。分離した修正候補の Linux テストはそれぞれ 13 件と 10 件成功。本体と Windows では未検証。#2298 の必須 CI は引き続き既存の Linux Clippy 指摘で停止し、Windows はスキップ。マージなし。

### 14:40 日本時間：最近開いた作品の履歴を保持

- [Draft #2299](https://github.com/07egta/NODES/pull/2299) の `c243d82a662f80b3a1208f3340b43039e6cccadc` で、異なるウィンドウによる順番の追加・削除・全消去を最新の保存済み履歴に適用。Linux実アプリの対象10件合格。別プロセスの完全同時書き込みは対象外、必須CIはテストの不要なコピーを指摘。Windowsはスキップ、mainには未統合。
- ノード検索はLinux実アプリで従来4件合格、新しいコンパクト画面の可視行テスト1件失敗。候補の更新は保留。別の実egui再現では、検索の「>」コマンド候補と、ポインターを離す操作とSpaceが同じフレームに来た場合にも見えない選択が確定する不具合を検出。両方を防ぐ追加候補を本体で再検証。フォーカスまでの手順を直した画面の試験、実際のヘルプを開く操作、ポインターとSpaceが同時に入力される対照、関連検索を含めLinux実アプリ55件合格・既存1件無視（消費済みキーそのものの対照は別のegui試験で合格）。重ね合わせた候補での実績で、main向けの差分はまだ公開していない。
- STEPの独立対照では、正確な指定の6辺の開いた形状が、両向きとも既存Linuxカーネルで警告なし・1面、計測面積約0.05344 mm²。面外点だけでは拒否し、正常な形状と同梱時は正常体を維持して警告1件。境界に近い指定の本体試験とは区別する。
- V3の試験用アダプターで、同名出力の枝付きデータを入れ替えた後も正しい経路にだけエラーが出ることをLinux1件で確認。本体の数値プレビューは枝付き入力をサポートするという意味ではない。

### 14:48 日本時間：細長い楕円のSTEP取込みを本体で確認

- [Draft #2296](https://github.com/07egta/NODES/pull/2296) のトリム処理を使い、既存版では境界で拒否された細長い楕円の面を実際のLinux取込みで検証。同じ6辺の面を正向き・逆向き、IDの付け方を変えて読み込む4例すべてで、警告なしの開いた1面・6辺・6頂点を取得。面積は約0.053435 mm²で一致。面外の共有点を使った2例は拒否した。試験ファイルは製品構造を省略したため厳格な構造検証では未参照の定義を指摘される。閉じた立体全般やWindowsの動作を示すものではない。今回の追加対照は製品コミットに未追加。

### 14:50 日本時間：検索の誤実行を防ぐ修正と、STEP回帰テスト

- [Draft #2300](https://github.com/07egta/NODES/pull/2300) `23d454656784bd555e4744b35b8ad2dd18a8c2ec`。ノード・コマンドの候補をTabで選んだとき表示し、画面外の候補へのEnter・Spaceによる誤実行を防ぐ。結果やクリアボタンがフォーカスを持つ場合は検索欄がEnterを横取りせず、画面の一部に見える候補をクリックする操作は維持。対象3ファイルだけを現在のmainに重ね、Linux本体55件成功・1件無視。fmtと既存lint修正をローカルだけで重ねた厳格Clippyも合格。必須チェックとWindows未確認、マージなし。
- [Draft #2299](https://github.com/07egta/NODES/pull/2299) `014c35fb25ec7c92cdf52dfaf5cb58aa37967677`。CIで指摘されたテスト内の不要なコピーを除去。Linuxの履歴10件と関連45件合格、既存2件無視。同じローカル厳格Clippy合格。GitHubの新しいチェックはmainの既存Clippy指摘で停止、Windowsスキップ。
- 細長い楕円の境界例を、参照のそろった64エンティティのSTEP見本1件から正向き・逆向き・面外点に変形する回帰テストにした。Linuxの実取り込み関連96件成功・既存3件無視。追加回帰本体は既存の #2296 にまだ入れていない。

### 15:00 日本時間：Esc長押し対策、STEP境界回帰、Booleanの実測

- [Draft #2301](https://github.com/07egta/NODES/pull/2301) `6763900ffc145aad3c31630de88ce0300d4164c2`。クラスター内でEscを長押ししても階層を飛ばさず、配線を取り消した直後のキーリピートで画面から出ない。IME・ダイアログ・配線優先は従来どおり。Linux本体のクラスター8件と関連11件、計19件合格。fmtと既存lint修正をローカルだけで重ねた厳格Clippyも合格。Windows・必須CI未確定、main未統合。
- [Draft #2296](https://github.com/07egta/NODES/pull/2296) `cb22213f14c65ff2e258e02a83d71c1dddeda7e2` に、本体の面を正逆に読み込む回帰と自作のSTEPデータだけを追加。形状処理コードは変更なし。Linux実取り込み96件成功・3件無視、ローカルの厳格Clippy合格。新しい必須CIは進行中。
- Booleanは離れた立体を対象に、5条件を各24ブロック、独立した3プロセスで本体APIを測定。旧・新の形状とキャンセル後の再実行は一致したが、Portable B-repの差演算は中央値 +1.60% / +0.97% / −0.07%、積演算は −3.38% / −0.88% / +0.31%と、旧版同士の差を超える改善を確認できなかった。Windowsや重なる形状の実測ではない。この追加最適化は#2297に入れず、次は時間の内訳を測る。
- [Draft #2300](https://github.com/07egta/NODES/pull/2300) の必須CIはmainの既存Clippy指摘でLinux停止、Windowsスキップ。最新の保護キューでマージできるPRは確認できなかった。

### 15:10 日本時間：壊れた履歴を保持、Booleanの内訳を測定

- [Draft #2299](https://github.com/07egta/NODES/pull/2299) を `b0cef416b88a0c555c99958a22d210dfd965e0f5` に更新。壊れた履歴設定を空の履歴とは区別し、読み取れないときは元の設定を上書きしない。Linux本体の履歴12件・保存/コピー6件・設定/UI45件、計63件成功（既存2件無視）。破損させた設定を保持したまま作品を実際に保存・再読込し、設定の外部修復後に履歴登録が戻ることを確認。全体fmtと既存lint修正をローカルだけで重ねた厳格Clippy合格。必須CIは進行中、Windows未確認。
- Linuxの新しく用意した単純形状でBooleanの内訳を計測し、5条件各9回すべてで結果の形状を照合。Portable B-repの離れた差・接する差・離れた積では、内外と接触を調べて交線計算を省けるか判定する段階が中央値の約72–75%、その前のメッシュ準備は約19–21%だった。重なる差では別の経路。単純形状の計測で、全アプリ・Windowsの高速化はまだ確認していない。
- 逆向きの有理BスプラインをトリムしたSTEPで、古いカーネルが読み込みを拒否する独立した再現例を確認。実ファイルでの修正検証を進めている。#2296と#2301の必須CIはmainの既存Clippy指摘で停止、Windowsスキップ、main未統合。

### 15:20 日本時間：手前の保存画面にEnterとEscを渡す

- [Draft #2302](https://github.com/07egta/NODES/pull/2302) `1baf78f9e0f847739e0af7515ae1a8f5db5b39c0`。作品内を検索したままファイル選択を開くと、背後の検索がEnterやEscを受け取って候補を選んだり閉じたりする問題を修正。手前の画面にキーを渡し、検索に戻っても確定した検索語と選択を保持。手前でない検索欄の未確定IME状態だけを解除した。Linux本体の検索6件・選択画面27件・IME5件、計38件成功。ローカルfmt/厳格Clippy合格（mainの既存lint修正はDraftに含めない）。必須CI・Windows未確認、main未統合。
- [Draft #2299](https://github.com/07egta/NODES/pull/2299) の履歴保護の新しい必須CI、および最新の [#2296](https://github.com/07egta/NODES/pull/2296)・[#2301](https://github.com/07egta/NODES/pull/2301) はいずれもmainの既存Linux Clippy指摘で停止し、Windowsはスキップ。保護キューもmainの成功チェック待ち。
- 有理BスプラインのSTEPトリムは、指定範囲の数値が合っていても、節点に近すぎると形状までわずかに変わる別の例を再現した。誤差を黙って受け入れず、危険な切断点を拒否する候補を分離テストで確認。アプリ側のテストは進行中で、修正はまだGitHubに反映していない。

### 15:29 日本時間：STEPのBスプラインのトリムを修正

- [Draft #2303](https://github.com/07egta/NODES/pull/2303) `fdad7dcca4bcafb71c862948ccf170dc4c3e209c`。明示された開いたクランプ付きBスプラインのパラメータ範囲・向きを反映。指定端点が別の節点やもう一方の端点と極端に近く、切断で曲線が変わる場合は拒否。孤立した節点上の切断は引き続き扱う。STEP実取り込み95件成功・既存3件無視。ローカルの厳格Clippy（#2231だけ別に重ねた）とfmt合格。Windows未確認、main未統合。

### 15:30 日本時間：同じ内容の保存で一つ前のバックアップを保持

- [Draft #2304](https://github.com/07egta/NODES/pull/2304) `5ad4dcd94a8927ca77f0e695ad17f55a405430b5`。通常のV1作品で確認済みの元ファイルと完全に同じバイト列を保存する場合だけ、作品ファイルと既存バックアップの書き換えを省略。元のファイルの競合確認と保存時ロックは維持。Linux保存関連32件成功・既存1件無視、全体fmtとローカル厳格Clippy合格。Windows・必須CIは未確認、main未統合。
- Boolean: Linuxの離れた差・離れた積・接する差で簡易判定の内訳を各9回実測。計27例すべてでサンプル処理が最大、同段階の時間の中央値97.3% / 98.5% / 96.7%。索引生成は各中央値約22µs。重なった差や確実に離れた既知の箱はこの経路を通らない。サンプル点の計算とレイ照合を含む時間で、同一結果を保つ最適化の高速化はまだ未確認。
- #2303の必須CIは既存のmainのLinux Clippy指摘のみで停止し、Windowsはスキップ。保護キューはmainの成功チェック待ちで、未検証のPRを統合していない。

### 15:45 日本時間：小さい画面でも見えているテンプレートだけ開く

- [Draft #2305](https://github.com/07egta/NODES/pull/2305) `aa64e6eec581f08fa28ec6e056670010c7b5eae9`。Tabで選んだカードを画面内に出し、見切れたボタンをEnter/Spaceで誤って開かないよう変更。Escはギャラリーが受け取る場合だけ有効。日本語変換、前面のダイアログ、未保存の確認を維持。Linux実アプリのテスト54件成功・既存1件無視。fmtと必須CIと同じ範囲の厳格Clippyはローカルで合格（#2231の既存lint修正を一時適用、PRには含めず）。Windows未実行、main未統合。
- Booleanの48 KiBサンプル表は、64,000点のビット一致と低密度時の上限・終了条件の一致をLinuxで確認。3プロセス×120組、計360組の比較で、サンプル使用ケースの中央値には短縮傾向があったが、同じ実装同士の測定ばらつきを上回らなかったため未採用。次は小さい形状のレイ照合を、索引作成込みと使い回しで分けて測る。
- STEP放物線は宣言範囲から明らかに外れる端点を拒否し、既存の距離許容値内の丸めは維持する候補。直接のLinux試験3件、実取り込みの試験中。List Itemは要求していない出力の容量で選択した出力まで失敗する場合を分離環境で検証し、各ポートの値・枝・上限を確認。どちらもmain未統合。

### 15:55 日本時間：終了時に壊れた復旧ファイルがあっても最新の編集を残す

- [Draft #2306](https://github.com/07egta/NODES/pull/2306) `739feaeae1a368b1ba3cd43d8e18f7f51cbe5dc1`。終了時に既存の復旧候補を壊さず、新しい候補へ最後の未保存編集を保存する。元の作品、旧候補、バックアップとチェックサムは保持。Linux実アプリ18件、fmt、ローカル必須CI範囲の厳格Clippy合格（#2231は一時適用のみ）。Windowsとシステム異常終了は未検証。main未統合。
- STEP放物線の点のみのケースはLinux実取り込み94件合格・既存3件無視。その後、点とパラメータを併記すると元の問題を素通りする別例を確認。点を優先する版を作成し、4つの単位尺度で分離試験4件合格。本体の再試験前のため未公開。
- 作例ギャラリー [#2305](https://github.com/07egta/NODES/pull/2305) のLinux必須CIは既存mainのClippy指摘のみで止まり、Windowsスキップ。保護キューはmainの成功チェック待ち、未検証の変更は統合していない。

### 16:06 日本時間：ファイル選択中の裏側でノードを編集しない

- [Draft #2307](https://github.com/07egta/NODES/pull/2307) `cb20b4786cd0f10e5d71ffa9dfce14517dac30dc`。Ctrl+Oでファイル選択を開いたら、継続中のノード移動と棚のドラッグを止める。選択画面を開く前の移動とUndo/Redoは維持し、Escで閉じたあとに旧プレスを離しても新しいノードは増えない。OSの作品ファイルドロップは維持。Linux実アプリ関連36件、fmt、必須CIと同範囲の厳格Clippy（#2231を一時適用し復元）合格。Windows未検証、main未統合。
- Booleanの小規模レイ事前計算は、3つのLinuxプロセスで計864組。離れた差・積と接する差では各2個の事前計算済み索引がサンプラーへ実際に到達し、両対照ケースは通らない。形状・体積・履歴は試験で一致。全処理の計測は従来のばらつき・順序基準を満たさず、製品には未採用。実際の128三角形で追加領域24,576バイト、129では追加領域なし。
- [#2306](https://github.com/07egta/NODES/pull/2306) の必須CIは既存mainのClippy指摘のみで止まり、Windowsはスキップ。保護キューはmainの成功チェック待ち。放物線と双曲線の新しい併記セレクターは、本体のSTEP取り込みを検証中。

### 16:17 日本時間：二次曲線の切り取り範囲と向きを検証

- [Draft #2308](https://github.com/07egta/NODES/pull/2308) `801b52a43680c95b94f2f76fb38710c0252edbe8`。直接指定のSTEP放物線・双曲線で座標点を優先し、既存の距離許容値を超える範囲外・曲線外の端点を拒否。双曲線の辺の向きも別に照合。Linux STEP取り込み96件合格・既存3件無視。新しい向きの16ケースは有効8件・矛盾8件を区別。fmtと必須CI範囲のローカルClippy合格（#2231を一時適用・復元）。#2296/#2303との生産コードの組合せは競合なし、共有テストの追記部分だけ統合時に調整。Windows未検証、main未統合。
- V3の符号付き出力の別名保存→再読込、選択した出力だけの計算、表示順と配線順の区別を実ライブラリに統合して検証。Linuxの複数出力関連22件が合格。ただしUIには未統合で、別途ネガティブケースの本体試験を残す。
- 保存・再読込後の箱が明確に離れている場合のBoolean簡略化をネイティブ検証中。箱の実形状だけで判定する候補。接触・曲面・一般B-repには広げず、速度やWindowsの結果は未確認。#2307の必須CIは従来のmain Clippy指摘で停止。

### 16:25 日本時間：ファイル選択を開いたときのケージ変形を保護

- [Draft #2309](https://github.com/07egta/NODES/pull/2309) `96815402bae9ff4d66be3b389dce79ee2bfe9750`。ケージ操作中にファイル選択を開いたとき、未確定の変形だけを取り消す。確定済みの形状・頂点選択を保持し、Escで選択画面を閉じたあとも元のリリースでは確定させない。Linux実アプリ関連20件、fmtと必須CI範囲のローカルClippy合格（#2231のみ一時適用・復元）。実アプリテストは個人の復旧先に書かないよう、一時プロファイルの子プロセスで実行。単独のEscは別修正、Windows未検証、main未統合。
- Linuxの比較実験では、形状で証明できる明確に離れた直方体同士の積演算が3回ともばらつき・順序基準に合格し、中央値約2.3〜2.7 msから約0.03 ms。実験対象は保存・再読込に相当するPortable入力。差演算は同じ基準を3回すべて満たさなかったため、本番候補で広げるのは積演算だけ。一般の曲面やアプリ全体の数字ではなく、本番候補の診断・取消・再実行を確認中。
- [#2308](https://github.com/07egta/NODES/pull/2308) の必須CIは既存mainのClippy指摘のみで停止、Windowsスキップ。保護キューはmainの成功チェック待ち。

### 16:34 日本時間：明確に離れた直方体の積演算を限定的に高速化

- [Draft #2310](https://github.com/07egta/NODES/pull/2310) `649deef2006c02c7fe6af81347dfcf73b4a33b92`。保存後に面の由来情報がない場合も、閉じた6面の外向き直方体で、既存の許容距離を超えて離れていると実形状で確かめられる積演算だけ、メッシュ化と重なりのサンプリングを省く。接触・微小な隙間・曲面・許容差つき入力は従来経路を使用。差・和・最終の立体有無判定は従来どおり。Linux 9件（向きの入れ替え、履歴、診断、取消後の再試行を含む）・fmt・必須CIと同範囲のローカルClippy合格（#2231を一時適用・復元）。
- 約2.3〜2.7 ms→約0.03 msは#2297ベースの同一実行ファイル比較。main版は前処理の一部が異なり、製品コミット自体は未計時。一般形状・アプリ全体の性能値ではない。
- [Draft #2307](https://github.com/07egta/NODES/pull/2307) をテストのみ `3a8601c3e6d864af57060e220e0ff321893c0d10` に更新。グラフの実UIテストは個人の設定・復旧先に書き込まないよう、一時プロファイルの子プロセスで動かす。実アプリ2件、およびfmt・ローカル必須CI範囲のClippy合格。本体挙動は変更なし。
- [#2309](https://github.com/07egta/NODES/pull/2309) の必須CIは既存のmain Clippy指摘のみで止まり、Windowsスキップ。保護キューはmainの成功チェック待ち。mainへの統合なし。

### 16:43 日本時間：3件のSTEP修正を組み合わせて検証

- [#2296](https://github.com/07egta/NODES/pull/2296)・[#2303](https://github.com/07egta/NODES/pull/2303)・[#2308](https://github.com/07egta/NODES/pull/2308) を合成したLinux実取り込みでは、101件合格・失敗0件・既存の手動確認3件スキップ。影響対象8件の結果と、入力表面からの誤差・並列読み込みの処理上限の試験も確認。生産コードの合成は競合なし、テスト追記の衝突は両方を保持。合成はローカルのみで、保護ブランチやGitHubの必須チェックには代わらない。
- V3実ライブラリの複数出力テスト26件が合格。別名保存と再読込、符号付き配線順、要求した出力だけの評価、V1/V2をV3専用の読み取り画面へ入れないこと、不正な再読込で開いていた作品と元のファイルを変えないことを確認。画面と明示CLIは別に検証中。従来V1/V2の外部統合テストは次の対象。
- [#2310](https://github.com/07egta/NODES/pull/2310) と更新後の [#2307](https://github.com/07egta/NODES/pull/2307) の必須Linux CIは既存mainのClippy指摘のみで停止し、Windowsはスキップ。保護キューはmainの成功チェック待ち。

### 16:48 日本時間：mainと同じ前処理を残したBoolean計測

- [Draft #2310](https://github.com/07egta/NODES/pull/2310) と同じmainベースの処理に計測用切替を加え、Linuxの3プロセスで各96組を比較。離れた直方体の積演算では実際に早期帰還し、メッシュ化を回避。接する形状、曲面、既存認定直方体は従来の分岐と一致し、明確に重なる対照は入れ替え両方向で100 mm³を保持。
- 対象の処理中央値は従来約2.26〜2.34 ms、新経路約0.037〜0.041 ms。ただし、事前に決めたばらつき・測定順の基準に達したのは3回中1回。速度値は参考にとどめ、正しさの確認と分ける。新経路の適用対象は広げず、他の形状・Windows・アプリ全体への速度主張はしない。

### 16:53 日本時間：V3の接続確認画面と旧画面の回帰検証

- main `f93ed85618167e61418785838eb4047b034923ec` を基にしたLinuxの実アプリテスト2件が合格。V3専用の読み取り画面でノードをクリックすると、符号付き出力が −1、主出力、+1 の順に表示され、それぞれの配線先を確認できる。開いた元ファイルのバイトと同じフォルダの内容は不変。通常エディターには組み込んでいない。
- 同じテスト実行ファイル（SHA-256 `64bd9f75ee3a55b9b3d7f34a66ea66f8d6967a08ffce31922d82eaa6ea40b63c`）で、従来の読み取り画面23件も合格。既存のV1/V2の開き方とキーボード評価を含む。V1/V2の外部保存・復旧テスト、明示CLIの起動、Windows実機は別途確認。GitHubの本体PRとmainへの反映はまだ行っていない。
- 保護キューは既存mainの必須CIが成功しておらず保留。日本語入力中のEscで作品プロパティが閉じる問題の修正と、STEPの単一3Dラッパー付き明示トリムを個別に検証中。

### 16:58 日本時間：作品名の日本語変換中にEscで閉じる不具合を修正

- [Draft #2311](https://github.com/07egta/NODES/pull/2311) の `d10580f4c28c7b5363aa4c948e14f727b95031fc` は exact main `f93ed85618167e61418785838eb4047b034923ec` に対する1ファイル変更。変換Escや空の確定と同時のEscでは編集途中の名前を保持し、押し直した通常のEscだけで閉じる。Enterで確定しても勝手に作品名を適用しない。
- Linuxの実アプリ5件が合格（変換操作2件、既存の適用・Undo/Redo・保存を含む）。fmtとローカル必須CI範囲のClippyも合格。既存main警告に対する #2231 の一時差分は復元済みでこのPRに含まない。Windows実機と必須CIは未確認。main変更なし。

### 17:04 日本時間：旧形式の保存互換と読み取り専用画面の追加検証

- Linuxの実製品ライブラリを使う既存V1/V2の外部テスト2組、合計12件合格。V1を無改変で読みV2コピーへ移行、V2の配線順と入力値、バックアップ、壊れた読み込みと古い編集による上書き拒否を確認。同じビルドのLinux実行ファイルで従来・新規の起動引数エラーの案内が正しいことを確認。専用の一時プロファイルへの既存エラーログ以外は書き込まず、画面付きのOS起動確認とは別。
- V3ビューアーの表示は全配線を複製せず、元の読み取り専用配線への番号を保持する候補を作成。実eguiと既存V3ライブラリを使った分離テスト16件合格（新しい配線順・非同期読込・同じ長さに外部差し替えされたファイルの保護を含む）。候補を含む製品全体のビルド、Windows、性能値、GitHub反映は未確認。
- [Draft #2311](https://github.com/07egta/NODES/pull/2311) の必須Checkは既存mainのClippy指摘のみで停止、Windowsはスキップ。保護キューは既存mainの必須Check待ち。main変更なし。

### 17:10 日本時間：STEPの3Dラッパー付き切り取り範囲を検証

- 放物線・双曲線の明示的な切り取りが1段の3D優先ラッパーに入ると、範囲外の端点を旧コードが読み込むことをLinuxで2件再現。修正後は不正な範囲と向きを拒否し、正しい曲線は面数・辺数・頂点数・面積を保持。PCURVE優先や入れ子は変更しない。
- 既存STEP修正との合成版では103件合格・0件失敗・既存の手動確認3件見送り。同一合成バイナリーSHA-256 `55b9acfa2145dac1b7fabf061711d8a30bfc4ff10d2c7780983a5c8f4411da28`。#2308単体に当該3ファイルだけの差分を載せた版は次に別途検証。未公開でmain未統合。

### 17:15 日本時間：直接モデリングをEscの長押しで終了しないよう修正

- [Draft #2312](https://github.com/07egta/NODES/pull/2312) `5f412039cd676af2b4471325089bc604cb39c7ec` はexact main `f93ed85618167e61418785838eb4047b034923ec` に対する1ファイル変更。変換を取り消したEscを押し続けても、直接モデリングの点・入力・編集中の形状が残る。離して押し直したEscだけで通常のキャンセルになる。
- Linuxの実アプリ15件が合格。fmtとローカル必須CI範囲のClippy合格（既存のmain警告に対する一時差分 #2231 は復元し、PRに含めない）。GitHub必須Check、Windowsの実機入力とmainへの統合は未確認。
- 保存して切り替える途中の形状ドロップは既存 [#2250](https://github.com/07egta/NODES/pull/2250) と重複しているため新PRを作らない。現在のmainにその既存差分を載せた検証版に、実際の日本語名Save As画面・同時ドロップ・保存の読み返しだけを追加して別途検証する。

### 17:23 日本時間：STEPの切り取り修正を既存Draftに更新

- 3Dラッパー付きの明示トリムを尊重する修正を [Draft #2308](https://github.com/07egta/NODES/pull/2308) に反映。`801b52a43680c95b94f2f76fb38710c0252edbe8` から `23d909257aa6442b6968951960e7bd5ee4c93913` への非強制更新。追加差分はgeomとテスト2ファイルだけで、PR全体は従来の7ファイル。PCURVE優先と入れ子は従来経路。
- #2308単体のLinux試験は98件合格、失敗0、既存の手動3件見送り。fmtと必須CI範囲のローカルClippy合格。既存のClippy警告への一時差分 #2231 は復元済み。17:10の合成版103件とは別の結果。Windows・GitHub必須Check・main統合はこれから。
- [Draft #2312](https://github.com/07egta/NODES/pull/2312) のCheckは既存mainのClippy指摘で停止し、Windowsスキップ。保護キューは既存mainの必須Check待ちで、main変更なし。

### 17:28 日本時間：V3候補を実アプリと実ライブラリで確認

- Linuxで統合候補を実際にビルド。新しい読み取り専用ビューアー4件、複数出力ライブラリ27件、従来ビューアー23件、通常の作品を開く試験1件が合格、失敗0。外部で同じ長さの作品に差し替えてから閲覧を閉じても、新しい作品とバックアップに書き戻さないことを確認した。
- 新旧画面を同じLinux実アプリ試験バイナリーで比較。アプリSHA-256 `c0fac505bd73ed4c615243b2f6cdee55a9257d2847086db03c589ffccc77f7e7`、ライブラリ `179184451ea59137c6348a449a66504942a3e1aa0aef336db91340a505836e6b`。V3は明示フラグの読み取り専用画面。既存エディターの自動移行や書き戻しをしない。
- この最終組合せの厳格Clippy、Windows実機、配布版の正常起動は未検証。GitHub本体ブランチへの反映はまだ行っていない。

### 17:33 日本時間：CPU固定で離れた直方体の積演算を再計測

- [Draft #2310](https://github.com/07egta/NODES/pull/2310) の経路を調べる計測用Linuxバイナリー（SHA-256 `46ec8de6c4bfefc4144175d5e9c702f4030b29cc2e365144ffd379fffa34b492`）をCPU 8に固定し、3プロセス×各96組で同一コード・入力・測定順の比較。離れたPortable直方体の積演算は中央値約 **2.19〜2.29 ms → 0.040〜0.047 ms**、事前基準は3回すべて通過。固定前の1/3とは別実験。
- 両向きで早期終了を確認し、重なる対照は100 mm³を保持。接触、既存認定直方体、曲面は事前基準で有意な改善なし。CPUは占有保証なし。計測用の切替を含む限定形状の結果で、製品全体やWindowsの高速化ではない。ソース差分は増やさずDraft本文に追記。
- #2308、#2312のGitHub Checkは既存mainの同じClippy指摘で停止、Windowsスキップ。main・保護設定は未変更。

### 17:42 日本時間：V3の読み取り専用ビューアーをDraftに反映

- [Draft #2318](https://github.com/07egta/NODES/pull/2318) `6c369fd440e538b333b516d3a729f8a870569679`、tree `cfacc656b5f8568ced4aa2849e8725fc0b3cff03`。exact main `f93ed85618167e61418785838eb4047b034923ec` に対する1コミット・10ファイル。V3を明示フラグで読み取り専用表示し、通常エディターや従来の起動・編集は変えない。
- 17:28のLinux実アプリ／ライブラリ55件合格に加え、同じ最終ソースのfmt、必須CIと同範囲のローカルClippyが合格。既存警告への一時差分 #2231 は復元済み。Windows実機・配布版・GitHub必須Check・main統合は未確認。
- 既存 [#2250](https://github.com/07egta/NODES/pull/2250) の合成候補では、保存前のSTL追加は防げたが、保存ボタンを模したテストで移動完了の確認が取れず全体は未合格。Save Asの入力と受理を区別するテストに絞って確認し、重複PRを作らない。

### 17:49 日本時間：保存前に誤って入るSTLを再検証

- 旧動作では「名前を付けて保存」の背後でSTLのノードが増えることを、Linuxの実アプリで再現。[#2250](https://github.com/07egta/NODES/pull/2250) の既存修正を現行mainに載せ、ファイル名欄のEnter・Escや「戻る」と同じフレームのSTLは取り込まず、保存した日本語名の作品に余分なノードがないことを開き直して確認した。
- Linux合成版21件合格・失敗0。通常の複数ファイルドロップ、復旧、3DM書き出し系の対照を含む。既存Draft本文に追記し、古いheadやmainは変更していない。Windowsと必須CIは別途。
- #2318のGitHub Checkは既存mainのClippy指摘で停止、Windowsはスキップ。ローカル最終Clippyとの差は既存警告用の一時差分であり、その差分はPRに含まれない。

### 17:52 日本時間：共有データを参照する数値ラベルの表示処理

- exact main `f93ed85618167e61418785838eb4047b034923ec` ベース。キャンバスが同じ出力を参照する数値ラベルを何度も整形しないよう、描画1回内だけ要約を共有する候補を作成。描画の対象外・中断された評価・値の差し替えを含むLinuxの描画系3件と、別の1万ノード操作1件が合格。ローカルClippyは既存警告用の一時差分を復元済み。
- 64ラベル・2万枝のラベル整形だけをCPU固定の独立3プロセスで測定。枝に値が多い場合は12.90–13.07 msから0.017–0.020 ms、空枝が多い場合は8.59–9.07 msから0.035–0.038 ms。各試行で表示一致を確認。非共有の単一数値は安定した改善なし。FPS、アプリ全体、GPU、Windowsの測定ではない。
- 変更はローカルに保存（キャンバス差分SHA-256 `0940fa3647c71323984c6cb7528c5b2d449f05baaea9bbcf6bb45ff72ab42a58`）。必須CI復旧を優先し、新規PRなし。17:48の保護キューはexact mainのCheck未合格で停止、#2231はLinux中断・Windows未実行で、今回もマージなし。

### 17:55 日本時間：STEPのトリム指定を再現・検証

- 重み付き二次曲線で、座標とパラメーターが一致していても古い端点との矛盾を見逃し、シートが約7.27 mm²に広がるケースを再現。端点を独立に確かめられる単調な単一スパンに限定して修正。座標だけの指定などは従来経路を維持。対応する全STEP形式を広げたわけではない。
- 候補差分SHA-256 `3817785249ec53622f39bfe4dec5d319a085212f14d77322070ae0f12be7af92`。合成したLinuxカーネルでは104件成功、0失敗、既存3件無視。通常のSTEP書き出しは今回の二重指定を生成しないため、専用フィクスチャで確認した。
- 次は [#2303](https://github.com/07egta/NODES/pull/2303) の正確なhead `fdad7dcca4bcafb71c862948ccf170dc4c3e209c` にだけ載せ、他のSTEP変更なしで再検証。PR本体・main・必須CIは変更なし。

### 18:00 日本時間：Booleanの競合解消をLinuxで検証

- [#2297](https://github.com/07egta/NODES/pull/2297) と [#2310](https://github.com/07egta/NODES/pull/2310) が同じ早期判定を変更していたため、履歴・メッシュ準備を遅らせる変更と、正確に離れたPortable直方体の積を省略する変更をローカルで合成した。差・和の適用対象は増やしていない。
- exact main `f93ed85618167e61418785838eb4047b034923ec` ベースの合成バイナリSHA-256 `66ed4e2944a51c1569499a06a35f46ccf54d76ee6aa3616046ae34872765564b` で42件合格・失敗0。重なりは両順序で100 mm³の閉じた立体、面・稜線の履歴も有効。接触・薄肉・既存経路・中断を対照に含めた。合成後の新しい速度測定やWindowsの確認ではない。
- #2310のDraft本文に反映。PRのheadとmainは変更していない。保護キューはexact mainの必須Check未合格で停止中。先に片方が正規手順で入った時点で、もう片方をその版に合わせ、同じテストと必須CIを再確認する。

### 18:12 日本時間：STEPの修正を既存Draftに反映

- [#2303](https://github.com/07egta/NODES/pull/2303) に単調な有理二次曲線の限定修正を追加。head `c9fbc7a4e9b730a9130d3c819cf9a58997425657`、tree `5ccc493cbc9f8ffe9155ac4ce687f95825205ed8`。旧headとの差分は実装1・テスト1・専用データ6。PR全体の対象は既存データを含め9ファイル。
- 他のSTEP変更を含まないLinux単体で96件合格、失敗0、既存3件無視。fmtと必須CI相当Clippyがローカルで合格。既存警告用の一時差分 #2231 は復元済み。必須Check 50263759204は開始を確認、Windowsとmain統合は未確認。
- 通常の別名保存では、確認中に同じ長さの別ファイルへ差し替えると上書きしてしまうことをLinuxの実アプリで再現。修正候補は差し替えと新規名の競合テスト2件に合格したが、既存ダイアログ試験4件が旧イベントや無効な入力データを前提にしていた。そこを更新して再検証中で、まだ公開していない。

### 18:22 日本時間：グループ名の日本語入力と必須CI

- グループ名欄をクリックしただけで標準の右クリックメニューが閉じる問題を再現。グループ内の編集を続けられるようにし、外側クリック・色選択・既存アクションは閉じる動作を維持した。Linuxの実UI経由で、IME変換中の文字を確定するまで作品に出さず、ESCや作品切替後の古い入力が新しいグループへ入らないことを確認した。
- ローカル候補差分SHA-256 `81e1a1e642eae8337af7363f72598ab95097f66d0d8af698becf1eb98d346eff`、Linuxテスト3件合格・失敗0。Windows実機・キー長押し・説明欄は未確認。より広いメニュー全体の対応とはせず、説明欄を調べてから公開する。
- #2303 head `c9fbc7a4e9b730a9130d3c819cf9a58997425657` の必須Check 50263759204は既存の `clippy::needless_bool` 1件で停止、Windows未実行。18:17 JSTの保護キューもexact mainの必須Check未合格で停止。mainへのマージなし。

### 18:33 日本時間：別名保存で確認後の変更を保護

- 確認中に保存先が同じ長さの別作品へ変わると、旧版は実際のダイアログ操作でも上書きした。表示した確認と保存直前の内容を突き合わせ、変化・新規ファイルの競合・編集中の元ファイルの不一致では保存せず、元データとバックアップを残す。
- [Draft #2319](https://github.com/07egta/NODES/pull/2319) head `5ddabe514b7353d00d8ce7e90721bbc99480eea1`、tree `35f02033e9626237844def2fa4ca2cfc5981777f`、exact mainベースから1コミット・6ファイル。Linux単体45件合格・失敗0（うちダイアログ27）、整形確認済み。Check 50267322392は開始を確認。Windows実機、ローカルClippy、main統合は未確認。
- #2292は「コピーを保存」の既存ファイル用で別確認。対象ファイルが一部重なるため、後に入る側を最新mainに合わせて、どちらの確認も再試験する。保護キューと必須CIは維持。

### 18:51 日本時間：符号付きリスト出力のプレビュー

- 明示的な `--preview-native-list-item PROJECT.morph` モードで、出力を選ぶだけでは計算せず、「値を確認」を押したときだけ選択した1出力の保存済み数値を表示する。接続情報だけのモードと通常起動は従来どおり。Linuxの実UI試験5件、数値ヘルパーの試験5件がそれぞれ合格。作品ファイルは変更しない。公開・Windows実機は未確認。
- #2319は既存警告回避の一時差分を復元したうえで、ローカルの厳格Clippy合格を確認。GitHub必須Check 50267322392は既存 `clippy::needless_bool` で停止しWindows未実行。保護キューは停止のまま。main変更なし。

### 19:01 日本時間：グループ入力と二つの保存経路

- [Draft #2320](https://github.com/07egta/NODES/pull/2320) head `931c4be028d9d691efcbfed52eefce0930921688`。名前・説明欄の日本語変換は確定時だけ反映し、通常の改行と色選択後の閉じる動作を維持。Linux実UI5件合格、Windows実機・必須CI未確認。
- #2319と#2292のピン留めされた合成版はLinux 52件合格。確認と書き込みを別経路として維持した。公開ヘッドとmainは変更せず、先に片方が入った場合はその時点のmainに合わせて再確認する。

### 19:23 日本時間：直接指定の放物線トリム

- 旧実装では、STEPの放物線に短いパラメータ範囲を指定し、端点との不一致を残すと、元の面積約2.67 mm²で取り込まれることを再現。修正後は不一致を拒否し、形状と端点が一致する狭い面は取り込める。直接指定の単一パラメータに限定し、角度単位による換算はしない。
- [Draft #2308](https://github.com/07egta/NODES/pull/2308) head `9dcd672dd8e8e827322a4d8e6ad3e3189d5499e7`。LinuxのSTEP単体99件合格・失敗0・既存の無視3。ローカル厳格Clippy合格、既存警告用の一時差分を復元済み。必須CI・Windowsは未確認、mainは変更なし。
- Booleanの局所検証には、許容される1,900 mm³の結合候補が両入力順で通る試験を追加。合成Linux版23件合格。速度計測や公開はしていない。

### 19:42 日本時間：CAD名の変換とSTEPの統合試験

- [Draft #2321](https://github.com/07egta/NODES/pull/2321) head `eaea4145d31131ae9634a88ff0b920ca7214e578`、exact mainベースの1ファイル。変換途中のCAD名が保存対象へ入る不具合を旧版で再現。修正後は実際の属性サブメニューとフォーカス、取消・確定を含むLinux 6件が合格。Windows実機、厳格Clippy、必須CIは未確認。
- #2303と#2308の最新Draftを合わせたLinux STEP試験は102件合格・失敗0・既存の無視3。曲線実装は自動で合成でき、両方の回帰テストを維持した。#2308の本文に結果のみ追記。両head・mainの統合状態は変更なし。

### 19:51 日本時間：Booleanの境界チェックを単独検証

- 他のBoolean Draftを含めず、現行mainに境界チェックの準備を遅らせる変更だけを適用。候補がない経路では準備を省き、必要な経路では一度だけ準備して、従来どおり候補のメッシュ化前に判定する。Linuxの単独バイナリで関連46件合格、失敗0。既存の薄切り・穴・許容差の回帰を含む。速度実測、Windows実機、公開PRは未確認。
- #2321の必須Check 50278416099は既存Clippy警告で停止し、Windows未実行。19:48 JSTのマージキューも現行mainの必須Check未合格で停止。main・保護設定は変更していない。

### 20:02 日本時間：新規コピー先の競合で上書きしない

- 旧版では「作品コピーを保存」で空いている名前を選んだ後、別作品が同じ場所に作られると、確認なしに上書きした。修正後は競合時に保存を拒否し、相手の作品・作業中の原本・復旧ファイルと編集中の状態を維持した。
- [Draft #2292](https://github.com/07egta/NODES/pull/2292) に追記。head `943c0a2bcbac5271f4082008717ebee41826ea9f`、現行mainベースの2コミット・3ファイル。LinuxのCopy試験7件合格・失敗0。同一ハッシュの検証済みソースを掲載。通常の別名保存の #2319 とは別対応。Windows・必須CIは未確認、main変更なし。

### 21:10 日本時間：保存の統合検証と、曲線・レイヤーの再現

- 現行main `f93ed85618167e61418785838eb4047b034923ec` 上で [#2292](https://github.com/07egta/NODES/pull/2292) `943c0a2bcbac5271f4082008717ebee41826ea9f` と [#2319](https://github.com/07egta/NODES/pull/2319) `5ddabe514b7353d00d8ce7e90721bbc99480eea1` を組み合わせた。Linuxの異なるテスト53件合格、失敗0。選択後の新規ファイル競合、別名保存、編集状態、復旧を確認。対象7ファイル前後同一、バイナリ SHA-256 `6cb9de16ee319e609a590d9b015e48d3a79448f7bf82b0c6a8fdda76cb2c3fd9`。Windowsと必須CIは未合格。main・Draft headは変更していない。
- STEP双曲線で、端点と矛盾する短い範囲が指定されていても、旧版が広い面（3.908984 mm²）として取り込むことを再現。両者が一致する広い面と狭い面は旧版でも取り込める。修正版は未検証。
- レイヤーは検索で切り替えた後や階層移動の後に、別レイヤーの名前が入ることを旧版の実UIで3件再現。新規作成名の下書き保持は旧版でも合格。修正版と既存CIゲートは引き続き検証中。

### 21:21 日本時間：レイヤーの誤変更防止と複数出力の保存検証

- [Draft #2322](https://github.com/07egta/NODES/pull/2322) `b632bad62de1f3d74ae935b16171525854582d9d`。検索や階層移動、同じ親への移動の後は、実際に選ばれた単一レイヤーの名前・色を表示する。選択解除でも新規レイヤー名の下書きを保持。旧版の誤変更3件と中間案の下書き消失1件を実UIで再現し、修正版はLinux 12件合格。整形確認済み。Windows・必須CIは未確認、main変更なし。
- #2318の同一head `6c369fd440e538b333b516d3a729f8a870569679` にテストを追加したローカル版でLinux 7件合格。別ノードが同じ出力番号を持つ場合も、保存・再読込後に接続順と参照先を維持し、片方の無効な接続を他方の番号で代用しないと確認。機能追加や既定モード変更はなく、テストはまだDraft本体へ反映していない。

### 21:41 日本時間：双曲線の範囲検証とコピー保存のクリック試験

- [Draft #2308](https://github.com/07egta/NODES/pull/2308) を `fd72ba0bb2664a78a295916d2d72a2fa6abab07d` に更新。直接指定の単一パラメータを使うSTEP双曲線で、端点と矛盾する狭い範囲を広い面として取り込む問題を修正。端点と一致する形状は従来どおり読める。Linuxは単体100件、[#2303](https://github.com/07egta/NODES/pull/2303) との統合版103件合格、いずれも失敗0・既存の無視3。ローカルのルートパッケージClippyは既存の警告を一時補正した検証コピーで合格し、補正は復元済み。Windows・必須CI未確認、main変更なし。
- #2292のローカル版はLinux 8件合格。既存コピー先の実際のボタン操作で、押しただけでは書き込まず、離して確定すると旧版のバックアップを残し、新版を開き直せることを確認。追加はテストのみで、Draft本体は未更新。
- #2322の必須Checkは既存CLI警告でLinux失敗、Windows未実行。マージにはその解消が必要。

### 22:01 日本時間：Booleanの速度は改善を確認できず、採用を見送り

- 同一main `f93ed85618167e61418785838eb4047b034923ec` から、変更の有無だけを変えたLinuxの最適化ビルドを比較。計測用コードを含む別試験では、離れた立方体を差し引く4サイズ・両入力順で、形状と履歴を維持しながら72〜4,608点の準備走査を省けた。
- 計測用コードを含まない版では、4サイズ×両入力順の8条件（各8ペア）で中央値が速かったのは2条件のみ。中央値は5.72%遅いケースから3.75%速いケースまで混在。比較用の2条件もおおむね同等でばらつきがある。この環境・離れた形状での予備計測で、一般的な高速化や性能低下の結論は出さない。速度目的では採用せず、次は走査以外の実行時間を切り分ける。
- 変更なしバイナリSHA-256 `791059366d8cb0ce9fabcd6d78f46e5c86ba3385b0ef000f2d7f5ae743834bfc`、候補 `8d11f4d5f268c727770b0e486fc99c1a3010a739e7765d75f0bc7e2468c77007`。製品コード、公開PR、main、保護設定は変更していない。

### 22:10 日本時間：配線の符号ラベルとSTEPの配置再現

- V3の閲覧画面で下流の接続行に `-1 [ID 2]` と `+1 [ID 1]` を表示し、元の番号と配線順を保持。旧版の番号だけの表示を実UIで再現し、更新後の閲覧画面を含むLinux 4件が合格。通常の出力、ファイル内容、通常起動は変更なし。[Draft #2318](https://github.com/07egta/NODES/pull/2318) head `9e3d6e64fbfb2ef500c0915b7640fe6f8cadf8cb` に追加。Windows・必須CIは未確認、main変更なし。
- STEPの配置で、明示したY方向がほぼ同一平面にあっても微小な正・負の成分から向きを区別できるケースが、旧版では両方とも欠落するのを再現。成分が完全にゼロの配置は拒否する対照も確認。修正は検証中で、配置全般の許容差を緩めるものではない。

### 22:21 日本時間：STEPの配置修正と、一部を読めない復旧先の再現

- [Draft #2323](https://github.com/07egta/NODES/pull/2323) head `c642036534efdc45934263ad381c322987417062`。明示された直交座標軸の組み合わせに限り、打ち消し誤差なしで読める微小な方向成分の正負を使い、正・反転の両方の配置を保持する。成分がゼロの場合の拒否、一般の斜め軸や省略時の許容範囲は変えない。Linux STEP 94件合格、失敗0・既存の無視3。Windows、必須CI、他のSTEP修正との統合実行は未確認。main変更なし。
- Linuxの実際のアクセス拒否で、別の正常な復旧候補が起動時のUIから消えることを再現。復旧の実データと開いた作品は残っていた。読み取れる候補は表示し、確認できないものがあることを通知する修正を別のローカル版で検証中。

### 22:31 日本時間：起動時の復旧候補とCADプロパティ欄

- [Draft #2324](https://github.com/07egta/NODES/pull/2324) head `0b4dfc6cc3da36dcc57fae1c16bf2ec7b95f7515`。一部の候補が読み取れなくても、読み取れる復旧候補は表示し、別途警告する。元の作品・復旧ファイルは変更せず、開くときのチェックも維持。実際のアクセス拒否を含む起動4件と、関連する編集状態・別プロセス復旧8件がLinuxで合格。Windows・必須CIは未確認。
- CADプロパティ欄のローカル候補では、選んだ形状を読み解く処理を1回の表示につき2回から1回へ削減。座標変換の回数と失敗時の表示は変えず、正常な形状・不正な形状・無効な変換で結果と保存データが変わらないことを確認。ライブラリ2件、アプリ10件合格。処理時間は未計測、公開未反映。
- #2323の必須CheckはLinuxで既存CLI警告により停止し、Windows未実行。mainは未変更。

### 22:51 日本時間：CADプロパティの形状読み込みを1回に削減

- [Draft #2325](https://github.com/07egta/NODES/pull/2325) head `37a0c580f146d8a09895cb1facb39888d6b7d0e3`。CADプロパティ表示で同じ形状を2回デコードしていた処理を1回にした。ワールド座標への変換回数、正常・不正形状の応答、表示と保存バイト列を維持。Linuxでライブラリ2件、アプリ10件が合格。
- 約1.8万三角形の同じメッシュに対し、Linuxの同一最適化テスト実行ファイルで旧・新を交互に31ペアずつ3回計測。中央値は旧14.522〜14.747 ms、新7.286〜7.531 ms。形状情報取得だけの計測で、リリース版全体のフレーム時間やWindowsの測定ではない。計測用コードはDraftに含めない。必須CI・Windows未確認、main変更なし。
- 別件のSTEP斜め押し出しは、正本の実行で基準例・対象例とも警告なしで2 mm²の面を読み込めた。平面を厳密に延長する既存処理が働くため、想定していた欠損は再現せず、修正を加えない。

### 23:06 日本時間：STEPの円錐面とキーボード案内を検証

- 円錐の軸が同じ向きのまま頂点の反対側を使う正しい STEP 面で、旧版が面を取り込めず、単一面のファイルではボディが失われることを Linux で再現。上側の円錐面と、軸を反転して同じ位置を表した下側の面は、同じ試験で面積・境界・法線の対照を通過。規格の符号付き半径を使う限定修正はローカル検証待ち。オフセットや頂点をまたぐ面には広げない。
- コマンドパレットが、実際にはノード検索に割り当てられた `?` をキーボードヘルプのキーとしても案内していた。誤った案内だけを外すローカル候補で、Linux のヘルプ3件、パレット16件、アプリのショートカット10件が合格（計測用1件は未実行）。キーの動作自体は変更せず、公開・Windows確認は未実施。
- #2303、#2308、#2323 を開発版で組み合わせた STEP 回帰は Linux 104件合格、失敗0、既存の無視3。#2325 の Linux GUI バイナリ向け Clippy も合格。一方 [GitHubの必須Check](https://github.com/07egta/NODES/actions/runs/50308992771) は既存のCLI警告で停止し Windows 未実行。main、保護設定、PRの状態は変更なし。

### 23:17 日本時間：操作盤の保存上限とSTEP円錐面の修正

- [Draft #2326](https://github.com/07egta/NODES/pull/2326) head `127395cc7d43428d2a9078f00fbb87136bd84d05`。1,024件の操作盤登録から、旧版のチェックボックスで1,025件目を追加できることを再現。修正版は既存の解除・上限内での再登録を妨げず、超過分だけ拒否。実際の手動保存→再読込とチェックサム付き復旧ファイルの書込→再読込を確認。Linux 対象1件、操作盤7件、保存・編集状態7件で計15件合格、失敗0。周期自動保存やWindows実機は未検証。
- [Draft #2327](https://github.com/07egta/NODES/pull/2327) head `c6a5f02716086a1ba479253444040f7a997f3e37`。直接記述された円錐面に限り、境界全体が頂点の反対側にあると判定できる場合に、該当する側の面を復元。1面・4辺・4頂点の開いた面が警告なく読み込め、位置・面積・外向き法線を対照と照合。既存の正側・軸反転・オフセット・包まれた面の処理を保ち、頂点をまたぐ面には拡張しない。Linux STEP 94件合格、失敗0、既存のスキップ3。
- 両Draftの必須CIは確認中。mainには入れていない。次はV3の保存・再読込後の符号付き出力を、実際に保存された配線で評価する独立テストを検証する。通常起動・UIでのV3評価機能はまだ対象外。

### 23:29 日本時間：符号付き2出力を保存・再読込後に検証

- [Draft #2318](https://github.com/07egta/NODES/pull/2318) の正確な先端 `9e3d6e64fbfb2ef500c0915b7640fe6f8cadf8cb` に、ローカル専用の試験を追加。V3で保存した List Item の −1・＋1 の配線を読み直し、別々の下流ノードに正しい値が届くことを確認。片方だけを要求したときは他方を評価せず、別コピーに配線変更を保存して開き直すと右側の結果が変更した配線を反映する。元ファイルと再読込対象のバイト列は評価で変化しない。Linux評価器の13件合格。試験の接続コードは通常アプリやCLIには未搭載。次はパスの異なる枝を誤って結ばないよう、旧方式の枝照合を分離してから接続する。
- #2326・#2327の必須Checkは別箇所の既存CLI Clippy警告でLinuxが停止、Windows未実行。実際のキュー [50314507281](https://github.com/07egta/NODES/actions/runs/50314507281/job/155200985666) も必須のmain検証が不合格のためHOLD。#2231の以前のログでは、全ターゲット試験約25分47秒、カーネル試験約16分33秒の後、リリースビルドを約12分46秒でタイムアウト中断。ビルドに必要な総時間は測定できていない。mainと保護設定に変更なし。
- 複数選択の共通属性欄では、閉じ切った状態でも属性行を集計していた。ローカル修正で閉じた状態の集計を0回にし、実際に開くと従来の内容を表示することを確認。無効な選択IDと重複したIDの扱い、グラフの非変更を含むLinux GUI 6件合格。閉じる途中のアニメーションやWindows、処理時間の短縮は未確認。コードは作業環境に保存し、新規Draftは作っていない。

### 23:39 日本時間：メモの貼り付け後も保存できる状態を維持

- [Draft #2328](https://github.com/07egta/NODES/pull/2328) head `c48f4e7dd6a12ed22ff9d2a8bd4545d3c0b114ba`。短い貼り付けで不可視のNULが本文に残り、保存時の検証を通れなくなる状態を、実際のメモ編集欄で再現。修正後は該当文字だけを除き、日本語・改行・既存のUTF-8バイト上限を維持。通常の保存処理と再読込、復旧ファイルの書込と再読込を確認し、Linux GUI 6件合格。ネイティブのWindowsクリップボードや定期自動保存の試験ではない。
- V3の複数出力では、必要な配線だけを既存の評価器に渡す限定プランと、枝パスが異なる場合に値を混ぜない旧照合を、ローカルの試験用組み合わせとして用意。通常起動・CLI・編集画面の評価経路はまだ変更していない。
- STEPの有理曲面では、同じ形を表す全重みを一律に小さくしたときだけ、四分の一円柱の接線2本と法線が非有限値になることを旧版で再現。曲面の点は正しく、公開インポーターは警告なしで1ボディを返したため、「読込失敗」ではない。通常の重みと8倍にした対照では形と導関数が一致。共通の極小倍率だけを安全に正規化する修正は検証中。mainは未変更。

### 23:49 日本時間：STEPの極小重みとV3の限定評価経路

- [Draft #2329](https://github.com/07egta/NODES/pull/2329) head `d6c3b5ddbf2de4b2960c09d4bf3f7d1c7180c964`。STEP有理Bスプライン面で、全重みが一様に極小かつ相対差が広すぎない場合だけ2のべき乗で共通倍率を調整。四分の一円柱の点・接線・法線・面積・境界を照合し、通常・8倍・極小の各対照を含むLinux STEP 94件合格、失敗0、既存のスキップ3。旧版でも公開読込は成功しており、修正対象は接線・法線。再書き出し、最近点検索、Windows実機は未確認。#2303・#2308・#2323 の既試験組み合わせに #2327・#2329 を加えた差分は適用可能、統合試験は未実施。
- V3は、保存された枝パスを維持しながら数値・List Item・リルートの限定評価を行うライブラリ試作を、既存の型・入力変換・評価器につないだ。無効・固定済みノードが不要な上流を要求しない対照も用意。通常の編集画面やCLIへは未接続で、試作のネイティブ検証は待機中。
- #2328必須Checkは同じ既存CLIのClippy警告で停止、Windows未実行。[最新確認済みキュー](https://github.com/07egta/NODES/actions/runs/50318270554/job/155214013079) はmainの必須検証が通っていないためHOLD。保護設定・main変更なし。
- CADの「透視」ボタンを実際に押すGUI試験で、正投影では枠内に収まっていた検証形状が、切り替え後に画面下へ切れることを旧版で再現。修正は向きと投影方式を揃えてから表示範囲を調整する方式で、検証中。Windowsや一般のビューポート速度は未測定。

### 23:58 日本時間：透視ボタン、V3限定評価、復旧の片付け

- [Draft #2330](https://github.com/07egta/NODES/pull/2330) head `fb9b721a2084d2d89c29fc5bff2123c2663cccc6`。CADで向きと投影を揃えてから表示範囲を調整。旧版の実ボタン試験では正投影で収まった角が画面外に出たが、修正版で全8角が表示枠に収まった。ワークスペース6、カメラ操作16、投影3のLinux GUI計25件合格。Windows実機や速度は未測定。
- V3の限定ライブラリ評価で、実ファイルに保存した−1・＋1の配線、異なる枝の空結果、無効ノードと固定済みノードの上流を評価しない動作を確認。Linux17件合格。対応は数値・List Item・リルートの範囲のみで、通常の画面は変更していない。明示的な接続先IDだけを評価する読み取りCLIはローカル検証中。
- [Draft #2331](https://github.com/07egta/NODES/pull/2331) head `6cb380d1e86c6215116eea94a2f1051a8c5e400c`。片付け時に本体を削除できなければ対応するチェックサムを残すようにした。実ファイルを使い、一部の削除拒否だけを注入した試験で、残った候補が読み直せ、無関係なファイルを消さないことを確認。Linux保存・復旧14件合格。Windows実機のロック動作は未検証。
- #2330必須CIは既存CLI Clippy警告でLinuxが停止し、Windows未実行。[実際のキュー](https://github.com/07egta/NODES/actions/runs/50320653369/job/155222325927) も必須のmain検証が不合格でHOLD。#2331の必須CIは確認待ち。mainと保護設定は未変更。

### 2026-12-19 00:06 JST — V3 複数出力の読み取り専用 CLI

- 依存 Draft [#2332](https://github.com/07egta/NODES/pull/2332) `4133cf700ff400cca849abc6c1f3aa2d99257fd5`。V3 読込の Draft #2318 を土台とし、Number／List Item／Reroute の範囲で、最大 32 個の出力を安定 ID で指定して評価する。既存の V1/V2、通常の GUI、編集や書き戻しは対象外。
- Linux の実行ファイルを起動するテスト 2 件成功。日本語パスの実ファイルで −1／＋1 の異なる値、片方のみ失敗した場合の成功値の保持、入力のバイト不変・副ファイルなしを確認。関連する Linux ライブラリ 17 件と CLI 単体 7 件も成功。Windows と必須 Check は未確認。main は未変更。

### 2026-12-19 00:12 JST — 操作盤の並べ替え

- [Draft #2333](https://github.com/07egta/NODES/pull/2333) `fb387200ad60ec81a88ddebd87ad6607507bd219`。非表示登録が混じっていても「↑」「↓」で見えている数値行だけが移動する。非表示登録の位置、保存形式、グラフは変更しない。
- 旧版の「↓」で行が動かない操作を再現。修正版は Linux の NODES アプリの画面テスト 8 件合格。上下クリック後、実際の配置順・非表示登録・グラフ不変を確認。Windows 実機と必須 Check は未確認。main は未変更。

### 2026-12-19 00:21 JST — STEP書き出しで曲面の輪郭を保持

- [Draft #2334](https://github.com/07egta/NODES/pull/2334) `b356454fa53ffe8965aa1d9c005285e600ac8db5`。実際の切り詰め後のU/V範囲に輪郭サンプルが入らない場合は元の曲面を保持する。許容差と読込処理は変更しない。
- 旧版の合成曲面では輪郭と切断端が約80.399 µmずれることを再現。LinuxのSTEP出力モジュール7件合格。これは出力前の内部処理の検証で、同じ形状の他CAD往復とWindows実機は未検証。mainは未変更。
- 同じLinuxバイナリの追加読込回帰は93件合格、3件スキップ。同じ合成形状のファイル往復ではなく、既存入力の回帰確認。

### 2026-12-19 00:27 JST — V3の値プレビューに枝の位置を追加

- [Draft #2335](https://github.com/07egta/NODES/pull/2335) `7ba498c8cd3393b51ed0bb2a35dea37dab195bf5`（#2332に依存）。先頭8枝が空でも、値が枝99か100か、枝内の何番目かを返す。従来の最大8件を維持し、V2の形式を変更しない。
- Linuxの実行ファイルで旧版の欠落を再現し、修正版の3件が合格。旧コマンドの出力、元ファイルのバイト不変、不要ファイルなしを確認。通常のGUIとWindows実機は未検証。mainは未変更。

### 2026-12-19 00:39 JST — G-code保存と見積もりの対象を一致させる

- [Draft #2336](https://github.com/07egta/NODES/pull/2336) `89b4cd8d5a0d4f41745344491c525820da0afe99`。花瓶モードの見積もり後に形状が変わると再計算を求める。保存先選択中にも照合し、変更があれば書き込み前に中止する。
- 旧版の保存ボタンが古い見積もりで反応することを再現。Linuxアプリの画面テスト5件合格。既存ファイル保護・再計算後の保存・B-rep追加時の無効化を確認。Windowsとプリンター実機は未検証、mainは未変更。

### 2026-12-19 00:42 JST — プリンター検索の全角入力

- [Draft #2337](https://github.com/07egta/NODES/pull/2337) `a1183e90ac1573bc703aace83872c82b7ac12bed`。全角の機種名でもCreator 5等を半角入力と同じ順序で検索できる。日本語の文字や機種設定は変更しない。Linuxのカタログ単体テスト7件合格。実際の画面からの選択・Windows・必須CIは未確認。
- Boolean差演算の試験ビルドで、分離したPortable入力の4条件（2密度・両順序）に限り、表示用稜線を省いても三角形と形状履歴が一致。表示とキャッシュの対照も合格。既定処理は変更せず、速度は未計測。mainは未変更。

### 2026-12-19 00:47 JST — STEP往復と曲面の座標尺度

- 合成の閉じた曲面形状は、#2334修正前・修正後の両方でNODESからの書き出し・再読込に成功。出力STEPはバイト単位で同一。この例では内部の切り詰め修正による外部ファイルの差は確認されなかった。
- OCCT 7.8.1.1の独立読込では有効な立体（1ソリッド・6面・12辺・8頂点、体積約208 mm³）で、輪郭データと曲面上の4点は一致。一方、標準の面内判定・最近傍判定は点を拾えなかった。2面のノットだけを等価な尺度に置き換えた試験ファイルでは、標準の距離判定も4点成功。試験ファイルだけの結果で、本体の出力やWindowsは未変更。

### 2026-12-19 00:57 JST — 部品の上書き確認と保存の組み合わせ

- [Draft #2338](https://github.com/07egta/NODES/pull/2338) `2d6503005f8af4e315d4654200955bc083363db5`。既存部品の確認後に、同じサイズでも別の内容に変わっていれば書き込みを止める。変わっていない場合は実際の上書き操作で保存できることをLinuxで確認。新規ファイル名の競合は別課題。
- 通常保存（#2319）とコピー保存（#2292）の候補も合わせたローカル版を検証し、Linuxのトップレベルテスト54件合格。Windows実機とGitHubの必須チェックとは別で、統合版はmainに入れていない。

### 2026-12-19 01:07 JST — Booleanの重なる曲面を検証

- 傾斜面と円柱を結合する対照で、表示用稜線を省く試験版と従来版を比較した。両方の入力順で三角形のデータが同一、立体の体積・履歴は一致。各順序で初期の入力2個の稜線出力を計30本省いた。再メッシュや再試行はこのケースでは未実行。
- Linuxの試験ケース1件合格。変更は試験ビルドだけで、通常版やmainは未変更。速度は別途測定する。

### 2026-12-19 01:12 JST — Boolean入力メッシュの稜線生成を計測

- Linuxの最適化テスト（CPU 1コア、Rayon 1スレッド）で、診断用の入力メッシュ生成を比較。4条件 × 32対 × 2プロセスで順序を交代。表示用稜線を生成する区間だけを見ると、対応差の中央値は軽い入力で3.0〜4.2 µs、重い入力で0.199〜0.220 ms。計時だけの対照は中央値20〜30 ns。
- 入力メッシュ処理全体の対応差の中央値は全8組で短縮側だったが、8組中7組の四分位範囲はゼロをまたぐ。一般的なBoolean、Windows実機、アプリ全体の高速化ではない。計測用コードはmain未反映。

### 2026-12-19 01:20 JST — 全角でCreator 5を検索して選択

- [Draft #2337](https://github.com/07egta/NODES/pull/2337)の全角検索をLinuxの実アプリ画面ハーネスで検証。全角の「ＦｌａｓｈＦｏｒｇｅ　Ｃｒｅａｔｏｒ　５」を貼り付け、一覧にホイールを入力し、Creator 5の行をクリックして機種IDが切り替わることを確認。関連テスト6件合格。
- 現在の一覧では2件目が最初は表示範囲の外にある。検索時に最初から候補を見やすくする変更は別途検証する。Windows実機のIME入力、実機プリンター、mainへの反映は未確認。

### 2026-12-19 01:27 JST — ノードのヘルプで該当項目を表示

- [Draft #2339](https://github.com/07egta/NODES/pull/2339) `b4d7d0e6ddb32012218f6e8debc05ce06e036e7d`。ノードからヘルプを開くと、その項目を一覧内に表示する。通常の検索や手動スクロールには適用しない。
- 旧版では日本語検索後に古い位置が残ることをLinuxで再現。修正版は一覧の下方にある項目も含めた10件が合格。Windows実機と必須CIは未確認。mainは未変更。

### 2026-12-19 01:27 JST — STEP曲面の座標範囲を独立対照で検証

- 特定のNODES試験形状で、片方の曲面座標（U）の範囲だけを変更して比較。2倍では中央の判定だけ改善し、8倍では曲がり付近の4点も改善。別に作った独立形状では、問題側とほぼ同じ小さいUV範囲でも4点が合格した。UV範囲だけではこの不具合を判定できないため、自動補正は見送る。
- UV上の曲線を持つ対照では、モデルが読み込めて体積も一致する一方、曲面上の位置が元の稜線からずれることも確認。試験ファイルだけの結果で、製品の書き出しは未変更。

### 2026-12-19 09:41 JST — V3ビューで配線の接続先・接続元をたどる

- [Draft #2340](https://github.com/07egta/NODES/pull/2340) は読み取り専用ビューの #2318 を土台に、配線から相手のノードへ移動する操作を追加。クリック／TabとEnterに対応し、移動直後に逆方向へ誤って戻らないことを確認。
- Linuxの対象5件が合格し、元ファイルのバイト列は変更なし。Windows実機や配布版の確認、mainへの統合は行っていない。

### 2026-12-19 09:51 JST — 部品の新規書き出し先を保護

- [Draft #2341](https://github.com/07egta/NODES/pull/2341) は #2338 の上に追加した修正。空いていた書き出し先に別ファイルが作られた場合は、上書きせず元の内容を保持する。
- 旧版で競合ファイルの上書きをLinuxで再現。修正版の2件が合格し、競合がなければ保存できることと、既存ファイルの確認後の保護も確認。非対応ファイルシステムでは書き込みを拒否する。Windows実機・ネットワーク共有・mainへの統合は未確認。

### 2026-12-19 10:01 JST — 曲面の和演算を全体で比較

- 斜面と円柱の和演算を、両方の入力順で計144組比較。表示用稜線を省略した試験版でも、この形状の体積、形状データ、履歴は一致。
- 最適化されたLinuxテストを単一コアで実行。6組の中央値は約−1.53〜+0.76 msに分かれ、すべての四分位範囲がゼロをまたいだ。全体の高速化は再現せず、変更は採用しない。

### 2026-12-19 10:01 JST — STEP試験版で実際の書き出しを比較

- 1つの閉じた試験形状で、生の書き出しと整形後の両方の曲面参照を確認。テスト時限定のモードは2面のノット配列だけを変え、再読込後も4点を保持した。
- 意図的に不正にした候補は読み込みで拒否され、元の書き出しデータへ戻ることを確認。この検証は1形状・Linuxのみ。通常のSTEP出力とmainは未変更。

### 2026-12-19 10:11 JST — プリンター検索の候補を見やすくする

- [Draft #2342](https://github.com/07egta/NODES/pull/2342) は #2337 に追加した表示調整。検索時だけ一覧の高さを広げ、全角で検索したCreator 5の候補をスクロールなしで選べることを確認。
- Linuxの対象6件が合格。低いウィンドウでも検索を開いたまま機種を選び、見積もりと保存ボタンまで進める。実ファイルの保存、Windows実機、印刷はこの試験の対象外。mainは未変更。

### 2026-12-19 10:22 JST — 保存が競合したときの案内を統一

- [Draft #2343](https://github.com/07egta/NODES/pull/2343)。一時ファイルを準備した後に保存先が埋まった場合も、「別名で保存してください」と案内する。他のエラーや上書きの可否は変更しない。
- Linuxの対象テストで案内文、競合ファイルの内容、一時ファイルの片付けを確認。Windowsおよび必須CIは未確認。mainは未変更。

### 2026-12-19 10:32 JST — 同じ入力でのBoolean差演算を比較

- 試験形状は、円筒が箱の角にわずかに重なる1例。通常のアプリ用処理で、作り直した入力の初回と、同じ入力での再実行を比較。Linuxの48組中46組で再実行が速く、プロセスごとの中央値は約6.7〜7.0 msから4.6〜4.9 ms。形状、体積、メッシュは一致。差の大半はBoolean本体で、表示用の処理差は小さい。
- 既存の動作を測定した結果。入力構築の時間、ノード全体、Windows、別形状の性能とは区別する。製品コードは変えていない。
- [Draft #2342](https://github.com/07egta/NODES/pull/2342) はテストの書式だけを修正。整形チェックとLinuxの対象6件を再確認。mainは未変更。

### 2026-12-19 10:51 JST — 中央の貫通穴で差演算を再確認

- Linuxの試験で、同じ入力を使う再実行は48組中46組で速く、対応する差の中央値は1.93〜2.17 ms（約18〜19%）。差の大半はBoolean本体で、表示メッシュ処理に一貫した短縮はなかった。
- 全試行の形状と出力値は一致。体積は約2363.68307 mm³、理論値は約2363.65046 mm³。既存実装を特定の形状で測った結果で、製品変更や一般的な高速化・精度改善ではない。

### 2026-12-19 10:51 JST — 開いた円筒面を含むSTEPアセンブリの対照

- テスト時限定の書き出しで、くさびの2面のノットだけが変わり、別部品の円筒面の配置・面積は不変。独立したOCCTで、元のくさびは曲がり付近の4点を約0.020〜0.040 mm外したが、試験版は4点とも通過。
- 不正な候補はネイティブ試験で破棄され、アセンブリ全体の元のデータへ復帰した。一例のみの試験で、通常のSTEP出力は変更していない。

### 2026-12-19 11:02 JST — 配線をたどるときのEnter長押しを修正

- [Draft #2344](https://github.com/07egta/NODES/pull/2344) は読み取り専用の #2340 に追加。Enterを押したままTabで別の配線へ移動しても、キーの自動反復で配線をたどらないようにした。改めてEnterを押せば移動できる。
- Linuxで旧版の逆戻りを再現し、修正版は対象5件に合格。実際の試験ファイルも内容不変で、余分なファイルは作られなかった。Windows実機と必須CIは未確認。main未変更。

### 2026-12-19 11:11 JST — 部品の上書き確認で保存先を表示

- [Draft #2345](https://github.com/07egta/NODES/pull/2345)。同名の部品が複数フォルダーにあるとき、上書き確認に対象フォルダーを表示する。Linuxの狭い画面で、ホバーなしで確認でき、Enterで戻っても両ファイルの内容は不変。実際の上書き動作は変更しない。

### 2026-12-19 11:11 JST — 貫通穴の体積測定を切り分け

- 1形状でアプリの体積がカーネルの値と一致し、表示用メッシュへの代替ではないことを確認。理論値との差はアプリで＋0.0326 mm³、表示メッシュだけで測ると＋1.413 mm³。
- 診断用の細かいメッシュでは誤差が約0.00150 mm³まで減ったが、三角形は1104から48524へ増えた。通常の体積計算とは別の試験。製品の精度設定とmainは未変更。

### 2026-12-19 11:31 JST — 通常のメニューからV3を読み取り専用で確認

- [Draft #2346](https://github.com/07egta/NODES/pull/2346) は #2318 に追加した入口。Linuxの対象テストで実際の「ファイル」メニューとファイル選択を操作し、日本語名のV3を読み取り専用の経路へ渡した。編集中の作品、両方のファイル、保存先は不変。
- 試験では別ウィンドウの起動を置き換えているため、実際の起動・Windows・編集や計算機能は未確認。mainは未変更。

### 2026-12-19 11:31 JST — 円筒穴を横断してメッシュ体積差を確認

- 3種類の試験メッシュをそれぞれ3つの高さで切り、外周と穴の閉じた輪郭を確認。穴の面積不足から求めた体積の過大分が、同じメッシュの測定値と最大約0.0000008 mm³以内で一致した。この3メッシュでは円筒の多角形近似が誤差を説明する。
- これは特定形状の試験メッシュの結果。製品の体積計算全体や精度設定、一般の幾何形状にそのまま当てはめない。

### 2026-12-19 11:42 JST — 貫通穴の体積を別の方法で囲い込む

- 実際の円筒差演算と、独立に押し出した参照形状で、理論体積を同じ区間 2363.650354672〜2363.650563629 mm³ に含めた。通常の体積値は2363.683073533 mm³のまま。1形状・テスト限定で、製品計測やmainには適用していない。
- [Draft #2346](https://github.com/07egta/NODES/pull/2346) にテストを追記。Escapeで起動処理に進まないこと、起動失敗の代替入力でエラー表示できること、どちらでも編集中の作品と元ファイルが変わらないことをLinuxで確認。実プロセスの失敗試験ではない。

### 2026-12-19 11:54 JST — 選択中の出力を保ったまま接続先を表示

- [Draft #2347](https://github.com/07egta/NODES/pull/2347) は試験版の複数出力エディタで、検索がすべての接続先を隠した場合に解除ボタンを表示する。解除だけでは選択中のY出力・配線データ・取り消し履歴は変わらず、明示的に入力を選んだときだけ接続する。Linux対象テストで旧版の不具合を再現し修正版は合格。通常エディタやWindows実機は未確認。

### 2026-12-19 11:54 JST — 小さな径差とSTEP再読込を体積区間で確認

- 半径を中心値から±1/4096 mm変えた2例で、それぞれの理論値を含み互いに重ならない体積区間を得た。穴を横にずらした同体積の形状は別形状と判定。ネイティブSTEPで保存・再読込した中心穴も、理論値を含む区間に入った。
- 検証用の判定であり、通常の体積値や他のCADでの読込結果は変更・保証しない。

### 2026-12-19 12:12 JST — 丸穴付きSTEPを体積の上下限で検査

- [Draft #2348](https://github.com/07egta/NODES/pull/2348) に、条件を証明できる長方形の丸い貫通穴付きソリッドを対象とした読み取り専用コマンド `nodes-cli step-bore-volume-range INPUT.step` を追加。対象外では数値なし。通常の体積計算やSTEP出力は変更しない。
- Linuxのカーネルとコマンド処理の対象テストは各1件合格。別に実行ファイルを起動し、日本語名のmm・cm版が同じ区間（約2363.650355〜2363.650564 mm³）を返すこと、対象外・破損・サイズ超過の扱い、入力5ファイルが不変であることを確認。Windowsと必須CIは未確認。main未変更。

### 2026-12-19 12:18 JST — V3の読み取り専用画面にファイル名を表示

- [Draft #2349](https://github.com/07egta/NODES/pull/2349) は #2346 に追加し、同じ作品名でも開いたファイルを区別できるようにした。新しい表示行はファイル名だけで、親フォルダーは追加表示しない。
- 日本語名の別ファイル2つを非同期で開き、正しい名前が描画されることと元の内容が不変であることを確認。旧版で表示がないことを再現し、修正版はLinuxの対象5件に合格。別ウィンドウの実機操作・Windows・必須CIは未確認。mainは未変更。

### 2026-12-19 12:27 JST — 日本語変換の確定と同じクリックを検証

- [Draft #2347](https://github.com/07egta/NODES/pull/2347) に試験だけを追加。変換確定と解除ボタンの押下が同じフレームに来ても、そのボタンを離すまで検索語・選択中のY出力・配線・取り消し履歴が不変で、改めてクリックすると解除できる。Linuxの対象32件が合格。実際のWindows IMEや製品動作の変更はない。

### 2026-12-19 12:27 JST — STEPの体積区間に対する部品位置の影響

- 同じ丸穴付き部品をXY方向の (256, −256) mm に平行移動すると、既存の [Draft #2348](https://github.com/07egta/NODES/pull/2348) の実行ファイルは数値を出さない。部品形状を変えず検査の座標原点だけを移す試験では、ネイティブ形状とSTEP再読込後の両方で理論体積を含む区間を得た。
- (4096, −4096) mm 以上の試験例は基準点を変えても認定しなかった。製品側の例外処理を検証中で、通常の体積計算とmainは未変更。

### 2026-12-19 12:33 JST — 原点から離れた丸穴を読み取り専用の精度検査に追加

- [Draft #2348](https://github.com/07egta/NODES/pull/2348) の体積範囲コマンドは、従来の検査で認定できない場合だけ、部品の実際の頂点を計算の基準点にして同じ検査を再試行する。形状や単位、許容差、通常の体積計算は変えない。
- Linuxのカーネル8件が合格。別の実行ファイル比較では、同じ6件のSTEPのうち (256, −256) mm に移した例だけが理論値を含む区間を返すようになった。原点近くの2件は数値が完全一致し、さらに遠い3件は引き続き認定外。入力のファイルやフォルダー内の項目は不変。Windows・必須CIは未確認、mainは未変更。

### 2026-12-19 12:35 JST — 素材だけを再利用し、刃を動かす差演算を比較

- 最初の穴が開いた同じ板を使い、2本目の刃は新規作成して位置を4通りに変えた。Linuxで144組を比較。再利用側と比較側で体積・面数・表示メッシュが一致し、穴が重なる3例は貫通穴1つ、離れた対照例は2つに対応する形状を確認。
- 1回の処理は中央値で約11〜13 ms。素材のメッシュだけを保持するか再作成するかを比較した（体積の測定値は両条件で共有）。各位置で差のばらつきが0をまたぎ、安定した短縮は確認できなかった。以前の「同じ素材と刃を両方再利用する」条件とは別。計測のみで製品コードとmainは変更していない。

### 2026-12-19 12:39 JST — Enterを押したままTabで移動しても配線を勝手に置き換えない

- [Draft #2350](https://github.com/07egta/NODES/pull/2350) は試験版の複数出力エディタで、出力を選んだ後にTabで入力へ移動しても、Enterの自動反復で既存の配線を置き換えない。押し直したEnterとマウスの通常操作は維持。
- Linuxの実際のウィジェット操作で旧版の置き換えを再現し、修正版は対象33件に合格。選択と元の配線が残り、改めてEnterで更新後に取り消せる。通常エディタ、Windows実機および必須CIは未確認。main未変更。

### 2026-12-19 12:43 JST — 体積メモとメッシュメモを4通りに分ける

- 既存カーネルで同じ穴開き板を保持し、刃の位置4種で「両方を空にする・体積値だけ保持・メッシュだけ保持・両方保持」を比較。Linuxの1コア固定、3実行、96組（384計測）。どの条件でも閉じた形状・面数・体積が一致した。
- 両方を空にした場合と比べ、両方を保持すると96組中91組が速く、位置別の改善中央値は約1.07〜1.22 ms。片方だけでも改善が見える条件があり、両者の時間差は単純に足せない。キャッシュ機構を変更した結果ではなく、GUIやWindowsの高速化を示すものではない。mainは未変更。

### 2026-12-19 12:48 JST — 大文字を含むMORPH拡張子でコピー保存

- [Draft #2351](https://github.com/07egta/NODES/pull/2351)。試験版の配線エディタで、ファイル名の末尾が .MORPH や .MoRpH でも、通常のファイル選択と同様にコピーできるようにした。入力したファイル名の表記、上書き防止、別形式の拒否は変えない。
- Linuxの実ウィジェット操作で、旧版の拒否を再現し、修正版の対象31件が合格。日本語名の通常・試験形式を保存して再読込し、元の作品やフォルダー内に余計な変更がないことを確認。Windowsと必須CIは未確認。main未変更。

### 2026-12-19 12:52 JST — 半トーラスのSTEP往復と体積推定を切り分け

- 有理NURBSの半トーラスを2回、厳密なSTEP読込・書き出しで往復。OCCTで、有効な閉じた立体、面積・体積、軸から外れた8点と外側2点の距離が一致した。支持曲面は同じ次数・ノット・重みを保持し、対応する制御点の差は各座標で最大約3×10⁻¹⁵ mm。この比較はファイルやすべてのトリム情報が同一であるとの保証ではない。
- NODESのメッシュに基づく体積は入力・2回の再読込とも約4930.8049 mm³、解析解は約4934.8022 mm³。差は約4.0 mm³（0.081%）で、この例では書き出しの形状変化ではなく計測値の差。製品コード・mainは未変更。

### 2026-12-19 12:56 JST — コマンド検索からV3の接続を読み取り専用で確認

- [Draft #2352](https://github.com/07egta/NODES/pull/2352) は #2346 の読み取り専用ファイル選択をコマンド検索からも開けるようにした。「V3」「複数出力」「read only」で検索できる。通常の開く操作や編集・評価・保存の動作は変えない。
- 旧版では検索から開けないことを再現。修正版はLinuxの対象18件に合格（既存の手動ベンチ1件は対象外）。汎用メニューと検索経路、キャンセルと起動失敗の表示、日本語名の作品、元ファイルと未保存の編集が不変であることを確認した。OSでの別ウィンドウ起動、Windowsと必須CIは未確認。main未変更。

### 2026-12-19 12:58 JST — 半トーラスの支持曲面をSTEP回帰テストに追加

- [Draft #2353](https://github.com/07egta/NODES/pull/2353)。既存のCC0試験形状で、STEPの書き出し・再読込を2回行い、閉じた立体のまま、45個の制御点と正の重み、ノット列を保持することを確認する。
- LinuxのSTEP交換試験9件が合格。追加はテストだけで、体積推定やSTEP製品コードを変更していない。Windowsと必須CIは未確認。main未変更。

### 2026-12-19 13:01 JST — 既知の半トーラスを曲面から直接積分

- 元STEPと再読込の両方で、メッシュを介さずNURBSのパラメータ曲面を積分。既知の半トーラスで体積は約4934.802200544677 mm³、重心のZは約2.122065907892 mmとなり、解析解に一致した。この試験は全面が使われる既知の曲面を対象とし、底面の面積は解析式を用いた。一般の切り抜き面や、積分誤差の上限を保証したものではない。
- 独立した対照では同じ支持曲面をZ=3 mmで切り、元の面数を保っても、実際に使うパラメータ範囲と体積（約1405.2194 mm³）は異なる。製品に入れる前に境界で範囲を確認する。通常の体積推定とmainは変更していない。

### 2026-12-19 13:06 JST — 読み取り専用V3のノードを名前・番号で検索

- [Draft #2354](https://github.com/07egta/NODES/pull/2354) は #2349 のサイドバーに検索欄を追加。名前や種類、全角を含む正確な #番号で探せる。絞り込み中も選んだノードの接続情報を保持し、解除後は検索欄にフォーカスを戻す。作品編集・評価・保存には触れない。
- Linuxの対象6件が合格。実際の592ノードのV3で、同名ノードを確認し、全角番号で目的のノードを選び、結果なし・解除時も選択と元ファイルの内容が不変であることを確認。単独ウィンドウ起動とWindowsは未検証。main未変更。

### 2026-12-19 13:13 JST — 多穴の差演算を工程別に計測

- 既存のLinuxカーネルで、多穴の板にさらに穴を開ける一例を計測。合計約131 msのうち、押し出し約42 ms、立体の仕上げ約60 ms、結果の体積確認約24 ms。2D演算・索引の作成はそれぞれ0.1 ms未満だった。閉じた形状、面数、体積は計測前と一致。
- これは素材と刃の体積値が温まった、経路を調べるための一回の計測。重なる工程の時間は二重に加算せず、一般の実行速度とは区別する。次は仕上げの内訳を検証。製品コードとmainは未変更。

### 2026-12-19 13:19 JST — STL・STEPの上書き確認で「戻る」に初期フォーカス

- [Draft #2355](https://github.com/07egta/NODES/pull/2355)。同名ファイルがあるとき、Enterで安全にファイル名へ戻れるよう普通の保存操作にそろえた。明示的な上書き指定は維持。Linuxのファイル選択28件が合格。試験はファイル選択の動作までで、書き出し自体は実行していない。Windows未検証。

### 2026-12-19 13:19 JST — 多穴の差演算で仕上げと立体の再構築を分けて計測

- Linuxの3回の計測では、仕上げ全体は約34.76〜35.05 ms。形状を整える実処理は約0.18〜0.21 msで、立体の再構築は約34.51〜34.76 msだった。各回で仕上げが元の形状を返しており、同じ立体の再検証を省ける候補を次に検証する。
- この計測は特定の多穴板・既存コードであり、製品の高速化を追加した結果ではない。mainは未変更。

## 2026-12-19 13:25 JST — 多穴Booleanの未変更な仕上げから重複する向き判定を削除

- [Draft PR #2356](https://github.com/07egta/NODES/pull/2356)、head `c50784dd6dd50f31d43a0dd064dde344cd356b51`。カーネルが形状変更なしと確認し、同じ精度で求めた向きと面欠落なしの記録を持つ場合のみ再利用。回転曲面、変更したトポロジー、欠落・異なる公差、キャンセルは従来ルート。
- Linux固定CPU、12交互ペアずつ。後処理部分の中央値は17穴 37.419→0.371 ms、5穴 8.596→0.167 ms。閉じたトポロジー、体積のビット表現、由来と履歴は全ペアで一致。関連23件合格、追加の2件は3プロセスとも合格。一般Boolean・Windows・GUIの速度として扱わない。必須CI待ち、main未変更。

## 2026-12-19 13:32 JST — V3インスペクターでフォーカス中の正確な #ID を Enter で選択

- [Draft PR #2357](https://github.com/07egta/NODES/pull/2357) head `44532cbcb6e37c044942cd44dbb7fb77c0a47942`。#2354 の上に積む差分は `src/native_port_inspector.rs` のみ。既存の読み取り専用詳細を開き、再評価やファイル書き込みは行わない。
- Linuxの実eguiイベントで、592ノード中の #591 をキーボードだけで選択。修正前は意図した1件が失敗し、修正後はインスペクター6件合格。正規化した全角入力、該当なし、名前検索、長押し、合成IMEイベントを確認。Windows実機のIME・必須CI・main統合は未確認。

## 2026-12-19 13:34 JST — #2356 の差演算全体を温まった入力で比較

- 同一Linuxバイナリで public kernel Cut の旧ルート／候補を交互に実行。CPU 0、Rayon 1、3プロセス×6組を各形状で計測。両条件とも早期プリズム解の受理＋仕上げ1回を確認。形状・履歴・出自・体積ビット一致。17穴 88.99→53.35 ms（40.1%短縮、18/18）、5穴 24.17→16.02 ms（33.7%、17/18）。
- [Draft PR #2356](https://github.com/07egta/NODES/pull/2356) 本文へ追記。候補コミットは変更なし。Windows、描画、冷えた入力や刃の移動の性能ではない。必須CIは既存の Clippy でLinux不合格、Windowsスキップ。

## 2026-12-19 13:38 JST — 形状書き出し：古い確認で別のファイルを上書きしない

- [Draft PR #2358](https://github.com/07egta/NODES/pull/2358)、head `58b894e54da1b342c4214ca85bc79431a6ae5f6c`、#2355に依存。検出できる削除・差し替えでは確認をやり直す。サイズと更新時刻、Unixではデバイスとinodeも比較。
- 修正前に古い承認が通ることを再現し、Linuxピッカー30件合格。STL/STEP置き換え・削除、実マウスのUnix同サイズ・同時刻の差し替えを確認。分割・Quick Export・書き込み時点の原子的な競合防止・Windows実機は対象外。

## 2026-12-19 13:45 JST — 分割書き出しの同名差し替えを再確認

- [Draft PR #2359](https://github.com/07egta/NODES/pull/2359) head `3ca9a5bdcfc686362a608c4c9c19c65c22ef209c`、#2358に依存。番号付き候補のパスとファイル情報をどちらも照合し、差があればレビューを更新して確認を求める。
- 修正前は同名の差し替えが古い確認で通ることを再現。Linux合計38件合格。再確認の前は2ファイル不変、再確認後には両方を実際にSTL出力。受理後の原子的な上書き防止や、Quickで確認を省く場合の以前のファイルの所有確認は別。Windows、必須CI、main統合は未確認。

## 2026-12-19 13:51 JST — クイック書き出しの過去出力の差し替えを検出

- [Draft PR #2360](https://github.com/07egta/NODES/pull/2360) head `3de450e9f8d9694482ef5562d3a8e436dde0b3dc`、#2359に依存。前回生成したファイル情報と一致する場合だけ確認を省略。成功・途中まで完了したファイルだけを記録し、プロジェクト切替時に消去。
- 単一／分割で、以前の実STLを保つワンクリック、外部差し替え時の再確認、承認後の実出力、変更なしのワンクリック復帰を確認。Linux39件合格。書き込み後のメタデータ観測であり、確認と書込みの原子的保証・Windows実機・必須CIは未確認。

## 2026-12-19 13:58 JST — V3日本語入力と半トーラスSTEP往復の追加回帰試験

- [#2357](https://github.com/07egta/NODES/pull/2357) `106d394d234a7a9b4d1524b96414fd3d9886d5b3`。Linuxのeguiで、候補が見えている全角IDについて変換中の別フレームと確定直後のEnterでは選択を変えず、押し直したEnterで選択。ファイル不変、インスペクター6件合格。Windowsの実機IME試験ではない。
- [#2353](https://github.com/07egta/NODES/pull/2353) `22168294e3676fa1c48faad5048b2cb17b6debf5`。既知の半トーラスが元と2回の往復で同じ内外2境界を底面・曲面で逆向きに共有。底面側だけの巻き方向を反転した対照は拒否。Linux STEP9件合格。製品のソルバー、体積、書き出しは変更なし。

## 2026-12-19 14:07 JST — Ctrl+Shift+Eを押し続けてもクイック書き出しを繰り返さない

- [Draft PR #2361](https://github.com/07egta/NODES/pull/2361) `e932706974586c6662d7dcecbe8175a8d0955f68`、#2360の上。既存修飾キーの照合を保ち、保持リピートは消費するが発行しない。押し直し、解放イベント、無関係キーは従来どおり。
- 実eguiのキーリピートで以前の再書き込みを再現。Linux40件合格。スケール変更後も保持中はSTLバイトが不変、押し直すと変わることを確認。Windows実機と必須CIは未確認。

## 2026-12-19 14:11 JST — V3インスペクターで絞り込み解除時に選択行を再表示

- [Draft PR #2357](https://github.com/07egta/NODES/pull/2357) `d92a2eec4fcfdbbd7026eb052fa825553dc24164`。明示的に検索を解除したときのみ、現在の選択行が実際に見える位置へ一覧を移動。通常の検索と選択なしは従来どおり、フォーカス・詳細・読み取り専用性を維持。
- 実画面相当のegui 592ノードフィクスチャで旧版の表示範囲外を再現、修正後は選択行の描画がクリップ内。Linux6件合格、Windows実機は未確認。

## 2026-12-19 14:13 JST — 意図した2°欠けの半トーラスSTEPを独立検証

- 358°の半トーラス扇形（R20/r5）を試験用に作成。NODESで取込→書き出し→再取込し、底面・2つの切断面と閉じたソリッドが残ることを確認。NODESが書いた実STEPをOCCTで開き、欠けの中の−1°は外、−3°・+1°・180°は内と確認。
- 解析体積4,907.386632763875 mm³に対し、OCCTで再読込したNODES出力は4,907.386632698462 mm³。NODESのメッシュ計測は4,906.711393305680 mm³。書き出された形状と計測近似は別。既知の試験形状だけの結果で、製品コードは変更なし。

## 2026-12-19 14:25 JST — 分割書き出しのスライサー起動範囲を明示

- [Draft PR #2362](https://github.com/07egta/NODES/pull/2362) `2c28c79f8f6730bfd317a15af60e73c22ef209c`、#2361に依存。分割の複数ファイルでは先頭の対象ファイル名と残りが開かれない件数を表示。単一の表示・起動時の引数は従来どおり。
- 単一/分割で実STLを生成し、幅460のegui描画内に対象・残り件数が見えることとファイルのバイト不変を確認。Linux41件合格。スライサー本体の起動とWindows実機は試験していない。

## 2026-12-19 14:29 JST — V3の出力端子ごとに接続件数を表示

- [Draft PR #2357](https://github.com/07egta/NODES/pull/2357) `84985f6a41e2f34dade9e69d17a235b2c366e773`。選択時に安定した出力IDから集計し、既存の端子順と未接続0件を表示する。再評価や書き込みは行わない。
- Linux6件合格。実V3の−1/i/+1が2/0/1件と表示され、他ノードの同じローカル出力IDを誤集計しないことを確認。ファイルと既存配線表示は維持、Windows実機未確認。

## 2026-12-19 14:43 JST — 分割STLの選択とV3入力配線の表示

- [Draft #2363](https://github.com/07egta/NODES/pull/2363) `006edde8888556a8176619e8f7e5399807876b86`: 分割出力のうちスライサーで開く1件を選択。実STLとeguiで2件目の選択・出力不変・引数に渡すパスをテストし、Linux42件合格。外部スライサー実行とWindows実機は未検証。
- [Draft #2357](https://github.com/07egta/NODES/pull/2357) `93346baeab078a77ccbb848867a2af22bee00a17`: V3の宣言済み入力端子ごとに配線件数を表示。Aが2件、未接続Bが0件の実V3を用いてLinux6件合格。読み取り専用のまま。Windows実機は未検証。
- mainは変更なし。最新候補の必須チェックは別途確認する。

## 2026-12-19 14:54 JST — 曲面STEPの斜め配置と体積差の切り分け

- [Draft #2353](https://github.com/07egta/NODES/pull/2353) `d98385d3ed62717967e9753796f8fc3424b6eac8`: 実際に出力して開き直した斜め配置の358°半トーラスで、2°の開口角と軸周りの位置を検証。LinuxルートSTEP11件合格。別の直接カーネル実験の出力をOpen CASCADEで開き、有効な一つのソリッドと開口を確認した。製品コード・許容差は変更なし。
- 別の全周有理曲面では、曲面上の同じ領域を直接積分した値と平面三角形での値が約3.9〜7.0 mm³異なった。試験した形状で差は主に三角形近似にあり、STEPデータの変形や共有境界点の差を主因としない。製品の精度修正ではない。
- [Draft #2363](https://github.com/07egta/NODES/pull/2363) `d99c7c188379629a6757da3a6a420cfa77508a50`: 選択済みの分割STLが移動した場合、名前を表示して中断。残存する1件目へ自動切り替えなし。旧版の失敗を再現、Linux43件合格。外部スライサー本体とWindows実機は未検証。

## 2026-12-19 15:22 JST — 3DMの競合防止・入力順・鏡映STEP

- [Draft #2364](https://github.com/07egta/NODES/pull/2364) `341601cab2d94c7b93b25ebf44d88fce7af1eadd`: 新規扱いの3DMは、確定後に同名ファイルができても上書きしない。既存ファイルと元作品のバイト保持、その後の別名3DMの再読込を含むLinux33件合格。既存ファイルへの明示的な上書きとCLIは従来どおり。
- [Draft #2357](https://github.com/07egta/NODES/pull/2357) `fe2d276f52f317332c0d71c51ead82512da20a4e`: 入力端子ごとに配線順の番号を表示。Aだけ順番を逆にした別V3を開き、Aが反映、Bと両ファイルが不変であることを確認。Linux6件合格。
- [Draft #2353](https://github.com/07egta/NODES/pull/2353) `65fb7acd2d98c2ee59899017f08283d6adf8bb30`: 358°半トーラスを鏡映してSTEP往復し、閉じたソリッドと鏡映後の開口側を検証。LinuxルートSTEP12件合格。別カーネルの検証は鏡映版には行っていない。テストのみ、既定値に変更なし。
- いずれもWindows実機は未検証。mainは未変更。

## 2026-12-19 15:35 JST — 曲面メッシュの共有境界辺を保護

- [Draft #2365](https://github.com/07egta/NODES/pull/2365) `d0e3b3d3953c8628793c328389aa7e7adac2ba3c`: 曲面分割の初期点が外周・穴の辺上にあるときに、その辺を片側だけで分割しない。旧版で実際に元の境界が分割されることを再現し、修正版では元の辺とその向き、面積、正当な内部点を保持。
- Linuxメッシュ70件合格・3件スキップ。同じ修正を鏡映・斜め配置のテストと組み合わせたSTEP統合12件合格。許容差や点数上限は変更せず、Windows実機と速度への影響は未検証。main未変更。

## 2026-12-19 15:43 JST — List Itemの主出力名と明示的な開いたSTEP面

- [Draft #2357](https://github.com/07egta/NODES/pull/2357) `920d574f9a7cfe0629169d2d3d60555d4712706e`: V3でList Itemの主出力を配線行にも `i [ID 0]` と表示。実V3で−1・i・+1、Numberの同じポートIDの扱いを確認。旧版の表示欠落を再現し、Linux6件合格。配線・ファイルの変更なし。
- [Draft #2353](https://github.com/07egta/NODES/pull/2353) `c5eae43d534577c9af129a3caf95be5ef7235341`: 端面を失った閉じた立体の宣言と、同じ3面を持つ明示的な開いた面モデルを区別する回帰テスト。前者を拒否し、後者を開いた面として読み込み、続く正常な立体も読み込めることを確認。LinuxルートSTEP13件合格、製品コードは変更なし。
- Windows実機未検証。main未変更。

## 2026-12-19 15:53 JST — 上書き承認の再検証と入れ子STEPの回転順

- [Draft #2366](https://github.com/07egta/NODES/pull/2366) `a8febda403a0463fefc7c71cb73e8c9a38e8ddd3`: #2364と#2358を親にする依存Draft。3DMの上書き確認後に消失・差し替えがあれば保存せず、元ファイルが変わらない場合は再読込可能な3DMを出力。書き出し準備の前後でメタデータを確認。Linux37件合格、完全な原子的上書き保証やWindows実機検証ではない。
- [Draft #2367](https://github.com/07egta/NODES/pull/2367) `9050c8fc701abe3daf238599266036e6dce44b8f`: 同じ部品を二つの入れ子配置で再利用し、異なる軸の回転が入るときのワールド座標の境界と部品の同一性を検証。Linux5件合格、テストのみ、Windows未検証。main未変更。

## 2026-12-19 16:12 JST — glTF保存先、V3入力名、分割STEP面の外観

- [Draft #2370](https://github.com/07egta/NODES/pull/2370) `621c8a3f50061312f1fbb78bfa176c3a39510134`: glTF/GLBの保存先を他の形状書き出しと同じ規則で確認。読み取り専用とリンク切れを拒否し、正常な既存・新規の大文字拡張子パスを維持。旧版2件を再現し、Linux29件合格。出力プログラム本体の変更なし。
- [Draft #2357](https://github.com/07egta/NODES/pull/2357) `a99205d932b71f3cf4f3190a1c97780bb57127cd`: V3の配線先に宣言名と入力キーを表示。接続の両側を実V3で確認、配線やファイルは不変。Linux6件合格。
- [Draft #2369](https://github.com/07egta/NODES/pull/2369) `72e85c9f39427c455454b993b2805325a2dceb70`: 外部STEPの単一周期面が分割されても全ての面に色・75%不透明度が残り、再出力・再読込でも保持されることを検証。外観統合Linux4件合格、テストのみ。
- Windows実機は未検証。main未変更。

## 2026-12-19 16:23 JST — 曲面の穴境界と書き出し先の組み合わせ検証

- [Draft #2365](https://github.com/07egta/NODES/pull/2365) `9184e84c6455d92c8e8faa2587953aad330a459e`: 実際の格子が生成した2点から、旧版で長い穴の境界辺が分割されることを再現。修正後は内部点と元の境界辺・面積を保持。Linux曲面メッシュ71件合格、3件スキップ。性能・Windows実機は未検証。
- #2366と#2370の変更をローカルで組み合わせ、3DMとglTFで上書き確認後の差し替えを検証。関連40件合格。組み合わせ自体は未マージ。
- [#2368](https://github.com/07egta/NODES/pull/2368) はLinux Clippy通過、全ターゲットの試験実行中。Windows未開始のためmainへの統合なし。

## 2026-12-19 16:33 JST — glTFの単位表示と有理NURBSのSTEP単位換算

- [Draft #2372](https://github.com/07egta/NODES/pull/2372) `eb12211d9dca2baf1e2c2e600ead94586731805d`: glTF／GLBの書き出し画面で作業単位mmとファイル内m・Y-upを区別。STL専用の注記はSTLのみに表示。出力内容・既定値は不変。旧版の誤表示を再現し、全7形式を描画するテストを含めLinux14件合格。
- [Draft #2371](https://github.com/07egta/NODES/pull/2371) `0d85d6ac55be9d58666b960845a5137a0b48044a`: 有理NURBS半球をmm・cmのSTEPで読み込み、再出力・再読込後に閉じたB-rep、物理寸法・体積・面積・重心・円形の縁を検証。Linux5件合格、テストのみ。外部CADまたはノット・重み配列の一致検証ではない。
- Windows実機は未確認。#2368はLinux Clippy通過後の試験中で、main未変更。

## 2026-12-19 16:43 JST — フォルダー移動後の保存操作とSTEP配置ID

- [Draft #2374](https://github.com/07egta/NODES/pull/2374) `35cd7db5351ea8bb921b689d76ec764ca1a6cd0a`: ファイル名欄からフォルダーへ移動した後、Enterの押し直しで同名のファイルが選ばれないようにした。入力フォーカスを保ち、通常のフォルダー移動では提案名を維持。旧版の誤選択を再現し、保存・STLを含めLinux28件合格。
- [Draft #2373](https://github.com/07egta/NODES/pull/2373) `7529cf5c74584e277b662e54f5ef6b99c2817701`: STEP読み込み結果を元ファイルの部品定義・配置IDに対応付ける明示的な内部API。同名・同位置の配置を別IDで識別し、共有形状の参照に存在しない配置IDを付けない。Linux6件合格。UI・保存形式・通常のSTEP読込は変更なし。
- 円筒面の2つの窓で、既存アプリのメッシュに出る閉じた境界が期待3本に対して2本となるケースを再現。どの経路で差が出るか比較中。修正・Windows実機検証はまだ。main未変更。

## 2026-12-19 16:52 JST — すぐ書き出しの保存先表示と曲面プレビューの切り分け

- [Draft #2375](https://github.com/07egta/NODES/pull/2375) `fda5cc4830644efba7f642e4077970985e32553f`: すぐ書き出しの候補ファイルを選択形式に合わせて表示。分割時は名前の元を表示し、形式切替後は古い候補を隠す。既存STLを再書き出しせずにGLB用の保存先選択に進むことを確認。旧版で表示欠落を再現し、Linux UIテスト14件合格。書き込み規則は変更なし。
- 円筒面の窓が消えるケースを同一許容差で比較し、既存メッシュ化が頂点の結合より前に小窓を埋めることを確認。別の表示経路はループ順3通りで両方の窓を保持。対象を絞った修正は検証中。
- [#2368](https://github.com/07egta/NODES/pull/2368) はLinuxのClippyと全ターゲットテストに合格。カーネルテスト中、Windows未開始でmain未変更。

## 2026-12-19 17:02 JST — 円筒面のプレビューで複数の窓を保持

- [Draft #2376](https://github.com/07egta/NODES/pull/2376) `dfc47b45a4d70f882b50b86dbcf3bc88be98de60`: 既存プレビューが円筒面の小窓を埋めるため、複数の窓がある単一円筒面に限り、境界を保持する制限付きのメッシュ化を優先。境界順3通りで窓2つと境界3本が残り、普通の閉じた円筒で頂点・三角形が変わらないことを確認。旧版の誤判定を再現し、Linux 2件合格。一般のB-rep、STEP、体積計算は変更なし。Windows実機・ファイル出力は未検証。
- #2368はLinux全ターゲット合格後のカーネル検証中、Windows未開始でmain未変更。

## 2026-12-19 17:13 JST — GLBの外部検証とSTEP配置情報の中断対策

- 試験用の40×20×80 mmモデルをNODESの通常のGLB書き出し処理で出力し、Blender 4.3.2で実際に開いて座標を測定。Y上向きの寸法と独立した突起の位置が合い、1,000倍拡大した対照と、同じ全体寸法のまま突起だけずらした対照を検出。元のGLBは不変。描画比較・Khronos Validator・Windows/iPadは未検証。
- [Draft #2373](https://github.com/07egta/NODES/pull/2373) `01027783b1a8437c5e5e7437fdafbd121e7af575`: 空ルート除去で配置IDがずれないことと、65形状の読込途中に中断すると部分情報を返さず、再読込で全件復元することを確認。Linux8件合格。変更はテストのみ。

## 2026-12-19 17:23 JST — 上書き確認のキー操作とglTF／GLB外部検証

- [Draft #2378](https://github.com/07egta/NODES/pull/2378) `b069de09a4b634af7b4140aa96731ab9079e78bf`: Enter長押しの自動リピートで上書き確認を通過してしまうことを通常保存で再現。修正後は保存・STLの両方で確認を維持し、押し直しだけで選択。既存の書き込み処理は変更せず、Linux28件合格。
- [Draft #2377](https://github.com/07egta/NODES/pull/2377) `d729213ad37ee9b16aef6ddd9ed91e36f2fd1fda`: 日本語パスに書き出したglTF・GLBをBlender 4.3.2で比較し、各部品の寸法と位置が一致。glTFは単一の埋め込みバッファでBINなし。ネイティブ1件、外部4件合格、両原本は不変。再現手順とテストのみ追加。Validator・画面描画・Windows・iPadは未検証。
- #2368はLinuxカーネル試験まで合格し、配布用ビルド中。Windows未開始、main未変更。
- [Draft #2376](https://github.com/07egta/NODES/pull/2376) `60ad447a8958a1e551f841a6fe3676dc6d4723af` に追加検証。窓1つの開いた円筒は従来の頂点・三角形と完全一致。窓2つの円筒を実際にOBJへ出力し、再読込後も両方の窓と3本の境界を確認。Linux4件合格、追加差分はテストのみ、Windows未検証。

## 2026-12-19 17:32 JST — STEPの斜め押し出し面と書き出し画面の互換確認

- [Draft #2379](https://github.com/07egta/NODES/pull/2379) `26885ee42fb52ad07193451b5d91835150c10e19`: 直線の斜め押し出しで遠い位置の輪郭が生成面の範囲から外れることを再現。斜め・直交の読込結果が開いた面のまま面積2 mm²と位置を保つことを確認。平行で面を作れない入力は拒否。Linux12件合格。直線以外の押し出しは変更なし。外部CAD・Windows未検証。
- #2372の単位表示と#2375の保存先表示を同じコードに組み合わせ、各機能を含むLinux UIテスト15件合格。組み合わせ確認のみでmain未変更。

## 2026-12-19 17:42 JST — 配置後の円筒と保存画面の組み合わせ検証

- [Draft #2376](https://github.com/07egta/NODES/pull/2376) `5b3824eeb2f0946646f384ec21e648bb3ee6f8dd`: 円筒の軸を入れ替える回転と平行移動の後も、窓2つ・境界3本・面の向きが保たれることを検証。OBJ再読込など既存のケースと合わせてLinux5件合格。追加はテストのみ。移動後のファイル書き出し自体、Windows実機は未確認。
- #2374と#2378を同じ保存画面コードに組み合わせ、移動後のファイル名入力と上書き時のEnter長押し対策を含むLinux29件合格。新しいPRだけのマージやmainの変更はなし。

## 2026-12-19 17:52 JST — STEP回転面の範囲とLinux配布チェック

- [Draft #2380](https://github.com/07egta/NODES/pull/2380) `11bf52c5e8b7dd1f39c92b32177c35e2f88defba`: 軸と交差しない直線を回転させるとき、必要な高さ10〜12 mmまで曲面が届かないケースを再現し、軸方向の範囲を保持。曲面の式と既存の円筒の表裏を含めLinux11件合格。実ファイルの切り抜き境界・外部CAD・Windowsは別検証。
- [#2368のCheck](https://github.com/07egta/NODES/actions/runs/50458110357): Linux完了、配布ファイルID 17300404152生成済み。Windowsは全ターゲット試験中。mainは未変更。

## 2026-12-19 18:02 JST — 分割STLの確認操作と実ファイルの回帰検証

- [Draft #2381](https://github.com/07egta/NODES/pull/2381) `ab713ebf01f06d2e3c0323b57e801d8c66964a86`: Enter長押しで分割STLの連番2ファイルが置き換わった旧版を再現。修正後は押し直すまで2ファイルが不変で、確定後は両方が読めることを確認。無関係なファイルは不変。Linux14件合格。
- [Draft #2380](https://github.com/07egta/NODES/pull/2380) `4774daabe394de30131f5f5c88005922d69cbe1c`: 四分の一のSTEP回転面を実ファイル入力から読み込み、警告なしの開いた1面、輪郭と面の向きを検証。解析面積51.34007155 mm²との差は0.12 mm²未満。Linux12件合格、テストのみ追加。
- [Draft #2376](https://github.com/07egta/NODES/pull/2376) `db641665ec4d5736770cbedb886ca606223612f2`: 回転・移動した円筒面をバイナリSTLへ書き出し、座標・法線と再読込後の窓2つ・境界3本を確認。最大座標成分の丸め差0.000015185 mm。Linux6件合格、テストのみ追加。実機印刷・Windowsは未検証。

### 12/19 18:12 JST / 色付きPLYとSTEP修正の組み合わせ
- [Draft #2382](https://github.com/07egta/NODES/pull/2382) `1889573da8efcfbdf24780ae63350ae74d4b1852`: NODESで生成した色付きPLYをBlender 4.3.2で数値検証。結合ファイルと番号付きの分割2ファイルで色・位置が一致し、RGBだけ交換した対照では位置を変えず色が反転。Linuxネイティブ2件＋外部4件合格、外部検証は同じ元ファイルで2回再現。描画色、単位の初期設定、Windowsは未検証。
- Draft #2379と#2380を同一ソース上で組み合わせ、斜め押し出しと四分の一双曲面のSTEP実ファイル読込を含む15件がLinuxで合格。別PRの変更箇所が干渉しないことの確認で、main統合ではない。

### 12/19 18:22 JST / STEP書き出し・再読込と書き出しUIの検証
- [Draft #2380](https://github.com/07egta/NODES/pull/2380) `f414dbf2d8fe9e9edebabf0299aef6f47c679505`: 双曲面をSTEP実ファイルに書き出し、開いた面が回転曲面を参照することを解析してから再読込。面積・輪郭・向きの検証を含むLinux13件合格。別CAD・Windowsは未検証。
- #2372・#2375・#2381をローカルで組み合わせ、単位表示、書き出し先候補、長押しでは分割ファイルを上書きしない確認を含むLinux16件合格。main統合ではない。

### 12/19 18:34 JST / Windows試験のコンパイル修正とローカル検証
- [#2368](https://github.com/07egta/NODES/pull/2368) の前回CheckはLinux成功、Windows専用テストが廃止済み `save_favorites` を参照してコンパイル失敗。現在の設定書込に合わせたテスト修正 `6636f1da73816c0030e5e8f6f9f62c36699b3f84` を同じPRへ反映。LinuxでテストモジュールのAPIをコンパイルし、設定関連49件合格（4件無視）。Windows専用条件の実行は未確認。[新しいCheck](https://github.com/07egta/NODES/actions/runs/50471390225) を開始、main未統合。
- 隣接する2枚の円筒面で片方の小窓が埋まるのを再現し、修正候補で面の順序2通りとも小窓2つを保持。共有弧20区間とLinux7件を確認。移動後の追加検証中、未公開。
- 日本語名GLBを実際に保存・再読込し、既存STLが変わらないことをLinuxの組み合わせ17件で確認。PR単体で追加検証中。

### 12/19 18:42 JST / 円筒面プレビューと日本語名GLBのPR反映
- [Draft #2376](https://github.com/07egta/NODES/pull/2376) `a486b02dc074eff88dda425c78742967ae54c447`: 隣り合う2枚の同じ円筒面のうち片面で小窓が埋まる問題を修正。面の順序2通りと回転・平行移動後も小窓2つを保持し、共有弧20区間と境界3周を検証。Linux7件合格。新しい2面条件はプレビューのみ、Windows未検証。
- [Draft #2375](https://github.com/07egta/NODES/pull/2375) `f2e3c5e8b9090abb58d8f70ef9f5deeac8a44f2a`: 日本語ファイル名のGLBを書き出し・再読込し、元のSTLのバイト列が変わらないことをテスト。単独Linux15件合格。WindowsのIMEやOSの画面操作は含まない。

### 12/19 18:45 JST / 双曲面STEPの外部読込
- [Draft #2380](https://github.com/07egta/NODES/pull/2380) `99a5cafd5380db3d757c9b4a87cb765f585e6664`: 傾けた入力の実ファイル往復を追加しLinux14件合格。実際のNODES書き出し2件をOpen CASCADE（OCP 7.8.1.1）で読み、いずれも開いた1面・4辺、面積51.3400715497 mm²、内外の点と法線向きを確認。手書き最小入力はOCCTで転送できる製品ルートを持たず、外部読込成功はNODES出力に限定。Windowsは未検証。

### 12/19 18:54 JST / V3複数出力の最新差分を検証
- [Draft #2318](https://github.com/07egta/NODES/pull/2318) `9e3d6e64fbfb2ef500c0915b7640fe6f8cadf8cb`: 公開差分10ファイルを照合して新規ビルドし、V3閲覧画面4件、複数出力ライブラリ27件、List Item の必要な出力だけを計算する統合テスト4件がLinuxで合格。元作品への書き込みなし、通常編集画面への実装やWindows実機は別。
- #2376 `b555aa5c817b6cc8284d86dcbdb13a03011ae08b` と #2380 `23955129792735059fb879c449ad56c435a5622d` の整形のみを修正し、ローカルの全体fmt確認を通した。機能や試験条件は変更なし。

### 12/19 18:57 JST / V3でたどった配線を明示
- [Draft #2383](https://github.com/07egta/NODES/pull/2383) `90f46770f76b27447d95f9fc5fd7cb23f39eda0b`（#2344に積み重ね）: 同じノード間の−1/+1出力をTabとEnterでそれぞれたどり、端子の安定IDと入力キーを表示。旧版ではノードは移るが配線表示なし、修正後Linux5件合格。Enter長押しで逆側に戻らず、V3ファイルのバイト列と副ファイルは不変。通常編集・OSのアクセシビリティ・Windowsは未検証。

### 12/19 19:02 JST / 内向きSTEPとLinux CI
- [Draft #2380](https://github.com/07egta/NODES/pull/2380) `19a15ea1136d787d249b73024e44de64f9eceb77`: 内向き指定の開いた双曲面を検証。NODESの書き出しと再読込で内向きが保たれ、OCCTでも測定3点が内向き。面積と4辺の境界は同じ。Linux15件、実出力の外部読込3件合格。閉じた立体やWindowsは未検証。
- [#2368](https://github.com/07egta/NODES/pull/2368) 修正後のCheck 50471390225でLinuxの全ターゲット試験が合格。カーネル、Windows、配布物はまだ別途確認。main未統合。

### 12/19 19:08 JST / V3配線の出力名とテストのLint
- [Draft #2384](https://github.com/07egta/NODES/pull/2384) `1ad61b2c4ceedfc8b059f6acecec5aa2e05c7fe3`（#2357に積み重ね）: 同じ安定ID 1を持つPoint XとDispatch Aを、配線の発生元ごとに区別。符号付きList Item・入力順・ファイル不変も確認。実V3を開くLinuxテスト6件合格。通常編集とWindowsは未検証。
- [Draft #2376](https://github.com/07egta/NODES/pull/2376) `0207cc5771192b94dcb79d028c9fc66cb162a582`: hosted Clippyが指摘したSTLテストの固定長レコード走査だけを修正。Linux8件とfmt合格。新しいGitHub結果は未確認。

### 12/19 19:18 JST / 円環STEPの読込不良を再現
- 軸からずれた水平な直線を回転して作る円環面で、半径10〜12 mmの境界に対し基底面が5.368〜5.530 mmに縮まり、実ファイルで「境界が面上にない」ため三角形化できないことを再現。Linuxの再現2件。修正候補を作成し、再試験待ち。未公開。
- #2368の正確な修正後CheckはLinuxカーネル試験にも合格し、Linuxデスクトップ・コンソールのビルド中。Windows・配布物・main統合は未確認。

### 12/19 19:23 JST / STEP円環面とV3絞り込みの修正
- [Draft #2386](https://github.com/07egta/NODES/pull/2386) `fb8d5c7c450d2c40fe795eb1bcefba19fd79438d`（#2380に積み重ね）: 軸からずれた水平な生成線について、半径から一方の枝の範囲を求めるよう修正。半径10〜12 mmの円環面でLinuxの再現2件、修正後17件合格。実STEPの表示境界、面積、向き、内外を確認。再出力・外部読込・Windowsは未確認。元の無限直線表現の規格適合は保証しない。
- [Draft #2385](https://github.com/07egta/NODES/pull/2385) `f3df6374bf71db7bcfd8160d596334ac9e268aea`（#2384に積み重ね）: 検索条件を保持したまま一覧外の接続先を選択。TabとEnterで2本の符号付き配線を識別、長押しで逆へ戻らず、絞り込み解除で該当ノードを一覧に表示。実V3ファイルは変更なし。Linux6件合格。#2383の単独版とは併用前提にしない。

### 12/19 19:31 JST / 円環面を別CADでも1面として保持
- [Draft #2387](https://github.com/07egta/NODES/pull/2387) `fa226b931c25a9d2a63351551a4f6417c10d7553`（#2386に積み重ね）: 円環面を書き出す際に明示的な解析平面を使用。従来の書き出しではOpen CASCADEが3面へ分割し、積分面積は約40.6481 mm²。修正後の実ファイルは1開シェル・1面・境界4辺・ソリッド0、解析面積34.5575191895 mm²、内外の点と+Z法線を確認。Linux18件と出力・再読込、独立したOCCT読込に合格。Windows・一般の円環面は未検証。

### 12/19 19:37 JST / 修正後のLinux配布版とSTEP出力対照
- [#2368のCheck](https://github.com/07egta/NODES/actions/runs/50471390225): 修正後の正確な合成コミット `ccce46d510189f2644e6bebebcef9ca6321078da` のLinuxジョブが成功し、配布版CLIの実行を確認。Linux成果物 17305481444、Windowsジョブ155749606893は全ターゲット試験中。Windows配布物なし、main未統合。
- [Draft #2387](https://github.com/07egta/NODES/pull/2387) `59aecca3d17c9bd35b695bad17203e43d0153e73`: 片側の2方向で平面の向きが正しく切り替わり、軸との最短点をまたぐ区間や非水平の生成線を平面に置き換えないことを、内部表現のテストで確認。Linux19件合格。外部で逆方向を書き出す試験は未実施。

### 19:48 JST: V3の長い配線一覧をキーボードで移動

- [Draft #2388](https://github.com/07egta/NODES/pull/2388) `65a7e739fa2064f7c72ddaf80b04212a9cfd78c8`（#2385に積み重ね）。Tab/Enterで詳細の前後ページへ移動し、画面外にあった配線の接続先を選べる。表示後に得られる実際のスクロール範囲で終端を判定する。
- Linuxのネイティブアプリ側テスト7件合格、失敗0。64本の配線を持つV3作品で、通常幅とページ操作ボタンが折り返す幅で末尾までの進行・前後移動を再現。通常幅で意図した接続先へ移動し、元の作品ファイルや接続順を変えない。Windowsの実機GUIは未確認、main未統合。
- 次は必要チェックの通過を待ち、独立してSTEPの平面変換で内周トリムが失われないかを実書き出しと外部読込で検証する。

### 19:54 JST: STEPの平面変換で内周トリムを確認

- [Draft #2387](https://github.com/07egta/NODES/pull/2387) `5aef4fe8bc6eecb70dab0c8c6855bfe577eccce5` に試験を追加。製品ロジックは変更なし。半径10–12 mmの四分円環に0.5 mm角の穴を加えた作品をNODESで実際にSTEP保存し、再読込後も穴を通る光線だけが面を貫通することを確認。
- OCCT 7.8.1.1でも平面1面、境界2本、8辺、上向きの法線、面積34.3075191895 mm²を確認。独立作成した穴付き平面は同じ検査に合格し、穴なしのNODES出力は不合格。Linuxの関連試験20件合格、失敗0、任意試験2件未実行。Windowsとmainは未確認。
- 次は生成線の半径が減る向きの実書き出しで同じ穴と法線を確認する。STEPを組み立てる前のB-rep変換で面・輪郭を確認し、内部データの採番を形状比較に使わない。

### 20:06 JST: V3配線の移動元へ戻る

- [Draft #2388](https://github.com/07egta/NODES/pull/2388) `a429e2f8e5b4e639e9eaf4d00ee198037139de52`。接続先を開いたあと、Tab/Enterで直前のノードへ戻れる。たどった線の向きにかかわらず、実際の移動元のIDを使う。
- Linuxのネイティブアプリ側7件合格、失敗0。元のノードが検索結果に出ない状態で戻り、検索文字列・作品ファイルを保持。修正前は戻る操作がなく再現用試験が失敗。ボタンが増えて既存の逆向き接続を隠してしまう途中案も試験で検出し、短い接続ラベルとボタンを同じ行に収めた。Windowsの実機GUIとmainは未確認。
- 次は全周円環のSTEPで、内周を閉じたまま不要な継ぎ目を作らず書き出せるかを確認する。

### 20:08 JST: 全周円環のSTEPを再読込

- [Draft #2387](https://github.com/07egta/NODES/pull/2387) `5aef4fe8bc6eecb70dab0c8c6855bfe577eccce5` 相当の製品コードで、追加したローカル試験（ソースblob `16a9628f343a03e391debe307c3718ff031cb036`）を実施。全周円環を実際にSTEP保存してNODESとOCCT 7.8.1.1で再読込し、上向きの平面1面・独立した閉じた輪2本・面積138.2300767580 mm²を確認。中央の穴と、継ぎ目が出やすい角度の前後を別々に検査した。
- Linuxの関連試験24件合格、失敗0、任意試験2件未実行。既存の平面・半円分割の対照に加え、生成線の半径が減る向きでの別のSTEP出力も、穴と上向き法線を保った。製品コードは変更なし。追加試験はまだPRに含めておらず、Windowsは未検証。
- 次はWindows CIの同一SHAの結果と、別ウィンドウで開く試験形式エディターのファイルメニューを確認する。

### 20:14 JST: 円環の意図した2面分割をSTEPで保持

- [Draft #2387](https://github.com/07egta/NODES/pull/2387) `5a00c95f8bf8b43b33cf44d6cbbbfd9ade2cf5bf` に、全周円環と、共有する放射状の2辺で北・南に分けた開いた円環の回帰テストを追加した。製品コードは変更なし。
- 実際に書き出した2面のSTEPをNODESとOCCT 7.8.1.1で開き、1シェル・別々の平面2面、それぞれ69.115038379 mm²、両端の共有辺が反対向きに使われることを確認。1面の円環では逆に、内周と外周だけで不要な継ぎ目はない。
- Linuxの関連試験26件合格、失敗0、任意試験2件未実行。これは開いた面を保つ試験であり、閉じた立体の面結合の証拠ではない。Windowsは未検証、mainは未統合。

### 20:18 JST: 試験形式の複数出力エディターをメニューから開く

- [Draft #2389](https://github.com/07egta/NODES/pull/2389) `285e173440f4c64d12aa13b8d8eece9c66fddcef` は「ファイル → 複数出力の配線を編集…」を追加。同じアプリの専用編集画面を別プロセスで指定し、現在開いている作品を切り替えない。試験形式以外を変換しない。保存先は既存エディターのコピーのみ。
- Linuxの関連試験30件合格、失敗0。同じバイナリで日本語・空白入りファイル名、コマンド引数の境界、厳格な形式読込、キャンセル、編集中の作品と元ファイル2個が変わらないことを確認。既存のファイル選択と配線・Undo・コピー・再読込も再試験した。別ウィンドウの実起動は模擬、Windows未検証、mainは未統合。
- 次は実配布版から別ウィンドウが起動することと、必要なCIを確認する。

### 20:25 JST: 閉じた円環で意図した上面分割だけを保持

- [Draft #2387](https://github.com/07egta/NODES/pull/2387) `5a00c95f8bf8b43b33cf44d6cbbbfd9ade2cf5bf` の製品コードを使い、同じ閉じた立体の上面を2面に分割してから、保持指定あり／なしの2ファイルを実際に保存した。NODESとOCCT 7.8.1.1の両方で、指定ありは2面、なしは1面として開いた。指定した2辺は元の方向を保つ。
- 上面積138.2300767580 mm²、体積276.4601535159 mm³、貫通穴は2例で同じ。Linux関連試験27件合格、失敗0、任意試験2件未実行。追加ローカル試験のソースblob `53c03bdf793be8d35e186129cae1dcdf94e0a511`。製品変更やmain統合ではなく、Windowsは未検証。
- 次は開いた円環と円筒が共有する辺を、面の向きと独立CAD読込まで検証する。

### 20:32 JST: WindowsのGHX試験で改行差を修正

- [#2368](https://github.com/07egta/NODES/pull/2368) 旧Windowsジョブ `155749606893` はライブラリ1,463件合格、1件失敗、64件未実行。CRLFのチェックアウトで複数行のLF文字列が一致せず、古い形式のテスト用XMLが作られなかった。失敗は実際のGHXパーサーより前。
- 修正 `c14f0f3054e41e37344c799ccbb68f206eb36b24` は試験データ作成時だけLFにそろえ、2種類のレイアウトそれぞれをLFとCRLFで試す。読み込み本体は変更なし。旧置換の失敗をローカルのRustで再現し、作成した4ファイルをLinux CLIで検証。元XMLのバイト保持、未解決接続1件、出力・接続元を追加しないこと、変換拒否を確認。
- [新しいCI](https://github.com/07egta/NODES/actions/runs/50482102500) は実行中。旧Linux配布物を新しいSHAの結果とはしない。旧Windows配布工程は未実行。main未統合。

### 20:35 JST: 複数出力エディターの形式案内と、STEPの正確な面積

- [Draft #2389](https://github.com/07egta/NODES/pull/2389) `0500c10596d36d1bbc04c4c1d8a1c5162101ccf7` で通常形式の作品を選んだとき、どこから開き直せるかを日本語で表示。技術的な詳細は開いたときだけ出し、ファイルを変換・上書きしない。実際の非同期読み込みと描画試験で確認し、ファイル選択・複数出力編集のLinux関連試験64件合格。Windows実機と別プロセスの起動は引き続き未確認。
- [精密面積の課題 #407](https://github.com/07egta/NODES/issues/407) の切り分けでは、原点付近と (10000, -8000, 1000) mm 移動した全周円環、および角穴のある四分円環をSTEP経由で再読込。テッセレーションに頼らない既存の面積計算が、解析解と10⁻⁸ mm²以内で一致した。Linux関連試験27件合格、失敗0、任意試験2件未実行。こちらは追加検証のみで製品変更なし。

### 20:37 JST: 円環と円筒をつなぐ外周をSTEPで保持

- [Draft #2387](https://github.com/07egta/NODES/pull/2387) `5a00c95f8bf8b43b33cf44d6cbbbfd9ade2cf5bf` の製品コードでローカル検証。NODESの実書き出しをNODESとOCCT 7.8.1.1で再読込し、上向きの平面1面と外向きの円筒2面が同じ外周2辺を共有。閉じていない側のリング2本と、面積364.4247478164 mm²を確認した。
- 初回の失敗は、Z座標が丸めで3 mmと完全一致しない上面の三角形を円筒側として扱った試験条件。高さの比較を試験だけで変更し、法線の向き、辺の共有、再読込を独立に検査した。製品コードは変更なし。Linux関連試験28件合格、失敗0、任意試験2件未実行。追加試験ソースblob `a360a68039dff1f8b10879deb7bf3302c7593e7a`。Windowsとmainは未確認。

### 20:41 JST: V3配線ビューで接続情報をコピー

- [Draft #2388](https://github.com/07egta/NODES/pull/2388) `14d7ceabc41f2770f4fb3c59d51a9b54612cf159` で、既に表示されている接続情報をクリック、またはTab/Enterでコピー。ノードIDと符号付き出力、入力キーを含む。行やボタンを増やして一覧が隠れる途中案は破棄した。
- Linuxのアプリ側試験7件合格、失敗0。新しいEnterでだけ正確なクリップボード命令を1回発行し、押しっぱなし・再描画・戻る操作では発行しない。ページ送り、配線を逆にたどる操作、検索、作品のバイトを保持。OSのクリップボード、Windows実機、mainは未確認。

### 20:48 JST: STEPの合成折れ線で面が消える問題を修正

- [Draft #2390](https://github.com/07egta/NODES/pull/2390) `355fdb798a875e6363c4a1a8aee4e90ec5ba2c6d`（#2387の上）。端点が一致する開いた折れ線の `COMPOSITE_CURVE` を、区間の向きと角を保持して読み込む。隙間や途中の不連続、非対応の区間は拒否する。
- 修正前は4×3 mmの平面を1面も読み込めなかった。修正後は12 mm²のまま、斜めの直線で代用すると失われる角近くの位置にも面がある。関連Linux試験28件合格、失敗0、任意試験2件未実行。元の合成曲線の生データはOCCTで有効な面積を取得できなかったため、他CADで読めると主張しない。次はNODESが保存したSTEPの再読込を別に検証。Windowsとmainは未確認。

### 20:53 JST: 合成境界の再書き出しと、同じ画面でのファイル再選択

- [Draft #2390](https://github.com/07egta/NODES/pull/2390) `355fdb798a875e6363c4a1a8aee4e90ec5ba2c6d` と同じ製品コードで、修正後に読んだ長方形を実際にSTEPへ保存。保存したファイルをNODESとOCCT 7.8.1.1で開き、境界の角と面積12 mm²を保持した。出力は折れを保つ一次スプラインの境界。元のCOMPOSITE_CURVE表記を保持したとは主張しない。Linux関連29件合格、失敗0、任意2件未実行。
- [Draft #2389](https://github.com/07egta/NODES/pull/2389) `da9ceca4b6a4de1c75af22797d3ab91ecf0a3e37`。通常形式を試験形式のエディターに渡したあと、同じ画面から別の作品を選べる。実際の非同期読み込みテストを通し、キャンセル後も再選択でき、厳格な形式判定は変更せず、両方の元ファイルと履歴を保持することを確認。Linux64件合格、失敗0。Windows実機とmainは未確認。

### 21:00 JST: 傾いたSTEP曲面の読み込みと複合境界の保護

- [Draft #2391](https://github.com/07egta/NODES/pull/2391) `7b93769877d8cb0bc89551650cdf21c022cc5834`。STEPに整数比で記録された回転軸と断面線の直交を厳密に確認し、正規化時の丸め誤差によって正しい平面が別の曲面に化けるケースを修正。半径10～12 mmの傾いた環状面を警告なしで読み込み、関連Linux試験26件合格、失敗0、任意2件未実行。小さな実傾斜は吸収せず、STEP書き出しとWindowsは未確認。
- [Draft #2390](https://github.com/07egta/NODES/pull/2390) に `b733a83267854a91097cd65c9d2659dc62e05300` を追記。未対応の明示的な複合曲線の切り抜きは、全区間にすり替えず拒否する。別名参照の奥にある場合も同じで、対応済みの開いた折れ線は引き続き読める。関連Linux試験31件合格、失敗0、任意2件未実行。mainへの統合とWindowsは未確認。

### 21:08 JST: 傾いた環状面のSTEP保存と再読み込みを修正

- [Draft #2391](https://github.com/07egta/NODES/pull/2391) `3545769d8b0966d6ebc91966818b4af821523431`。旧出力は丸められた方向を回転面として保存し、厳密な再読み込みに失敗。元のデータで整数比の直交を厳密に証明でき、対象区間の半径が増加する場合だけ明示的な平面を維持する。
- 実際に保存した同一STEPをNODESとOCCT 7.8.1.1で開き直し、1開放面、4辺、面積34.5575191895 mm²、内外境界と表向きの法線を確認した。Linux関連29件合格、失敗0、任意2件未実行。Windowsとmainは未確認。

### 21:17 JST: 配線の履歴ショートカットと、傾いたSTEP面の向きの追加検証

- 複数出力の試験エディターに、配線を元に戻す Ctrl+Z、やり直す Ctrl+Shift+Z／Ctrl+Y を追加。実際の配線ボタンにフォーカスした操作で、既存配線が復元されること、長押しでも1段だけ進むこと、検索・ファイル名・IMEでは配線が変わらないことを確認。main `f93ed856` 基点のローカル候補（対象ファイルblob `2b8f86363995a965ffd27549f8d4c1a0507b500a`）、Linux 37件合格、失敗0。#2350、#2389の各対象ファイルへパッチは適用可能。#2350との構成試験中で、未公開・main未統合。
- [Draft #2391](https://github.com/07egta/NODES/pull/2391) `3545769d8b0966d6ebc91966818b4af821523431` の製品コードを変えず、面と外周の両方を反転して確認。実際の2種類のSTEPをNODESとOCCTで開き、1面・4辺・面積34.5575191895 mm²を保ちつつ表裏の法線が逆になることを確認。Linux 30件合格、失敗0、任意2件未実行。Windowsとmainは未確認。

### 21:25 JST: 配線の履歴と長押し防止を同じビルドで確認

- [Draft #2350](https://github.com/07egta/NODES/pull/2350) `a25668c2e61891d477424dfcd250bce84ed94eb5` の配線ボタンの長押し対策にキー履歴の候補を組み合わせた。実際の配線操作で、Ctrl+Zの復元とEnter長押しによる誤配線の防止を同じLinuxビルドで確認。関連40件合格、失敗0。検証用の対象ファイルblob `3e283f728ba0492aa6a5adb1308e2519b73511f9`。Draftのコード・main・Windowsには未反映。#2389とはパッチ適用確認のみ。

### 21:28 JST: Boolean切り抜きの初回相当を個別キャッシュで計測

- [Draft #2356](https://github.com/07egta/NODES/pull/2356) `c50784dd6dd50f31d43a0dd064dde344cd356b51` の製品コードを変えず、同一バイナリの再構築2回と再利用1回を均等な順序で比較。各回で別々に作った入力を使い、空の体積キャッシュと追加メッシュメモなしを確認後、Cutだけ計測。Linux CPU0/Rayon 1の独立3プロセス、各形状12組ずつ。
- プロセス別中央値は、17穴で約104～107→69～70 ms（34/36組で短縮）、5穴で約30→22 ms（36/36組）。両形状で事前設定の測定揺れ基準を通過。全出力で閉じたトポロジー・出所・履歴・体積ビット一致を確認。Linuxの当該形状・経路だけであり、アプリ全体、Windows、mainの測定ではない。

### 21:35 JST: STEP整数基準点の再現精度と編集中のファイル名表示

- [Draft #2391](https://github.com/07egta/NODES/pull/2391) `3545769d` の上で、同じ傾斜平面を遠い直線基準点で表しただけで、計算した位置が約5.68×10⁻⁸ mm変わることを再現。直交が厳密に証明でき、元の位置も整数で記録された場合だけ、位置の計算を丸め前に行う。2通りの基準点×2通りの配置で高さと開いた環状面の面積を確認。Linux関連30件合格、失敗0、任意2件未実行。ローカル候補、既定STEP許容差の違反や他CAD再保存は未確認。
- 複数出力の試験エディターに「元のファイル」を表示。埋め込みタイトルが同じ2つの日本語作品を320×585の画面で開き、正しいファイル名とコピー操作が見え、親フォルダは見出しに表示されず、元ファイルの内容も変わらないことを確認。長い名前では拡張子を残し、行区切りや表示方向を操作する文字を表示用に置換する。ローカル候補のファイルblob `68ed3006c9d10a234244af09150749ce7779d6e6`、Linux38件合格、失敗0。#2389との組み合わせ検証中。Windowsとmainは未反映。

### 21:37 JST: 丸穴と角穴が混在する非対称形状でBooleanを検証

- [Draft #2356](https://github.com/07egta/NODES/pull/2356) `c50784dd` の製品コードを変更せず、穴の位置が異なる20×30×5 mmの素材で、再構築と再利用の両方を確認。通常の2経路で閉じた形状・履歴・出所・体積ビットが一致。色を付けた素材の2条件では再利用を走らせず、同じ切り抜き形状を保持。高さ3か所の内外判定、重心、体積を独立な値と比較した。Linuxの対象試験1件・4条件合格。この試験は速度計測ではなく、Windows・mainは未確認。

### 21:43 JST: ファイル再選択と画面・配線の改善を一緒に検証

- [Draft #2389](https://github.com/07egta/NODES/pull/2389) `832438aa` の正確なソースに、元ファイル名表示と配線履歴ショートカットの候補を組み合わせた。通常作品を拒否した後の同じ画面での再選択、日本語のファイル名、元の保存データ保持、入力欄・IMEで配線の誤操作が起きないことを同じLinuxビルドで確認。試験39件合格、失敗0。検証用ファイルblob `25dab5aff7eebc53e54e86fef1613da8478d22b2`。ローカル構成であり、既存Draftのコード・Windows・mainには未反映。

### 21:49 JST: 同名作品の再選択と、差演算のキャンセルを検証

- [#2389](https://github.com/07egta/NODES/pull/2389) 基点のローカル構成。通常作品を開けなかった画面から、同じ題名の日本語ファイル2つを実際の選択操作で別々に開き直し、正しい元ファイル名と保存データ保持を確認。Linux関連39件合格、失敗0。試験ファイルblob `29607798def627cd73e3bc42b09a9771ca4b6718`。mainとWindowsは未反映。
- [#2356](https://github.com/07egta/NODES/pull/2356) の切り抜きが内部で成功した直後にキャンセル。再構築・再利用の両方で結果を返さず、同じ入力でやり直すと履歴・形状・体積ビットが一致。対象Linux試験1件・2条件合格。製品コード未変更、Windows未検証。

### 21:53 JST: Linux配布物の実行とセンチメートルSTEP往復を確認

- [#2368](https://github.com/07egta/NODES/pull/2368) の署名付き候補 `da4df4534079795c699a44e328f904f66dd2013e` のLinux CIが成功。成果物17310436598を取得し、外側ZIP、tarと実行ファイルのハッシュを照合。配布物のGUIヘッドレス機能とCLIが同じ826ノードを返し、別作業フォルダからサンプル `01.morph` を11,808三角形のSTLに出力できた。サンプルを変更していない。GUI対話操作は未確認。Windowsの必須試験中でmain未統合。
- [Draft #2391](https://github.com/07egta/NODES/pull/2391) を `7abd7677700ee11f08844ba7d247f1f82431613e` に更新。厳密な整数入力で遠く離れた基準点による平面位置の誤差を防ぎ、小数入力の既存経路は維持。センチメートルで記録された環状面をミリメートルの明示的な平面STEPとして保存し、実ファイルをNODESとOCCTで再読込。OCCTは1開放面・4辺・面積12880.5298797181 mm²を確認。Linux31件合格、失敗0、任意2件未実行。表示メッシュは細かい設定で個別検証したもので、既定表示精度を変えていない。

### 21:59 JST: 長い日本語の自動書き出し名と配布物の複数出力を検証

- [Draft #2392](https://github.com/07egta/NODES/pull/2392) `1f6930d8faadee97f798ff7d374bdcfae2250664`。正当な補助平面の漢字70文字で自動3DM名が284 UTF-8バイトとなり、実際のファイル作成に失敗する問題を再現。自動の名前だけ文字境界で切り詰め、拡張子・日時・連番の余地を確保。通常の日本語70文字、手入力したファイル名は維持。新しい3DM名と連番付きSTL名でファイル作成できることを確認し、Linux関連3件合格、失敗0。Windowsとmainは未確認。
- [#2368のLinux配布物](https://github.com/07egta/NODES/actions/runs/50482102500) の試験形式CLIで、配線を1本だけ差し替えて別ファイルに保存し直した。再読込後も他の出力102は変わらず、対象は219から202になった。古い接続を前提にした再編集は拒否され、別ファイルも元ファイルの変更もない。通常キャンバスの複数出力やWindowsの証明ではない。

### 22:01 JST: 貫通しない切り抜きと、Z方向に離れた工具を検証

- [Draft #2356](https://github.com/07egta/NODES/pull/2356) `c50784dd` の製品コードは変更なし。丸穴付き素材を途中の深さまで切ると、z=2.5 mmの上向き底面が残り、工具の底の面を出所として保持。Z方向に離れた工具ではz=5 mmの元の上面と丸穴を保持。各条件で再利用の有効・無効の2設定を比較し、閉じた形状・履歴・体積ビットが一致。深さ途中の条件では早期経路は成立したが高速化用の再利用は選ばれず、離れた条件では早期経路に入っていない。Linux対象1件・4条件合格。速度やWindowsの証明ではない。

### 22:05 JST: 粗いSTEP表示の境界と、配布物のDispatch出力を検証

- [Draft #2391](https://github.com/07egta/NODES/pull/2391) `7abd7677` の製品コードを変えず、0.03／0.25 mm指定の表示計画を確認。三角形の外周が実際にサンプリングした4辺と一致し、内部の辺は対で整合。内側の穴・外側・扇形の外を埋めず、通常計画と穴埋め禁止計画も一致した。三角形の面積はサンプリングした多角形と一致するため、粗い表示面積と解析面積の差を分けて扱える。保存前後でLinux31件合格、失敗0、任意2件未実行。Windowsや対話的な描画の検証ではない。
- [#2368のLinux配布物](https://github.com/07egta/NODES/actions/runs/50482102500) の試験形式CLIで、DispatchのA・Bが別々の値を出し、空の枝も維持することを確認。別ファイルへの保存・再読込でB側の配線先だけをAに変え、他の配線は不変。古い配線を前提にした再編集は拒否し、元データを上書きしていない。標準キャンバスの編集機能を追加したわけではない。Windowsの必須試験はまだ実行中で、mainには未統合。

### 22:13 JST: 予約名を作品名にした場合の自動書き出し候補

- [Draft #2392](https://github.com/07egta/NODES/pull/2392) `ae731559bef06572ce6cc38ca72d017f720c4770`。作品名が NUL、COM¹ などの場合、自動候補だけ接頭辞を付けて通常のファイル名にする。書き出しとWindows側が使う既存の予約名判定を共通化し、手入力された予約名はファイルシステムを調べる前に拒否。UTF-8の長さ対策と通常の名前を維持。Linuxで通常の候補ファイルを実際に作成し、関連31件合格、失敗0。Windows実機・mainは未確認。

### 22:14 JST: cmとインチが混在するSTEPを保存して寸法を照合

- [Draft #2391](https://github.com/07egta/NODES/pull/2391) `7abd7677` と同じ製品コードで、同じ座標をcm表現とインチ表現に分けた1ファイルを読み、実際にmmのSTEPへ保存。再読込した2枚の傾斜面をNODESとOCCTで照合し、円環の半径400／420 mmと1016／1066.8 mm、向き、開いた境界を確認した。OCCT面積は約12880.53／83100.03 mm²。Linux関連32件合格、失敗0、任意2件未実行。製品コードの追記なし、Windows未確認。

### 22:25 JST: 同じ極小重みを持つSTEP NURBS曲面の接線を修正

- [Draft #2393](https://github.com/07egta/NODES/pull/2393) `df4a93b0c737e5e32f248e260d51d1bb9d84ec43`。全制御点の重みが (10^{-170}) で等しい曲面は、単位重みと形が同じなのに接線がNaNになった。極小かつ全て同じ正の重みの場合だけ正規化し、ばらつきのある重み・曲線・許容差は変更していない。
- Linux関連12件合格、失敗0。境界4辺で囲まれた曲面を実際に保存し、NODESとOCCT 7.8.1.1で再読込。開いた曲面1枚と独立に計算した面積約6.34671 mm²、面上の点を確認。元コードでの失敗は接線の回帰試験で、全体の保存失敗を再現したとは主張しない。Windowsとmainは未確認。

### 22:27 JST: 面が接した場合と1/64 mm切り込んだ場合を検証

- [Draft #2356](https://github.com/07egta/NODES/pull/2356) `c50784dd` の製品コードは変更なし。工具が少し離れる場合と面がぴったり接する場合は、素材の上面z=5 mmと体積を保持。1/64 mmだけ切り込むと、z=4.984375 mmの底面、工具の底由来の履歴、底面の上下の内外を確認できた。体積差は0.1875 mm³。再構築と再利用を許可した設定の双方で閉じた形状・履歴・体積が一致。Linuxの対象1件・6条件合格。新しい速度やWindowsの証明ではない。

### 22:32 JST: 選択を変えても前のレイヤー名と色が残る問題を修正

- [Draft #2394](https://github.com/07egta/NODES/pull/2394) `a5796902f865833eae9212833753b5f916b3cc3b`。チェックボックスで「外装」から別の単独レイヤー「内装」に切り替えると、以前の名前と色が編集欄に残った。選択対象が変わって1つになった時だけ、正しい名前と色を編集欄に反映する。同じレイヤーを表示中の下書きは再描画で消さない。
- Linux関連9件合格、失敗0。実際のeguiチェック操作で再現と修正を確認し、選ぶだけでは元のレイヤーが変わらないことを確認。適用ボタンや実機Windowsの試験ではない。mainは未反映。

### 22:36 JST: 編集直後の古い3D形状を操作対象にしない

- [Draft #2395](https://github.com/07egta/NODES/pull/2395) `f1ed328d4db2d6794bec58bdf95eeb7af9bdf03a`。編集が先に起き、再計算要求をまだ出していないフレームで、古い形状のクリックが選択を奪う不具合を再現。表示は保持しながら操作対象から外す。同じ判定を一時表示・カメラの選択対象・ケージ等で使い、判定を重複させない。
- 実際のeguiによる3D表示で、現行の形状はクリックで選べるが、同じクリックを編集前の形状で放した場合は選択が変わらないことを確認。Linux関連18件合格、失敗0、任意2件未実行。Windows、対話的GPUの性能、mainは未検証。

### 22:44 JST: 重みの比を保ってSTEP曲面の接線を復元

- [Draft #2393](https://github.com/07egta/NODES/pull/2393) `d2648d7dc62ff2ffd4f65677fc0d3fa3d7e4d63c`。互いに近い正の正規化数の重みを一律に極小化すると、従来は点が合っていてもU/V接線がNaNになった。2のべき乗で共通の倍率だけを除き、重みの比と形状を保つ。最大値が1e−100未満、かつ最小値が最大値の1/16以上の場合に限定。通常スケール・比1:1024のグリッドはビット単位で不変。
- Linux 13件合格・失敗0。解析式と点・両接線・法線を比較。以前の実ファイルと独立OCPの証拠は均一重みのケースのみ。非均一ケースの実ファイル往復、Windows、mainは未検証。#2368はLinux完了、Windowsテストとmainの必須Check待ち。

### 22:47 JST: Windows CIの設定テスト4件と、一時複数選択で消えるレイヤー下書き

- [#2368](https://github.com/07egta/NODES/pull/2368) の旧Windowsジョブは、GHXを含むライブラリ1,464件が成功後、設定テスト4件で停止。CRLFに変換済みのチェックアウトに同じ変換を重ね、CRCRLFを作っていた。製品の設定読み込みには触れず、テスト側だけLF/CRLFを明示的に生成。実際の設定・ファイル処理モジュールのLinux試験で旧4件の失敗を再現し、修正後はCRLF/LFそれぞれ26件合格。PR更新 `8c3e3e872c3860384bca57b9d8cbf43f8a330409`。新しい[必須Check](https://github.com/07egta/NODES/actions/runs/50494925418) は実行中で、Windowsの最終確認・ZIP・main反映は未完了。
- [Draft #2394](https://github.com/07egta/NODES/pull/2394) `ff81b8d3d22e4410ecb7e7729e6f34cdf0760dc4`。レイヤーAの名前と色の未適用変更は、A+Bを一時選択してAへ戻っても維持。別レイヤーの単独選択ではその値に切り替える。eguiの実クリックで旧Draftの失敗を再現し、修正後Linux 9件合格、失敗0。実機Windowsと適用ボタンは未検証。

### 22:53 JST: 実際のSTEPで曲面トリムを確認し、設定テストを実行ファイル全体で再試験

- [Draft #2393](https://github.com/07egta/NODES/pull/2393) の均一重み修正版 `df4a93b0c737e5e32f248e260d51d1bb9d84ec43` に、斜めに配置した曲面の中だけを切り出す試験を追加して手元検証。重み1と1e−170でネイティブ保存・再読込し、元の曲面上でもトリム外にある4点には面が出ないことを確認。極小の実ファイルを独立OCCTでも開き、閉じていない面1枚、境界4辺、面積1.571382607955 mm²、法線正常。実ファイルSHA-256 `4f90300a4d8e430e3d8a94677b7663534da4ce5203f545407b9bbefc46a60faa`。非均一も含む現行PRとの組み合わせは再試験中。
- [#2368](https://github.com/07egta/NODES/pull/2368) の設定ツール本体をWindowsと同じ事前CRLFの試験データでLinux上で実行。旧テストは31合格・4失敗を再現、修正後は35合格・失敗0。製品の設定処理は変更していない。[新しいCI](https://github.com/07egta/NODES/actions/runs/50494925418) は実行中。
- [Draft #2356](https://github.com/07egta/NODES/pull/2356) の局所Boolean試験：同じ曲線境界のソリッドに宣言公差0.001 mmを付けると、向きの再利用が拒否され、外すと再び適用される。3条件の体積・閉じた構造・履歴が一致。計測速度・STEP取込全体の保証ではなく、追加の本体変更やmain反映なし。

### 22:57 JST: 新規レイヤーに前の色が残る問題を修正

- [Draft #2394](https://github.com/07egta/NODES/pull/2394) `698622dd4ceed6c93c0515cace3781bdda1d450b`。別の色を下書きして子レイヤーを作ると、作成済みモデルは既定の色でも、編集欄が前の下書き色のままになるのを実クリックで再現。新規作成時は、新しく選ばれたレイヤーが保存している既定色を編集欄にも反映する。名前欄が作成直後に空になる従来動作は維持。Linux関連9件が合格、失敗0。Windows、独立した新規ルート作成操作、色の適用ボタンは未試験。main反映なし。

### 22:59 JST: STEPのトリム試験を現在のPRに統合

- [Draft #2393](https://github.com/07egta/NODES/pull/2393) `da47c91553d9fbe55c6fa5755e86400090336203` に均一重みのトリム回帰を追加。均一と非均一の修正が共存する木でLinux曲面試験13件合格。均一重みの実出力は旧検証と完全に同じSHA-256 `4f90300a4d8e430e3d8a94677b7663534da4ce5203f545407b9bbefc46a60faa`。独立OCCTで面積1.571382607955 mm²、面1・境界4を再確認。非均一の物理出力、Windows、mainは未検証。

### 23:05 JST: 非均一の極小重みでも実STEPのトリムと曲線断面を確認

- [Draft #2393](https://github.com/07egta/NODES/pull/2393) `f7c6f03fd789ef1c873bec64a79831fbe0e3930e` に非均一の物理交換回帰を追加。元の比1:2:4:8は出力でも制御点の並びに対応して保持。独立OCCTで開いた面1枚・境界4辺、面積1.046286125161 mm²（解析値1.046286281599）、面の向き、曲線であるべき断面と外側の余分な面がないことを確認。実出力SHA-256 `f833d7e8bafc42545b2fb386ac318d3284c13ecccafadaea1178db88e82a49e9`。Linuxの曲面試験14件合格。Windowsとmainは未確認。
- 複数出力の名前付き配線を空き入力へ一度に移す処理をローカル検証。Bだけ移動し、Aと空のデータ枝を維持。Undo・別名保存・再読込、古い操作や循環の拒否を含むLinux 7件合格。試験版エディタの実クリックへの接続は実行中。通常キャンバスには未反映。

### 23:13 JST: 左右反転した切り抜きで面の表裏と履歴を検証

- [Draft #2356](https://github.com/07egta/NODES/pull/2356) 系のローカル試験。丸穴と角穴を持つ非対称ソリッドを左右反転し、修復後に向きの情報を再利用する場合と最初から作り直す場合を比較。穴の位置、角穴の内壁の向き、符号付き体積（両条件とも2877.334726586508 mm³）、閉じた形状、面の出所と履歴が一致。関連Boolean Linux試験25件合格、失敗0、3件は対象外。1形状の正しさの検証で、新しい速度測定、Windows、mainの反映ではない。
- 旧検証版のLinuxパッケージでは、円筒の継ぎ目をまたぐSTEPを.morphに取り込み、再出力して別のOCCTで確認。独立した円筒参照、継ぎ目外の対照、実際に隙間を空けた対照、非均一の極小重みを含む有理円筒で、面積・境界内外・面の向きが期待どおりだった。継ぎ目両側のNODESネイティブ微分は別の試験で実行待ち。

### 23:16 JST: 複数出力の配線移動を試験版の実クリックで検証

- [複数入出力の統合課題 #1049](https://github.com/07egta/NODES/issues/1049)。既存配線の右クリックから空き入力へ移動し、Aと別ノードの同じ番号の出力を残してBだけ移動。一つのUndoで戻る。移動キャンセルと接続済み入力の拒否、元の作品を変更しない別名保存と再読込も実ファイルで確認。
- 初回候補で表示が崩れた既存の狭幅画面3件は、操作を行内ボタンではなく右クリックメニューに移して復旧。試験版エディタのLinux全37試験が合格、失敗0。移動自体の実クリックは広い画面で実施。新操作の320px追加実測、キーボード版、Windows、通常キャンバスは未確認。本体変更は作業ブランチ相当のローカル検証で、mainには未反映。

### 23:19 JST: 極小の重みでもNURBS円筒の継ぎ目両側の接線が一致

- [Draft #2393](https://github.com/07egta/NODES/pull/2393) `38b5839e29b282cc7a0648836f35445ae2354025` に回帰試験を追加。円筒の継ぎ目両側の接線を、重み1倍と2⁻⁶⁰⁰倍の条件で独立解析式と比較。角方向の接線は差1e−8未満、軸の接線・半径・外向きも一致。関連Linux試験15件が合格。対象は閉じたクランプ型円筒の近傍に限定し、すべての周期曲面、Windows、mainの保証ではない。

### 23:23 JST: ノード棚でTabを押したとき、選んだ項目を見える位置へ移動

- [Draft #2396](https://github.com/07egta/NODES/pull/2396) `825cf64e7fb69344e7fe8a6d5fd14cc3dbbd80c9`。通常デスクトップのノード棚で、本物のTab操作が画面からはみ出したCircleに移る不具合を再現。フォーカスしたカードを横にスクロールさせ、まだ見えていないカードをEnterで追加しない。マウスクリック・ドラッグは従来どおり。カード全体が入らない最狭幅では、端で実際に見えるカードは操作可能。
- 対象コードでLinuxの棚試験48件が合格、失敗0。実eguiでTab→表示→正しいCircle追加を確認。実機Windows、OSアクセシビリティ、TabとEnterの同フレーム入力は未検証。mainの変更なし。

### 23:32 JST: 64:1の極小重みでも二方向に曲がるSTEP曲面の接線と曲率を維持

- [Draft #2393](https://github.com/07egta/NODES/pull/2393) `99df7e3cd85b4a098324f1fa94379202b52e3ba2`。極小の重みを持つ64:1の曲面では、以前は面上の点が合っていても接線がNaNになることをネイティブで再現。正規化の対象を、すべて正の正規数で極小の重みに限り、比16:1から64:1まで拡張。共通の2のべき乗で割り、重みの比を維持。64:1を1 ULP超える値は変更しないことも確認。
- 修正後、二方向に曲がる曲面の接線・二次微分・混合微分とガウス曲率が独立した解析解に一致。Linux関連16件合格、失敗0。形状公差は変更していない。対象の64:1実ファイル往復、Windows、mainは未確認。

### 23:35 JST: 開いたNURBS面を左右反転してSTEPへ出し、向きと断面を確認

- 非均一重みのトリム面をNODESの変換で左右反転し、元の位置に面が残らず、トリムと可視側を保つことをローカル検証。旧 [#2393](https://github.com/07egta/NODES/pull/2393) ベースの正規曲面でLinuxの対象試験1件合格。実際に保存したSTEPを独立OCCTで開き、開いた面1枚・境界4辺、面積1.046286125161 mm²、向きと曲線断面を再確認。実ファイルSHA-256 `0c869bfb089d393c2441f415fe2e960e55118cae35dbd88b071b8732664d7371`。現行ヘッドと合わせる試験は別途実行待ち。
- 64:1で曲率のあるトリム面の別の実ファイルを準備。元STEPおよび旧Linuxパッケージの往復出力は独立OCCTで面積約1.23251 mm²、曲線境界・内部断面を確認。旧パッケージの可視形状の出力だけでは、現行NODESの接線や保存再読込を保証しない。現行Draftの実ファイル往復は未完了。

### 23:37 JST: 接触しただけの工具が、削っていない面の履歴に入るケースを発見

- [形状参照の課題 #1052](https://github.com/07egta/NODES/issues/1052) に関係。離れた二つの部品の片方だけを削り、もう片方は工具が上面に触れるだけのケース。部品ごとの処理では、穴と隙間を保ち、削っていない上面を元の部品だけに帰属。通常のBooleanルートでは、同じ面に接触側の工具も由来として記録されることをLinuxの作業ツリーで再現。形状が壊れたという結果ではない。現行mainと両方の部品順序で再現するか、実際の演算経路とともに検証待ち。修正・マージはまだ。

### 23:44 JST: ノード棚で確認キーを長押ししても同じノードを連続追加しない

- [Draft #2396](https://github.com/07egta/NODES/pull/2396) を `3e455b56e03d6be9256d84b50fe2b016ececddad` に更新。以前のLinuxデスクトップで、Enterを離さずにいると同じCircleをもう一つ追加することを再現。修正後はEnter・Spaceとも、キーリピートだけでは追加せず、一度離して押し直せば追加する。既存のマウス操作は別扱い。
- Linuxの実eguiノード棚試験49件合格、失敗0。Spaceの旧版単独再現、マウスクリックと長押しの同時操作、ネイティブWindows・OSアクセシビリティは未検証。mainには未反映。

### 23:46 JST: 64:1の曲面と反転曲面を実際にSTEP保存し、再読込まで確認

- [Draft #2393](https://github.com/07egta/NODES/pull/2393) `388c1c3eff85c7b844dc25f382349a887560e0cf` に実ファイルの回帰試験2件を追加。Linux関連18件合格、失敗0。通常と極小の64:1の曲面をSTEPに保存して再読込し、開いた1面・境界4辺と面積、面の向きを確認。
- 現行テストが出力した極小側のSTEP（SHA-256 `46e84553022502c62e9bff0fd71664ff60c56281c13e5f1b126b28cf08676101`）を独立OCCTでも読み、面積1.232510916219 mm²（解析値1.232510916236）に加え、曲線境界4本と内部の断面が直線に置き換わっていないことを確認。反転した別の開いた曲面も、同じLinux実行ファイルで保存・再読込し、独立OCCTで可視側と断面を再確認（SHA-256 `0c869bfb089d393c2441f415fe2e960e55118cae35dbd88b071b8732664d7371`）。Windowsおよびmainは未確認。

### 23:48 JST: 現行mainでも、接触しただけの工具が未切削面の履歴に入る

- 現行main `f93ed85618167e61418785838eb4047b034923ec` に診断テストだけを足してLinuxで検証。部品・工具の並びを両方試し、穴・隙間・体積はどちらも維持。通常ルートでは両順序とも、未切削の上面が元部品と接触した工具の両方に帰属。部品ごとのルートは両順序とも元部品だけに正しく帰属した。
- 形状破損ではなく面履歴の問題。診断にフォールバックの記録はなかったが、それだけではどの通常ルートかは確定しない。次は通常ルートとプリズム処理を直接比較し、工具が実際に浅く削った場合の履歴を残す対照を確認する。修正候補は未検証、main変更なし。

### 23:53 JST: 複数出力の配線を1本だけ空き入力へ移せる

- [Draft #2397](https://github.com/07egta/NODES/pull/2397) `5f8bfa070e26e8e7738347fbb1094ac8f7f6891d`。試験版エディタで、接続表示から1本の配線を空いている入力に移動。既存入力への上書き・古い操作からの接続を防ぎ、Undo/Redoは1回で戻せる。DispatchのBだけを動かしてAと別ノードのYが残り、別名保存で元ファイルを変更せず再読込できることを確認。320px幅では絞り込みを切り替えても同じ配線を保持。
- 旧コードでSpaceを押したままTabで移動すると既存配線が差し替わることを再現。更新後はEnter/Spaceの長押しだけでは確定しない。実Linux eguiの関連42件合格、失敗0。#2350（さらに#2347）に依存するDraft。Windows、通常キャンバス、完全キーボード操作は未検証でmain未反映。

### 23:58 JST: 段付きプリズムのBooleanで、接触だけの工具を面履歴から外す候補

- 現行mainからの診断で、問題のある両方の部品順で通常ルートが段付きプリズムの結果を採用したことを確認。単純プリズムではない。元の形状・体積は従来どおりで、余分な工具由来だけを記録していた。
- 作業ツリーの候補は、工具が元のソリッドの厳密な外端に触れるだけと確認できる場合に限って、面の由来からその工具を外す。幾何形状や公差を変えない。実際に0.015625 mm切り込んだ対照では、両順序とも工具由来・穴・周辺の材料を維持。Linuxの履歴試験19件合格、失敗0。上下反転の追加検証と既存PRとの干渉確認中。まだPR・mainには反映していない。

### 12/20 00:01 JST: Booleanで触れただけの工具を面の履歴から除外

- [Draft #2398](https://github.com/07egta/NODES/pull/2398) `592a3f315ae47ce8d85d8097baeaf502b64fd029`。離れた2部品の片方だけを削ると、もう片方の面にも接触した工具の履歴が付いていた問題を修正。厳密な外端での接触に限り、削っていない面を元の部品だけに帰属させる。浅く実際に切り込んだ面には工具の履歴を残す。
- Linuxの履歴テスト20件合格、失敗0。部品順の入れ替えと上下反転を含め、実際の穴と隙間・交差位置・体積を維持。形状や公差は変えていない。Windows、他のBoolean経路全般、性能向上は未確認。mainには未反映。

### 00:06 JST: 極小重みのSTEP有理円弧を正しく読み込む候補

- 現行mainにテストを足し、サンプル点と一致しない位置でトリムした円弧が、極小の共通重みを持つだけで読み込みを拒否されることを再現。通常重みと解析円は正常。曲線の近い正の重みを、極小の場合だけ共通の2のべき乗で正規化し、比率・ノット・端点許容差は維持する。
- 修正候補はLinuxの関連11件合格、失敗0。実際にSTEPへ書き出して再読込し、独立OCCTで開いた1面・境界3辺、曲線の外周と向き、面積1.321108244584 mm²（解析値1.321108244585）を確認。実際に曲線から外れた端点は引き続き拒否。書き出しSTEPのSHA-256 `a816f979ea482995e7fb5a9ba322360021231f80b8978319bbc20e6dbc88cf43`。逆向きに定義された曲線とWindowsは追加検証待ち。main未反映。

### 00:09 JST: Booleanの履歴修正と既存の高速化候補を組み合わせて検証

- [#2398](https://github.com/07egta/NODES/pull/2398)と[#2356](https://github.com/07egta/NODES/pull/2356)の当時のコードをローカルで組み合わせ、Linux関連22件合格、失敗0。軸方向を反転した面と部品順を含め、接触だけの4条件では向きの再利用が実際に働き、切り込んだ4条件では従来の処理に戻った。再利用を許す場合と止めた場合で、トポロジー、履歴、面の由来、体積の浮動小数点値は同じだった。既存のキャンセル等の条件もテスト合格。Windows・一般的な速度向上は未確認。両PRは未マージ。

### 00:12 JST: 逆向きに定義されたSTEP円弧も境界の向きを保って保存

- [Draft #2399](https://github.com/07egta/NODES/pull/2399) `6459fd6be6cfc74e0484c520b57d4fdbb770ffa0`。極小の共通重みで正常なトリム済み円弧が読み込めない問題を、曲線だけの重み正規化で修正。基底の向きを逆にした普通・極小重みの両ケースで、面上の境界は元のA→Bを保つ。実際に曲線から外れた端点は引き続き拒否。
- Linux関連12件合格、失敗0。端点の向きと解析的な接線・二次微分を確認。実際に保存・再読込した逆向きSTEP（SHA-256 `8fe872734cdda39aab02693562ee13895ade269db84400658bab27355b7c9ff9`）を独立OCCTでも読み、開いた1面・境界3辺、面積1.321108244584 mm²と境界A→Bを確認。Windowsとmainは未反映。

### 00:16 JST: 検証を復旧するPRのLinux配布物が通過、Windows試験を開始

- [#2368 のCheck](https://github.com/07egta/NODES/actions/runs/50494925418)で、Linuxのリリースビルド・梱包・配布物のCLI動作確認がすべて合格。対象の配布ZIPはGitHubのダイジェストと一致し、内部のチェックサム、合成コミット `fe520fff6e5571c8a558f12ba262f51eb99295f2` も一致。
- 展開したCLIを別ディレクトリで実行し、日本語名のSTEPを取り込み、ネイティブの作品ファイルとして再読込してSTEPに書き出せた。独立OCCTでも開いた曲面と4本の境界を確認。Windowsの全ターゲットテストは開始済みだが、Windowsのビルド・ZIPはまだ。mainには未反映。

### 00:21 JST: 作業平面名のバイト上限が入力中にわかる

- [Draft #2400](https://github.com/07egta/NODES/pull/2400) `100dd8b4162d3ae2e830d89adaeb4109fcc05ee3`。作業平面名は128バイトまで。入力中に前後の空白を除いた使用量を表示し、上限を超えた名前は登録前に止める。日本語129バイトで以前のボタンが押せたことを再現し、修正後は入力を消さずに登録を防ぐ。上限ちょうどの日本語・英数字は前後に空白を足しても正しく登録できる。
- Linuxの実UI試験4件、コア試験10件が合格。保存形式や上限・重複の扱いは変更していない。WindowsとOS標準のIMEは未確認、main未反映。

### 00:22 JST: 曲面と境界曲線の重みが両方とも極小のSTEPを往復検証

- [#2393](https://github.com/07egta/NODES/pull/2393)の曲面修正と[#2399](https://github.com/07egta/NODES/pull/2399)の曲線修正をローカルで組み合わせ、同じ円筒面の曲面・境界曲線に通常／極小の重みを組み合わせた4種類をテスト。すべて保存・再読込でき、出力STEPのバイト列は4種類とも一致（SHA-256 `d2cc9ee8e1df4cf466959d1f8e0637de95c1a605f844443ca32c748c2e4aa3ae`）。OCCTでも開いた1面・4辺、上下の曲線境界とその向き、外向きの面、面積0.660554122292 mm²を確認。
- Linuxの関連22件合格、失敗0。端点を曲線の外へ0.02 mmずらした入力は拒否。これは円筒面と同じ面上の曲線を組み合わせた往復検証で、あらゆる組み合わせやWindowsの互換性を保証するものではない。両PRは未マージ。

### 00:31 JST: 接続先が見つからなくても、移動中の配線を保持

- [Draft #2397](https://github.com/07egta/NODES/pull/2397) を `78034b3a090b5f6efe49e0bd9129d8fc6b75b635` に更新。移動中、入力がないノードや埋まった入力だけを絞り込んだ後に↓とEnterを押すと、別の出力へ切り替わる問題を修正。空き入力がないと表示し、移動元はそのまま。次に空き入力を見つければ元の配線だけを動かせる。
- Linuxの試験版エディタで、幅320pxの画面上でTab・Enter・Escape・↓を使うマウスなしの移動と取消を確認。関連44件合格、失敗0。通常キャンバス、OSアクセシビリティ、Windowsは未確認。既存の#2350／#2347に依存するDraftで、main未反映。

### 00:38 JST: 同じSTEP面に64:1曲面と2:1境界を置き、途中のノットも確認

- [#2393](https://github.com/07egta/NODES/pull/2393)＋[#2399](https://github.com/07egta/NODES/pull/2399)を組み合わせ、曲面の重み比64:1と境界円弧の2:1を同じ円筒面に置いた別の実ファイルを検証。途中にノットを追加し、取り込み時の曲面・境界曲線の一階／二階微分が、ノットの両側でも解析値に一致することを確認。
- Linuxで追加した対象試験2件は両方合格。ネイティブで保存・再読込したファイルをOCCTでも検証し、条件ごとに開いた1面、4辺、境界方向、外向き面と面積0.660554122292 mm²を確認。保存後のパラメータや全STEP互換性を保証するものではない。ローカルの組み合わせ検証で、両PRは未マージ。

### 00:44 JST: 作業平面でキーを長押ししても点を重複作成しない

- [Draft #2400](https://github.com/07egta/NODES/pull/2400) を `75e3c8db4bd67246b988b839c395ad0748812f5f` に更新。Tabで「点ノードを作成」に移動してEnterを押し続けると、最初の相対点に続いて余分な点ができることを旧版で再現。修正後はEnter・Spaceの押し続けでは点も次の相対入力の基準も変わらず、押し直したときだけ次の点を作成する。
- Linux egui の対象試験5件合格、失敗0。相対入力で x=11→12 を実行し、グラフの取り消し履歴に余分な項目がないことを確認。セッションの基準点のUndo復元やWindows実機は未確認。保護されたCIの確認を継続、main未反映。

### 00:58 JST: 消えるSTEPの面と、複合Booleanの面の由来を修正

- [Draft #2401](https://github.com/07egta/NODES/pull/2401) `fef809c2ad8f6ab74041fb43b2614d68c3c954cf`。極めて短い区間を持つ一次スプラインの押し出し面で、保存後にOCCTで2辺・面積0と判定されていた問題を修正。押し出し方向の範囲をサンプルではなく元の制御点から算出。Linux 11件合格。実際の出力をOCCTで開き直し、4辺、面積0.707106781258 mm²、重心と外向き法線を確認。狭いパラメータ領域での外部CADの面選択は未検証。
- [Draft #2398](https://github.com/07egta/NODES/pull/2398) `1ee99bc58219fb35b65f1c293d23937fd15f1e7f`。別の高い部品がある場合でも、接触だけの工具を低い部品の面の由来に含めない。元の閉じた形状から確かめられる場合に限定し、判断不能なら従来どおり。Linuxの履歴テスト23件と、境界箱が重なるため確証できない斜め方向の対照1件が合格。実際に0.015625 mm切る対照では工具の由来を維持。速度・Windowsは未検証。
- [保護CI](https://github.com/07egta/NODES/actions/runs/50494925418) はLinux成功、Windows全ターゲットでSTEPの赤色上書き試験が失敗した。次はテスト用STEPを組み立てる際の改行依存を確認し、LF／CRLF両方で検証する。全パッチ未マージ。

### 01:04 JST: WindowsのSTEP色テストを両改行に対応、古い配線の編集も修正

- [#2368](https://github.com/07egta/NODES/pull/2368) を `91d19a80ddfc8abf1b55386a148d6bf3ef37b190` に更新。Windowsで赤の上書きが青になった原因は、テストデータ生成時のLF限定の文字列置換。CRLF入力で赤の定義が挿入されないことをLinuxでも再現。製品コードは変更せず、テスト用のデータ組み立てを修正し、LF／CRLFと2通りのエンティティ番号順を再確認した。既存の別プレゼンテーション対照を含む対象2件合格。[新しいCheck](https://github.com/07egta/NODES/actions/runs/50508348698)はLinuxから開始。Windows、ワークフロー変更のレビュー、マージは未完了。
- [Draft #2402](https://github.com/07egta/NODES/pull/2402) `15b3558a596ae14fd3538bd38fe0285060e3538a`。古い配線ファイルに循環が残っていると、別の場所でも新しい循環を作れてしまった。既存ファイルは開けるまま、新規の循環だけを拒否。名前付きの無線接続経由でも、拒否後に保存データが変わらないことを確認。Linux対象22件合格。循環を判定する関数単体でも、4ノードの全65,536パターンと65,536本の環を検証した。通常エディタ実機・Windowsは未確認。main未反映。

### 01:07 JST: 表示する値が空になったら品質診断に停止をかける

- [Draft #2403](https://github.com/07egta/NODES/pull/2403) `7ecf712eb131994a91cf852c9aea8d4cfedfb01b`。同じデータビューで形状から空の結果に切り替えると、前の診断が見えないまま残る問題を修正。空表示より先に古い診断を取り除いて停止を通知する。同じ形状を表示している間は診断を維持する。
- Linux eguiの対象22件合格。検証では「診断中」から「値はありません。」への切り替えと、停止通知・キャッシュ削除を確認した。実際のワーカー停止時間、Windows操作、#2294との組み合わせは未確認。main未反映。

### 01:16 JST: STEP 3件と、データビュー2件の同時適用を確認

- [#2401](https://github.com/07egta/NODES/pull/2401)・[#2393](https://github.com/07egta/NODES/pull/2393)・[#2399](https://github.com/07egta/NODES/pull/2399) のローカル組み合わせはLinux 24件合格。実際に書き出した9ファイルを別のCADカーネルで確認。押し出し面、表裏を確認した弧、重み比64:1の曲面、境界と曲面の重みを独立に変えた4通りが、面数・辺数・面積・境界に関する対象試験を通過した。個別修正の合格出力とバイト一致。一般の面選択やWindowsは対象外。
- [#2403](https://github.com/07egta/NODES/pull/2403)・[#2294](https://github.com/07egta/NODES/pull/2294) のローカル組み合わせはLinux 24件合格。空の結果で診断を停止しつつ、クリック・Enter・右クリックで値をコピーできることを確認。両組み合わせとも未マージ。

### 01:26 JST: 再計算中止で前の詳細を保持し、配線移動の組み合わせを確認

- [Draft #2404](https://github.com/07egta/NODES/pull/2404) `fa5338567c48610c570e68eacf0aa05c28e49001`。読み取り専用の出力確認画面で再計算を中止すると、最後に完了した詳細まで消える問題を修正。計算中は詳細を隠し、中止時は前回の完成値を残す。成功時は置き換わる古い詳細を表示上限に二重計上しない。Linux 25件合格。実際の計算・中止と、合計セル数が上限を超える場合の対照を確認。WindowsとNative V3は未検証。
- [#2397](https://github.com/07egta/NODES/pull/2397)と[#2402](https://github.com/07egta/NODES/pull/2402)の配線移動・循環防止をローカルで同時適用し、Linuxでモデル25件・画面44件が合格。互換用の古い循環は維持して新規の循環移動だけを拒否し、元の配線とUndo履歴を保持。安全な移動は開き直しとUndoを確認。未マージ。

### 01:35 JST: 復旧画面で確認した版だけを開く

- [Draft #2405](https://github.com/07egta/NODES/pull/2405) `29fad62e9288d73d99d95bd1a0287ceb985deb48`。内容を確認したあとに別セッションが同じ場所へ保存すると、古いプレビューのまま新しい版を開いてしまうことを画面操作で再現した。開く直前に読み込んだ内容を確認時のバイト列と照合し、異なる場合は再確認を求める。
- Linuxの復旧関連15件が合格。拒否時には現在の作品・元ファイル・復旧の2世代が変わらず、再確認後の明示的な操作だけで新しい版を別作品として開けた。Windowsは未検証、main未反映。

### 2026-12-20 01:40 JST · 細長い開曲面の STEP 内外判定

- Draft [#2406](https://github.com/07egta/NODES/pull/2406) `e95b610c48ab8076e0e4dd0a75f20745de2e5fb5`（親 #2401）。検証条件を満たす単一面の U パラメータのみを正規化。3D の輪郭・制御点・面の向きは変更しない。
- 旧実装で回帰テストが再現。Linux の STEP 出力テストは 8 成功・0 失敗。実出力を Open CASCADE で再読込し、1 面・4 辺、向き付き法線、内側 3 点・外側 2 点の判定を確認。
- 近平行な境界などで一般に選択判定を保証するものではない。Windows と必須 CI は未確認。#2401 との統合検証と保護 Check が次の条件。

### 2026-12-20 01:44 JST · 出力詳細の切替時に先頭を表示

- Draft [#2404](https://github.com/07egta/NODES/pull/2404) の既存ブランチを `def3b70662512605bbf49e80179f88744e1a92af` に更新。出力・枝・ページの表示が変わったときだけスクロールを先頭へ戻す。通常の再描画とホイール操作はそのまま。
- Linux の実ウィジェットで旧版の再現を確認。更新版 26 成功・0 失敗。読み取り専用文書のバイト列は不変。Windows の実機と保護 Check は未確認。

### 2026-12-20 01:55 JST · Booleanの補正結果を明示

- Draft [#2407](https://github.com/07egta/NODES/pull/2407) `d4f37d80f5153cef95783d270d2feaa1ef90eede`。計算中に精度未確認の補正が使われたB-repに、データビューで「補正処理あり・精度未確認」と表示。形状、採否、厳密判定、保存形式は変更なし。
- Linuxで旧版の表示不備を再現。修正後はデータビュー22件、カーネル7件すべて合格。補正が採用された実形状の閉じた位相・体積と、通常形状で警告が増えないことを確認。Windows・性能は未検証。

### 2026-12-20 02:01 JST · 絞り込み後も接続先を保持

- 既存 Draft [#2404](https://github.com/07egta/NODES/pull/2404) を `0d9b0652dc8960bf307adb01c62051f2dad9de77` に更新。選択元の出力が引き続き表示される場合に限り、同じ配線と接続先ページを保持。元が表示範囲外の場合は従来どおり選択を解除する。
- 実ウィジェットで旧版の消失を再現。Linuxで26件合格、読み取り専用文書のバイト列は不変。WindowsおよびIMEは未検証。

### 2026-12-20 02:06 JST · STEP面の修正を組み合わせて確認

- [#2401](https://github.com/07egta/NODES/pull/2401)・[#2406](https://github.com/07egta/NODES/pull/2406) と、[#2387](https://github.com/07egta/NODES/pull/2387) の祖先一式（先端 `5a00c95f8bf8b43b33cf44d6cbbbfd9ade2cf5bf`）をローカルで合成。Linux 132件成功・0件失敗・5件未実行。外部確認用の出力テストは別途1件成功。
- 実際に出力した2件のSTEPを独立したOpen CASCADEで開き、細長い面は境界と内外判定、1/4円環状の面は4辺・面積・法線を確認。これは局所的な統合検証で、mainやWindowsへの反映なし。

### 2026-12-20 02:11 JST · Linux配布物と復旧保存

- 統合用 [#2368](https://github.com/07egta/NODES/pull/2368) の Linux Check が完走。署名付き検証対象 `fec7a3e1e8d330fc3656c7fa7cfe95d807c33c34` と、取得した配布物の外側・内側ハッシュ、x64 ELF 3本、CIの起動検証記録を照合。Windowsは対象ソースを確認しテスト中。mainへのマージは未実施。
- [ドラフト #2408](https://github.com/07egta/NODES/pull/2408) `8616ba49f9c2a0aa950f0475936395dd45e184d4`。古い復旧ファイルが読み取り専用でも新しい自動保存先へ切り替え、旧2世代と照合情報を保存。Linuxの保存テスト13件合格。ディスク容量不足は従来どおり書き込みエラー。Windowsと関連復旧PRの組み合わせは未検証。

### 2026-12-20 02:22 JST · STEP極小区間とPath表示を確認

- STEPの曲線パラメータ範囲が正でも逆数が浮動小数点で表せない場合に限り、割る順序を変更。以前の読み込み失敗を実際に再現し、修正候補はLinux 95件成功・0件失敗・3件未実行。円弧と円筒面の位置・1次微分を検証。公開候補からテストの未使用importを除き、同一ソースでの再検証待ち。STEP書き出しやWindowsへは未適用。
- 読み取り専用の出力詳細で、Path値の要素が「パス」としか見えないケースを再現。要素を表示する候補はLinuxの単独検証27件成功。既存の配線保持修正と組み合わせた再検証後に [#2404](https://github.com/07egta/NODES/pull/2404) へ反映する予定。mainへの反映なし。

### 2026-12-20 02:41 JST · 復旧処理と差演算候補の検証

- [#2408](https://github.com/07egta/NODES/pull/2408) `8616ba49f9c2a0aa950f0475936395dd45e184d4` と #2405・#2306・#2331 をローカルで合成。Linuxでライブラリ15・アプリ15・統合6、計36件すべて合格。プレビュー後の別世代への差し替え、読み取り専用、チェックサムと中断時の既存データ保持を確認。Windowsおよび別の保存画面変更は対象外。
- 複数部品を個別に処理する差演算の候補 `ops.rs 2e7b683e5bf94a3f1ea6caf842ee9324d57e0da4` はLinux 2件合格。部品2つ・工具3つのケースで工具の範囲を取得する呼び出しが6回から3回へ減少。工具の順序、形状、面・稜線の履歴を維持し、失敗は保持せず再試行。速度は未測定で、計測後に公開を判断。

### 2026-12-20 02:46 JST · Path表示とSTEP極小区間のドラフト

- 既存 [#2404](https://github.com/07egta/NODES/pull/2404) を `793edd1b1ddcc879f2c2f8bca561ffd2a2774cb4` に更新。実際に計算したPath値の先頭12個を、枝名とは区別して表示。配線保持修正と組み合わせたLinux実ウィジェットテスト27件合格。読み込み元のファイルは不変。
- [#2409](https://github.com/07egta/NODES/pull/2409) `0953afc727be0b979b676d5daad146edbd98d13d` は回帰テストの未使用importを除いた版。Linuxの最終版円錐曲線関連11件合格。極小区間の円弧と円筒面の読み込みを検証し、通常範囲の演算手順は据え置き。境界付き面の再出力およびWindowsは追加検証待ち。mainは変更していない。

### 2026-12-20 02:51 JST · 離れた部品の差演算と復旧時の別名保存

- [ドラフト #2410](https://github.com/07egta/NODES/pull/2410) `719f4eca86515334ac0dd382570124ce15dafe52`。内部の部品別 Cut に限り、正常な工具の範囲を再利用し、処理順・形状・面と稜線の履歴は維持。Linuxで形状と失敗時の再試行を検証する2件合格。CPUを固定した3回の計測（各18組）の離れた9×9ケースは中央値16.80–17.09msから9.95–9.99ms、範囲取得は81→9。実際に切削する混在ケースでは明確な時間差なし。Windowsと一般的なBoolean全体の速度は未確認。
- [ドラフト #2411](https://github.com/07egta/NODES/pull/2411) `578b58c73aac9c71360d5e61813bd441036b9d79`。復旧した作品の初回保存で既存名を選んでも上書き確認を出さず、ファイル名をその場で変更可能。復旧元と既存ファイルは不変。実UIでの別名保存と再読込、通常のSave Asを含めLinuxでアプリ11件・ファイル選択27件、全件合格。Windowsとmain未反映。

### 2026-12-20 02:54 JST · 極小STEP区間の修正を既存の面修正と統合検証

- [#2409](https://github.com/07egta/NODES/pull/2409) `0953afc727be0b979b676d5daad146edbd98d13d` と #2401・#2406・#2387 の修正をローカルで合成。Linux 134件成功・0件失敗・5件未実行。極小区間の曲線と曲面の両テストに合格し、細長い面と1/4円環の実出力2件も独立したOCCTで確認。
- 上記2ファイルは以前確認した出力と同じSHA-256。検証後に元の作業スナップショット10ファイルを照合。極小区間を持つ境界付き面そのものの入出力は別のテストで確認中。Windowsとmainへの反映なし。

### 2026-12-20 03:00 JST · 極小区間の境界付きSTEP面を再出力

- [ドラフト #2409](https://github.com/07egta/NODES/pull/2409) を `01a39def5817939babe0b4a11bea7258ad02b7d1` に更新。曲面そのものの評価に加え、四辺で切り取られた二次曲面を実際にSTEPへ保存・再読込する回帰テストを追加。旧版はU側が極小の入力で面を読み込めなかった。
- Linuxで通常区間・U側・V側の3条件が通り、3出力は同一バイト。Open CASCADEで1面・4辺、有効な外向き法線、面積1.232510916219 mm²、直線ではない断面を確認。検証対象はNODES出力であり、極小の入力をOpen CASCADEが直接読み込めるという確認ではない。Windowsおよびmain未反映。

### 2026-12-20 03:05 JST · 復旧関連5件のローカル統合検証

- [#2411](https://github.com/07egta/NODES/pull/2411) `578b58c73aac9c71360d5e61813bd441036b9d79` と #2405・#2306・#2331・#2408 を正確なmain起点でローカル合成。保存UI11・復旧UI15・ファイル選択27・永続化15・統合6、延べ74件すべて合格。
- 復旧したコピーの別名保存、選択した復旧世代との一致、通常の上書き確認、読み取り専用時の自動保存の切り替えを同じ組み合わせで検証。別々のCI合格やmain反映、Windows実機検証を示すものではない。

### 2026-12-20 03:10 JST · 実切削9件のBooleanベンチマーク

- [#2410](https://github.com/07egta/NODES/pull/2410) の製品コード `719f4eca86515334ac0dd382570124ce15dafe52` は変更せず、ドラフト本文に検証を追加。9個の離れた素材を対応する9工具で実際に切削。両実装とも切削9回、同じトポロジー・実体積1,728 mm³・形状履歴。工具境界の計算81→9回。
- Linux最適化テストをCPU固定で3プロセス・各18対。中央値30.43→23.28、30.66→23.52、32.37→24.05 ms（約23〜26%短縮、52/54対で高速化）。内部の同一治具に限定し、混在パターン・一般のBoolean・Windowsには適用しない。テスト専用ソース`18339373c7d28da3aaed49d09d24be84bd2314cc`。main未反映。

### 2026-12-20 03:13 JST · 入出力インスペクターで長いPathを正確にコピー

- [#2404](https://github.com/07egta/NODES/pull/2404) を `e9f4ad38b4c9dbb517f49b9d46742c05dc2d5e64` に更新。12要素を超えるPathは省略表示のまま、プレビューの既存容量内なら個別に全体をコピーできる。表示済みページを追い出さず、クリックなしのクリップボード操作、再評価、ファイル更新はしない。
- 実評価した先頭12要素が同じ2経路で、クリックごとに異なる末尾を含む完全なコピー命令を確認。旧版はコピー操作なしで失敗、Linuxのアプリ側インスペクターテストは28/28。OSクリップボード、Windows・IME・V3、main反映は未確認。

### 2026-12-20 03:21 JST · 小さい操作盤で下の項目までスクロール

- [#2412](https://github.com/07egta/NODES/pull/2412) `88e3c6a742a2675cb265622fc1e081fbe694582b` は、操作盤だけを縦スクロール対応。580×360のLinuxアプリ側テストで、旧版では最終行まで届かなかったマウスホイール操作を再現。修正後は日本語ラベルの12番目の行まで表示され、プロジェクトは変化なし。操作盤8テスト合格。Windows実機、キー移動、main反映は未確認。

### 2026-12-20 03:35 JST · オフセットとして記述されたSTEP球体を復元

- [#2413](https://github.com/07egta/NODES/pull/2413) `d80445e2fa511b5ffe8389f110ff9703494dcc13`。1面の閉シェルを表す直接の球面OFFSET_SURFACEに限り、両方向で共有する円形の継ぎ目・反対側の極・宣言の中心と半径が一致するとき、表示可能な6パッチに復元。通常の球面の処理・共通許容差は不変。
- 旧版は面をメッシュ化できず欠落。Linuxの継ぎ目関連37/37。正負オフセットそれぞれで面積・体積・中心、STEPの実ファイル書き出しと再読込を確認。不一致の半径、非対蹠の極、無効な途中オフセットで新たな球面パッチを作らない。Windows・他ソフト・main反映未確認。

### 2026-12-20 03:41 JST · GHX配線の循環検査とWindows CIの到達点

- [#2402](https://github.com/07egta/NODES/pull/2402) `90a2245ce48922700f0aee9261f4b2c2d78a2401`。レビュー付きGHX配線も通常の接続操作と同じ循環検査を使う。旧形式の既存ループは読み込みと無関係な取り込みを維持し、別の新しい循環は入力ファイルを変えずに拒否。LinuxのGHX 8/0（外部ファイル1例は保留）と複数出力22/0。自動GHX変換・Windows・main反映は未検証。
- [#2368 Windows CI](https://github.com/07egta/NODES/actions/runs/50508348698/job/155868496661)、検証元 `fec7a3e1e8d330fc3656c7fa7cfe95d807c33c34`。Windows全ターゲットの合計6,391合格・失敗0・193保留。配布用のリリースコンパイル中に90分上限付近で打ち切られ、Windows ZIP検査は未実行。Linux成果物とは別。mainの保護チェックは保持。

### 2026-12-20 03:42 JST · 球体STEP出力をOpen CASCADEでも再読込

- [#2413](https://github.com/07egta/NODES/pull/2413) の同一Linuxバイナリで、STEP入力74/0（2保留）を追加確認。正負のオフセットと通常球の実出力3ファイルをOpen CASCADE 7.8.1.1で読み、各1有効ソリッド・閉シェル1、面積50.265480824 mm²、体積33.510320781 mm³、中心の誤差4×10⁻⁸ mm未満。4方向それぞれ半径1.95 mmは内側、2.05 mmは外側。元のラッパー入力の他ソフト対応ではなく、NODESが書き出したファイルの互換性。

### 2026-12-20 03:43 JST · 切削後の素材境界を再評価する回帰テスト

- [#2410](https://github.com/07egta/NODES/pull/2410) `54c0cfa6386429a0fb7eb2bdcb91253decf71176` にテストのみ追加。先に素材を縮めた場合は近接工具を省略し、工具を先に試す逆順では呼び出しても素材を削らない。接触だけの反対側の面も保持。Linuxの関連3/3。体積1,400 mm³、閉じた2片、面・辺の由来が基準実装と一致。別の性能測定・Windows・main反映を示すものではない。

### 2026-12-20 03:52 JST · 操作盤のキーボードフォーカスを表示

- [#2412](https://github.com/07egta/NODES/pull/2412) `4e3fff705ca3565645927e11dd9d26f1b6c408d9`。Tab・Shift+Tabで隠れた行の数値欄にフォーカスが移ると、その欄を表示。マウス操作中はスクロールを奪わない。580×360のLinuxアプリ側テストで旧版の下端非表示を再現し、修正後に両方向の実フォーカスと描画位置・値の不変・ホイール継続を確認。9件合格。Windows実機・main反映未確認。

### 2026-12-20 04:01 JST · GHXの配線順をファイルまで検証

- [#2402](https://github.com/07egta/NODES/pull/2402) `18c20aab3fe531ee1024c8fd825de263e3bf3414` にテストを追加。Point.YとDispatch.Bは同じ番号の別出力。GHXの指定順を二通りに入れ替え、日本語パスのSave Copy・開き直しで対象入力の順だけが変わることを確認。別の4配線と元ファイルは不変、旧単一入力リーダーは平坦化しない。Linux 9/0（許諾が必要な外部入力1例は保留）。

### 2026-12-20 04:02 JST · 通常スケールの二次曲面STEPを精度検証

- 両方向を非クランプにした曲面と同一形状のクランプ対照をNODESで開き、STEP保存・再読込。元の曲面が格子の中間ノットをまたぐ場合も1開曲面・4辺。実際のNODES書き出し2ファイルをOpen CASCADE 7.8.1.1で読め、面積2.609304958963069 mm²、7点の高さと外向き法線・4点の外側を確認。平面切断方向の曲がりは直線弦と0.1369 mm異なる。製品アルゴリズムの変更、元の有効域外の扱い、Windowsを示すものではない。

### 2026-12-20 04:02 JST · 曲面の空振りと実切削を同じ工具で検証

- [#2410](https://github.com/07egta/NODES/pull/2410) `8a6642ec7f33843715bd48b4140f7f169e175390` にLinux回帰テストを追加。円筒工具の外接箱は最初の素材に重なるが実際は空振りし、2個目の素材には貫通穴を開けるケース。両実装の候補順・閉じた2片・体積（192π mm³）・穴の半径・形状履歴が一致。境界計算の呼び出し6→3。関連4/4。新しい性能値・Windows・main反映は未確認。

### 2026-12-20 04:05 JST · CADの名前検索で全角・かなの違いを吸収

- [#2321](https://github.com/07egta/NODES/pull/2321) `77f336a3c23b1f51245fe945c3d29268c189b39f`。実検索欄への `a面 ぱねる` の貼り付けで、元表記を変えず `Ａ面　パネル` の表示中メッシュだけを選び出す。旧版は同じ操作で該当なしを再現。既存のIME確定・サブメニューや絞り込み、オブジェクト上限時の対照を含め合成版のLinux 7/7。半角カナ・OS IME・Windows・main反映は未検証。

### 2026-12-20 04:13 JST · 短いASCIIのCADオブジェクト検索を高速化

- [#2321](https://github.com/07egta/NODES/pull/2321) `8a48392dfa6f917d92fcf7ac00957f797377b954`。正規化後8バイト以下のASCII検索・ASCII名にだけ、各行の小文字コピーを作らない照合を適用。長い検索語と非ASCII名は既存の部分一致・正規化を維持。Linuxで1,024件の `PANEL` 検索100回、CPU固定・順序ローテーションの19組。中央値10.099→7.861 ms、19/19組で高速化、旧表記揺れ未対応9.468 ms。8件合格。描画、一般の検索、Windowsに拡張した性能主張ではない。

### 2026-12-20 04:31 JST · 伸縮部品の参照プレビューの陰影を補正

- [#2414](https://github.com/07egta/NODES/pull/2414) `1a0622202844295a8d7db8d78471536cb3dac90b`。行列式が1でも伸縮を含む場合は回転専用キャッシュを使わず、配置後の形状から描画用法線を計算。旧版の法線のずれをLinuxで再現、修正後は描画頂点・境界・三角形の向きと法線を照合。表示テスト10件、既存の剛体STEP共有1件合格。通常画面全体やWindowsの証明ではない。

### 2026-12-20 04:31 JST · 通常の切削経路で空洞と遠隔部品を保持

- [#2410](https://github.com/07egta/NODES/pull/2410) `0ea2c56e39d91745a93cc5a68bf4e08dc6641fdd` にテスト追加。全体の一括処理では結果を受理できず、通常の公開APIが複数部品処理を選んだ実測ケース。2素材片・閉シェル3、既存空洞と遠隔素材、5点の内外を保持。体積64,606.994166 mm³、解析値64,606.917427 mm³。テストは形状を固定し、選ばれた経路は記録する。Linux対象1件合格、新しい処理時間やWindowsは未計測。

### 2026-12-20 04:35 JST · ループになる配線移動を拒否した後も再試行

- [#2397](https://github.com/07egta/NODES/pull/2397) `e60324e2065465afadfb8eccdef217f6a999c675`。型付きエディターで接続先が循環を作る場合、元の接続と編集世代が有効なときだけ移動の選択を保持。新規配線の失敗、過去の編集世代、成功・変更なしでは解除。実際のTab・検索・Enterで不正先を拒否した直後、同じ出力を別の空入力へ移動でき、接続順・他の配線・失敗時のUndoは変化なし。正確なブランチ組み合わせでLinuxエディター39件＋セッション8件が合格。通常キャンバス・Windows・main反映は未確認。

### 2026-12-20 04:40 JST — STEP の非剛体配置をディスクと別カーネルで検証

- [#2414](https://github.com/07egta/NODES/pull/2414)（Draft）を `3ae865b239b32cfa4c2e01a8fc1d30babfe2942d` / tree `88277b29d9d803f072ffd805b63dba8dee9fa334` へ更新。非剛体配置の参照表示メッシュ修正に、剛体配置との対照を含む STEP の合成入力と、実ファイルへの焼き付け・再読込テストだけを追加。STEP のパーサー・ライター本体は変更していない。
- 対象 Linux 1 成功／0 失敗。実際に書き出した STEP を Open CASCADE（OCP 7.8.1.1）でも検査し、開いたシェル 1、面 1、辺 4、ソリッドなし。面積 1.118033988749895 mm²（√5/2）、内側 3 点の法線内積 1.0、外側 4 点すべて交差なし。出力 SHA-256 `81a16730b8b21c3b5e62283c19e34d2b6abe4d1e12ce80250f0fb70991c947f6`。外部の非均一 STEP 全般、ネイティブ GUI、Windows の互換性は未検証。
- 通常の保護キュー `50530832405` は exact main `f93ed85618167e61418785838eb4047b034923ec` の Check が未成功のため保留。統合・再実行なし。次は、外部更新と競合した作品を別名保存してから開く日本語画面を、クリック・Escape・実ファイルの経路で検証する。独立した立体差の空結果の案内修正も検証待ち。

### 同回 04:46 JST — 外部更新と競合しても編集を別名で保存

- [#2291](https://github.com/07egta/NODES/pull/2291)（Draft）を `402b8d1de1005a35d343517875eeb59678da8cab` / tree `a787ce17b768cfc39e412e7a6fe1049414c06a34` へ更新。名前の付いた通常の作品の未保存確認に「名前を付けて保存して進む」を追加。外部更新を上書きせず、別名保存に成功してから保留中の別作品を開ける。キャンセルと Escape は、編集中の作品と既存ファイルをそのまま保つ。
- 確認とピッカーの実ボタン／キー、保存・再読込、Enter 長押しを含む Linux のデスクトップ単体テスト 38 成功／0 失敗。新規の保存テストは日本語の既定ファイル名を使用。Windows 実機、OS の IME、ファイル名のタイピングは未検証。Check `50531580251` と STEP の最新 Check `50531468818` は開始済み。main 未統合。

### 2026-12-20 04:50 JST — 保存済みの配線コピーが変わった場合に編集を保護

- [#2397](https://github.com/07egta/NODES/pull/2397)（Draft）を `d75a0782515ea3420c3eed65fd85c5ca5bdd5616` / tree `1f4d6dbf3ad87d7fc07191bc46d19193e9fc2324` に更新。編集中の配線を試験形式で別名保存した後、そのコピーが削除または変更された場合、作業中の配線を保持して警告を出す。別スレッドで実際に書き出した内容を照合し、一致した場合だけ閉じる。通常形式のコピーは照合対象にしない。
- Linux のエディタ40件、折り畳み2件、コピー1件が成功、失敗0件。同サイズの別の有効ファイル、削除、期限後に届いた成功通知、変更のない正常なコピーを区別。Windows実機は未検証。スタック先の #2350 を維持。通常のキュー `50532006224` は exact main の必須 Check が未成功のため保留し、mainには統合していない。
- 立体差の結果が空のときに、対象が全部削れた可能性と接続順を案内する候補をローカルで検証。順方向の閉じた立体は理論値 936 mm³、逆方向の空結果と離れた立体の積の案内を区別した。関連 Linux 40件成功、失敗0件、4件は対象外。幾何アルゴリズムは変更せず、公開はしていない。

### 2026-12-20 05:00 JST — コピーの確認中でも閉じる操作を取り消せる

- [#2397](https://github.com/07egta/NODES/pull/2397)（Draft）を `c7c142cb86c3cde1ff8a45dc1662e1c151f61b96` / tree `b4d5e6f8e3961951c435b2c2de0fa1c01278287c` へ更新。試験形式のコピー照合中に「確認を中止して編集に戻る」または新しく押した Esc を優先。確認完了と同じフレームに中止が来ても閉じない。戻るボタンの押下中は勝手に閉じず、クリックの結果を待つ。
- 元の作品、別名コピー、編集中の配線を変更しない。中止された確認が遅れて完了しても閉じず、再度明示的に閉じたときは正常なコピーを確認できる。Linux はエディタ40、折り畳み2、コピー1の計43件成功。Windows実機は未確認。通常の保護キュー `50532091106` は現行 main の Check 未成功で保留、未統合。

### 2026-12-20 05:10 JST — 別名保存の入力先を引き継ぎ、Enter長押しでは確定しない

- [#2291](https://github.com/07egta/NODES/pull/2291)（Draft）を `ec7c726d93ced30bf0c6aed73f27f92fa92f8440` / tree `571acdf1df45c973ed64612ec0d8098c03f52a04` に更新。未保存の確認から別名保存を開くと入力欄にフォーカス。前の画面から押し続けた Enter は確定に使わず、押し直して保存が成功してから保留中の作品を開く。通常のファイル選択と書き込み処理はそのまま。
- Linux の未保存・閉じる動作13件とファイル選択27件、計40件成功・失敗0件。別途、フォーカス修正の先行版と #2319 のローカル組み合わせでは、確認中に保存先が外部更新された場合に上書きを拒否し、新しい名前で保存し直してから保留中の作品を開く経路も成功。先行版での組み合わせ検証であり、Windows や main 統合は未確認。
- 立体表示の符号付き体積チェックを再利用する候補は、Linux の関連41件成功・失敗0件（4件の別の除外と1件の手動計測は通常テストから除外）。同じ24,576三角形に対する512回の検査だけを CPU 固定で比較した中央値は約51.8 ms→0.006 ms。計算全体や描画の高速化を示す数値ではない。候補はローカルで、実際の立体差を連続実行する追加比較を進める。

### 同回 05:18 JST — STEPの短い交差線が弦になるケースを再現

- 円柱と傾斜面が交わる半径5 mmの曲線から、短い区間を含む閉ソリッドを作り、NODESの通常のSTEP書き出しで検証。短い区間が2点だけでサンプリングされ、出力された曲線の中央点が円柱面から0.000249997917 mm（約0.25 μm）内側にずれた。NODESで再読込でき、Open CASCADEでも同じエッジを端点で特定して同量のずれを確認。出力SHA-256 `55492677253c9b197be7fe563a56ef6d2418c00ed531daee539d9a6853054917`。この1例の結果であり、STEP全般の精度を示すものではない。
- 端点の接線を使い、内部のサンプルを照合して既存の弦より十分近い場合だけ採用する候補をローカルに用意。精度改善、書き出し後の再読込と互換性は未検証。既存の出力許容差やすべての曲線のサンプル数は変更していない。

### 2026-12-20 10:42 JST — STEP短い交線と複数出力の配線移動

- [#2415](https://github.com/07egta/NODES/pull/2415)（Draft、`beda74d8`）。円柱を斜めに切った際の短い交線が弦になるケースを修正。実STEPの33点で半径誤差を0.000249997917 mmから0.000000006381 mmに低減。Open CASCADE 7.8.1.1で閉じたシェルを持つ有効ソリッド1個、同じ2面に接するエッジを確認。この1区間の多項式について全区間の誤差も独立に評価。Linuxのカーネルテスト3件成功。投影失敗・精度不足で従来の近似に戻り、パニック時に中断する構成では追加投影を行わない。実ファイルSHA-256 `f0e70d071a53d6e101b6577d54fea3942a6ef6e0a9c0beb64f2159179f6e4294`。Windows/WebAssemblyアプリは未確認。
- [#2397](https://github.com/07egta/NODES/pull/2397)（既存Draft、`f74016b5`）。配線を動かす途中で別ノードの同じ番号の出力を押すと、移動元が入れ替わる不具合を再現し修正。Dispatch.Bの移動中にPoint.Yを押しても選択が変わらず、空入力に移動して1回のUndoで元に戻ることを確認。型付きエディターのLinuxテスト41件成功。通常キャンバスとWindowsは未確認。mainは必須CI未通過で未統合。

### 2026-12-20 10:52 JST — 差演算の再利用を同一バイナリで検証

- Linuxの最適化済みテストで、同じ立体（49,152三角形の合成プレビュー）を24回使う差演算を比較。入力形状・演算・バイナリは同じで、ストックの符号付き体積キャッシュだけを強制的に消す場合と再利用する場合を、順序を入れ替えて計測した。最初の11組の中央値は、すべて非接触で12.683→5.521 ms、実際に削る操作を1回含むと13.659→7.070 ms。独立起動で2回追加し、合計66組すべてで再利用側が短かった。毎回、閉じたネイティブB-repと期待した体積を確認。GUI、一般の形状、旧リリースとの速度比較、Windowsの値ではない。
- 検証対象はmain `f93ed856` 上のローカル候補 `bf72298a5385e433a9ff502184650d99fbc04122`。正当な切削・中断・面方向の異常を確かめるテスト1件と計測テストに合格。接触面で素材と接続元の履歴を保つ追加検証を順番待ち。製品PR・mainにはまだ未反映。

### 2026-12-20 11:03 JST — 差演算の接触面と別名保存の競合を検証

- [#2416](https://github.com/07egta/NODES/pull/2416) Draft `2e602edd`。最終コードで、接触するだけの立体を切削しても960 mm³の閉ソリッド、面の由来、位相がキャッシュ有無で一致。切削・中断・無効な面方向を含めLinuxの正当性テスト2件合格。最終バイナリの別計測で、素材を削る操作を1回含む24回の中央値は13.487→7.112 ms。実測は同じ合成形状・同じ実行ファイルでの比較で、接触面やアプリ全体・Windowsの速度ではない。
- [#2291](https://github.com/07egta/NODES/pull/2291) と [#2319](https://github.com/07egta/NODES/pull/2319) の修正を検証用にローカルで組み合わせた。Enterを押し続けても保存せず、確認後の上書き対象が同じサイズ・同じ更新時刻で別の内容に変わっていれば上書きを拒否。新しい日本語ファイル名で保存し直し、開く予定だった作品に進んでも元データ・バックアップが変わらないことを確認。関連Linuxテスト21件合格（専用ケースを含む）。検証の組み合わせは製品に未統合、Windowsは未確認。

### 2026-12-20 11:12 JST — 配線の絞り込み解除とSTEPの安全側を検証

- [#2397](https://github.com/07egta/NODES/pull/2397) Draft `4558a0ec`。接続先を絞り込んで下までスクロールしたあと、解除しても一覧が途中のままになる問題を再現し、先頭に戻るよう修正。移動中のDispatch.B、元の配線、他の出力を保ち、キーボードで空入力に接続して1回のUndoで戻せることも確認。実際のホイール・クリック・キーを使うLinuxエディターテスト42件合格。通常キャンバスとWindowsは未確認。
- [#2415](https://github.com/07egta/NODES/pull/2415) 向けのローカル追加検証。精度条件を既に満たす短い交線では、弦と従来の制御点を維持。7点で実曲線と弦の最大距離0.000000637249 mm、出力STEPをOpen CASCADEで再読込して閉じたソリッド1個および全区間の半径・平面誤差が0.000001 mm以内であることを確認。STEPテスト4件合格、製品の許容差・コードは変えていない。この追加テストはDraft未反映。

### 2026-12-20 11:22 JST — main更新と、開く予定の作品を上書きする問題の再現

- [#2275](https://github.com/07egta/NODES/pull/2275) と [#2276](https://github.com/07egta/NODES/pull/2276) の署名済みマージを確認。mainは `f93ed856` → `e0599d9f` → `33bc2693`。最後のmainの通常Check `50569778729` はこの記録時点で待機中。既存のClippy警告の箇所は残っており、成功とみなさない。前mainを土台にした検証を新mainの検証に流用しない。
- #2291・#2319をローカルで組み合わせたLinux環境で、変更を別名保存してから別の作品を開く操作の途中、開く予定のファイル自体に保存すると元の内容を上書きする状況を再現。候補で上書きを止め、開く予定の作品・バックアップ・編集中の変更を維持し、日本語の別名で保存したあと元の作品が開くことを確認。関連テスト9件合格。候補は未公開。新mainには含まれない別名ボタンに依存しないよう、未保存の作業から通常の「保存して進む」を使った別テストを新mainで開始。Windowsや他プロセスの同時置換は未確認。

### 2026-12-20 11:33 JST — 開く予定の作品を保護する修正をDraftに反映

- [#2417](https://github.com/07egta/NODES/pull/2417) Draft `53b193bb`。新しいmain `33bc2693` のまま、未保存の作品から「保存して進む」を選ぶ手順で、開く予定のファイルが上書きされることを再現。修正後は本来開く予定の作品とバックアップを残し、別の日本語ファイル名に保存してから元の作品を開ける。実際のファイル選択と上書き確認を通るLinuxテスト5件に合格。#2291/#2319の未マージ修正を前提としない。Windows・同時書き換えは未検証。mainには未統合。
- 現行mainのCheck 50569778729は、既知の `nodes_ai_files/mod.rs:78` のClippy警告で停止。既存の修復案 [#2231](https://github.com/07egta/NODES/pull/2231) は、抽出したLinux比較テストで通常ファイル・ディレクトリ・シンボリックリンク・ハードリンクの判定を変更しないことを確認した。正式CIとWindowsの検証を置き換える結果ではない。

### 2026-12-20 11:41 JST — 新しいmainで差演算プレビューの再利用を再検証

- main `33bc2693` と [#2416](https://github.com/07egta/NODES/pull/2416) をローカルで組み合わせ、Linuxのネイティブテスト4件に合格。差演算で補正されたプレビューを移動すると、移動先は新しいメッシュから体積を計算し直す。移動元とその複製のキャッシュは変わらず、移動後の頂点・面の閉じ方も確認した。追加テストはDraft未反映。
- 同じ実行ファイルで、合成形状の差演算24回分を再計測。素材を1回削るケースの中央値は、CPU 0で13.581→7.251 ms、CPU 1で13.691→7.524 ms。非接触ケースも含め44組のうち43組で短縮、1組は再利用側が約2.2%遅かった。Windowsやアプリ全体、並列ワーカーの取り消し性能を示す結果ではない。
- [#2231](https://github.com/07egta/NODES/pull/2231) の既存Clippy対策は、該当関数を切り出した同一ツールチェーンの厳格Clippyで修正前のみ失敗、修正後は通過。全ターゲットのCIやWindowsを代替する証拠ではない。

### 2026-12-20 11:53 JST — Clippy修正の全ターゲット検証と、現行mainでのSTEP確認

- [#2231](https://github.com/07egta/NODES/pull/2231) は、現行main `33bc2693` と組み合わせた候補 `1e8c0e6e` で、Linux・Rust 1.100.0の `cargo clippy --all-targets --locked -- -D warnings` 相当（オフライン）に合格。CIの古いキャンセル済み実行は再利用せず、同じツリーのままmainをPRブランチに取り込んで `38e558e6` に更新。改めて通常のGitHub Check `50572662735` が待機に入った。ワークフロー、必須チェック、承認ルールは変更せず、mainにも未統合。今回の合格はローカルLinuxで、GitHub/Windowsの結果ではない。
- [#2415](https://github.com/07egta/NODES/pull/2415) の修正と追加テストを現行main `33bc2693` にローカル適用し、最適化済みLinuxテスト4件が合格。長さの異なる実STEP2件をOpen CASCADEで再読込し、どちらも閉じた有効立体と確認。曲率を保つ対象は半径方向の最大誤差0.000000006381 mm、もともと精度内の方は従来の弦を維持して0.000000596046 mm。2本の対象区間で全区間誤差も0.000001 mm以内。新mainでのローカル検証であり、PRの追加テスト公開やマージではない。

### 2026-12-20 12:03 JST — 複数出力エディターの異常終了を通知

- [#2389](https://github.com/07egta/NODES/pull/2389) Draft `b4b21250`。ファイルメニューから別窓を起動したあと、エディターがエラー終了した場合に元の画面を止めず一度だけ通知。正常終了は通知しない。Linuxではメニュー・ファイル選択と、実際の子プロセスの異常／正常終了を別々に検証し2件合格。製品版の別窓起動やWindowsは未確認。GitHub Check `50573346550` は開始、mainは未統合。
- [#2231](https://github.com/07egta/NODES/pull/2231) の通常Check `50572662735` はLinuxの全ターゲットコンパイルと厳格なClippyを通過し、全ターゲットをテスト中。Windows未開始。署名済みmainの既存Checkは失敗状態でマージ条件は未達。

### 12:42 JST: 管理バックアップを作品コピーから保護

- [ドラフトPR #2418](https://github.com/07egta/NODES/pull/2418) `0c03648c79073bc6468f51629b889e0ec18a3e35`。main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` の保存UIを実際に操作して、自動バックアップの前の版のファイルが置換されることを確認。修正後は書き込み前に拒否。通常の上書きとその旧版保持は維持。テストしたツリー `2e9b41dfa3d6d826472a1dc439deb1867c022a9b` のLinux保存テスト6件成功、0件失敗。保存先のフォルダはテストで指定、Windows未検証。
- [#2231のCheck](https://github.com/07egta/NODES/actions/runs/50572662735)のLinux全ターゲットテストは12:33 JSTに通過。SolidCraft、配布ビルド、Windowsは完了待ち。main未統合。
- 複数出力の接続先が画面外でもEnterで編集されたことをLinuxで再現。防止のみでは行が表示されなかったため、既存の #2397 には未反映。次に最初のキーで表示し、押し直した時だけ編集することを確認する。

### 12:52 JST: 画面外の配線操作と原点から離した曲線の検証

- [ドラフトPR #2397](https://github.com/07egta/NODES/pull/2397) `cdc1903b50cd5475ed582608afacd094b776bef6`。キーボードフォーカスだけ残った画面外の接続先で、Enterの1回目は表示のみ。押し続けても編集せず、押し直すと対象の接続だけ移動し、Undoで元に戻る。Linuxのエディターテスト43件成功・0件失敗。Windowsと画面外Spaceの個別再現は未確認。
- [#2415](https://github.com/07egta/NODES/pull/2415) のコードを現行 main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` に重ね、分割の後で本体を (+65536, −32768, +16384) mm 平行移動した1形状。Linux 5件成功。実際に出力したSTEPをOpen CASCADE 7.8.1.1で読み込み、閉じたシェルと立体が各1つ、短い曲線が直線に戻らないことを確認。半径のサンプル最大誤差は約 6.39×10⁻⁹ mm、曲線全区間で半径と平面の誤差上限 10⁻⁶ mm を確認した。平行移動してからのBooleanやWindowsは未検証。
- [#2418のCI](https://github.com/07egta/NODES/actions/runs/50576960797) は Linux 全ターゲットのコンパイル後、現行 main と同じ既知のClippy警告のみで停止。#2231のカーネル検証中。main未統合。

### 13:01 JST: #2231のCI中断と密閉空洞の差演算

- [#2231のCheck](https://github.com/07egta/NODES/actions/runs/50572662735/job/156047946912) のLinux全ターゲットは6,381件成功、失敗0件。別工程のSolidCraftでは1,111件中、成功ログ996件と無視31件の時点で、開始から約60分でジョブ中断。失敗したテストはログにないが、全体合格ではない。Linux配布ビルドとWindowsは未実行。Rustキャッシュはミスで保存も行われなかったため、同じ実行をそのまま再起動せず、同一ツリーでカーネル全体のローカル検証を開始した。必須チェックとマージ条件は変更していない。
- [#2416](https://github.com/07egta/NODES/pull/2416) の差演算を遠い座標に置いた密閉空洞で追加確認。Linuxテスト1件成功。符号付き体積は外殻から内殻を引いた36,648 mm³と許容誤差内で一致し、別の差演算で形状を再利用した後も壁・空洞・元のキャッシュを保持した。同時実行速度、Windowsは未検証。

### 13:22 JST: カーネル検証を角丸加工の1件に絞り込み

- [#2231](https://github.com/07egta/NODES/pull/2231) と同一ツリー `2f4d3c504090cdc006f45d7cbda92ac3b313ae89` のLinuxローカル検証は、10分の実行枠で1,077件成功・33件無視・失敗記録0件。未完了は `fillet_tabbed_plate_outer_loop_and_partial_selection_after_hole` の1件。タブ付き板の7辺から127通りの組み合わせを順番に検証するケースで、失敗ではなく未完了。凍結した同じ実行ファイルで該当ケースだけ別に検証予定。CI必須チェックとWindowsは未通過、main未統合。
- [#2397](https://github.com/07egta/NODES/pull/2397) に対する追加のSpaceキー検証もLinuxで合格し、エディター関連は44件成功。最初のSpaceは画面外の行を表示するだけで、押し続けても配線は変わらず、押し直して初めて変更する。今回はテストだけの追加で、PRの公開済みコードは変更なし。

### 13:31 JST: 最後の角丸加工ケースを単独で確認

- [#2231](https://github.com/07egta/NODES/pull/2231) のLinuxローカルで未完了だった127通りの角丸加工を、同じ実行ファイルで単独実行し175.57秒で合格。カーネル1,111件は2回を合算して1,078件成功・33件無視・失敗0件。1回での完走やGitHub CIの合格ではない。Windows未実行、main未統合。

### 13:43 JST: 円筒同士の短い交線とお気に入りのキー操作

- [#2415の修正版](https://github.com/07egta/NODES/pull/2415) を現行 main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` に重ね、半径3 mmと2 mmの直交円筒の共通部分から、実際の短い交線を分割・STEPに書き出し。Linux 1件合格。Open CASCADE 7.8.1.1で、両方の異なる曲面に接する同じエッジを持つ、閉じた有効な立体1つとして再読込。曲線全区間で両面に対する半径誤差を 10⁻⁶ mm 以下と検証（サンプル最大は 6.33×10⁻⁸ / 2.80×10⁻⁸ mm）。今回の実ファイル検証は既存修正の適用範囲を確認するもので、新たな性能比較・Windows実機検証ではない。
- [ドラフトPR #2421](https://github.com/07egta/NODES/pull/2421) `f5a7efd30403db6a97ce6207469b69331525ca7d`。ライブラリの「最近使ったノード」で、Tabで☆に移動すると対象への操作が日本語で分かる。Spaceで対象だけが追加・解除され、元の作品には影響しない。実際のTabを必須にしたLinuxテスト1件合格。テスト済みツリー `16a470b45681653331d7aca3e8726b28ee0f99b5`。Windows・OSの読み上げ未確認、main未統合。

### 14:01 JST: 円筒交線STEPの修正前後を実ファイルで比較

- [#2415](https://github.com/07egta/NODES/pull/2415)：同じテスト・同じ円筒交線に、現行 main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` の旧出力処理と修正版を使用。STEPに記録された曲線を33点評価した半径誤差の最大値は、2つの円筒面についてそれぞれ 1.4996×10⁻⁴ → 6.3322×10⁻⁸ mm、2.6999×10⁻⁴ → 2.7961×10⁻⁸ mm。旧版は実ファイル上で直線になり、意図した精度アサーションだけで失敗。新版はLinuxで合格。Open CASCADE 7.8.1.1は同じ端点で同じ2種類の支持面に接するエッジを識別し、両ファイルを閉じた有効な立体として読み込んだ。
- 新版の曲線全区間の証明と旧版の実測比較は別の証拠。旧版のネイティブ再読込は精度アサーション以降のため未測定。1本の交線での比較で、一般的な精度・速度やWindowsの結果ではない。main未統合。

### 14:40 JST: ブーリアン後に残した平面を開いたSTEPとして保存

- [ドラフトPR #2423](https://github.com/07egta/NODES/pull/2423) `9432e79b62722c6befa6dc71999ec43e12ad4424`。ブーリアン後の交線を境界に持つ平面1枚が拒否されることを再現し、向きのそろった単一平面・境界1本のケースを追加対応。通常の開いた面と、未対応の曲面の拒否は維持。既存フィットと許容誤差は変更なし。
- 現行 main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` にこの修正だけを加えたツリー `a7712cda29f0c683072fca4f59b075f891996154` でLinuxテスト1件合格。実際に書き出したSTEPをOpen CASCADE 7.8.1.1で開き、有効な開いたシェル1つ・平面1枚・立体0個、正しい向きを確認。書き出し元の形状を維持。Windows未検証、main未統合。

### 2026-12-20 14:50 JST — 配線を外す操作の回帰確認と、面積・重心の重複計算
- 複数出力エディター #2397 のローカル追加テスト（`3879ec5bc334b0b70c089a679d2f9fbc5ed145ee`）で、画面外の接続解除を最初の Space で表示し、押しっぱなしでは変更せず、押し直したとき対象の枝だけを外し、Undo で復元することを確認。Linux 45 合格、失敗 0。製品差分や PR は変更せず。
- 同一の移動済みトーラスを参照する実ノードの比較用測定。`ExactArea` と `ExactCentroid` は表示メッシュを温めても、別々に中央値 81.0 ms / 79.4 ms。直接の全質量測定は 80.4 ms。Linux 12 サンプルずつ、同じ出力ビットを確認、基準テスト 1 合格。現行 main `33bc2693` に、同じ不変 B-rep の正常・有限な測定結果だけを保持する独立候補を実装し、比較と停止・移動の回帰を実行中。高速化の結論や Windows の結果はまだない。
- #2423 exact `9432e79b` は GitHub Check [50587145113](https://github.com/07egta/NODES/actions/runs/50587145113) で全ターゲットのコンパイル後、既存の `needless_bool` 1 件で失敗、Windows はスキップ。マージキュー [50587646726](https://github.com/07egta/NODES/actions/runs/50587646726) は現行 main の成功 Check がなく停止。#2231 の新規 CI・承認なし。マージ 0。

### 2026-12-20 15:00 JST — B-rep 質量測定の再利用、比較テストを継続
- 現行 main `33bc2693` 上のローカル候補で、同一トーラスを再利用する面積・重心ノードの返り値が旧測定と各要素のビットまで一致。初回 Linux 比較は 1 件合格、中央値は面積 0.163 µs、重心 0.067 µs。前回の基準は 81.0 ms / 79.4 ms。これは同じ形状の再利用を温めた後のノード呼び出しで、初回の測定やアプリ全体の速度ではない。CPU固定の交互比較、停止・形状変更のテスト、通常作品の保存と再読み込みを別に検証中。
- 採用候補は正常かつ有限の結果を閉じた同一のネイティブ B-rep にだけ保持する。円筒の解析的な面積、開いた面、単独の体積計算は既存経路のまま。コードはローカル、公開やマージなし。#2231 と保護キューに進展なし。

### 2026-12-20 15:10 JST — 面積・重心を共有する候補を GitHub に保存
- 同じ不変 B-rep のネイティブ質量計算を再利用する変更、作業ブランチ `perf/native-mass-reuse-20261220`、[コミット fae4eb78](https://github.com/07egta/NODES/commit/fae4eb78a08cf3692c9d546b284daff43bf4e2c6)、tree `32846c85897cdc9aba7f6db7957396ade6c89682`。現行 main `33bc2693` から4ファイル・1コミットのみ。PR はまだ作らず、main には未統合。
- 単一 CPU 固定の旧／新交互比較 6 本すべて合格。1個の移動済みトーラスで、旧ノード中央値は面積 45.79–88.06 ms・重心 49.14–87.15 ms。再計算を省いた後の温まった呼び出しの中央値はどちらも 1 µs 未満。旧比較 ELF の表示用符号付き体積向けの別コードは測定経路外。新旧の数値ビット一致。追加で停止・変換など単体 2 件と、ノード追加・移動・実ファイル保存と再読み込み 1 件合格。初回計算・アプリ全体・Windows の速度は主張しない。
- #2416 と共有箇所の差分競合を確認。表示用体積とネイティブ質量キャッシュを別々に残すローカル合成を作成し、差分と整形のみ確認。両方を統合した実行はまだ行っていない。#2423 の環状面対照は Linux 1 件合格。穴つきの水平面は2境界を保持して再読み込みでき、実際の交差曲線を持つ傾いた環状面は従来どおり安全に拒否した。#2423 の Draft は変更なし。
- #2231 は exact Check 50572662735 が停止したまま。main の必須 Check とキューは依然保留。今回はマージなし。

### 2026-12-20 15:20 JST — 配線解除が関係のない枝へ波及しないことを検証
- #2397 のローカル検証（テストソース `bb57c40d4e43bd985ef369846098af58570e1e04`）。画面の操作で複数出力の配線を1本解除し、同じ評価器で変わるべき結果だけが 107 → 100 に変わり、別の2枝は 207 / 302 のまま。Undo・Redo・別名保存・再読み込みも新しい評価器と同じ結果。元ファイル不変。Linuxのエディター試験は通算 46 件合格。テストのみ、既存 Draft・製品差分は変更なし。Windowsと通常の編集画面への一般化は未確認。
- 面積・重心の再利用と #2416 の表示用体積キャッシュを合わせたコードで、表示用メッシュの差し替え時に別々の結果が維持され、本体の移動では両方が再計算されるテストを追加。Linux実行待ち。#2418 の保存先ガードは isolated ビルド中。main と #2231 の必須チェックは変化なく、マージは0件。

### 2026-12-20 15:30 JST — 未使用の名前でも管理バックアップに保存しない
- [#2418](https://github.com/07egta/NODES/pull/2418) のローカル Linux 追加検証が 1 件合格。実際の「コピーを保存」で、同じ未使用の日本語ファイル名を、普通の似た名前のフォルダーには保存して再び開けた。一方、本物の管理バックアップ用フォルダーへの作成は拒否。元ファイルと既存のバックアップ、編集中の状態は不変。テストのみで製品や Draft は変更なし。Windows と GitHub CI は未通過・未確認。
- 面積・重心と表示用体積の両キャッシュを同時に検証する Linux ビルドを継続中。#2423 の穴あき平面を別の CAD カーネルで読むため、テストだけの書き出しを準備。既存製品コードと一字も変わらないことを確認し、独立の検証器は合成した円環で動作確認した。実際の NODES のファイルを使う確認は直列待機中。保護キューの必須チェックは変化なく、マージ0件。

### 2026-12-20 15:40 JST — 穴付き STEP の別カーネル検証と、計算高速化の整合
- NODES が実際に書き出した水平な穴あき平面の STEP（SHA-256 `c7f8408fd8f6b8485be6cfafa5c72bfe4cd263eda236adf0f3657f1c272e96e0`）を OCCT 7.8.1.1 が受理。開いた平面1面・閉じた輪郭2本・ソリッド0。8点の確認で穴、材料、外側を正しく区別し、面積 65.97344572538564 mm² は理論値 21π と一致。傾いた Boolean 交差曲線の穴付き平面は従来の拒否を保持。Linux のネイティブ試験 1 件合格。#2423 はテスト用の検証で製品変更なし、Windows 未検証。
- 面積・重心キャッシュと #2416 の表示用体積キャッシュを組み合わせた Linux 9 件合格、失敗0、計測用1件は対象外。表示用メッシュの入れ替えでは表示用だけを初期化し、立体の移動では両方を再計算。Boolean の差・交差、停止、保存・再読み込みも確認。合成はローカルで、既存 PR や main は未変更。#2231 の必須チェックは保留のまま。
- 複数の枝を持つ Dispatch.B を付け替えて保存する実エディター試験は実行中。普通の「名前を付けて保存」も管理バックアップを選び直す恐れがあり、署名済み main 上での再現試験と候補を別々に準備中。まだ不具合確定・PR提出はしていない。

### 2026-12-20 15:50 JST — Dispatch.B の付け替えと、遅いフィレットの計測準備
- #2397 の別の Linux エディター試験で、実際の右クリックから Dispatch.B を別の入力に付け替え、取り消し・やり直し・コピー保存・再読み込みまで検証。空の枝を含む5経路と枝内の値の順序、同じ番号を使う別ノード、独立した Dispatch.A、元ファイルを保持。Linuxの対象試験と全体46件が合格。テストだけで既存 Draft は変更なし。
- #2231 の長いフィレット試験（127通りすべて）を、形状の生成・妥当性確認・表示メッシュ・境界チェックに分けて時間を記録するローカル試験を準備。元の確認条件と全127ケースは維持。現行 main の GitHub 必須 Check は失敗、キュー 50592932071 は保留、マージ0件。通常の別名保存で管理バックアップを上書きするかの再現ビルドは引き続き実行中で、まだ実機判定なし。

### 2026-12-20 16:00 JST — 「名前を付けて保存」から自動バックアップを保護
- 署名済み main `33bc2693` で通常の保存画面を操作し、自動バックアップ内の前版を上書きして、そのファイルを編集中の作品として採用してしまう不具合を再現。[Draft #2424](https://github.com/07egta/NODES/pull/2424)（head `0a502443eb126bfb477a968df28f9768e055bb6f`、tree `70fbfc5d50668cfcd12b80a5d9493dc4934fc597`）で、別名保存の書き込み前にその保存先を拒否する。普通の別名保存、元の作品、前版、復旧ファイル、編集中の状態を保持。Linux 再現試験は修正前失敗・修正後合格、関連の重複なし12件合格。Windows/必須 CI は未確認で、未マージ。
- 127ケースをすべて残したフィレットの工程別計測は実行中。STEP の曲線のふくらみが出力面に収まるかの実測を直列待機。配線移動では検索欄から最初の Esc で抜けたときに移動が解除される恐れがあり、長押しと押し直しを分ける再現試験・候補を準備。いずれもまだ結論なし。#2231・main 必須チェックの保留は変化なし。

### 2026-12-20 16:10 JST — フィレットの時間内訳と、保存・配線の追加検証
- 127通りの既存フィレット試験を全件実行し合格。Linux CPU固定で計222.46秒、内訳は妥当性確認138.13秒、フィレット計算77.16秒、表示メッシュ7.09秒。4辺を選んだ特定の5ケースでフィレットだけに約37.17秒。実際にどの処理が繰り返されるかは次の計測で確認する。アプリ全体の速度改善やCI復旧はまだない。
- #2424 の正確な GitHub Check 50594184928 は全ターゲットのコンパイル後、既存の `needless_bool` で失敗。Windows と Save As 試験は未実行。#2417／#2319 と合わせる場合は、管理先の拒否後に元の「開く」を保持し、新規ファイルに保存してから開く局所テストを準備。合成はローカル、未実行。main の新キュー 50594646425 は保留。
- 配線移動中の検索欄と Esc を実際のイベントで再現する Linux 試験を開始。STEP の細い曲線のふくらみ試験は、最初の試験で書き出し前の面の識別に失敗。試験側を Truck の FACE_SURFACE と最終 STEP の ADVANCED_FACE の両方に対応させた。製品の不具合はまだ未確認。

### 2026-12-20 16:20 JST — 検索中の Esc が配線移動まで取り消す不具合を修正
- 複数出力エディターで、配線移動中に検索欄から抜ける最初の Esc で移動まで取り消される挙動を、実際のキー操作で再現。候補は最初の Esc と長押しでは配線の移動を維持し、検索欄を離れた後の新しい Esc だけで移動を取り消す。元データと履歴は変更なし。Linuxで修正前失敗、修正後の単体と関連46件に合格。公開済み #2397 の正確なソースに適用できる別パッチを用意したが、そちらのネイティブ試験・GitHub反映・Windows検証はまだ。
- フィレットの遅いケースが何度やり直すか、既存の受入条件を変えない診断を直列待機。STEP の面を識別する修正済み試験も実行中。#2424 と #2231 は GitHub 必須チェックの既存の止まり方から変化なし。マージ 0 件。

### 2026-12-20 16:30 JST — STEPの曲線境界を含みきれない書き出しを再現
- 閉じた立体のSTEPを実際に書き出した2ファイルで、境界曲線が Y=0.630 mm に達するのに、その土台の曲面は Y≈0.604 mm で終わることを再現（片方は大きく平行移動）。STEPの記録とOCCTで読み込んだ曲面の制御点・範囲の両方で確認した。OCCTは両ファイルを有効なソリッドと判定しており、読み込めることだけではこの欠けを検出できなかった。
- 複数の区間を持つスプライン境界の場合は、任意の切り縮めを見送り元の曲面を保持する候補を実装。旧ファイルのハッシュと再現条件を確認するランナーで、候補の実ファイルと過去の部品寸法の回帰（#1198）を別に確認する。検証待ちで、main／GitHub製品コードへの反映はまだ。
- #2397 のEsc修正を公開中の正確なDraftへ適用した検証も直列待機。#2231 と #2424 の必須 CI 状況に変化なし。マージ0件。

### 2026-12-20 16:40 JST — STEPの曲面が境界に届かない不具合の修正
- [Draft #2425](https://github.com/07egta/NODES/pull/2425)（head `0fb2af8c4e29a81b515e264b6d52c0e5f71a4a98`、tree `1d89563f06de547824c7c9b9125e8c26f99f355c`）に修正を反映。内部に区切りを持つスプライン境界では、任意の曲面の切り縮めを見送り、元の範囲を残す。署名済み main では実際の出力2件で曲面が Y≈0.604 mm までしかない一方、境界は Y=0.630 mm に達した。修正後は両方の実ファイルで平行移動にかかわらず Y=0.620 mm の既知の曲面上の点を OCCT で確認。別ソフトのトリム面の拾い方までは変えていない。
- Linuxでは修正前の再現試験は失敗、修正後はSTEP出力7件、過去の部品寸法 #1198 を含む重複なし8件が合格。直線・単一区間スプラインの経路と許容誤差は変えない。Windowsと必須 GitHub CI は未確認、main未統合。
- 遅いフィレットの初期準備と形状作りを分ける追加計測をローカルで準備。公開 #2397 の Esc 試験は実行中。保護キューは変わらず、マージ0件。

### 2026-12-20 16:50 JST — 配線移動中の Esc 修正を既存 Draft に反映
- [#2397](https://github.com/07egta/NODES/pull/2397) の公開 head `cdc1903b` で、検索を閉じる最初の Esc が配線移動まで取り消す問題を再現。修正後は最初の Esc と長押しでは移動を維持し、入力欄の外で押し直したときだけ取り消す。元データ・検索値・履歴に変更なし。公開 head 相当の Linux 試験で修正前失敗、修正後44件合格。既存 Draft に `fc625ce85e264889cdc11eb04773d0b3b2ebe235` を通常の追記で反映。Windowsと新CIは未確認。
- STEPは #2425 の必須 Check 50597750259 が既存の Clippy 警告で停止。修正後の曲面範囲とは別に、OCCTが作る2D境界が限られた箇所で3D境界から約0.029 mmずれる点を確認。同じファイルからふくらみの量だけゼロにした対照ではずれ0。曲面は両方で同じなので、今回公開済みの曲面範囲の修正とは別の読み込み側の現象として扱う。製品の変更なし。
- フィレットの繰り返し初期準備を測る試験を実行中。現行 main は既存Check未通過で、キュー 50598179125 は保留。マージ0件。

### 2026-12-20 17:00 JST — フィレットの初期準備だけでは遅さを解消できない
- 5ケースのLinux計測が合格。遅い2ケースの各24回で繰り返した初期準備を、2回目以降すべて省けたとしても各約0.42秒、処理時間の約5.3〜5.5%が上限。処理の最適化はまだ行わず、判定やキャンセルを変えない。次の試験で、同じエッジの選び直しと実際の形状生成を分けて測る。
- 別名保存の管理先拒否、保存先が途中で変わった場合の保護、保存後に開く作品の保持を組み合わせたローカル試験を起動。公開済み #2397 の exact Check 50598554981 は既存 Clippy で停止し、Windowsは未実行。現行 main のチェックは変化せず、新キュー 50598970433 は保留。マージ0件。

### 2026-12-20 17:10 JST — 別名保存の拒否が「次に開く作品」を失わないことを検証
- 別名保存で自動バックアップへの書き込みを拒否しても、編集中の状態と「次に開く作品」の指定が残ることを確認。別の名前を指定し直すと、先に編集内容を保存してから、元々指定されていた作品を開けた。変更検知を含む3つの修正を合わせたローカル Linux 試験は重複なし13件合格。試験した組み合わせは旧ベースのため、現行の署名済み main に同じ挙動を移した統合候補を別に準備。まだ実行・公開していない。
- 日本語の検索を変換中に押したクリックで前の入力先に配線されるか、公開 #2397 の正確なソースで再現を確認する試験を待機。フィレットの形状生成の工程別計測はビルド中。既存GitHubチェックの状況は変わらず、マージ0件。

### 2026-12-20 17:20 JST — フィレットの遅さを辺ごとの形状作りまで絞り込み
- Linuxの既存の形状判定を残した計測5例が合格。遅い2例では辺を1本ずつ処理する部分が約90%を占め、2回目のループ探索を省いても短縮できるのは最大約2.5%だった。探索やキャンセル判定は変更せず、次は局所フィレット、曲線に沿ったフィレット、形状と履歴の再構築を分けて計測する試験を直列待機にした。速度改善は未実装。
- 公開 #2397 上で、日本語変換中のマウス操作が古い検索先に配線するかを調べる再現試験はビルド中。3つの別名保存ガードを組み合わせた現行 main ベースはまだネイティブ未検証。署名済み main のGitHub Checkに変化なし。マージ0件。

### 2026-12-20 17:30 JST — 日本語変換中のクリックで古い接続先に配線される問題を再現
- 公開 #2397 の正確なコードで、日本語変換中に旧候補を押し、変換が解除されるタイミングで離すと、移動中の Dispatch.B が旧候補に接続されることを Linux の実UIイベントで再現。旧候補への配線と Undo 追加まで確認した。このクリックだけを接続先で無効にし、確定後に改めて押した場合は通常どおりにする候補を実装し、検証中。未公開。
- 遅いフィレット2例では、曲面に沿って丸みを作る rolling-ball の処理が約4.29／4.41秒、各候補の形状づくり全体の約58〜60%を占めた。履歴の再構築は各約0.5秒。段階別のテストは合格したが、高速化はまだ実装していない。現行mainの署名済み保存ガード統合テストも直列待機。キューは必須 Check 未通過のため保留で、マージ0件。


### 2026-12-20 17:40 JST — 複数出力の日本語変換中クリックと、現行main上の別名保存

- [#2397](https://github.com/07egta/NODES/pull/2397) Draft に `d855961d3dd8d3a2b3f6bdfc953e4229fe7f4137` を追加。日本語変換中に旧候補で押し始め、変換が閉じたフレームで離したマウス操作を配線に使わない。変換確定後の新しいクリックだけで意図した Dispatch.B の接続先に変わり、隣接出力と Undo を保つ。旧公開コード＋回帰テストで意図通りに失敗、修正後 Linux の実エディター入力回帰を含め45件成功。tree `58dc7f8e0e4eba606bd2f264ee39e6a68a032689`。Windows実機IME・main統合なし。
- 現行の署名済み main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` に既存の別名保存3修正を組み合わせ、管理バックアップを拒否した後も保留中の作品を維持し、正規の別名保存から開けることを再確認。tree `83bbe6c3bc2847d0e4f123da62afbab3b9c3133d`、Linux 21件成功、統合・公開変更なし。通常の保存先確認を含み、新規コピー保存2修正は対象外。


### 2026-12-20 18:00 JST — STEP境界の再現とフィレット重複処理の特定

- [#2425](https://github.com/07egta/NODES/pull/2425) とは別の検証。曲面と3D境界を変えず一辺を四分割した実STEPを比較。OCCT 7.8.1.1で両方とも有効な閉じたソリッド、同じ曲面制御点、3D境界誤差2.23e-16 mm以下。境界を曲面に移した際のサンプル最大ずれは0.0290454 mm→7.61e-8 mm、誤って外側と判定された内側の2点が内側に戻り、外側点は不変。対象形状かつ当該版での結果で、製品コード・エクスポート規定・Windowsは未変更。Linuxの出力試験1件合格、STEP SHA-256 `03ca2d7926ab1d66bf890addd9d395d4f71478abbb2e5d22bd5698b12a9c7b84`／`8bc44ab0ede538f12cf3afbcb1f03917f580c984b90497aa7748928d8e2907ba`。
- フィレットの低速2ケース（60・108）は、各24順序すべてで同一構築入力の計算を1回ずつ実行（曲面を含む入力形状のバイト列・選択辺・半径を比較）。消費した選択順は各24通りで、結果や処理順を同一と見なせない。Linux診断1件合格、構築の合計4.94秒／4.55秒（計測時の対象箇所のみで高速化の達成ではない）。次に出力形状と面・辺履歴を同一位置で比較。mainは `33bc2693`、既存のCheck失敗でマージ保留。


### 2026-12-20 18:10 JST — フィレットの形状と面・辺履歴を照合

- 低速2ケース（60・108）、いずれも24順序の全部で、丸めた本体の形状バイト列と面・辺の順序付き履歴が一致。再構築直後と元形状への履歴接続後を別々に照合し、それぞれ18面・42辺、空でない由来情報を確認。従来の候補判定・順序変えはそのまま。Linux診断1件合格。計算の再利用は、同じ実行内・同じ元形状に限る試作を準備中で、速度改善や一般化は未確認。実験は公開コードやmainに反映していない。


### 2026-12-20 18:20 JST — フィレット試作の実測と STEP の3分割対照

- Linuxの同一バイナリ内対照で、遅い2ケースの丸め構築は24→1回、再利用23回、元の形状候補判定24回を維持。最終形状のバイト列と面・辺の履歴は一致。所要時間は7.58→2.31秒と7.35→2.24秒（各一対の参考値、準備の再利用も含む）。通常ビルドと取り消し可能な処理では無効の試作で、Windows・通常GUIの短縮や製品反映ではない。
- 同じSTEP曲面・3D境界を1／3／4辺で比較した追加試験。NODESは警告なしで全3ファイルを閉じた6面の形状として再読込。OCCT 7.8.1.1の曲面境界のサンプル最大ずれは0.0290454／0.000001971／0.0000000761 mm。3辺でも今回の曲面内外分類は4辺と一致したが、残差は同等ではない。3D固体の深さ側の分類は全ファイルで一致しており、製品の出力方式は変更していない。


### 2026-12-20 18:30 JST — 原点から離れたSTEPの短辺消失

- 曲面を (65536, −32768, 16384) mm 移動した対照で、NODESのSTEP出力が実在する短いスプライン境界を削除する別問題を確認。3／4辺の2ファイルは同じバイト列に潰れ、曲線と頂点のずれが約0.02817 mm。NODESで再読込すると6面の閉じたソリッドではなく4面の開いた形状になる。原点側3方式と移動後の未分割対照は再読込正常。OCCTの「有効」はこの境界消失を検出しなかった。原因箇所は頂点の原点距離に連動する短辺除去で、[#2425](https://github.com/07egta/NODES/pull/2425) の曲面範囲とは別。既存の [#2289](https://github.com/07egta/NODES/pull/2289) のポール判定で防げるか、現行mainに組み合わせて実ファイルの回帰を開始。未修正・未統合。


### 2026-12-20 18:50 JST — STEP短辺の修正候補を実ファイルで検証

- 署名済み現行main `33bc2693` に [#2289](https://github.com/07egta/NODES/pull/2289) の短辺除去部分を組み合わせたLinux検証で、移動後の短いスプライン片を保持。旧版はいずれも12辺まで減り、4面の開いた形状になった。修正候補は14／15辺を保ち、全6ファイルを警告なしで6面の閉じた形状として再読込。対象外の4ファイルは旧版と同一バイト列。OCCT 7.8.1.1でも6ファイルを検証し、分割した曲面境界の内外判定が期待値と一致した。回帰を含むSTEPテスト7件合格。これはローカル組み合わせの結果で、既存Draft本体の試験は続行中。main・Windowsは未検証の製品反映なし。
- 実際のホイール入力で画面外にしたTabフォーカス中の「最近」欄の星に、Spaceを押すと見えないままお気に入りに追加される不具合を再現。旧版の表示中のキーボードとマウスホバー対照2件は合格。最初のキーで表示だけ、次の新しいキーで切り替える修正をローカル検証中。


### 2026-12-20 19:00 JST — STEPの回帰テストを既存Draftに追加

- [#2289](https://github.com/07egta/NODES/pull/2289) の正確な公開ソースに対して、原点から離れた短いスプライン片を含む実ファイル6件を再検証。12／14／15辺を保持し、すべて6面の閉じた形状として警告なしで再読込。現行mainに修正を組み合わせた前回のGreenと6ファイルのバイト列は同一。LinuxのSTEPテスト7件合格。再発防止テストだけを同じDraftに追加（`c06f7ba0a81e0884782c1cdab8896e8ad8d42ed1`）。製品コード・mainは変更しておらず、Windowsは未検証。
- フィレットの試作は、キャンセルが入ったキャッシュ候補から値を返さず、重い計算に入ったのは初回の1回だけであることをLinuxで確認。通常の画面で結果を採用する経路は未検証。今回は橋渡し部分が、停止済みの操作から渡された有効な形状を公開せずに捨てることを確認するテストを追加で実行中。


### 2026-12-20 19:04 JST — 画面外のお気に入りの誤操作を修正

- [#2421](https://github.com/07egta/NODES/pull/2421) の同じDraftに `786c9c509e6fa383547bf340323d5a3bb4d0aaf4` を追加。マウスホイールで画面外に移ったTabフォーカス中の星は、最初のSpaceで表示するだけ。押しっぱなしでは切り替えず、次の新しい入力で目的の星だけを切り替える。旧版は最初のキーで誤操作を再現。Linuxの同じテストバイナリで回帰・表示中のキーボード・ホバーの3件が合格し、回帰に表示後の実ポインター操作も含む。Windows・main未反映。


### 2026-12-20 19:30 JST — 計算終了時に取り消された形状を捨てる検証

- 署名済み現行main `33bc2693` 上で、正常なB-repが得られたあとに取り消し要求が入る状況を、アプリと形状カーネルの橋渡し部分で再現。操作は「計算を停止しました。」を返し、元の形状は同じバイト列。取り消しを外した次の操作は同じ形状を受け取った。Linuxの閉じた形状・取り消し関連3件が合格。このテストでは正常形状を注入しており、実際のフィレット再利用やデスクトップ画面の挙動を確認したものではない。実際のキャッシュ候補に停止をかける結合試験は別に準備。既存DraftのCIは継承された警告で止まっており、mainは未変更。


### 2026-12-20 19:40 JST — メモ本文に日本語の未確定文字を保存しない

- [#2426](https://github.com/07egta/NODES/pull/2426) Draft `d183d9c18a7d81d9f3ddd9b62a2fa1860bd2f5fe`。実際のダブルクリック編集、フォーカス、変換表示を再現。旧版は確定前に「原稿みかくてい」を作品データに入れていた。修正後は変換中の文字は表示のみ、取り消しでは原稿を維持、確定と通常 Enter では「原稿確定」に続く改行まで作品データに残る。隣のメモも不変。メモ4件＋共通IME5件のLinuxテストが合格。対象は本文のメモリ内の作品データの往復。Windows実機IME・見出し・ディスクへの自動保存は未検証。貼り付け時のNUL対策は別の [#2328](https://github.com/07egta/NODES/pull/2328)。mainは未変更。

### 2026-12-20 19:50 JST — STEP書き出しで、平行移動後だけ別々の円筒面を誤って統合

- `33bc2693529427922b8a8e6c2f7b5c63cda9a530` のLinux再現。半径5 mm・軸間隔0.00390625 mmの円筒面2枚で構成したレンズ状の立体は、原点付近では4面を保持。平行移動後、公開STEP書き出しは4面→3面となり、基準外の点が内部に変わった。NODESでは警告やフォールバックなし。独立したOCCT検証で閉じたソリッドでも体積が約0.10417 mm³増えていた。別のSTEP構造検査でも面が参照する円筒が2→1本になり、片方の軸が消えることを確認。短い辺の問題とは別件。円筒軸の比較を原点距離に依存させない候補は検証中。修正・main反映・Windows実機検証は未完了。

### 2026-12-20 20:00 JST — メモの実ファイル保存・復旧とフィレット中断を検証

- [#2426](https://github.com/07egta/NODES/pull/2426) `d183d9c` と [#2328](https://github.com/07egta/NODES/pull/2328) `c48f4e7` をローカルで組み合わせ、Linux 12件合格。実際に日本語の名前の `.morph` と復旧ファイルを保存・再読込し、変換中は「原稿」、確定後は両方に「原稿確定」が残る。貼り付け対策との組み合わせを検証。定期自動保存の発火やWindows実機は未検証。
- signed main `33bc2693` への実験用テスト差分で公開フィレット入口を直接呼び出し、Linux 1件合格。通常経路で24候補のうち23件をキャッシュから再利用し、形状と履歴は再利用なしと一致。実際のキャッシュヒット直前に中断を入れると結果を破棄し、元データとプレビューを保持。再試行で同じ結果。テスト限定の実験で、製品への有効化・GUIワーカーの採用・速度改善は今回の結果に含まない。mainは未変更。

### 2026-12-20 20:10 JST — STEPの円筒面誤統合を修正候補に

- [#2427](https://github.com/07egta/NODES/pull/2427) Draft、`64976c24fbf625cb64e47625ece1ec5afa97ad75`。座標を平行移動するだけで別々の円筒面が統合され、外側に誤って材料が増える不具合を、軸の比較を局所半径基準にして修正。出力を簡易経路へ戻すのではなく、最適化したSTEPでも2本の軸と4面を保持。LinuxのSTEP書き出しテスト7件合格。独立OCCTで実ファイル6件が正しい4面・1ソリッド・内外判定。影響外の4ファイルはバイト一致。main未反映、Windows未検証。
- 日本語メモの [#2426](https://github.com/07egta/NODES/pull/2426) は貼り付けPRの修正なしでも、本文の未確定文字が作品・復旧ファイルに出ないことをローカルテストで確認。既存修正＋追加テストのみでLinux 10件合格。追加テストはまだ公開ブランチに未反映。定期自動保存やWindows実機の証拠ではない。

### 2026-12-20 20:30 JST — 正しい円筒面の統合とメモの実保存を追加検証

- [#2427](https://github.com/07egta/NODES/pull/2427) の修正で別軸を維持しつつ、実際に同じ軸を持つ円筒半面2枚は原点付近と平行移動後の両方で1枚に統合できることを確認。公開STEPは3面・円筒面1枚。Linux 1件と独立OCCT 2ファイルで、有効な閉じた立体、体積、全16点の内外判定を確認。追加試験はローカル。斜め軸は検証中。
- [#2426](https://github.com/07egta/NODES/pull/2426) `881525d1612b6316b8508bce53933d1d5aff52fd` に前回の実ファイル保存・復旧テストのみ追加。製品コードの追加変更なし、Linux 10件合格。別経路の右クリック「メモの見出し」では日本語の変換途中の文字が作品データへ入るのを旧版で再現し、修正を検証中。main・Windows実機は未確認・未反映。

### 2026-12-20 20:40 JST — 傾いた同軸円筒面も正しく統合

- [#2427](https://github.com/07egta/NODES/pull/2427) の円筒軸比較の修正で、軸を約41°傾けた円筒の同軸面も、原点付近・平行移動後の両方で1枚に統合。公開STEPが円筒面1枚とフタ2枚を実際に参照することを確認。Linuxの追加テスト1件合格、独立OCCTで2ファイルを読み直し、各1ソリッドと全20点の内外判定・体積を確認。この対照テストはローカル。別軸を傾けた場合やWindows実機は今回の対象外。main未反映。

### 2026-12-20 20:50 JST — メモの見出しの未確定文字を隔離、STEPの対照テストを公開

- [#2426](https://github.com/07egta/NODES/pull/2426) `7f5bd1ee5eff1c320078d276c600de68ce631980`。実際の右クリック→Tabで開いた見出し編集で、変換途中の「みかくてい」が保存対象の作品データとして直列化されていた。修正後は画面にのみ表示され、取り消しで元の「見出し原稿」を維持、確定で「見出し原稿確定」が1回だけ入る。本文や他のメモはそのまま。Linux 11件合格（見出しの直列化はメモリ内、別の本文テストはディスクまで）。Windowsの実機IME未確認。
- [#2427](https://github.com/07egta/NODES/pull/2427) `43342e2bc6d6a5465a559d81cfcda7a1755034b0`。同軸面を正しく1枚に統合するテストを通常軸・斜め軸の両方で既存Draftへ追加。製品コードは追加変更なし。Linux 9件合格。生成した4ファイルは独立OCCTで検証済みのファイルとバイト一致。どちらもDraft、main未反映。

### 2026-12-20 21:00 JST — 傾いた近接円筒でも別々の軸を保持

- [#2427](https://github.com/07egta/NODES/pull/2427) の正確な製品差分に対して、約41°傾けた、軸間隔0.00390625 mmの円筒面2枚を原点付近と平行移動後で追加検証。公開STEPは最適化のフォールバックなしで4面・別々の円筒軸2本を保持。Linux 1件合格。独立OCCTで6ファイルを開き、全36点の内外判定・体積と、実ファイルの面から参照される円筒軸を確認。これは修正候補の追加証拠で、旧版の斜め軸やWindowsは未検証。新しい試験差分はローカルのみ。main未変更。

### 2026-12-20 21:20 JST — 試験版で振り分け A/B を個別に配線

- [#2428](https://github.com/07egta/NODES/pull/2428) Draft、`b34e5d5ad363d8acd26f3dc07867341c4aae335b`。未固定の振り分け A/B を試験版の複数出力エディタで選んで独立に配線できるようにした。小窓では既存の接続表示を優先し、A/Bを選ぶと入力側へ戻る。固定済みノードから復元できない A/B は表示しない。元ファイルは変更せず、配線を表せない通常形式へ黙って書かない。
- 旧版でボタンがないことを実画面で再現。修正後は実際の配線、Undo/Redo、試験形式で別名保存、読込後の A=[10,30]、B=[20,40]、加算=[30,70] を確認。既存の360×500/560×400の接続表示テストを含め、Linux 31件合格。通常エディタへの対応・V3編集・Windows実機は未確認。main未反映。

### 2026-12-20 21:30 JST — 傾けて切った円筒の曲面積を計測

- [#407](https://github.com/07egta/NODES/issues/407) の形状精度調査。半径5 mmの円筒を `z=6+0.5x` で切り、平面のふたを外した曲面だけを測定。原点付近では厳密計算の適用外で、近似値188.490336699 mm²、解析値188.495559215 mm²、差0.00522 mm²。平行移動後に落ちたのは比較用の水平円筒の厳密判定で、傾いた円筒の移動後の面積はこの時点で未測定。判定と近似面積を分ける追試を開始。試験のみ、製品変更なし。

### 2026-12-20 21:40 JST — 依存関係診断の高速化実験と見出し再表示の確認

- 評価済みの合成グラフを固定し、依存関係・最長経路を集計する部分だけを比較。8,191ノードで1回あたりの中央値7.06→1.36 ms、16,384ノードで15.73→3.15 ms（Linux、CPU固定、7組の交互計測）。試作と既存処理の診断値、一度だけの中断、疎なIDの既存経路を検証。本体には未反映。アプリ全体の速度ではない。実際の診断経路へ組み込む候補を別途テスト中。
- [#2426](https://github.com/07egta/NODES/pull/2426)に対するローカル追試。日本語の変換中に実際のメモの見出しメニューを閉じて同じメモを開き直しても、変換途中の文字は復活せず、別の同名メモも変わらない。Linux 12件合格。追加したのはテストのみで、Windows実機未検証。

### 2026-12-20 21:50 JST — 円筒面積を4つの座標位置で比較

- [#407](https://github.com/07egta/NODES/issues/407) の追試、Linux 7件合格。傾けて切った円筒の近似面積は全4位置で解析値との差が約0.00522 mm²とほぼ同じ。比較用の水平円筒は原点付近と1 mm移動で厳密計算できたが、大きく正負に移動すると、ふちを調べる前の円筒面の判定で対象外となり、近似計算との差が約0.00409 mm²になることを確認。計算の許容差は広げず、円筒の局所座標で判定する候補を検証中。今回の結果はローカル、mainには変更なし。

### 2026-12-20 22:20 JST — 診断の高速化と円筒面積の修正を公開

- [#2429](https://github.com/07egta/NODES/pull/2429) Draft、`93509e2fbc6ee0b33add4907e33d056b96243da7`。ノードIDが連続する検証済みグラフでは、依存関係集計の作業領域を配列に変更。疎なIDは既存経路を維持。診断レポートはバイト一致し、公開APIの中断テスト4件を含めLinuxの通常テスト9件合格。合成グラフで対象工程の中央値7.12→1.54 ms / 16.27→3.32 ms。全体速度ではない。
- [#2430](https://github.com/07egta/NODES/pull/2430) Draft、`ee4f283cd48857c04d02a0d05a61590bf78bd0e6`。大きく平行移動した円筒面でも既存の厳密な円弧・ふち条件を適用できるよう修正。比較用の円筒では解析値との差約0.00409 mm²の近似から、厳密計算との差約6.6×10⁻¹¹ mm²に。斜め切断の近似計算、不正な重みと非円形の拒否は維持。Linux 9件合格。どちらもDraft、main未反映。

### 2026-12-20 22:30 JST — 小画面の配線移動を修正、見出しの日本語操作を回帰テストに

- [#2428](https://github.com/07egta/NODES/pull/2428) `dab6f12fd287445fd2f967f3990d7132db8c98bf`。560×500でホイール移動後に実際に振り分けBを押すと、選択はできても画面外の入力に戻らないことを再現。修正後は追加のホイール入力なしで入力欄が見え、キーボードのフォーカスを別の入力へ強制移動せず、Bを配線して元に戻せる。ホイール・クリック・配線・Undoの実操作と既存の保存/再読込を含むLinux 32件合格。
- [#2426](https://github.com/07egta/NODES/pull/2426) `e7c4ea862f5af622c66983e39e069c96d7da7530`。製品コードは変更せず、実際の見出し編集で最初のEsc＋変換終了イベントは変換だけを取り消し、次の新しいEscで閉じること、外をクリックして同じメモを開き直しても未確定の文字が戻らないことをテストに追加。Linux 13件合格。Windows実機やOSのIME全般は未検証。

### 2026-12-20 22:40 JST — 診断全体を計測、曲面重心の未対応を再現
- [#2429](https://github.com/07egta/NODES/pull/2429) `93509e2fbc6ee0b33add4907e33d056b96243da7` の製品コードに計測専用テストを重ね、実Evaluatorの正常な評価結果を固定して診断1回全体を比較した。出力JSONは全項目一致。Linux固定CPUで2,047ノードは2.42→1.14 ms、8,191ノードは10.93→5.49 ms（7組ずつ、同じバイナリの適応経路対マップ固定。各組の速度比中央値2.12倍、2.15倍）。評価、JSON化、画面表示は測定対象外。比較前後の同値性と既存4件、ベンチ1件が合格。Windows未検証、Draftのまま。
- 既存Scalar ExactAreaで面積が求まる円筒の1/4曲面でも、型付きExactAreaが面積と重心を一緒に返せないことをLinuxで再現。曲面重心を解析的に求める限定候補を検証中。対象外の曲面には近似値を返さない。
- [#2426](https://github.com/07egta/NODES/actions/runs/50631596268) と [#2428](https://github.com/07egta/NODES/actions/runs/50631598811) の更新後CIもmain由来のClippyで終了、Windowsは未実行。[マージキュー](https://github.com/07egta/NODES/actions/runs/50632117751) は現行main `33bc2693` の成功待ち。対象27件、統合0件。

### 2026-12-20 23:30 JST — 円筒の一部の面積と曲面重心
- [Draft #2431](https://github.com/07egta/NODES/pull/2431) `8e29057d073ff67797527d3f4b1f5292d17163b9`。円筒の一部を展開した輪郭が長方形と確認できる1枚の曲面で、型付きExactAreaが面積と曲面重心を別の出力に返す。境界の繋がりを局所座標で確認し、隙間や切り欠きに長方形の重心を当てはめない。完全な一周、穴や複数の面には適用しない。平面と従来の面積単独出力はそのまま。
- Linuxの単体2、公開型付きAPI 11、カーネル7の計20件合格。移動・向き反転・角度の切れ目をまたぐ実形状、切り欠きと隙間を除外する輪郭テストを含む。標準エディタへの接続、Windows実機、[#2430](https://github.com/07egta/NODES/pull/2430) との組み合わせは未検証。現行mainの必須CIは既存Clippyで保留、対象27件の統合は0件。

### 2026-12-20 23:40 JST — 部品名と複数出力ファイルの案内を再現
- Linuxの部品編集欄で、日本語変換を確定する前に実際の部品ファイルを書き出すと、未確定文字まで部品名に入ることを確認。既存の部品ライブラリ操作2件は合格。
- 複数出力ファイルを通常の「開く」に渡すと、配線・元のファイル・編集中の内容・Undo履歴は保持されるが、専用エディタでの開き方が画面に出ないことを確認。両方の修正候補を検証中で、まだmainには反映していない。
- [#2431のCheck](https://github.com/07egta/NODES/actions/runs/50637898618) は既存のClippyエラーで終了し、曲面重心のテストとWindowsは未実行。[通常キュー](https://github.com/07egta/NODES/actions/runs/50638470798) もmain自体のCheck成功待ち。マージ可能0件。

### 2026-12-20 23:50 JST — 部品名を確定して保存し、複数出力ファイルの開き方を案内
- [Draft #2433](https://github.com/07egta/NODES/pull/2433) `5e63579801df0ad977bfaef9e243675b461df7b1`。部品名の変換中は確定済みの日本語だけを書き出す。同じ名前の別の部品に切り替えても変換中の文字は引き継がれず、新しく確定した名前は編集した部品だけに反映。実際の描画・クリック・部品出力と既存ライブラリを含む3件合格。
- [Draft #2432](https://github.com/07egta/NODES/pull/2432) `461a840a8a872ced661585933527430526a84af8`。正しく読み取れる複数出力ファイルを普通の「開く」で選んだときだけ、専用エディタの開き方を表示する。現行プロジェクト、Undo、ファイルはいずれも書き換えない。不明な形式・破損・将来版は通常のエラーのまま。実操作2件と判定1件合格。
- Linuxで両変更の同居状態を検証し、変更ファイルは別々のDraftに分けた。Windows実機・各Draft単独のホストCIは未検証。まだ未マージ。

### 2026-12-21 00:00 JST — 保存とエディタ操作を追加確認
- [#2433](https://github.com/07egta/NODES/pull/2433) と [#2432](https://github.com/07egta/NODES/pull/2432) を同時に反映した、前回と同じ検証済みLinuxビルドで対象を拡大。部品操作5件、通常の「開く」7件、日本語入力補助5件、保存・復元・履歴など31件の計48件に合格。前回の6件を含む。任意のベンチマーク1件は未実行。Windowsの実機検証はない。
- [#2433のCheck](https://github.com/07egta/NODES/actions/runs/50639979369) と [#2432のCheck](https://github.com/07egta/NODES/actions/runs/50639977559) は既存のClippyエラーで終了し、GitHub上の機能テストとWindowsは未実行。[マージキュー](https://github.com/07egta/NODES/actions/runs/50640576817) の対象25件で、マージ可能0件。

### 2026-12-21 00:10 JST — 円筒の2件を組み合わせて検証
- [#2430の面積精度](https://github.com/07egta/NODES/pull/2430) と [#2431の面積・曲面重心](https://github.com/07egta/NODES/pull/2431) を同じLinuxビルドに重ね、型付きAPI・カーネルの計23件に合格。
- 水平に切った円筒は原点付近と大きく移動した場合も解析面積との差が0.0000001 mm²未満。斜めに切った円筒は認定の対象外のまま、従来の面積計算を保持した。これはローカルでの組み合わせ検証で、Windowsや統合済みmainの結果ではない。

### 2026-12-21 00:30 JST — 全角番号で旧インスペクターを検索
- [Draft #2434](https://github.com/07egta/NODES/pull/2434) `8a46ab376f78da2da48e1f411392e4e5cab2c2e9`。旧インスペクターのノード番号に全角の＃・数字を使える。実際の貼り付けで対象の振り分けBと接続先だけを確認。誤った番号・範囲外の番号は従来どおり拒否し、自動計算も編集も行わない。Linuxの旧インスペクター25件合格。V3やWindows実機は未検証。
- 保存ダイアログで、日本語のファイル名が変換中のときに「保存」をクリックすると、未確定の文字を含むパスを選ぶことをLinuxで再現。テストはパス選択までで、ファイルは書いていない。修正を検証中。mainの必須CIは引き続き保留。

### 2026-12-21 00:40 JST — 未確定のファイル名を使わない保存とSTEP境界の検証
- [Draft #2435](https://github.com/07egta/NODES/pull/2435) `7e4f84f2121cb6b55a8a9d771b2caa24dd866a50`。日本語変換中の保存クリックではファイルパスを選ばず、フォーカスを外して変換が途切れた後は元の名前を使える。改めて確定すれば新しい名前を使う。Linuxのピッカー28件合格。実操作の新規テストはパス選択を検証し、ファイルは書いていない。
- STEPの検証用ファイルで、3Dの辺を変えずに各面上の境界を明示すると、OCCTでの境界のずれは約0.029 mmから6×10⁻¹¹ mm未満になった。原点付近と大きく移動した両方で面内外の誤判定が解消し、NODESの読み込みでも閉じた1ソリッド・6面・12辺と体積を維持。検証用データの結果で、製品のSTEP書き出しは未変更。
- [#2434のCheck](https://github.com/07egta/NODES/actions/runs/50644211572) は既存Clippyエラーで機能テスト・Windowsの前に停止。[通常のマージキュー](https://github.com/07egta/NODES/actions/runs/50644735965) はmainの必須チェック成功待ち。対象24件でマージ可能0件。

### 2026-12-21 01:40 JST — フォルダー移動と長すぎるノード番号の誤操作を防止
- [Draft #2435](https://github.com/07egta/NODES/pull/2435) `3da141fd647d4acbfff4f1f0f3d836c779b6f9fa` に「移動」の扱いを追加。実際に存在する未確定名のフォルダーにも、変換中のクリックでは移動しない。新しく確定した場所にだけ移動し、ファイル名の保存ガードも従来どおり。ピッカー29件合格。
- [Draft #2434](https://github.com/07egta/NODES/pull/2434) `be6690aa6f6db953445331d7869d29a83e8822e3` に、貼り付けで切り詰められた番号を誤って検索しない処理を追加。実際の貼り付けで末尾が欠け、見かけ上有効な番号になっても、選んでいたノードと配線表示、元のデータを保持する。全角入力も引き続き使える。旧インスペクター26件合格。
- 同じLinux試験ビルドで合計55件合格し、変更は既存の各Draftへ別のコミットで追加した。Windowsと各DraftのホストCIは未確認。既存のmain CIエラーにより未マージ。

### 2026-12-21 01:50 JST — STEP境界の実ファイル検証、Boolean入力検査の分離測定
- main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` は Check `50569778729` で既存の Clippy エラーが継続し、保護キュー `50652361383` も保留。マージ可能0件。前回の各Draftの改訂も、[#2434](https://github.com/07egta/NODES/pull/2434) Check `50651830723`、[#2435](https://github.com/07egta/NODES/pull/2435) Check `50651832087` ともに同じエラーで停止。Windowsジョブはスキップ。
- STEP: テスト専用の出力経路から、元の3Dエッジを保持しつつ両隣の面に対応したパラメータ曲線を含む実ファイルを2配置で生成。ネイティブ2件合格。両端面でOCCTの内外判定を修正し、対象曲線の最大観測ずれを約0.029 mmから遠方配置でも約4e-11 mmまで縮小。ネイティブ再読込ではどちらも閉じたソリッド1個・6面・12エッジ・警告なし。実験ELF SHA256 `3edb2f482150607d4a5a97d730af02ab914575710a14fb247db20786f74b1b55`。標準出力は旧ファイルとバイト一致、製品は未変更。同方向の境界を除外する負例を追加検証中。
- Boolean: 既知の閉状態を再利用する分離試験の入力検査で、6面は1.74→0.078 µs、384面は145→3.06 µs（各12組、Linux CPU固定、2つの現行対照より全組で速い）。正しさ1件と測定1件合格、中止・拒否・再試行の一致を確認。実験ELF SHA256 `34ae2c516916a56e867149d1151fec539fce179489d0baca707a8afdb5fabb56`。Boolean演算全体、製品、Windowsの速度ではない。次は実コマンドで体積・来歴・中止を維持できるか確認する。

### 2026-12-21 02:10 JST — 通常のSTEP書き出しAPIで境界処理を検証
- 通常のSTEP書き出しAPIを使い、試験モードでのみ、面の座標系が維持されている場合に境界のパラメータ曲線を添付。元の3D境界と隣接面は維持し、座標系を切り詰めた面では通常出力とバイト一致。不正な向きで共有される境界も個別に除外する。Linuxネイティブ4件合格。ELF SHA256 `a0d1f1b43e7559b4e7798740d03656d3a94e32902fee9d0f1a14539148705859`。Truckの内部診断用出力は日時欄のみ異なり、DATA部分と既存の4つの出力はバイト一致。
- 実際に生成した8ファイルはすべて閉じたソリッド1個・6面・12エッジ、警告なしで再読込。OCCTでは座標系を維持した2配置・上下両面の内外判定が修正され、サンプリング上の最大ずれは約0.029 mmから遠方でも約3.7e-11 mm以下。元の3D境界と再読込体積は保たれた。対象は検証形状と試験モードで、標準出力や製品コードに変更なし。Windows未確認。

### 2026-12-21 02:20 JST — 全角入力と配線表示の組み合わせ、Boolean演算の一致
- [#2404](https://github.com/07egta/NODES/pull/2404) の配線詳細ページと [#2434](https://github.com/07egta/NODES/pull/2434) の全角番号入力を、現行main上のローカル試験で組み合わせた。2ページ目の配線を選択したまま検索を一度消し、全角番号を実際に貼り付けて再検索しても、選択中の配線・ページ・文書を保持し、再計算は起動しない。関連31件合格（個別の3件を含む）。ELF SHA256 `84dd57723e6fdfeb2e861577f79c934f0b8ca81a7e3187026b08630daafdd1b4`。両PRはDraft。ホストCI・Windowsでの動作は未確認。
- Booleanの入力検査の試験版を、実際の演算経路と比較。重なる直方体の差・積・和は既存結果と一致（888、72、984 mm³）。形状・向き・面や辺の由来、差の中止後の入力保全と再実行を確認。Linux 2件合格。ELF SHA256 `623d3a5293c72daa28b683b87c17b320fd6c7a889bbb4de347168c0945f9d2f4`。この段階は正確さの検証のみ。演算全体の時間は別に測定する。製品の演算経路とmainを変更していない。

### 2026-12-21 02:30 JST — STEP境界を複数区間の曲線で検証
- STEP書き出しの試験モードで、対応する節点配置の4次多項式曲線について、2区間・4区間の新しい形状を通常書き出しAPIから再読込し、元の3Dエッジと制御点数を保ったまま閉じたソリッド（6面・12エッジ）になることを確認。不正な節点配置は拒否。Linux関連6件合格。ELF SHA256 `5dad15f43eab0b68c1333d4b22ced8a3532fa4165c931a72578b0e8a4a012a7a`。
- 既存の3区間の書き出し結果はバイト一致（Truck内部診断の日時欄のみ除く）。新しい区間数はネイティブ再読込で確認し、外部CADでの確認は別の試験として進める。標準出力・mainは未変更。現行mainの必須Checkは既存エラーのままで、統合可能なPRは0件。

### 2026-12-21 02:40 JST — Boolean演算全体では入力検査短縮の効果は未確認
- 検査の短縮候補を、既存コマンドと同じCutの経路全体で比較。6面の離れた・重なる直方体はCPU 8／0で別々に測定し、各12組。勝ち負けがCPUで逆転し、いずれも同じ現行実装同士を比べたばらつき以下。64シェル・384面の離れた形状も約17 msの演算で組ごとの中央値は1.008倍、対照のばらつきは約2.06倍。入力検査単体での短縮は、演算全体の高速化としては確認できなかった。
- 正しさの再検証1件、直方体の測定2件、複合形状の測定1件はいずれもLinuxで合格。測定ELF SHA256 `06db77935e6e18fdbbc78e842f748cd2e884739ce6627181041e6a55a4ddbe28`。高速化として採用せず、次は演算本体・結果の構築・表示用メッシュの時間を切り分ける。製品経路とmainは未変更。最新の保護キュー `50658013221` も現行mainの必須CI未成功で保留。

### 2026-12-21 02:50 JST — 部品の書き出しとSTEPの外部再読込を確認
- [#2433](https://github.com/07egta/NODES/pull/2433) と [#2435](https://github.com/07egta/NODES/pull/2435) の組み合わせで、実際の部品インスペクターから保存画面を開いた。日本語変換中の部品名・ファイル名は採用せず、確定後に指定名の `.morphpart` だけが生成され、部品ID・確定済み部品名・元プロジェクトのバイトを保持した。Linux 30件合格（実ファイル試験1件＋ピッカー29件）。ELF SHA256 `08c585af0b8dcd8396e363a5712dc440b0097c9c72a3f490576a03c0074cfc4f`。両PRは未統合。Windows実機は未確認。
- STEP試験版の2・4区間曲線を、原点付近と遠方に置いた実ファイル計8点で確認。ネイティブ2件合格、OCCTで各ファイルが有効な単一の閉じたソリッド。元の3D境界を保ったまま、上下両面の内外判定を正し、読み込み時の境界ずれは約0.03 mmから測定点で最大約7.43e-11 mmに縮小。ELF SHA256 `7546af89e7f06c9a10cd835633b54a99fceff67a0c3b10565a3c3c06314c847b`。対象形状と試験モードの結果であり、標準の書き出し経路にこの機能はまだ有効化していない。

### 2026-12-21 03:00 JST — Booleanで時間がかかる段階を特定
- Linuxの2つのCPUコアで、現行の差演算を段階別に測定。離れた形状では結果の構築（表示メッシュの生成・検証を含む）が約59〜72%、重なる直方体では幾何演算本体が約90〜91%。入力検査はどの測定でも2%未満。時間は計測用の試験経路内の割合であり、GUIやWindowsの実測値でも高速化結果でもない。
- 結果の一致1件と、別コアでの段階測定2件はすべて合格。測定ELF SHA256 `c0ce892902d6d849fb8d07d4d88e3cbe30705d734fec6831036b65aa5e7dd46d`。離れた形状ではメッシュ化・頂点の結合・閉じた形状の検査を分けて再測定する。製品経路・mainは変更せず、必須CIの保留は継続。

### 2026-12-21 03:10 JST — STEP試験版で同じ座標の端点を正しく判定
- 端点のSTEP内番号が別でも、実際の座標が一致する閉じた曲線は、今回の開いた曲線向け補正から除外した。修正前は同じ座標の曲線が補正対象になったことを専用テストで再現し、修正後は閉じた例だけを除外し、開いた比較例は従来どおり処理する。Linux関連4件合格。ELF SHA256 `e1134416d65f506f970b69f5a393f2d751dab02c3447b4d2589346673670037d`。
- 前回OCCTで読込確認済みの8ファイルは、この変更後もバイト一致。閉じた比較例は判定用に作ったデータで、ソリッドの読込検証と区別した。製品の標準書き出し・mainは未変更。

### 2026-12-21 03:20 JST — 表示の三角形化とフィレット検証を個別に計測
- Booleanで結果を構築する時間を細分化。離れた384面の形状で、表示用メッシュの三角形化は約83%（7.66〜8.27 ms）、頂点結合は約13〜14%。Linux 2コアで同傾向。正しさの再検証1件と計測2件合格、計測ELF SHA256 `ee0ef8bbda0af30c0aeac3c1b61ad99bd085b3d78de8e9706e7f6870c7ec140e`。元の形状および表示用の条件が同一と証明できる差演算に限り、既存メッシュ再利用を試験中。まだ高速化結果ではない。
- フィレットの既存127パターンは検査内容を変えず、Linuxで1件完走（181.30秒）。計測した内訳は形状妥当性の検査106.54秒、フィレット68.72秒、メッシュ表示5.94秒。実測した合計を元に4群へ配分すると、最も遅い群の推定時間は連続配分55.66秒から46.42秒になる。これは同じ測定を再配分した予測で、並列実行やGitHub CIが短縮した結果ではない。ELF SHA256 `3220956db3ed2abc4f665d72e83eb80c7df4f89d16b4c7cb9fdb7341571c1897`。必須CI・製品・mainは未変更。

### 2026-12-21 03:30 JST — 形状が変わらない差演算の表示メッシュ再利用を検証
- 差演算後のネイティブ形状が元と同じで、通常の表示条件も同一だと確認できる場合だけ、元の表示メッシュを再利用する試験を実施。離れた直方体（960 mm³）と離れた64シェルの形状（384 mm³）では再利用し、重なる直方体（888 mm³）では再生成した。既存演算と体積・表示メッシュ・面や辺の由来が一致し、中止と再試行も確認。関連Linux 2件合格。ELF SHA256 `b5eadbdc0f00be75d487d5563567e21c256dfba2036c5e80e87307d295b64e23`。
- 数値が近いだけの別形状、移動・面分割済みの形状、代替表示からの再利用は拒否する。演算時間は別途、2つの現行対照と比較して測る。製品の経路はまだ変更していない。現行mainの必須CIと保護キューの保留は継続。
- フィレットは同一の127条件と全検査を維持して、連続配分と計測に基づく配分を同じビルド・同じ並列設定で比較する試験を開始した。まだ速度差やGitHub CIの短縮を確認した段階ではない。

### 2026-12-21 03:40 JST — 形状が変わらない差演算の試験版で高速化を測定
- Linuxの2コアで各18組、現行処理2本と試験版1本を順序を替えながら比較。離れた直方体は約213〜220 µs→約65〜67 µs（組ごとの中央値で3.00〜3.45倍）、離れた384面の合成形状は約15.95〜16.84 ms→約6.52〜6.85 ms（2.37〜2.58倍）。両形状とも両コアで18組すべて現行対照2本より速い。差演算で元の形状と表示条件が同一と確認できた場合だけ再利用するため、重なる直方体は再利用されず、速度差は対照のばらつき内。
- 正しさの再確認1件と計測2件が合格。ELF SHA256 `3196f1664a608ea7f5c4d9d6bc31523baddac88c883009fffb9be28268671b2d`。各試行で表示メッシュと結果の履歴を比較。これは試験経路の測定で、通常の演算経路とExact Differenceノードで同じ条件が成り立つかを別の候補で検証する。製品のリリース・main・Windowsは未確認。
- フィレットの配分比較はビルドに成功したが、環境に `/usr/bin/time` がなく最初の計測前に停止。再ビルドせず、同じ検証済み実行ファイルから計時だけを変えて再開。ホスト必須CIと保護キューに変化なし。

### 2026-12-21 03:50 JST — フィレットの分割では再現性のある短縮を確認できず
- 同じ実行ファイル・同じ4コア範囲・テスト並列2・Rayon 2で、連続した4群と計測に基づく4群を順序を入れ替えて比較。連続配分は128.9秒と125.6秒、計測配分は134.8秒と114.2秒。すべて4件合格し、各回で127条件を重複なく確認した。試行ごとに優劣が逆転したため、この配分をCI短縮策としては採用しない。保護されたCI・mainに変更なし。
- Booleanの表示メッシュ再利用候補は、通常の差演算とExact Differenceノードの検証ビルド中。STEPでは、同じ2端点を結ぶ異なる2本の曲線を1つにまとめないことを確認する試験を追加した。どちらも追加結果・配布版への反映は未確認。

### 2026-12-21 04:00 JST — 通常の差演算にメッシュ再利用を組み込み、Draftを作成
- [Draft #2436](https://github.com/07egta/NODES/pull/2436) `2b16b0c13194150cf86c4d4df41f54bd35a8622f`。差演算の形状が確実に変わらず、元の通常表示をそのまま使える場合だけ、演算結果本体と履歴を保持して表示メッシュを共有する。重なる入力・分割などで表示が変わる入力・既存の代替表示は従来経路。
- PRと同じ差分のLinuxネイティブ5件が合格。通常の差演算、Exact Differenceノード、閉じたシェルの検証、中止・結果の破棄、移動時の代替表示の回帰。ELF SHA256 `9610d3d219148d06025fa7ab7ab844c41ca671a549bec39780c164f28cf3e970`。通常経路の速度は別に確認する。GitHub Check `50666885195` は実行中、Windows実機は未確認。mainは未変更で未マージ。

### 2026-12-21 04:10 JST — 同じ端点を持つ別のSTEP曲線を検証
- 試験版で、同じ2点を結ぶ別々の曲線を含むレンズ状のソリッドを出力。4本の境界それぞれに、実際に接する2面の曲線を紐づけ、個別の元の3D曲線を保持することを確認した。Linux関連3件合格。出力した4ファイルをOCCTで有効な閉じたソリッド（4面・6辺）として読み込め、内外判定と理論体積0.03125 mm³に一致。遠方配置で試験出力の体積差は約1.61e-13 mm³、サンプリングした境界の最大ずれは約7.50e-12 mm。元の書き出しでもこの形状は正常で、修正が必要だった形状との混同はしない。既存8ファイルはバイト一致。試験版のみ。
- [Draft #2436](https://github.com/07egta/NODES/pull/2436) のGitHub Check `50666885195` は、既存の `nodes_ai_files/mod.rs` の Clippy エラーで停止。ホスト上の機能テスト・Windowsはスキップ。ローカルLinux 5件合格とは別。最新保護キュー `50667584470` も必須CI未成功で保留、mainは変更していない。

### 2026-12-21 04:12 JST — Draftの通常の差演算でも高速化を確認
- [#2436](https://github.com/07egta/NODES/pull/2436) と同じ通常の製品コードに計時テストだけを加え、Linuxの2コアで再利用ありと現行相当の再利用なし対照2本を、各18組で比較。離れた384面の差演算で約15.25〜15.28 ms→約6.37〜6.40 ms（組ごとの中央値で約2.39〜2.42倍）。離れた直方体で約3.44〜3.64倍。双方とも両コアの全組で2対照より速い。重なりありは再利用せず、測定差は対照同士のばらつき内。表示メッシュと形状の履歴は比較ごとに一致。
- Linux機能5件と計測2件が合格。計測ELF SHA256 `ed2b4d8c97a4fde4160fe14bb62741e3184ecb2f2a66c22f0bd63bb06e74fce6`。Draftの説明だけを更新し、コミットは変更していない。Windows・ホストCI・mainの状態は直前の記録どおり。

### 2026-12-21 04:20 JST — プロジェクト切替時に旧Part書き出しを破棄
- [Part名 #2433](https://github.com/07egta/NODES/pull/2433) と [ファイル選択 #2435](https://github.com/07egta/NODES/pull/2435) のDraft差分を署名済み main `33bc2693` 上で組み合わせ、Partの「書き出す」を押したまま同名・同じ数値IDのPartを含む別作品をドロップし、同じ入力フレームでボタンを離す実経路を確認。旧ダイアログと書き出し対象が消え、旧保存先に書かず、両作品と既存ファイルはバイト一致。切替先から改めて書き出すと、新しい作品の内容だけが保存された。
- Linuxの実画面入力経路4件と、ファイル選択テスト29件が合格。ELF SHA256 `370e21c6c80429725dac8ca28e3617607bffe69a7ae7c8ce445cf5db1cb50f03`。確認したのは入力イベントの競合と保存結果で、旧ボタンのクリック成立・Windowsの実機IMEは未確認。両PRはDraftのまま。保護ブランチの既存Check失敗は変わらず、main未更新。

### 2026-12-21 04:30 JST — 差演算の編集後に旧プレビューが残らないことを確認
- [Draft #2436](https://github.com/07egta/NODES/pull/2436) の製品差分に検証テストだけを重ね、エディター本体のバックグラウンド評価で、工具が離れている間は元の表示メッシュを再利用（960 mm³）、工具を移動し重なった直後は新しい閉じた形状のメッシュへ更新（888 mm³）することを確認。表示入力・評価リビジョン・形状の由来を照合した。描画ピクセルやGPU出力、Windowsまでは未検証。
- この回帰を含むLinuxのエディター評価関連テスト10件合格。検証ELF SHA256 `ef1bfebeaf4215e3b9f3f379219a8c612908a933e98622ab44181b1e6fb47467`。テストはローカルの検証差分のみ。製品コミットとmainは変更なし。必須CIのClippy停止は継続。

### 2026-12-21 04:41 JST — 保存先を間違えてもクリックせずに打ち直せるよう修正
- [ファイル選択 Draft #2435](https://github.com/07egta/NODES/pull/2435) 上で日本語の存在しないフォルダーを入力し Enter を押すと、エラー後にアドレス欄のフォーカスが外れることを再現。修正版では失敗したキーボード移動でアドレス欄に戻り、そのまま別の日本語フォルダーへ打ち直せる。移動成功時にはアドレス欄に戻さず、元ファイルの内容は両方で変わらない。
- 修正前のLinuxで意図した失敗を1件確認、修正後は関連30件合格（回帰を含む）。検証ELF SHA256 `84933019b5a03f0405ba69cfefcefba20399c00c1eb82da3066c3dba584d00e4`。修正はローカルで、別ウィジェットが既にフォーカスを取ったときの追加保護を最終確認中。Windows未検証、製品PRとmainは更新なし。

### 2026-12-21 04:50 JST — 配置情報付きの差演算はプレビューを再生成
- [Draft #2436](https://github.com/07egta/NODES/pull/2436) の追加検証。同じ内部形状を共有し、配置情報だけ付けたモデルでも、通常の差演算はプレビューを再利用せず作り直す。再利用なしの対照とメッシュ・体積960 mm³・形状の履歴が一致。通常経路の既存テストと合わせLinux 2件合格。
- 検証ELF SHA256 `90d59854d95cf022244d3212fb79bf4b4e3b5c110e0856b2c1dac91e1ccb4017`。配置情報だけを変えた対照であり、移動後の描画やWindowsの検証ではない。製品コミット・mainは変更なし。

### 2026-12-21 05:00 JST — 異なるノットを含むSTEPと保存先フォーカスの回帰確認
- 実験中のSTEP書き出しで、同じ端点を持つ2種類の曲線が同居する閉じたソリッドを検証。対象外の3重ノット曲線2本を元のまま保持し、対象の4重ノット曲線2本だけに曲面上の境界線を追加した。標準モードは追加なし。Linux 4件合格。NODESとOpenCASCADE 7.8.1.1で4ファイルを正常に読み戻し、遠方配置での境界の最大サンプリングずれは約1.47e-11 mm。以前の12ファイルはバイト一致。試験機能のみ。検証ELF SHA256 `9cc87084612800ddecb6472a2aa5f2d7b1a879f98e21216576cffb5e115cccb9`。
- 保存先の入力し直しについて、別の操作が既にフォーカスを取った場合やウィンドウが非アクティブの場合には奪い返さない保護を追加。従来の日本語パス訂正の回帰と合わせ、[#2435](https://github.com/07egta/NODES/pull/2435) を重ねたLinux構成で31件合格。検証ELF SHA256 `eff1be80f8b11da520e74d506c272f71cfffcfb26d6d2be226bbcf317b8fd58d`。main単独・Windowsは未確認、製品コミットとmainは変更なし。

### 2026-12-21 05:10 JST — 保存先訂正の独立Draftと複数出力の保存・再読込
- [Draft #2437](https://github.com/07egta/NODES/pull/2437) を作成。main直上で、保存先を間違えたときだけアドレス欄へフォーカスを戻す1ファイルの修正。修正前にキーボードで訂正できないことを再現し、修正後は実際の日本語パス訂正とフォーカス保護を含むLinux 29件合格。PR head `f17c921b485bb002f9e5f6c7d3da66d36c423c06`、検証ELF SHA256 `1b8b5321394930a98b5db7558ba16c5af30a3805fc3ba2ab7b829ce26997ae80`。#2435のIME差分なし。Windowsと必須CIは未確定のため未統合。
- [複数出力 Draft #2428](https://github.com/07egta/NODES/pull/2428) にテストだけを重ね、実画面からDispatch A/Bを両方つなぎ、タグ付きコピーを保存して再度開いた。Reverse設定、枝ごとの値と順序、空の枝、別のPoint出力との区別を保持。情報が落ちる通常形式への変換は拒否し、元のファイルは変更しなかった。Linuxエディター関連39件合格、検証ELF SHA256 `d8d6f973ac399184679a2d24254b68e9a2fc94ee362846fa17da6ef4a63c81dd`。#2428の製品コミット・mainに変更なし。

### 2026-12-21 05:20 JST — 差演算のCPUビューポート再表示を検証
- [Draft #2436](https://github.com/07egta/NODES/pull/2436) にローカル検証だけを重ね、実際の表示経路を確認。工具が離れた位置で移動してもCPU側の表示モデルは再構築せず、形状に工具を重ねた時だけ1回作り直した。切り欠きの内壁の三角形も新しい表示データに存在し、その後同じ表示では再構築しなかった。Linux関連4件合格。検証ELF SHA256 `da043feddc476ca986fbbc846c856ae7af07b9dc86fb1e942f4f001cd738547b`。GPUの画素出力・Windows・配布版は未検証。
- [Draft #2437](https://github.com/07egta/NODES/pull/2437) の通常Check `50674165058` はLinux全ターゲットのコンパイル後、既存のClippyエラーで停止。機能テストとWindowsは未実行。保護キュー `50674710721` も保留。両製品コミットとmainに変更なし。

### 2026-12-21 05:30 JST — 通常CLIでSTEPを往復し、複数出力の再計算を確認
- 署名済み main `33bc2693` のLinux版通常CLIで、原点から離れた混合ノットのSTEPを取り込み、ネイティブB-repとして `.morph` に保存。元のSTEPがない別の作業場所で保存ファイルを開き、通常のSTEPへ再書き出しした。OpenCASCADE 7.8.1.1で出力は元と同じ1閉ソリッド・4面・6辺。曲面のU/Vが入れ替わった箇所はあるが、4本の曲線の各129点は比較精度内で一致し、体積・内外判定も一致。観測器の向き依存条件だけを補正し、元の書き出しファイルのまま再検査した。この1形状の検証であり、STEP全般やWindowsを保証しない。
- [Draft #2428](https://github.com/07egta/NODES/pull/2428) 上の検証で、Dispatchの保存済みコピーをReverseあり→なし→ありの順に開いた。同じ評価キャッシュを使ってもA/B両方と接続先が更新され、空の枝・無関係な配線・保存済みファイルは変わらなかった。Linuxエディター関連40件合格。検証ELF SHA256 `cd3cbd391b4c88d3603316c2ff308ce03ad87e8cc321146e7815323d3238b8c0`。製品コード・main変更なし。

- 同じ通常CLIと判定器で原点に置いた対照形状も往復。4曲線・516点は入力と出力で一致し、体積は0.03125 mm³、閉じたソリッドとして有効。遠方・原点それぞれの単一形状の結果。

### 2026-12-21 05:40 JST — インチ単位STEPの往復と大きなモデルの寸法更新
- OpenCASCADEで作成・独立検証したインチ単位の遠方配置STEPを、署名済み main の通常CLIでネイティブ `.morph` に取り込み。元のSTEPがない別の作業場所で開き、ミリ単位のSTEPを書き出した。OpenCASCADE 7.8.1.1で、同じ閉ソリッド（4面・6辺）、内外判定、体積約0.03125 mm³を確認。4曲線・516点の比較で、インチ入力とミリ出力の測定差は0 mm。この1形状についての検証で、WindowsやSTEP全般を保証するものではない。
- 画面の描画上限を超えた位置にある形状で、変更前の寸法が印刷情報に残る不具合を再現（10 mm→20 mm）。最初の修正では描画用形状を作り直さず寸法・体積だけ更新でき、Linuxビューポート183件合格・8件未実行。プリンターのベッド表示も追従するか、別の回帰テストで追加検証中。修正はローカル、main未変更。

### 2026-12-21 05:50 JST — IME確定時のEnter長押しで保存先が選ばれる問題を修正
- [Draft #2438](https://github.com/07egta/NODES/pull/2438) を作成。修正前は、日本語変換の確定に使ったEnterを押し続けると、キーのリピートがファイル名の選択として扱われた。修正後は長押しで選択せず、離して押し直すと期待する日本語名を選択できる。既存名の通常の上書き確認も維持。
- 署名済みmainを基にしたファイル選択1ファイルの修正。Linuxで修正前の不具合を再現し、修正後の関連27件合格。PR head `3aacab560d743f415a4824df1bfe7dce3cf9db6a`、検証ELF SHA256 `967e29f316a31ab4f2eeaa84fd8a744f9d3f52beddb7aaa8fbc608a364596a1b`。実機のWindows IME・書き出しは未検証。保護キュー `50677923673` は従来どおり保留、main未変更。

### 2026-12-21 06:00 JST — プリンターベッド表示と3MF変換を検証
- [Draft #2439](https://github.com/07egta/NODES/pull/2439) を作成。描画上限の外でモデルが変わったとき、印刷情報の寸法とプリンターベッドの位置・収まり判定を一緒に更新する。描画用形状は再構築せず、内容が同じ一覧は印刷情報の再計算も行わない。古いベッド描画を修正前に再現し、修正後のLinuxビューポート183件合格・8件未実行。Windows/GPU/実機プリンターは未検証。
- 通常のLinux CLIで、ネイティブB-repを直接3MFにすると安全に拒否されファイルが作られないことと、試験用のコピーで明示的に「B-rep → メッシュ」を通すと3MFを書き出し・再読込できることを確認。独立したZIP/XML検査ではミリ単位、閉じた1メッシュ、32頂点・60三角形。体積0.030761719 mm³は元の精密形状0.03125 mm³より約1.56%小さい。この形状の結果で、印刷適性は未検証。
- [複数出力 Draft #2428](https://github.com/07egta/NODES/pull/2428) のローカル検証で、Dispatch.Bを直方体の幅につなぎ、試験形式のコピーを保存・再読込。閉じた6面の直方体と300・100・60 mm³の体積、空の枝2本を確認。Linuxエディター41件合格。
- [Draft #2438](https://github.com/07egta/NODES/pull/2438) の通常Check `50678371389` は全ターゲットのコンパイル後、従来のClippyエラーで停止。保護キュー `50678883663` は保留で、mainの状態は変わっていない。

### 2026-12-21 06:10 JST — ファイル選択の3修正を組み合わせて検証
- [#2435](https://github.com/07egta/NODES/pull/2435)、[#2437](https://github.com/07egta/NODES/pull/2437)、[#2438](https://github.com/07egta/NODES/pull/2438) の正確な差分を一時構成で組み合わせ、IME変換中の保存・移動、入力ミス後のキーボード訂正とフォーカス、Enter長押しでの意図しない確定を検証。Linux 31件合格。検証ELF SHA256 `297f8c649c34eb2ae2955eec726de51054d28dbf66e8bb190d57183ca3e68b3d`。3本の製品コミット変更なし。実機Windows IMEとファイル書き込みはこの検証の対象外。
- [#2439](https://github.com/07egta/NODES/pull/2439) の通常Check `50679387279` はLinux全ターゲットのコンパイル後に既存のClippyエラーで停止。テストとWindowsは実行されていない。保護キュー `50679933354` も保留。main未変更。

### 2026-12-21 06:20 JST — 細かいメッシュの精度と三角形数を比較
- 同じ精密形状をメッシュ化する試験で、曲面と三角形の離れを抑える設定を0.005→0.0025 mmにすると、60→240三角形、体積差1.5625%→0.3906%。0.00125 mmでは追加の改善なし。0.000625 mmでは404三角形、体積差0.0977%。原点と遠方の両方で同じ傾向、8メッシュは閉じており元のB-repはバイト一致。試験形状1種類・メッシュ化だけの比較で、製品既定値や3MFへの新設定は変更していない。
- 狭い複数出力エディターではA/Bが下に隠れるため、初期画面の案内に「振り分け A/B」を追加するローカル案を検証。実画面で案内が見え、スクロールでBを選ぶと元の入力へ戻る動作も維持。Linux関連41件合格。[Draft #2428](https://github.com/07egta/NODES/pull/2428) のコミットは変更していない。

### 2026-12-21 06:30 JST — 小さなB-rep向け精細メッシュのノードを検証
- 「B-rep → メッシュ」の通常モードは従来の表示メッシュをそのまま使い、精細モードを選んだときだけ小形状を再メッシュ化するローカル試作。試験形状の原点・遠方配置で60→240三角形、体積差が減り、通常プレビューとネイティブ形状の保存バイトは不変。大きな形状と不正な設定は精細モードで拒否する。Linuxの関連6件合格。ELF SHA256 `a538a1aace1099b5d5ea1cada44a50af014e4abc5cfa41f6096bc40813427a8f`。
- 次に閉じた形状に限定し、保存・再読込と通常CLIの3MF書き出しまで検証している。製品既定値、main、既存のDraftには反映していない。Windows未検証。保護CIに変化なし。

### 2026-12-21 06:40 JST — 精細メッシュを保存・再読込して3MFで比較
- ローカル試作で通常・精細をそれぞれ保存し、別の作業場所で開いて3MFに書き出し、どちらも再読込できた。通常出力は以前の3MFとバイト一致。独立したXML検査では通常60枚・体積0.030761719 mm³、精細240枚・0.031127930 mm³、元の精密形状は0.03125 mm³。精細で体積差が約4分の1になった。両方とも閉じたメッシュだが、印刷適性や一般の形状で同じ改善は保証しない。
- 精細モードは小さな閉じたB-repに限定する最終案と、通常のまま保存した作品を旧版でも開けるかを検証中。製品既定値とmainに変更なし。保護CIに変化なし。

### 2026-12-21 06:50 JST — 精細メッシュを閉じた形状に限定し、旧版互換性を分離
- 閉じた小形状だけを対象にする精細メッシュ試作で、通常・精細とも保存、別の作業場所で再読込、3MF書き出しと再取込に成功。開いた面は通常モードのまま、精細モードでは対象外として拒否。関連Linux 6件合格。通常3MFは従来版の出力とバイト一致。
- 一方、試作は通常モードでも保存作品に `fine: 0` を残しており、旧版CLIがその作品を開けないことを再現。同じコピーから既定値の項目だけを外すと旧版で開けた。通常の値を保存しない修正を、新規作成・CLI・画面の入力欄の各経路で検証中。製品コード・mainに変更なし。

### 2026-12-21 07:00 JST
- 固定断面の選択変更で切断済み三角形バッファを再作成することを旧実装のネイティブテストで再現。`33bc2693` 上の候補（`viewport.rs` blob `efa2691a…`）はバッファ再利用、選択色更新と古い操作の取り消しを同時に確認。断面位置変更では再計算、断面無効化ではキャッシュ破棄。Linux ビューポート 183件合格・8件除外。#2439 と関数が重なるため、候補保留、速度・Windows未測定。
- 精細B-repメッシュの通常保存で `fine: 0` を出さない試作版を旧署名CLIで読み、独立した作業領域に3MFを書き出して再読込。通常3MFは従来出力と同じ SHA-256 `4fbcc54a40a5…`。この互換性確認は通常の一形状・CLIに限定。画面入力経路を追加した最終候補はビルド中。

### 2026-12-21 07:10 JST
- [Draft #2440](https://github.com/07egta/NODES/pull/2440)に、小さい閉じたB-repに限った精細メッシュと通常作品の互換性修正を反映。head `dd7da5c13ddb60a8f445da72bc766817640911d0` / tree `3e547cf4a8fbd559e71c499ffe8b6a7eeef0ab14`、基点 `33bc2693`。Linuxノード7件・デスクトップ一括切替1件が合格、実CLIで通常・精細の保存・再読込・3MF書き出し・再取込を確認。このレンズ1形状で60→240三角形、体積差1.5625%→0.390625%。旧署名CLIでも通常作品から同一3MFを再出力・再取込。精細作品の旧版読込・Windows実機・印刷は未検証。必須Check・レビュー前のため未統合。
- #2439の印刷寸法・ベッド表示と固定断面キャッシュの合成はソース上の競合なし。両回帰テストを同じビルドで検証する待ち行列に追加、合成コードは未公開。

### 2026-12-21 07:20 JST
- #2440 の合成 `17014afb…` の公式 Check 50686870294 はLinux全ターゲットのコンパイル後、現行mainと同一の既存Clippy `needless_bool` で停止。正式テストとWindowsは未実行。最新保護キュー50687380941も現行mainの成功Checkがなく保留。
- #2439と固定断面の選択キャッシュ修正を合成し、同一Linuxバイナリで両方の回帰テストを再実行。ビューポート全体184件合格、8件除外。合成blob `38e97fef0477…`。WindowsやGPUの結果は未検証、合成は未公開。
- 値ビューは実際に505件の6ページ目を表示するのに「最大500行」と案内する不整合を再現。件数やページ分けを変えず案内を修正し、Linux関連3件合格。修正案は検証済みの作業状態に保存。

### 2026-12-21 07:30 JST
- #2436（変化しない差分結果のプレビュー）と #2440（小さい閉じたB-repの精細メッシュ）の組み合わせを基点 `33bc2693` で検証。Linux関連10件（NURBS8、差分1、デスクトップ1）合格。実CLIでレンズに接しない直方体を差し引き、その出力をメッシュへ直結した同じグラフを保存・再読込し、通常/精細で3MFまで往復。差分ノードなしの対応する3MFと各バイト一致。通常60・精細240三角形。非接触の単一形状に限定、一般Boolean・Windows・速度は未検証。未統合、必須Checkは変化なし。

### 2026-12-21 07:40 JST
- #2440単体と #2436+ #2440の合成Linux CLIで、3×2.5×2 mm の直方体から重なった別の直方体を削り、別の作業領域で作品再読込→3MF出力・再取込まで確認。通常・精細とも閉じた単一成分、16頂点・42辺・28三角形、理論値どおり 13.875 mm³。非接触の対照は15 mm³。接触ケースの3MFは、同じモード同士で両バージョン間バイト一致。平面の試験で、精細の精度向上や高速化、Windowsは主張しない。必須CIは変わらず未統合。

### 2026-12-21 07:50 JST
- #2440単体/ #2436との合成CLIで円柱に同軸の貫通穴（外半径1.5、内半径0.5、高さ1.5 mm）を実際に開け、作成・別領域で再読込・3MF出力・再取込。通常780面・体積差0.13408%、精細1636面・0.09008%（理論値3π mm³）。向き付きの閉じた単一成分、穴に上面の面がないこと、両ビルド間で対応する3MFのバイト一致を確認。この1形状の測定で、Windows・印刷・一般精度は未検証。
- #2428系統のローカル候補を420×640で確認。実際のキー操作で出力AからTab1回でBへ、別の検索で接続先の幅入力を選択。フォーカス移動だけでは結線せず、新しいEnterでBだけにつながり、Undo1回で元の保存データとバイト一致。Linuxの型付きエディタ42件合格。候補は未公開。現行mainの必須CIは変わらず未統合。

### 2026-12-21 08:00 JST
- #2439（描画上限の外にある形状の印刷情報）と固定断面の選択キャッシュを、選択変更と非表示形状の変更を1回で渡す実ビューポート経路で検証。切断済み三角形は再生成せず選択色のみ更新し、全体体積1,096→20,096 mm³とA1 Miniのベッド表示は新しい値に更新。寸法が変わっただけのケースと選択だけのケースも独立に合格。Linuxビューポート185件合格、8件除外。Windows・GPUは未確認、合成候補は未公開。必須CIに変化なし。

### 2026-12-21 08:10 JST
- 値ビューで、表示中の同じ枝が実際に空になった後、新しい結果が入っても古い6ページ目から再表示することを再現。空が確定した枝だけページをリセットし、新しいデータの1ページ目を表示。計算待ちでは現在ページを保持。Linuxの関連3件合格。折りたたみ・非表示の枝、全枝消失、Windowsは対象外。修正候補は未公開。
- 穴が貫通しないケース（円柱の底0.0625 mm、理論体積193π/64 mm³）も #2440単体・#2436との合成CLIで別領域に再読込→3MF出力・再取込。向き付き閉殻、穴底と円柱底を別々に検出し、穴の中心寄りの点が穴底直下では内・直上では外と複数方向の交差で確認。通常776面で体積差0.1371%、精細1632面で0.0910%。対応する3MFは2ビルド間でバイト一致。1形状の検証で、印刷可否や他の形状への一般化は未確認。必須CIに変化なし。

### 2026-12-21 08:20 JST
- 断面で隠れた端点を通常の選択では拾わない一方、実際の計測クリックではその端点で60 mmが確定する不具合を、署名済みmainのLinuxネイティブテストで再現。表示する側に候補を限定する修正案を作成。断面位置・軸・残す側が変わったら同じカーソル位置でも候補を更新し、既存の表示グリッドは維持する方針。修正後のテストは進行中。必須CI・mainは変化なし。

### 2026-12-21 08:30 JST
- #2440の精細モードを寸法境界で検証。外形対角約4.989 mmの直方体は精細・通常とも成功、約5.022 mmは通常のみ成功。ノード生成・mm指定STEP経由とも一致し、精細拒否時に3MFは生成されない。対して外形対角約5.022 mmの円柱は両経路で精細が成功し、3MFから実測した外形も5 mmを超えた。B-rep頂点だけで算出するサイズは曲面の極値を含まない。この未解決事項を既存Draft #2440に追記。コード・mainは変更していない。
- 断面で隠れた端点を除く中間版は、実計測と同じカーソル位置での断面変更を確認し、Linuxビューポート184件とスナップ14件が合格。表示グリッドを維持する最終版は別途検証中。必須CIに変化なし。

### 2026-12-21 08:40 JST
- [Draft #2441](https://github.com/07egta/NODES/pull/2441)で、断面表示で隠れた端点に計測が吸着する問題を修正。見えている端点・表示グリッドを保ち、同じカーソル位置でも断面反転で候補が切り替わる。Linuxビューポート184件、スナップ14件が合格（別途ビューポート8件除外）。テスト済み版 `bdf1eba37c8f807e395eb3f434c73eca55522a5e` / tree `f5d07b401d4da4a1f9c237454f710bc4243a1757`。必須CI・Windows実機未確認、main未統合。
- #2440のサイズ制限は、頂点範囲だけではなく通常表示と精細出力のメッシュの対角を精細モードで確認する候補を準備。連続的な曲面外形の証明ではないとUI文言を調整。円柱の境界と通常の旧版互換を検証中、未公開。

### 2026-12-21 08:50 JST
- [Draft #2440](https://github.com/07egta/NODES/pull/2440)を通常のfast-forwardで更新。head `69055c14c3b0523f7b6fdf480d347d436fd21bc1` / tree `b5f9252312a3ce06cb0b22c5c49dbb0028acfce9`。精細モードで通常表示メッシュと精細出力の外形対角を検査。連続曲面の厳密な外形上限とは別。ノード生成/STEP-mm再読込 × 直方体/円柱で、5 mm未満は精細が成功、超過は精細が拒否・通常は成功。上書き指定下でも円柱の精細拒否時に既存3MFと入力データを保全。旧版CLIで通常3MFを同じバイト列として再出力・再取込。Linuxネイティブ8件・デスクトップ一括切替1件合格。新headの正式CI・Windowsは未確認。
- #2441の公式 Check 50696145322 はLinux全ターゲットコンパイル後、現行mainと同じ既存Clippyで停止し、Windows未実行。保護キュー50696775379も現行mainの必須Check未成功で保留。断面計測と#2439/選択キャッシュの合成をLinuxで検証中。mainは変更なし。

### 2026-12-21 09:00 JST
- #2440の新head Check 50697178452 は Linux 全ターゲットのコンパイル後、現行mainと同じ既存Clippyで停止。正式テストとWindowsは未実行。最新の保護キュー50697787867も必須Check未成功で保留。
- #2441の断面計測と#2439/断面キャッシュの合成が、同じLinuxビルドで実操作の回帰5件を含むビューポート全187件とスナップ14件に合格。ビューポート8件は除外。合成候補は未公開・未統合。
- 3MFのビルド項目にX反転・2倍と移動を与え、CLIで取込→保存→元3MFなしで別領域から再読込→再出力と再取込。240三角形すべての変換位置と面の向きが独立計算に一致。1つの閉じた形状を保ち、符号付きメッシュ体積も元のちょうど2倍（約0.06226 mm³）。この1形状のLinux検証で、他の形式や印刷を保証しない。

### 2026-12-21 09:10 JST
- #2441の遮蔽処理を独立したLinuxテストで確認。手前の三角形の一部が断面で消えているとき、カーソルの交点が隠れる場合に限り背後の点がスナップできる。保持側に交点が残る場合は遮蔽を維持。通常三角形・プレビュー三角形の両方で確認。遮蔽の判定だけを一時的に外すと対象テストが失敗し、本来のスナップ実装で全15件合格。追加試験は作業上の検証のみで公開headは変更なし。
- インチ指定3MFで部品の鏡映・移動と親のせん断・移動を組み合わせ、実CLIで保存し、元ファイルなしで再読込→mmの3MFへ書き出し・再取込。240三角形の頂点対応と向きが独立した変換計算と一致（最大差約8.2×10⁻¹⁵ mm、同一試験内）。閉じた1成分、体積約0.06226 mm³。一般の入れ子やプリンター互換を保証するものではない。必須CIに変化なし。

### 2026-12-21 09:20 JST
- #2441の計測で最初の点を選んだあと断面を反転すると、始点が隠れたまま、逆側での2回目のクリックで120 mmが確定することをLinuxで再現。未確定の点が断面で新たに隠れたときだけ最初から選び直せる候補を実装し、見えている点・表示グリッド・確定済み計測を保つ検証を開始。修正後の結果はまだ。
- これまでの3MF検証に加え、第三者3MFライブラリでも鏡映とインチ入れ子の入力、およびmmの再出力を警告なしで読み込めることを独立確認。再出力は向きが揃った閉じた1メッシュ。スライサーや印刷実機は未検証。必須CIの統合待ちは変わらない。

### 2026-12-21 09:30 JST
- 単位指定がmm・cm・インチのIGES直方体を実CLIで取込・保存し、元IGESなしの領域で開き直して再出力・再取込。双方のメッシュは12三角形で向き付き、体積はそれぞれ30／30,000／491,611.92 mm³。独立したOpenCASCADEのIGESリーダーでも出力した3ファイルすべてが有効な1ソリッド・6面で、寸法・位置・体積を確認。未対応面を含む入力は中途半端な作品を保存せず拒否。確認範囲は直方体と当該未対応面で、曲面IGES一般や印刷は検証外。
- 断面で隠れた始点の修正中間版は、反転後に見える点で計測をやり直せること、まだ見えている始点と確定済み計測が残ることを確認。Linuxビューポート186件（8件除外）とスナップ14件が合格。表示グリッドから選んだ始点を区別する最終版は検証中。mainの必須CIに変化なし。

### 2026-12-21 09:40 JST
- 既存 [Draft #2441](https://github.com/07egta/NODES/pull/2441)をfast-forward更新。head `0d280e164db7cda33640f200c959b636cc9abb91` / tree `cd94b8877b0f8e5764f5405584cb1bf6ed4c492a`。断面変更で既に選んだ形状上の点が新たに隠れた場合だけ、未確定の計測を最初の点からやり直せるようにした。見えている点・グリッドの点・確定した測定値を保持。Linuxビューポート187件（8件除外）＋スナップ14件に合格。Windows実機・新版必須CIは未確認、main未統合。
- STEPで既に保存済みの遠方配置の四次曲線レンズを、入力STEPのない作業領域で実CLIからIGESへ出力。OpenCASCADEで有効な1閉ソリッド・4面6エッジ、体積約0.03125 mm³、内外5点一致。端点を共有する4本の稜線をそれぞれ129点で比較し、この試験の最大座標差は9.1×10⁻¹² mm。単一の合成試験で、他の曲面一般やWindows上の相互運用は未検証。必須CIに変化なし。

### 2026-12-21 09:50 JST
- 遠方配置の四次曲線レンズIGESを実CLIで取り込み、作品を保存。元IGESのない領域で開き、IGESとSTEPに再出力。OpenCASCADEで両方とも有効な閉じた1ソリッド・4面6エッジ、体積約0.03125 mm³、内外5点、端点を共有する4曲線の各129点を確認。この試験での最大偏差は9.1×10⁻¹² mm。IGES・STEPはそれぞれ先に確認した参照ファイルとバイト一致。1形状の相互運用検証に限定。
- #2441最新Draftの公式Check 50702538147は全ターゲットコンパイル後、現行mainと同じ既存Clippyで停止。Windowsと正式テストは未実行。最新保護キュー50703164125も現行mainの成功Checkがなく保留。最新の断面計測修正を#2439・断面キャッシュ候補と組み合わせた検証を開始。mainは変更なし。

### 2026-12-21 10:00 JST
- 内部をくり抜いた直方体を実CLIのノードで作り、保存・再読込後にSTEP・IGESで出力。OpenCASCADEで両方とも外殻と内殻を持つ有効な1ソリッド・12面、体積936 mm³を確認。中心は空洞、壁は材料、モデル外の点は外という判定も一致。1つの平面形状に限定し、すべての中空形状やスライサーでの印刷を保証しない。
- #2441の始点リセットと#2439/断面キャッシュの合成コードで、表示・操作の重点8件を含むLinuxビューポート190件とスナップ14件が合格。ビューポート8件除外。新しい合成の公開やmain統合は行っていない。必須CIは変化なし。

### 2026-12-21 10:10 JST: 値ビューの再現と閉じた空洞の再取り込み
- main `33bc2693529427922b8a8e6c2f7b5c63cda9a530`。必須 Check 50569778729 の既存 Clippy エラーで、直近キュー 50703164125 は保留。対象17件中マージ可能0件。
- 同名の Series ノード A で「ページ６」を入力し、B に切り替えると B にまでページ6が引き継がれることを Linux の実画面経路で再現。文書・ノードごとにナビゲーションを分離し、診断の所有・取消ルールを維持。A はページ6を保持し、B は1ページ目から開く。Linux で値ウィンドウ4件と値ビュー26件が通過。パッチ `48a131b06b4d58962ff3933fdac3f09d4c31ecb1`、未公開。
- 10 mm の箱に 4 mm の閉じた空洞を作った形状を STEP と IGES から個別に再取り込み。どちらも保存し、入力ファイルのない別ワークスペースで再読込して両形式へ再出力。OCCT で4組すべて、1ソリッド・閉シェル2・12面・936 mm³、空洞を含む内外5点判定が一致。平面の箱型空洞だけの結果。
- 別件の複数出力 CLI では、未接続のベイク済み Dispatch を1個加えるだけで、再読込可能なプロジェクト内の生きた別 Dispatch の A/B まで評価できなくなることを確認。利用できない A/B と V だけを unavailable として報告し、無関係なライブ出力の評価を継続する候補を実装。入力なしの別パスから開き直して2回評価し、元データ不変も確認。Linux の CLI 契約テスト3件通過。Windows 実機・配布変更なし。

### 2026-12-21 10:20 JST: トーラス再出力のIGES不整合を独立再現
- main `33bc2693529427922b8a8e6c2f7b5c63cda9a530`、必須Check 50569778729、保留キュー50703164125。対象17件、マージ可能0件。
- 主半径20 mm、管半径4 mm のトーラス。NODESで作成した形状の初回 STEP・IGES は両方とも1ソリッド、閉シェル1、体積約6316.55 mm³で内外7点を通過。両形式を独立に再取り込みし、元データなしで保存・再読込して両形式に出力した結果、STEPは2経路とも合格、IGESは2経路とも体積ほぼ0で一部欠落。成功表示だけでは検出できない。検証した形状の再出力はSTEPを推奨。
- 再取り込み後の回転面で円の始点と終点が一致し、トーラスへの認識が外れていた。閉じた4四分円の重み・節点・全制御点を確認する限定候補 `42d1b19d5b976254d1016b3fd0b3ce15b1ae8ccb` を用意。公開・修正確認はまだ。円以外や軸と交差する形状は既存経路を維持する設計。
- 値ビューの同名・同じIDの別作品を実際の .morph から開き直し、旧作品で編集中のページ番号が新作品に移らず1ページ目を表示することを確認。Linux 4件＋26件が通過。複数出力CLIの旧失敗入力は修正候補で2回評価成功、利用不能なポートからの配線は依然拒否、0msの制限は時間切れ。Windows・公開配布なし。

### 2026-12-21 10:30 JST: 移動したトーラスでもIGES劣化を確認
- main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` の必須 Check 50569778729 とキュー50703164125に更新なし。通常PRのマージ可能数0件。回復用 #2231 は Linux 全ターゲットテスト終了時点で実行上限まで約19分38秒、後続のカーネルテストで使い切った。古い別ビルドの時間は現行成功の証拠にしない。
- 半径13/2.5 mmで中心を(4096, −2048, 1024) mmまで移動したトーラスを別途作成。初回 STEP・IGES は約1603.81 mm³。読み戻した後、STEP再出力は両経路とも検証通過、IGESは両経路とも体積ほぼ0。X軸へ向きを変えた別のSTEPでも、STEP再出力は通過したが、IGES再出力は体積が約1.08%増え、外形・面積もずれた。円の認識を直す候補でこの2条件も再検証する。
- 断面計測を実際のビューポートクリックで比較。同じ始点でも、グリッドは断面反転後に120 mmを計測し、形状端点は無効化して反転後の可視点2つから40 mmを計測した。Linux ビューポート188件通過・8件除外。テストのみの追加で、既存PRの実装・Windows配布は変更なし。

### 2026-12-21 10:40 JST: トーラスの再出力修正をDraftに公開
- [#2442](https://github.com/07egta/NODES/pull/2442)、head `32b22933a425d700bab31fa0b2cf5b365dd0d753`、tree `5462fc0ab0ccb226755d8a118de5ae6fc554755b`。閉じた4四分円の輪郭に限定し、解析的トーラスとして再出力。近いだけの閉ポリゴンや楕円は変換しない。main更新・リリースなし。
- CLI exact Linux SHA-256 `181ad917e8f44f58e4b3e9085f441f252843ec090b1d2f624fa9c57555881cf3`。原点/平行移動/軸回転の3形状、計10経路すべて OpenCASCADE で閉シェル、体積・面積・外形、7点の内外を確認。旧IGESでゼロ近く、または約1.08%過大だった体積は各形状の解析値に一致。Linuxカーネルテスト新規2件、既存6件合格。Windows・CI は未確認。
- 既存 main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` の Check 50569778729 不合格、直近キュー50703164125は保留。対象17件、マージ可0件。再実行や保護設定変更なし。
- 複数出力 CLI の利用不能な出力を A/B/V のみに明示する修正と、値ビューで別ノードへの切り替えをまたぐコピー操作のテストを各ローカルに準備。

### 2026-12-21 10:50 JST: トーラスと空洞を含む別ソリッドの混在往復
- Draft #2442 の exact head `32b22933a425d700bab31fa0b2cf5b365dd0d753`、統合候補 `fb88ba73e0fecff280a14293fe7e110393c5b623`。Check 50709279469 は Linux 全ターゲットのコンパイルまで通ったが、main と同じ `nodes_ai_files/mod.rs:78` の Clippy で不合格、Windows は未実行。保護キュー 50709993091 は main の合格がないため保留。通常PR 16件中マージ可能0件。
- #2442 の exact Linux CLI で、読み込んだトーラスと、その穴に収まる別ソリッド（閉じた空洞付きの箱）を同じプロジェクトから出力。STEP/IGES それぞれ取り込み、元の交換ファイルなしで .morph を開き、両形式へ再出力した4経路すべてで、OpenCASCADE が別々の2ソリッドを確認。体積は箱936 mm³・トーラス6316.5468167 mm³。箱の閉シェル2・12面と空洞、トーラスの閉シェル1と穴を個別に検証。元ファイルは不変。
- 複数出力 CLI の A/B/V だけを未提供として明示する最終候補 `6368248d1c78315f476de3b0e6ea14c5837b86d7` は Linux で契約テスト3件通過。本物の除算エラーだけをエラー一覧にし、別のライブ出力と未提供の行を維持。ローカルのみ。

### 2026-12-21 11:00 JST: NURBS半球のIGESで曲面欠落を再現
- main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` の Check 50569778729 と保留キュー50709993091に変化なし。#2442 はDraftで未マージ。
- 半球の解析面STEPとNURBS STEPの各実在フィクスチャを取り込み、元ファイルと分離して再書き出し。解析面のSTEP/IGESとNURBSのSTEPは独立判定合格。NURBSのIGESのみ曲面が底面へ潰れ体積ほぼ0、元の半球は約16,755.16 mm³。旧版とトーラス修正版でネイティブ保存・STEP・IGESのバイトが一致するため、今回のトーラス修正以前からの不具合。
- IGES Type 128 自体は有効。U方向の閉鎖フラグ1項目だけを変更した対照で、同じ曲面・曲線・ループのまま、閉じたソリッド、体積・面積・外形・内外9点が正常化。未指定の場合に限り、端がクランプされ、向かい合う全制御点・相対重みが一致する境界を閉鎖と判定する候補 `968b60bd4701f25de5c13bbc9099f0c11c38960c` を検証中。周期フラグは変更しない。本体の修正結果は未確認。
- 別の半径10 mm球を高さ3 mmで実際に切り、STEP/IGESの再取り込みから両形式へ戻す4経路では、平面位置、球面、体積約3008.60 mm³、6点の内外を保持。Linuxの実際の断面クリック検証では、押したあとに遮蔽を変えると古い点を測定に使わず、再表示後の再クリックで60 mmを確定した。

### 2026-12-21 11:10 JST: IGESの閉鎖判定を厳密化し、半トーラスで原因を再確認
- GitHub main `33bc2693529427922b8a8e6c2f7b5c63cda9a530`、必須Check 50569778729、保留キュー50709993091に変化なし。再実行・設定変更・統合なし。
- NURBSの半トーラスでも、IGESの既存出力は体積ほぼ0、125点判定の一致77点。比較用の同じIGESでU方向の閉鎖フラグ1文字だけを修正すると、約4934.80217 mm³、面積・外形と125点すべてが元に一致。これは診断用対照であり製品修正はまだ未確認。NURBS円柱では既存STEP/IGESとも全125点・体積・外形を保持。
- 修正候補V2 `9066fa7aeb288b4e40dd8aea14b59f86dc0cf57d` は端点の節点重複数を厳密に確認し、座標軸別の丸め誤差で境界を比較。広いX方向の寸法で微小なZ方向の開口を隠さず、明示的な開放・閉鎖を尊重し、周期フラグは変えない。円柱の元データで閉鎖状態の3値を直接検証するテストを準備。公開なし。
- Linuxの複数出力CLI契約4件通過。通常のノードを固定解除して別ファイルへ移行すると、固定中は拒否されていた同じ接続が有効になり、Dispatch Bと下流の値を保存・開き直し後に確認。CLI自体に固定解除コマンドは追加していない。

### 2026-12-21 11:20 JST: 半球の初期修正による再出力を確認
- 初期修正V1のLinuxカーネル7件が合格。解析面とNURBSの半球を取り込み、元のファイルと分けて開き直し、STEP/IGESへ出す4経路すべてで、OpenCASCADEが閉じたソリッド、体積・面積・外形・内外9点を正常と判定。初期版は境界条件の確認が足りないため公開しない。厳密化したV2の本体検証中。
- V2と同一の境界判定関数を独立したRust検証に抜き出し、既存NURBS円柱の制御点と重みを転置。Uが閉じVが開いた元データ、Uが開きVが閉じた転置データを区別し、転置境界に0.00000001 mmの隙間を入れた対照も閉じないことを確認。シリアライザ本体・配布版の合格ではない。
- 公開候補の複数出力CLIで、固定されたPointのX/Y/Zは3/7/11のまま、Yの下流は107になることを独立確認。同じポート番号でも固定Dispatch/Surface Domainの未保存出力だけを未提供とする。入力ファイルは不変。
- 計測でのポインター離しとその直後の移動が同一フレームに入った場合について、座標・修飾キー・複数の離しイベントを分けて検証するネイティブテストを準備中。まだ不具合の実行再現・修正の合格は未確認。mainの必須チェックと統合状態に変化なし。

### 2026-12-21 11:30 JST: NURBSの閉じた境界を保持するIGES修正をDraftに公開
- [#2443](https://github.com/07egta/NODES/pull/2443) head `f1774b1cf18db60ddf3c2c94d86eca965feb2225`、tree `87050d4f58ad3d0f37246197b105dabf29977b6f`。半球・半トーラスの曲面が欠ける旧来のIGES不具合を、未指定の閉鎖状態を証明可能な場合に限って補正。明示的な開放、厳密な節点多重度・座標別誤差・重み、周期性をそれぞれ維持。STEP標準出力の変更や既定許容差の緩和なし。
- exact Linux CLI SHA-256 `fbfc1e40f1bad5506af294a4f859a5474440b07cf140b2a901008ddda6e64e58`。解析面半球・NURBS半球・NURBS円柱・NURBS半トーラスの再出力8経路すべてで、OpenCASCADEが体積、面積、外形、閉じたソリッド、9点または125点の内外を確認。LinuxのRustテスト14件合格。半トーラスのIGESは旧出力と1文字差（U閉鎖フラグのみ）で、曲面・体積を復元。
- main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` の必須Check 50569778729 は未通過。保護キュー50709993091は保留。16件の通常PRのうちマージ可能0件。Windows配布・mainへは未反映で、既存版にはSTEP利用を推奨。
- CLIの木の要約を一巡で集計する候補をローカルに準備。出力値・順序を変えない回帰テストを付けた段階で、速度向上は未測定。計測の実入力REDは引き続き別の検証。

### 2026-12-21 11:40 JST: 円錐先端の交換検証とマージ条件の確認
- #2443 Draft head `f1774b1cf18db60ddf3c2c94d86eca965feb2225`、統合候補 `d830181309c94b775ab3009577437106df4f6b81`。Check 50714796907 はLinux全ターゲットのコンパイル後に、mainと同じClippy警告（nodes_ai_files/mod.rs:78）で停止。Windows未実行。最新キュー50715443748も保留、通常PR15件中マージ可0件。
- 先端を暗黙／明示の2通りで表す同じ円錐を取り込み、保存から元ファイルなしで再読込してSTEP・IGESへ出力。4経路すべてで閉じたソリッド、体積約3141.59265 mm³、面積約1307.61809 mm²、先端付近を含む内外7点をOpenCASCADEで確認。
- リリース直後のマウス移動で60 mmが30 mmになるネイティブ再現は確定。修正候補の中断状態を照合・復旧し、Linuxの実入力検証を再開した。修正の合格・公開はまだ。

### 2026-12-21 11:50 JST: 球面ポケットの交換で境界箱の差を分離
- main `33bc2693529427922b8a8e6c2f7b5c63cda9a530`、失敗中の必須Check 50569778729、保留キュー50715443748に変化なし。#2443未統合。
- 50×50×20 mmの直方体から半径15 mmの球で開いた半球状ポケットを切削。保存・再読込からのSTEP/IGES出力は、体積42,931.41653 mm³、面積9,706.85835 mm²、閉じた1ソリッド・7面と6点の内外をOpenCASCADEで確認。STEP再取り込みから両形式への再出力も合格。
- IGES再取り込み経路では体積・面積・面数・6点の判定は一致したが、外部ツールの解析境界箱だけがZ最大を約1.498 mmと見積もった。0.02 mm設定の独立した面分割では両経路ともZ最大はほぼ0 mm。解析境界箱の差と実際の形状差を混同せず、全経路の合格とは扱わない。
- 断面計測の実入力診断を走らせている。曖昧な離しイベントのあと、eguiがビューを再フィットし、テストが古い画面座標を再利用していた可能性を確認。アンカーとビューを分けて検証中。まだ公開なし。

### 2026-12-21 12:00 JST — ビューポート計測と CLI 要約

- #2441 Draft `d404dc936e7e508f5237e7c322f963a245d80682`（tree `3fff623c283cf91b19d1120c19f7ce6f329d68ec`）へ反映。60mmで離した同フレームにポインターを動かすと30mmになる回帰を修正。曖昧な解放では1点目を維持し、断面条件と通常選択を保つ。Linux viewport 191合格・0失敗・8除外、Windows未検証。
- CLI要約候補（未公開）: 同一JSONバイトを確認。単体計測2回で疎な木3.33–3.40倍、密な木6.70–7.23倍。起動・読み込み・評価は計測外。正規CLI機能テスト中。
- 現行main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` の必須Check `50569778729` は既存Clippyで失敗、保護キュー `50715443748` は保留。マージやリリースなし。

### 2026-12-21 12:10 JST — 部品配置、CLI 実行時間、反転断面

- 部品配置の失敗後に定義だけが残る問題を、実際のLinuxファイル選択と日本語 `.morphpart`、保存作品から再現。修正候補で関連39件合格・0件失敗。成功時の配置・再読込も確認。公開前に16,384ノード上限のケースを追加検証中。
- CLI要約候補は正規Linux 9件合格。実コマンド4条件×各12比較で出力同等、ファイルは不変。処理全体の高速化は確認できず（中央値42–166ms台、各条件の中央50%範囲は重なる）。単体の集計速度と区別し、候補は未公開のまま。
- IGES反転あり／なしの四分円柱を読み込み、保存・再読込後のSTEP/IGES計4経路をOpenCASCADEで検証。すべて閉じた5面の1ソリッド、体積392.6990817 mm³、内外6点と反転方向が期待どおり。対照用の検証であり新しい製品修正ではない。
- #2441 `d404dc93` の正規CI `50718236195` はLinux全ターゲットのコンパイル後、既存Clippyで失敗。Windowsは未実行。現行mainの保護キュー `50718805331` は同じ理由で保留。マージ・リリースなし。
- 12:17追記：16,384ノードの旧版で定義が残ることを再現し、同条件の修正版では作品を維持。ID上限も含むLinux 40件合格、0件失敗。空き1件を作った正常系は配置→保存→再読込で一致。[#2444](https://github.com/07egta/NODES/pull/2444) Draft `528796f7f86e95b3bb04553ff7056b8d25beb6f9`、tree `00aa0682f10e461c767506504e4f5bf0411d3e2b`。Windows未検証、未マージ。

### 2026-12-21 12:20 JST — サンプルの角丸めと取り込み検証

- 配布済みチュートリアルの40×30×20 mm・R3角丸めを、保存した作品からSTEP／IGESに出力し両形式を再読込。OpenCASCADEで直接2経路・再出力4経路すべて合格。各1閉ソリッド・26面（平面6、円筒12、球面8）、5点の内外と寸法が一致。体積の経路間最大差は約0.000096 mm³。特定の形状・検証用Linuxビルドでの結果で、製品の新規修正や他の形状の保証ではない。
- 方位キューブがクリック後の移動先を拾う疑いと、保存先選択中にSTLが背後の作品に追加される疑いを調査。ネイティブ入力を使う修正候補を別々に準備し、旧版と修正版のテストを順番に実行中。
- 現行main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` の保護キュー `50718805331` は必須Check `50569778729` で保留。マージ対象14件中、条件を満たすものは0件。
- 12:26追記：方位キューブの誤回転を旧版の実入力で再現。修正候補はLinuxビューポート184件合格・0件失敗・8件除外（候補のみ、未公開）。#2444 のCI `50720100535` は全ターゲットのコンパイルを通過後、既存Clippyで失敗。Windows未実行。

### 2026-12-21 12:30 JST — 保存時のドロップ防止と可変半径フィレット

- 「名前を付けて保存」の背後でSTLのインポートノードが増える不具合を旧版で再現し、修正を [#2445](https://github.com/07egta/NODES/pull/2445) Draft `685e9b22a9b989c8e89e62ad0236f3c8fca9f89e`（tree `d5287582a8258455a669fb1b4aed697ef25a79cf`）に反映。Linux38件合格。実ダイアログ中のドロップ、保存・再読込、通常ドロップとUndoを確認。Windows未検証。
- 10 mm角の直方体の一辺に可変半径0.5→1 mmのフィレットを付けた形状を、STEP／IGESへの直接2経路・再読込後4経路で検証。OpenCASCADEで全経路が閉じた7面の1ソリッド。体積998.74815595 mm³、内外7点が一致し、両端の太さも逆転していない。元ファイルは不変。
- 現行main `33bc2693529427922b8a8e6c2f7b5c63cda9a530` は必須CI未成功、保護キュー `50720956743` は保留。対象14件からマージ可能0。フォーカス取得前の矢印キーで視点が回る疑いを実入力のテストで検証中。
- 12:34追記：複数出力CLIの密な検証データ1件を、未公開のLinux計測ビルドで9回測定。JSON出力と入力ファイルは同等・不変。中央値は読込0.94 ms、JSON変換34.78 ms、読込時の構造変換44.10 ms、要求出力の構造変換40.25 ms、評価17.16 ms。親段階と内訳は合算しない。次は固定値の大きさ計算とデコードを個別に計り、検証を省略せずに効果を判断する。高速化の製品反映なし。

### 2026-12-21 12:40 JST — 視点操作・原点から遠い微小な角丸め

- フォーカス前に押した矢印で視点が15°回る不具合を、実際のLinux入力列で再現。フォーカスを得た次のフレームから矢印を受ける候補で、既存の長押しを含めビューポート183件合格・0件失敗・8件除外。未公開。
- 現行mainの書き出しで、1mmの角丸め形状を遠くへ移動すると、STEP・IGESで実在する小さい端の曲線を落とすことを確認。原点側と10mmの遠方対照は維持。既存の #2289 の曲線保持処理が同一症状を直すか、専用のSTEP／IGES試験で検証中。新しい重複PRは作らない。
- #2445 のCI `50721682625` はLinux全ターゲットのコンパイル後、既存Clippyで失敗。Windowsは未実行。保護キュー `50722327969` の対象30件中マージ可能0件。マージ・配布なし。

### 2026-12-21 12:50 JST — 遠方の微小角丸めを保持する既存案の検証

- 既存 [#2289](https://github.com/07egta/NODES/pull/2289) `c06f7ba0a81e0884782c1cdab8896e8ad8d42ed1` の製品処理を現行mainへ局所適用し、旧版で15→14本に減った輪郭が、修正候補では15本残ることを確認。公開PRの製品部分と候補の製品部分は同一。STEP 7件・IGES 5件のLinux試験で合格。
- 1mm形状の原点・遠方と10mm形状の遠方を各STEP／IGESで出力し、別のCADカーネルで6経路の体積・端の曲線を検証。1mm遠方で両端の半径と接続を保持し、両形式とも約0.998748156 mm³。未マージで配布版には未反映。新規の重複PRは作成していない。
- JSONバイト数の計測だけを変える実験は、UTF-8や容量境界・実データで従来と同じ結果だったが、13組中速かったのは2組。CLI高速化としては採用せず、固定値の検証とデコードの内訳を計測中。
- main必須CIは既存Clippyで失敗のまま。保護キュー `50722327969` の候補30件からマージ可能0件。Windows未検証。
- 12:57追記：書き出しを直した正しい15辺のSTEP・IGESを現行mainで取り込み、保存した作品を再読込すると、遠方1mmの入力だけ内部のSTEPが14辺になった。両形式とも原点の対照は15辺のまま。書き出し側だけでなく作品に取り込む経路でも同じ処理を通る。既存修正案の製品コードでアプリ全体を組み直す検証を準備済みだが、その読み込み結果はまだ未確認。

### 2026-12-21 13:00 JST — CLIの固定値検証を計測

- Linuxの密な複数出力プロジェクトで、入力ファイルとJSON出力が同じことを確認した計測を9回実施。1回のCLI実行につき検証用デコード15回（合計の中央値51.19 ms）、サイズ計算15回（34.98 ms）、実評価用デコード3回（10.59 ms、ワーカーの処理時間）。同じ値が何度も検証されることを測定できた。製品側には未変更。
- 元の検証、容量上限、キャンセルや評価時の読み込みを守ったまま、同じ不変データの検証結果だけを同一コマンド内で再利用できるか、次の隔離実験に進む。書き出し修正案 #2289 の正確な製品コードで、取り込み・保存・再読込・再書き出しを通す検証も開始待ち。mainの保護キューは停止のまま。
- 13:06追記：ノードG-code書き出しを取り消した後、花瓶モードで前のノードの出力が保存されることを実ダイアログで再現。[#2446](https://github.com/07egta/NODES/pull/2446) Draft `990630dd863ec468f5bf2c017792491b16d6d284`（tree `de200aefca268a26646beecab1b33a1a5e56550b`）で修正。修正版の保存内容は独立した花瓶モードの出力とバイト単位で一致。Linux32件合格、Windows・実機未検証。

### 2026-12-21 13:10 JST — 微小な角丸めの保存・再読込・再出力

- 既存 [#2289](https://github.com/07egta/NODES/pull/2289) `c06f7ba0a81e0884782c1cdab8896e8ad8d42ed1` の `step_out.rs`（Git blob `ef4a5008f690ae335f174c7a69cbc9be3ff1f655`）を現行main `33bc2693` にそのまま載せたローカルLinux CLIで検証。遠方と原点の1mm形状を各STEP・IGESから取り込み、保存した4作品を元ファイルなしで再読込。各作品から両形式に再出力した8経路が合格。保存時の埋め込みSTEPも別途確認した。
- 遠方の両端の角丸めの接続と体積（約0.998748156 mm³）を、独立したOpenCASCADE判定で確認。保存済み作品・入力ファイルの内容は読み込み・再出力で変えていない。未マージ、配布版には未反映。
- 保護キュー `50725671659` では候補30件からマージ可能0。mainの必須CIは既存Clippyで失敗したまま。#2446 のCIはUbuntu依存取得が403で失敗し、製品のビルドとWindowsには未到達。

### 2026-12-21 13:20 JST — 浅い球面の小さなリムを検証

- 半径20 mm、高さ0.05 mmと0.00005 mmの閉じた球面キャップを、原点と遠方で試験。既存 #2289 のカーネルに基づくローカルCLIでSTEPを取り込み、作品の保存・再読込後にSTEP／IGESへ出す8経路が合格。全経路でソリッドが閉じ、リム長と軸外5点の内外判定を確認した。
- 遠方のIGESから再度STEP／IGESへ戻す4経路では3件合格。高さ0.05 mmのSTEP戻り1件は体積積分が相対2.94 ppmずれ、1 ppm基準を超えた。別途、球半径・面の高さから求めた体積は理論値と約4.0×10⁻¹¹ mm³差、共有リムの半径残差は約2.4×10⁻⁹ mm。元の積分判定は失敗のままとし、形状が欠けたとは判断していない。
- 同一CLI内で固定値の検証を再利用する計測候補は、専用単体テストを含む関連18件が合格。実ファイルの出力・処理回数・タイムアウト比較は実行準備中。未公開、製品への最適化反映なし。現行mainの必須CIは停止のまま。

- 13:25追記：同一コマンド内で、同じ固定値を再検証しない計測試作が通過。Linuxの密なファイルは中央値169.41→91.04 ms、疎な別ファイルは74.08→38.50 ms（各9組）。どちらも検証デコード15→3回、実評価のデコードは3回のまま。出力とタイムアウトは同等。壊れた固定値、1MB・合計上限超過、重複キーを含む6対照も一致した。対象は複数出力CLIの2ファイルのみ。未公開で、国内利用環境やアプリ全体の速度は未検証。製品版では一回の実行に限定した明示的な検証状態として設計し、メモリ上限とキャンセルを別途確認する。
- 13:28追記：固定B-repを含む別の検証ファイルでも、同じ計測試作の中央値933.55→319.79 ms（9組）、出力とゼロ予算のエラーは一致。別の5組で最大RSSの中央値は27,256→26,688 KiB。この3件の幾何ペイロードの例ではメモリ増は観測されなかったが、最大サイズや複雑な形状での上限は未検証。計測結果は以前と同じローカル試作のもので、明示的な実行単位を使う製品向け候補は別途未コンパイル。

### 2026-12-21 13:30 JST — 球面キャップのリムを区間ごとに検証

- 既存 #2289 相当のLinux CLI（SHA-256 `49d2ffe77d13dc7ee9492b4f2f3b646a8a114947337a8694a4b78a3248e6c703`）と独立OpenCASCADEで、参照4点・STEP／IGES出力16点を再検証。共有円周の各エッジを129点ずつ読み、区間の和集合が1周分で、欠落や重複がないことを20点すべてで確認した。半径誤差の最大は約2.51×10⁻⁹ mm。円周長の合計だけでは見逃す半周の二重化も、負の対照で検出した。
- 遠方のIGES→STEPで旧体積積分が1 ppm基準を超えたケースも、上記のリム判定には合格。体積積分の失敗は取り消さず、元の結果と別に記録する。検証器 `f3c0f07feb7557c014b1fc0767d8dd376b24b0c6`、結果 SHA-256 `ec6f3a7f19351fe9fe61dc22a132851e5d707a7e0a533e04563c912f5a65893e`。任意曲線の全区間保証やWindows検証ではない。

### 2026-12-21 13:33 JST — 方位キューブに触れただけで計測が消える不具合

- #2441 前提のローカル合成で、計測中に方位キューブの上へカーソルを移すだけで始点が消えることをLinux版ビューポートのテストで再現。修正後はカーソル移動だけなら始点を維持し、キューブを実際に押した場合は従来どおり計測を終了し、離すと押した向きに回転する。
- 正確な候補差分 `4f64438e9faeebf835ff196fa419943fbb67eb0a`、テスト実行ファイル SHA-256 `700c0ec32d5e268f2569d9efb23ec3a2ae58baf7ce730796e30a68a8df33db1d`。ビューポート197件合格／失敗0／除外8。ローカル検証のみで、この修正は #2441 には未反映。mainの必須CIとWindows実機検証は未通過。

### 2026-12-21 13:40 JST — 作品名に未確定の日本語が入る不具合

- 作品プロパティで、日本語入力の変換中に「適用」を押すと未確定の候補が作品名に入り、変換を取り消すEscで画面まで閉じることを旧版のLinux eguiテストで再現。修正候補は変換中の適用を無効にし、確定した文字も別途「適用」を押すまで下書きに留める。
- Linuxの作品プロパティ6件とIME入力5件が合格（失敗0）。画面上の入力・適用・Undo／Redo・保存と再読込を確認した。実行ファイル SHA-256 `f289c00196f302b3583020fb6ce460ae5d798c9b54bc88d6c49520b1fbc6613f`。ローカル候補で、Windows実機やmainは未検証。
- 同じ画面を扱う既存 #2311 の回帰テスト2件を維持する合成候補を準備した。重複PRは作らず、既存テストと合わせた検証を先に行う。main必須CIの既存Clippyエラーで統合は保留。

### 2026-12-21 13:50 JST — 固定値を含む実際の複数出力CLIを計測

- 試作専用フラグなしの候補CLIで、同じ固定値の検証結果を一回の実行内で再利用した。固定値9件、複数出力10件、CLI契約2件が合格（失敗0）。Linuxで基準と候補を11組比較し、密な例217.56→127.12 ms、疎な例95.33→49.23 ms、小さなB-rep例54.40→22.48 ms。出力（計測値を除く）、入力ファイル、ゼロ時間や壊れた入力を含む5種類の失敗時の挙動は一致。固定値なしの12枝と型エラーを含む部分出力も別途一致した。
- 軽量な起動役で別の5組を計測。固定B-repを3件含む例は1249.81→401.31 ms。RSS中央値はこの例で25,272→26,836 KiB、他でも約1.8–2.2 MiB増。固定値なしは約6.1→7.3 msで差が小さく、速度改善とは扱っていない。大規模入力でのメモリ上限、Windows、GUIは未検証。
- 候補CLI SHA-256 `a43b9cd8f179916a702b8cb72df2ce27bdae046734480b4fecee57d7b76c3f36`／比較結果 `b90233ca39d198a30f9457f21699eada336c7926cdc76584ba4e971761a7eaf1`／軽量起動の再計測 `8d48f262d003d49f6ed637f9ef27b1994349f42a3262d0d0b118a8ba7f3da4bc`。ローカル検証のみ。mainの必須CIは既存エラーで停止中。
- 別件：#2289 相当で、鏡映したテーパー形状をSTEPから読み込み、作品を再読込してSTEPへ出力した。外接箱は同一で体積差は約1.35×10⁻⁹ mm³だが、両端のトリム長と指定点の内外は反転した。方向の取り違えを検出する対照として保存した。結果 SHA-256 `c7e77ab041c9d96ae27b61da9b0645e95e7f956f434d35dd79a582609c422556`。

### 2026-12-21 14:00 JST — 方位キューブの計測修正を既存PRへ反映

- 方位キューブへのホバーでは作業中の計測を保持し、実際の押下では従来どおり終了する修正を、既存Draft [#2441](https://github.com/07egta/NODES/pull/2441) に追記。追加コミット `12733ba2086dd91e938efefad0e0fbce17707df7` は `src/viewport.rs` のみ。カメラやキーボードの別変更は含めていない。Linuxはビューポート193件合格・失敗0・除外8。4件の重点テストも合格し、193件に含まれる。実行ファイル SHA-256 `c14449638c8d5c08c13e7a96460b31764bce32902f9c684450b8d78441a8f698`。Windows実機・必須CIは未通過、mainは未マージ。
- 作品名の日本語入力は既存 #2311 の旧テスト2件を含むローカル合成で13件合格。Shift／Alt付きEscの既存挙動を守る追加候補は検証中で、同PRはまだ更新していない。
- 鏡映テーパーのSTEP対照をFreeCAD 1.0のPart読み込みでも確認。両方とも閉じたソリッドで、端のトリムと指定点の内外が反転した。別アプリで読めることを確認したが、同系統のOCCTを使うので別カーネルの検証ではない。

### 2026-12-21 14:10 JST — 作品名の日本語入力修正を既存PRへ反映

- 既存Draft [#2311](https://github.com/07egta/NODES/pull/2311) に修正コミット `86aa433269edc22414e73a00bbb6955e4edd685c` を反映。変換中の文字は作品名に適用せず、変換取り消しでは画面を閉じない。Shift／Alt付きEscでは閉じず、通常のEscで閉じる既存の挙動も維持した。関連2ファイルのみ変更。
- Linuxでは作品プロパティ9件・IMEヘルパー5件が合格。保存・再読込、Undo／Redo、既存PRのテスト2件を含む。実行ファイル SHA-256 `45877a6c29ac2e20739d464506a6b86f3329483176a73a1870fd1f4aac57e7e3`。Windows実機と必須CIは未確認、mainは未統合。
- #2441 の実際のホストCI `50732155677` は全ターゲットのコンパイルまで通った後、既存のClippy警告で停止。Windowsは未実行。保護キュー `50732772849` でもmainの必須チェックが通っていないため統合は0件。
- 形状検証では鏡映した2形状をIGESから取り込み、作品の保存・再読込を挟んでIGESとSTEPへ再度書き出した。外接箱が同じまま端のトリム長と指定点の内外が反転することを6ファイルで確認。結果 SHA-256 `702589f6c152b152e35a80b9528478ce972f78399b5f80944c1f1931f7b28342`。OCCT・この2形状のみの結果。

### 2026-12-21 14:20 JST — 固定済み曲面のV範囲に関する案内を修正

- 曲面のU範囲だけを固定した場合、V範囲は既存の評価器では取得できない。CLIの能力一覧がこの制約を案内するよう、V欄の真偽値1個だけを変更。U範囲と固定済み点のX座標は引き続き取得でき、既存のV評価エラーとファイル形式は変わらない。
- Linuxで能力一覧と曲面範囲のテスト各5件が合格。Pythonの独立したスキーマ・CLI検証も通過。旧CLIと候補CLIで実際の固定済みファイルを再評価し、エラー出力がバイト単位で一致し、入力も不変であることを確認。候補CLI SHA-256 `213dd8fba22820b15d45b19fef0863f53e5e17c3f466651cbd02ad01c8e80f4d`。ローカル検証のみ。
- 周期シームにまたがる開いた曲面のSTEP対照は、元の向き指定2種をそれぞれ取り込み、保存した作品を再読込してSTEPへ再出力。どちらも面1枚・閉じていないシェル1個・ソリッド0、面積約42 mm²。シームの両側が面内で、範囲外の点は面から約24 mm離れる。IGESの開いた面は仕様どおり拒否し、出力ファイルなし。OpenCASCADEの検証結果 SHA-256 `3114ae075bc4709529b611101651a28860e8bf8e802facfe14af4a14efd170a8`。
- #2311のホストCI `50733260426` は全ターゲットのコンパイル後、既存のClippy警告で停止。Windowsは未実行。mainの保護キュー `50734275500` に統合できる候補はなかった。

### 2026-12-21 14:30 JST — 狭いビューポートで断面の警告と印刷情報を分離

- 高さ88ポイントの画面で、断面が簡略表示になったとき、造形台の警告と簡略表示の警告の文字枠が接することを旧版のLinux描画テストで確認。修正候補では画面に出る警告の文字サイズを使って余白を確保する。造形台の適合、寸法、体積、重さは断面ではなく、元の形状から表示する。
- 高さ88〜132ポイントの描画を含むビューポート194件が合格、失敗0・除外8。実行ファイル SHA-256 `584848616615eaff0b88697a88d14a382fa7ce98cda5975c3f89b8e9f83ba230`。#2441 の変更を下敷きにしたローカル検証のみで、この表示修正はまだPRには入っていない。Windows実機・mainは未確認。

### 2026-12-21 14:40 JST — 離れた2つのソリッドを貫く穴の交換検証

- 2つの離れた直方体を1つの複合形状にし、同じ円柱で両方に穴を開けた。作品を保存・再読込後にSTEPとIGESへ出力し、別々に取り込み直して保存、再読込、両形式へ再出力した。
- 初回の2出力と再出力4経路すべてで、別々の閉じたソリッドが2個。両方の穴と中央の空間が残り、各ソリッドの体積は約874.33629 mm³。初回CLIの `body_count: 1` は複合形状1件を数えており、出力したソリッド数を意味しない。再取り込み後は2件のネイティブB-repを確認した。結果例 SHA-256 `5df7951be68ac17916a12df04bdb65bbbad1d280180daf0f10cfc45c18fe3a15`。Linux／OCCT上のこの形状のみ、製品コードの変更なし。
- 固定した曲面のV出力は、旧版が配線操作の開始を受け入れ、実際には評価できないことをLinuxテストで確認。修正版と、CADオブジェクト一覧のキーボード移動は検証中。mainの必須CIは依然として未合格。

### 2026-12-21 14:50 JST — 使えないV出力から配線を開始しない

- 固定済みのU範囲からVを復元できないとき、試験的な配線APIで接続の完了まで待たず、開始時に従来と同じ理由を返す。対象外の固定点のX座標・U範囲は配線可能で、拒否した操作では保存内容やUndo履歴を変えない。関連Linuxテストは8件合格、失敗0。実行ファイル SHA-256 `224903743fcc40a9deda8972cc2eb4d4d2b37381bb2d81f66a4d56a7e523accb`。ローカル確認のみ、通常のGUIでV端子の配線を新設したわけではない。
- 別の境界検証では、2つの直方体が0.05 mm離れている、面で接する、0.05 mm重なる3ケースを作成。保存・再読込後のSTEP／IGESで、和はそれぞれ2個／1個／1個、積は離隔と接触では空、重なりでは5 mm³。8出力と2件の空結果をOpenCASCADEとCLIで確認した。この寸法の対照のみ。結果 SHA-256 `56ebbe8dd9fe4dd64faf1d35ecc55f0dd70f8c2023d9928164547edc0f3ba172`。

### 2026-12-21 15:00 JST — 球が接するだけの場合と浅く食い込む場合の切削対照

- 球が直方体から離れている場合、接するだけの場合、0.1 mm食い込む場合を比較。保存・再読込後のSTEP／IGESで、離隔・接触は元の体積1,000 mm³、食い込みでは球面のくぼみと円形の縁を確認。外接箱は同じまま、くぼみ内の指定点だけが形状の外になった。
- 食い込みの厳しい体積・表面積積分基準（絶対差2×10⁻⁶）はIGESで合格、STEPでは未達。STEPの体積差は約6.53×10⁻⁶ mm³、面積差は約5.03×10⁻⁶ mm²。球の支持面上の指定5点と円周長は一致しており、差が形状の欠落によるとは確認できていない。基準は緩めず、数値積分とは別に幾何と位相を判定した。結果 SHA-256 `075d7e2ba3f73b5c978f9f1745700e805f178a9c1312b12f139527e1c0195e67`。今回の1形状をLinux／OpenCASCADEで検証した結果。
- CADオブジェクト一覧のキー操作は、旧版テストがクリック後のフォーカス確認で止まったため、不具合の再現としては未成立。実際のTabで行にフォーカスを移すテストに直し、再検証を開始。他のUI変更はまだ製品へ反映していない。

### 2026-12-21 15:10 JST — CADオブジェクト一覧のキーボード移動をDraftへ反映

- [Draft #2447](https://github.com/07egta/NODES/pull/2447)（`d274ca966ca6e915c90ebff54c27f843934e36f3`）を作成。Tabで実際の一覧行にフォーカスした後、旧版ではEndで画面外の最終行に届かなかった。修正版をLinuxで検証し、Endで36行目、上矢印で35行目、Homeで先頭に戻れることと、保存内容が変わらないことを確認した。5件合格。Windows実機と長押し、必須CIは未検証。
- 狭いビューポートの警告と印刷情報の間隔は #2441 なしのmain基点でも検証した。ビューポート183件合格、失敗0・除外8。表示変更のコードはまだローカルのみ。
- 球面切削のSTEP対照では、球の中心・半径・3Dの縁を変えず、球面のパラメータ軸だけを切断面の法線方向へ向けた別ファイルを検証。±Xの2種類で厳格な体積・面積基準に収まり、元のZ軸対照は基準外のまま。これは読取時のトリム計算の影響を示す、この1形状の比較。製品の軸配置や許容差は変更していない。
- エージェントの `agent_port_output` はPlane／Path／Nullを正常に返す一方、公開スキーマがそれらを拒むことを実際のstdioで再現した。返すデータや評価条件は変えず、公開スキーマだけを整合させる候補を検証中。

### 2026-12-21 15:20 JST — 固定出力の制約を一覧・評価・配線で共有

- 同じ制約判定をCLIの能力一覧、評価の準備、配線の開始で使う候補をLinuxで検証。カタログ5件、曲面5件、配線・保存の統合3件、セッション5件が合格。実CLIで、能力一覧と固定Vを使った際のエラー出力が別々に検証済みの候補とバイト単位で一致した。CLI SHA-256 `dfc5a6d4cbac61875510e110632f8b5e7b8f6f5f5f79f21d9e3d962bd4ffd234`。未公開。
- 球面切削のSTEP対照で、球面の軸を切断面に合わせたうえで継ぎ目を既存の縁の端点に合わせると、読込後も縁は2辺のまま。UV上の縁を3Dに戻したときの切断面からの最大ずれが3.35×10⁻⁶ mmから1.86×10⁻⁸ mmに減り、厳しい体積・面積基準も通過した。一方、同じ割合で進んだパラメータ位置同士の差は約1.59×10⁻⁶ mm残る。この1形状の対照で、一般の面や製品コードには適用していない。結果 SHA-256 `f0f2debede74fec42150694bb5fd292f65d4ed5abd5653cf9f81a671e51d7fab`。
- #2447 の実際のCI `50740872826` は全ターゲットのコンパイル後、既存のClippy警告で停止。Windowsとテストは未実行。mainの保護キュー `50741526233` も必須CIで保留。

### 2026-12-21 15:30 JST — 右クリックの対象ノードをクリック位置に固定

- [Draft #2448](https://github.com/07egta/NODES/pull/2448)（`3bbd4171f5778eca5e98dd4723ba3c06b8aaa4a3`）を作成。ノード47で右ボタンを離した直後にカーソルが48へ移動すると、旧版が48を対象にすることを再現。修正版は47を保持し、メニューを開いただけでは形状を変えない。通常・空白・古いプレビューの確認を含むLinuxビューポート183件合格、失敗0、除外8。タッチの長押し処理は変更していないがタッチ実機は未検証。Windows・必須CI・mainへの統合も未確認。
- エージェントの出力仕様を実際の応答に合わせた候補は、stdioの統合テスト21件に合格。Plane／Path／Nullの応答が公開スキーマを通り、PointのX座標も従来どおり。4種類の応答データ自体は修正前と同一。検証バイナリ SHA-256 `95b0036a42512fd66cfbd0ace4636f2455e1770d361e781818f42a45d93d522b`。ローカル確認のみ。

### 2026-12-21 15:40 JST — エージェントの出力スキーマ修正をDraftへ

- [Draft #2449](https://github.com/07egta/NODES/pull/2449)（`9708066061a06553c15807003d9d9e2d8463611a`）を作成。Plane／Path／Nullの正常な出力が公開スキーマに拒否される不具合に対し、公開仕様だけを修正。実際のstdioテスト21件合格、応答データ・評価・入力許可は変わらない。Windows・必須CI・mainへの統合は未確認。
- #2447のCAD一覧で、Downの長押しで最終行に着いたあと、選択は合っていてもキーボードフォーカスが別の操作へ移ることをLinuxで再現。通常操作やTabを残し、消費した上下キーだけを一覧内で処理する修正を検証中。作品の保存内容は変わらない。
- XとZ方向に別々の面で切った球をSTEP・IGESへ出力し、2つの円形の縁と2面の向きが残ることを確認。片方の縁を基準に球面の軸を決める単一キャップ向け処理には適用しない対照。積分の厳格な基準はIGESのみ合格で、STEPの判定は保留。結果 SHA-256 `344aa35829823e25f5d00aa93d0d1bf24d4288f87d5c3eef9198f7616c17bef5`。
- #2448のCI `50743676032` は全ターゲットのコンパイル後、既存のClippy警告で停止。Windowsは未実行。保護キュー `50744374995` でも統合0件。

### 2026-12-21 15:50 JST — CAD一覧の長押し修正を既存Draftへ反映

- [#2447](https://github.com/07egta/NODES/pull/2447) に `dbc309c348d9c47d7a6b6900345118ade33be8de` を追記。下矢印を押し続けても最終行からフォーカスが外れず、離して上矢印を押すと前の行に戻る。通常のTab移動と作品データは維持。Linuxで対象6件合格（失敗0）、Windows実機は未検証。検証バイナリ SHA-256 `6cce091bd000776de364383ecc36372b81a90e720d7c289aaa56cff24b32dd10`。
- #2449 の実CI `50745121161` は全ターゲットのコンパイル後、既存Clippyエラーで停止。Windowsは未実行。保護キュー `50745831182` もmainで成功した必須CIがなく、統合0件。
- 球面の対照で、2つの平面に接する球が別々のSTEP面IDを持つ複数の球面へ分割されることを確認。同じ球面で隣接する断片を別の単一キャップとして扱わないよう、IDや境界の本数だけでなく、共有辺と隣接面を確認する必要がある。製品の処理は変更していない。

### 12月21日 16:00 JST
- 複数出力CLIの上限エラーに、元ノード数と出力評価用の一時ノード数を表示する修正をローカルで検証。ベース `33bc2693529427922b8a8e6c2f7b5c63cda9a530`、パッチ `914779f3fd1460f5a33200479827825189b6e06a`。Linuxの実CLIテスト3件合格。別の実行でも、点4,096個の16,384出力すべてで Result/X/Y/Z の順序と値が一致。点4,097個は一時12,291個を明示して従来の `invalid_graph` を返し、どちらも入力ファイルは変更なし。上限や評価方式は変えておらず、製品ブランチへは未反映。
- Draft [#2447](https://github.com/07egta/NODES/pull/2447) の現行ヘッド `dbc309c348d9c47d7a6b6900345118ade33be8de` は、実CI `50746198285` で全ターゲットのコンパイル完了後、mainと共通のClippyエラーで停止。Windowsは未実行。保護キュー `50746891588` で統合可能0件。必須CIや承認を飛ばして統合しない。
- 2平面に接する球面の対照では、IGESは体積・面積の判定を通過しても、片方の境界でSTEPよりUV変換後の誤差が大きかった。今後は体積だけでなく、共有辺で隣接を確認して境界ごとに検証する。製品コードや許容差は未変更。

### 12月21日 16:10 JST
- 直接モデリングの実際の直線プレビューで、ウィンドウを低くすると「終了 / 取消」が画面外に出る不具合を再現。本文だけをスクロールさせ、取消を固定する候補を検証。Linuxで実際にクリックして終了でき、作品データと履歴は変更なし。既存操作も含めて16件合格。ベース `33bc2693529427922b8a8e6c2f7b5c63cda9a530`、パッチ `3375ef2c3c598c4ef803d9413ad58673e3303e19`。プレビュー上のホイール操作は追加確認中のため、製品ブランチ未反映。

### 12月21日 16:20 JST
- [Draft #2450](https://github.com/07egta/NODES/pull/2450) `51cb21faef554aef303293a563b34c6c6f6fd50c`。低い画面でも直接モデリングの「終了 / 取消」を固定し、プレビューでカメラが使ったホイール入力を本文へ重ねて渡さない。プレビュー外では本文がスクロールし、クリックで取消しても元の作品は変更しない。Linuxで直接モデリング17件、ビューポート182件合格。失敗0、既存の無視8。Windowsと必須CIは未確認、main未統合。
- ビューキューブで正面から斜めを選ぶと、直前まで全体が収まっていた300 mmの線が画面外へ出ることを再現。意図して拡大している場合は倍率を変えないことも含めた別修正を検証中。
- 浅い球面端部の平面を直径で2面に分割しても、立体・体積・面積は実質不変。同一平面上の共有辺でつながった面は境界の一部として整理し、単に面IDが複数あるだけでキャップが複数と判定しない。製品処理は未変更。

### 12月21日 16:30 JST
- [Draft #2451](https://github.com/07egta/NODES/pull/2451) `8ee8cd85616d079a9979cc9d50d78a582a96099a`。ビューキューブで向きを変えても表示済みのモデル全体を保持。意図した拡大の倍率・位置、選択、形状は変更しない。Linuxのビューポート184件合格、失敗0、既存の無視8。#2450とのパッチ適用は確認済み。組み合わせ実行、Windows実機は未確認。
- #2450の必須CI `50750774850` は全ターゲットのコンパイル後、mainと共通のClippyエラーで停止し、Windowsは未実行。保護キュー `50751527241` は統合可能0件。
- 球面の境界を判定する対照では、同じ半円を逆向きにたどると、閉じたワイヤの全長が円周と一致しても半周しか覆わない。曲線の向きと重複のない全周の被覆をそれぞれ確認する。製品コードは未変更。

### 12月21日 16:40 JST
- 単一出力の `port-evaluate-one` を [Draft #2452](https://github.com/07egta/NODES/pull/2452) `97e82634a8b9ab5847a22193f62393c7cd8ea111` に追加。Linuxの実CLIテスト4件合格。4,097個のPointを含む作品では全出力評価は従来どおり上限エラー、選んだX/Zは各2ノードを計算して取得。元データは変更しない。従来の通常評価も16,384出力で値・順序・診断が一致した（計測時間を除く）。上限の解除・Windows検証・main統合は行っていない。
- #2451の必須CI `50751954188` は全ターゲットのコンパイル後、mainと共通のClippyエラーで停止。Windows未実行。保護キュー `50752553038` は統合可能0件。
- 円ではない有理曲線の対照として、既存テーパーフィレットを体積の変わらない非等方変換で楕円にした形状を用意。元のセミアクシス比と端点、隣接の形状を個別に判定できる。交換ファイル往復の結論はまだない。

### 12月21日 16:50 JST
- [CI修正 #2368](https://github.com/07egta/NODES/pull/2368) のmainへの統合を確認。新しいmainは `21f63c3974c0625706c83b4efcb4be33c592e3a2`。必須Check `50754049218` は実行中、キュー `50754049169` は成功結果待ち。追加統合は0件。古いmainに対する失敗を新しいmainの結果とは扱わない。
- #2450と#2451を旧main上で組み合わせたLinux検証で、直接モデリング17件、ビューポート185件合格。拡大限界でカメラが動かなければスクロール入力を親へ残し、プレビューで実際に拡大した場合だけ消費する。キーボード取消の追加テストはEnter前のTabフォーカス確認で止まった。製品不具合と断定せず別に切り分ける。新しいmainでは3つのDraftを別作業領域で組み合わせ、再検証を開始。
- 楕円フィレットを斜めに傾け、原点付近と大きく離れた位置でSTEP取り込み→作品再読込→STEP／IGES出力を実施。両端の楕円の比率、共有辺、6点の内外判定が維持された。遠方の小さな誤差増加は元の入力にもあり、この試験では書き出しで増えていない。

### 12月21日 17:00 JST
- 新しいmain `21f63c3974c0625706c83b4efcb4be33c592e3a2` の正式Check `50754049218` が厳格なClippyを通過し、Linuxの全ターゲットテストに進んだ。Windowsは未開始。保護キューは待機し、追加統合は0件。ローカルの監査ツールの自己テストは合格したが、必須CIの代替ではない。

### 12月21日 17:10 JST
- 新しいmain `21f63c3974c0625706c83b4efcb4be33c592e3a2` とDraft #2450／#2451／#2452を作業領域で組み合わせ、LinuxでCLI4件、直接モデリング17件、ビューポート184件が合格。失敗0、既存の無視8。元のmainを復元済み。公式Check `50754049218` のLinux全ターゲットテストは実行中で、Windows未開始。ローカル検証を必須CIの代わりにはしない。

### 12月21日 17:20 JST
- 現行main `21f63c3974c0625706c83b4efcb4be33c592e3a2` の実CLIで、斜めの楕円フィレットのSTEPを検証。原点近くでは保存・再読込・STEP／IGES出力が成功。遠方の入力は外部検証で有効な閉じた立体だが、現行mainでは端点と曲線の差を約0.073〜0.077 mmと判定して取り込みを拒否した。元ファイルに変更なし。不完全な形状は出力されておらず、原因を調査中。許容差は変更していない。
- 「終了／取消」は表示され、マウス操作の対照は合格したが、短いプレビューではTabを押してもフォーカスが空のままになることを再現。通常のビューポートには触れず、埋め込みプレビューだけの修正候補を検証中。必須CIの状況に変化はなく、追加統合なし。

### 12月21日 17:30 JST
- [Draft #2450](https://github.com/07egta/NODES/pull/2450) に `247e55efe405c69a647c461c7bd765359f2ad53b` を追加。埋め込みプレビューのTab停止だけを取り除き、低いウィンドウでも実Tabで見えている取消へ進み、Enterで作品を変えずに取り消せた。マウスとホイールも確認。Linuxで直接モデリング18件、ビューポート182件合格、失敗0、既存の無視8。一部の途中ボタンの見切れは別課題。Windows未検証。
- 現行main `21f63c3` の公式Check `50754049218` でLinuxの全ターゲットテストが合格。SolidCraftのテスト進行中、Windows未開始。追加統合なし。
- 遠方のSTEPフィレットは、入力解析後に作った内部保存用STEPの厳密再読込で拒否されると切り分けた。既存Draft #2287／#2289の正確な組み合わせを検証中。許容差の緩和や新規PRは行っていない。

### 12月21日 17:40 JST
- [Draft #2454](https://github.com/07egta/NODES/pull/2454) `1ab43a031792d677bac34b8529a9467a76180799`。配線済みの出力も1行ずつ計算できる。Xだけ更新して、他の表示・配線の追跡・元ファイルを維持。処理中のクリックで要求が入れ替わらない。Linux UI 24件合格、Windows未検証。
- 現行mainで拒否された遠方の楕円フィレットが、現行mainに基づく #2287＋#2289 の正確な候補 `baa9789eb794ac36295985ecafff6383de99081f` では取り込み、保存、元ファイルなしの再読込、STEP／IGES出力まで成功。近傍・遠方の16段階すべて合格。独立した読込でも閉じた立体1個、7面、2本の楕円境界、6点の内外判定を確認。許容差は変更しておらず、必須CIやmain統合の代替ではない。
- mainの公式Check `50754049218` はSolidCraftテスト中、Windows未開始。キューは待機で追加統合なし。

### 12月21日 18:00 JST
- [Draft #2450](https://github.com/07egta/NODES/pull/2450) に `afaef4b91799660dd8d8468c5db7fa0e52aa4ed8` を追記。Tabで「確定」「一つ戻る」を選ぶと必要な分だけスクロール。取消、マウス、ホイール、および埋め込みビューキューブの回転を確認。警告のないLinuxで直接モデリング19件、ビューポート183件合格、失敗0、既存の無視8。
- 現行mainの公式Check `50754049218` はSolidCraftのテストに合格し、Linuxリリース版をビルド中。Windowsは未開始。保護キューで追加統合は0件。
- 1 mm角の箱の交差で、接触と0.001 mmのすき間は原点付近・遠方とも空結果になり、ファイルを出力しなかった。0.001 mm重ねた正の交差では原点近くの出力は有効だが、遠方の現行mainでSTEP／IGESの独立検査を通らない形状を再現。既存の短辺修正で改善するか検証中。速度の比較ではない。

### 12月21日 18:20 JST
- [Draft #2455](https://github.com/07egta/NODES/pull/2455) `1f3068e547cf5e5bcf09d88690548616f643e6a4`。断面表示の「選択にズーム」と回転中心は見えている選択形状だけを使う。全て隠れた場合は視点を維持。Linuxのビューポート183件合格、失敗0・既存の無視8。全体表示、CADオブジェクト専用コマンド、書き出しは変更していない。
- ClosestPointの既知の旧配線名を使った合成タグ付き作品の読み込み、別コピー保存、二重接続の拒否を、実CLIテスト3件で確認。元ファイルは変更なし。過去のタグ付き保存が旧名を書き出した証拠は未確認で、製品PRは作成していない。
- 現行mainとSTEP修正候補で同じ遠方の交差を評価すると、計測時間を除き書き出し前のJSON結果が一致した。両方とも閉じた6面の立体を報告し、変更箇所はSTEP出力。速度改善とは扱わない。公式Check `50754049218` はLinuxリリースビルド中、Windows未開始、追加統合なし。

### 12月21日 18:30 JST
- 現行main `21f63c3974c0625706c83b4efcb4be33c592e3a2` の公式Check `50754049218` でLinuxジョブが完了。リリース版のビルド、展開後のCLI確認、配布用ファイルのアップロードまで合格。Windowsジョブ `156670241230` は実行待ちなので、必須Check全体は未完了、追加統合は0件。
- 直接モデリングのBoxで、短いウィンドウに切り替わると、奥行きの入力後にフォーカスがある高さ入力欄を画面に表示できないことを再現。選んだ入力欄だけを見える位置に調整する候補を検証中。既存の確定・戻る操作は対照で合格。
- 型付き配線の旧入力名を受け付ける候補で、型が合わない配線と別種ノードでの旧名は拒否されることを追加確認。製品PRは未作成。

### 12月21日 18:40 JST
- [Draft #2450](https://github.com/07egta/NODES/pull/2450)に `5790d2443b4d9c42e89193511aab69573b25606c` を追加。Boxの奥行きをEnterで確定して短い画面の高さ入力に移ると、入力欄を表示してフォーカスを保持する。既存の取消・ホイール・埋め込みビューキューブも確認。Linuxで直接モデリング20件、ビューポート183件合格、失敗0・既存の無視8。Windows実機は未検証。
- 現行mainの公式Check `50754049218` はLinux合格済み。Windowsジョブ `156670241230` は実行待ちで、追加統合は0件。
- 離れた厳密な箱の交差を省略する既存Draft #2310 について、同一のネイティブ試験を現行mainと修正候補でビルド中。取り込んだSTEPの箱は最適化条件が異なるため、速度比較の代用にしない。計測結果はまだない。

### 12月21日 19:00 JST
- [Draft #2310](https://github.com/07egta/NODES/pull/2310) の `b217dfa2dc60697eab80aae4dda1de6a9ca80668` と main `21f63c3974c0625706c83b4efcb4be33c592e3a2` を、独立したCargo出力からビルドした2本のLinuxネイティブ試験で比較。形状の事前検査は両方合格（接触、1 mm食い込みの交差体積100 mm³、入力順の反転を含む）。ネイティブで作った離れた軸平行Portable箱の交差判定のみ、AB/BA/ABの3組（各条件各版30回、片コア固定）で中央値が2.43〜2.88 msから0.040〜0.043 ms。対応サンプル比の組ごとの中央値は約55〜68倍。接触・重なりの速度はばらつきがあり、全般の高速化や無回帰は主張しない。取り込んだSTEP、近接限界の速度、Windowsは未測定。測定CSV SHA-256 `aa31bdd900e6e11b7d464ebf6609f93c62c75f2cf0afba5879079192169a24a9`。
- mainの必須Check `50754049218` はLinux合格、Windows `156670241230` は実行待ち。追加統合なし。

### 12月21日 19:10 JST
- 複数出力の試験用プレビューSDKで、パスなどのデータを形状として選択できる不具合を、保存作品を開き直して実評価するテストで再現。現行main `21f63c3974c0625706c83b4efcb4be33c592e3a2` に対する修正候補は、パス・Null・文字列・座標平面を形状対象から外し、メッシュの選択を維持。混在出力の一括エクスポート対象化は拒否し、元ファイルのバイト列は変わらない。Linuxで修正前の再現1件、修正後SDKテスト6件合格。候補差分 `3236db8332a19b5dd875b3519d2225fa87ff665f`。通常GUIや実際のファイル出力は変更していない。コードはローカル検証のみ。
- mainの必須Check `50754049218` はLinux合格、Windowsは実行待ち。#2231は未統合のまま閉じられた。Clippy修正は先に統合された #2368 経由で既にmainにあり、#2231の重複修正を再作成しない。追加統合は0件。
- 加重S字の薄肉立体（短い端点間距離0.032 mm、左右のふくらみ約0.278 mm）で新しい再現。原点近くでは現行mainと修正候補の両方が合格。軸方向に80,000 / −70,000 / 50,000 mm平行移動した同形状は、現行mainで読み込みと再読込が成功を返すのに、保存内STEP・再書き出しSTEP・IGESの3経路とも曲線輪郭を落とし、体積 `0.01120→0.00373 mm³`。既存Draft [#2289](https://github.com/07egta/NODES/pull/2289) `baa9789eb794ac36295985ecafff6383de99081f`（[#2287](https://github.com/07egta/NODES/pull/2287)込み）は、元ファイルなしで開き直した後も3経路全てで体積 `0.011200000009 mm³`、上下4本の有理曲線、6面の閉じた立体、12点の内外判定を維持。OCCT 7.8.1.1による外部検査、Linux CLI、検証ファイル・ログ60件のハッシュ照合。候補の追加コードやマージなし。Windows・一般の曲面は未検証。

### 12月21日 19:20 JST
- [Draft #2458](https://github.com/07egta/NODES/pull/2458) `6e0d3de1c8fba48f285d089966618b6e0901e73d`。日本語の「元に戻す」「やり直す」が、キー変更・無効化の後も旧キーを表示する不具合を修正。実際の編集メニューをマウスで開き、Ctrl+Jで元に戻り、古いCtrl+Z・無効にしたRedoが発火せず、表示も一致することを確認。Linuxの履歴表示5件／キー割り当て4件合格、失敗0。通常のショートカット・保存形式は不変。Windows／macOS実機とツールバーのホバーは未検証。
- 普通のビューポートで任意表示の視点キューブが、キーボードで実行できないTab停止点になる問題を修正候補で確認。Tabで「斜め」のボタンに進みEnterで視点変更、マウスでのキューブ操作は維持。Linuxビューポート183合格、失敗0、既存無視8。候補差分 `e24775b463bf288054a04851daacd957af62a22b`。#2450とキューブの設定行が重なるので、既存の直接モデリングを壊さないか複合テストでは直接モデリング20件とビューポート184件が合格、失敗0（既存無視8件）。#2450の既存のTab・Enter・取消・ホイール操作も確認。複合候補差分 `1398f99023221efd66d33fa6637654d0da4e84f0`。コードはまだ未公開。
- S字形状は、現行mainの生のSTEP読み込み直後には曲線4本・12辺・体積約0.0112 mm³を保持。同じ立体を現行カーネルのSTEP書き出しに渡すと遠方だけ体積0.00373 mm³に減るため、読み込みではなく書き出しで失われることを確認。
- 公式main Check `50754049218` はLinux合格、Windows実行待ち。候補更新を確認したが、追加統合なし。

### 12月21日 19:30 JST
- 外部の型付き作品を読み込んだ際、固定済みノードに残った配線だけをCLIで外せないケースを再現。修正候補では、指定した接続元と一致する配線だけを別コピーから外し、固定値97・別の分岐211・固定を解除した際の復元情報・元ファイルを維持。接続元が違う場合や新規接続・つなぎ替えは引き続き拒否する。LinuxでCLI契約テスト3件合格。独立に保存した現行main実行ファイルでも拒否を再現し、修正候補で同じ資料を再読込して確認。候補差分 `37561d673a98260f21e93118d3b9cae48a70a561`。試験用CLI／SDKの復旧経路のみで、通常GUI・保存形式は未変更、コードは未公開。
- 現行mainの必須Check `50754049218` はLinux合格、Windowsは実行待ち。[Draft #2458](https://github.com/07egta/NODES/pull/2458) は普通のCheck `50779346474` が待機中。追加統合なし。

### 12月21日 19:40 JST
- GitHubで [#2461](https://github.com/07egta/NODES/pull/2461) が19:33:25 JSTに統合され、mainは `ffc8703b51ece05440a42d8e6ec6f0d5e7599b1f` に更新。現行mainとの差分には平面曲線オフセット、曲面の測地線、G-code、CAD保存・再読込などが含まれる。新しいmainの必須Check `50781350810` は待機中。旧mainベースの #2450 / #2454 / #2455 / #2458 の通常Checkはランナー割当前にキャンセルされ、失敗やWindows配布物は確認されていない。旧実行の結果を新しいmainに流用せず、追加統合は行っていない。
- 遠方S字の件は [#2287](https://github.com/07egta/NODES/pull/2287) 単体 `c6945c88e590eeed000ca0cfd613e2db12c3f041` の全4,083ソースとビルド領域を独立に照合。生の取り込みは曲線4本・12辺・体積約0.0112 mm³を保持するが、STEP出力後に遠方だけ曲線を落とし、体積0.003733333334 mm³（原点近くは合格）。遠方の出力は旧mainのカーネル出力とバイト一致。直線補修の #2287 だけでは直らず、曲線側の [#2289](https://github.com/07egta/NODES/pull/2289) が必要と、前回のスタック結果と合わせて確認。#2287単体ではカーネル直接経路のみを確認し、Windowsや新しいmainの配布物の検証ではない。

### 12月21日 19:50 JST
- CADオブジェクトの既存属性値をクリックするとメニューが閉じ、入力できない問題を再現。修正候補ではCADの入れ子メニューから「材質」に「木」を入力でき、他オブジェクトを変更せず、外側のクリックで閉じる。Linuxの属性・レイヤーメニュー6件合格、失敗0。試験は旧main `21f63c3974c0625706c83b4efcb4be33c592e3a2` 上で、対象モジュールの修正前のバイト列は新mainと一致。候補差分 `254fc5d4234173c7c55926a85cff2148adfb55f3`。新mainのアプリ全体・Windows実機のIMEは未検証、コードは未公開。
- 新main `ffc8703b51ece05440a42d8e6ec6f0d5e7599b1f` の公式Check `50781350810` はまだジョブ未開始。ローカル全体ビルドは新規依存2件の取得待ち。依存やロックファイルは変えず、画面の部品試験と、GUIを含まない独立したSTEPカーネル試験を分けて進める。追加統合なし。

### 12月21日 20:00 JST
- 新しいmain `ffc8703b51ece05440a42d8e6ec6f0d5e7599b1f` のソースを使い、加重S字形状のSTEP書き出しを、GUIに依存しないカーネル試験で再確認。未修正では遠方の形状に含まれる上下4本の有理曲線が書き出しで消え、体積が `0.003733333334 mm³` に減る。[#2289](https://github.com/07egta/NODES/pull/2289)（[#2287](https://github.com/07egta/NODES/pull/2287)を含む）の差分を合わせると4曲線、体積 `0.011200000009 mm³` と内外点の判定を保持。原点近くは修正前後とも合格。両方で対象ソース506件と、製品のロックファイルに基づくカーネル依存を照合。別々のビルド領域・実行ファイルで試し、出力をOCCTで確認した。新しいmainのGUI・通常CLIの保存経路・IGES再読込・Windowsはこの試験の対象外。コードは追加公開・統合していない。
- 現行mainの公式Check `50781350810` は待機中。#2450と#2458のキャンセル済み実行に代わる新しいCheckは確認されていない。

### 12月21日 20:10 JST
- [Draft #2465](https://github.com/07egta/NODES/pull/2465) `c64e7515aa58377ea3557ad22921f92e6a4f0a40`。Topビューで「Z 12.0 mm」が視点キューブに完全に隠れる不具合を再現。ラベルの配置候補からキューブの領域を外し、表示できるスペースがあれば下か横へ移す。キューブ非表示時の従来位置、短い領域での退避、極端に狭い領域での重なり防止も確認。旧main `21f63c3` のLinuxでビューポート184件合格、失敗0、既存無視8。現行main `ffc8703` には同じ差分を適用できることを確認してDraftにした。新しいmain全体の実行・物理Windows・実機画像は未確認で、#678全体は閉じていない。
- 現行mainの必須Check `50781350810` はジョブ未開始。旧 #2450 / #2458 の通常Checkに代わる実行は見つからない。追加統合なし。

### 12月21日 20:20 JST
- 読み取り専用の型付き作品ビューアで、作品名が同じ元ファイルと別名コピーを開くと、読込後に見分けられない問題を再現。修正候補では開いたファイル名だけを表示し、親フォルダーは表示しない。内容が同じ日本語名2ファイルで、元ファイルとコピーに変更がないことも確認。旧main `21f63c3` のLinuxで単独24件、[#2454](https://github.com/07egta/NODES/pull/2454) と併用した試験25件、いずれも失敗0。併用候補差分 `987d032ee3fb33ed811277f0e4c154c0c8ad269a`。新しいmain全体とWindowsは未確認、候補は未公開。
- 新しいmain `ffc8703b51ece05440a42d8e6ec6f0d5e7599b1f` のカーネルで、周期の継ぎ目をまたぐ内側の開口を持つNURBS円筒面を、STEP読込→書出し→再読込で確認。開いた1面、外周・内周の逆向き、面積 `37.5 mm²`、物理座標9点の内外判定を保持し、開口が埋まらなかった。OCCTで元データと書き出し後の両方を検査。今回のケースに対するコード変更はなく、通常GUI・Windows・一般のトリム曲面すべての保証ではない。
- 現行mainの必須Check `50781350810` とDraft #2465の通常Checkは待機中。追加統合なし。
- 同じ開口付き曲面は、旧mainの通常CLIからも元STEPなしで作品を再読込でき、作品内のSTEPと再書き出しSTEPの両方で面積・穴・外周と内周の向きを保持。旧CLIは開いた曲面のIGES出力を明示的に拒否し、ファイルを生成しなかった。この形状をそのまま交換する場合、確認済みの経路はSTEP。

### 12月21日 20:30 JST
- 現行ソース `ffc8703` のカーネル単体で、有理二次曲線を押し出した開いたシートのSTEP往復を検査。円弧と、制御点を0.001 mmずらした非円弧を別々に生成。OCCTで再読込すると、非円弧の上下端に解析値と一致する約0.000414 mmの座標差が残り、中間の面も円弧から約0.000293 mm離れていた。円弧対照は円弧のまま。1面・1開シェル・0立体を保持。ごく小さなずれの試験も診断として実行したが、一般的な精度保証には含めない。コード変更やWindows検証はなし。
- CADのレイヤー移動・名前変更用の未確定入力が、別作品に同じレイヤーパスがあると新しい作品の入力欄に残ることを、旧mainの実メニュー・実ファイル読込を使って再現。試験では移動・名前変更を実行せず、両作品の保存データも変更していない。試験差分 `4492083417e78ce7523fffc1d8caab89ce24b1db`。修正候補と現行アプリ全体の検証はこれから。
- 公式Check `50781350810` はまだジョブ未開始。通常の保護条件を満たした追加統合はなし。
- [#2465](https://github.com/07egta/NODES/pull/2465) の寸法ラベル修正を、[#2450](https://github.com/07egta/NODES/pull/2450) と通常ビューの視点キューブのキーボード修正候補に重ねた。旧mainのLinuxで、Topビューの寸法、Tabでの視点選択、直接モデリングの確定・戻る・取消・ホイールを確認。ビューポート186件と直接モデリング20件の合計206件が合格、失敗0（既存無視8）。複合差分は現行mainへの適用も確認したが、現行mainの実行テストやWindows実機ではない。複合版は未公開。
- レイヤーの別作品への未確定入力の残りを [Draft #2467](https://github.com/07egta/NODES/pull/2467) `5eacf91634bbe55fe23bf885ddbc55a91d13cb79` で修正。同じ作品でメニューを閉じて開き直す場合は入力を残し、同じレイヤー名がある別作品を実際に開いた場合だけ新しい作品の値に戻ることを確認。旧mainのLinuxで該当テストを含む5件が合格、保存形式は変更なし。現行mainに適用済み、現行main全体の実行とWindows実機は必須CI・レビュー待ち。

### 2026-12-21 20:40 JST：円筒Cutの穴の開通と体積誤差を分離

- 対象main `ffc8703b51ece05440a42d8e6ec6f0d5e7599b1f`。同版カーネル限定のLinux検証で、半径10 mm・高さ12 mmの円筒を、半径9.75 mmの円筒で切断した。中心間距離0.21875 mmと0.28125 mm、X=65,536 mmに配置した比較。STEP再読込は閉ソリッド各1個・警告なし。別実装OCCT 7.8.1.1で、上下の面の境界が2輪から1輪に切り替わり、両面の円弧交点と内外8プローブも解析解に一致。OCCTでの体積は186.139364722756／188.479875851672 mm³、解析値との差は各約3.1×10⁻⁹ mm³以下。
- 同じ形状のNODESカーネル標準体積APIは、STEP出力**前**から約+0.016625／−0.016421 mm³ずれた。原点付近でも同程度なので、当該試験では座標の大きさが主因ではない。メッシュを細かくした対照では誤差が縮むが単調ではない。STEP形状が壊れたとは判定せず、既存の厳密体積判定が対象外とする軸方向のトリム・複数境界の測定を次に切り分ける。既定公差、製品コード、カーネル依存は変更していない。現行アプリ全体・Windows実機は未確認。
- [mainの必須Check](https://github.com/07egta/NODES/actions/runs/50781350810) はジョブ未開始。20:40の[保護キュー](https://github.com/07egta/NODES/actions/runs/50792599446) も待機、[Draft #2467](https://github.com/07egta/NODES/pull/2467) / [Draft #2465](https://github.com/07egta/NODES/pull/2465) のLinuxランナーは未割当。マージ可能な候補なし。再実行や設定変更は行っていない。

- 追加の生B-rep検査でも、STEP出力**前**の上下端面が2輪 `[2,2]` から1輪 `[4]` に切り替わり、両例のネイティブ位相は妥当。外部のSTEP読み込みで形状が修復された結果ではない。
- 旧mainのLinuxで、実ファイル読込後に前作品で下書きした新規CAD属性名が別作品への追加に使われることと、1×1 ptの描画できないビューで最新断面の切断計算が走ることを、それぞれ別の回帰テストで再現。保存ファイルには変更なし。検証用の現行main適用と旧mainの再現を区別し、未確認の修正は公開PRやmainへ入れていない。断面の時間・Windowsの最小化は未測定。

### 2026-12-21 20:50 JST：体積の誤差を境界積分で切り分け、型付き設定を検証

- 現行main `ffc8703b51ece05440a42d8e6ec6f0d5e7599b1f` のカーネルを使い、円筒Cutの上下端面の有向NURBS境界を独立に数値積分した。原点／X=65,536 mm、穴が外周に届かない／抜ける4例と、元のSTEPを読み直した2例の全6例が解析値との差3×10⁻⁹ mm³未満。両端面から独立に算出し、積分の分割数を倍にしても同じ結果を確認。製品の体積計算は未変更で、数値積分の対照は厳密証明ではない。既存の厳密な平面条件では、高さ8 mmの同形状に係数誤差はなく、高さ12 mmには最大約8.9×10⁻¹⁶の残差がある。条件を緩めて通過させず、対象範囲を分ける。
- 複数出力の旧名Flatten設定を含む**合成V2ファイル**について、旧mainのLinux CLIで正規名と同じ枝の値・順序になること、設定が競合する場合と未知の名前を拒否すること、元ファイルを変更しないことを確認。対象テストを含め3件合格、失敗0。既存ライターがこの旧名を出力した証拠はなく、現行製品・Windows・通常GUIの互換性は未判定。修正候補は未公開。
- 最新必須CIは引き続きジョブ未開始、保護された正常経路で統合可能0。#2231のlint修正自体は統合済みの#2368に含まれており、閉じられた#2231の検査は再実行しない。

- 断面ビューの修正候補は旧mainのLinuxで、描画できない間の断面計算を省き、復帰時には最新の形状と切断面で描画・選択することを確認。ビューポート183件合格、0失敗、既存無視8件。現行mainへの差分適用は確認済みだが、現行アプリ実行・Windowsの実測・速度の割合は未確認。未公開。
- 円筒Cutの旧main Linux CLIでも、4作品すべてで閉じた6面のB-repが得られ、体積ノードは現行のカーネル単体と同じ測定差を返した。現行カーネルの追試では、高さ8 mmの内穴ケースで端面2輪と側面4枚の対応、および2輪の間の半径の境界を区間演算で確認。初期改善をこの範囲に絞り、外周へ開通したケースや高さ12 mmを誤って対象に含めない。製品の測定は未修正。

### 2026-12-21 21:00 JST：CAD属性の下書き漏れ修正を個別Draftに保存

- [Draft #2472](https://github.com/07egta/NODES/pull/2472) `7d86f1334b085b0ac8acee051621c22cdc632b8d` を作成。別作品に切り替えてから「属性を追加」を押しても、前作品の下書きが登録されない。同じ作品内でメニューを閉じて開き直した場合の未確定入力は保持。保存ファイルは不変。旧mainのLinuxで実ファイル切替と親PRのレイヤー欄テストを含む6件が合格、失敗0。
- #2467 `5eacf91634bbe55fe23bf885ddbc55a91d13cb79` を親ブランチとして差分1ファイル・1コミットを検証。親PRは未変更。親の統合後にmainへ付け替え、必須CIとレビューを改めて確認する。現行mainのアプリ実行・Windowsは未確認。
- 円筒の内穴を現行カーネルで再調査。高さ8 mmでも、保存された同次座標の曲線端と頂点が**厳密には**一致しないため、既存の厳密体積判定を流用できないことを確認。両端面の実際の曲線継ぎ目についても、原点とX=65,536 mmで小さいながらゼロではない差を区間で囲った（8例で最大4.8×10⁻¹¹ mm以下）。前回の境界積分証拠と矛盾せず、体積APIの近似誤差とは分けて扱う。公差を緩めず、製品コードは未変更。
- 現行mainは `ffc8703b51ece05440a42d8e6ec6f0d5e7599b1f` のまま。必須CIはジョブ未開始。保護キューは [50794907466](https://github.com/07egta/NODES/actions/runs/50794907466) に更新され、マージ可能な候補は0。設定変更・再実行・mainへの直接変更なし。

- 型付きV2の設定読込について、旧mainのLinuxで追加2件合格、失敗0。読込中に観測された各チェック地点で中断しても未完の状態を返さず、競合・未知の設定・未対応版を開き直して失敗しても、現在の編集・Undo履歴・元ファイルが残ることを確認。現行版・Windowsの実行や、実在する旧V2ライターの証拠は未確認なので、この変更は未公開。

### 2026-12-21 21:10 JST：接近した円筒の交差を短絡できる範囲を試験

- 現行main `ffc8703b51ece05440a42d8e6ec6f0d5e7599b1f` のLinuxカーネルを使い、半径10・高さ12 mmの2円筒を0.03125 mm離す／接触／0.03125 mm重ねる3例を、原点とX=65,536 mm、両オペランド順で検証。12条件で、離隔・接触は空、重なりだけ単一の閉じた4面ソリッド。重なりのSTEP出力4件は、別実装OCCTで有効な1立体・物理点5点ずつ・解析体積（約0.279442978 mm³）との差3.7×10⁻¹⁰ mm³未満を確認。既存の体積計算そのものとは区別した。
- 曲面の制御点を分割して、2つのボディが候補平面の反対側にあることを区間で確認する試作。候補平面は頂点から選ぶだけで、合否は実曲線・側面から判定する。同じLinux実行物で両順序40回の中央値：離隔2例は従来24.15〜29.66 ms、試作0.113〜0.123 ms。接触・重なり・傾いた円筒・公差付きSTEPは短絡せず、重なる対照では約0.4 msの追加コストがあった。試作は製品未組込、一般形状・Windows・設定変更・全体の高速化を主張しない。実装に進む前に閉殻・トリム境界の認定とオーバーヘッドを確認する。
- [保護キュー50789852706](https://github.com/07egta/NODES/actions/runs/50789852706) は実行済みだが、必須の現行main Checkが未開始のためマージ保留を記録。キュー自体の成功は必須CI合格を意味しない。新しいキューも待機。適格なマージ対象0。

- 旧mainのLinuxで、断面表示の復帰を視点キューブ・寸法ラベル・CAD操作と組み合わせて確認。ビューポート188件＋CAD操作20件＋出力ヘルプ5件、計213件合格、失敗0、既存無視8件。断面を非表示中に切り替えても前の選択を再実行せず、復帰後の断面と選択が一致。B-rep体積の説明には、形状により近似値になることを明記する候補も確認した。現行mainへの差分適用は確認したが、現行アプリ・Windowsの実行は未確認で未公開。

### 2026-12-21 21:20 JST：再計算の中止時に前回値が消える問題を再現

- 旧mainのLinuxで、読み取り専用の出力インスペクターでXとZの値を得た後、Xだけ再計算して中止すると、最後に成功したXの詳細が消えることを実ワーカーで確認。Zとファイルは変化なし。再計算中は前回値を隠し、中止／失敗時は前回値を戻す候補を用意。成功時の更新と既存の表示上限はそのまま。修正後の実行検証はこれから。
- 同じ旧mainの別の試験では、XZ作業平面で点を追加しかけたまま別の保存作品を開いても、前作品の点を追加しないことを確認。開き直した作品側のXY平面で新しく指定した点は追加できた（1件合格）。この操作では不具合を再現していない。
- 円筒交差は、瓦解しない閉殻と実際の曲面境界を確認する既存の区間証明を利用する狭い実装候補を用意。離隔が厳密のときだけ空と判定し、接触、重なり、未認定、宣言公差付き、極小すき間は既存処理へ戻す。現行のカーネル限定ビルドで検証中、製品には未統合。先行試作の速度をこの候補の実測値として扱わない。
- 現行mainの必須Checkは未開始。保護キューは [50797646140](https://github.com/07egta/NODES/actions/runs/50797646140) が待機中で、正常な保護ルートから統合できるPRは0。設定変更・再実行は行っていない。

- 円筒交差の実装候補は、現行main由来のカーネル限定Linuxビルドで従来版と12条件が一致。0.03125 mm離れた4条件（2位置×入力順）の中央値は従来21.8〜41.1 ms、候補0.053〜0.066 ms。接触・微小な重なりの結果は維持し、重なった4つのSTEPは別実装OCCTで有効な1立体、物理点5つと解析体積を確認。直前の独立試作とは別の、既存の区間証明を組み込んだ候補の測定。追加の境界条件テストはビルド中。アプリ全体・Windows・一般形状の速度は未確認で、未公開・未統合。

### 2026-12-21 21:30 JST：円筒交差の適用条件を絞り、検証環境を補完

- 前回の円筒交差の実装候補で、実行ファイルによる比較12条件とSTEPの幾何検査は完了。一方、カーネル単体の追加テストは、検証用ワークスペースにSTEPの試験データがなく、コンパイル段階で止まっていた。mainと同じデータ41件をハッシュ確認のうえ補完した。側面の上下でXYの制御点や重みが異なるせん断形状が、この高速経路に入らないよう適用条件を追加。新しい候補を再検証中。前回値は条件追加後の結果としては扱わない。
- 再計算中止のインスペクター修正は、作業用の試験ランナーが差分一覧の区切りを取り違え、テストが未実行だった。署名済みのベースと対象1ファイルを照合して復元し、区切りを直して検証を再開。旧mainでの不具合再現結果に変更なし。直接モデリングのIME後の長押しEscと、折り畳んだビューの計測中フォーカス喪失も独立した再現テストを準備した。
- mainは `ffc8703b51ece05440a42d8e6ec6f0d5e7599b1f` のまま。必須CIは未開始、最新の[保護キュー](https://github.com/07egta/NODES/actions/runs/50799510716)も待機。マージ0件、設定変更や再実行なし。

- 出力インスペクターは修正候補で旧mainのLinux試験24件が合格、失敗0。中止した再計算で最後の成功値が戻ることを確認した。同じ修正を含む既存の [Draft #2404](https://github.com/07egta/NODES/pull/2404) `1591c249781bec828e9a225eb10367913838bf60` があるため、新しいPRは作成していない。過去のLinux複合版に同PRの実ソースが組み込まれていることをハッシュで照合し、その版でも同PRの再計算中止テストが合格。現行版の実行は未確認、同PRのChecksはキャンセル済みで未統合。

- 旧mainのLinuxで、IMEの変換をキャンセルした直後にEscを押しっぱなしにすると直接モデリングのコマンドまで消える問題を再現。もう一件、折り畳まれた3Dビューがフォーカスを失うと、途中の計測が残り、復帰後の最初のクリックで古い計測が完了してしまうことを再現した。いずれも実際のegui入力経路でテストし、意図した不具合箇所で失敗。新しい押下での取消、フォーカスを失わない折り畳み、完了済みの値の保持を確認する修正候補は、まとめてLinuxで検証中。実機のIMEやWindowsにはまだ触れていない。

- Esc長押しと折り畳み中のフォーカス喪失の修正候補は、旧mainのLinuxで両方の再現テストが合格。ビューポート183件と直接モデリング16件の計199件が合格、失敗0、既存の無視8件。新しく押したEscは引き続き取消に使え、フォーカスを失わない折り畳みと完了済みの計測値は維持。現行版・Windows・実機IMEは未確認で、候補はローカル保留。
- 軸方向の制御点が一致する立体だけに絞った円筒交差候補も、現行カーネル限定の12条件で従来と同じ交差結果を得た。重なる4例のSTEPは別実装で有効な閉立体と確認。追加の単体テストはコンパイル中で、製品へは未統合。

### 2026-12-21 21:40 JST：復帰時に古い計測が完了する問題を個別Draftに保存

- [Draft #2474](https://github.com/07egta/NODES/pull/2474) `ba7a0cb5a70382dc794e0535d382760684aab1ea` を作成。折り畳まれた3Dビューがフォーカスを失ったときだけ、未完了の計測を中止。新しいクリックが以前の始点と結び付かず、確定済みの値やフォーカスを失わない単なる折り畳みは維持。旧mainのLinuxで実際のegui入力による回帰試験を含むビューポート183件合格・失敗0。現行mainを親に `src/viewport.rs` だけ変更し、現行アプリ・Windowsは未確認。計測世代を変える #2271 とは別で、組み合わせは差分適用と整形のみ確認。
- IME中のEsc長押しは既存 [#2312](https://github.com/07egta/NODES/pull/2312) が同じ修正を含むので新PRを作らない。同PRの旧main候補 Linux Checkは合格し成果物を確認。Windowsは待機中で、現行mainへの統合条件を満たしたわけではない。出力インスペクター #2404 は既存Draftのまま。
- 現行mainの必須Checkは未開始、[保護キュー50802365522](https://github.com/07egta/NODES/actions/runs/50802365522) は待機中。適格PRは0件。強制操作、再実行、main直書きなし。

- 円筒の交差候補は、旧処理との比較を交差・差・和の36操作へ広げ、各操作の結果と、立体として出力された28件のネイティブ保存バイト（形状・由来情報を含む）がすべて一致した。#2310 の箱専用短絡と現行上で差分合成できることを確認したが、合成した実装は未実行。追加のせん断対照は、旧証明の保守的な境界が重ならないようテスト側だけ距離を広げて再検証中。製品のガードや公差は変更していない。
- 既存の #2404 と同じ出力インスペクターで、Xを再計算中でも前回のXエラーが全体件数に残り、別のZエラーと一緒に数えられることを旧mainのLinuxで再現した。再計算中の項目だけを一時的に除外し、中止後は表示を戻す局所候補を検証中。既存PRや公開コードは変更していない。

### 2026-12-21 21:50 JST 定期開発

- 現行 main `ffc8703b51ec` の必須 Check `50781350810` は未開始。保護キュー `50804173203` が待機中で、マージ可能な PR は 0 件。未検証の統合・再実行なし。
- [Draft #2475](https://github.com/07egta/NODES/pull/2475) (`d1887bd5c989`): 正の隙間を保守的に証明できる平行円柱対にだけ Boolean Intersect の早期棄却を実装。接触・重なり・微小隙間・傾斜/せん断・境界許容付き入力は通常経路。現行ソースから切り出した Linux カーネルで 6/6。別の前後比較 36 呼び出しは結果一致（空 8、非空ネイティブ保存 28 はバイト一致）。OCCT の薄レンズ再読込は 4/4。全体ビルド・Windows 未確認。
- Inspector の再計算中だけ対象ポートの旧エラーを隠し、キャンセル時は復元する修正は旧基準の実画面テストで意図通り失敗から成功、Inspector 29/29。#2404 には未反映。#2454 の隣接 tooltip 差分と再試験が必要。
- 6 サブエージェントで CI・幾何・表示・CAD・Inspector を分担。次は Draft の実行結果と、狭いレイアウトで 3D ビュー自体が描画されないフォーカス喪失の再現を確かめる。
- Linux の CPU 固定・3 ブロック、2 位置×2 入力順の対照付き測定では、隙間ありの中央値 22.40〜28.90 ms → 0.05367〜0.06245 ms。接触・重なりは順序を入れ替え、プロセス CPU 時間を測ってもばらつき、性能非劣化は未証明。Check 50804700211 は待機。 公開 Portable B-rep で面とトリムのずれがある入力も近道に入ることを確認。比較例では結果に差はないが、除外用の検証が通るまで Draft を維持する。
