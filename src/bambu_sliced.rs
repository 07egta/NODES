//! Experimental Bambu Studio CLI export and sliced-archive structural checks.
//! Never convert the generic NODES writer into a vendor firmware program.
//! The operator supplies a trusted Studio installation and explicit presets.
//! Successful structural checks are NOT permission to send to a printer.
use crate::threemf_import::zip_part;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use xml::reader::{EventReader, XmlEvent};

const LIMIT: usize = 64 * 1024 * 1024;
const META_LIMIT: usize = 4 * 1024 * 1024;
pub const REQUIRED_PARTS: &[&str] = &[
    "[Content_Types].xml",
    "_rels/.rels",
    "3D/3dmodel.model",
    "Metadata/model_settings.config",
    "Metadata/project_settings.config",
    "Metadata/slice_info.config",
    "Metadata/plate_1.gcode",
    "Metadata/plate_1.gcode.md5",
];
pub const EXPERIMENTAL_NOTICE: &str = "試験的: Bambu Studioの実ソフト・実機で未検証。印刷前に機種・ノズル・材料・プレビューを確認してください。";

#[derive(Debug, PartialEq, Eq)]
pub struct ArchiveInfo {
    pub printer_model_id: String,
    pub gcode_bytes: usize,
    pub gcode_md5: String,
}
/// Slicer-reported estimates, never measured print results.
#[derive(Debug, Default, PartialEq)]
pub struct SliceEstimates {
    pub prediction_seconds: Option<f64>,
    pub weight_g: Option<f64>,
    /// Logical filament IDs, not physical AMS slots.
    pub filaments: Vec<FilamentEstimate>,
}

#[derive(Debug, PartialEq)]
pub struct FilamentEstimate {
    /// ID 255 denotes an unused record.
    pub id: u8,
    pub material: Option<String>,
    pub color: Option<String>,
    pub used_m: Option<f64>,
    pub used_g: Option<f64>,
}

fn optional_nonnegative(value: Option<&str>, key: &str) -> Result<Option<f64>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let number = value
        .parse::<f64>()
        .map_err(|_| format!("スライス見積り {key} が不正です。"))?;
    if !number.is_finite() || number < 0.0 {
        return Err(format!("スライス見積り {key} が不正です。"));
    }
    Ok(Some(number))
}

fn slice_estimates(
    bytes: &[u8],
    meta: &BTreeMap<String, String>,
    stop: &dyn Fn() -> bool,
) -> Result<SliceEstimates, String> {
    let mut out = SliceEstimates {
        prediction_seconds: optional_nonnegative(
            meta.get("prediction").map(String::as_str),
            "prediction",
        )?,
        weight_g: optional_nonnegative(meta.get("weight").map(String::as_str), "weight")?,
        ..SliceEstimates::default()
    };
    let mut depth = 0usize;
    let mut plate = false;
    for (i, event) in EventReader::new(bytes).into_iter().enumerate() {
        if i % 256 == 0 {
            stop_check(stop)?;
        }
        match event.map_err(|e| format!("XML: {e}"))? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                depth += 1;
                if depth == 2 && name.local_name == "plate" {
                    plate = true;
                }
                if depth == 3 && plate && name.local_name == "filament" {
                    if out.filaments.len() >= 256 {
                        return Err("フィラメント見積りの上限を超えました。".into());
                    }
                    let attr = |key: &str| {
                        attributes
                            .iter()
                            .find(|a| a.name.local_name == key)
                            .map(|a| a.value.as_str())
                    };
                    let id = attr("id")
                        .and_then(|v| v.parse::<u8>().ok())
                        .filter(|&v| v > 0)
                        .ok_or("フィラメントIDが不正です。")?;
                    out.filaments.push(FilamentEstimate {
                        id,
                        material: attr("type").map(str::to_owned),
                        color: attr("color").map(str::to_owned),
                        used_m: optional_nonnegative(attr("used_m"), "used_m")?,
                        used_g: optional_nonnegative(attr("used_g"), "used_g")?,
                    });
                }
            }
            XmlEvent::EndElement { .. } => {
                if depth == 2 {
                    plate = false;
                }
                depth = depth.checked_sub(1).ok_or("XML階層が不正です。")?;
            }
            _ => {}
        }
    }
    stop_check(stop)?;
    Ok(out)
}

