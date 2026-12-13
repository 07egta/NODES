# NODES coverage-guided fuzzing (#1385)

基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。製品依存、保存形式、通常CIを変更しない独立開発用workspace。既存 #1209（v1の決定的mutation）、#1213（panic監査）、#1208（数値境界）とSolidCraftのseeded Boolean fuzzは置換しない。未マージの修正はこの基準に含まれない。

## 対象
| Target | 実際のAPI / 検査 |
| --- | --- |
| morph | v1 decode・validate・encode/reopen、v2 PortProject decode・validate・encode/reopen |
| morphpart | import_part / 成功時graph検証、失敗時不変 |
| ghx | inspect・convert、成功したgraphの検証 |
| stl | ASCII/binary mesh reader、有限座標・index・要素上限 |
| rhino | 3DM mesh/B-rep scene parser（外部Rhinoは起動しない） |
| step | UTF-8 STEP document import（ファイルや外部CADは起動しない） |
| graph_request | JSON parser、許可された編集・失敗時rollback |
| graph_edit | 最大32回の2操作transaction、存在しないID・wire・非有限値 |
| data_tree | パス深さ・疎/重複/空枝・flatten/reverse・graft/simplify/shift/partition・cross |
| geometry | orient2d/incircle2d/orient3d、有限性と符号反転 |
| numeric | 任意のIEEE754入力と式のAST/IR bit・error一致 |
| multi_port | X/Y/Z独立出力・接続失敗時不変・保存再読込・評価値oracle |

`pipeline_probe` は意図したpanicの検出を確認するnegative controlであり、製品欠陥件数には数えない。任意ファイルの読み書き、外部ソフトの実行、未知の作品グラフの評価、ネットワークアクセスはターゲットから行わない。既存製品API内のキャッシュ/依存実装はそのまま検査対象。

## 再現手順（Linux x86-64、Windowsは通常回帰を利用）
cargo-fuzz 0.13.2、libfuzzer-sys 0.4.13、nightly-2026-12-01を固定。ビルド用にC++/clangと通常Linux CIの依存ライブラリが必要。

```sh
rustup toolchain install nightly-2026-12-01 --profile minimal --component rustfmt
export RUSTUP_TOOLCHAIN=nightly-2026-12-01
cargo install cargo-fuzz --version 0.13.2 --locked
cp Cargo.lock fuzz/Cargo.lock
cargo metadata --manifest-path fuzz/Cargo.toml --format-version 1 > /tmp/nodes-fuzz-metadata.json
cargo metadata --manifest-path fuzz/Cargo.toml --locked --format-version 1 >/dev/null
cargo fuzz build
python3 fuzz/campaign.py --self-test
python3 fuzz/campaign.py --seconds 15 --seed 1385
python3 fuzz/campaign.py --seconds 600 --seed 1385 --output fuzz/campaign-long
```

1ターゲットのみなら `--target numeric`。既存結果の上書きは禁止し、別のoutputを使用する。CIはPRのhead SHAを明示checkoutして短時間smokeを実施。専用ブランチ `qa/issue-1385-coverage-fuzz` のpushのみ長時間campaignを起動し、PR smokeとは別のconcurrency groupにする。workflow_dispatchは120/600秒も選択できる（workflowのdefault branch登録後に利用可能）。標準 `cargo test --locked --test fuzz_replay_1385` はnightly/libFuzzerなしで動作する設計。WindowsでのASan fuzzは未検証。Linux/Windowsの通常Checkは維持。

