//! WebAssembly の出入口。SolidCraft の `craft:plugin` と `run` をつなぐだけ。

wit_bindgen::generate!({ path: "wit", world: "command-with-folders" });

use crate::run::{self, Problem};
use craft::plugin::{
    commands, control, folders, log,
    types::{FieldFailure, PluginError},
};
use exports::craft::plugin::entry::Guest;
use serde_json::Value;

struct Plugin;
struct SolidCraft;

/// 作品ファイルの上限。NODES3D の読み込み上限より前に、わかる言葉で止める。
const MOST_BYTES: u64 = 16 * 1024 * 1024;
const PART: u32 = 1024 * 1024;

impl From<Problem> for PluginError {
    fn from(p: Problem) -> Self {
        invalid(p.field, p.reason)
    }
}

fn invalid(field: &str, reason: impl ToString) -> PluginError {
    PluginError::InvalidInput(FieldFailure {
        field: field.into(),
        reason: reason.to_string(),
    })
}

impl run::Host for SolidCraft {
    type Error = PluginError;

    fn run(&mut self, command: &str, params: Value) -> Result<Value, PluginError> {
        let reply = commands::run(command, &params.to_string())?;
        serde_json::from_str(&reply).map_err(|e| PluginError::Trap(format!("{command}: {e}")))
    }

    fn progress(&mut self, fraction: f32, message: &str) {
        control::progress(fraction, message);
    }

    fn warn(&mut self, message: &str) {
        log::log(log::Level::Warn, message);
    }

    fn cancelled(&self) -> bool {
        control::cancelled()
    }

    fn read(&mut self, folder: &str, path: &str) -> Result<Vec<u8>, PluginError> {
        let missing = || invalid("file", format!("「{path}」がフォルダーにありません。"));
        let path = folders::resolve(folder, path)?.ok_or_else(missing)?;
        let size = folders::size(folder, &path)?.ok_or_else(missing)?;
        if size > MOST_BYTES {
            return Err(invalid("file", "ファイルが大きすぎます（16 MiB まで）。"));
        }
        let mut out = Vec::new();
        while (out.len() as u64) < size {
            let part = folders::read(folder, &path, out.len() as u64, PART)?;
            if part.is_empty() {
                break;
            }
            out.extend(part);
        }
        Ok(out)
    }
}

impl Guest for Plugin {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        std::panic::set_hook(Box::new(|info| {
            log::log(log::Level::Error, &info.to_string())
        }));
        let params: Value = serde_json::from_str(&params).map_err(|e| invalid("params", e))?;
        let reply = match entry.as_str() {
            "pattern" => run::pattern(&mut SolidCraft, &params),
            "graph" => run::graph(&mut SolidCraft, &params),
            _ => Err(invalid("entry", format!("入口「{entry}」はありません。"))),
        };
        reply.map(|r| r.to_string())
    }
}

export!(Plugin);
