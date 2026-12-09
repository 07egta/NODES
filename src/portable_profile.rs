//! Windows ZIP profile routing. No installer or project-format dependencies.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const DATA: &str = "NODES-data";

pub(super) struct Profile {
    root: Option<PathBuf>,
    warning: Option<String>,
}

impl Profile {
    fn blocked(reason: impl std::fmt::Display) -> Self {
        Self {
            root: None,
            warning: Some(format!(
                concat!(
                    "ポータブル版の設定・自動復旧を保存できません。通常版の設定には切り替えません。\n",
                    "書き込み可能なフォルダーへ NODES を移して起動してください。\n",
                    "作品の手動保存は別の場所を指定できます。\n{}"
                ),
                reason
            )),
        }
    }

    pub(super) fn file(&self, name: &str) -> Option<PathBuf> {
        self.root.as_ref().map(|root| root.join(name))
    }

    pub(super) fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }
}

fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn redirected(metadata: &fs::Metadata) -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions and other reparse points, not just symlinks.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(target_os = "windows"))]
    {
        metadata.file_type().is_symlink()
    }
}

fn installed_root_contains(dir: &Path, local: Option<&Path>) -> bool {
    local
        .filter(|path| path.is_absolute())
        .and_then(|path| path.join("Programs").join("NODES").canonicalize().ok())
        .is_some_and(|root| dir.starts_with(root))
}

/// Existing ZIP and NSIS payloads both contain BUILD-INFO.txt. Both NSIS
/// installers additionally create Uninstall.exe and use the same Programs
/// root. Installed evidence wins; a bare development binary stays unchanged.
/// An explicit marker also supports manually copied executable-only packages.
fn resolve(
    dir: &Path,
    local: Option<&Path>,
    probe: impl FnOnce(&Path) -> io::Result<()>,
) -> Option<Profile> {
    if installed_root_contains(dir, local) {
        return None;
    }
    let detect = || -> io::Result<bool> {
        if exists(&dir.join("Uninstall.exe"))? {
            return Ok(false);
        }
        for marker in ["BUILD-INFO.txt", "NODES.portable", DATA] {
            if exists(&dir.join(marker))? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    match detect() {
        Ok(false) => return None,
        Err(error) => return Some(Profile::blocked(error)),
        Ok(true) => {}
    }

    let root = dir.join(DATA);
    let prepare = || -> io::Result<()> {
        match fs::create_dir(&root) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        let metadata = fs::symlink_metadata(&root)?;
        if !metadata.is_dir() || redirected(&metadata) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "NODES-data must be a real directory, not a file or redirected directory",
            ));
        }
        probe(&root)
    };
    Some(match prepare() {
        Ok(()) => Profile {
            root: Some(root),
            warning: None,
        },
        Err(error) => Profile::blocked(format!("{}: {error}", root.display())),
    })
}

