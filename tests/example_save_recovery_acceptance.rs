//! Save / overwrite-failure / reopen / recovery acceptance for every bundled
//! example, exercised only through the public library API.
//!
//! The data-preservation contract under test is the one required before the
//! first Windows release: a manual save is byte-stable, a failed overwrite
//! never replaces the previous document, reopening preserves graph parameters
//! bit for bit, and every automatic recovery snapshot can be found, opened and
//! explicitly rejected when corrupt. These are file-level checks; they do not
//! start the GUI and cannot prove dialogs, IME or power-loss behaviour on a
//! real machine.

use nodes::persistence::{self, MAX_PROJECT_BYTES, Project};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let sequence = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-save-recovery-{label}-{}-{time}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("create private acceptance directory");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn flat_name(relative: &str) -> String {
    relative.replace('/', "_").replace('\\', "_")
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("read {}: {error}", path.display()))
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|error| format!("write {}: {error}", path.display()))
}

fn bundled_examples() -> Vec<(String, PathBuf)> {
    fn visit(root: &Path, directory: &Path, found: &mut Vec<(String, PathBuf)>) {
        let mut entries: Vec<PathBuf> = fs::read_dir(directory)
            .unwrap_or_else(|error| panic!("read examples in {}: {error}", directory.display()))
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                visit(root, &path, found);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "morph")
            {
                let relative = path
                    .strip_prefix(root)
                    .expect("every example lives under the examples root")
                    .to_string_lossy()
                    .replace('\\', "/");
                found.push((relative, path));
            }
        }
    }

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut found = Vec::new();
    visit(&root, &root, &mut found);
    assert!(
        found.len() >= 90,
        "expected the bundled example set, found {}",
        found.len()
    );
    found
}

/// Compare the structural value plus the representations that `PartialEq`
/// cannot see: signed zero in parameters and float bits in the view state.
fn project_unchanged(actual: &Project, expected: &Project) -> Result<(), String> {
    if actual != expected {
        return Err("reopened project data changed".into());
    }
    if !persistence::same_parameter_bits(&actual.graph, &expected.graph) {
        return Err("parameter bits changed (+0/-0 or NaN representation)".into());
    }
    if actual.pan.map(f32::to_bits) != expected.pan.map(f32::to_bits) {
        return Err("canvas pan bits changed".into());
    }
    if actual.zoom.to_bits() != expected.zoom.to_bits() {
        return Err("canvas zoom bits changed".into());
    }
    Ok(())
}

fn staging_files(directory: &Path) -> Vec<PathBuf> {
    fs::read_dir(directory)
        .expect("read acceptance directory")
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(".morphlet-"))
        })
        .collect()
}

fn save_and_reopen(project: &Project, destination: &Path) -> Result<(), String> {
    project.validate()?;
    let encoded = persistence::encode_normal_copy(project)?;
    if encoded.len() > MAX_PROJECT_BYTES {
        return Err(format!(
            "encoded project is {} bytes, above the {} byte limit",
            encoded.len(),
            MAX_PROJECT_BYTES
        ));
    }
    persistence::save(destination, project)?;
    let saved = read_file(destination)?;
    if saved != encoded {
        return Err(format!(
            "saved bytes differ from encode_normal_copy ({} vs {} bytes)",
            saved.len(),
            encoded.len()
        ));
    }
    let reopened = persistence::load(destination)?;
    project_unchanged(&reopened, project)?;
    // Overwriting the same path with the reopened document must also succeed
    // and converge, which catches state that only survives the first write.
    persistence::save(destination, &reopened)?;
    let again = persistence::load(destination)?;
    project_unchanged(&again, project)
}

fn backup_path(destination: &Path) -> PathBuf {
    let name = destination
        .file_name()
        .expect("acceptance destination has a file name");
    destination
        .parent()
        .expect("acceptance destination has a parent")
        .join(".nodes-backups")
        .join(name)
        .join("previous.morph")
}

fn overwrite_failure_keeps_previous(
    destination: &Path,
    project: &Project,
    replacement: &Project,
) -> Result<Vec<u8>, String> {
    persistence::save(destination, project)?;
    let previous = read_file(destination)?;
    let original_permissions = fs::metadata(destination)
        .map_err(|error| format!("metadata before read-only test: {error}"))?
        .permissions();
    let mut readonly = original_permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(destination, readonly)
        .map_err(|error| format!("make destination read-only: {error}"))?;

    let direct = persistence::save(destination, replacement);
    let with_backup = persistence::save_with_backup(destination, replacement);

    // Restore before any assertion can panic and leave a read-only temp file.
    fs::set_permissions(destination, original_permissions)
        .map_err(|error| format!("restore destination permissions: {error}"))?;

    let after = read_file(destination)?;
    if after != previous {
        return Err("read-only overwrite changed the previous document bytes".into());
    }
    match direct {
        Err(error) if error.contains("読み取り専用") => {}
        Err(error) => return Err(format!("read-only save failed unexpectedly: {error}")),
        Ok(()) => return Err("read-only save unexpectedly replaced the document".into()),
    }
    match with_backup {
        Err(error) if error.contains("読み取り専用") => {}
        Err(error) => {
            return Err(format!(
                "read-only backup save failed unexpectedly: {error}"
            ));
        }
        Ok(()) => return Err("read-only backup save unexpectedly replaced the document".into()),
    }
    Ok(previous)
}

