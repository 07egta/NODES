//! Windows-only subprocess fixture. Never change the parent environment or
//! write into the real user profile, an installation directory, or Program Files.
use super::recovery_path;
use crate::{node_shelf, ui_polish};
use nodes::{model::NodeKind, persistence, templates};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const CHILD_CASE: &str = "NODES_TEST_RUNTIME_CASE";
const CHILD_ROOT: &str = "NODES_TEST_RUNTIME_ROOT";
const CHILD_NAME: &str = "app::windows_standard_user_runtime::child";
const RECEIPT: &str = "WINDOWS_RUNTIME_CHILD_OK";

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn windows_runtime_paths_and_io() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stamp = format!(
        "{stamp}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let root = env::temp_dir().join(format!(
        "nodes-runtime-標準ユーザー-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir(&root).unwrap();
    let scratch = Scratch(root);
    let root = scratch.0.canonicalize().unwrap();
    let exe = env::current_exe().unwrap();

    for case in [
        "absolute",
        "missing",
        "empty",
        "relative",
        "drive-relative",
        "root-relative",
        "blocked",
    ] {
        let case_root = root.join(case);
        let working = case_root.join("working");
        let temp = case_root.join("temp");
        let profile = case_root.join("local profile");
        fs::create_dir_all(&working).unwrap();
        fs::create_dir(&temp).unwrap();
        if case == "blocked" {
            fs::write(&profile, b"not a directory").unwrap();
        }
        let mut cmd = Command::new(&exe);
        cmd.args(["--exact", CHILD_NAME, "--nocapture"])
            .current_dir(&working)
            .env(CHILD_CASE, case)
            .env(CHILD_ROOT, &case_root)
            .env("TEMP", &temp)
            .env("TMP", &temp);
        match case {
            "absolute" | "blocked" => cmd.env("LOCALAPPDATA", &profile),
            "missing" => cmd.env_remove("LOCALAPPDATA"),
            "empty" => cmd.env("LOCALAPPDATA", ""),
            "relative" => cmd.env("LOCALAPPDATA", "relative-profile"),
            "drive-relative" => cmd.env("LOCALAPPDATA", r"C:relative-profile"),
            "root-relative" => cmd.env("LOCALAPPDATA", r"\relative-profile"),
            _ => unreachable!(),
        };
        let result = cmd.output().unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && stdout.contains(&format!("{RECEIPT} {case}")),
            "{case}: {}\n{}\n{}",
            result.status,
            stdout,
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(fs::read_dir(&working).unwrap().count(), 0, "{case}");
    }
}

