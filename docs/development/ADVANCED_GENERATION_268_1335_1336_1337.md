# 先進数学・信号・再帰形状の独立監査 (#268, #1335, #1336, #1337)

基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。この変更は部分実装であり、Issue の完了を意味しない。

## 既存実装との調整

- [#1173](https://github.com/07egta/NODES/pull/1173) の実差分（scientific/extensions/math.rs、scientific.rs、model.rs、scientific_design_nodes.rs）を確認した。逆伝播、前進二階微分、Jacobian、最大4階テンソル軸縮約、線形の適応 RK4、固定端1D熱方程式は同PRの担当。一般の非線形ODE/PDE、汎用前進AD、テンソル分解、単位伝播は未完了。未マージのため本PRでは登録・実装を重複させず、別の解析fixtureを明示的に ignore して追加する。
- [#1279](https://github.com/07egta/NODES/pull/1279)、[#1281](https://github.com/07egta/NODES/pull/1281)、[#1291](https://github.com/07egta/NODES/pull/1291)、[#974](https://github.com/07egta/NODES/pull/974) の概要を確認。共有Maths・行列・式評価・Data Tree・保存codecには変更なし。PR検索は非網羅。
- main の math_nodes.rs の FourierMagnitude は最大512点、全周波数、無正規化の DFT。保存済みノードを変更せず、別の音声用の片側振幅FFTを追加。
- [#256](https://github.com/07egta/NODES/pull/256) の field_nodes.rs 実差分と現行コードを確認。固定規則 F → F[+F]F[-F]F を維持し、全展開文字列ではなく深さ優先の遅延展開に変更。出力順序、角度、辺長、既存パラメータは不変。最大5段、3125線分、51 pending tokens（出力メモリは別）。展開中の各操作で停止確認する。Koch/Hilbert/Sierpinskiの既存実装は置換しない。

## 独立Rust API

`nodes::advanced_generation` に以下を追加（依存追加なし）。

| API | 単位・契約・上限 |
|---|---|
| audio::read_wave / parse_wave | ローカルストリーム / バイト列。整数PCM RIFF/WAVEのみ。8/16/24/32 bit、1～8ch、8000～192000 Hz。16 MiB、1048576フレーム、1024チャンク。チャンク長、padding、block align、byte rate、重複を検査。チャンネル平均、振幅 [-1,1]。外部通信なし。 |
| Pcm::resample | 元サンプル時刻区間の線形補間。端点の外挿なし。縮小時の理想ローパス・アンチエイリアス処理ではない。出力フレーム上限を確保前に検査。 |
| Pcm::window_rms | 完全窓のみ、hop 1～window、最大16384窓・8388608積和。無音は0。 |
| audio::fft_magnitudes / band_rms | radix-2 FFT（2～16384点、O(N log N)）。矩形窓、片側振幅、DC/Nyquistは1/N、他は2/N。帯域RMSはParsevalの重み付き和。周波数Hz。非整数周期では漏れが生じる。 |
| audio::feature_curve | 値列をX=番号×間隔、Y=値×高さ、Z=0の開曲線へ。最大16384点、既存座標上限。 |
| geometry4d::tesseract / simplex4 | 原点中心、辺長0.001～1000000 mm。超立方体16頂点32辺、正4単体5頂点10辺。 |
| geometry4d::rotate4 / Wire4::project | XY,XZ,XW,YZ,YW,ZW の順、ラジアン。座標上限1e9、角度絶対値1000回転まで。正投影又は視点W=d、画像面W=0の透視。視点面、背面、近接特異点は拒否。辺ID維持。 |
| ProjectedWire::curves | 完全に潰れた辺のみ省く。collapsed_edgesで明示、重複辺の溶接なし。長さ・角度・立体の保存を保証しない。 |
| fractal::mandelbulb_sample / mesh | power=8、bailout=2、1～32反復。Escaped の距離は推定、NotEscaped は有限反復内に逃げなかったという意味のみ。既存implicit::mesh_fieldに±1占有代理場を渡す。半幅2×尺度、分解能8～48、尺度0.1～100 mm。メッシュ収束・閉鎖性・厳密SDFは未保証。 |

音声データは権利を有するローカル素材に限定。fixtureは合成信号のみ。浮動小数点は同一実行環境内の決定性を対象とし、OS間のビット一致は主張しない。停止は協調的で、ブロッキングI/Oそのものを中断しない。

## 独立検証

```sh
cargo test --locked --test advanced_generation_contracts
# #1173 の成果を統合したブランチでのみ実行（存在しない場合は失敗する）
cargo test --locked --test advanced_generation_contracts independent_ad_tensor_ode_heat_oracles_for_1173 -- --ignored
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
```

解析値: 6平面回転、16/32・5/10、正投影で8辺退化、透視 (3,6,9,5), d=20 → (4,8,12)、2周波合成 (0.5,0.25)、無音/DC/Nyquist、整数WAVの符号と平均、線形補間、Koch深さ3で192辺・長さ64、L-system深さ1で5本の既知端点、Mandelbulbの原点・bailout外の距離推定と近似メッシュ。#1173用の別fixtureは sin(x*y) の Hessian、2×3テンソル軸和、調和振動子、熱拡散の2ステップ。

## 未達

- 追加APIはRustライブラリから利用できる。大量の同時作業が同一NodeKind末尾を変更しているため、新規GUIノード・ファイルピッカー・グラフ内音声入力・新規形状の.morph契約・CAD出力の一貫した統合はこのDraftの範囲外。Kochと既存L-systemのグラフ保存再読込のみfixture対象。
- #1173 は未統合。数学の本体・単位検証・Jacobian追加fixture・一般ODE/PDEは未完了。
- 任意のL-system文法・seed付き確率規則、4D超平面断面、アンチエイリアス、WAV圧縮形式、距離推定の証明、実機Windows、CPU時間・メモリの実測は未達。既存ノードはそのまま使用できる。
- ローカルにはRust/CargoとGitネットワークがないため、ネイティブコンパイル・テスト・fmt・clippyは実行できなかった。対象head SHAのGitHub Actionsを確認する。成功未確認の項目は合格と扱わない。

## 4Dノード (#1336 の追記)

上の「未達」のうち、4D超平面断面とGUIノードは次で追加した。ノードは「4D形状の辺」(`geometry4d_wire`) と「4D超平面断面」(`geometry4d_section`)。

- 形: 超立方体 (16/32/24/8)、5胞体 (5/10/10/5)、16胞体 (8/24/32/16)、24胞体 (24/96/96/24)。数は頂点/辺/面/胞で、V-E+F-C=0。
- 投影: 正投影、透視（視点面・背面は拒否）、ステレオ（`1-w/r < 0.001` は拒否。辺は24分割の弧）。
- 断面: 超平面から辺長の1e-6以内の頂点は超平面上とみなす。外向きの閉じた三角形メッシュ。点・辺・面だけの接触は空。
- 例: `examples/tesseract-4d.morph`。辺のパイプは重なったままで、ブーリアン結合はしない。