/// Test actual create/write/delete permission, not the Windows readonly
/// directory attribute. Never truncate an existing entry or remove a collision.
fn write_probe(root: &Path) -> io::Result<()> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = root.join(format!(".nodes-write-probe-{}-{stamp}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    let result = file.write_all(b"NODES");
    drop(file);
    let cleanup = fs::remove_file(path);
    result.and(cleanup)
}

// Match only the absolute profile created by startup::attempt, not an
// arbitrary direct --startup-probe invocation with the normal user profile.
fn isolated_probe(report: &Path, local: Option<&Path>) -> bool {
    if !report.is_absolute() {
        return false;
    }
    let profile = match report.file_name().and_then(|name| name.to_str()) {
        Some("preferred.log") => "preferred-profile",
        Some("software.log") => "software-profile",
        _ => return false,
    };
    report
        .parent()
        .is_some_and(|parent| local == Some(parent.join(profile).as_path()))
}

#[cfg(target_os = "windows")]
pub(super) fn current() -> Option<&'static Profile> {
    static PROFILE: std::sync::OnceLock<Option<Profile>> = std::sync::OnceLock::new();
    PROFILE
        .get_or_init(|| {
            // The existing startup-check child explicitly receives an isolated
            // LOCALAPPDATA. Do not probe or change the real portable profile.
            let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
            let args: Vec<_> = std::env::args_os().skip(1).take(2).collect();
            if args.first().is_some_and(|arg| arg == "--startup-probe")
                && args
                    .get(1)
                    .is_some_and(|report| isolated_probe(Path::new(report), local.as_deref()))
            {
                return None;
            }
            let dir = std::env::current_exe().and_then(|exe| {
                exe.parent()
                    .ok_or_else(|| io::Error::other("Executable has no parent"))?
                    .canonicalize()
            });
            match dir {
                Ok(dir) => resolve(&dir, local.as_deref(), write_probe),
                Err(error) => Some(Profile::blocked(error)),
            }
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::{model::NodeKind, persistence, templates};
    use std::collections::BTreeSet;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!(
                "nodes-portable-設定-{}-{stamp}",
                std::process::id()
            ));
            fs::create_dir(&root).unwrap();
            Self(root.canonicalize().unwrap())
        }

        fn dir(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(&path).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn portable_profile_isolates_settings_favorites_and_recovery() {
        let scratch = Scratch::new();
        let local = scratch.dir("local profile");
        let installed = scratch.dir("local profile/NODES");
        fs::write(installed.join("settings.txt"), b"theme=installed\n").unwrap();
        fs::write(installed.join("favorites.json"), b"installed favorites").unwrap();
        fs::write(installed.join("recovery.morph"), b"installed recovery").unwrap();

        let zip = scratch.dir("ZIP 日本語");
        fs::write(zip.join("BUILD-INFO.txt"), b"existing package").unwrap();
        let profile = resolve(&zip, Some(&local), write_probe).unwrap();
        assert!(profile.warning().is_none());
        let settings = profile.file("settings.txt").unwrap();
        assert_eq!(settings, zip.join(DATA).join("settings.txt"));
        assert_eq!(fs::read_dir(zip.join(DATA)).unwrap().count(), 0);
        super::super::save_setting_lines_to(&settings, &["theme=dark"]).unwrap();
        let favorites = BTreeSet::from([NodeKind::Number]);
        let favorites_path = profile.file("favorites.json").unwrap();
        persistence::save_bytes_atomic(&favorites_path, &serde_json::to_vec(&favorites).unwrap())
            .unwrap();
        let recovery = profile.file("recovery.morph").unwrap();
        let slot = persistence::RecoverySlot::new(&recovery).unwrap();
        let project = templates::create(0);
        slot.save(&project).unwrap();
        assert!(slot.path().starts_with(zip.join(DATA)));
        assert_eq!(persistence::load(slot.path()).unwrap().name, project.name);
        slot.clear().unwrap();

        let reopened = resolve(&zip, Some(&local), write_probe).unwrap();
        assert_eq!(reopened.file("settings.txt").unwrap(), settings);
        assert_eq!(fs::read_to_string(settings).unwrap(), "theme=dark\n");
        assert_eq!(
            serde_json::from_slice::<BTreeSet<NodeKind>>(&fs::read(favorites_path).unwrap())
                .unwrap(),
            favorites
        );
        let other = scratch.dir("other ZIP");
        fs::write(other.join("NODES.portable"), b"").unwrap();
        let independent = resolve(&other, Some(&local), write_probe).unwrap();
        assert!(!independent.file("settings.txt").unwrap().exists());
        assert_eq!(
            fs::read(installed.join("settings.txt")).unwrap(),
            b"theme=installed\n"
        );
        assert_eq!(
            fs::read(installed.join("favorites.json")).unwrap(),
            b"installed favorites"
        );
        assert_eq!(
            fs::read(installed.join("recovery.morph")).unwrap(),
            b"installed recovery"
        );
    }

    #[test]
    fn portable_profile_installer_and_developer_executables_keep_existing_route() {
        let scratch = Scratch::new();
        let local = scratch.dir("local");
        let known = scratch.dir("local/Programs/NODES/build");
        fs::write(known.join("BUILD-INFO.txt"), b"package").unwrap();
        // The known install root wins even if an uninstaller is missing.
        assert!(resolve(&known, Some(&local), |_| panic!("unexpected write")).is_none());
        let setup = scratch.dir("setup");
        fs::write(setup.join("BUILD-INFO.txt"), b"package").unwrap();
        fs::write(setup.join("Uninstall.exe"), b"uninstaller").unwrap();
        fs::write(setup.join("NODES.portable"), b"").unwrap();
        assert!(resolve(&setup, Some(&local), |_| panic!("unexpected write")).is_none());
        let bare = scratch.dir("bare");
        assert!(resolve(&bare, Some(&local), |_| panic!("unexpected write")).is_none());
        for dir in [known, setup, bare] {
            assert!(!dir.join(DATA).exists());
        }
    }

    #[test]
    fn portable_profile_blocked_never_redirects_or_overwrites() {
        let scratch = Scratch::new();
        let local = scratch.dir("local");
        let installed = scratch.dir("local/NODES");
        let sentinel = installed.join("settings.txt");
        fs::write(&sentinel, b"installed").unwrap();
        let collision = scratch.dir("collision");
        fs::write(collision.join("BUILD-INFO.txt"), b"package").unwrap();
        fs::write(collision.join(DATA), b"keep").unwrap();
        let blocked = resolve(&collision, Some(&local), write_probe).unwrap();
        assert!(blocked.file("settings.txt").is_none());
        assert!(blocked.file("favorites.json").is_none());
        assert!(blocked.file("recovery.morph").is_none());
        assert!(
            blocked
                .warning()
                .unwrap()
                .contains("通常版の設定には切り替えません")
        );
        assert_eq!(fs::read(collision.join(DATA)).unwrap(), b"keep");

        let readonly = scratch.dir("readonly");
        fs::write(readonly.join("BUILD-INFO.txt"), b"package").unwrap();
        let data = scratch.dir("readonly/NODES-data");
        let old = data.join("settings.txt");
        fs::write(&old, b"portable").unwrap();
        // Deterministic denial injection; the real Windows ACL test is manual.
        let denied = resolve(&readonly, Some(&local), |_| {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "fixture"))
        })
        .unwrap();
        assert!(denied.file("settings.txt").is_none());
        assert!(denied.warning().is_some());
        assert_eq!(fs::read(old).unwrap(), b"portable");
        assert_eq!(fs::read(sentinel).unwrap(), b"installed");
        assert_eq!(fs::read_dir(data).unwrap().count(), 1);
    }

    #[test]
    fn portable_profile_diagnostic_override_requires_isolated_report_profile() {
        let scratch = Scratch::new();
        let report = scratch.0.join("preferred.log");
        let profile = scratch.0.join("preferred-profile");
        assert!(isolated_probe(&report, Some(&profile)));
        assert!(!isolated_probe(&report, Some(&scratch.0)));
        assert!(!isolated_probe(&report, None));
        assert!(!isolated_probe(Path::new("preferred.log"), Some(&profile)));
    }

    #[cfg(unix)]
    #[test]
    fn portable_profile_rejects_redirected_data_directory() {
        let scratch = Scratch::new();
        let zip = scratch.dir("zip");
        let normal = scratch.dir("normal");
        fs::write(normal.join("settings.txt"), b"keep").unwrap();
        std::os::unix::fs::symlink(&normal, zip.join(DATA)).unwrap();
        let profile = resolve(&zip, None, write_probe).unwrap();
        assert!(profile.file("settings.txt").is_none());
        assert!(profile.warning().is_some());
        assert_eq!(fs::read(normal.join("settings.txt")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(normal).unwrap().count(), 1);
    }
}
