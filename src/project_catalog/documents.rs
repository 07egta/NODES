//! Explicit multi-document sessions for native catalog parts.
//! No source writes, graph execution, or implicit reloads.

use super::PartLibrary;
use crate::persistence::{self, Project};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const MAX_OPEN_DOCUMENTS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DocumentId(u64);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Source {
    part_id: String,
    path: PathBuf,
}

pub struct OpenDocument {
    project: Project,
    source: Option<Source>,
    revision: u64,
    dirty: bool,
}

impl OpenDocument {
    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn source(&self) -> Option<&Path> {
        self.source.as_ref().map(|source| source.path.as_path())
    }
}

#[derive(Default)]
pub struct DocumentWorkspace {
    documents: BTreeMap<DocumentId, OpenDocument>,
    active: Option<DocumentId>,
    next_id: u64,
}

impl DocumentWorkspace {
    pub fn active(&self) -> Option<DocumentId> {
        self.active
    }

    pub fn get(&self, id: DocumentId) -> Option<&OpenDocument> {
        self.documents.get(&id)
    }

    pub fn select(&mut self, id: DocumentId) -> Result<(), String> {
        self.require(id)?;
        self.active = Some(id);
        Ok(())
    }

    fn require(&self, id: DocumentId) -> Result<&OpenDocument, String> {
        self.get(id)
            .ok_or_else(|| "文書が見つかりません。".into())
    }

    fn require_revision(&self, id: DocumentId, revision: u64) -> Result<&OpenDocument, String> {
        let document = self.require(id)?;
        if document.revision != revision {
            return Err("文書のrevisionが変更されています。".into());
        }
        Ok(document)
    }

    fn capacity(&self) -> Result<(), String> {
        if self.documents.len() >= MAX_OPEN_DOCUMENTS {
            return Err("開いている文書数の上限です。".into());
        }
        Ok(())
    }

    fn insert(&mut self, document: OpenDocument) -> Result<DocumentId, String> {
        self.capacity()?;
        let id = DocumentId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| "文書IDの上限です。".to_string())?;
        self.documents.insert(id, document);
        self.active = Some(id);
        Ok(id)
    }

    /// Open only the chosen part. Canonical aliases select the already-open
    /// document rather than discarding edits or allocating a second project.
    pub fn open(&mut self, library: &PartLibrary, part_id: &str) -> Result<DocumentId, String> {
        let path = library.native_path(part_id)?;
        let existing = self.documents.iter().find_map(|(&id, document)| {
            (document.source() == Some(path.as_path())).then_some(id)
        });
        if let Some(id) = existing {
            self.select(id)?;
            return Ok(id);
        }
        self.capacity()?;
        let project = persistence::load(&path)?;
        self.insert(OpenDocument {
            project,
            source: Some(Source {
                part_id: part_id.into(),
                path,
            }),
            revision: 0,
            dirty: false,
        })
    }

    /// Replace only the addressed revision. Reject invalid/oversized projects
    /// using the existing bounded encoder before changing any session state.
    pub fn replace(
        &mut self,
        id: DocumentId,
        revision: u64,
        project: Project,
    ) -> Result<(), String> {
        self.require_revision(id, revision)?;
        let next = next_revision(revision)?;
        persistence::encode_normal_copy(&project)?;
        let document = self.documents.get_mut(&id).expect("validated document");
        document.project = project;
        document.revision = next;
        document.dirty = true;
        Ok(())
    }

    /// Explicit reload after catalog relink/rebase. Missing or invalid input,
    /// dirty edits, alias conflicts, and stale revisions leave state unchanged.
    pub fn reload(
        &mut self,
        id: DocumentId,
        revision: u64,
        library: &PartLibrary,
    ) -> Result<(), String> {
        let document = self.require_revision(id, revision)?;
        if document.dirty {
            return Err("未保存の編集があります。".into());
        }
        let source = document
            .source
            .as_ref()
            .ok_or_else(|| "文書に外部リンクがありません。".to_string())?;
        let path = library.native_path(&source.part_id)?;
        if self.documents.iter().any(|(&other, document)| {
            other != id && document.source() == Some(path.as_path())
        }) {
            return Err("参照先は別の文書として開かれています。".into());
        }
        let next = next_revision(revision)?;
        let project = persistence::load(&path)?;
        let document = self.documents.get_mut(&id).expect("validated document");
        document.project = project;
        document.source.as_mut().expect("validated source").path = path;
        document.revision = next;
        Ok(())
    }

    /// Independent unsaved copy. Neither the source nor its association is
    /// copied; later edits to one document do not affect the other.
    pub fn duplicate(&mut self, id: DocumentId, revision: u64) -> Result<DocumentId, String> {
        self.capacity()?;
        let project = self.require_revision(id, revision)?.project.clone();
        self.insert(OpenDocument {
            project,
            source: None,
            revision: 0,
            dirty: true,
        })
    }

    /// Explicitly disconnect a source without losing the in-memory document.
    pub fn unlink(&mut self, id: DocumentId, revision: u64) -> Result<(), String> {
        if self.require_revision(id, revision)?.source.is_none() {
            return Err("文書に外部リンクがありません。".into());
        }
        let next = next_revision(revision)?;
        let document = self.documents.get_mut(&id).expect("validated document");
        document.source = None;
        document.revision = next;
        document.dirty = true;
        Ok(())
    }

    /// Native save-copy bytes only. The caller selects and publishes a separate
    /// destination; this API never overwrites or marks the source as saved.
    pub fn copy_bytes(&self, id: DocumentId, revision: u64) -> Result<Vec<u8>, String> {
        persistence::encode_normal_copy(&self.require_revision(id, revision)?.project)
    }

    /// Discard requires explicit consent and the current revision.
    pub fn close(
        &mut self,
        id: DocumentId,
        revision: u64,
        discard: bool,
    ) -> Result<(), String> {
        if self.require_revision(id, revision)?.dirty && !discard {
            return Err("未保存の編集があります。".into());
        }
        self.documents.remove(&id);
        if self.active == Some(id) {
            self.active = self.documents.keys().next().copied();
        }
        Ok(())
    }
}

fn next_revision(revision: u64) -> Result<u64, String> {
    revision
        .checked_add(1)
        .ok_or_else(|| "文書revisionの上限です。".into())
}
