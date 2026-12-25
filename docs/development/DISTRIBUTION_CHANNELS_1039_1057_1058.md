# 配布・更新改善 #1039 #1057 #1058

基準 main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`。#943 の nodes-agent は未統合、#809/#945 は別担当。#870 は GUI 起動検査を担当し、共有配布 workflow の該当箇所は統合時に確認する。既存 ZIP、静的 CRT 検査、NSIS を再利用し、MCP、GUI、保存形式を変更しない。

旧リリース v0.1.0 は Morphlet ZIP のみ。新安定版は未公開。開発配布はソースと SHA に紐付け、agent がソースに存在すれば同梱必須。安定版は agent と信頼済み署名が必要。ユーザーによる明示的な更新、別スロットへの検証済み展開、旧版保持を優先する。

ローカル環境には cargo/rustc/PowerShell がなく、直接 clone は DNS 不通。GitHub API と CI を使用する。対象 SHA の実行結果が確認できるまでは未検証。

## 使用者向け：Windows の明示的なポータブル更新

通常の CAD 操作は従来通り NODES3D.exe を直接起動します。Python、Node.js、外部 AI、PowerShell スクリプトの常駐は不要です。手動更新だけ、Windows 標準の PowerShell 5.1 以上を使う小さな OS アダプターを用意しています。署名検証は Windows の Authenticode を再利用し、独自暗号やネットワーククライアントは追加しません。

対応するのは static CRT の **schema 2 MANIFEST.json 付き候補 ZIP** です。旧 Morphlet ZIP、従来の dynamic CRT CI ZIP、NSIS setup EXE の自動更新は対象外です。NSIS の既存サイドバイサイド導入とポータブル更新は別管理です。

信頼できる配布元から取得したアーカイブ SHA-256 と完全なソース Git SHA を別途確認してください。同じ未信頼のダウンロード先が提示するハッシュだけでは配布元の真正性を証明できません。更新スクリプトも信頼できるリポジトリ・版から取得して内容を確認してください。架空の SHA を使った実行例ではなく、以下の変数に実際の確認済み値を設定します。

```powershell
# $zip = ダウンロードした実際の ZIP の絶対パス
# $sha256 = 独立して確認済みの 64 桁 SHA-256
# $source = 独立して確認済みの 40 桁 Git SHA
.\scripts\windows-portable-update.ps1 -Action Install -Channel development -Archive $zip -ExpectedSha256 $sha256 -ExpectedSource $source
.\scripts\windows-portable-update.ps1 -Action Status -Channel development
.\scripts\windows-portable-update.ps1 -Action Rollback -Channel development
```

安定版では -Channel stable を指定し、さらに独立確認済みの証明書拇印（40 桁）を -SignerThumbprint に渡す必要があります。署名ステータス Valid と拇印の一致、agent 同梱、安定版の version、対象プラットフォームが必要です。開発版のみ署名なしを明記して許容します。ハッシュ不一致・署名不正・異なる channel は拒否します。**現時点で新しい署名済み安定版は作成・公開していません。** 署名鍵、信頼できる署名者拇印、GitHub Release 公開手順は別途準備が必要です。

- 保存先は %LOCALAPPDATA%\Programs\NODES-Portable\development と stable の別ディレクトリ。作品や既存設定、レジストリ、OpenCode 設定は変更しません。
- ZIP を読み取り専用ハンドルでハッシュ確認して同じバイトを新規ステージへ展開。ファイル数・サイズ制限、危険な相対パスや reparse point、重複、余分なファイル、manifest と各ファイルの SHA-256 を検証します。
- GUI エントリポイントの headless 起動、CLI catalog、agent がある場合は --empty/EOF と legacy MCP の initialize / tools/list を検査し、成功時だけ別スロットへ移動。current.json を同一ボリューム内で置換します。更新時の上書きや自動削除なし。ロールバックも旧スロットを再検証してから切り替えます。
- Status が現在の NODES3D.exe、nodes-cli.exe、nodes-agent.exe の絶対パス、PE import 一覧を返します。agent 未統合時は null。更新後の絶対パスは変わるため、外部クライアントの登録はユーザーが明示的に更新します。旧版スロットのパスは残ります。アンインストール時は外部クライアントの設定を解除してから行ってください。
- 同一ユーザー権限の悪意あるプロセス、署名者の鍵侵害、停電・ファイルシステム障害までを完全に防御するものではありません。スロット移動後に current.json 置換に失敗した場合、既存ポインターを維持し未参照スロットを残します。自動で他のファイルを消さず、状態を確認して対応してください。
- 旧版への切り戻しは実行ファイルの切替です。新バージョンで編集して保存した作品の後方互換性や共有 GUI 設定の復元は別途確認が必要です。作品は別名バックアップしてください。

## OS 別配布 / 実際の確認範囲

| OS | 配布と診断 | 状態 |
| --- | --- | --- |
| Windows x64 | 既存 Check ZIP + static CRT ZIP/NSIS 候補、PE direct/delay import、SHA-256、Authenticode、展開・導入済み実行ファイル | CI 定義、実 Windows 11 新規環境 / Intel Arc / OpenCode 未検証 |
| Linux x64 | 既存 tar.gz を再展開、SHA-256 sidecar、ldd、GUI entrypoint / CLI / agent の headless 起動 | CI 定義、実 GUI・ハードウェア未検証 |
| macOS Apple Silicon | macos-15 arm64 runner、locked Rust release build、tar.gz 再展開、SHA-256、otool、codesign 状態 | CI 定義、.app/DMG・公証・実 GUI・Intel Mac 未対応 |

Windows の動的 CRT 版は既存 docs/WINDOWS_RUNTIME.md の VC++ 再頒布条件を維持。static CRT 候補でも動的ロードやドライバーの全依存関係を保証しません。通常ユーザー環境での Python/Node.js 不要性とクリーン OS 上の起動確認は別の実機受入条件です。

## 検証記録

- GitHub blob `1e9bb21d5550583c63619d1d6ca12b51e7606fce` と一致した windows_distribution.py を Linux Python 3.13.5 で実行：--self-test 成功。合成 PE、静的 CRT 拒否、manifest/ZIP/NSIS 生成、agent 有無、安定版条件。実行ファイルは合成データ。
- GitHub blob `37389c964ece0f0f37e327f4b2df66aff0edf364` と一致した packaged_smoke.py を Linux で実行：空白入りパスの合成サブプロセスで agent 有無の両経路、既存/余分な agent、異なる catalog の拒否を確認。本物の NODES ビルドではない。
- Windows のポータブル更新 CI フィクスチャは同一ソースの二つのアーカイブ符号化で、正常導入、異なるハッシュ、途中失敗、改ざん、パス逸脱、署名者不一致、安定/開発チャネル分離、旧版復帰、改ざん旧版拒否を検査する。実際に異なるリリース間の移行ではない。
- Rust fmt/check/strict Clippy/test、実行物の Windows/Linux/macOS 起動、PowerShell 実行結果は対象 SHA の Actions で確認するまで未検証。実 OpenCode 接続は #1031 の統合後に必要。新規署名済み安定版・実機 GPU、DPI、日本語フォント、RAM、起動時間の実測値は未取得。

## 追加の統合前ハードニング

- static Windows ZIP/NSIS も同一ビルドの Cargo metadata の workspace target を使い、独自 bin path の agent を認識する。`--require-agent` は metadata に target がない場合に失敗する。旧キャッシュの agent 実行ファイルだけでは条件を満たさない。
- 実配布の agent が存在する場合、起動直後 EOF に加え、空セッションで legacy MCP 2025-11-25 initialize → notifications/initialized → tools/list → EOF を検証する。JSON-RPC ID、行境界、tool schema、重複名、余分な stdout を検査。実 OpenCode や modern transport の網羅テストではない。
- ポータブル更新の GUI/CLI catalog を JSON として、オブジェクトのキー順序に依存せず配列順序を保持して比較する。exit 0 だけの不正な起動候補を拒否する。CI では空・不正 JSON・異なる catalog を返す小さな Rust 実行ファイルを含む、ハッシュ整合済みの ZIP を生成し、current.json が変更されないことを確認する。
- 統合候補は #1162（#1031）。#809/#943/#1120/#1122 を別途重複マージしない。#870 の共有 workflow の起動診断を維持して統合する。agent の実配布、署名済み stable、実機は依然未達。

- 更新時に PE import 診断フィールドの欠落・不正も切替前に拒否する。これは配布生成時の PE 検査記録の整合検査であって実 PE の再解析ではない。CI にはハッシュ整合済みの診断欠落 ZIP と、current.json が別プロセスからの置換を拒む状態（読み取りハンドル）で切替が失敗し旧版が維持される検査を追加した。未参照の検証済みスロットは自動削除しない。

## 2026-12-08 追加監査

- 配布済み実行ファイルのスモーク検査は、配布先とは異なる空白・日本語入りの作業ディレクトリから絶対パスで起動する。Windows の子プロセス PATH は Windows / System32 のみに限定し、開発機の Python、Node.js、Cargo 等の PATH による偶発的な成功を防ぐ。実機のクリーン OS や GUI 操作の代用ではない。
- ポータブル更新はステージでの検査だけでなく、移動後の最終スロットでもファイルハッシュと起動を再検査してから current.json を切り替える。起動時の作業ディレクトリは配布先と異なる一時領域。
- ポインター置換失敗で残った未参照スロットは、同一の信頼済み ZIP を改めて展開し、manifest ハッシュと全ファイルを照合できる場合に限り再利用できる。上書きや削除はしない。現行/直前スロットの再インストールは拒否。CI に改ざん拒否、再試行、再ロールバックを追加。
- 旧 HEAD `efd9af05fd6176f0b5d471ddd18a94b84ae31f4b` の Check 47844628512、Windows 47844628890、macOS 47844628708 は成功。Windows の artifact 16074914193 は PR 合成 SHA `7b82879a9b09c97e550b45c7b9e7652f41871178` の候補。新 HEAD の検証とは区別する。main `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5` を取り込み、旧 base からの変更と配布担当10ファイルが非重複であることを比較した。

## 2026-12-08 更新起動ゲート追試

- 旧 head `03b0a944ba369a3f908b8817368bae97fad469a9` の Check 47938198535 (Linux fmt/check/strict Clippy/test と Windows test/build)、Windows distribution 47938198472、macOS arm64 47938198364 は成功を再取得した。新しい差分の CI とは区別する。
- 最新 main `29305e2b9b9015ac1143966cab004438eed03623` までの差分は AGENTS.md と docs/PRODUCT_DIRECTION.md のみ。配布担当と非重複。
- ポータブル更新の明示起動ゲートも Windows/System32 のみの子 PATH を使用し、呼出元 PATH を復元する。Python は既存 CI fixture だけで使い、通常起動と手動更新に追加しない。
- agent がある場合は空入力の EOF に加え、legacy MCP 2025-11-25 の initialize、通知、tools/list の JSONL 応答を検査する。2応答以外、ID不一致、空・重複ツール、異常 schema を拒否する。stage / 最終 slot / rollback に同じゲートを適用する。実クライアントの相互運用性全体を保証しない。
- Rust 製合成 agent を実 ZIP に組み込み、PE inventory、payload/ZIP hash を再生成して正例と silent / wrong-id / duplicate / extra stdout の負例を CI で検証する。Windows/System32 の PATH と別 CWD、旧 current.json と呼出元 PATH の保持を確認する。合成 agent であり本物の nodes-agent の統合ではない。
- ローカル cargo/rustc/pwsh 不在、直接 clone DNS 不通。新しい PowerShell/Rust fixture は対象 head の Windows CI での実行待ち。#1162、#870、正式署名済み stable と異版間移行、実機 GUI/GPU/OpenCode は引き続き未達。

- #1162 の `read_requests` / `serve` を追加レビュー（head c12b0870a0fc44aba4688480aaae732b97696008）。同時要求は busy、EOF は in-flight work を取消すため、ファイル一括入力方式は採用しない。更新ゲートを双方向 pipe の逐次 initialize → 応答 → initialized/list → 応答 → EOF に修正。フレーム1 MiB・15秒の上限、追加 stdout 拒否、stderr を蓄積せず drain、子 process の PATH のみ設定。合成 agent も要求ごとに応答し、list 後の EOF を待つ形に更新。実際の #1162 バイナリとの実行試験は統合後に必要。