## 予算と証跡
- seed固定、最大入力64 KiB、単一process、ASan（cargo-fuzz default）、入力ごと5秒、RSS 2048 MiB、単一malloc 512 MiB。外側のprocess group deadlineは各targetの予算+90秒。RSS監視はサンプリングであり、厳密な全allocation計測やOS全体メモリ上限ではない。ASanの仮想アドレス量と実RSSを混同しない。
- 15秒 x 12のPR smoke（計180秒のfuzz予算）、専用ブランチpushの600秒 x 12（計7200秒のfuzz予算）と120秒/600秒 x 12の手動campaign。ビルド・seed処理・最小化を含む壁時間は別。
- `environment.json` (SHA/環境/予算)、`seeds.json` (SHA-256/出典/サイズ)、各targetのlog・result.json・corpus・artifacts、summary.jsonを保存。coverageはlibFuzzerのcov/ft値であり行coverage率ではない。終了コード0だけでなくDONE/非ゼロcov・ft・実行件数・peak RSSを要求。`failure_kinds` にpanic/ASan/timeout/OOM/不完全な統計等を分類する。エラー・外側timeout・統計欠落は失敗扱い。時間ベースの実行件数やスレッド依存の完全決定性は保証しない。
- corpusは自作の最小seed、既存repo fixture/exampleのみ。同一byte列をSHA-256で重複排除し、元の出典は残す。既存3DM/STEPの由来は各fixture/testの注記を参照。外部データは取得しない。
- ASan/timeout/OOM/崩れたoracleは非ゼロ終了とartifact、raw logに残す。ホストkill等でartifactが生成されない場合も未完了を明示。最初のcrash artifactのtminを最大60秒試行、成功未確認なら原本を維持。byte同一重複排除は同一原因の証明ではない。

## 失敗の取り扱い
```sh
# A は保存された実際の入力ファイル、T は対象名
cargo fuzz run "$T" "$A" -- -runs=1 -seed=1385 -timeout=5 -rss_limit_mb=2048 -malloc_limit_mb=512
cargo fuzz tmin "$T" "$A" -- -runs=1000 -timeout=5 -rss_limit_mb=2048 -malloc_limit_mb=512
# 必要なら隔離したcorpusをfuzz/corpus/Tにコピーしてからcoverage基準で削減
cargo fuzz cmin "$T"
# 別途LLVM source coverage（nightly llvm-tools-previewが必要）
cargo fuzz coverage "$T" fuzz/corpus/"$T"
```
原本とminimized候補を別々に保存し、同一のassert/panic/stack signatureまたはresource逸脱を再現してから `tests/fixtures/` に内容を確認して追加。通常回帰 `tests/fuzz_replay_1385.rs` に明示oracleを加える。既存の正常fixtureが誤検出される場合は製品バグと区別しoracleを修正する。最小化未成功を成功扱いしない。

## 依存・ライセンス・残件
- cargo-fuzzはMIT OR Apache-2.0、libfuzzer-sysのRust wrapperは同様、同梱libFuzzerについて配布元READMEはNCSAと記載。出典: https://docs.rs/crate/cargo-fuzz/0.13.2 、https://docs.rs/crate/libfuzzer-sys/0.4.13 。開発専用で製品に同梱しない。
- root workspaceのlocal patchを明示的に再設定。root lockをseedとして独立lockを解決し、CIで解決後lock・宣言license inventory・SHA256を保存し変更を検出する。fuzz lock自体はまだ生成/固定済みではないため初回resolveの完全再現性・全推移依存の実ライセンス監査は未完了。既存製品lockは変更しない。
- 任意長(64 KiB超〜各製品上限)・OBJ/3MF/IGES・すべての幾何カーネル/複数出力ノード・WindowsネイティブASan・長時間campaignは本初期段階の対象外または未実行。さらに広げる場合は個別targetとseed・実測を追加。
- この環境の直接GitはDNS失敗、Cargo/rustc未搭載。Rustのfmt/build/test/fuzzをローカルで実行したとは記録しない。PRのhead CIを確認し、合格/未完了/失敗を区別する。Issueは閉じずDraftのまま。

ローカルで実行したドライバー単体検証および独立LLVM/libFuzzerの実測値は [LOCAL_DRIVER_EVIDENCE.md](LOCAL_DRIVER_EVIDENCE.md) を参照。製品のRust Fuzz結果とは区別する。