#[test]
fn child() {
    // The suite also discovers this helper by itself. Only the orchestrator
    // runs the real child cases and requires their explicit success receipts.
    let Ok(case) = env::var(CHILD_CASE) else {
        return;
    };
    let root = PathBuf::from(env::var_os(CHILD_ROOT).expect("fixture root"));
    assert!(root.is_absolute());
    assert_eq!(
        env::current_dir().unwrap().canonicalize().unwrap(),
        root.join("working").canonicalize().unwrap()
    );
    let profile = root.join("local profile");
    let settings = profile.join("NODES").join("settings.txt");
    let recovery = profile.join("NODES").join("recovery.morph");

    if case == "absolute" {
        assert_eq!(
            ui_polish::settings_path().as_deref(),
            Some(settings.as_path())
        );
        assert_eq!(recovery_path().as_deref(), Some(recovery.as_path()));
        assert!(!profile.exists());

        ui_polish::save_setting_line("theme=dark").unwrap();
        ui_polish::save_setting_line("ui_scale=1.2").unwrap();
        let snapshot = ui_polish::SettingsSnapshot::load();
        assert_eq!(snapshot.get("theme").as_deref(), Some("dark"));
        assert_eq!(snapshot.get("ui_scale").as_deref(), Some("1.2"));

        let favorites = [NodeKind::Number];
        let recents = [NodeKind::Circle];
        node_shelf::save_lists(&favorites, &recents).unwrap();
        let snapshot = ui_polish::SettingsSnapshot::load();
        let (loaded, recent, _) = node_shelf::restore_lists(&snapshot, || {
            panic!("an explicit favorites setting must not read the legacy file")
        });
        assert_eq!(loaded, favorites);
        assert_eq!(recent.kinds(), &recents);
        assert_eq!(snapshot.get("theme").as_deref(), Some("dark"));
        assert_eq!(snapshot.get("ui_scale").as_deref(), Some("1.2"));
        assert!(!settings.with_file_name("favorites.json").exists());

        let mut project = templates::create(0);
        project.name = "標準ユーザーの作品".into();
        let slot = persistence::RecoverySlot::new(&recovery).unwrap();
        assert!(slot.path().starts_with(profile.join("NODES")));
        slot.save(&project).unwrap();
        assert_eq!(persistence::load(slot.path()).unwrap().name, project.name);

        let documents = root.join("作品 documents");
        fs::create_dir(&documents).unwrap();
        let target = documents.join("形状.morph");
        persistence::save_with_backup(&target, &project).unwrap();
        let before = fs::read(&target).unwrap();
        project.name = "更新後".into();
        persistence::save_with_backup(&target, &project).unwrap();
        let backup = documents
            .join(".nodes-backups")
            .join("形状.morph")
            .join("previous.morph");
        assert_eq!(fs::read(&backup).unwrap(), before);
        assert_eq!(persistence::load(&target).unwrap().name, project.name);

        // A read-only target must fail without deleting the original or
        // rotating the previous good backup. Restore the attribute for cleanup.
        let current = fs::read(&target).unwrap();
        let original_permissions = fs::metadata(&target).unwrap().permissions();
        let mut readonly = original_permissions.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&target, readonly).unwrap();
        project.name = "拒否される変更".into();
        let denied = persistence::save_with_backup(&target, &project);
        fs::set_permissions(&target, original_permissions).unwrap();
        assert!(denied.is_err());
        assert_eq!(fs::read(&target).unwrap(), current);
        assert_eq!(fs::read(&backup).unwrap(), before);

        let temp = env::temp_dir().canonicalize().unwrap();
        assert_eq!(temp, root.join("temp").canonicalize().unwrap());
        let staging = temp.join("一時ファイル.morph");
        persistence::save(&staging, &project).unwrap();
        assert_eq!(persistence::load(&staging).unwrap().name, project.name);
        fs::remove_file(staging).unwrap();
        slot.clear().unwrap();
        assert_no_staging_files(&documents);
        assert_no_staging_files(&profile);
        assert_no_staging_files(&temp);
    } else if case == "blocked" {
        assert_eq!(
            ui_polish::settings_path().as_deref(),
            Some(settings.as_path())
        );
        assert_eq!(recovery_path().as_deref(), Some(recovery.as_path()));
        assert!(ui_polish::save_setting_line("theme=dark").is_err());
        assert!(node_shelf::save_lists(&[], &[]).is_err());
        assert!(persistence::RecoverySlot::new(&recovery).is_err());
        assert_eq!(fs::read(&profile).unwrap().as_slice(), b"not a directory");
    } else {
        assert!(matches!(
            case.as_str(),
            "missing" | "empty" | "relative" | "drive-relative" | "root-relative"
        ));
        assert!(ui_polish::settings_path().is_none());
        assert!(recovery_path().is_none());
        assert!(ui_polish::save_setting_line("theme=dark").is_err());
        assert!(node_shelf::save_lists(&[], &[]).is_err());
        assert!(ui_polish::SettingsSnapshot::load().get("theme").is_none());
        assert!(!profile.exists());
    }
    assert_eq!(fs::read_dir(".").unwrap().count(), 0);
    println!("{RECEIPT} {case}");
}

fn assert_no_staging_files(path: &Path) {
    for entry in fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            assert_no_staging_files(&entry.path());
        } else {
            assert!(!entry.file_name().to_string_lossy().ends_with(".tmp"));
        }
    }
}
