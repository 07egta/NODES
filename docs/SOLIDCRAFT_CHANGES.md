# SolidCraft から取り込んだコードの変更記録

NODES は厳密 NURBS / B-rep / T-spline のために、SolidCraft（MIT OR Apache-2.0、
https://github.com/tangency-labs/solidcraft）の幾何カーネルを取り込んでいます。
取り込み元は [melt3D の `7f18150`](https://github.com/07egta/melt3D/tree/7f18150bdcc156944fee71617705d66213757dab) の SolidCraft 0.26.0 です。
NODES の [取り込みコミット `1fe143b`](https://github.com/07egta/NODES/commit/1fe143bcf9e745f3d12ade83ea7a790d9ac83a6c)
とファイルのハッシュを照合し、対応する `crates/geom`・`crates/kernel` のソースおよび
下表の vendor ディレクトリが一致することを確認しました。
ライセンス本文は各フォルダに残し、第三者表示は [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) にあります。

方針: **そのまま使わず、NODES で使いやすく直す。** 直接の改造は最小限にし（上流の修正を後で
取り込みやすくするため）、使いやすさの改良は NODES 側の `src/kernel_bridge.rs` と
ノード層（既定値・日本語エラー・入力の自動補完）で行います。カーネル本体に手を入れた場合は
必ずこの表に 1 行追加してください。

Forms の独立実装（上流コード・UI の取り込みなし）については、[周期ケージの監査](development/FORMS_PERIODIC_CAGES_1054_724.md) を参照してください。

## 取り込んだもの

| NODES の場所 | 取り込み元 | 備考 |
|---|---|---|
| `crates/sc-geom` | `crates/geom` | NURBS 曲線・曲面、B-spline、T-spline（T-mesh、局所細分、NURBS 抽出）、テッセレーション計画、メッシュ |
| `crates/sc-kernel` | `crates/kernel` | B-rep 立体、押し出し・回転・ロフト・スイープ、ブーリアン、フィレット・面取り、シェル、STEP 入出力、T-spline シート |
| `crates/sc-sketch` | `crates/sketch` | 2D スケッチ、拘束ソルバー、寸法、閉じた領域（プロファイル）の検出。文字の組版とフォントは取り除いた（下の表） |
| `vendor/truck-*`, `vendor/matext4cgmath` | `vendor/` | SolidCraft が修正した truck。変更点は `vendor/README.md`（上流の記録をそのまま保存） |

取り込まなかったもの: `crates/io`（`doc` と cadmpeg に依存するため。STEP は kernel に含まれる）、

UI・描画系（egui 0.36 / wgpu。NODES は egui 0.33 なので一切取り込まない）。

## 変更一覧

| 日付 | ファイル | 変更 | 理由 |
|---|---|---|---|
| 2026-12-14 | `crates/sc-kernel/src/measure/exact_volume.rs` | near-disjoint axial prism の support 分離証明に、頂点 XY 平均差に基づく候補方向を追加（任意方向の探索ではない）。候補は最大成分で正規化し、方向成分の絶対値を 1 以下に制限。既存 8 方向と併用 | 候補方向により 22.5°/11.25° の回転配置を exact volume で証明。既存の 2e-8 端点余裕と受理不等式は変更なし。数値結果は未検証 |
| 2026-12-15 | `crates/sc-kernel/src/{lib,tests}.rs` | `guard` が成功を返す直前にもキャンセルを確認し、取り消し後に成功した途中結果を `cancelled` エラーとして拒否する。本来のエラーと未キャンセル時の結果は変えず、共有キャッシュ用の `uncancellable` の完了は維持する。カーネルライブラリの単体回帰テストを追加 | 取り消し後に完了した `guard` の成功を後続処理やキャッシュが完全な結果として扱わないため。CI の `solidcraft-kernel --lib` で実行 |
| 2026-12-16 | `crates/sc-kernel/src/ops.rs` | `WorkingFrame::placed` が、向きを保つ相似変換（平行移動・回転・一様正スケール）を記録した回転面 Processor（球・円柱・円錐・トーラス等）も、作業フレームの変換と合成してプロファイルから再構築する。鏡映・負スケール・非一様スケール・せん断は従来の行列記録経路へフォールバックし、回帰テストを追加 | 変換済みの大きな回転面を入力時の巨大な姿勢のまま残さず、ベースラインと同じ作業サイズ経路でブーリアンするため。変換済み形状で工具ナッジへ落ちる 0.393 mm のずれを避ける。未変換・非相似変換・他演算の挙動は変えない |
| 2026-12-15 | `crates/sc-kernel/src/par.rs`, `vendor/truck-meshalgo/src/cancel.rs` ほか（`vendor/README.md`） | 取り消しの確認を持つ仕事の並列処理は、その仕事専用の rayon プール（使い終わったら次の仕事に再利用）で動かす（`truck_meshalgo::cancel::isolated`） | 共有プールでは、止めた仕事のスレッドが別の仕事の面を盗んで終わるまで戻れず（停止後最大約 0.5 秒）、新しい仕事は空きスレッドを待った（開始まで最大約 0.4 秒）ため。結果は変わらない |
| 2026-12-14 | `crates/sc-kernel/src/{watch,lib,par,body,ops,offset,heal,boolean_record}.rs`, `crates/sc-kernel/src/step_in/mod.rs`, `vendor/truck-meshalgo`, `vendor/truck-shapeops` | `watch::cancellable` と `watch::Cancel` を追加し、テッセレーション（面の三角形分割の途中を含む）とブーリアン（面の組・面の分割・交線ごと）の中で取り消しを確かめる。取り消し後の結果は捨て、本体のキャッシュにも残さない。truck 側の変更は `vendor/README.md` | パラメータ変更のあとも重いノードが数秒〜数十秒 CPU を使い続けたため。取り消しが無いときの結果はビット単位で同じ |
| 2026-12-07 | `crates/sc-geom/src/bvh{,_triangles,_tests}.rs` | 三角形専用 BVH の分割、探索、Refit、点・領域検索とベンチマーク | f64 と既存 API を維持し、依存を増やさず大規模メッシュを扱う |
| 2026-12-07 | `crates/sc-geom/src/mass_quadrature.rs` | 非トリムNURBSの求積格子で軸基底と局所同次制御格子を再利用 | 評価位置・加算順・許容誤差・細分規則を変えずに曲面偏導関数の重複計算を削減 |
| 2026-11-27 | `crates/sc-geom/Cargo.toml`, `crates/sc-kernel/Cargo.toml` | `workspace = true` の継承を明示値に置き換え、`publish = false`、`rust-version = "1.88"`。lint 設定は SolidCraft の workspace と同じ内容を各 crate に複写 | NODES の workspace は SolidCraft の workspace 定義を持たないため |
| 2026-11-27 | `crates/sc-kernel/Cargo.toml` | dev-dependencies（proptest、truck-meshalgo の `test-hooks`）を削除し、`crates/kernel/tests/` を取り込まない | NODES の CI はルート package のテストのみ実行し、ロックファイルを小さく保つため。カーネル自身の網羅テストは上流で実行される |
| 2026-11-27 | `crates/sc-*/rustfmt.toml` | SolidCraft の `rustfmt.toml`（max_width 150）を複写 | `cargo fmt --all -- --check` が上流の整形のまま通るように |
| 2026-11-27 | ルート `Cargo.toml` | `[workspace]`（members: `.`, `crates/sc-geom`, `crates/sc-kernel`、`vendor` を除外）と `[patch.crates-io]` で truck を `vendor/` に差し替え。`solidcraft-*` と truck は debug-assertions 無効 | SolidCraft と同じ構成。truck のデバッグ専用検査は正しい形状（シーム辺・閉じた辺）を拒否するため |

| 2026-11-29 | `Cargo.toml`, `crates/sc-geom/src/bspline.rs`, `crates/sc-kernel/src/fuzz.rs` | 通常の依存と geom/sketch の debug assertions を復帰し、Truck 系と kernel のみに暫定例外を限定。同次座標・添字・体積オラクルの検証を強化 | 無限大の重み、整数オーバーフロー、体積和のオーバーフローを正常値として扱わない。CI 検証が必要 |
| 2026-12-07 | `crates/sc-kernel/src/ops.rs` | 同じブーリアン演算の再試行で入力メッシュの Halton 点の内外判定を再利用。サンプル順・判定閾値・依存・ライセンスは変更なし | 候補ごとの重複判定を削減 |
| 2026-12-07 | `crates/sc-kernel/src/ops.rs` | 既定の不一致率に達した候補は、全サンプル数を分母にして検査を早期終了 | 棄却が確定した後のレイ判定を省く。判定閾値・依存・ライセンスは変更なし |
| 2026-12-07 | `crates/sc-geom/src/brep/solid_validation.rs`, `crates/sc-geom/src/brep.rs` | 読み取り専用の位相・平面トリム・交差候補診断を追加。未検証条件を明示 | 製造前検証で不正形状と未判定を区別。既存構造・修復・Boolean は変更しない |
| 2026-12-12 | `crates/sc-kernel/src/continuity.rs`, `continuity/adaptive.rs`, `lib.rs` | 面の投影・法線・法曲率評価を共通化。稜線別の候補位置の絞り込みと測定不能時のエラーを追加 | 集計値だけでなく、修正する稜線番号と位置を出すため。従来の等間隔測定は維持 |
| 2026-12-07 | `crates/sc-kernel/src/step_out.rs` | 平面境界の直線近似前にスプライン制御点の直線性を確認。累積した微小な折り返しの検出は別途対応 | 少数のサンプル点の間に隠れた湾曲を、直線境界として保存しないため |
| 2026-12-07 | `crates/sc-geom/src/fill_general.rs`, `fill_general_quality.rs`, `fill_general_tests.rs` | クラウン適用後の拘束点再評価、境界・内部の微分退化と折れ、非隣接のサンプル三角形の交差検査 | 変形前の合格結果を変形後に流用しない。近似検査であり厳密な自己交差証明ではない。依存・ライセンス変更なし。CI未確認 |
| 2026-12-07 | `crates/sc-kernel/src/{lib,ops,radial_bound}.rs` | 円筒の内周に近い貫通切削で、確実に外へ出る境界を含む候補を拒否 | 極薄い壁を無傷と誤判定しないため |
| 2026-12-07 | `crates/sc-kernel/src/native.rs`, `crates/sc-kernel/src/lib.rs`, `crates/sc-kernel/src/portable_brep_tests.rs` | 移植可能 B-rep（`solidcraft_geom::brep::Brep`）を検証済みアダプターで `Body` にする `from_portable_brep` を追加。シーム辺・閉じた辺・解析曲面・有理 NURBS をそのまま読む | Rhino 曲面 B-rep の取り込み (#261)。既存のネイティブ復号経路と同じアダプターを使い、別実装を増やさない。Bounded 辺範囲は移植可能 B-rep に無いため、元の曲線全体として扱う |
| 2026-12-07 | `crates/sc-kernel/src/step_out.rs` | スプライン制御点の並びに対し、最も進んだ位置を保持して累積する折り返しも検出 | 小さな後退が続く境界を、誤って一本の直線として保存しないため |
| 2026-12-08 | `crates/sc-geom/src/plane.rs` | 平面軸の無次元の角度退化判定を追加。既存の絶対長さ判定を保持 | ほぼ平行な軸が倍率だけで受理されることを防ぐ |
| 2026-12-07 | `crates/sc-geom/src/mesh.rs` | 三方向の内外判定で最初の二方向が一致した場合は三方向目を省略。方向や交差判定は変更なし | 多数決の答えを保ったまま不要なレイ交差計算を省く |

| 2026-12-06 | `crates/sc-kernel/src/surface_offset.rs`, `crates/sc-kernel/src/surface_offset/edge_fit.rs` | 曲面オフセット・厚み付けの近似境界曲線に有界な誤差サンプリングと再分割を追加 | 固定33点補間の検査漏れを減らし、許容差超過・非有限値を失敗として返す。連続誤差の証明ではない |

## 2026-11-28 の取り込み: `crates/sc-sketch`

| ファイル | 変更 | 理由 |
|---|---|---|
| `crates/sc-sketch/Cargo.toml` | workspace 継承を明示値に。依存から `harfrust`・`ttf-parser`・`unicode-bidi` を外す。example を外す | 文字組版は NODES のスケッチで使わない。依存とフォントファイル（Liberation Sans、OFL）を持ち込まないため |
| `src/text.rs` | 文字の形状を作る処理を削除し、保存形式に必要な `TextStyle` と `TextAlign` だけを残した | 文字リンクのあるスケッチ JSON も読めるように型は残す |
| `src/fonts.rs` | 削除 | 同上 |
| `src/lib.rs` | `fonts` と、文字関係の再公開（`text_geometry` など）を削除。ファイルを分けたテストモジュールの宣言を削除 | 同上。NODES の CI はルートのパッケージだけをテストするため |
| `src/*_tests.rs`, `src/tests.rs`, `tests/` | 削除。ただし `#[path]` で参照される 5 つのファイル（`decompose_tests.rs`、`link_identity_tests.rs`、`link_side_tests.rs`、`offset_topology_tests.rs`、`redundancy_tests.rs`）は残した | 同上 |

## ソースコード本体への変更

なし（2026-11-27 時点）。カーネルの規則（非テストコードで unwrap/expect/panic 禁止、
第三者カーネル呼び出しは `guard` で panic をエラー化）は上流のまま維持されています。
例外: vendor の truck は上流 truck のコードであり、内部に panic を含みます。NODES からは
必ず `solidcraft-kernel` の公開 API（`guard` 済み）経由で呼びます。

- 2026-11-28 (OMEGA 92): `crates/sc-kernel/src/boolean_guard.rs` の交差再試行検査を追加し、`boolean_checked.rs` と `lib.rs` に型付き保守的な検証 API を追加。メッシュ計測は棄却用の近似検査であり、精密幾何証明ではない。依存・ライセンス変更なし。

- 2026-11-29 (BUG ZERO Ω02): `crates/sc-geom/src/{vec,plane,aabb2,mesh,bspline}.rs` の極端な数値入力・空の外接箱・平面交差・同次座標・スプライン添字を保護。ルートの `tests/bug_zero_02_kernel_numeric.rs` に解析解・境界条件の回帰テストを追加。依存・ライセンス変更なし。

## NODES側の統合

- #1054/#724: [ハイブリッド変換と Forms 監査](development/HYBRID_SHAPE_1054.md) に上流の固定 SHA、ライセンス、互換性、既存ノードと未対応範囲を記録。上流コード・文章・UI・アイコンの新規取り込みは行わず、既存の NODES ケージと vendored カーネルのみを再利用。

- 立体ブーリアンが成功して表示メッシュに開きがある場合、NODES は SolidCraft の
  `faceted_boolean` で表示・STL 用メッシュを作り直します。入力は両方で 8,192 三角形までです。
  閉じた多様体・面方向・体積・外接箱を確認し、幾何演算・体積ノード・STEP には元の B-rep を使います。
- 1 レールの立体スイープでは、レールが断面と平行な平面に収まる入力をカーネルに渡す前に検出します。断面から体積を作れるレールの向きを案内します。
- STEP 書き出しはノードの設定欄の **STEP を保存** から行います。上書き確認と一時ファイル経由の保存には既存の仕組みを使います。
  読み込みは **ファイルを選ぶ** から行い、接続先の計算を更新します。制限付きのグラフ API は STEP ファイルを扱うノードを拒否します。

## 既知の制限

- カーネル単体テストの一部は SolidCraft リポジトリの `tests/step-conformance/` と
  `tests/step-regressions/` を参照します。NODES ではこれらを gzip 圧縮して `tests/` に追跡し、
  出典・ライセンス・非圧縮 SHA-256 を [STEP_FIXTURES.md](../tests/STEP_FIXTURES.md) に記録しました。
  フィクスチャ欠落によるコンパイル失敗は解消しています。既知の失敗テストと CI 有効化は別 PR で扱います。

- 2026-11-29 (GRASSHOPPER EXPANSION Ω11): `crates/sc-kernel/src/nodes_topology.rs` と公開モジュール宣言を追加。元の面・トリム複製、位相IDによる頂点・稜線番号・隣接面・シェル閉鎖。既存履歴再構築を再利用。既存演算・依存関係・ライセンスは変更なし。

- 2026-11-29 (KERNEL EVOLUTION Ω03): `crates/sc-kernel/src/boolean_checked.rs` の既存の閉シェル検査を公開し、NODES の `kernel_bridge` / `kernel_ops` から再利用。表示メッシュの閉鎖性とネイティブ B-rep の閉シェルを区別し、Boolean・シェル・厚み付けの立体候補を検査する。依存・ライセンス変更なし。今回の変更は未ビルドであり、幾何の完全な妥当性証明ではない。詳細: [KERNEL_EVOLUTION_OMEGA03.md](development/KERNEL_EVOLUTION_OMEGA03.md)。

## 2026-12-02 SolidCraft Forms の取り込み 段階 1（SubD プリミティブ）

上流は SolidCraft の Forms ワークベンチ（`docs/forms.md`、MIT OR Apache-2.0）。このリポジトリでは
上流のコードを写さず、既存の `src/subd.rs` の `Cage::build` を使って 2 つのプリミティブを追加しました。

| 追加 | 場所 | 内容 |
|---|---|---|
| 平面ケージ (SubD) `SubdPlaneCage` | `src/subd.rs` `plane_cage`、`src/nurbs_nodes.rs` | 四角形の格子の平面。幅・奥行・分割数 |
| 球ケージ (Quadball, SubD) `SubdQuadballCage` | `src/subd.rs` `quadball_cage`、`src/nurbs_nodes.rs` | 立方体 6 面を n×n の四角形に分け、球面へ投影。頂点 6n²+2 |

- 上流の Forms にある Pipe, Torus, Tube は未実装（段階 1b）。四角形メッシュ入力は `Mesh` が三角形のみのため、型の拡張を伴う別設計。
- 検証（ローカル）: `cargo test --test nurbs_kernel -- quadball plane_cage` 2 件成功、`node_access_contracts` と `node_package_tests` 成功。`cargo clippy --all-targets -- -D warnings` は `src/point_cloud.rs:516` と `src/curve_geometry.rs:578` の既存の警告（本変更では触れていないファイル。新しい clippy の既定値による）で停止。
- NodeKind は末尾（`SurfaceUvCondition` の後）に追加。既存の ID と保存形式は変えない。

## 2026-11-29 NVIDIA KERNEL EVOLUTION Ω10

| 日付 | ファイル | 変更 | 理由 |
|---|---|---|---|
| 2026-11-29 | `crates/sc-kernel/src/tess/uv.rs` | 平面投影の3D残差判定、上限付き探索候補選別、回帰テスト | 許容誤差を超える境界点の拒否と曲面探索の改善。詳細は [移植記録](development/NVIDIA_KERNEL_OMEGA10.md) |

## 2026-12-12 曲線のノット削減

既存の `sc-geom` の単一ノット削除と逆挿入の計算を共有し、複数のノットを削減するときに元の曲線からの位置誤差を区間ごとに追跡する処理を NODES で実装。対象は `spline_reduction.rs` と `spline_reduction/adaptive.rs`。検証方法は[ノット削減の記録](development/NURBS_SPLINE_REDUCTION_259.md)を参照。
