# 2026-12-08 JST 統合監査・引き継ぎ (#1051 / #277)

**HOLD / 閉鎖候補 0 / マージ承認 0。** このPRは監査台帳の独立スナップショットであり、#1103 のマージゲート実装、製品コード、他担当のブランチ、Issue状態を変更しない。すべての受入条件を実行済みとは主張しない。

## 観測点と再現性

- 基準 main: [29305e2b9b9015ac1143966cab004438eed03623](https://github.com/07egta/NODES/commit/29305e2b9b9015ac1143966cab004438eed03623)。開始・再取得・補足監査で一致。main Check は最終観測で queued（[48017125979](https://github.com/07egta/NODES/actions/runs/48017125979)）、先行runは取消。基準mainの全品質ゲート成功とは認めない。
- 初回: mixed open collection 7×100 + 91 + 0 → 244 Issue / 547 PR。全状態PR collection 11×100 + 70 + 0 → 1,170 unique PR（548 Open / 527 merged / 95 closed-unmerged）。後者にのみ #1453 が存在。
- 再取得: Open PR 5×100 + 75 + 0 → 575 unique（520 Draft、55 非Draft、59 非main向け）。mixed open collection 8×100 + 20 + 0 → 同じ244 Issue ID、576 PR。後者で #1481 を追加観測。これは固定時点でないため、575件の台帳に #1481 を勝手に混ぜて完全とはしない。開始から27 PR増加、さらに1 PRを別の観測で確認。重複・取得エラーなし、空ページ確認済み。
- 取得経路: GitHub REST GET、100件/ページ、created ASC、空ページまで、number重複検査。検索API上限はIssue一覧には使わない。CIは recent 1,000 PR-run window（API報告2,500）、指定47件の個別head検索、#1103の固定履歴を使用。並行更新のため全データは非原子的である。
- 参照する旧資料: [#1103 の2026-12-08 manifest](https://github.com/07egta/NODES/blob/cc1a793181a6c14abdaacd243c47846aaf88d7bd/docs/development/merge-audit-20261208-integration.json)、[旧refresh](https://github.com/07egta/NODES/blob/cc1a793181a6c14abdaacd243c47846aaf88d7bd/docs/development/merge-audit-refresh-20261207.json)、[#1051 の分担監査コメント](https://github.com/07egta/NODES/issues/1051)。過去の証拠は同一head/base/refの場合だけ履歴として関連づけ、現在成功とは扱わない。

## 台帳の入口

| ファイル | 内容 |
|---|---|
| [final-summary.json](final-summary.json) | 全件数、取得ページ、差集合、未達、依存エッジ、競合候補、検証invariant |
| [final-issue-matrix.json](final-issue-matrix.json) | 244件すべて: 原文/完了条件、担当宣言と参考参照の区別、既存merged候補、現在PR・SHA・CI・実差分観測・依存・未受入 |
| [final-pr-matrix.json](final-pr-matrix.json) | 575件すべて: head/base/ref、Draft、宣言、Issue、依存、Check観測、実変更パス/不明、HOLD |
| [focused-summary.json](focused-summary.json) | #1134/#1142/#1144/#1155/#1283–#1325 の47件、実差分・変更パス・対象SHA・PR番号・base ref・Checkの照合 |
| [foundation-summary.json](foundation-summary.json) | 追加14件の実patchと固定mainからのcompare、13件head/base一致、#1116更新 |
| [late-recheck.json](late-recheck.json) | #1116新headの差分/CI、#1103両OS job、基準main Check |
| [summary.json](summary.json), [issue-matrix.json](issue-matrix.json) | 初回スナップショット。最新集計は final-* を使う |

rawページ、焦点PRの差分要約・ファイル別hunk、CIの観測runを同ディレクトリに保持。差分の引用/シンボルは実取得結果だが、全hunkの意味的レビューや全ペア仮想マージは未実施。明示的な PR 参照、担当宣言、Issue 本文内の関連番号は同一ではない。候補は担当確定や受入を意味しない。

## 未達・担当漏れ候補

- 244件のうち169件にOpen PRの明示参照候補、75件はOpen/merged/closed PRの参照を発見できない。119件にはOpen PRの構造化担当宣言がない。75件の正確な番号・題名は final-summary.json の issues_without_open_candidate を参照。番号がない実装、別名実装、これから提出されるPRはあり得るため、機能未実装とは断定しない。
- 100タスクの完全な原本を取得できなかった。参照できた一部の指示のIssue番号のみ current_100_task_coverage に記載。原本との差分を証明することは未達。特に #1396（P0 ポートID永続性）、#1254（P1 セキュリティ）、#1350/#1353/#1354（回帰コーパス/契約/再現性）、#1385–#1394（Fuzz/Property/Differential/Metamorphic/Mutation/Loom/Miri/Sanitizer/Chaos/Soak）を優先的に照会し、既存実装を確認してから新しい担当を選ぶ。
- #1247/#1248/#1251/#1252/#1253/#1256、#1327–#1394 の多くは今回の台帳で参照候補なし。最新の個別PR一覧で再照合し、受入条件に基づき担当範囲を定義する。番号範囲だけで未実装認定しない。

## CI と差分の証拠レベル

575件のうち **303件** は生の Actions Check record の PR番号・head SHA・head branch・base ref が一致（92 success、171 failure、3 cancelled、20 queued、15 in_progress、2 pending）。55件は過去manifestで同一identityの観測のみ、217件は未観測。これは同じ時点の全CI結果ではない。Check success でもチェックアウトした合成SHA・最新main・全必須job/stepの確認が必要。
実パスの観測は指定47件 + 補足13件 = 60件、過去のidentity一致ファイル59件、未取得456件。実パス共有56個、宣言scopeの完全一致共有95個（ディレクトリprefix/意味的重複を含む網羅的競合検証ではない）。
指定47件の変更ファイル数・head/base再照合・生のrunのhead/PR/base ref照合は全件一致。Check 12 success / 34 failure / 1 cancelled。#1134/#1142/#1144/#1155 は全て Linux fmt failure、Windows skipped。補足の #1116 は監査中に head が変化し旧結果を失効。新head [708d2107552d3a4089fe77efae565811987caf4b](https://github.com/07egta/NODES/commit/708d2107552d3a4089fe77efae565811987caf4b) は [Check](https://github.com/07egta/NODES/actions/runs/48016525214) 進行中、Windows/macOS配布 queued。

## 推奨統合順序（レビュー順、マージ許可ではない）

| 波 | 対象候補 | 進行条件・受入 |
|---|---|---|
| 0 | #1103 / #1051 / #277 | #1103 [Check](https://github.com/07egta/NODES/actions/runs/47934905444) は両OS job success、しかし固定mainより72 commits behind。既存自動マージの安全性、base/head/candidate一致、保護規則と承認を確認。古いmainに対する緑は無効。現在のmain Check完了が先。 |
| 1 | #1117 (#1042) + #1396 | PortRef/PortId/ordered fan-in、削除・改名時の接続保全を単一契約化。#1117 current Check failure。旧形式と通常Projectへの接続、安定IDの独立fixtureを満たす。 |
| 2 | #1130 / #1165 (#1043) | #1130 native evaluator と #1165 tagged endpoint evaluator を比較。#1117の唯一の公開契約を前提に、#1165の取消/10k oracleを回帰として採用候補。二重評価器を無条件に統合しない。#1130 failure、#1165 successだが49 behind。 |
| 3 | #1118 / #1163 (#1045)、#1119 (#1046)、#1047 | 保存移行と未知フィールドの拒否/保全、複数出力catalog、Data Tree・Clusterの独立評価。#1118/#1163 successは旧base、#1119 failure。#1043↔#1046のIssueレベル循環は、先に最小component契約を定義し、完全catalogを後段に分ける案。 |
| 4 | #1115 (#1044)、#1400/#1401/#1412、#1159 (#1049) | 通常GUIの個別配線、順序、Undo/Redo、出力別プレビュー、保存再読込。#1115 failure、#1159 successだが49 behind。実通常GUI/実Project/1万ノードの横断受入が必要。 |
| 5 | #1134 (#1062/#403)、#1155 (#1052)、#1142 (#1053)、#1144 (#1054) | 4件のfmt failureを各担当が修復。graph-free CAD scene / 永続参照 / 拘束 / hybridの契約を先に決め、#1319/#1320/#1317/#1318/#1309 を独立受入fixtureにする。永続ID・保存・単位・変換精度を統合で検証。 |
| 6 | #1283–#1301 curve/surface、#1302–#1316 mesh/SDF/pointcloud、#1317–#1325 fixtures/UX | 成功PRは独立oracleとして先行検討、失敗PRはfmt/check/clippy/test原因を分離して担当修復。同一ファイルのPRは同じベース上で1件ずつ候補合成。幾何の意味的互換/退化ケース検証が必要。 |
| 7 | #1162/#1120/#1122 (#1031)、#1112、#1131、#1415、#1116、#1113、#1174 | MCP実装候補を一本化し、権限/失敗時rollback/取消/公開契約を検証。その後外部AI、agent同梱、Windows/macOS/Linux配布、E2E。依存番号誤記は担当者承認で解決。#1116最新head CI未完。 |
| 8 | #276/#1416 と #1384–#1394 | 実作品・性能・Fuzz・長時間・GPU/Windows実機の独立品質ゲート。100%網羅、1秒起動、60 FPS、10k/100kノードは実測前に達成扱いしない。全Issueの受入証拠を再照合。 |

宣言PR依存のエッジ72本、merged参照2本（main祖先性の独立確認未実施）、**Issue番号をPR依存として宣言した55本**。番号を自動置換しない。final-summary.json の dependencies[].proposed_issue_candidate_prs は候補のみ。開いているPR番号だけを使う宣言上のDAGには検出した循環なし（レベル537/27/9/2）が、未解決Issue参照・宣言欠落を含まないため真の依存が完全とは言えない。

## 競合解消案（すべて担当者に委譲）

| 共有実パス | PR群（例） | 解消案・受入 |
|---|---|---|
| src/multi_port.rs | #1117/#1165 | native PortRef契約を先に確定。tagged lowering側から取消と独立oracleを移植候補。両方の評価ルートの無条件並存・ID再割当禁止。 |
| src/persistence.rs | #898/#1118/#1134 | 保存バージョン/unknown/ordered portsの契約を先に通し、CAD scene追加をその後の専用コミットに。旧v1・v2・CAD metadataの三者fixtureを比較。 |
| src/app.rs | #1115/#1128/#1134/#1325 + 既存PR群 | キーボード/IME/ワークスペース/scene変更追跡を局所化。#1325 のIMEを重複書換えしない。GUI操作と保存Undoを最終合成で検証。 |
| src/lib.rs | #1119/#1134/#1144/#1163/#1291/#1302/#1315/#1322 + 既存 | module export の和集合を確認し登録衝突/二重型を検出。cargo fmt/check/strict Clippy/test。 |
| src/curve_nodes.rs | #1283/#1287 | 分割と補間を別契約として保持、端点・短曲線・native domainを相互回帰。 |
| src/gh_curve_surface.rs | #1286/#1293 | XY分類とNURBS延長をそれぞれ保持。退化/平面性/内部区間の独立oracleを通す。 |
| src/kernel_bridge.rs | #1296/#1299 | Sweep1/2で共通フレーム規則を明文化、レール方向/断面対応を両方で検証。 |
| src/point_cloud.rs | #1310/#1316 | 法線PCAとdownsampleの境界を維持し、密度・順序・属性・再現性を検証。 |
| src/bin/nodes-agent.rs | #1162 と #1120/#1122 (宣言・過去監査候補) | transportの単一正本を決め、後発PRの有用な独立テストだけを選択。現行head差分を取り直す。 |

共通パスは実競合でも意味的重複でもない。最終的には固定base/headを隔離作業ツリーで実際に合成し、競合・テスト・差分を確認する。自動FMTだけで機能受入とはしない。担当branchを無断変更せず、必要なら新しい統合候補branchを作り、担当者レビューを経る。

## 合格ゲートと未達

1. 空ページ、全番号の重複/欠落、最新mainとPR head再照合。途中に更新があれば対象のCI/差分を失効。
2. 宣言範囲と実ファイル、依存PRの実在とmain祖先性、三方合成/共有ファイル、Issue単位の受入条件・独立fixture。
3. 合成SHAに対する既存 Check（Linux fmt/check/strict Clippy/test/release/packaged CLI、Windows test/release/packaged CLI）、関連する専用workflow。各run/job/stepとcheckout SHAを記録し、skipped/queued/cancelled/unknownを成功扱いしない。
4. 通常GUI、GPU実機、Windows/macOS/Linux配布、保存互換、AI操作、1万ノード実測など対象Issueに必要な追加証拠。
5. 全条件と承認が揃った後も、今回の依頼ではマージ・Issue closeを行わない。

検証: final-summary の invariant_checks は13/13真（件数・一意性・対応先・空ページ・HOLD・指定47件・main・補足差分対応）。これは取得台帳の整合性確認であり、製品試験ではない。Rustローカルビルド、実機GUI、全575件のpatch/CI job、全ペア実マージ、100タスク原本との差分確認は未完。#1103の監査コードを複製せず、独立スナップショットだけ提出する。大量監査JSONは開発資料であり、配布サイズへの影響を考慮し、将来の採用時は製品パッケージに含めない運用も検討する。

## 再監査手順（既存 #1103 の運用と併用）

```sh
gh api --paginate 'repos/07egta/NODES/issues?state=open&sort=created&direction=asc&per_page=100'
gh api --paginate 'repos/07egta/NODES/pulls?state=all&sort=created&direction=asc&per_page=100'
gh api --paginate 'repos/07egta/NODES/pulls?state=open&sort=created&direction=asc&per_page=100'
gh api 'repos/07egta/NODES/branches/main'
```

取得したPRの固定head、base、実diff、Checkのrun/jobを対応づける。最新の100タスクJSONを入手できたらIssue番号の集合差を取るが、番号がなくとも担当範囲に含まれる機能は人が判定する。データの自動更新やマージ実行をこのPRに追加しない。
