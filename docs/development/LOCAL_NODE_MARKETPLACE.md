# Local Node Marketplace (#267, #408)

着手記録: 2026-12-07、main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`。
既存 #97 の .nodespkg を再利用。#1107 の Rust SDK、#1121 の function graph は別担当。#669 は main に統合済みで、旧 ID と演算は維持する。
対象: node_package の子モジュール、専用 CLI、既存 package テスト、開発資料、既存 lock にある SHA-256 の直接利用。評価器、GPU、codec、NodeKind、SDK 本体は変更しない。
検証: ローカルに cargo/rustfmt がなく GitHub への直接 DNS も失敗。GitHub connector で保存し、CI 未確認のままマージしない。
