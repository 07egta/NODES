//! Real filesystem failures at the existing desktop save boundary.
//! No mocked persistence, modified codec, or user-profile writes.
use super::*;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        loop {
            let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-save-fs-{}-{now}-{id}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("could not create fixture: {error}"),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    app: NodesApp,
    root: Scratch,
    source: PathBuf,
    original: Vec<u8>,
    recovery: PathBuf,
    recovery_bytes: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let root = Scratch::new();
        let workspace = root.0.join("workspace");
        fs::create_dir(&workspace).unwrap();
        let source = workspace.join("original.morph");
        let project = Project::new("Saved document", Graph::default());
        persistence::save(&source, &project).unwrap();
        let original = fs::read(&source).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
        assert_eq!(app.project, project);
        assert_eq!(app.file_path.as_ref(), Some(&source));
        app.history.checkpoint(&app.project);
        app.project.name = "Edited document".into();
        let id = app.project.graph.add(NodeKind::Number, [20., 40.]).unwrap();
        app.project
            .graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("value".into(), 42.);
        app.dirty = true;
        let slot = persistence::RecoverySlot::new(&root.0.join("legacy.morph")).unwrap();
        slot.save(&app.project).unwrap();
        let recovery = slot.path().to_path_buf();
        let recovery_bytes = fs::read(&recovery).unwrap();
        app.recovery_slot = Some(slot);
        Self {
            app,
            root,
            source,
            original,
            recovery,
            recovery_bytes,
        }
    }

    // save(false) is the normal Save path; save_to is also the operation
    // reached after the existing Save As picker chooses its destination.
    fn save(&mut self, destination: Option<PathBuf>) -> bool {
        match destination {
            Some(path) => self.app.save_to(path),
            None => self.app.save(false),
        }
    }

    fn assert_failed(&mut self, destination: Option<PathBuf>, expected_message: &str) {
        let edited = self.app.project.clone();
        let last_autosave = self.app.last_autosave;
        assert!(self.app.dirty);
        assert!(self.app.history.can_undo());
        assert!(!self.save(destination));
        let (message, error, _) = self.app.toast.as_ref().expect("save error notification");
        assert!(*error, "save failure was shown as success: {message}");
        assert!(message.contains(expected_message), "{message}");
        assert!(!message.contains("作品を保存しました"));
        assert_eq!(self.app.project, edited);
        assert_eq!(self.app.file_path.as_ref(), Some(&self.source));
        assert!(self.app.dirty);
        assert!(self.app.history.can_undo());
        assert_eq!(self.app.last_autosave, last_autosave);
        assert_eq!(
            self.app.recovery_slot.as_ref().map(|slot| slot.path()),
            Some(self.recovery.as_path())
        );
        assert_eq!(fs::read(&self.recovery).unwrap(), self.recovery_bytes);
    }

    fn assert_source_unchanged(&self) {
        assert_eq!(fs::read(&self.source).unwrap(), self.original);
        assert_no_staging(&self.root.0);
    }

    fn assert_retry(&mut self, destination: Option<PathBuf>) {
        let path = destination.clone().unwrap_or_else(|| self.source.clone());
        let edited = self.app.project.clone();
        assert!(self.save(destination));
        assert_eq!(persistence::load(&path).unwrap(), edited);
        assert_eq!(self.app.project, edited);
        assert_eq!(self.app.file_path.as_ref(), Some(&path));
        assert!(!self.app.dirty);
        assert!(self.app.recovery_slot.is_none());
        assert!(!self.recovery.exists());
        let (message, error, _) = self.app.toast.as_ref().expect("save success notification");
        assert!(!error);
        assert_eq!(message, "作品を保存しました");
        if path == self.source {
            let backup = path
                .parent()
                .unwrap()
                .join(".nodes-backups/original.morph/previous.morph");
            assert_eq!(fs::read(backup).unwrap(), self.original);
        } else {
            assert_eq!(fs::read(&self.source).unwrap(), self.original);
        }
        assert_no_staging(&self.root.0);
    }
}

fn assert_no_staging(directory: &Path) {
    for entry in fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        assert!(
            !name.to_string_lossy().starts_with(".morphlet-"),
            "leaked staging file: {:?}",
            entry.path()
        );
        if entry.file_type().unwrap().is_dir() {
            assert_no_staging(&entry.path());
        }
    }
}

#[cfg(unix)]
struct PermissionGuard {
    path: PathBuf,
    original: fs::Permissions,
}

#[cfg(unix)]
impl PermissionGuard {
    fn new(path: &Path, mode: u32) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let guard = Self {
            path: path.to_path_buf(),
            original: fs::metadata(path).unwrap().permissions(),
        };
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        guard
    }
}

