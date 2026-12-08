//! Locate clients without launching them. Run only a user-selected trusted
//! native executable, with fixed argument vectors and bounded diagnostics.
use super::config::{Client, SERVER_NAME};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn runnable(path: &Path) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        path.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(any(windows, unix)))]
    {
        true
    }
}

pub fn detect(client: Client, home: Option<&Path>) -> Vec<PathBuf> {
    let mut directories = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default();
    if let Some(home) = home {
        directories.push(home.join(".local").join("bin"));
        directories.push(home.join(".opencode").join("bin"));
        directories.push(home.join(".cargo").join("bin"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        directories.push(PathBuf::from(appdata).join("npm"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let programs = PathBuf::from(local).join("Programs");
        directories.push(programs.join("cursor"));
        directories.push(programs.join("opencode"));
    }
    let mut found = Vec::new();
    for dir in directories {
        if !dir.is_absolute() {
            continue;
        }
        let name = client.executable();
        let filenames = if cfg!(windows) {
            vec![
                format!("{name}.exe"),
                format!("{name}.cmd"),
                format!("{name}.bat"),
            ]
        } else {
            vec![name.to_owned()]
        };
        for filename in filenames {
            let path = dir.join(filename);
            if path.is_file() && !found.contains(&path) {
                found.push(path);
            }
        }
    }
    found
}

pub fn can_run(path: &Path) -> bool {
    runnable(path)
}

fn run(
    executable: &Path,
    project: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<String, String> {
    if !runnable(executable) || !project.is_absolute() || !project.is_dir() {
        return Err("信頼できるネイティブ実行ファイルと作業フォルダーを指定してください。".into());
    }
    let mut command = Command::new(executable);
    command
        .args(args)
        .current_dir(project)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().map_err(|e| format!("起動失敗: {e}"))?;
    let stdout = child.stdout.take().ok_or("標準出力を取得できません。")?;
    let (sender, receiver) = mpsc::channel();
    // Bound retained output. A descendant retaining the pipe cannot block
    // the UI; the reader is detached and the receive also has a deadline.
    let reader = std::thread::Builder::new()
        .name("nodes-ai-probe-output".into())
        .spawn(move || {
            let mut bytes = Vec::new();
            let result = stdout.take(65_537).read_to_end(&mut bytes).map(|_| bytes);
            let _ = sender.send(result);
        });
    if reader.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err("出力読み取りを開始できません。".into());
    }
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(status)) => {
                return Err(format!(
                    "クライアントが失敗しました: {status}。詳細はクライアント側で確認してください。"
                ));
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(None) => {
                if child.kill().is_ok() {
                    let _ = child.wait();
                }
                return Err(
                    "クライアントの待機時間を超過しました。子孫プロセスは手動で確認してください。"
                        .into(),
                );
            }
            Err(e) => {
                if child.kill().is_ok() {
                    let _ = child.wait();
                }
                return Err(e.to_string());
            }
        }
    }
    let bytes = receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| "クライアントの出力取得がタイムアウトしました。")?
        .map_err(|e| e.to_string())?;
    if bytes.len() > 65_536 {
        return Err("クライアント出力が上限を超えました。".into());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn version_token(output: &str) -> Option<&str> {
    output.split_whitespace().find(|part| {
        let s = part.strip_prefix('v').unwrap_or(part);
        s.len() <= 40
            && s.contains('.')
            && s.as_bytes().first().is_some_and(u8::is_ascii_digit)
            && s.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    })
}

fn strip_csi(input: &str) -> String {
    let mut chars = input.chars().peekable();
    let mut text = String::new();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else if !ch.is_control() || ch == '\n' || ch == '\r' || ch == '\t' {
            text.push(ch);
        } else {
            // Do not turn malformed output into a valid status token.
            text.push('\u{fffd}');
        }
    }
    text
}

fn opencode_connected(output: &str) -> bool {
    // Accept only the documented success row, not a diagnostic that
    // happens to contain "nodes connected" or names a different server.
    let output = strip_csi(output);
    let mut rows = output.lines().filter(|line| {
        let mut tokens = line.split_whitespace();
        tokens.next();
        tokens.next() == Some(SERVER_NAME)
    });
    let Some(row) = rows.next() else {
        return false;
    };
    let mut tokens = row.split_whitespace();
    rows.next().is_none()
        && tokens.next() == Some("✓")
        && tokens.next() == Some(SERVER_NAME)
        && tokens.next() == Some("connected")
        && tokens.next().is_none()
}

pub fn check(client: Client, executable: &Path, project: &Path) -> Result<String, String> {
    if client == Client::Cursor {
        return Err("Cursor / Grok Build は設定画面と MCP Logs で確認してください。".into());
    }
    let version = run(executable, project, &["--version"], Duration::from_secs(5))?;
    let version = version_token(&version).unwrap_or("不明");
    let version_note = format!("バージョン: {version}。");
    if matches!(client, Client::OpenCodeV1 | Client::OpenCodeV2) {
        let expected = if client == Client::OpenCodeV2 {
            "2"
        } else {
            "1"
        };
        let major = version.trim_start_matches('v').split('.').next();
        if major != Some(expected) {
            return Err(format!(
                "{version_note} 選択した OpenCode の版を確認してください。"
            ));
        }
    }
    let args: &[&str] = match client {
        Client::OpenCodeV2 | Client::OpenCodeV1 | Client::Codex => &["mcp", "list"],
        Client::Claude => &["mcp", "get", SERVER_NAME],
        Client::Cursor => unreachable!(),
    };
    let output = run(executable, project, args, Duration::from_secs(45))?;
    let message = if matches!(client, Client::OpenCodeV2 | Client::OpenCodeV1)
        && opencode_connected(&output)
    {
        "OpenCode が nodes の connected を報告しました。読み取り・編集の実行結果は別途確認してください。"
    } else {
        "確認コマンドは正常終了しましたが、nodes の接続成功は確定していません。クライアントの MCP 画面で状態を確認してください。"
    };
    Ok(format!("{version_note} {message}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_connected_status_counts() {
        assert!(opencode_connected("✓ nodes connected"));
        assert!(opencode_connected("\u{1b}[32m✓ nodes connected\u{1b}[0m"));
        assert!(!opencode_connected(
            "✗ nodes disconnected\n✓ other connected"
        ));
        assert!(!opencode_connected("✓ nodes-extra connected"));
        assert!(!opencode_connected("nodes not connected"));
        assert!(!opencode_connected("✗ other nodes connected"));
        assert!(!opencode_connected("warning: nodes connected"));
        assert!(!opencode_connected("✓ nodes connected failed"));
        assert!(!opencode_connected("✗ nodes connected"));
        assert!(!opencode_connected(
            "✓ nodes connected\n✗ nodes disconnected"
        ));
        assert!(!opencode_connected("✓ nodes con\u{0}nected"));
    }

    #[test]
    fn version_is_not_arbitrary_output() {
        assert_eq!(version_token("opencode v2.1.0"), Some("v2.1.0"));
        assert_eq!(version_token("secret-token"), None);
    }
}
