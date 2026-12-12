# 不具合報告向け診断情報の最小化

監査基準: `b6e148016e1a7a6c5827b76f21647addb8bc2685`。起動・グラフ評価・GPU演算の既存成果物だけを、明示的に指定した場合にローカルで読み取る補助スクリプトを追加する。既存のログ、評価器、FPS表示、プロファイラー、描画、通信、自動送信機能は変更しない。Python 3 はこの開発補助スクリプトにだけ必要で、NODESの実行時依存ではない。

| 既存データ | 確認済みの形式・制約 | 報告への出力 |
|---|---|---|
| `src/startup.rs` の `startup-error.log` | パッケージ版・OS・CPUアーキテクチャと生エラー文。古いログの場合がある。 | ヘッダーと固定エラー分類のみ |
| CIの `BUILD-INFO.txt` / `BUILD-MANIFEST.json` | ビルドのコミット・manifestの版。実行時OSではない。 | 版・コミットのみ |
| 既存 `--ui-profile` JSON（既にある場合のみ） | 版・OS・CPUアーキテクチャを含む。 | この3項目だけ。時刻・性能情報は出力しない。 |
| `nodes-cli vector-add ... gpu` | `result.adapter` のデバイスタイプ、backend、software、name等。未取得ならnull。 | 種別・GL・ソフトウェア判定・固定ベンダー候補・実行経路・フォールバック分類。name/driver/driver_info/valuesは転記しない。 |
| `nodes-cli diagnose ...` | 成功時 `result.diagnostics`、失敗時 `error`。グラフ診断にはノード名・ID・スクリプトを含むエラー文等が入る可能性。 | 固定のエラー分類のみ。成功を示す条件が欠ける場合は unknown。 |

## 使用例（開発者向け）

既に取得したローカル成果物のみ指定する。省略可能。GUI用GPUを計算用GPUで代用しない。

```powershell
python scripts/bug_report_summary.py --startup-log startup-error.log --build-info BUILD-INFO.txt --build-manifest BUILD-MANIFEST.json --vector-json vector.json --diagnose-json diagnose.json > bug-report.json
```

既存の `--ui-profile` 出力があれば `--ui-profile profile.json` で利用可能。報告者は出力を開いて確認し、必要な再現手順とともに手動で報告する。GPU診断を新たに取る場合は非公開作品でなく公開可能な合成ベクトル入力を使う。元のログ・診断JSONは添付しない。

## 契約と検証範囲

- 出力スキーマは固定。任意の文字列を置換・伏字化する方式ではなく、既知の項目だけを選ぶ。版は数値3要素、コミットは40桁小文字16進、その他は列挙値。成果物の由来や真正性を検証する機能ではない。
- 不明・未取得・不正は `unknown`（softwareはnull）。版・OS・アーキテクチャ・コミットの矛盾は `conflict`。入力間の同一マシン・同一実行は証明できないため報告前に確認する。入力はUTF-8/BOM対応、上限8 MiB。重複キー・非有限JSON定数・不正ファイルは拒否する。
- 生エラー、ファイルパス、作品名、ノードID、形状値、スクリプト、ドライバー自由文、ホスト名、認証情報は出力しない。入力ファイルの変更・探索・通信は行わない。GPUの正確なモデル、ドライバー版、OSのビルド番号は安全な既存構造化ソースから確定できないので自動出力しない。必要なら報告者が確認した公開可能な値を追記する。
- Windows実機、GUIのアダプター識別、実際の不具合再現はこの合成fixtureの対象外。既存 #1589 のGPU能力計測、#1672 の表示診断、#1650 のエラー詳細UI、#1202 の設定復旧、#1574 のAI評価診断とは独立する。

```text
python scripts/test_bug_report_summary.py -v
```

独立した Windows/Linux CI は PR head SHA を明示して checkout し、上記fixtureを実行する。通常のRust CIは変更しない。
