//! File boundary for the existing tagged port-project contract.
//!
//! The ordinary v1 Project API remains unchanged until the native graph model
//! (#1042) can represent all endpoints and ordered fan-in. Never project a
//! secondary output into that API implicitly.
use super::{
    TEMP_SEQUENCE, atomic_write, atomic_write_after_staging, backup_project_bytes,
    encode_normal_copy, publish_staged_file_no_replace, read_project_bytes, writable_target,
};
use crate::multi_port::{PORT_SCHEMA_VERSION, PortProject};
use serde::Deserialize;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

pub mod native;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceFormat {
    LegacyV1,
    TaggedV2,
}

/// A validated document and the exact bytes observed at its original path.
/// The graph and wire list live only in the existing PortProject, not a second
/// editable representation. Source bytes are retained for stale-save checks.
#[derive(Debug)]
pub struct PortFile {
    path: PathBuf,
    source: Vec<u8>,
    format: SourceFormat,
    document: PortProject,
}

impl PortFile {
    /// Open both historical ordinary files and explicitly tagged v2 documents.
    /// A failed open never writes to disk.
    pub fn open(path: &Path) -> Result<Self, String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let source = read_project_bytes(&path)?;
        // The shared decoder rejects ambiguous object members before loading.
        let document = PortProject::decode(&source)?;
        let format = source_format(&source)?;
        Ok(Self {
            path,
            source,
            format,
            document,
        })
    }

    pub fn source_format(&self) -> SourceFormat {
        self.format
    }

    pub fn document(&self) -> &PortProject {
        &self.document
    }

    pub fn document_mut(&mut self) -> &mut PortProject {
        &mut self.document
    }

    /// Decode into a separate value before replacing the active document.
    pub fn reload(&mut self) -> Result<(), String> {
        *self = Self::open(&self.path)?;
        Ok(())
    }

    /// Explicit manual save of a tagged document back to its opened path.
    /// V1 migration always requires a new filename. Check for a stale source
    /// after staging, retain the original bytes as the normal previous backup,
    /// and then publish via the existing atomic writer. Like the v1 writer,
    /// this is not a lock or a cross-process compare-and-swap transaction.
    pub fn save(&mut self) -> Result<(), String> {
        if self.format == SourceFormat::LegacyV1 {
            return Err("旧形式の作品は別名で保存してください。".into());
        }
        let bytes = self.document.encode()?;
        save_existing_tagged(&self.path, &self.source, &bytes)?;
        self.source = bytes;
        Ok(())
    }
}

// Both file owners call this only after a successful strict decode.
fn source_format(source: &[u8]) -> Result<SourceFormat, String> {
    #[derive(Deserialize)]
    struct Header {
        schema_version: u32,
    }
    let header: Header = serde_json::from_slice(source).map_err(|e| e.to_string())?;
    match header.schema_version {
        super::SCHEMA_VERSION => Ok(SourceFormat::LegacyV1),
        PORT_SCHEMA_VERSION => Ok(SourceFormat::TaggedV2),
        _ => Err("unsupported port-project version".into()),
    }
}

fn save_existing_tagged(path: &Path, source: &[u8], bytes: &[u8]) -> Result<(), String> {
    atomic_write_after_staging(
        path,
        |file| file.write_all(bytes),
        || {
            if !writable_target(path)? {
                return Err("元の作品が見つかりません。別名で保存してください。".into());
            }
            let previous = read_project_bytes(path)?;
            if previous.as_slice() != source {
                return Err(
                    "元の作品が変更されました。再読込するか別名で保存してください。".into(),
                );
            }
            backup_project_bytes(path, &previous)
        },
    )
}

/// Write a validated tagged .morph copy, without changing any existing file.
/// This does not rebind an open document or change its history.
pub fn save_copy(path: &Path, document: &PortProject) -> Result<(), String> {
    let bytes = document.encode()?;
    publish_new(path, &bytes)
}

/// Strict v1 export: never materialize or discard a secondary endpoint.
/// This is intentionally different from the experimental XYZ adapter-copy UI.
pub fn save_legacy_copy(path: &Path, document: &PortProject) -> Result<(), String> {
    let legacy = document.to_legacy()?;
    let bytes = encode_normal_copy(&legacy)?;
    publish_new(path, &bytes)
}

struct Stage {
    directory: PathBuf,
    payload: PathBuf,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.payload);
        let _ = fs::remove_dir(&self.directory);
    }
}

fn publish_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    publish_new_after_staging(path, bytes, || Ok(()))
}

