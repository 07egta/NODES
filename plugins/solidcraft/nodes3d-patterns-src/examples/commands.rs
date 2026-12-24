//! プラグインが出す SolidCraft のコマンドを、`solidcraft-cli run` 用の JSON で書き出す。
//!
//! ```sh
//! cargo run --example commands -- '{"pattern":"shippo"}' > run.json
//! solidcraft-cli run run.json --results
//! ```
//! WebAssembly にせずに形を確かめるためのもの。新しい板へ貫通で作る場合だけを扱う。

use nodes3d_patterns::run::{self, Host, Problem};
use serde_json::{Value, json};

struct Script(Vec<Value>);

impl Host for Script {
    type Error = Problem;
    fn run(&mut self, command: &str, params: Value) -> Result<Value, Problem> {
        if command != "plugin.preview" {
            self.0.push(json!({"command": command, "params": params}));
        }
        Ok(json!({"sketch": 1, "created_bodies": ["Body1"]}))
    }
    fn progress(&mut self, _: f32, _: &str) {}
    fn warn(&mut self, message: &str) {
        eprintln!("{message}");
    }
    fn cancelled(&self) -> bool {
        false
    }
    fn read(&mut self, _: &str, path: &str) -> Result<Vec<u8>, Problem> {
        std::fs::read(path).map_err(|e| Problem {
            field: "file",
            reason: e.to_string(),
        })
    }
}

fn main() -> Result<(), String> {
    let text = std::env::args().nth(1).unwrap_or_else(|| "{}".into());
    let params: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut script = Script(Vec::new());
    let is_graph = params.get("file").is_some() || params.get("json").is_some();
    let made = if is_graph {
        run::graph(&mut script, &params)
    } else {
        run::pattern(&mut script, &params)
    };
    let reply = made.map_err(|e| format!("{}: {}", e.field, e.reason))?;
    eprintln!("{reply}");
    println!("{}", json!({"commands": script.0}));
    Ok(())
}
