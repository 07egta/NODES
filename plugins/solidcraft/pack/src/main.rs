//! プラグイン「NODES3D パターン」を 1 回で組み立てる。
//!
//! 1. `nodes3d-patterns-src` を WebAssembly にビルドする
//! 2. ブラウザー専用の出入口を外し、SolidCraft が読めるコンポーネントにする
//! 3. 組み込んだライブラリのライセンス文をまとめる
//! 4. パッケージのフォルダーへ置き、インストール用の zip を作る
//!
//! ```sh
//! cargo run --release --manifest-path plugins/solidcraft/pack/Cargo.toml
//! ```
//!
//! `nodes-for-solidcraft --canvas` は、グラフをノード図で編集する版を `dist/nodes-for-solidcraft-canvas` に作る。

use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};
use walrus::{ExportItem, ImportKind, Module};
use wit_component::ComponentEncoder;
use zip::{DateTime, ZipWriter, write::SimpleFileOptions};

const WORKSPACE: &str = "nodes-for-solidcraft";
const NOTICES: &str = "THIRD-PARTY-LICENSES.txt";
const TARGET: &str = "wasm32-unknown-unknown";
/// SolidCraft がコマンド用プラグインに許す大きさ。
const MOST_BYTES: usize = 16 * 1024 * 1024;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("エラー: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let id = match env::args().nth(1).as_deref() {
        None | Some("nodes3d-patterns") => "nodes3d-patterns",
        Some(WORKSPACE) => WORKSPACE,
        _ => {
            return Err("nodes3d-patterns または nodes-for-solidcraft を指定してください。".into());
        }
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("フォルダーが見つかりません")?;
    let source = root.join(format!("{id}-src"));
    let canvas = env::args().nth(2).as_deref() == Some("--canvas");
    if canvas && id != WORKSPACE {
        return Err("--canvas は nodes-for-solidcraft だけで使えます。".into());
    }
    let dist = root.join("dist");
    let name = if canvas {
        format!("{id}-canvas")
    } else {
        id.to_string()
    };
    let package = if canvas {
        canvas_package(&root.join(id), &source, &dist.join(&name))?
    } else {
        root.join(id)
    };
    let core = fs::read(build(&source, id, canvas)?).map_err(|e| e.to_string())?;
    let component = component(&core)?;
    println!("{:.1} MB → {:.1} MB", mb(core.len()), mb(component.len()));
    if component.len() > MOST_BYTES {
        return Err(format!(
            "{} バイトで、上限の {MOST_BYTES} バイトを超えています",
            component.len()
        ));
    }
    write(&package.join(format!("{id}.wasm")), &component)?;
    write(&package.join(NOTICES), notices(&source)?.as_bytes())?;
    fs::create_dir_all(&dist).map_err(|e| e.to_string())?;
    let zip = dist.join(format!("{name}.zip"));
    write(&zip, &archive(&package, id)?)?;
    println!("{}", zip.display());
    Ok(())
}

/// ノード図版のパッケージ。設定は元の `plugin.json` に `canvas.json` を当てて作る。
fn canvas_package(from: &Path, source: &Path, to: &Path) -> Result<PathBuf, String> {
    let read = |path: PathBuf| -> Result<Value, String> {
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
    };
    // 前に作った版の残りを混ぜない。
    if to.exists() {
        fs::remove_dir_all(to).map_err(|e| e.to_string())?;
    }
    for folder in ["icons", "tests"] {
        fs::create_dir_all(to.join(folder)).map_err(|e| e.to_string())?;
        for file in fs::read_dir(from.join(folder)).map_err(|e| e.to_string())? {
            let file = file.map_err(|e| e.to_string())?;
            fs::copy(file.path(), to.join(folder).join(file.file_name()))
                .map_err(|e| e.to_string())?;
        }
    }
    fs::copy(from.join("README.md"), to.join("README.md")).map_err(|e| e.to_string())?;
    let mut manifest = read(from.join("plugin.json"))?;
    let canvas = read(source.join("canvas.json"))?;
    let ui = &mut manifest["runtime"]["ui"];
    ui["ui_version"] = canvas["ui_version"].clone();
    ui["panels"][0] = canvas["panel"].clone();
    ui["workspaces"][0]["panels"] = canvas["workspace_panels"].clone();
    let text = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    write(&to.join("plugin.json"), &text)?;
    Ok(to.to_path_buf())
}

fn mb(bytes: usize) -> f64 {
    bytes as f64 / (1024. * 1024.)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// 出力先は `CARGO_TARGET_DIR` があればそれに従う。
fn build(source: &Path, id: &str, canvas: bool) -> Result<PathBuf, String> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let target =
        env::var_os("CARGO_TARGET_DIR").map_or_else(|| source.join("target"), PathBuf::from);
    let status = Command::new(cargo)
        .args([
            "build",
            "--release",
            "--locked",
            "--lib",
            "--target",
            TARGET,
            "--target-dir",
        ])
        .arg(&target)
        .args(canvas.then_some("--features=canvas"))
        .current_dir(source)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!(
            "ビルドに失敗しました。`rustup target add {TARGET}` が済んでいるか確かめてください"
        ));
    }
    Ok(target
        .join(TARGET)
        .join("release")
        .join(format!("{}.wasm", id.replace('-', "_"))))
}

