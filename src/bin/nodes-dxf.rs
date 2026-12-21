//! Opt-in text DXF transport; no external converter is launched.

use nodes::dxf::{Document, MAX_DXF_BYTES};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

const MAX_JSON_BYTES: usize = 128 * 1024 * 1024;

fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return Err("入力は通常ファイルで、サイズ上限以下である必要があります。".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    let opened = file.metadata().map_err(|e| e.to_string())?;
    if !opened.is_file() || opened.len() > limit as u64 {
        return Err("入力ファイルが変更されたか、サイズ上限を超えています。".into());
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("入力ファイルのサイズ上限を超えています。".into());
    }
    Ok(bytes)
}

#[derive(Default)]
struct BoundedJson(Vec<u8>);

impl Write for BoundedJson {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_JSON_BYTES - self.0.len() {
            return Err(io::Error::other("JSON のサイズ上限を超えています。"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [command, input, output] = args.as_slice() else {
        return Err("Usage: nodes-dxf decode input.dxf new.json | encode input.json new.dxf | roundtrip input.dxf new.dxf".into());
    };
    let input = Path::new(input);
    let output = Path::new(output);
    let cancel = || false;
    let bytes = match command.to_str() {
        Some("decode") => {
            let doc = Document::parse(&read_bounded(input, MAX_DXF_BYTES)?, &cancel)?;
            let mut json = BoundedJson::default();
            serde_json::to_writer(&mut json, &doc).map_err(|e| e.to_string())?;
            json.0
        }
        Some("encode") => {
            let doc: Document = serde_json::from_slice(&read_bounded(input, MAX_JSON_BYTES)?)
                .map_err(|e| e.to_string())?;
            doc.encode(&cancel)?
        }
        Some("roundtrip") => {
            Document::parse(&read_bounded(input, MAX_DXF_BYTES)?, &cancel)?.encode(&cancel)?
        }
        _ => {
            return Err(
                "DXF: 不明なコマンドです。decode / encode / roundtrip を指定してください。".into(),
            );
        }
    };
    // Only create the destination after complete validation; never truncate an existing file.
    // An OS write failure may leave a partial NEW file; the original is always untouched.
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .map_err(|e| e.to_string())?;
    file.write_all(&bytes).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
