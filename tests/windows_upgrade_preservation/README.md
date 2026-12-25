# Windows 更新保全: 実設定・ショートカットの比較 fixture

対象: main b6e148016e1a7a6c5827b76f21647addb8bc2685 の NODES-candidate.nsi と既存のビルドID別並存方式。旧 #1446 はインストール/アンインストール、CLI、sentinel の保全を担当し、#1116 は配布/portable 更新、#870 は起動・設定退避を担当する。ここではインストーラ実行やダミー sentinel テストを再実装せず、実際の設定ファイルと .lnk のリンク先・属性、実行ファイルの manifest hash を更新前後で比較する。既存の legacy NODES.nsi、ZIP上書き、更新補助、保存形式には手を加えない。

## Windows 11 専用 VM で再現

スナップショットを取った専用の標準ユーザー VM を使う。旧・新候補を独立に取得し、公式 artifact の外側 SHA256、source、署名状態を事前照合する。#1446 の artifact 監査は別担当で、この fixture 自体は配布物の真正性を保証しない。旧・新の全40桁 source SHA を oldest-first で指定する。現在の main manifest は product version を持たないため異なる source の更新相当であり、製品版番号の更新保証ではない。

1. 旧候補 Setup のみ導入。NODES を起動し、テーマなど既定値と異なる実設定を保存、ノードのお気に入りを登録、日本語と空白を含む実ユーザー作品 .morph をインストール先外に保存し、終了する。settings.txt と favorites.json が実際に生成されたことを確認する。ダミー設定は禁止。
2. PowerShell で以下の capture を実行する。OLD_SHA、NEW_SHA、作品パスを実際の値に置き換える。JSON の出力先は作品やインストール先の外。毎回同じプロジェクトの一覧（複数の場合は --project を反復）を使う。アプリは閉じておく。

~~~powershell
$old = 'OLD_SHA'
$new = 'NEW_SHA'
$project = 'C:\QA\作品 1.morph'
$qa = 'tests/windows_upgrade_preservation/audit.py'
python $qa capture --phase old --old $old --new $new --project $project --output before.json
# 新候補を並存インストール。アプリを起動せずに捕捉。
python $qa capture --phase both --old $old --new $new --project $project --output installed.json
# 旧候補を Windows アプリ一覧から削除。新候補は起動せず捕捉。
python $qa capture --phase new --old $old --new $new --project $project --output removed.json
python $qa compare before.json installed.json removed.json
~~~

3. 比較合格後、実際の新 Start メニューショートカットから起動し、同じテーマ・お気に入りが UI 上で復元されること、旧作品を開けることを別途確認する。意図的な GUI 設定書き戻しが厳密なバイト比較を変え得るため、これは上記のインストーラー保全試験とは分離する。失敗時は JSON、OS/権限/版、実操作結果を記録し、VM を戻す。

## 合格条件と非対象

- 各段階で同一プロフィール、同一プロジェクト一覧、実 settings.txt / favorites.json / .morph のサイズと SHA256 が一致する。
- 旧版のみ→両版→新版のみ。対象ファイル・manifest・リンクの欠損または残留は失敗。旧、新それぞれの NODES3D.exe が自身の manifest と一致し、.lnk が正しい exe を指し、引数が空であること。両版時の旧リンクと、旧削除後の新リンクの target、arguments、working directory、icon は保持されること。リンクのバイト同一性は要求しない。
- 異なる source SHA でなく同一ソースの test1/test2 は不可。version がない/同じ場合は製品 version 更新 NOT_VERIFIED。順序や真正性は取得手順で確認する。
- 比較 JSON は証拠の整合性の検証であって、OS の実動作・GUI の復元・署名・作品の意味的互換性・クラッシュ復旧を保証しない。証拠にはパスとハッシュが含まれるので個人PCの証拠は公開しない。通常のPCでのアンインストール試験は行わない。

## 独立 CI

`python -m unittest discover -s tests/windows_upgrade_preservation -v`。合成の JSON 正負例、バイナリハッシュ、および Windows のみ一時ディレクトリで実 .lnk COM readback（合成 exe、起動なし）。製品コード・既存 CI・配布・保存・設定は不変更。独立 CI は Windows 11 実機、実 Setup、GUI、異製品 version を検証したとはみなさない。

Python は既存配布 QA と同じ標準ライブラリの開発用補助のみ。COM 読み取りは Windows 既定 PowerShell を利用しリンクを保存しない。Rust 本体や実行時依存を増やさない。Rust での COM 検証バイナリ新設はこの限定的な監査には不要。
