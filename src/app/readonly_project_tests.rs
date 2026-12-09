//! Desktop open/save-as regressions at real filesystem boundaries.
use super::*;
use std::fs;
use std::sync::atomic::AtomicU64;
use std::time::{SystemTime, UNIX_EPOCH};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        loop {
            let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-readonly-project-{}-{stamp}-{id}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create scratch directory: {e}"),
            }
        }
    }

    fn project(&self, filename: &str, name: &str) -> PathBuf {
        let path = self.0.join(filename);
        let mut graph = Graph::default();
        graph.add(NodeKind::Number, [10., 20.]).unwrap();
        persistence::save(&path, &Project::new(name, graph)).unwrap();
        path
    }

    fn app(&self, path: &Path, ctx: &egui::Context) -> NodesApp {
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        NodesApp::new(
            &cc,
            Some(path.to_path_buf()),
            Some(self.0.join("unused.png")),
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct RestorePermissions(PathBuf, fs::Permissions);

impl RestorePermissions {
    fn readonly(path: &Path) -> Self {
        let original = fs::metadata(path).unwrap().permissions();
        let mut permissions = original.clone();
        permissions.set_readonly(true);
        fs::set_permissions(path, permissions).unwrap();
        Self(path.to_path_buf(), original)
    }
}

impl Drop for RestorePermissions {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, self.1.clone());
    }
}

#[test]
fn cold_open_readonly_source_routes_save_and_preserves_source() {
    let root = Scratch::new();
    let source = root.project("source.morph", "Original");
    let original = fs::read(&source).unwrap();
    let guard = RestorePermissions::readonly(&source);
    let ctx = egui::Context::default();
    let mut app = root.app(&source, &ctx);
    assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
    assert!(app.source_read_only);
    assert_eq!(app.project.name, "Original");
    assert!(!app.dirty);

    app.project.name = "Edited copy".into();
    app.dirty = true;
    let edited = app.project.clone();
    assert!(!app.save(false));
    assert_eq!(app.file_picker.as_ref().unwrap().task, FileTask::Save);
    assert!(!app.save_to(source.clone()));
    assert_eq!(app.project, edited);
    assert!(app.dirty);
    assert!(!root.0.join(".nodes-backups").exists());

    // Protection is tied to the opened source, not transient file permissions.
    drop(guard);
    assert!(!app.save_to(root.0.join(".").join("source.morph")));
    let missing = root.0.join("missing").join("copy.morph");
    assert!(!app.save_to(missing));
    let (message, error, _) = app.toast.as_ref().unwrap();
    assert!(*error);
    assert!(message.contains("書き込み可能な場所へ別名で保存"));
    assert!(app.source_read_only && app.dirty);
    assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
    assert_eq!(app.project, edited);

    let copies = root.0.join("copies");
    fs::create_dir(&copies).unwrap();
    let copy = copies.join("別名.morph");
    assert!(app.save_to(copy.clone()));
    assert!(!app.source_read_only && !app.dirty);
    assert_eq!(app.file_path.as_deref(), Some(copy.as_path()));
    assert_eq!(persistence::load(&copy).unwrap(), edited);
    app.project.name = "Second save".into();
    app.dirty = true;
    assert!(app.save(false));
    assert_eq!(persistence::load(&copy).unwrap().name, "Second save");
    assert_eq!(fs::read(&source).unwrap(), original);
    assert!(!root.0.join(".nodes-backups").exists());
}

#[test]
fn warm_open_refreshes_protection_only_after_successful_load() {
    let root = Scratch::new();
    let original = root.project("ordinary.morph", "Ordinary");
    let readonly = root.project("protected.morph", "Protected");
    let _guard = RestorePermissions::readonly(&readonly);
    let broken = root.0.join("broken.morph");
    fs::write(&broken, b"invalid project").unwrap();
    let ctx = egui::Context::default();
    let mut app = root.app(&original, &ctx);
    assert!(!app.source_read_only);
    app.perform(PendingAction::Open(readonly.clone()), &ctx);
    assert!(app.source_read_only);
    assert_eq!(app.project.name, "Protected");
    app.perform(PendingAction::Open(broken), &ctx);
    assert!(app.source_read_only);
    assert_eq!(app.file_path.as_deref(), Some(readonly.as_path()));
    assert_eq!(app.project.name, "Protected");
    app.perform(PendingAction::Open(original.clone()), &ctx);
    assert!(!app.source_read_only);
    assert_eq!(app.file_path.as_deref(), Some(original.as_path()));
    app.perform(PendingAction::Open(readonly), &ctx);
    app.perform(PendingAction::New, &ctx);
    assert!(!app.source_read_only);
    assert!(app.file_path.is_none());
}

#[test]
fn write_permission_revoked_after_open_redirects_normal_save() {
    let root = Scratch::new();
    let source = root.project("source.morph", "Original");
    let original = fs::read(&source).unwrap();
    let ctx = egui::Context::default();
    let mut app = root.app(&source, &ctx);
    assert!(!app.source_read_only);
    let guard = RestorePermissions::readonly(&source);
    app.project.name = "Unsaved".into();
    app.dirty = true;
    assert!(!app.save(false));
    assert!(!app.source_read_only && app.dirty);
    assert_eq!(app.file_picker.as_ref().unwrap().task, FileTask::Save);
    assert_eq!(fs::read(&source).unwrap(), original);
    assert!(!root.0.join(".nodes-backups").exists());
    // The user cancels the alternate destination and retries after the
    // original writable file becomes available again.
    app.file_picker = None;
    drop(guard);
    assert!(app.save(false));
    assert_eq!(persistence::load(&source).unwrap().name, "Unsaved");
}

