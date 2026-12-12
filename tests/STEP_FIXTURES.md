# STEP 単体テスト用フィクスチャ

`crates/sc-kernel/src/step_in/tests.rs` の次の 2 テストが参照する STEP ファイルです。

- `step_conformance_parts_read_back_their_exact_shape`（17 ファイル）
- `a_rim_that_runs_back_and_forth_imports_whole`（1 ファイル）

非圧縮では合計 1,169,755 bytes になるため、リポジトリを 1 MB 以上増やさないよう
gzip (`.step.gz`) で保存しています。テストは `flate2` で展開し、非圧縮テキストに対して
従来と同じ検証（体積・バウンディングボックス・面数・警告）を行います。アサーションは
変更していません。

## 出典とライセンス

### `tests/step-conformance/*.step.gz`（17 ファイル）

- 生成元: [dan335/step-conformance](https://github.com/dan335/step-conformance) の
  `corpus/generated`、コミット `96f30bb`。
- ライセンス: **CC0 1.0**（upstream の `tests/step-conformance/README.md` に
  “The corpus is dedicated to the public domain under CC0 1.0.” と明記）。
- 取得元: [tangency-labs/solidcraft](https://github.com/tangency-labs/solidcraft) の
  `tests/step-conformance/`、コミット
  [`1c8bc698015bd6cd3194c3b1fdff1db7d6cf8570`](https://github.com/tangency-labs/solidcraft/tree/1c8bc698015bd6cd3194c3b1fdff1db7d6cf8570/tests/step-conformance)
  （2026-12-10 取得）。
- 取得した全ファイルは upstream と非圧縮でバイト単位一致（改行は LF）です。

### `tests/step-regressions/rod_doubled_edge.step.gz`

- 生成元: SolidCraft。upstream の `tests/step-regressions/README.md` によれば
  SolidCraft main `edf57cec` で #4598 の公開コマンド（φ20×60 の rod、φ10 のクロスボアを
  15 深さでカット、rod を 100 mm 移動して書き出し）で生成されたものです。
- ライセンス: **MIT OR Apache-2.0**、© SolidCraft contributors
  （[SolidCraft のライセンス](https://github.com/tangency-labs/solidcraft#license)）。
- 取得元: 上記と同じ SolidCraft コミット
  [`1c8bc698015bd6cd3194c3b1fdff1db7d6cf8570`](https://github.com/tangency-labs/solidcraft/blob/1c8bc698015bd6cd3194c3b1fdff1db7d6cf8570/tests/step-regressions/rod_doubled_edge.step)
  （2026-12-10 取得）。

NODES 側では改行を LF に統一し、`gzip.compress(data, compresslevel=9, mtime=0)` で
圧縮しただけです。STEP のテキスト内容は変更していません。

## ファイル一覧と非圧縮データの SHA-256

gzip 後の合計は **239,156 bytes**、非圧縮の合計は **1,169,755 bytes** です。

| 非圧縮ファイル | bytes | SHA-256 | `.gz` bytes |
|---|---:|---|---:|
| `tests/step-conformance/cone_point.step` | 2383 | `07be0c07b42cb692d03ad9a3c5bd38c9ee9ced3a899c1e8b59f53e0b3178b0e8` | 987 |
| `tests/step-conformance/cone_point_vertex.step` | 2527 | `a952a998d0fe1dbdfa4da900b3e229e9864eb5ca02a552f136cf822b685b9e42` | 1026 |
| `tests/step-conformance/cylinder.step` | 3027 | `5ec37083aef5c8b05de9fe0c548a90e1c5fa64d4d23ff696f37e5fe4128e8a43` | 1111 |
| `tests/step-conformance/cylinder_inch.step` | 3346 | `2a8a3e44c64e43aafbd122955af19aa79362e97906b749bedf1fa5ed198ed089` | 1211 |
| `tests/step-conformance/cylinder_nurbs.step` | 5904 | `d1a011ba229565bead107f2e3c78749b25ef2388d5d1246bf758a8408530c78b` | 1550 |
| `tests/step-conformance/cylinder_placed.step` | 4314 | `6effb82d49d344c23b5b0469bcfaeaf0ff0a44999b3bc73025a9ff1615b51163` | 1417 |
| `tests/step-conformance/cylinder_seam.step` | 3223 | `2be5e89a005285089286621fccb58ff9bdea26ab28810166dd34a88c5557d514` | 1164 |
| `tests/step-conformance/cylinder_twice.step` | 4733 | `ac7c6593181a62d9ba61af0d216c9530b5f9aee12ca2275e4feffcfd3ccd5870` | 1442 |
| `tests/step-conformance/dome.step` | 2385 | `daa11c88896faaa4bdc49470f1dc36acb41565642ff68469d75ef0cf69f70af8` | 986 |
| `tests/step-conformance/dome_nurbs.step` | 5487 | `eb721f2eea85cb6ada02ae20ba85209990b8e393e2111fbf6adc3b78f1c66726` | 1458 |
| `tests/step-conformance/far_cylinder.step` | 3072 | `49c6f22df0c75294743a06c0a1791d762ca89ba99e630af073f9e97c38a1ca4e` | 1122 |
| `tests/step-conformance/grooved_shaft.step` | 783066 | `c44941d19c2790a5a7a1a447d919f94a46d92a946929fc2bdd91dda89af05465` | 134521 |
| `tests/step-conformance/plate_100_holes.step` | 159979 | `6fef1f4c398053de3d6b4c92f4855faac69f33675d7821b190902c8dcc90b584` | 30252 |
| `tests/step-conformance/sheet_disc.step` | 3043 | `228c59438bb0d319c6ada3c78ca8d9ef389ce3432673c6a80fb6d3311bdf9ae9` | 1114 |
| `tests/step-conformance/tiny_pin.step` | 3024 | `a33828f963d8d6cada301e01847c8969026dd2bce416082822bf42cbc372f145` | 1111 |
| `tests/step-conformance/torus_ring_nurbs.step` | 8297 | `3ad6759aadcd332a7780182d28a6fb888a6dd35238f6cbefa2193d4db4ab7e9d` | 1874 |
| `tests/step-conformance/washer.step` | 4154 | `6b3b99ee4a5c82ea8183475e5b734a4a29d41a663b02ebea17d7e257fbe1481d` | 1339 |
| `tests/step-regressions/rod_doubled_edge.step` | 167791 | `004e6227ed4cbae2666331f4e1b694de7c80bfca0d062806a3f032586d5f109c` | 55471 |

## 再検証

```sh
python - <<'PY'
import gzip, hashlib, pathlib
for p in sorted(pathlib.Path("tests").glob("step-*/*.step.gz")):
    text = gzip.decompress(p.read_bytes())
    print(p, len(text), hashlib.sha256(text).hexdigest())
PY
```
