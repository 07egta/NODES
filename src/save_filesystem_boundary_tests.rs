//! Exercise real desktop save error handling against private filesystem fixtures.
//! No picker, codec, renderer, or production save implementation is replaced.
use super::*;
use std::{
    fs, io,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        loop {
            let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-save-boundary-{}-{stamp}-{sequence}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("cannot create private fixture: {error}"),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assert_no_staging(directory: &Path) {
    for entry in fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        assert!(
            !name.to_string_lossy().starts_with(".morphlet-"),
            "leftover staging file: {:?}",
            entry.path()
        );
        if entry.file_type().unwrap().is_dir() {
            assert_no_staging(&entry.path());
        }
    }
}

struct Fixture {
    app: NodesApp,
    root: Scratch,
    source: PathBuf,
    original: Vec<u8>,
    edited: Project,
    recovery: PathBuf,
    recovery_bytes: Vec<u8>,
    last_autosave: Instant,
}

impl Fixture {
    fn new() -> Self {
        let root = Scratch::new();
        let source = root.0.join("original.morph");
        let initial = Project::new("Before edit", Graph::default());
        persistence::save(&source, &initial).unwrap();
        let original = fs::read(&source).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
        assert_eq!(app.project, initial);
        assert_eq!(app.file_path.as_ref(), Some(&source));
        app.history.checkpoint(&app.project);
        app.project.name = "編集中の作品".into();
        let id = app.project.graph.add(NodeKind::Number, [10., 20.]).unwrap();
        app.project
            .graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("value".into(), 42.);
        app.dirty = true;
        let edited = app.project.clone();
        let slot = persistence::RecoverySlot::new(&root.0.join("recovery.morph")).unwrap();
        slot.save(&edited).unwrap();
        let recovery = slot.path().to_path_buf();
        let recovery_bytes = fs::read(&recovery).unwrap();
        app.recovery_slot = Some(slot);
        let last_autosave = app.last_autosave;
        Self {
            app,
            root,
            source,
            original,
            edited,
            recovery,
            recovery_bytes,
            last_autosave,
        }
    }

    fn fail(&mut self, save_as: Option<&Path>, expected: &str) {
        // A stale successful toast must be replaced, not left on screen.
        self.app.notify("作品を保存しました", false);
        let result = match save_as {
            Some(path) => self.app.save_to(path.to_path_buf()),
            None => self.app.save(false),
        };
        assert!(!result, "a failed write reported success");
        let (message, is_error, _) = self.app.toast.as_ref().expect("missing save error");
        assert!(
            *is_error,
            "save failure was presented as success: {message}"
        );
        assert!(message.contains(expected), "unexpected error: {message}");
        assert!(!message.contains("作品を保存しました"));
        assert!(self.app.dirty);
        assert_eq!(self.app.project, self.edited);
        assert_eq!(self.app.file_path.as_ref(), Some(&self.source));
        assert!(self.app.history.can_undo());
        assert_eq!(self.app.last_autosave, self.last_autosave);
        assert_eq!(
            self.app.recovery_slot.as_ref().unwrap().path(),
            self.recovery.as_path()
        );
        assert_eq!(fs::read(&self.recovery).unwrap(), self.recovery_bytes);
        assert_eq!(fs::read(&self.source).unwrap(), self.original);
        assert_no_staging(&self.root.0);
    }

    fn retry(&mut self, save_as: Option<&Path>) {
        let result = match save_as {
            Some(path) => self.app.save_to(path.to_path_buf()),
            None => self.app.save(false),
        };
        assert!(result, "retry did not save: {:?}", self.app.toast);
        let target = save_as.unwrap_or(&self.source);
        assert_eq!(self.app.file_path.as_deref(), Some(target));
        assert!(!self.app.dirty);
        assert_eq!(self.app.project, self.edited);
        assert_eq!(persistence::load(target).unwrap(), self.edited);
        let (message, is_error, _) = self.app.toast.as_ref().unwrap();
        assert!(!*is_error);
        assert_eq!(message, "作品を保存しました");
        assert!(self.app.recovery_slot.is_none());
        assert!(!self.recovery.exists());
        if save_as.is_some() {
            assert_eq!(fs::read(&self.source).unwrap(), self.original);
        }
        assert_no_staging(&self.root.0);
    }
}

struct RestorePermissions<'a> {
    path: &'a Path,
    original: fs::Permissions,
}

impl Drop for RestorePermissions<'_> {
    fn drop(&mut self) {
        let _ = fs::set_permissions(self.path, self.original.clone());
    }
}

