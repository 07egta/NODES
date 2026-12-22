use nodes::multi_port::PortProject;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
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

/// A fresh filename only. This does not change the document mode, filename,
/// history, recovery slot or dirty flag, even after successful export.
pub fn publish_copy(
    source: &PortProject,
    destination: &Path,
    before_publish: impl FnOnce(&Path) -> Result<(), CopyError>,
) -> Result<(), CopyError> {
    let bytes = source.encode().map_err(CopyError::Encode)?;
    publish_bytes(&bytes, destination, before_publish)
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
    publish_bytes_with(
        bytes,
        destination,
        before_publish,
        nodes::persistence::publish_staged_file_no_replace,
    )
}

fn publish_bytes_with(
    bytes: &[u8],
    destination: &Path,
    before_publish: impl FnOnce(&Path) -> Result<(), CopyError>,
    publish_new: impl FnOnce(&Path, &Path) -> io::Result<()>,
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
        // Existing files are never replaced, even files raced into existence.
        // Filesystems without hard links use a no-replace rename or an
        // exclusive create_new copy; a failed copy removes only its partial
        // destination and never overwrites a competing file.
        match publish_new(&temporary.payload, destination) {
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

    fn fallback_scratch(label: &str) -> (PathBuf, Project) {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "nodes-manual-backup-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        (root, Project::new("編集", Graph::default()))
    }

    #[test]
    fn fallback_publish_succeeds_without_hard_link_and_cleans_stage() {
        let (root, project) = fallback_scratch("fallback");
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let root = Scratch(root);
        let bytes = persistence::encode_normal_copy(&project).unwrap();
        let target = root.0.join("fallback.morph");
        let mut publish_called = false;
        let result = publish_bytes_with(
            &bytes,
            &target,
            |staged| {
                assert_eq!(fs::read(staged).unwrap(), bytes);
                Ok(())
            },
            |staged, destination| {
                publish_called = true;
                let mut output = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(destination)?;
                output.write_all(&fs::read(staged)?)?;
                output.sync_all()
            },
        );
        assert!(result.is_ok());
        assert!(publish_called);
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }

    #[test]
    fn fallback_publish_existing_maps_to_existing_and_preserves_file() {
        let (root, project) = fallback_scratch("fallback-existing");
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let root = Scratch(root);
        let bytes = persistence::encode_normal_copy(&project).unwrap();
        let target = root.0.join("existing.morph");
        let result = publish_bytes_with(
            &bytes,
            &target,
            |_| {
                fs::write(&target, b"competing file").unwrap();
                Ok(())
            },
            |_, destination| {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                let _ = options.open(destination)?;
                Ok(())
            },
        );
        assert!(matches!(result, Err(CopyError::Existing)));
        assert_eq!(fs::read(&target).unwrap(), b"competing file");
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }

    #[test]
    fn fallback_publish_failure_maps_to_publish_and_cleans_stage() {
        let (root, project) = fallback_scratch("fallback-failure");
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let root = Scratch(root);
        let bytes = persistence::encode_normal_copy(&project).unwrap();
        let target = root.0.join("failed.morph");
        let result = publish_bytes_with(
            &bytes,
            &target,
            |_| Ok(()),
            |_, _| Err(io::Error::other("injected copy failure")),
        );
        let error = result.unwrap_err();
        assert!(matches!(error, CopyError::Publish(_)));
        assert!(error.notice().contains("injected copy failure"));
        assert!(!target.exists());
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
    }
}