fn verify_recovery_slot(
    slot: &persistence::RecoverySlot,
    legacy: &Path,
    project: &Project,
    replacement: &Project,
) -> Result<(), String> {
    slot.save(project)?;
    let first_bytes = read_file(slot.path())?;
    if !slot.path().is_file() {
        return Err("recovery snapshot file was not created".into());
    }
    if !persistence::list_recovery_paths(legacy)?
        .iter()
        .any(|path| path == slot.path())
    {
        return Err("recovery snapshot was not listed as a candidate".into());
    }
    project_unchanged(&persistence::load(slot.path())?, project)?;

    // A second checkpoint keeps the first one as the known-good fallback.
    slot.save(replacement)?;
    let fallback = slot.path().with_file_name("previous.morph");
    if read_file(&fallback)? != first_bytes {
        return Err("the previous recovery checkpoint was not retained byte for byte".into());
    }
    project_unchanged(&persistence::load(&fallback)?, project)?;
    project_unchanged(&persistence::load(slot.path())?, replacement)?;

    // A truncated latest snapshot must be refused, without hiding the fallback.
    write_file(slot.path(), b"{truncated")?;
    if persistence::load(slot.path()).is_ok() {
        return Err("a corrupt recovery snapshot was accepted".into());
    }
    project_unchanged(&persistence::load(&fallback)?, project)?;
    let candidates = persistence::list_recovery_paths(legacy)?;
    if !candidates.iter().any(|path| path == slot.path()) {
        return Err("the corrupt latest snapshot disappeared from the candidate list".into());
    }
    if !candidates.iter().any(|path| path == &fallback) {
        return Err("the previous snapshot disappeared from the candidate list".into());
    }
    Ok(())
}

#[test]
fn every_bundled_example_saves_reopens_and_encodes_identical_bytes() {
    let temp = TempDir::new("roundtrip");
    let examples = bundled_examples();
    let mut failures = Vec::new();

    for (index, (relative, source)) in examples.iter().enumerate() {
        let project = match persistence::load(source) {
            Ok(project) => project,
            Err(error) => {
                failures.push(format!("{relative}: load: {error}"));
                continue;
            }
        };
        let destination = temp.0.join(format!(
            "{index:02} 保存 確認 {}.morph",
            flat_name(relative)
        ));
        if let Err(error) = save_and_reopen(&project, &destination) {
            failures.push(format!("{relative}: {error}"));
        }
    }

    let staging = staging_files(&temp.0);
    assert!(
        staging.is_empty(),
        "successful saves left staging files behind: {staging:?}"
    );
    assert!(
        failures.is_empty(),
        "{} of {} bundled examples failed save/reopen:\n{}",
        failures.len(),
        examples.len(),
        failures.join("\n")
    );
}

