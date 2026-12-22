//! Real filesystem failures at the desktop save boundary (not injected codec errors).
use super::*;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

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
}

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-save-boundary-{}-{nonce}",
            std::process::id()
        )));
        fs::create_dir(&root.0).unwrap();
        let source = root.0.join("source.morph");
        let mut graph = Graph::default();
        let number = graph.add(NodeKind::Number, [10., 20.]).unwrap();
        let add = graph.add(NodeKind::Add, [60., 20.]).unwrap();
        graph.connect(number, add, "a").unwrap();
        let baseline = Project::new("Saved project", graph);
        persistence::save(&source, &baseline).unwrap();
        let original = fs::read(&source).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
        assert_eq!(app.file_path.as_ref(), Some(&source));
        assert!(!app.dirty);
        app.history.checkpoint(&baseline);
        app.project.name = "Unsaved project".into();
        app.project
            .graph
            .add(NodeKind::Number, [110., 20.])
            .unwrap();
        app.dirty = true;
        Self {
            app,
            root,
            source,
            original,
        }
    }

    fn attempt(&mut self, destination: &Path) -> bool {
        if destination == self.source {
            self.app.save(false)
        } else {
            // These non-current destinations are deliberately used without overwrite consent.
            self.app.save_to(destination.to_path_buf())
        }
    }

    fn assert_failed(&mut self, destination: &Path) {
        let edited = self.app.project.clone();
        let autosave = self.app.last_autosave;
        assert!(self.app.history.can_undo());
        // A previous success must not survive a failed attempt as the current toast.
        self.app.notify("作品を保存しました", false);
        assert!(!self.attempt(destination));
        let (message, error) = self
            .app
            .toast
            .active()
            .map(|t| (&t.message, &t.error))
            .expect("save failure notification");
        assert!(*error, "save failure reported as success: {message}");
        assert!(!message.is_empty());
        assert_ne!(message, "作品を保存しました");
        assert_eq!(self.app.project, edited);
        assert_eq!(self.app.file_path.as_ref(), Some(&self.source));
        assert!(self.app.dirty);
        assert!(self.app.history.can_undo());
        assert_eq!(self.app.last_autosave, autosave);
        assert!(!self.app.allow_close);
    }

    fn assert_original_unchanged(&self) {
        assert_eq!(fs::read(&self.source).unwrap(), self.original);
        assert_no_staging(&self.root.0);
    }

    fn retry(&mut self, destination: &Path) {
        let edited = self.app.project.clone();
        // The toast queue keeps an earlier failure on screen until it expires;
        // check the notification produced by this attempt alone.
        self.app.toast = Default::default();
        assert!(self.attempt(destination));
        assert_eq!(self.app.file_path.as_deref(), Some(destination));
        assert!(!self.app.dirty);
        let (message, error) = self
            .app
            .toast
            .active()
            .map(|t| (&t.message, &t.error))
            .expect("save success notification");
        assert!(!*error, "successful retry reported as error: {message}");
        assert_eq!(persistence::load(destination).unwrap(), edited);
        assert_no_staging(&self.root.0);
        if destination != self.source {
            assert_eq!(fs::read(&self.source).unwrap(), self.original);
        }
    }
}

fn assert_no_staging(directory: &Path) {
    for entry in fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        assert!(
            !(name.starts_with(".morphlet-") && name.ends_with(".tmp")),
            "staging file leaked: {:?}",
            entry.path()
        );
        if entry.file_type().unwrap().is_dir() {
            assert_no_staging(&entry.path());
        }
    }
}

