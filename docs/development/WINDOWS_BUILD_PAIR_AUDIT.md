# Windows Check 配布物の実行ファイル・ビルド対応監査

Draft / 配布承認ではない / main へマージしない。
基準 main: `ce63f51c848f4d91eea199396165a292f2e11f2d` (2026-12-09 JST)。
関連 #1039, #1057, #1058（部分監査、close しない）。

## 対象と分担

通常 Check の Windows development schema 1 ZIP（`NODES-windows`）と、
同一 run の `NODES-windows-x64-<checkout SHA>` を照合する。
既存の release_archive.py / release_evidence.py による全ファイル完全性・依存証拠検査を置き換えない。
#1116 は配布 schema 2、#1446 は installer/portable lifecycle、#870 は起動検査、
#1689 は実行セッション、#1898 は About の埋込み情報、#1583 はライセンスを担当。
それらの実変更ファイルを確認し、新規独立スクリプトと fixture だけを追加する。
Windows distribution candidate の静的 CRT ZIP/NSIS は別 schema であり対象外。
現行静的候補の MANIFEST.json / BUILD-INFO には Cargo version がなく、
build-provenance.txt も外部記録であり、同じ厳格判定を適用できない。#1116 の統合後に再監査する。
旧 Morphlet 公開 ZIP も対象外。名前や version によるフォールバックはしない。

Python 標準ライブラリ（3.10+）は既存の build-only 検証手法に合わせた。
Rust による ZIP/JSON/ハッシュ CLI の追加に比べ、製品の依存・ビルド時間を変更せず実行できる。
ネットワーク、展開、EXE 実行、配布公開、workflow 変更なし。

## 監査結果（2026-12-09 JST）

