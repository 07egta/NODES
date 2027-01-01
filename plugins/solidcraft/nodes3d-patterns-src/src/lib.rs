//! SolidCraft 用プラグイン「NODES3D パターン」。
//!
//! 模様は NODES3D のノードグラフ (`.morph`) で定義し、NODES3D 本体と同じ計算エンジンで評価する。
//! できた線を 2D 演算で「抜く形」に直し、SolidCraft のコマンドで板・穴・浮き彫りにする。

#[path = "../../evaluation.rs"]
mod evaluation;
pub mod face;
pub mod fit;
pub mod graph;
pub mod pattern;
pub mod region;
pub mod run;
pub mod shape;
pub mod svg;

#[cfg(target_family = "wasm")]
mod plugin;
#[cfg(test)]
mod tests;
