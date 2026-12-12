//! File operations for the native ordered port graph.
//! Ordinary v1 and staged v2 readers remain available to their current owners.
use super::{SourceFormat, publish_new, read_project_bytes, save_existing_tagged, source_format};
use crate::multi_port::native_file::NativePortProject;
use crate::persistence::encode_normal_copy;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct NativePortFile {
    path: PathBuf,
    source: Vec<u8>,
    format: SourceFormat,
    document: NativePortProject,
}

impl NativePortFile {
    /// A rejected file is not edited, migrated in place or rewritten.
    pub fn open(path: &Path) -> Result<Self, String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let source = read_project_bytes(&path)?;
        let document = NativePortProject::decode(&source)?;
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

    pub fn document(&self) -> &NativePortProject {
        &self.document
    }

    pub fn document_mut(&mut self) -> &mut NativePortProject {
        &mut self.document
    }

    /// Only replace the current document after a successful validated read.
    pub fn reload(&mut self) -> Result<(), String> {
        *self = Self::open(&self.path)?;
        Ok(())
    }

    /// Preserve the old v1 file; initial migration requires Save As.
    /// Tagged saves share the existing stale-source and exact backup boundary.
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

/// Publish a new tagged file only; never overwrite another file.
pub fn save_copy(path: &Path, document: &NativePortProject) -> Result<(), String> {
    publish_new(path, &document.encode()?)
}

/// Publish a v1 copy only when no authored endpoint or source is lost.
pub fn save_legacy_copy(path: &Path, document: &NativePortProject) -> Result<(), String> {
    publish_new(path, &encode_normal_copy(&document.to_legacy()?)?)
}
