//! Explicit preview and guarded application of settings changes.
use super::config::{self, Action, Client, Launch};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_BYTES: u64 = 512 * 1024;
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn redirected(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT: includes directory junctions.
        metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn inspect(path: &Path) -> Result<Option<Metadata>, String> {
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err("正規の絶対パスを指定してください。".into());
    }
    for parent in path.ancestors().skip(1) {
        match fs::symlink_metadata(parent) {
            Ok(m) if redirected(&m) || !m.is_dir() => {
                return Err("リンクまたは通常でない親フォルダーには書き込みません。".into());
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    match fs::symlink_metadata(path) {
        Ok(m) if redirected(&m) || !m.is_file() => {
            Err("リンクまたは通常でない設定ファイルは変更しません。".into())
        }
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn read(path: &Path) -> Result<Option<String>, String> {
    let Some(metadata) = inspect(path)? else {
        return Ok(None);
    };
    if metadata.len() > MAX_BYTES {
        return Err("設定ファイルが 512 KiB を超えています。".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("設定ファイルが 512 KiB を超えています。".into());
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| "UTF-8 でない設定は手動で変更してください。".into())
}

/// A staged file is removed even when a later validation or rename fails.
struct Staged(PathBuf, bool);
impl Drop for Staged {
    fn drop(&mut self) {
        if !self.1 {
            let _ = fs::remove_file(&self.0);
        }
    }
}

fn stage(parent: &Path, bytes: &[u8], backup: bool) -> Result<Staged, String> {
    for _ in 0..32 {
        let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let kind = if backup { "backup" } else { "stage" };
        let path = parent.join(format!(".nodes-ai-{kind}-{}-{id}", std::process::id()));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(mut file) => {
                let staged = Staged(path, false);
                let written = file.write_all(bytes).and_then(|()| file.sync_all());
                drop(file);
                written.map_err(|e| e.to_string())?;
                return Ok(staged);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("一時ファイルを確保できませんでした。".into())
}

pub struct Plan {
    path: PathBuf,
    before: Option<String>,
    after: String,
    summary: String,
    changed: bool,
}

pub struct Applied {
    pub backup: Option<PathBuf>,
    pub changed: bool,
}

impl Plan {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn summary(&self) -> &str {
        &self.summary
    }

    pub fn changed(&self) -> bool {
        self.changed
    }

    /// Consumes the exact preview, with explicit approval in the UI.
    /// This is not a filesystem-wide compare-and-swap: close external
    /// config editors and clients before applying. Other processes do
    /// not participate in the lock.
    pub fn apply(self) -> Result<Applied, String> {
        if read(&self.path)? != self.before {
            return Err("プレビュー後に設定が変化しました。再確認してください。".into());
        }
        if !self.changed {
            return Ok(Applied {
                backup: None,
                changed: false,
            });
        }
        let parent = self.path.parent().ok_or("親フォルダーがありません。")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let meta = inspect(&self.path)?;
        if meta.as_ref().is_some_and(|m| m.permissions().readonly()) {
            return Err("読み取り専用の設定は変更しません。".into());
        }
        // Serialize our own writers; external clients can still race.
        let lock_path = parent.join(".nodes-ai-config.lock");
        let _lock = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(file) => {
                drop(file);
                Staged(lock_path, false)
            }
            Err(e) => return Err(format!("設定のロックを取得できません: {e}")),
        };
        if read(&self.path)? != self.before {
            return Err("設定が変化しました。再確認してください。".into());
        }
        let temp = stage(parent, self.after.as_bytes(), false)?;
        #[cfg(unix)]
        if let Some(m) = meta {
            // Do not change the existing Unix permission bits.
            fs::set_permissions(&temp.0, m.permissions()).map_err(|e| e.to_string())?;
        }

        let backup = if let Some(before) = &self.before {
            let mut saved = stage(parent, before.as_bytes(), true)?;
            let path = saved.0.clone();
            // Keep the original bytes after applying (including comments).
            saved.1 = true;
            Some(path)
        } else {
            None
        };
        if read(&self.path)? != self.before {
            return Err("保存直前に設定が変化しました。上書きしません。".into());
        }
        if self.before.is_some() {
            // Same-directory rename; never unlink the original first.
            fs::rename(&temp.0, &self.path).map_err(|e| e.to_string())?;
        } else {
            // Publish a completely staged file without replacing a file
            // another application just created. If hard links are not
            // supported on this volume, fail closed (manual fallback).
            fs::hard_link(&temp.0, &self.path).map_err(|e| e.to_string())?;
        }
        #[cfg(unix)]
        if let Ok(directory) = File::open(parent) {
            let _ = directory.sync_all();
        }
        Ok(Applied {
            backup,
            changed: true,
        })
    }
}

pub fn prepare(
    path: PathBuf,
    client: Client,
    launch: &Launch,
    action: Action,
) -> Result<Plan, String> {
    let before = read(&path)?;
    let jsonc = path.extension().is_some_and(|e| e == "jsonc");
    let edit = if client == Client::Codex {
        config::edit_codex(before.as_deref().unwrap_or(""), launch, action)?
    } else {
        config::edit_config(
            before.as_deref().unwrap_or("{}\n"),
            client,
            launch,
            action,
            jsonc,
        )?
    };
    Ok(Plan {
        path,
        before,
        after: edit.after,
        summary: edit.summary,
        changed: edit.changed,
    })
}

/// Read only the selected settings file using the existing bounded reader.
/// Do not expose file contents or filesystem/parser errors in the view.
pub fn destination(path: &Path, client: Client) -> config::DestinationView {
    match read(path) {
        Ok(Some(source)) => config::inspect_destination(
            &source,
            client,
            path.extension().is_some_and(|e| e == "jsonc"),
        ),
        Ok(None) => config::DestinationView::missing(),
        Err(_) => config::DestinationView::unknown(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destination_file_fixture_is_read_only_and_sanitized() {
        let dir = TestDir::new();
        let path = dir.0.join("opencode.jsonc");
        assert_eq!(
            destination(&path, Client::OpenCodeV2).label(),
            "選択した設定ファイルに nodes の登録なし"
        );
        assert!(!path.exists());
        let before = br#"{"mcp":{"servers":{"nodes":{"type":"remote","url":"https://example.invalid/SECRET"}}}}"#;
        fs::write(&path, before).unwrap();
        assert_eq!(
            destination(&path, Client::OpenCodeV2).label(),
            "ネットワーク URL の設定（外部サービスの可能性あり）"
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
        fs::write(&path, b"{SECRET").unwrap();
        assert_eq!(
            destination(&path, Client::OpenCodeV2).label(),
            "接続先不明（読込不能・未対応・曖昧な設定）"
        );
        assert_eq!(fs::read(&path).unwrap(), b"{SECRET");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "nodes-ai-test-{}-{}",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
        fn launch(&self) -> Launch {
            Launch {
                executable: self.0.join("設計 agent.exe").to_str().unwrap().into(),
                args: vec!["--empty".into()],
            }
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn opencode_project_path_does_not_create_shadow_config() {
        let dir = TestDir::new();
        let nested_dir = dir.0.join(".opencode");
        let direct = dir.0.join("opencode.jsonc");
        let nested = nested_dir.join("opencode.json");
        assert_eq!(
            config::config_path(Client::OpenCodeV2, &dir.0, None, false).unwrap(),
            direct
        );
        fs::create_dir(&nested_dir).unwrap();
        fs::write(&nested, "{}").unwrap();
        assert_eq!(
            config::config_path(Client::OpenCodeV2, &dir.0, None, false).unwrap(),
            nested
        );
        assert!(config::config_path(Client::OpenCodeV1, &dir.0, None, false).is_err());
        fs::write(&direct, "{}").unwrap();
        assert!(config::config_path(Client::OpenCodeV2, &dir.0, None, false).is_err());
        fs::remove_file(&direct).unwrap();
        fs::write(nested_dir.join("opencode.jsonc"), "{}").unwrap();
        assert!(config::config_path(Client::OpenCodeV2, &dir.0, None, false).is_err());
    }

    #[test]
    fn preview_is_read_only_and_backup_is_exact() {
        let dir = TestDir::new();
        let path = dir.0.join("opencode.jsonc");
        let original = "{\r\n// 日本語\r\n\"model\":\"test\",\r\n}";
        fs::write(&path, original).unwrap();
        let plan = prepare(
            path.clone(),
            Client::OpenCodeV2,
            &dir.launch(),
            Action::Register,
        )
        .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert!(plan.changed());
        let result = plan.apply().unwrap();
        assert!(result.changed);
        assert_eq!(
            fs::read_to_string(result.backup.unwrap()).unwrap(),
            original
        );
        assert!(fs::read_to_string(path).unwrap().contains("// 日本語"));
    }

    #[test]
    fn changed_or_created_after_preview_is_refused() {
        let dir = TestDir::new();
        let path = dir.0.join("opencode.jsonc");
        for existing in [false, true] {
            if existing {
                fs::write(&path, "{}").unwrap();
            }
            let plan = prepare(
                path.clone(),
                Client::OpenCodeV2,
                &dir.launch(),
                Action::Register,
            )
            .unwrap();
            fs::write(&path, "{\"other\":1}").unwrap();
            assert!(plan.apply().is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), "{\"other\":1}");
            fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    fn create_remove_readd_does_not_touch_other_files() {
        let dir = TestDir::new();
        let path = dir.0.join(".cursor").join("mcp.json");
        let other = dir.0.join("unrelated");
        fs::write(&other, "keep").unwrap();
        let add = prepare(
            path.clone(),
            Client::Cursor,
            &dir.launch(),
            Action::Register,
        )
        .unwrap();
        assert!(!path.exists());
        let result = add.apply().unwrap();
        assert!(result.backup.is_none());
        let remove = prepare(path.clone(), Client::Cursor, &dir.launch(), Action::Remove).unwrap();
        assert!(remove.apply().unwrap().changed);
        let add = prepare(path, Client::Cursor, &dir.launch(), Action::Register).unwrap();
        assert!(add.apply().unwrap().changed);
        assert_eq!(fs::read_to_string(other).unwrap(), "keep");
    }

    #[cfg(unix)]
    #[test]
    fn symlink_and_nonregular_target_are_refused() {
        use std::os::unix::fs::symlink;
        let dir = TestDir::new();
        let target = dir.0.join("target");
        fs::write(&target, "{}").unwrap();
        let link = dir.0.join("opencode.jsonc");
        symlink(&target, &link).unwrap();
        assert!(prepare(link, Client::OpenCodeV2, &dir.launch(), Action::Register).is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "{}");
    }
}
