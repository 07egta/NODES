# Ω097 Windows distribution

Base: `ab17547975373da0faecff34fb2eb3cfb9d5b12a`, 2026-11-29 JST. Scope: packaging and installation only, no shared graph/UI/schema/kernel changes. AGENTS, CONTRIBUTING, Cargo.toml, NODE_COVERAGE, ROADMAP, STATUS, ARCHITECTURE, LANGUAGE_POLICY, windows.yml and WINDOWS_RUNTIME reviewed. #105 (staging) and #111 (archive provenance) are closed, not evidence of implementation on main; #118/#179 concern startup, not installers. Do not overwrite those branches.

Current CI builds both MSVC binaries, but its second ZIP omits nodes-cli and the documented VCRUNTIME140.dll dependency remains. Existing CI artifacts and historical evidence are not clean-Windows GUI/installation tests.

First increment: isolated Windows x64 candidate build with explicit static CRT linkage, PE dependency check, portable package and per-user NSIS installer. Preserve user data; register only .morph Open With (GUI startup currently accepts lowercase .morph, not .morphpart). No forced defaults or automatic downloads. NSIS and PowerShell are build-only/installer-specific, not application runtime dependencies. No publishing, signing or main merges until validation.

References:
- https://doc.rust-lang.org/reference/linkage.html (crt-static; inspect actual PE, do not assume flag success)
- https://learn.microsoft.com/en-us/cpp/windows/choosing-a-deployment-method (static CRT requires rebuilding for security fixes; central redistributable generally preferred)
- https://learn.microsoft.com/en-us/windows/win32/shell/fa-file-types (OpenWithProgIds)
- https://nsis.sourceforge.io/License (zlib compressor; avoid CPL LZMA)
- https://nsis.sourceforge.io/Docs/Chapter4.html (per-user install, registry view, uninstall safety)

Local environment: no cargo/rustc, makensis, PowerShell, Wine; direct git DNS fails. GitHub connector available. Windows runner and clean Windows machine validation pending. Draft only.


---


着手: 2026-11-29 JST。元PR #231（基点 c5692ebd）の差分を main e234f51 上で再構成した記録。
担当: Ω097。AI: ChatGPT。実装対象を Windows x64 配布生成・インストーラ・検証に限定する。main の直接変更なし。
 