fn stop_check(stop: &dyn Fn() -> bool) -> Result<(), String> {
    if stop() {
        Err("計算を停止しました。".into())
    } else {
        Ok(())
    }
}
fn xml_root(bytes: &[u8], root: &str, stop: &dyn Fn() -> bool) -> Result<(), String> {
    let mut first = true;
    for (i, e) in EventReader::new(bytes).into_iter().enumerate() {
        if i % 256 == 0 {
            stop_check(stop)?;
        }
        let event = e.map_err(|e| format!("XML: {e}"))?;
        if let XmlEvent::StartElement { name, .. } = event
            && first
        {
            if name.local_name != root {
                return Err(format!("XML root: {root}"));
            }
            first = false;
        }
    }
    if first {
        return Err("XMLが空です。".into());
    }
    Ok(())
}
fn plate_metadata(
    bytes: &[u8],
    stop: &dyn Fn() -> bool,
) -> Result<BTreeMap<String, String>, String> {
    let mut depth = 0usize;
    let mut plate = false;
    let mut plates = 0usize;
    let mut m = BTreeMap::new();
    for (i, e) in EventReader::new(bytes).into_iter().enumerate() {
        if i % 256 == 0 {
            stop_check(stop)?;
        }
        match e.map_err(|e| format!("XML: {e}"))? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                depth += 1;
                if depth == 1 && name.local_name != "config" {
                    return Err("スライス設定のルートが不正です。".into());
                }
                if depth == 2 && name.local_name == "plate" {
                    plates += 1;
                    plate = true;
                }
                if depth == 3 && plate && name.local_name == "metadata" {
                    let attr = |key: &str| {
                        attributes
                            .iter()
                            .find(|a| a.name.local_name == key)
                            .map(|a| a.value.clone())
                    };
                    if let (Some(key), Some(value)) = (attr("key"), attr("value"))
                        && m.insert(key, value).is_some()
                    {
                        return Err("プレートメタデータが重複しています。".into());
                    }
                }
            }
            XmlEvent::EndElement { .. } => {
                if depth == 2 {
                    plate = false;
                }
                depth = depth.checked_sub(1).ok_or("XML階層が不正です。")?;
            }
            _ => {}
        }
    }
    if plates != 1
        || m.get("index")
            .or_else(|| m.get("plater_id"))
            .map(String::as_str)
            != Some("1")
    {
        return Err("試験的出力は単一プレート(index=1)のみです。".into());
    }
    Ok(m)
}

/// MD5 is the Bambu container's legacy corruption checksum, not a signature.
/// Bounded, streaming RFC 1321 blocks; never used for authentication.
fn md5(data: &[u8], stop: &dyn Fn() -> bool) -> Result<String, String> {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let mut state = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    let block = |state: &mut [u32; 4], bytes: &[u8]| {
        let mut words = [0u32; 16];
        for (w, b) in words.iter_mut().zip(bytes.chunks_exact(4)) {
            *w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        }
        let [mut a, mut b, mut c, mut d] = *state;
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let next = b.wrapping_add(
                a.wrapping_add(f)
                    .wrapping_add(K[i])
                    .wrapping_add(words[g])
                    .rotate_left(S[i]),
            );
            (a, b, c, d) = (d, next, b, c);
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    };
    let mut chunks = data.chunks_exact(64);
    for (i, bytes) in chunks.by_ref().enumerate() {
        if i % 1024 == 0 {
            stop_check(stop)?;
        }
        block(&mut state, bytes);
    }
    let rest = chunks.remainder();
    let len = if rest.len() < 56 { 64 } else { 128 };
    let mut pad = [0u8; 128];
    pad[..rest.len()].copy_from_slice(rest);
    pad[rest.len()] = 0x80;
    pad[len - 8..len].copy_from_slice(&((data.len() as u64) * 8).to_le_bytes());
    for b in pad[..len].chunks_exact(64) {
        block(&mut state, b);
    }
    stop_check(stop)?;
    let mut hex = String::with_capacity(32);
    for b in state.into_iter().flat_map(u32::to_le_bytes) {
        hex.push_str(&format!("{b:02X}"));
    }
    Ok(hex)
}