#[cfg(unix)]
impl Drop for PermissionGuard {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.path, self.original.clone());
    }
}

// Windows' directory READONLY attribute does not deny file creation. Use an
// actual deny ACE for this process's account, on a fresh fixture object only.
#[cfg(windows)]
struct AclGuard {
    path: PathBuf,
    trustee: String,
}

#[cfg(windows)]
impl AclGuard {
    fn new(path: &Path, rights: &str) -> Self {
        use std::process::Command;
        let output = Command::new("whoami.exe")
            .args(["/user", "/fo", "csv", "/nh"])
            .output()
            .unwrap();
        assert!(output.status.success(), "whoami /user failed");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let sid = stdout
            .trim()
            .rsplit(',')
            .next()
            .unwrap()
            .trim_matches('"');
        assert!(
            sid.starts_with("S-1-")
                && sid.bytes().all(|b| b.is_ascii_digit() || b == b'S' || b == b'-'),
            "unexpected SID: {sid}"
        );
        let guard = Self {
            path: path.to_path_buf(),
            trustee: format!("*{sid}"),
        };
        let rule = format!("{}:({rights})", guard.trustee);
        let result = Command::new("icacls.exe")
            .arg(path)
            .args(["/deny", &rule])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "icacls deny failed: {} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        guard
    }
}

#[cfg(windows)]
impl Drop for AclGuard {
    fn drop(&mut self) {
        // Only remove the explicit deny ACE on our own fixture object.
        let _ = std::process::Command::new("icacls.exe")
            .arg(&self.path)
            .args(["/remove:d", &self.trustee])
            .output();
    }
}

#[test]
fn missing_previous_save_directory_does_not_discard_the_active_document() {
    let mut fixture = Fixture::new();
    let workspace = fixture.source.parent().unwrap().to_path_buf();
    let moved = fixture.root.0.join("moved-workspace");
    fs::rename(&workspace, &moved).unwrap();
    fixture.assert_failed(None, "保存先のフォルダーが見つかりません");
    assert!(!workspace.exists(), "save unexpectedly recreated the directory");
    assert_eq!(
        fs::read(moved.join("original.morph")).unwrap(),
        fixture.original
    );
    assert_no_staging(&fixture.root.0);
    fs::rename(&moved, &workspace).unwrap();
    fixture.assert_source_unchanged();
    fixture.assert_retry(None);
}

#[cfg(any(unix, windows))]
#[test]
fn unwritable_directory_rejects_save_as_without_changing_source() {
    let mut fixture = Fixture::new();
    let directory = fixture.root.0.join("readonly");
    fs::create_dir(&directory).unwrap();
    let destination = directory.join("copy.morph");
    #[cfg(unix)]
    let guard = PermissionGuard::new(&directory, 0o555);
    #[cfg(windows)]
    let guard = AclGuard::new(&directory, "WD"); // FILE_ADD_FILE
    // Prove that the OS really denies creation (e.g. do not silently pass as root).
    let probe = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join("probe"));
    assert_eq!(probe.unwrap_err().kind(), ErrorKind::PermissionDenied);
    fixture.assert_failed(
        Some(destination.clone()),
        "保存用ファイルを作成できませんでした",
    );
    drop(guard);
    assert!(!destination.exists());
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
    fixture.assert_source_unchanged();
    fixture.assert_retry(Some(destination));
}

#[cfg(any(unix, windows))]
#[test]
fn access_denied_reading_existing_target_preserves_original_and_recovery() {
    let mut fixture = Fixture::new();
    // Permit metadata and staging, but deny reading the previous document for backup.
    #[cfg(unix)]
    let guard = PermissionGuard::new(&fixture.source, 0o200);
    #[cfg(windows)]
    let guard = AclGuard::new(&fixture.source, "RD"); // FILE_READ_DATA
    assert_eq!(
        File::open(&fixture.source).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    fixture.assert_failed(None, "作品を開けませんでした");
    drop(guard);
    fixture.assert_source_unchanged();
    assert!(!fixture.root.0.join("workspace/.nodes-backups").exists());
    fixture.assert_retry(None);
}

#[cfg(windows)]
#[test]
fn windows_sharing_violation_at_publish_preserves_original_and_allows_retry() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut fixture = Fixture::new();
    // Allow reads (including backup) but deny write/delete sharing, so the
    // actual replacement rename fails rather than the initial read.
    let lock = OpenOptions::new()
        .read(true)
        .share_mode(1) // FILE_SHARE_READ
        .open(&fixture.source)
        .unwrap();
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.original);
    fixture.assert_failed(None, "保存先を更新できませんでした");
    fixture.assert_source_unchanged();
    drop(lock);
    fixture.assert_retry(None);
}