## 調査と決定
- AGENTS.md、CONTRIBUTING.md、Cargo.toml、NODE_COVERAGE.md、ROADMAP.md、STATUS.md、ARCHITECTURE.md、README.md、WINDOWS_RUNTIME.md、Windows CI、CLI/GUI 起動引数と復旧ファイルの場所を確認。
- #105 (ZIP と CLI)、#111 (再現性)、#118 (起動) は閉じている。現 main の .github/workflows/windows.yml には GUI のみを含む別 ZIP があり、docs/WINDOWS_RUNTIME.md に VCRUNTIME140.dll の外部依存が記録されている。共有 Check は改変せず、独立の配布候補で検証する。#208 の実 GUI は別途必要。
- Rust static CRT の公式説明: https://doc.rust-lang.org/reference/linkage.html 。MSVC x64 target の +crt-static を配布ビルドだけに適用し、PE の依存 DLL を検査する。フラグだけでは動的読み込みやクリーン PC の起動保証にならない。
- Microsoft DLL 配布条件: https://learn.microsoft.com/en-us/cpp/windows/determining-which-dlls-to-redistribute 。DLL の無断同梱はしない。
- インストーラは NSIS (https://nsis.sourceforge.io/Docs/Chapter4.html, https://nsis.sourceforge.io/Docs/AppendixI.html)。zlib 圧縮のみ使用（LZMA の CPL を避ける）。ビルド時のみ使用する専用宣言スクリプト。通常利用に Rust/PowerShell/Python/Node.js/.NET を要求しない。Windows runner に NSIS 3.10 の記載あり: https://github.com/actions/runner-images/blob/main/images/windows/Windows2022-Readme.md 。コンパイラは実際の版を記録。
- Microsoft OpenWithProgids: https://learn.microsoft.com/en-us/windows/win32/shell/how-to-include-an-application-on-the-open-with-dialog-box 。HKCU の関連付け候補のみ登録し、既定アプリ/UserChoice を奪わない。main は .morph 引数のみ GUI で開くので .morphpart は関連付けない。
- インストール先は %LOCALAPPDATA%\\Programs\\NODES 以下。復旧ファイルの %LOCALAPPDATA%\\NODES とは分離。更新は別のビルド ID のディレクトリに並存インストールし、新しいショートカットを登録する。ユーザーの文書、設定、復旧を削除しない。署名なしの自動更新・ダウンロードは行わない。
 
## 検証計画
1. x64 static CRT ビルドと直接 DLL 依存検査、署名状態・SHA-256、ZIP 内容確認。
2. NSIS で GUI/CLI と文書・ライセンスを含め、ユーザー単位のアンインストールと関連付けを実装。
3. Windows CI で同梱 CLI のビルド、保存、STL 出力、インストール/再インストール/アンインストールのスモークテスト。Windows Server CI を一般ユーザーのクリーン Windows 11 実機と同一視しない。
4. GUI 操作、GPU、クリーン Windows、署名・配布ライセンス精査、別アーキテクチャは残る。 
   
現時点: 着手記録。ローカル cargo/rustc/pwsh/makensis/wine が見つからず、直接 Git は DNS 解決不可。GitHub connector のみで保全、未実行試験は未実行と記録する。


## 実装済みの差分（再構成）

- 既存の `packaging/windows/NODES.nsi`（#227）は変更しない。候補インストーラーは `packaging/windows/NODES-candidate.nsi` として別に置き、ビルドIDごとの並存インストール・更新・アンインストールの検証に使う。
- 既存の `.github/workflows/windows.yml` は変更しない。
- `packaging/windows/NODES.nsi`: 管理者権限不要の NSIS Unicode インストーラ。Start メニュー、アプリ一覧、NODES アイコン、.morph の OpenWithProgids、明示した所有ファイルのみの削除。既存ビルドを上書きしない。実行中・部分失敗時の完全なトランザクション復元は未実装。
- `scripts/windows_distribution.py`: PE32+ x64 の通常/遅延 import、既知の外部 MSVC DLL 拒否、ZIP・同一 payload の installer manifest、SHA-256、元ソースと build ID、独自アイコン。Python は生成/検証専用で、利用者には不要。
- `.github/workflows/windows-distribution.yml`: 既存 Check から分離した static CRT ビルド、ZIP と setup、Authenticode の状態記録、展開 ZIP の CLI 検証、同一 source の二つのテストスロットのインストール/更新相当/アンインストール検証、証拠 artifact。release への自動公開はしない。
- `scripts/test-windows-installer.ps1`: staging と installed manifest の一致、全所有ファイルの hash/削除、重複インストール拒否、関連付けの切替、旧版アンインストール時の新版保持、CLI 作例の保存/STL/再読込、ユーザーファイルと設定 sentinel の保持を CI で検査する。通常の PC では実行を拒否する。

## 手元で実行済みの検証 (2026-11-29)
- GitHub blob `5d81ec2bee44b15221d51065ed63d4c28e5c9be7` と、手元に復元した scripts/windows_distribution.py の git hash-object が完全一致。
- Python 3.13.5、Linux: `python3 -B scripts/windows_distribution.py --self-test` 成功。15 ファイルの合成配布を二回生成し ZIP bytes と SHA-256 が一致 (`163bcee1c0e2fc64c9ac3078b2ec71495d2b97fbe723471664c9a3a9186a07aa`)。パス拒否、正/不正 PE、通常/遅延 import、外部 CRT の拒否、manifest の全 hash と ZIP 内容、所有ファイルの削除指令、ICO ヘッダーを検査。**合成ファイルの検証であり NODES.exe のビルド成功ではない。**
- 追加独立試験: ローカルの setuptools cli-64.exe / gui-64.exe の PE import 名を GNU objdump -p の結果と照合し両方一致。32bit と ARM64 の fixture は x64 検査で拒否。配布用 ICO を Pillow で decode し 64x64 RGBA を確認。これらの第三者 exe は検証用で配布には含めない。
- 公式資料確認: Rust reference linkage (crt-static と結果のバイナリ検査)、Microsoft OpenWithProgids (REG_SZ 空値)、NSIS Appendix I (zlib/libpng、LZMA は CPL)、GitHub runner images の Windows2022 README (NSIS 3.10 を掲載)。実際の runner バージョンと最終インストーラの全同梱物のライセンスは要確認。ライセンスを変更していない。

## 利用・更新方針
実験版: portable ZIP を新しい空ディレクトリに展開するか、Setup を実行。Setup は %LOCALAPPDATA%\\Programs\\NODES\\<build-id> に別ビルドとしてインストールする。ユーザー自身が新しい版の動作を確認した後に古い版を Windows のアプリ一覧からアンインストールする。新しい版のインストール後に旧版を消しても新版の関連付けを消さない。現在選択中の版を削除した場合に旧版を自動再登録しない。OS の既定アプリ選択は利用者が行う。自動更新、署名なし自動ダウンロード、設定 schema の変更は行わない。
 
## 未検証と再開
- この環境に cargo/rustc、Windows、pwsh、makensis、wine がない。Windows Check/配布 CI の実行結果を取得できていない。fmt/clippy/test/release、静的 CRT の実バイナリ DLL import、NSIS のコンパイル、Windows の保存/STL 実行、インストール/更新/アンインストールはいずれも未確認。
- GitHub PR #231 の Check と Windows distribution candidate を確認し、失敗箇所を修正する。実際の候補 artifact を対象に hash と署名状態を確認し、クリーンな Windows 11 x64 標準ユーザー (追加 VC runtime なし、Intel Arc を含む) で GUI 起動、設定変更、保存、再起動、STL 書出し、別 source の版への更新、ファイル関連付け、アンインストールを手動確認する。通常の hosted Windows Server runner の結果で代用しない。
- ARM64 は native build/依存監査・実機、Linux は既存配布/ディストリビューションごとの依存とGUI、macOS は Apple Silicon native build・署名/notarization を別作業で検証。いずれも今回の候補から除外。
- 安定版公開、真正性の署名、通常ユーザーへの自動アップデート、実際の異なる version 間での設定 migration、NSIS 最終バイナリのライセンス監査は未完。main へは未マージ。

## 継続監査: 署名記録と Windows 展開後の完全性 (2026-11-29)
- 前回の PR #231 head `5328e00c1bf47863f8071653d3eeea515bf6cedc` を再取得。Windows distribution candidate run [46227489217](https://github.com/07egta/NODES/actions/runs/46227489217) の checkout/Rust setup/梱包 helper self-test/cache restore は実際に success、static CRT build は確認時 in_progress。通常 Check [46227489220](https://github.com/07egta/NODES/actions/runs/46227489220) は Linux fmt/check/clippy まで success、tests は確認時 in_progress。これらは旧 head の途中結果で、今回の修正後の合格ではない。
- `c80fcb5ac9e3e4b2aef9f5c4bb8fabd892f7066c`: 署名レコードを誤った PowerShell 変数構文から PSCustomObject のハッシュリテラルに修正。3 ファイルの状態と SHA-256 の記録を必須にし、Windows 展開後に manifest/source/build/file count/全ファイル長/SHA-256 を検証する。署名状態の記録は署名付与や信頼性の保証ではない。
- main の比較では当初基点から自動マージ関連の workflow 2 個が追加された。既存の自動マージ方針に干渉せず、PR は未検証のまま draft として保持する。修正後 Windows CI を確認し、NSIS コンパイル・実行・アンインストール・実 DLL 検査の失敗を優先修正する。
- 残るリスク: インストール失敗時の共有 ProgID 完全復元、同梱作例をユーザーが直接編集した場合の保護、同一 source の slot テストを超えた実バージョン更新、署名、クリーン Windows 11 実 GUI。既知の所有パスだけの削除はユーザーが編集した同梱作例まで自動保護するものではない。
- この継続環境も cargo/rustc/pwsh/makensis/wine を利用できず、Git DNS 不可。変更は connector 経由で記録した。最新 head の Windows/PowerShell 実行検証は未完。
