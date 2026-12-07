//! Explicit offline local package operations. No graph evaluation.
use nodes::node_package::marketplace::Marketplace;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
nodes-marketplace init LIBRARY.json
nodes-marketplace inspect PACKAGE.nodespkg
nodes-marketplace search LIBRARY.json QUERY
nodes-marketplace install LIBRARY.json PACKAGE.nodespkg SHA256 LICENSE
nodes-marketplace select LIBRARY.json ID VERSION
nodes-marketplace uninstall LIBRARY.json ID VERSION
nodes-marketplace export LIBRARY.json ID VERSION OUTPUT.nodespkg

Use a trusted digest and approve the exact declared license before installing.
All commands operate locally. No package is executed. Existing graphs are unchanged.
";

fn text(value: &std::ffi::OsStr) -> Result<&str, String> {
    value.to_str().ok_or_else(|| "UTF-8 の引数が必要です。".into())
}

fn new_path(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
        Ok(_) => Err("出力先が既に存在します。別名を指定してください。".into()),
    }
}

// Serialize cooperating CLI writers. On a crash, inspect and remove the stale
// lock manually only after checking no writer is running.
struct WriterLock(PathBuf);

impl WriterLock {
    fn acquire(path: &Path) -> Result<Self, String> {
        let mut name = path.as_os_str().to_os_string();
        name.push(".lock");
        let lock = PathBuf::from(name);
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
            .map_err(|e| format!("ライブラリのロックを取得できません: {e}"))?;
        Ok(Self(lock))
    }
}

impl Drop for WriterLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn load(path: &Path) -> Result<Marketplace, String> {
    if !fs::symlink_metadata(path)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_file()
    {
        return Err("通常のライブラリファイルを指定してください。".into());
    }
    Marketplace::load(path)
}

fn run(args: &[OsString]) -> Result<Value, String> {
    let Some((command, args)) = args.split_first() else {
        return Err(HELP.into());
    };
    match (text(command)?, args) {
        ("inspect", [package]) => {
            let bytes = Marketplace::read_package(Path::new(package))?;
            Ok(json!(Marketplace::inspect(&bytes)?))
        }
        ("init", [library]) => {
            let library = Path::new(library);
            let _lock = WriterLock::acquire(library)?;
            new_path(library)?;
            Marketplace::default().save(library)?;
            Ok(json!({"initialized": true}))
        }
        ("search", [library, query]) => {
            Ok(json!(load(Path::new(library))?.search(text(query)?)?))
        }
        ("install", [library, package, digest, license]) => {
            let library = Path::new(library);
            let _lock = WriterLock::acquire(library)?;
            let mut market = load(library)?;
            let bytes = Marketplace::read_package(Path::new(package))?;
            let info = market.install(&bytes, text(digest)?, text(license)?)?;
            market.save(library)?;
            Ok(json!(info))
        }
        ("select" | "uninstall", [library, id, version]) => {
            let library = Path::new(library);
            let _lock = WriterLock::acquire(library)?;
            let mut market = load(library)?;
            let (id, version) = (text(id)?, text(version)?);
            if text(command)? == "select" {
                market.select(id, version)?;
            } else {
                market.uninstall(id, version)?;
            }
            market.save(library)?;
            Ok(json!({"id": id, "active_version": market.active_version(id)}))
        }
        ("export", [library, id, version, output]) => {
            let market = load(Path::new(library))?;
            let bytes = market.package_bytes(text(id)?, text(version)?)?;
            let output = Path::new(output);
            let _lock = WriterLock::acquire(output)?;
            new_path(output)?;
            nodes::persistence::save_bytes_atomic(output, bytes)?;
            Ok(json!({"exported": true}))
        }
        _ => Err(HELP.into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.is_empty() || (args.len() == 1 && args[0] == "--help") {
        return if io::stdout().lock().write_all(HELP.as_bytes()).is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let (response, status) = match run(&args) {
        Ok(result) => (json!({"ok": true, "result": result}), ExitCode::SUCCESS),
        Err(error) => (json!({"ok": false, "error": error}), ExitCode::FAILURE),
    };
    let mut output = io::stdout().lock();
    if serde_json::to_writer(&mut output, &response).is_err()
        || output.write_all(b"\n").is_err()
    {
        return ExitCode::FAILURE;
    }
    status
}