/// Checks the minimum single-plate parts from the upstream Bambu exporter,
/// ZIP bounds/CRC, XML structure, expected model ID, outside flag and MD5.
/// Does NOT certify custom G-code, temperature, geometry, AMS, or firmware.
pub fn validate_archive(
    bytes: &[u8],
    expected_model: &str,
    stop: &dyn Fn() -> bool,
) -> Result<ArchiveInfo, String> {
    validate_archive_with_estimates(bytes, expected_model, stop).map(|(info, _)| info)
}

/// Retains optional slicer-reported estimates without inferring absent values.
pub fn validate_archive_with_estimates(
    bytes: &[u8],
    expected_model: &str,
    stop: &dyn Fn() -> bool,
) -> Result<(ArchiveInfo, SliceEstimates), String> {
    stop_check(stop)?;
    if bytes.len() > LIMIT || expected_model.is_empty() || expected_model.len() > 128 {
        return Err("ファイル上限または期待機種IDが不正です。".into());
    }
    for (name, root) in [
        ("[Content_Types].xml", "Types"),
        ("_rels/.rels", "Relationships"),
        ("3D/3dmodel.model", "model"),
        ("Metadata/model_settings.config", "config"),
    ] {
        let data = zip_part(
            bytes,
            name,
            if name == "3D/3dmodel.model" {
                LIMIT
            } else {
                META_LIMIT
            },
            stop,
        )?;
        xml_root(&data, root, stop)?;
        if name == "Metadata/model_settings.config" {
            let model = plate_metadata(&data, stop)?;
            if model.get("gcode_file").map(String::as_str) != Some("Metadata/plate_1.gcode") {
                return Err("プレートG-code参照が不正です。".into());
            }
        }
    }
    let project = zip_part(bytes, "Metadata/project_settings.config", META_LIMIT, stop)?;
    let parsed: serde_json::Value =
        serde_json::from_slice(&project).map_err(|e| format!("プロジェクト設定: {e}"))?;
    if !parsed.is_object() {
        return Err("プロジェクト設定が不正です。".into());
    }
    let slice = zip_part(bytes, "Metadata/slice_info.config", META_LIMIT, stop)?;
    let meta = plate_metadata(&slice, stop)?;
    if meta.get("printer_model_id").map(String::as_str) != Some(expected_model) {
        return Err("スライスの機種IDが指定機種と一致しません。".into());
    }
    if meta.get("outside").map(String::as_str) != Some("false") {
        return Err("ベッド外フラグがtrueまたは未確認です。".into());
    }
    let estimates = slice_estimates(&slice, &meta, stop)?;
    let code = zip_part(bytes, "Metadata/plate_1.gcode", LIMIT, stop)?;
    let code_text = std::str::from_utf8(&code).map_err(|_| "G-codeがUTF-8ではありません。")?;
    if code_text.trim().is_empty()
        || code_text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return Err("G-codeが不正です。".into());
    }
    for (i, line) in code_text.split(['\r', '\n']).enumerate() {
        if i % 1024 == 0 {
            stop_check(stop)?;
        }
        if crate::gcode_job::contains_m600(line) {
            return Err("Bambu機種のM600は確認されていないため出力しません。".into());
        }
    }
    let checksum = zip_part(bytes, "Metadata/plate_1.gcode.md5", 128, stop)?;
    let checksum = std::str::from_utf8(&checksum).map_err(|_| "MD5が不正です。")?;
    let digest = md5(&code, stop)?;
    if !checksum.trim().eq_ignore_ascii_case(&digest) {
        return Err("G-codeのMD5が一致しません。".into());
    }
    Ok((
        ArchiveInfo {
            printer_model_id: expected_model.to_owned(),
            gcode_bytes: code.len(),
            gcode_md5: digest,
        },
        estimates,
    ))
}

