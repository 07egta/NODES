# 開発・検証フィードバック

ここでは、NODES の動作確認結果と次に試すことを記録します。記載する SHA は検証対象で、この開発ブランチへの取り込みを意味しません。

## 2026-12-01（日本時間）

- **確認時点の main:** [84dd1e3](https://github.com/07egta/NODES/commit/84dd1e3c776d577db7c0e5619b3cf833eddafb10)。点群の間引き・法線推定・偏差計算などがマージ済み。この SHA の配布物や対話操作はここでは未検証。
- **一つ前の更新で確認できた動作:** [a4b3c5e](https://github.com/07egta/NODES/commit/a4b3c5e8a30c5424ef09cb898dacc02961c80d28) の [Linux 配布物](https://github.com/07egta/NODES/actions/runs/46603593597) をダウンロードし、ハッシュとビルド情報を照合。同梱 CLI で、一辺 4 mm の四隅から四角形メッシュ（4 頂点、2 三角形）を生成し、保存後に再評価した。四つの頂点法線はすべて上向きになり、頂点の並びを逆にするとすべて下向きになった。
- **直近で検証済みの Windows 試用版:** [700d8b7 の ZIP](https://github.com/07egta/NODES/actions/runs/46564588827/artifacts/15451528903)。同 SHA の Windows CI は 1,289 件成功・0 件失敗・18 件スキップ。ZIP のハッシュ、同梱バイナリの x64 形式、CI 上の同梱 CLI 動作を確認。Windows での GUI 起動・操作や実機印刷はこの証拠に含まれない。
- **次の確認:** 新しい main の Windows 配布物を SHA まで照合し、利用可能な Windows 環境で初回描画を確認する。その後、編集 → 再計算 → 保存 → 再起動 → 再読込 → 書き出しを別に確認する。
