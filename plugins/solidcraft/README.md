# SolidCraft 用プラグイン

| プラグイン | できること |
|---|---|
| [NODES for SolidCraft](nodes-for-solidcraft/README.md) | ノードグラフを設計に保存し、SolidCraft の履歴として形を作る |
| NODES3D パターン（このページ） | 穴あき板・彫り込み・浮き彫りの模様を作る |

NODES for SolidCraft の組み立ては、下の「組み立て方」のコマンドの最後に `-- nodes-for-solidcraft` を付けます。
グラフをノード図で編集する版は `-- nodes-for-solidcraft --canvas` で、`dist/nodes-for-solidcraft-canvas.zip` ができます。

## NODES3D パターン

NODES3D のノードグラフで模様を計算し、[SolidCraft](https://github.com/tangency-labs/solidcraft) の
穴あき板・彫り込み・浮き彫りにするプラグインです。模様の計算には、NODES3D 本体と同じ計算エンジンを
そのまま WebAssembly にして使います。

![SolidCraft で作った例。上段: 六角の板、ボロノイの円板、麻の葉の浮き彫り。下段: 面に彫った七宝、面にあけたひまわりの穴、自分のグラフから作った板](images/patterns.png)

## できること

**模様を作る** — 10 種類の模様から選びます。

| 線で区切る模様 | 丸の模様 |
|---|---|
| 六角・三角・ボロノイ・ペンローズ・麻の葉・七宝・トルシェ | ひまわり・放射・大小の丸 |

- 作る場所: 新しい板（長方形・円）、または選んだ平らな面（面の穴も避けます）
- 仕上げ: 貫通、へこませる、盛り上げる、スケッチだけ
- 端のます: 余白で切りそろえる、またははみ出すますを省く
- 丸や七宝は、折れ線ではなく本物の円・円弧になります

**自分のグラフから作る** — NODES3D で作った作品 (`.morph`) を読み、「出力」につないだ平らな曲線を模様にします。
線に太さを付ける使い方と、閉じた曲線の中を抜く使い方があります。

## 入れ方

1. SolidCraft で **Preferences › Plugins › Install plugin…** を開き、`nodes3d-patterns.zip` を選びます。
2. 確認画面で **Install** を押します。
3. Model タブの Plugins、または Plugins メニューに 2 つのボタンが出ます。

確認画面に出る `file` の許可は、模様をまとめてスケッチへ入れる `sketch.insert_svg` に必要なものです。
プラグインが利用者のファイルを開くのは、「自分のグラフから作る」で選んだフォルダーの作品だけです。
ネットワークは使いません。

## 組み立て方

Rust と WebAssembly のターゲットがあれば、1 つのコマンドでできます。

```sh
rustup target add wasm32-unknown-unknown
cargo run --release --manifest-path plugins/solidcraft/pack/Cargo.toml
```

`plugins/solidcraft/dist/nodes3d-patterns.zip` ができます。計算エンジンを丸ごと最適化するため、
最初は 10 分ほどかかります。

## 確かめ方

```sh
# 計算と、SolidCraft へ送る命令（SolidCraft は不要）
cargo test --manifest-path plugins/solidcraft/nodes3d-patterns-src/Cargo.toml
# 実際の SolidCraft で動かす（組み立てた後）
solidcraft-cli plugin check plugins/solidcraft/nodes3d-patterns
solidcraft-cli plugin test plugins/solidcraft/nodes3d-patterns --require-cases
```

## 中身

| 場所 | 役目 |
|---|---|
| `nodes3d-patterns/` | 配るパッケージ。画面の定義 (`plugin.json`)、アイコン、SolidCraft で動かす試験 |
| `nodes3d-patterns-src/presets/` | 同梱の模様。NODES3D で開いて編集できる `.morph` |
| `nodes3d-patterns-src/src/` | グラフの評価 (`graph`, `pattern`)、2D 演算 (`region`)、円弧への変換 (`fit`)、SolidCraft への命令 (`run`) |
| `nodes3d-patterns-src/wit/plugin.wit` | SolidCraft のプラグイン用インターフェース（SolidCraft から複製、MIT OR Apache-2.0） |
| `pack/` | 組み立て用の道具 |

## 限り

- 細かすぎる模様は、作れる大きさを示して止まります（新しい板は側面 6,000、面への加工は 2,400 まで）。
- 三角・麻の葉・七宝は 1 方向に 32 個まで、ボロノイは 240 個までです。
- 貫通で浮いてしまう部分（輪の中の島など）は取り除き、その数を知らせます。
- プレビューでは円弧を粗く描きます。輪郭が 235 を超えるときは、中心に近い部分の線だけを見せます。
- 剛体の落下ノードは使えません。物理エンジンを含めると、SolidCraft の上限 16 MiB を超えるためです。
