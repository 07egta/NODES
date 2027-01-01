//! Ready-made scripts for the SolidCraft コマンド node. Each one is run against SolidCraft by the
//! ignored tests in `tests.rs`.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Debug, Deserialize)]
pub struct Preset {
    pub id: String,
    pub label: String,
    pub description: String,
    /// Bodies the script reads (`$0`, `$1`).
    pub bodies: usize,
    /// Label and starting value of `$a` to `$d`.
    pub numbers: BTreeMap<String, (String, f64)>,
    pub script: String,
}

pub fn presets() -> &'static [Preset] {
    static LIST: OnceLock<Vec<Preset>> = OnceLock::new();
    LIST.get_or_init(|| serde_json::from_str(include_str!("presets.json")).unwrap_or_default())
}
