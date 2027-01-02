# 読み取り専用 `previous.morph` による自動保存停止の修正

## 作業記録

- 日付: 2026-12-15 JST
- ブランチ: `fix/recovery-readonly-fallback-1214`
- 基準 main: `f93ed85618167e61418785838eb4047b034923ec`
- 対象: `src/persistence.rs`, `tests/recovery_safety.rs`, この文書
- 担当範囲: 復旧スロットの fallback 交代時だけに限定する。通常保存、チェックサム形式、アプリUI、復旧ダイアログは変更しない。
- 既存PRとの重複確認:
  - #2234 は `src/app.rs` と `tests/persistence_tests.rs` の終了時チェックポイント／回転テストが対象で、今回の差分とは重ならない。
  - #2264 は `src/persistence.rs` の先頭定数とエンコード処理、`src/app.rs` が対象で、今回の `save_current` の fallback 交代部分とは重ならない。
  - #2260 / #2251 の `src/persistence.rs` 変更は他の関数・定数で、今回の差分とは重ならない。

## 確認した不具合

現在の `RecoverySlot::save_current` は、最新スナップショットが有効で内容が変わっている場合、新しい payload を staging した後に `previous.morph` を交代させる。fallback が通常ファイルの読み取り専用属性を持つと `writable_target` がエラーを返し、`damaged_recovery_checkpoint` は破損ではないため `SlotSaveError::Write` になる。

その結果 `save_rotating` はスロットを回転せずエラーを返し、以後の定期自動保存と終了時チェックポイントが同じ fallback で失敗し続ける。最新スロットは正常なのに、その後の編集が復旧ファイルへ保存されない。

## 方針

- 変更後のスナップショットの staging が完了し、fallback の交代が必要になった時点でだけ判定する。
- `previous.morph` が symlink をたどらずに通常ファイルであり、読み取り専用属性を持ち、チェックサムとデコードの検証が通る場合に限り `SlotSaveError::Unusable` として新しいスロットへ回転する。
- 回転時は旧スロットの payload・checksum・読み取り専用属性を変更せず、`abandoned` として保持する。
- fallback がディレクトリ、symlink、破損、または一時的な読み取り／書き込みエラーの場合は従来どおり回転しない。既存の `storage_error_does_not_abandon_a_valid_slot` と、破損 fallback を保持して回転する契約を維持する。
- 内容が最新スナップショットと同一なら fallback を交代する必要がないため回転しない。

## 検証

- `tests/recovery_safety.rs` に、読み取り専用の検証済み通常 fallback で回転し、旧ファイルと属性を保持したまま新しいスロットで継続保存できる回帰を追加する。読み取り専用属性はテスト内で必ず元に戻す。
- 同一スナップショットでは回転しないこと、symlink の先を変更・回転しないこと、既存の fallback ディレクトリの非回転契約を維持することを確認する。
- 指示により `cargo` / build / test は実行しない。scoped rustfmt と `git diff --check` のみ実行し、結果を PR に記録する。

## #2277 との競合回避（2026-12-15）

- 対象: `src/persistence.rs` の `readonly_fallback` 宣言位置とこの作業記録のみ。#2277 側の変更（`encode_recovery_snapshot` への差し替え）は変更しない。
- 背景: `93154a1b7` と #2277 の `3d7f9042d` の merge-tree で `src/persistence.rs` の `let next` 付近が競合した。
- 対応: `let readonly_fallback = std::cell::Cell::new(false);` を `let next` の直後から、既存 staging コメントの直後・`atomic_write_after_staging` の直前へ移動した。初期化位置のみの変更で、読み取り専用 fallback の回転・検証・エラー分類の意味は変えない。
- 確認: 修正後の merge-tree は競合なし。読み取り専用 fallback の回転（#2272）と compact JSON fallback（#2277）の両方の意図をコード上で維持している。

## 実行済み検証

- `rustup run 1.100.0 rustfmt --edition 2024 --config skip_children=true --check src/persistence.rs tests/recovery_safety.rs`: 成功。
- `git diff --check`: 成功。
- `git merge-tree --write-tree --name-only <修正後> 3d7f9042d`: 競合なし。
- `cargo` / build / test: 指示により未実行。CI で確認する。
