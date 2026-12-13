# 永続形状参照 / Persistent topology names (#1052)

## 現状監査

基準 main: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`。

- `crates/sc-kernel/src/history.rs`: face/edge の演算由来（operand、局所 index、生成・維持・変更・分割・統合）と合成。既存 Boolean、Split Face、Fillet/Chamfer 等が記録する。
- `body.rs` / `nodes_topology.rs`: native face/edge/vertex の局所順序。Box の六面は `FaceSource::Box` で生成役割を証明できる。Truck ID は生存中のインスタンスに限定される。
- `native.rs` / `native/adapter.rs`: SCBREP04 の精密形状・history 保存。shell-local の portable snapshot ID は現在の viewer ID と同一ではない。
- `src/viewport.rs` / `src/brep_inspector_ui.rs`: preview の node ID とスナップショット局所番号は永続形状参照ではない。`src/persistence.rs` の既存 v1 Project は独立 CAD シーンの ID 台帳を持たない。
- #1018 (selection), #1083 (graph/fixed shape history), #1137 (direct edit adapter) の実変更パスを確認。本PRはそれらの実装・UI・保存形式を変更しない。#1062 のシーン／ID 採番側と #1063/#1065 のコマンド側が次の接続先。既存履歴を利用し、Boolean/Fillet/Chamferのアルゴリズムは変更しない。

## API 契約

`solidcraft_kernel::persistent_topology` を共通利用する。

1. ドキュメントは永続 object ID と単調増加する revision を採番する（非ゼロ）。Undo/Redo、削除、分岐後の同一 revision 再利用も禁止。別文書の参照は文書識別子で外側から区別する。
2. `TrackedBody::new(SnapshotId, Body)` で精密な native B-rep を保持。メッシュのみの body は拒否。 `capture(displayed_revision, Entity)` で表示中 revision の局所アドレスを永続名に変換。安定名は birth snapshot と型付き birth index の組であり、以降の局所番号の再利用とは無関係。
3. `edit(next_revision, other_operands, operation)` は operand 0 を編集対象とし、既存カーネル呼び出しを一箇所で包む。operation は渡された実 operand の結果を返す信頼境界であり、同じ件数の別形状から history を転用してはいけない。履歴欠損や入力 body が以前から持つ同一の履歴を返した場合は推測に使わない。operand 順序・範囲は `History::check` で検証。ツール側オブジェクトの名前を自動で編集対象へ移さない。
4. `regenerate_box` は両方の body が同一 producer の六面 Box 証明を持つ場合だけ、面役割・2面の交差（edge）・3面の交差（vertex）を対応付ける。caller は構築時の `with_box_certificate(producer)` を使う。独立再生成を一般の edit history と混同しない。
5. `resolve(name)` は `Resolved(Entity)`、`Merged(Entity)`、`Ambiguous(Vec<Entity>)`、`Deleted`、`Unverified`。通常の変更で唯一の正当な後継があれば古い名を維持。統合は一意な後継でも元の領域と異なるので `Merged` として明示し、分割と同様に再選択を求める。分割候補は整列・重複排除し、後の統合で1件になっても明示的な再選択なしでは解決しない。生成されたフィレット面を元edgeへ置換しない。
6. コマンドは必ず `resolve_for_edit(displayed, name)` と Entity 種別の確認を通し、その revision に対応した body の局所番号だけをカーネルへ渡す。`replace_unverified` は根拠のない再生成の全subentityを未確認にする。旧IDの移行は元の immutable body と revision が一致するときのみ。失われた旧スナップショットは再選択。
7. `retire` は全オブジェクト削除の墓標。ID allocator と墓標の永続管理は document 側の責務。削除された名前や未確認名は新規 body へ復活・自動付け替えしない。

## 保存

`TrackedBody::save/load` は version 2 の JSON オブジェクト payload。未リリースの旧試験版 version 1 は統合状態を保持しないため拒否する。既存 .morph とは無関係。
SCBREP04 の native bytes と参照台帳、局所順序の witness を一緒に保存する。
witness は頂点座標の正確なビット列、edge endpoints、face edge order。
これは近似一致や最近傍選択に使うデータではない。native codec で復元した
body の再エンコードと局所順序が異なる場合は保存・読込を拒否する。
名前、revision、entity 種別、候補順序、範囲・件数・サイズを検証する。
署名・認証機構ではなく、ファイル由来の権限を付与しない。
既存 .morph v1 や native codec を変更せず、通常保存への採用は #1062 の
scene codec で atomic save と既存ファイル上限に合わせて行うこと。

## 検証・制限

- `cargo test --locked --test persistent_topology_contract`: 8 public regression tests (box 26 subentities, Boolean split edge, split face, fillet generated face, legacy/refusal/tombstone, native round trip and corruption, identity, Boolean merged-face round trip).
- `cargo test --locked -p solidcraft-kernel persistent_topology::tests`: 4 tests: synthetic merge/sticky ambiguity, real two-box glue, stale operand history, and distinct versus duplicate edge predecessors.
- `cargo fmt --all -- --check`, `cargo check --all-targets --locked`,
  `cargo clippy --all-targets --locked -- -D warnings`,
  `cargo test --all-targets --locked` and Windows UI end-to-end before merge.
- この環境に cargo/rustc/rustfmt がなく、直接 GitHub clone は DNS 解決失敗。
  実行済みテスト・fmt・Clippy・実機結果はない。GitHub exact head CI を確認する。
- 通常の Boolean/Fillet 等の一般 vertex 由来は現 history には含まれない。
  同じ immutable native vertex ID の正の証拠がある場合だけ継承し、
  再構築された頂点は未確認。一般頂点の生成・分割・消滅を断定しない。
- 複数結果／複数オブジェクトの lineage 転送、一般再生成の semantic roles、
  GUI picker、拘束・寸法、MCP、通常 .morph の scene codec と Undo の接続、
  Windows 実機は未完了。実際の二箱接合 fixture を追加したが実行結果は未確認。
  既存の `History` の正確性に依存し、根拠のない操作は拒否する。
  #1052 の完了条件を全て満たしたとは主張せず、Issueを閉じない。