pub struct StudioRequest<'a> {
    pub executable: &'a Path,
    pub model: &'a Path,
    pub machine: &'a Path,
    pub process: &'a Path,
    pub filament: &'a Path,
    pub expected_model_id: &'a str,
}
fn existing_file(path: &Path, extension: Option<&str>) -> Result<PathBuf, String> {
    let p = path.canonicalize().map_err(|e| e.to_string())?;
    if !p.is_file()
        || extension.is_some_and(|ext| {
            !p.extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case(ext))
        })
    {
        return Err("入力ファイルまたは拡張子が不正です。".into());
    }
    Ok(p)
}
fn preset_path(path: &Path) -> Result<String, String> {
    let path = existing_file(path, Some("json"))?;
    let s = path
        .to_str()
        .ok_or("設定のパスはUTF-8で指定してください。")?;
    if s.contains(';') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        return Err("設定ファイルのパスに区切り文字を使用できません。".into());
    }
    let content = read_bounded(&path, META_LIMIT)?;
    let value: serde_json::Value = serde_json::from_slice(&content).map_err(|e| e.to_string())?;
    if !value.is_object() {
        return Err("設定はJSONオブジェクトにしてください。".into());
    }
    Ok(s.to_owned())
}
fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    file.take((max + 1) as u64)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    if out.len() > max {
        return Err("ファイル上限を超えています。".into());
    }
    Ok(out)
}
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Scratch(PathBuf);
impl Scratch {
    fn create(parent: &Path) -> Result<Self, String> {
        for _ in 0..32 {
            let name = format!(
                ".nodes-bambu-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let path = parent.join(name);
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
        Err("一時ディレクトリを作成できません。".into())
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Experimental export using official Studio slicing, not NODES paths.
/// Caller must deliberately invoke this API (never graph evaluation).
/// No shell, auto-send, firmware probe, profile guessing, or overwrite.
pub fn export_with_studio(
    req: &StudioRequest<'_>,
    dest: &Path,
    timeout: Duration,
    stop: &dyn Fn() -> bool,
) -> Result<ArchiveInfo, String> {
    stop_check(stop)?;
    if timeout.is_zero() || timeout > Duration::from_secs(1800) {
        return Err("タイムアウトは0超〜1800秒にしてください。".into());
    }
    if !dest
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.to_ascii_lowercase().ends_with(".gcode.3mf"))
    {
        return Err("出力は.gcode.3mfを指定してください。".into());
    }
    if dest.exists() {
        return Err("既存ファイルは上書きしません。".into());
    }
    let executable = existing_file(req.executable, None)?;
    let model = existing_file(req.model, Some("stl"))?;
    let machine = preset_path(req.machine)?;
    let process = preset_path(req.process)?;
    let filament = preset_path(req.filament)?;
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let scratch = Scratch::create(&parent)?;
    let mut child = Command::new(executable)
        .arg("--slice")
        .arg("1")
        .arg("--arrange")
        .arg("1")
        .arg("--load-settings")
        .arg(format!("{machine};{process}"))
        .arg("--load-filaments")
        .arg(filament)
        .arg("--outputdir")
        .arg(&scratch.0)
        .arg("--export-3mf")
        .arg("plate.gcode.3mf")
        .arg(model)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Bambu Studioの起動失敗: {e}"))?;
    let start = Instant::now();
    loop {
        if stop() || start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Bambu Studio処理を停止しました。".into());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(status)) => return Err(format!("Bambu Studioの終了状態: {status}")),
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    }
    let output = scratch.0.join("plate.gcode.3mf");
    let bytes = read_bounded(&output, LIMIT)?;
    let info = validate_archive(&bytes, req.expected_model_id, stop)?;
    stop_check(stop)?;
    // Copy validated bytes into a fresh local file and publish with no-replace
    // semantics. Unsupported hard links fail closed rather than overwrite.
    let verified = scratch.0.join("verified.gcode.3mf");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&verified)
        .map_err(|e| e.to_string())?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| e.to_string())?;
    drop(file);
    stop_check(stop)?;
    std::fs::hard_link(&verified, dest)
        .map_err(|e| format!("上書き禁止の出力に失敗しました: {e}"))?;
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stl_export::zip_stored;
    fn fixture(code: &[u8], checksum: &str, model: &str, outside: &str) -> Vec<u8> {
        let slice = format!(
            "<config><plate><metadata key=\"index\" value=\"1\"/><metadata key=\"printer_model_id\" value=\"{model}\"/><metadata key=\"outside\" value=\"{outside}\"/></plate></config>"
        );
        zip_stored(&[
            ("[Content_Types].xml",b"<Types/>"),("_rels/.rels",b"<Relationships/>"),
            ("3D/3dmodel.model",b"<model/>"),
            ("Metadata/model_settings.config",b"<config><plate><metadata key=\"plater_id\" value=\"1\"/><metadata key=\"gcode_file\" value=\"Metadata/plate_1.gcode\"/></plate></config>"),
            ("Metadata/project_settings.config",b"{}"),
            ("Metadata/slice_info.config",slice.as_bytes()),
            ("Metadata/plate_1.gcode",code),("Metadata/plate_1.gcode.md5",checksum.as_bytes()),
        ]).unwrap()
    }
    #[test]
    fn md5_rfc_vectors() {
        assert_eq!(
            md5(b"", &|| false).unwrap(),
            "D41D8CD98F00B204E9800998ECF8427E"
        );
        assert_eq!(
            md5(b"abc", &|| false).unwrap(),
            "900150983CD24FB0D6963F7D28E17F72"
        );
        assert_eq!(
            md5(
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
                &|| false
            )
            .unwrap(),
            "D174AB98D277D9F5A5611C2C9F419D9F"
        );
    }
    #[test]
    fn fixed_part_list_and_rejection() {
        let code = b"G90\n";
        let digest = md5(code, &|| false).unwrap();
        let bytes = fixture(code, &digest, "test-model", "false");
        assert_eq!(REQUIRED_PARTS.len(), 8);
        for p in REQUIRED_PARTS {
            assert!(zip_part(&bytes, p, META_LIMIT, &|| false).is_ok());
        }
        assert_eq!(
            validate_archive(&bytes, "test-model", &|| false)
                .unwrap()
                .gcode_bytes,
            code.len()
        );
        assert!(validate_archive(&bytes, "other", &|| false).is_err());
        assert!(
            validate_archive(
                &fixture(code, "bad", "test-model", "false"),
                "test-model",
                &|| false
            )
            .is_err()
        );
        assert!(
            validate_archive(
                &fixture(code, &digest, "test-model", "true"),
                "test-model",
                &|| false
            )
            .is_err()
        );
        let m600 = b"M600\n";
        assert!(
            validate_archive(
                &fixture(m600, &md5(m600, &|| false).unwrap(), "test-model", "false"),
                "test-model",
                &|| false
            )
            .is_err()
        );
        for invalid in [b"; comment\rM600\r".as_slice(), b"G90\x0c", b" \r\n"] {
            let digest = md5(invalid, &|| false).unwrap();
            let archive = fixture(invalid, &digest, "test-model", "false");
            assert!(validate_archive(&archive, "test-model", &|| false).is_err());
        }
        assert!(validate_archive(&bytes, "test-model", &|| true).is_err());
        assert!(validate_archive(&bytes[..bytes.len() - 1], "test-model", &|| false).is_err());
    }
}
