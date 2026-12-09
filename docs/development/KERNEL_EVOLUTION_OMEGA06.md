# KERNEL Ω06: 厳格なブーリアン受理（`boolean_strict`）

元 PR #291 の再構成。現在の main（Ω92 の `boolean_checked` 入り）に重ならない部分だけを移した。

## 入ったもの
- `boolean_checked::boolean_strict`: 形を動かす再試行（ToolNudge / UnverifiedShortcut / CoplanarSeparation / CommonBore / GrownBoss）を使った結果を受け付けない。既存の `boolean_checked` は変更なし。
- `boolean_guard::check_strict`: 結果の外形が演算前の外形に収まるか、結果の境界が入力のどちらかの境界の近くにあるか、和で工具側の露出面が消えていないかを調べる。サンプルによる棄却検査であり、正しさの証明ではない。
- 回帰テスト: 独立した解析解（直方体の体積）での受理テスト、空・中断で本体を返さない契約、境界付近の走査（`--ignored`）。

## 見送ったもの
- アプリのブーリアンノードを strict 経由にし、ファセット表示の代替を消す変更。今動いている交差円柱などの結果を拒否する恐れがあり、実機の比較なしには切り替えない。
- 他社カーネルの比較表（コードの流用なし。必要になった時点で出典つきで別に書く）。

## 確認コマンド
```sh
cargo test -p solidcraft-kernel omega06_tests
cargo test --test omega06_strict_boolean
cargo test --release --test omega06_strict_boolean strict_contact_campaign -- --ignored --nocapture
```