- 公開 [v0.1.0](https://github.com/07egta/NODES/releases/tag/v0.1.0) の唯一の asset は Morphlet-0.1.0-Windows-x64.zip、10,970,566 bytes、
  GitHub 提供 digest 8e8ad2b4e1e279d6f2c4799c901084e432233a39c9b2f2c85075caf92644a71a。
  annotated tag の解決先 `857307537096a86340f55dd8bed47bca8bffd87b` は基準 main の祖先（2640 commits behind）。
  公開 asset 本体の内容や署名は未検証。タグ情報と asset が実際に同一 checkout であるとの断定はしない。
- 調査時 main の Cargo version も 0.1.0。Check [48285624337](https://github.com/07egta/NODES/actions/runs/48285624337) pending。
- 取得した最新の成功 main push Check は [48184232282](https://github.com/07egta/NODES/actions/runs/48184232282)、head
  `2460886fee0a8fb9f0790cb53637fdd5de5752cf`、基準 main より 136 commits behind。
  Linux/Windows job 成功。Windows job 147938746747 のログで rustc/cargo、MSVC x64 host、
  cargo build --release --locked --bins を確認。キャッシュ復元を伴う通常 CI であり、独立クリーンビルドではない。
- 実取得した [ZIP artifact 16237085465](https://github.com/07egta/NODES/actions/runs/48184232282/artifacts/16237085465) と
  [展開済み artifact 16236860672](https://github.com/07egta/NODES/actions/runs/48184232282/artifacts/16236860672) の外側 digest が GitHub metadata と一致。
  内部 ZIP の sidecar、manifest、両 EXE、Cargo.lock、BUILD-INFO を実照合した。
  外側 digest は内部 ZIP の digest と別物。内部 ZIP SHA256
  `c0d12664a0d74564dde428b44f4afec9f07d6ed9f8c5e994a9dc80bfa5c4fdea`。

|対象|bytes|SHA256|
|---|---:|---|
|NODES.exe|51444736|2e73029ca50fafe84da5340c1b3c2e9dbd3154359645ce168dd7d0c4b261a0ed|
|nodes-cli.exe|39639552|74b439f5b99df396bf9a5e3049a51e8635d841a99329fdc335f305cde6352d9d|
|Cargo.lock|114442|52af13482e4b2d40c3d50593ae6777ab4a0508a75cac4506e01459e66230d034|
|BUILD-INFO.txt|405|adc05836bc47c129d6fbb4c95ea1f1ffc609eedc945323f852e737269abaeaa2|

Cargo.lock は Windows checkout の一様な CRLF（4456 行終端）を LF に戻すと
独立取得した Git blob `2e75d0a09777c90922a67d6dac5467b3f97aa550` に一致。
生バイトは両 artifact と manifest で厳密比較し、Git blob 比較でだけ明示 opt-in の改行変換を許す。

## 再現

1. GitHub Actions から成功した同じ run/attempt の二つの artifact を外側 ZIP のまま保存。
   run の head ではなく実 checkout（PR の合成 merge SHA と head は異なる）を確認。
   対象リリースの full SHA は配布物からではなく、選定した対象 commit から得る。
2. 対象 commit の Cargo.toml [package].version と `git rev-parse <SHA>:Cargo.lock`、
   CI job log の rustc/cargo、ターゲットと実コマンド、Actions API の各 artifact digest を取得。
   Git blob は SHA-1 リポジトリのオブジェクト同一性照合に使う（バイナリハッシュは SHA-256）。
3. ローカルで以下を実行（実際に取得した過去 run 用。別 run では値を全部置き換える）。

```sh
python scripts/verify_windows_build_pair.py \
  --packaged nodes-main-2460886-artifact.zip \
  --expanded nodes-main-2460886-expanded.zip \
  --packaged-digest 0d2535ba6dc27cbd8d1e1dac81b62b0373db68107585606f1331f25a494885a7 \
  --expanded-digest 7735f452a2e6aff571350a817a5e48fcf31ce1e61ddcf932b5cb9175cea9d64b \
  --source 2460886fee0a8fb9f0790cb53637fdd5de5752cf --version 0.1.0 \
  --lock-blob 2e75d0a09777c90922a67d6dac5467b3f97aa550 \
  --rustc 'rustc 1.100.0 (0ef1bc386 2026-11-09)' \
  --cargo 'cargo 1.100.0 (3acc79c0c 2026-11-05)' \
  --audit-only --allow-crlf-lock
python scripts/test_verify_windows_build_pair.py
```

実結果 Python 3.13.5 Linux: PAIR_ONLY / lock_comparison=CRLF-to-LF / release_approved=false。
同じ実 artifact に --source ce63f51c848f4d91eea199396165a292f2e11f2d を指定すると
FAIL: manifest source_sha mismatch（終了1）。CRLF opt-in なしも lock 不一致で拒否した。
合成 unittest 6件（複数 subtests）全 PASS。古い EXE を同じ source/version で再梱包して
両方の artifact と manifest を一致させても、独立ビルドハッシュが違えば厳格モードは拒否する。

## 配布前の厳格モード

PAIR_ONLY は同一ステージング由来の照合だけであり、両方が同じ古い EXE をコピーした事故を証明できない。
対象 SHA の独立した clean checkout、fresh target directory（target キャッシュなし）、固定 toolchain、
環境・feature・target・profile を記録した成功ビルドから、**梱包前に**二つの EXE の SHA-256 を記録し、
配布候補から独立に保存する。例えば Windows では Get-FileHash -Algorithm SHA256。
対象 commit とビルド設定の対応をログで確認してから、--audit-only を外し
--built-exe と --built-cli にその別記録の値を渡す。配布 ZIP から値をコピーしてはいけない。
REFERENCE_MATCH はその入力証拠との一致だけ。記録そのものの真正性、ビット再現性、
バイナリの機能、署名、GUI、ライセンス、公開可否を保証しない。再ビルドで異なる場合は HOLD。
既存 release_archive.py verify による全 payload/lock/dependency 検証も別途必須。
PE 検査は MZ/PE32+/AMD64 のヘッダーのみで動作確認や CRT 検査ではない。
新 schema・static CRT/NSIS・署名付き安定版は別ゲート。いずれも release_approved=false。
この環境は Windows/Rust toolchain がなく、実独立クリーンビルドと GUI は未実施。
