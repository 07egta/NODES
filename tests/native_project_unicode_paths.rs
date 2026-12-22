//! Windows-native project filename identity. The basic Unicode/long-path,
//! picker, and asset/output cases already live in #1580's merged fixtures.
#![cfg(windows)]

use nodes::model::{Graph, NodeKind};
use nodes::persistence::{self, Project};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDirectory(PathBuf);

impl TempDirectory {
    fn new(label: &str) -> Self {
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
        let path = std::env::temp_dir().join(format!(
            "nodes-native-path-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn project(title: &str, width: f64) -> Project {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Box, [0.0, 0.0]).unwrap();
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("width".into(), width);
    Project::new(title, graph)
}

fn assert_entries(directory: &Path, expected: &[&str]) {
    let actual: BTreeSet<OsString> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    let expected: BTreeSet<OsString> = expected.iter().map(|name| OsString::from(*name)).collect();
    assert_eq!(actual, expected, "{directory:?}");
}

fn backup_of(path: &Path) -> PathBuf {
    path.parent()
        .unwrap()
        .join(".nodes-backups")
        .join(path.file_name().unwrap())
        .join("previous.morph")
}

#[test]
fn unicode_native_project_distinct_normalization_forms() {
    let temp = TempDirectory::new("normalization");
    // These names differ in their actual UTF-16 code units. Do not normalize
    // them to NFC/NFD, trim the ideographic space, or compare by visual glyph.
    let folders = ["設計 caf\u{e9}\u{3000}", "設計 cafe\u{301}\u{3000}"];
    let first_name = "作品 caf\u{e9} 🧩.morph";
    let second_name = "作品 cafe\u{301} 🧩.morph";

    for (index, folder_name) in folders.iter().enumerate() {
        let folder = temp.0.join(folder_name);
        // Must create a separate directory, never silently reuse an alias.
        fs::create_dir(&folder).unwrap();
        let first = folder.join(first_name);
        let second = folder.join(second_name);
        let width = 10.0 + index as f64 * 10.0;
        let original_first = project("作品 A", width);
        let original_second = project("作品 B", width + 1.0);
        let changed_first = project("更新 A", width + 2.0);
        let changed_second = project("更新 B", width + 3.0);

        persistence::save_with_backup(&first, &original_first).unwrap();
        assert!(!second.exists(), "distinct filename was aliased");
        persistence::save_with_backup(&second, &original_second).unwrap();
        assert_entries(&folder, &[first_name, second_name]);
        assert_eq!(persistence::load(&first).unwrap(), original_first);
        assert_eq!(persistence::load(&second).unwrap(), original_second);
        let first_bytes = fs::read(&first).unwrap();
        let second_bytes = fs::read(&second).unwrap();

        persistence::save_with_backup(&first, &changed_first).unwrap();
        assert_eq!(persistence::load(&first).unwrap(), changed_first);
        assert_eq!(fs::read(backup_of(&first)).unwrap(), first_bytes);
        assert_eq!(fs::read(&second).unwrap(), second_bytes);
        assert!(!backup_of(&second).exists());

        let updated_first_bytes = fs::read(&first).unwrap();
        persistence::save_with_backup(&second, &changed_second).unwrap();
        assert_eq!(persistence::load(&second).unwrap(), changed_second);
        assert_eq!(fs::read(backup_of(&second)).unwrap(), second_bytes);
        assert_eq!(fs::read(&first).unwrap(), updated_first_bytes);
        assert_eq!(fs::read(backup_of(&first)).unwrap(), first_bytes);
        assert_entries(&folder, &[".nodes-backups", first_name, second_name]);
        assert_entries(&folder.join(".nodes-backups"), &[first_name, second_name]);
        assert_entries(backup_of(&first).parent().unwrap(), &["previous.morph"]);
        assert_entries(backup_of(&second).parent().unwrap(), &["previous.morph"]);
    }

    assert_entries(&temp.0, &folders);
    for (index, folder_name) in folders.iter().enumerate() {
        let folder = temp.0.join(folder_name);
        let width = 10.0 + index as f64 * 10.0;
        assert_eq!(
            persistence::load(&folder.join(first_name)).unwrap(),
            project("更新 A", width + 2.0)
        );
        assert_eq!(
            persistence::load(&folder.join(second_name)).unwrap(),
            project("更新 B", width + 3.0)
        );
    }
}

#[test]
fn unicode_native_project_maximum_ntfs_component() {
    let temp = TempDirectory::new("max-component");
    let folder = temp.0.join("設計 🧩 data");
    fs::create_dir(&folder).unwrap();
    // 120 supplementary characters (240 UTF-16 units), 9 BMP units,
    // plus the six-unit extension: exactly 255 UTF-16 units on NTFS.
    let filename = format!("{}設計 作品　ＡＢＣ.morph", "🧩".repeat(120));
    assert_eq!(filename.encode_utf16().count(), 255);
    let path = folder.join(&filename);
    let original = project("最初の作品", 15.0);
    let changed = project("編集後の作品", 30.0);

    persistence::save_with_backup(&path, &original).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), original);
    assert_entries(&folder, &[filename.as_str()]);
    let previous = fs::read(&path).unwrap();

    persistence::save_with_backup(&path, &changed).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), changed);
    let backup = backup_of(&path);
    assert_eq!(fs::read(&backup).unwrap(), previous);
    assert_eq!(persistence::load(&backup).unwrap(), original);
    assert_entries(&folder, &[".nodes-backups", filename.as_str()]);
    assert_entries(&folder.join(".nodes-backups"), &[filename.as_str()]);
    assert_entries(backup.parent().unwrap(), &["previous.morph"]);
}