#[test]
fn missing_parent_and_readonly_file_never_publish_a_success_toast() {
    let mut f = Fixture::new();
    let parent = f.root.0.join("missing");
    let missing = parent.join("copy.morph");
    f.fail(Some(&missing), "保存先のフォルダーが見つかりません");
    assert!(!parent.exists());

    let copy = f.root.0.join("readonly.morph");
    fs::copy(&f.source, &copy).unwrap();
    let original = fs::metadata(&copy).unwrap().permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    let restore = RestorePermissions {
        path: &copy,
        original,
    };
    fs::set_permissions(&copy, readonly).unwrap();
    f.fail(Some(&copy), "保存先は読み取り専用");
    assert_eq!(fs::read(&copy).unwrap(), f.original);
    drop(restore);
    f.retry(Some(&copy));
}

#[cfg(windows)]
struct Deny<'a>(&'a Path);

#[cfg(windows)]
impl<'a> Deny<'a> {
    fn new(path: &'a Path, rights: &str) -> Self {
        let guard = Self(path);
        // Fresh private fixture only: deny a well-known SID, no recursion or inheritance.
        let output = std::process::Command::new("icacls.exe")
            .arg(path)
            .arg("/deny")
            .arg(format!("*S-1-1-0:({rights})"))
            .output()
            .unwrap();
        assert!(output.status.success(), "icacls failed: {output:?}");
        guard
    }
}

#[cfg(windows)]
impl Drop for Deny<'_> {
    fn drop(&mut self) {
        let result = std::process::Command::new("icacls.exe")
            .arg(self.0)
            .args(["/remove:d", "*S-1-1-0"])
            .output();
        match result {
            Ok(output) if output.status.success() => {}
            other => eprintln!("fixture ACL restore failed: {other:?}"),
        }
    }
}

#[cfg(windows)]
#[test]
fn windows_readonly_directory_preserves_desktop_state_for_new_and_existing_paths() {
    let mut f = Fixture::new();
    let folder = f.root.0.join("読み取り専用");
    fs::create_dir(&folder).unwrap();
    let existing = folder.join("existing.morph");
    let new_path = folder.join("new.morph");
    fs::copy(&f.source, &existing).unwrap();
    let deny = Deny::new(&folder, "WD,AD");
    // The directory READONLY attribute alone is not a Windows write restriction.
    let probe = folder.join("probe");
    let error = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    f.fail(Some(&existing), "保存用ファイルを作成できませんでした");
    f.fail(Some(&new_path), "保存用ファイルを作成できませんでした");
    assert_eq!(fs::read(&existing).unwrap(), f.original);
    assert!(!new_path.exists());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    drop(deny);
    f.retry(Some(&existing));
}

#[cfg(windows)]
#[test]
fn windows_access_denied_reading_existing_destination_preserves_desktop_state() {
    let mut f = Fixture::new();
    let target = f.root.0.join("denied.morph");
    fs::copy(&f.source, &target).unwrap();
    let deny = Deny::new(&target, "RD");
    assert_eq!(
        fs::read(&target).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    // The directory is writable, but the validated previous bytes cannot be read.
    f.fail(Some(&target), "作品を開けませんでした");
    drop(deny);
    assert_eq!(fs::read(&target).unwrap(), f.original);
    f.retry(Some(&target));
}

#[cfg(windows)]
#[test]
fn windows_live_handle_blocks_replacement_but_retry_saves_the_same_edit() {
    use std::os::windows::fs::OpenOptionsExt;

    let mut f = Fixture::new();
    // Allow read/write sharing, deliberately omit FILE_SHARE_DELETE so
    // the backup can be read and the final rename is the failing boundary.
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&f.source)
        .unwrap();
    let error = fs::OpenOptions::new()
        .access_mode(0x0001_0000) // DELETE
        .share_mode(7)
        .open(&f.source)
        .unwrap_err();
    assert_eq!(error.raw_os_error(), Some(32)); // ERROR_SHARING_VIOLATION
    assert_eq!(fs::read(&f.source).unwrap(), f.original);
    f.fail(None, "保存先を更新できませんでした");
    // Backup publication precedes the final rename; two renames are not
    // a transaction. Only the current document and recovery are guaranteed here.
    drop(handle);
    f.retry(None);
    let backup = f
        .root
        .0
        .join(".nodes-backups/original.morph/previous.morph");
    assert_eq!(fs::read(backup).unwrap(), f.original);
}
