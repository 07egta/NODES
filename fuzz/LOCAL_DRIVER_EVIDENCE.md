# Local driver evidence — #1385

基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。ローカルはLinux x86-64、Python 3、Clang 17 + LLVM libFuzzer/ASan。GitHub直接clone/ls-remoteはDNS失敗し、rustc/Cargo/rustfmtは存在しない。

## 実行済み
- GitHub取得時の campaign.py blob `9c79f14fb56fd88ed80f59669ccecd381d295e77` とローカル git hash-object 一致。
- `python3 fuzz/campaign.py --self-test`: 旧版3/3、failure classification追加後4/4成功。更新後のローカルblob `f0b1c0d41859de8aaa2301cc034c4288a848d522`。
- 12 targetの生成seedサイズを検査。
- 独立した小さいCのテスト専用targetを `clang -fsanitize=fuzzer,address` でビルドし、同じdriverのexecute/inspect_log/artifact_inventoryで実行。NODES Rust本体ではない。seed 1385、最大32 bytes、正常系1秒のfuzz予算。意図的abort系は既知16 bytesのseedを渡した。

| 指標 | 正常control | 意図的abort control |
| --- | ---: | ---: |
| exit code | 0 | 77 |
| executed units | 2281162 | 2 |
| cov / ft | 6 / 6 | 完了統計なし |
| peak RSS (libFuzzer MB) | 138 | 94 |
| wall seconds | 2.221 | 未記録 |
| crash artifact | 0 | 1 |

abort input: ASCII `nodes-fuzz-probe` (16 bytes), SHA-256 `8eaa6c81377b6a40e55cfd15bb54f4ce1ad0070a83654ea7db55bdca81298bfc`。libFuzzer名 `crash-4c40849765196dcdf0746c69abbf596738bf50c8`。既知の意図的abortであり、NODESの障害ではない。更新したclassifyで正常系は分類なし、abort系はcrash/fuzzer_error/incomplete_statisticsを検出。最小化の成功は未検証。

## 未実行
Rustのcompile/fmt/test、NODES全targetのinstrumented実行、Rust panic probe、600秒/target campaign、実製品クラッシュの最小化、Windows ASan。GitHub Actionsの該当head SHA結果で別途確認する。実行していない項目を合格にしない。
