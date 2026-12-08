//! Real filesystem failures at the desktop manual-save boundary.
//! No UI state machine, persistence codec or fault injection is changed.

use super::*;
use std::fs::{self, File, OpenOptions};
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = (0..32)
            .find_map(|n| {
                let path = std::env::temp_dir().join(format!(
                    "nodes-save-fs-{}-{nonce}-{n}",
                    std::process::id()
                ));
                match fs::create_dir(&path) {
                    Ok(()) => Some(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                    Err(error) => panic!("create scratch: {error}"),
                }
            })
            .expect("reserve a fresh scratch directory");
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assert_no_staging(path: &Path) {
    for entry in fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        assert!(
            !entry.file_name().to_string_lossy().starts_with(".morphlet-"),
            "staging file left behind: {}",
            entry.path().display()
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
    checkpoint: PathBuf,
    checkpoint_bytes: Vec<u8>,
    autosave_clock: Instant,
}

impl Fixture {
    fn new() -> Self {
        let root = Scratch::new();
        let source = root.0.join("元作品.morph");
        let original_project = Project::new("before manual save", Graph::default());
        persistence::save(&source, &original_project).unwrap();
        let original = fs::read(&source).unwrap();
        let context = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(context);
        let mut app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
        assert_eq!(app.file_path.as_ref(), Some(&source));
        assert_eq!(app.project, original_project);

        app.history.checkpoint(&original_project);
        let number = app.project.graph.add(NodeKind::Number, [10., 20.]).unwrap();
        let add = app.project.graph.add(NodeKind::Add, [200., 20.]).unwrap();
        app.project.graph.connect(number, add, "a").unwrap();
        app.project.name = "保存前の編集済み作品".into();
        app.project.controls.push(number);
        app.project.validate().unwrap();
        app.dirty = true;
        app.last_autosave = Instant::now();
        let autosave_clock = app.last_autosave;
        let edited = app.project.clone();

        // Use a real, isolated recovery slot, never the user's profile.
        let slot =
            persistence::RecoverySlot::new(&root.0.join("recovery").join("legacy.morph")).unwrap();
        slot.save(&edited).unwrap();
        let checkpoint = slot.path().to_path_buf();
        let checkpoint_bytes = fs::read(&checkpoint).unwrap();
        app.recovery_slot = Some(slot);
        assert!(app.history.can_undo());
        Self {
            app,
            root,
            source,
            original,
            edited,
            checkpoint,
            checkpoint_bytes,
            autosave_clock,
        }
    }

    fn assert_failed(&self, expected: &str) {
        let (message, error, _) = self.app.toast.as_ref().expect("a save error must be reported");
        assert!(*error, "failed save was reported as success: {message}");
        assert!(!message.contains("作品を保存しました"), "{message}");
        assert!(message.contains(expected), "{message}");
        assert!(self.app.dirty);
        assert_eq!(self.app.file_path.as_ref(), Some(&self.source));
        assert_eq!(self.app.project, self.edited);
        assert!(self.app.history.can_undo());
        assert_eq!(self.app.last_autosave, self.autosave_clock);
        assert_eq!(
            self.app.recovery_slot.as_ref().unwrap().path(),
            self.checkpoint
        );
        assert_eq!(fs::read(&self.checkpoint).unwrap(), self.checkpoint_bytes);
        assert_eq!(fs::read(&self.source).unwrap(), self.original);
        assert_no_staging(&self.root.0);
    }

    fn retry(&mut self, target: &Path) {
        assert!(self.app.save_to(target.to_path_buf()));
        assert!(!self.app.dirty);
        assert_eq!(self.app.file_path.as_deref(), Some(target));
        assert_eq!(self.app.project, self.edited);
        assert_eq!(persistence::load(target).unwrap(), self.edited);
        assert!(self.app.recovery_slot.is_none());
        assert!(!self.checkpoint.exists());
        let (message, error, _) = self.app.toast.as_ref().unwrap();
        assert!(!*error, "retry failed: {message}");
        assert!(message.contains("作品を保存しました"), "{message}");
        assert_no_staging(&self.root.0);
        if target != self.source {
            assert_eq!(fs::read(&self.source).unwrap(), self.original);
        }
    }
}

#[test]
fn missing_parent_is_not_created_and_retry_publishes_edited_project() {
    let mut fixture = Fixture::new();
    let parent = fixture.root.0.join("not-created");
    let target = parent.join("new.morph");
    assert!(!fixture.app.save_to(target.clone()));
    fixture.assert_failed("フォルダーが見つかりません");
    assert!(!parent.exists(), "failure must not create a directory");
    fs::create_dir(&parent).unwrap();
    fixture.retry(&target);
}

#[cfg(any(unix, windows))]
enum Denial {
    CreateInDirectory,
    ReadFile,
}

// Use effective directory permissions, not Windows' cosmetic directory
// read-only attribute. Only these fresh scratch paths are restricted.
#[cfg(windows)]
struct Restriction {
    path: PathBuf,
    sid: String,
    active: bool,
}

#[cfg(windows)]
impl Restriction {
    fn new(path: &Path, denial: Denial) -> Self {
        use std::process::Command;

        let identity = Command::new("whoami.exe")
            .args(["/user", "/fo", "csv", "/nh"])
            .output()
            .expect("query the current test account SID");
        assert!(identity.status.success());
        let sid = String::from_utf8_lossy(&identity.stdout)
            .split('"')
            .find(|value| value.starts_with("S-1-"))
            .expect("whoami must provide the account SID")
            .to_owned();
        let rights = match denial {
            Denial::CreateInDirectory => "WD,AD",
            Denial::ReadFile => "RD",
        };
        let status = Command::new("icacls.exe")
            .arg(path)
            .arg("/deny")
            .arg(format!("*{sid}:({rights})"))
            .status()
            .expect("set scratch-only deny ACE");
        assert!(status.success(), "unable to set scratch ACL");
        Self {
            path: path.to_path_buf(),
            sid,
            active: true,
        }
    }

    fn remove(&self) -> bool {
        std::process::Command::new("icacls.exe")
            .arg(&self.path)
            .arg("/remove:d")
            .arg(format!("*{}", self.sid))
            .status()
            .is_ok_and(|status| status.success())
    }

    fn restore(mut self) {
        assert!(self.remove(), "unable to restore scratch ACL");
        self.active = false;
    }
}

#[cfg(windows)]
impl Drop for Restriction {
    fn drop(&mut self) {
        if self.active && !self.remove() {
            eprintln!("could not restore scratch ACL: {}", self.path.display());
        }
    }
}

#[cfg(unix)]
struct Restriction {
    path: PathBuf,
    original: Option<fs::Permissions>,
}

#[cfg(unix)]
impl Restriction {
    fn new(path: &Path, denial: Denial) -> Self {
        use std::os::unix::fs::PermissionsExt;

        let original = fs::metadata(path).unwrap().permissions();
        let mode = match denial {
            Denial::CreateInDirectory => 0o555,
            Denial::ReadFile => 0o200,
        };
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        Self {
            path: path.to_path_buf(),
            original: Some(original),
        }
    }

    fn restore(mut self) {
        fs::set_permissions(&self.path, self.original.as_ref().unwrap().clone()).unwrap();
        self.original = None;
    }
}

#[cfg(unix)]
impl Drop for Restriction {
    fn drop(&mut self) {
        if let Some(original) = self.original.take() {
            let _ = fs::set_permissions(&self.path, original);
        }
    }
}

#[cfg(any(unix, windows))]
#[test]
fn effectively_readonly_directory_refuses_staging_and_preserves_session() {
    let mut fixture = Fixture::new();
    let parent = fixture.root.0.join("読み取り専用");
    fs::create_dir(&parent).unwrap();
    let target = parent.join("new.morph");
    let restriction = Restriction::new(&parent, Denial::CreateInDirectory);
    let probe = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(parent.join("permission-probe"))
        .expect_err("fixture requires effective write denial (not elevated bypass)");
    assert_eq!(probe.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(!fixture.app.save_to(target.clone()));
    restriction.restore();
    fixture.assert_failed("保存用ファイルを作成できませんでした");
    assert!(!target.exists());
    assert_eq!(fs::read_dir(&parent).unwrap().count(), 0);
    fixture.retry(&target);
}

#[cfg(any(unix, windows))]
#[test]
fn unreadable_existing_target_refuses_backup_and_keeps_edit_for_retry() {
    let mut fixture = Fixture::new();
    let target = fixture.source.clone();
    let restriction = Restriction::new(&target, Denial::ReadFile);
    let probe = File::open(&target)
        .expect_err("fixture requires effective read denial (not elevated bypass)");
    assert_eq!(probe.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(!fixture.app.save(false));
    restriction.restore();
    fixture.assert_failed("作品を開けませんでした");
    fixture.retry(&target);
}

#[cfg(windows)]
#[test]
fn exclusive_windows_handle_blocks_read_and_save_until_released() {
    use std::os::windows::fs::OpenOptionsExt;

    let mut fixture = Fixture::new();
    let target = fixture.source.clone();
    let handle = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&target)
        .unwrap();
    let probe = File::open(&target).expect_err("exclusive handle must block another reader");
    assert_eq!(probe.raw_os_error(), Some(32)); // ERROR_SHARING_VIOLATION
    assert!(!fixture.app.save(false));
    drop(handle);
    fixture.assert_failed("作品を開けませんでした");
    fixture.retry(&target);
}

#[cfg(windows)]
#[test]
fn readable_windows_handle_without_delete_sharing_blocks_final_replacement() {
    use std::os::windows::fs::OpenOptionsExt;

    let mut fixture = Fixture::new();
    let target = fixture.source.clone();
    // FILE_SHARE_READ, but not FILE_SHARE_DELETE. Backup can read the old
    // project; the final rename must refuse to replace the occupied target.
    let handle = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&target)
        .unwrap();
    assert_eq!(fs::read(&target).unwrap(), fixture.original);
    assert!(!fixture.app.save(false));
    assert_eq!(fs::read(&target).unwrap(), fixture.original);
    drop(handle);
    fixture.assert_failed("保存先を更新できませんでした");
    fixture.retry(&target);
}
