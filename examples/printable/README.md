# 小型デスクトークン — 3Dプリント用完成作品fixture

- 入力: [desk-token-24x18x6.morph](desk-token-24x18x6.morph)（NODES3D schema v1）
- 使用する現行main機能: `box` → `output`、既存 `nodes-cli export-stl`、既存 `import::parse_stl`
- 初期寸法: **24 × 18 × 6 mm**。中心はXY原点で、底面は Z=0。体積の解析値は **2592 mm³**。
- 仕様: 中実の角形デスクトークン。支持材不要を保証するものではない。表面に突起・穴・文字・ブーリアンを設けず、現行mainだけで確実に構成できる最小限の完成例。
- 単位: STLには単位メタデータがないため、スライサーで **mm** を指定。
- 印刷機種、フィラメント、積層方向、最小肉厚、収縮、サポート、スライサー設定、実際のベッド密着は未認証。

## 再現方法

```sh
cargo run --locked --bin nodes-cli -- validate examples/printable/desk-token-24x18x6.morph
cargo run --locked --bin nodes-cli -- evaluate examples/printable/desk-token-24x18x6.morph
cargo run --locked --bin nodes-cli -- export-stl examples/printable/desk-token-24x18x6.morph desk-token.stl
cargo test --locked --test printable_finished_token
```

STLは出力コマンドが生成するため、リポジトリ内に手製STLを正解として置かない。テストは出力ファイルの存在（バイト読込）、binary STLの84バイトヘッダー＋12面、既存パーサーでの再読込、18辺の二面共有と逆向き有向辺、閉鎖性、境界寸法、符号付き体積、入力作品不変性を確認する。

**印刷は未実施**。このテストは形状のデジタル整合性のみを確認し、STLの外部スライサー取込、印刷成功、造形品質、実寸精度を保証しない。スライサー連携、製造最適化、各形式codecには変更を加えない。