#[cfg(unix)]
#[test]
fn effective_read_denial_cannot_replace_an_open_document() {
    use std::os::unix::fs::PermissionsExt;

    let root = Scratch::new();
    let source = root.project("source.morph", "Original");
    let denied = root.project("denied.morph", "Denied");
    let original_permissions = fs::metadata(&denied).unwrap().permissions();
    let _guard = RestorePermissions(denied.clone(), original_permissions);
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
    // Root/capability-enabled runners can bypass mode bits. Do not pretend
    // such a run exercised effective access denial.
    match fs::File::open(&denied) {
        Ok(_) => {
            eprintln!("skipped: runner bypasses Unix read permission bits");
            return;
        }
        Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied),
    }
    let ctx = egui::Context::default();
    let mut app = root.app(&source, &ctx);
    app.perform(PendingAction::Open(denied), &ctx);
    assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
    assert_eq!(app.project.name, "Original");
    assert!(!app.source_read_only);
}

#[cfg(windows)]
#[test]
fn external_windows_sharing_lock_allows_read_and_save_as_only() {
    use std::os::windows::fs::OpenOptionsExt;

    let root = Scratch::new();
    let source = root.project("source.morph", "Original");
    let original = fs::read(&source).unwrap();
    // Allow both read and write handles but deny DELETE sharing, as happens
    // when another application holds the file and prevents atomic replacement.
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0x0000_0003)
        .open(&source)
        .unwrap();
    assert!(readonly_project::protected(&source));
    let ctx = egui::Context::default();
    let mut app = root.app(&source, &ctx);
    assert!(app.source_read_only);
    assert_eq!(app.project.name, "Original");
    app.project.name = "Copy".into();
    app.dirty = true;
    assert!(!app.save(false));
    assert!(!app.save_to(source.clone()));
    let copy = root.0.join("copy.morph");
    assert!(app.save_to(copy.clone()));
    assert_eq!(persistence::load(&copy).unwrap().name, "Copy");
    assert!(!app.source_read_only);
    assert_eq!(fs::read(&source).unwrap(), original);
    drop(lock);

    // A handle denying read sharing cannot be opened at all. Do not replace
    // the current document with a blank or mislabeled fallback.
    let exclusive = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&source)
        .unwrap();
    app.perform(PendingAction::Open(source.clone()), &ctx);
    assert_eq!(app.file_path.as_deref(), Some(copy.as_path()));
    assert_eq!(app.project.name, "Copy");
    assert!(!app.source_read_only);
    drop(exclusive);
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[cfg(windows)]
#[test]
fn windows_dacl_readable_but_unwritable_source_and_denied_open() {
    use std::process::Command;

    // Scope the temporary ACL change to this test's own file and current SID.
    struct Denial {
        path: PathBuf,
        principal: String,
    }

    impl Denial {
        fn apply(path: &Path, access: &str) -> Self {
            let identity = Command::new("whoami")
                .args(["/user", "/fo", "csv", "/nh"])
                .output()
                .unwrap();
            assert!(identity.status.success());
            let identity = String::from_utf8_lossy(&identity.stdout);
            let sid = identity
                .trim()
                .rsplit(',')
                .next()
                .unwrap()
                .trim()
                .trim_matches('"');
            assert!(sid.starts_with("S-1-"));
            let guard = Self {
                path: path.to_path_buf(),
                principal: format!("*{sid}"),
            };
            let output = Command::new("icacls")
                .arg(path)
                .arg("/deny")
                .arg(format!("{}:({access})", guard.principal))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "cannot establish test ACL: {output:?}"
            );
            guard
        }
    }

    impl Drop for Denial {
        fn drop(&mut self) {
            let _ = Command::new("icacls")
                .arg(&self.path)
                .arg("/remove:d")
                .arg(&self.principal)
                .output();
        }
    }

    let root = Scratch::new();
    let source = root.project("source.morph", "Original");
    let unreadable = root.project("unreadable.morph", "Denied");
    let original = fs::read(&source).unwrap();
    let deny_write = Denial::apply(&source, "WD");
    assert!(!fs::metadata(&source).unwrap().permissions().readonly());
    assert_eq!(
        fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::PermissionDenied
    );
    let ctx = egui::Context::default();
    let mut app = root.app(&source, &ctx);
    assert!(app.source_read_only);
    assert_eq!(app.project.name, "Original");
    assert!(!app.save(false));
    assert!(!app.save_to(source.clone()));
    let deny_read = Denial::apply(&unreadable, "RD");
    assert_eq!(
        fs::File::open(&unreadable).unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
    app.perform(PendingAction::Open(unreadable), &ctx);
    assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
    assert!(app.source_read_only);
    assert_eq!(app.project.name, "Original");
    let copy = root.0.join("copy.morph");
    assert!(app.save_to(copy.clone()));
    assert_eq!(persistence::load(&copy).unwrap().name, "Original");
    assert!(!app.source_read_only);
    assert_eq!(fs::read(&source).unwrap(), original);
    drop(deny_read);
    drop(deny_write);
}