#[test]
fn missing_parent_reports_failure_and_allows_retry_after_creation() {
    let mut f = Fixture::new();
    let parent = f.root.0.join("missing");
    let target = parent.join("new.morph");
    f.assert_failed(&target);
    assert!(!parent.exists(), "save unexpectedly created a parent");
    f.assert_original_unchanged();
    fs::create_dir(&parent).unwrap();
    f.retry(&target);
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct RestoreMode {
        path: PathBuf,
        mode: u32,
    }

    impl RestoreMode {
        fn apply(path: &Path, mode: u32) -> Self {
            let original = fs::metadata(path).unwrap().permissions().mode();
            let guard = Self {
                path: path.to_path_buf(),
                mode: original,
            };
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
            guard
        }
    }

    impl Drop for RestoreMode {
        fn drop(&mut self) {
            if let Err(error) =
                fs::set_permissions(&self.path, fs::Permissions::from_mode(self.mode))
            {
                eprintln!("Could not restore test directory permissions: {error}");
            }
        }
    }

    fn check_restricted_directory(mode: u32) {
        let mut f = Fixture::new();
        let parent = f.root.0.join("restricted");
        fs::create_dir(&parent).unwrap();
        let target = parent.join("new.morph");
        let probe = parent.join("permission-probe");
        let guard = RestoreMode::apply(&parent, mode);
        match OpenOptions::new().write(true).create_new(true).open(&probe) {
            Ok(file) => {
                // Elevated processes can bypass Unix mode bits. Do not mistake
                // such an environment for a successful denial experiment.
                drop(file);
                drop(guard);
                fs::remove_file(probe).unwrap();
                eprintln!("SKIP: effective identity bypasses directory mode {mode:o}");
                return;
            }
            Err(error) => assert_eq!(error.kind(), ErrorKind::PermissionDenied),
        }
        f.assert_failed(&target);
        drop(guard);
        assert!(!target.exists());
        f.assert_original_unchanged();
        f.retry(&target);
    }

    #[test]
    fn readable_but_nonwritable_directory_keeps_active_project() {
        check_restricted_directory(0o555);
    }

    #[test]
    fn inaccessible_directory_keeps_active_project() {
        check_restricted_directory(0o000);
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::process::Command;

    // A Windows directory's read-only attribute is not a write-access boundary.
    // Use a real, explicit DACL deny for only the current SID and a scratch path.
    struct DenyAccess {
        path: PathBuf,
        principal: String,
    }

    impl DenyAccess {
        fn apply(path: &Path, permission: &str) -> Self {
            let identity = Command::new("whoami")
                .args(["/user", "/fo", "csv", "/nh"])
                .output()
                .unwrap();
            assert!(identity.status.success(), "whoami failed");
            let identity = String::from_utf8_lossy(&identity.stdout);
            let sid = identity
                .trim()
                .rsplit(',')
                .next()
                .unwrap()
                .trim()
                .trim_matches('"');
            assert!(sid.starts_with("S-1-"), "expected a Windows SID");
            let guard = Self {
                path: path.to_path_buf(),
                principal: format!("*{sid}"),
            };
            let rule = format!("{}:({permission})", guard.principal);
            let output = Command::new("icacls")
                .arg(path)
                .arg("/deny")
                .arg(rule)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "failed to establish scratch DACL: {:?}",
                output
            );
            guard
        }
    }

    impl Drop for DenyAccess {
        fn drop(&mut self) {
            match Command::new("icacls")
                .arg(&self.path)
                .arg("/remove:d")
                .arg(&self.principal)
                .output()
            {
                Ok(output) if output.status.success() => {}
                other => eprintln!("Could not remove scratch DACL deny: {other:?}"),
            }
        }
    }

    #[test]
    fn readable_directory_denies_file_creation_and_save_as() {
        let mut f = Fixture::new();
        let parent = f.root.0.join("restricted");
        fs::create_dir(&parent).unwrap();
        let target = parent.join("new.morph");
        let probe = parent.join("permission-probe");
        let guard = DenyAccess::apply(&parent, "WD"); // FILE_ADD_FILE
        assert!(fs::read_dir(&parent).is_ok());
        let error = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
            .expect_err("DACL must actually deny file creation");
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        f.assert_failed(&target);
        drop(guard);
        assert!(!target.exists());
        f.assert_original_unchanged();
        f.retry(&target);
    }

    #[test]
    fn access_denied_to_existing_project_preserves_bytes_and_edits() {
        let mut f = Fixture::new();
        let target = f.source.clone();
        let guard = DenyAccess::apply(&target, "RD"); // FILE_READ_DATA
        let error = fs::File::open(&target).expect_err("DACL must actually deny reading");
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        f.assert_failed(&target);
        drop(guard);
        f.assert_original_unchanged();
        f.retry(&target);
    }

    #[test]
    fn sharing_violation_at_replacement_preserves_existing_project_and_allows_retry() {
        let mut f = Fixture::new();
        let target = f.source.clone();
        // Permit reads and writes, but not deletion/replacement while the
        // handle is open. This lets the save reach the final rename boundary.
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0x0000_0003) // FILE_SHARE_READ | FILE_SHARE_WRITE
            .open(&target)
            .unwrap();
        let error = OpenOptions::new()
            .access_mode(0x0001_0000) // DELETE
            .share_mode(0x0000_0007)
            .open(&target)
            .expect_err("the open handle must prevent DELETE access");
        assert_eq!(error.raw_os_error(), Some(32)); // ERROR_SHARING_VIOLATION
        f.assert_failed(&target);
        // Check specifically that this reached replacement, not a codec or
        // backup validation failure. The current destination remains readable.
        let (message, _) = f
            .app
            .toast
            .active()
            .map(|t| (&t.message, &t.error))
            .unwrap();
        assert!(
            message.contains("保存先を更新できませんでした"),
            "{message}"
        );
        f.assert_original_unchanged();
        drop(lock);
        f.retry(&target);
    }
}
