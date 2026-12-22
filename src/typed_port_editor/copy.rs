use nodes::multi_port::PortProject;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug)]
pub enum CopyError {
    Encode(String),
    Existing,
    Reserved,
    Stage(io::Error),
    Publish(io::Error),
}
impl CopyError {
    pub fn notice(&self) -> String {
        match self {
            Self::Encode(detail) => format!("複数出力のコピーを作成できません。{detail}"),
            Self::Existing => "保存先にはすでにファイルがあります。別の名前を選んでください。元の作品も保存先のファイルも変更していません。".into(),
            Self::Reserved => "その名前は保存処理が使います。作品用の別の名前を選んでください。".into(),
            Self::Stage(e) | Self::Publish(e) => format!("複数出力のコピーを保存できません。別の保存先を試してください。元の作品は変更していません。{e}"),
        }
    }
}
struct Temporary {
    directory: PathBuf,
    payload: PathBuf,
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.payload);
        let _ = fs::remove_dir(&self.directory);
    }
}

/// Identity of the bytes actually staged, not a later read of the destination.
#[derive(Clone, Copy)]
pub(super) struct Fingerprint {
    length: u64,
    digest: [u8; 32],
}

impl Fingerprint {
    /// File IO belongs on the close-check worker. Read at most the known
    /// project length plus one, and refuse non-regular destination entries.
    pub(super) fn still_matches(self, destination: &Path) -> bool {
        let matches_length =
            |metadata: fs::Metadata| metadata.is_file() && metadata.len() == self.length;
        if !fs::symlink_metadata(destination).is_ok_and(matches_length) {
            return false;
        }
        let Ok(file) = fs::File::open(destination) else {
            return false;
        };
        if !file.metadata().is_ok_and(matches_length) {
            return false;
        }
        let mut limited = file.take(self.length + 1);
        let mut hasher = Sha256::new();
        let mut read = 0;
        let mut buf = [0; 8192];
        loop {
            match limited.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    read += n as u64;
                    hasher.update(&buf[..n]);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return false,
            }
        }
        read == self.length && <[u8; 32]>::from(hasher.finalize()) == self.digest
    }
}

/// A fresh filename only. This does not change the document mode, filename,
/// history, recovery slot or dirty flag, even after successful export.
pub(super) fn publish_copy(
    source: &PortProject,
    destination: &Path,
    before_publish: impl FnOnce(&Path) -> Result<(), CopyError>,
) -> Result<Fingerprint, CopyError> {
    let bytes = source.encode().map_err(CopyError::Encode)?;
    publish_bytes(&bytes, destination, before_publish)?;
    Ok(Fingerprint {
        length: bytes.len() as u64,
        digest: Sha256::digest(&bytes).into(),
    })
}

pub fn publish_normal_copy(
    source: &PortProject,
    destination: &Path,
    before_publish: impl FnOnce(&Path) -> Result<(), CopyError>,
) -> Result<(), CopyError> {
    let project = source
        .materialize_point_ports_for_legacy_copy()
        .map_err(CopyError::Encode)?;
    let bytes = nodes::persistence::encode_normal_copy(&project).map_err(CopyError::Encode)?;
    publish_bytes(&bytes, destination, before_publish)
}

/// Publish ordinary v1 project bytes with the existing no-replace staging
/// contract. No typed-port conversion is performed.
pub(crate) fn publish_manual_backup(
    project: &nodes::persistence::Project,
    destination: &Path,
) -> Result<(), String> {
    let bytes = nodes::persistence::encode_normal_copy(project)?;
    publish_bytes(&bytes, destination, |_| Ok(())).map_err(|error| match error {
        CopyError::Existing => "同じ名前が使われています。別の名前を選んでください。".into(),
        CopyError::Reserved => "その名前は保存処理が使います。別の名前を選んでください。".into(),
        CopyError::Encode(detail) => detail,
        CopyError::Stage(e) | CopyError::Publish(e) => {
            format!("保存先を確認してください: {e}")
        }
    })
}

fn publish_bytes(
    bytes: &[u8],
    destination: &Path,
    before_publish: impl FnOnce(&Path) -> Result<(), CopyError>,
) -> Result<(), CopyError> {
    let name = destination.file_name().ok_or_else(|| {
        CopyError::Stage(io::Error::new(
            io::ErrorKind::InvalidInput,
            "保存先の名前がありません",
        ))
    })?;
    // Keep ordinary Windows case-insensitive aliases out of staging's prefix.
    // Staging in a sibling directory also ensures a short-name alias can never
    // make our temporary payload appear to be the requested regular file.
    if name
        .to_string_lossy()
        .to_ascii_lowercase()
        .starts_with(".nodes-port-copy-")
    {
        return Err(CopyError::Reserved);
    }
    match fs::symlink_metadata(destination) {
        Ok(_) => return Err(CopyError::Existing),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(CopyError::Stage(e)),
    }
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    for _ in 0..32 {
        let basename = format!(
            ".nodes-port-copy-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let directory = parent.join(basename);
        // Only the Unix-only mode call needs a mutable builder.
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut dirs = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dirs.mode(0o700);
        }
        match dirs.create(&directory) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(CopyError::Stage(e)),
        }
        let temporary = Temporary {
            payload: directory.join("payload"),
            directory,
        };
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary.payload)
            .map_err(CopyError::Stage)?;
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file); // close the file before a Windows cleanup could run
        written.map_err(CopyError::Stage)?;
        before_publish(&temporary.payload)?;
        // Existing files never replaced, even files raced into existence.
        // Unsupported FS => safe refusal, not a replacement/direct-write fallback.
        match fs::hard_link(&temporary.payload, destination) {
            Ok(()) => {
                drop(temporary);
                #[cfg(unix)]
                if let Ok(directory) = fs::File::open(parent) {
                    let _ = directory.sync_all();
                }
                return Ok(());
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(CopyError::Existing),
            Err(e) => return Err(CopyError::Publish(e)),
        }
    }
    Err(CopyError::Stage(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "保存用の一時ファイル名を確保できませんでした",
    )))
}

#[cfg(test)]
mod manual_backup_publication_tests {
    use super::*;
    use nodes::model::Graph;
    use nodes::persistence::{self, Project};

    #[test]
    fn manual_backup_publish_race_preserves_competing_file_and_cleans_stage() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(format!(
            "nodes-manual-backup-race-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let root = Scratch(root);
        let target = root.0.join("race.morph");
        let bytes =
            persistence::encode_normal_copy(&Project::new("編集", Graph::default())).unwrap();
        let result = publish_bytes(&bytes, &target, |staged| {
            assert_eq!(fs::read(staged).unwrap(), bytes);
            fs::write(&target, b"competing file").unwrap();
            Ok(())
        });
        assert!(matches!(result, Err(CopyError::Existing)));
        assert_eq!(fs::read(&target).unwrap(), b"competing file");
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }
}
