//! Native project path regression on a Windows temporary filesystem.
//! Existing broad short/long-path coverage lives in cli_workflows and
//! windows_path_format_matrix. These cases pin literal names and component limits.
#![cfg(windows)]

use nodes::{persistence, templates};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-native-literal-paths-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn names(directory: &Path) -> BTreeSet<OsString> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect()
}

fn backup_path(path: &Path) -> PathBuf {
    path.parent()
        .unwrap()
        .join(".nodes-backups")
        .join(path.file_name().unwrap())
        .join("previous.morph")
}

fn check_two_saves(paths: &[PathBuf]) {
    let mut originals = Vec::new();
    let mut projects = Vec::new();

    // Create every file before replacing any. A normalization/whitespace
    // collision must fail this test rather than silently overwrite a sibling.
    for (index, path) in paths.iter().enumerate() {
        assert!(!path.exists(), "unexpected existing alias: {path:?}");
        let mut project = templates::create(0);
        project.name = format!("原本 {index} 🧩");
        persistence::save_with_backup(path, &project).unwrap();
        assert_eq!(persistence::load(path).unwrap(), project);
        assert!(!backup_path(path).exists());
        originals.push(fs::read(path).unwrap());
        projects.push(project);
    }

    for (index, path) in paths.iter().enumerate() {
        projects[index].name = format!("更新 {index} 🧩");
        persistence::save_with_backup(path, &projects[index]).unwrap();
        assert_eq!(fs::read(backup_path(path)).unwrap(), originals[index]);
        // A write to one literal name must not modify a not-yet-edited sibling.
        for (other, original) in paths.iter().zip(&originals).skip(index + 1) {
            assert_eq!(&fs::read(other).unwrap(), original);
            assert!(!backup_path(other).exists());
        }
    }

    for ((path, project), original) in paths.iter().zip(&projects).zip(&originals) {
        assert_eq!(persistence::load(path).unwrap(), *project);
        assert_eq!(&fs::read(backup_path(path)).unwrap(), original);
        assert_eq!(
            names(backup_path(path).parent().unwrap()),
            BTreeSet::from([OsString::from("previous.morph")])
        );
    }
}

#[test]
fn native_project_names_keep_normalization_width_and_leading_spaces_distinct() {
    let fixture = Fixture::new();
    let directory = fixture.0.join("日本語　設計 🧩 % #");
    fs::create_dir(&directory).unwrap();
    let basenames = [
        "作品 ガ A 🧩.morph",
        "作品 カ\u{3099} A 🧩.morph",
        "作品 ガ Ａ 🧩.morph",
        " 作品 ガ A 🧩.morph",
    ];
    let paths: Vec<_> = basenames.iter().map(|name| directory.join(name)).collect();
    check_two_saves(&paths);

    let expected: BTreeSet<_> = basenames.into_iter().map(OsString::from).collect();
    let mut root_entries = expected.clone();
    root_entries.insert(OsString::from(".nodes-backups"));
    assert_eq!(names(&directory), root_entries);
    assert_eq!(names(&directory.join(".nodes-backups")), expected);
}

#[test]
fn native_project_maximum_ntfs_component_keeps_distinct_parent_backups() {
    let fixture = Fixture::new();
    let directories = [
        fixture.0.join("設計 ガ 🧩"),
        fixture.0.join("設計 カ\u{3099} 🧩"),
    ];
    for directory in &directories {
        assert!(!directory.exists(), "unexpected directory alias");
        fs::create_dir(directory).unwrap();
    }

    // NTFS permits 255 UTF-16 code units per component. Count units, not
    // UTF-8 bytes or Unicode scalars; the supplementary character uses two.
    let prefix = "作品 🧩 ";
    let suffix = ".morph";
    let basename = format!(
        "{prefix}{}{suffix}",
        "x".repeat(255 - prefix.encode_utf16().count() - suffix.encode_utf16().count())
    );
    assert_eq!(basename.encode_utf16().count(), 255);
    let paths: Vec<_> = directories.iter().map(|dir| dir.join(&basename)).collect();
    check_two_saves(&paths);

    for directory in &directories {
        assert_eq!(
            names(directory),
            BTreeSet::from([OsString::from(&basename), OsString::from(".nodes-backups")])
        );
        assert_eq!(
            names(&directory.join(".nodes-backups")),
            BTreeSet::from([OsString::from(&basename)])
        );
    }
}