#[test]
fn every_bundled_example_rejects_a_read_only_overwrite_and_keeps_the_previous_document() {
    let temp = TempDir::new("overwrite");
    let examples = bundled_examples();
    let mut failures = Vec::new();

    for (index, (relative, source)) in examples.iter().enumerate() {
        let project = match persistence::load(source) {
            Ok(project) => project,
            Err(error) => {
                failures.push(format!("{relative}: load: {error}"));
                continue;
            }
        };
        let destination = temp.0.join(format!(
            "{index:02} 上書き 受入 {}.morph",
            flat_name(relative)
        ));
        let mut replacement = project.clone();
        replacement.name = format!("{} 差し替え", project.name);
        let previous = match overwrite_failure_keeps_previous(&destination, &project, &replacement)
        {
            Ok(previous) => previous,
            Err(error) => {
                failures.push(format!("{relative}: overwrite failure: {error}"));
                continue;
            }
        };

        // Once writable again, the manual-save path must rotate the previous
        // validated document into the per-filename backup directory.
        if let Err(error) = persistence::save_with_backup(&destination, &replacement) {
            failures.push(format!("{relative}: backup save after restore: {error}"));
            continue;
        }
        match persistence::load(&destination) {
            Ok(reopened) => {
                if let Err(error) = project_unchanged(&reopened, &replacement) {
                    failures.push(format!("{relative}: reopened replacement: {error}"));
                }
            }
            Err(error) => failures.push(format!("{relative}: reopen replacement: {error}")),
        }
        match persistence::load(&backup_path(&destination)) {
            Ok(backed_up) => {
                if let Err(error) = project_unchanged(&backed_up, &project) {
                    failures.push(format!("{relative}: backup contents: {error}"));
                }
            }
            Err(error) => failures.push(format!("{relative}: load backup: {error}")),
        }
        match read_file(&backup_path(&destination)) {
            Ok(bytes) if bytes == previous => {}
            Ok(bytes) => failures.push(format!(
                "{relative}: backup bytes differ from the previous document ({} vs {} bytes)",
                bytes.len(),
                previous.len()
            )),
            Err(error) => failures.push(format!("{relative}: {error}")),
        }
    }

    let staging = staging_files(&temp.0);
    assert!(
        staging.is_empty(),
        "failed overwrites left staging files behind: {staging:?}"
    );
    assert!(
        failures.is_empty(),
        "{} of {} bundled examples failed overwrite protection:\n{}",
        failures.len(),
        examples.len(),
        failures.join("\n")
    );
}

#[cfg(windows)]
#[test]
fn a_locked_example_target_is_not_replaced_and_keeps_its_bytes() {
    use std::os::windows::fs::OpenOptionsExt;

    let examples = bundled_examples();
    let (relative, source) = examples
        .iter()
        .find(|(relative, _)| relative == "01.morph")
        .expect("the first bundled example exists");
    let project =
        persistence::load(source).unwrap_or_else(|error| panic!("{relative}: load: {error}"));
    let mut replacement = project.clone();
    replacement.name = "ロック中の上書き".into();

    let temp = TempDir::new("locked");
    let destination = temp.0.join("01 ロック 受入.morph");
    persistence::save(&destination, &project).unwrap();
    let previous = fs::read(&destination).unwrap();

    // Holding the destination with no sharing simulates another application
    // keeping the file open, the case the save error message names explicitly.
    let locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&destination)
        .expect("lock the destination file");
    let result = persistence::save(&destination, &replacement);
    drop(locked);

    assert!(
        result.is_err(),
        "an exclusively open target must not be replaced"
    );
    assert_eq!(
        fs::read(&destination).unwrap(),
        previous,
        "a failed rename must leave the previous bytes intact"
    );
    assert!(
        staging_files(&temp.0).is_empty(),
        "a failed rename must delete its staging file"
    );

    persistence::save(&destination, &replacement).unwrap();
    assert_eq!(persistence::load(&destination).unwrap(), replacement);
}

#[test]
fn every_bundled_example_recovery_snapshot_is_listed_opened_and_cleared() {
    let temp = TempDir::new("recovery");
    let root = temp.0.join("復旧 保存 テスト");
    fs::create_dir(&root).unwrap();
    let legacy = root.join("復旧候補.morph");
    let examples = bundled_examples();
    let mut failures = Vec::new();

    for (relative, source) in &examples {
        let project = match persistence::load(source) {
            Ok(project) => project,
            Err(error) => {
                failures.push(format!("{relative}: load: {error}"));
                continue;
            }
        };
        let mut replacement = project.clone();
        replacement.name = format!("{} 復旧", project.name);
        let slot = match persistence::RecoverySlot::new(&legacy) {
            Ok(slot) => slot,
            Err(error) => {
                failures.push(format!("{relative}: create recovery slot: {error}"));
                continue;
            }
        };
        let snapshot = slot.path().to_path_buf();
        let fallback = snapshot.with_file_name("previous.morph");
        if let Err(error) = verify_recovery_slot(&slot, &legacy, &project, &replacement) {
            failures.push(format!("{relative}: recovery: {error}"));
        }
        if let Err(error) = slot.clear() {
            failures.push(format!("{relative}: clear recovery slot: {error}"));
        }
        if snapshot.exists() || fallback.exists() {
            failures.push(format!(
                "{relative}: clearing the slot left recovery files behind"
            ));
        }
    }

    match persistence::list_recovery_paths(&legacy) {
        Ok(candidates) if candidates.is_empty() => {}
        Ok(candidates) => failures.push(format!(
            "cleared sessions left {} recovery candidate(s) behind",
            candidates.len()
        )),
        Err(error) => failures.push(format!("list recovery after clear: {error}")),
    }
    assert!(
        failures.is_empty(),
        "{} of {} bundled examples failed recovery acceptance:\n{}",
        failures.len(),
        examples.len(),
        failures.join("\n")
    );
}