/// NODES3D の画面用ライブラリが残すブラウザー向けの出入口は、SolidCraft では使えない。
/// 計算からは呼ばれないので、呼ばれたら止まる空の関数に置き換えて捨てる。
fn component(core: &[u8]) -> Result<Vec<u8>, String> {
    let mut module = Module::from_buffer(core).map_err(|e| format!("{e:#}"))?;
    let exports: Vec<_> = module
        .exports
        .iter()
        .filter(|e| e.name.starts_with("__wbindgen") || matches!(e.item, ExportItem::Global(_)))
        .map(|e| e.id())
        .collect();
    for id in exports {
        module.exports.delete(id);
    }
    let browser: Vec<_> = module
        .imports
        .iter()
        .filter(|i| i.module.starts_with("__wbindgen"))
        .map(|i| (i.kind.clone(), i.name.clone()))
        .collect();
    for (kind, name) in browser {
        let ImportKind::Function(function) = kind else {
            return Err(format!("関数ではない取り込み {name} があります"));
        };
        module
            .replace_imported_func(function, |(body, _)| {
                body.unreachable();
            })
            .map_err(|e| format!("{e:#}"))?;
    }
    while module
        .customs
        .remove_raw("__wasm_bindgen_unstable")
        .is_some()
    {}
    walrus::passes::gc::run(&mut module);
    ComponentEncoder::default()
        .validate(true)
        .module(&module.emit_wasm())
        .and_then(|encoder| encoder.encode())
        .map_err(|e| format!("{e:#}"))
}

/// 組み込んだクレートの一覧と、それぞれに付いているライセンス文。同じ文は 1 回だけ載せる。
fn notices(source: &Path) -> Result<String, String> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            TARGET,
        ])
        .current_dir(source)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let metadata: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or("依存の一覧が読めません")?;
    let used: BTreeSet<&str> = nodes.iter().filter_map(|n| n["id"].as_str()).collect();
    let packages = metadata["packages"]
        .as_array()
        .ok_or("依存の一覧が読めません")?;
    let mut crates = BTreeMap::new();
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for package in packages
        .iter()
        .filter(|p| p["id"].as_str().is_some_and(|id| used.contains(id)))
    {
        let field = |key: &str| package[key].as_str().unwrap_or_default();
        let name = format!("{} {}", field("name"), field("version"));
        let home = if field("repository").is_empty() {
            "https://crates.io/"
        } else {
            field("repository")
        };
        crates.insert(
            name.clone(),
            format!("{name}: {} ({home})", field("license")),
        );
        let folder = Path::new(field("manifest_path"))
            .parent()
            .ok_or("依存の場所が読めません")?;
        for file in fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))? {
            let path = file.map_err(|e| e.to_string())?.path();
            let title = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_uppercase();
            let notice = ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"]
                .iter()
                .any(|k| title.starts_with(k));
            if notice && path.is_file() {
                let text = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let text = String::from_utf8_lossy(&text)
                    .replace("\r\n", "\n")
                    .trim()
                    .to_string();
                texts.entry(text).or_default().push(name.clone());
            }
        }
    }
    let mut out = String::from("NODES に組み込んだライブラリとライセンス\n\n");
    for line in crates.values() {
        out.push_str(&format!("{line}\n"));
    }
    for (text, mut names) in texts {
        names.sort();
        names.dedup();
        out.push_str(&format!(
            "\n{}\n{}\n\n{text}\n",
            "=".repeat(72),
            names.join(", ")
        ));
    }
    Ok(out)
}

/// 試験を除いたパッケージ。同じ中身からは同じ zip ができるよう、日時と順番を固定する。
fn archive(package: &Path, id: &str) -> Result<Vec<u8>, String> {
    let mut names = vec![
        "plugin.json".to_string(),
        format!("{id}.wasm"),
        NOTICES.to_string(),
    ];
    let icons = fs::read_dir(package.join("icons")).map_err(|e| e.to_string())?;
    for icon in icons {
        let name = icon.map_err(|e| e.to_string())?.file_name().into_string();
        names.push(format!(
            "icons/{}",
            name.map_err(|_| "アイコンの名前が読めません")?
        ));
    }
    if id == WORKSPACE {
        names.push("README.md".into());
        for item in fs::read_dir(package.join("tests")).map_err(|e| e.to_string())? {
            let path = item.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|ext| ext == "json") {
                names.push(format!(
                    "tests/{}",
                    path.file_name().unwrap().to_string_lossy()
                ));
            }
        }
    }
    names[3..].sort();
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().last_modified_time(DateTime::default());
    for name in names {
        let bytes = fs::read(package.join(&name)).map_err(|e| format!("{name}: {e}"))?;
        zip.start_file(&name, options).map_err(|e| e.to_string())?;
        zip.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    zip.finish()
        .map(|out| out.into_inner())
        .map_err(|e| e.to_string())
}
