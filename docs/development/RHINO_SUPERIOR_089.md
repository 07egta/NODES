# RHINO SUPERIOR Ω089 — 保存と復旧

基点: ab17547975373da0faecff34fb2eb3cfb9d5b12a (main, 2026-11-29 JST).
担当: 保存の失敗安全性、手動保存のバックアップ。Rustのみ、依存追加なし。
#202 の multi-output migration、#183 の file picker には手を加えない。
AGENTS.md / CONTRIBUTING.md / Cargo.toml / NODE_COVERAGE.md / ROADMAP.md / STATUS.md / ARCHITECTURE.md を確認。
STATUS は過去の証拠を含むので、現在の実装は基点の src/persistence.rs / src/cluster.rs / src/app.rs / src/project_diff.rs で確認した。
現行: v1 のみ、8 MiB project limit、unknown field/version 拒否、同一ディレクトリ staging + flush + sync + rename、64 snapshot history、signed-zero parameter comparison。
GUIは20秒間隔で単一 recovery.morph を更新する。複数プロセスで上書きし得る。正常保存後にも古い復旧ファイルが残る。
既存原子保存は非通常ファイルや読み取り専用の宛先を明示拒否せず、Unixのrenameはファイル自身の書込み権限を必要としない場合がある。
第一単位: 保存先の安全確認、手動保存時の直前版バックアップ、失敗時の元ファイル保持。schema変更なし。
次単位: 復旧ファイルの所有権/複数候補、開いた時点の原本revisionと衝突検出、未知ノードとmigration（#202と調整）、history memory budget/delta。
参照 (実装の複製なし):
- https://docs.mcneel.com/rhino/8/help/en-us/options/files.htm — Rhino 8: backup/lockの公開挙動。
- https://docs.mcneel.com/rhino/9/help/en-us/commands/save.htm — Rhino 9: autosave/recoveryの公開挙動。
- https://doc.rust-lang.org/std/fs/fn.symlink_metadata.html — linkを辿らない確認。
- https://doc.rust-lang.org/stable/std/fs/fn.rename.html — OS別置換の契約。
比較は仕様のみ。Rhino/GH実機や電源断試験、速度計測は未実施。
ローカル cargo/rustcなし、直接GitはDNS失敗。GitHub connector経由でドラフトPRと実装を保存し、Check CIを最初のコンパイルゲートとする。