pub(super) fn publish_new_after_staging(
    path: &Path,
    bytes: &[u8],
    after_staging: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    publish_new_after_staging_with(bytes, path, after_staging, publish_staged_file_no_replace)
}

fn publish_new_after_staging_with(
    bytes: &[u8],
    path: &Path,
    after_staging: impl FnOnce() -> Result<(), String>,
    publish_new: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<(), String> {
    let name = path.file_name().ok_or("保存先の名前がありません。")?;
    if name
        .to_string_lossy()
        .to_ascii_lowercase()
        .starts_with(".nodes-port-save-")
    {
        return Err("保存処理用の名前は使用できません。".into());
    }
    match fs::symlink_metadata(path) {
        Ok(_) => return Err("保存先はすでに存在します。別名で保存してください。".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("保存先を確認できませんでした: {e}")),
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    for _ in 0..32 {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = parent.join(format!(
            ".nodes-port-save-{}-{sequence}.tmp",
            std::process::id()
        ));
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = fs::DirBuilder::new();
            builder.mode(0o700);
            builder
        };
        #[cfg(not(unix))]
        let builder = fs::DirBuilder::new();
        match builder.create(&directory) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("一時保存先を作成できませんでした: {e}")),
        }
        let stage = Stage {
            payload: directory.join("payload"),
            directory,
        };
        // Reuse the normal bounded bytes / durable atomic-write path. Publish
        // the completed payload without a check-then-rename overwrite race;
        // filesystems without hard links use an atomic no-replace rename and
        // otherwise fail closed instead of overwriting or copying into the
        // final name.
        atomic_write(&stage.payload, |file| file.write_all(bytes))?;
        after_staging()?;
        match publish_new(&stage.payload, path) {
            Ok(()) => {
                drop(stage);
                #[cfg(unix)]
                if let Ok(directory) = fs::File::open(parent) {
                    let _ = directory.sync_all();
                }
                return Ok(());
            }
            Err(e) => return Err(format!("コピーを公開できませんでした: {e}")),
        }
    }
    Err("一時保存先の名前を確保できませんでした。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn competing_copy_destination_is_not_replaced() {
        let directory = std::env::temp_dir().join(format!(
            "nodes-port-race-{}-{}",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(directory);
        let path = scratch.0.join("copy.morph");
        let err = publish_new_after_staging(&path, b"new", || {
            fs::write(&path, b"competing").map_err(|e| e.to_string())
        });
        assert!(err.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"competing");
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    }

    #[test]
    fn fallback_publish_publishes_new_copy_and_cleans_stage() {
        let directory = std::env::temp_dir().join(format!(
            "nodes-port-fallback-{}-{}",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(directory);
        let path = scratch.0.join("copy.morph");
        let mut publish_called = false;
        let result = publish_new_after_staging_with(
            b"new",
            &path,
            || Ok(()),
            |staged, dest| {
                publish_called = true;
                assert_eq!(fs::read(staged).unwrap(), b"new");
                let mut output = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(dest)?;
                output.write_all(&fs::read(staged)?)?;
                output.sync_all()
            },
        );
        assert!(result.is_ok());
        assert!(publish_called);
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    }

    #[test]
    fn fallback_publish_never_replaces_a_competing_copy() {
        let directory = std::env::temp_dir().join(format!(
            "nodes-port-fallback-race-{}-{}",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(directory);
        let path = scratch.0.join("copy.morph");
        let result = publish_new_after_staging_with(
            b"new",
            &path,
            || fs::write(&path, b"competing").map_err(|e| e.to_string()),
            |_, dest| {
                let mut options = fs::OpenOptions::new();
                options.write(true).create_new(true);
                let _ = options.open(dest)?;
                Ok(())
            },
        );
        assert!(result.unwrap_err().contains("コピーを公開できませんでした"));
        assert_eq!(fs::read(&path).unwrap(), b"competing");
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    }

    #[test]
    fn fallback_publish_failure_cleans_stage() {
        let directory = std::env::temp_dir().join(format!(
            "nodes-port-fallback-failure-{}-{}",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(directory);
        let path = scratch.0.join("copy.morph");
        let result = publish_new_after_staging_with(
            b"new",
            &path,
            || Ok(()),
            |_, _| Err(io::Error::other("injected publish failure")),
        );
        let error = result.unwrap_err();
        assert!(error.contains("コピーを公開できませんでした"));
        assert!(error.contains("injected publish failure"));
        assert!(!path.exists());
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
    }
}
