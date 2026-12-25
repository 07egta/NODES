//! Client-specific config generation and lossless JSON/JSONC edits.
//! No MCP server, shell interpolation, network, or model credentials.
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub const SERVER_NAME: &str = "nodes";
const LIMIT: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Client {
    OpenCodeV2,
    OpenCodeV1,
    Claude,
    Codex,
    Cursor,
}

impl Client {
    pub const ALL: [Self; 5] = [
        Self::OpenCodeV2,
        Self::OpenCodeV1,
        Self::Claude,
        Self::Codex,
        Self::Cursor,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::OpenCodeV2 => "OpenCode V2",
            Self::OpenCodeV1 => "OpenCode V1 (旧版)",
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor / Grok Build",
        }
    }

    pub fn executable(self) -> &'static str {
        match self {
            Self::OpenCodeV2 | Self::OpenCodeV1 => "opencode",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
        }
    }

    fn keys(self) -> &'static [&'static str] {
        match self {
            Self::OpenCodeV2 => &["mcp", "servers", SERVER_NAME],
            Self::OpenCodeV1 => &["mcp", SERVER_NAME],
            Self::Claude | Self::Cursor => &["mcpServers", SERVER_NAME],
            Self::Codex => &[],
        }
    }

    pub fn supports_jsonc(self) -> bool {
        matches!(self, Self::OpenCodeV1 | Self::OpenCodeV2)
    }
}

#[derive(Clone, Debug)]
pub struct Launch {
    pub executable: String,
    pub args: Vec<String>,
}

impl Launch {
    pub fn validate(&self) -> Result<(), String> {
        if !Path::new(&self.executable).is_absolute()
            || (cfg!(windows) && self.executable.contains('"'))
            || self.executable.chars().any(char::is_control)
            || self.args.len() > 64
            || self.args.iter().any(|a| a.chars().any(char::is_control))
            || self.executable.len() + self.args.iter().map(String::len).sum::<usize>() > 16_384
        {
            return Err(
                "絶対パスと引数を確認してください（制御文字・長すぎる入力は禁止）。".into(),
            );
        }
        if Path::new(&self.executable)
            .file_stem()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                ["nodes-cli", "NODES3D", "NODES"]
                    .iter()
                    .any(|other| name.eq_ignore_ascii_case(other))
            })
        {
            return Err("nodes-cli / NODES3D GUI は MCP サーバーではありません。".into());
        }
        // All clients interpret at least some interpolation patterns. Reject
        // them rather than silently changing a literal path or argument.
        if std::iter::once(&self.executable)
            .chain(self.args.iter())
            .any(|a| a.contains("$") || a.contains("{") || a.contains("}"))
        {
            return Err("変数展開記号を含むパス・引数は手動で設定してください。".into());
        }
        Ok(())
    }

    fn entry(&self, client: Client) -> Value {
        match client {
            Client::OpenCodeV2 | Client::OpenCodeV1 => {
                let command: Vec<&str> = std::iter::once(self.executable.as_str())
                    .chain(self.args.iter().map(String::as_str))
                    .collect();
                json!({"type": "local", "command": command})
            }
            Client::Claude | Client::Cursor => json!({
                "type": "stdio", "command": self.executable, "args": self.args
            }),
            Client::Codex => json!({
                "command": self.executable, "args": self.args
            }),
        }
    }
}

fn quoted(s: &str) -> String {
    // For validated, control-free strings JSON quoting is also valid TOML
    // basic-string quoting. Never generate a shell command line.
    Value::String(s.into()).to_string()
}

fn nested(keys: &[&str], value: Value) -> Value {
    keys.iter().rev().fold(value, |inner, key| {
        Value::Object(Map::from_iter([(key.to_string(), inner)]))
    })
}

pub fn snippet(client: Client, launch: &Launch) -> Result<String, String> {
    launch.validate()?;
    if client == Client::Codex {
        let args = launch.args.iter().map(|s| quoted(s)).collect::<Vec<_>>();
        return Ok(format!(
            "[mcp_servers.{SERVER_NAME}]\ncommand = {}\nargs = [{}]\n",
            quoted(&launch.executable),
            args.join(", ")
        ));
    }
    serde_json::to_string_pretty(&nested(client.keys(), launch.entry(client)))
        .map_err(|e| e.to_string())
}

/// A manual PowerShell command, never executed by this adapter.
/// V1 and Cursor have no verified non-interactive add command here.
pub fn powershell_add(
    client: Client,
    launch: &Launch,
    global: bool,
) -> Result<Option<String>, String> {
    launch.validate()?;
    // Windows PowerShell 5.1 and legacy/native wrapper modes do not
    // reliably preserve empty arguments, embedded quotes or trailing
    // backslashes. Batch wrappers can also reinterpret metacharacters.
    // Keep the structured JSON/TOML snippet available instead.
    if std::iter::once(launch.executable.as_str())
        .chain(launch.args.iter().map(String::as_str))
        .any(|arg| {
            arg.is_empty()
                || arg.ends_with('\\')
                || arg.contains(['"', '‘', '’', '“', '”', '%', '!', '&', '|', '<', '>', '^'])
        })
    {
        return Ok(None);
    }
    let mut args = match client {
        Client::OpenCodeV2 => {
            let mut args = vec!["mcp", "add", SERVER_NAME];
            if global {
                args.push("--global");
            }
            args
        }
        Client::Claude if !global => vec![
            "mcp",
            "add",
            "--transport",
            "stdio",
            "--scope",
            "project",
            SERVER_NAME,
        ],
        // Codex CLI add is user-level. Use the config snippet for project scope.
        Client::Codex if global => vec!["mcp", "add", SERVER_NAME],
        _ => return Ok(None),
    };
    args.push("--");
    args.push(&launch.executable);
    args.extend(launch.args.iter().map(String::as_str));
    let quoted = args
        .into_iter()
        .map(|arg| format!("'{}'", arg.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(" ");
    Ok(Some(format!("& {} {quoted}", client.executable())))
}

// Parse only: do not serialize or reformat the user's TOML or expose parser
// diagnostics, which can contain raw configuration values.
fn codex_has_nodes(source: &str) -> Result<bool, String> {
    if source.len() > LIMIT {
        return Err("設定ファイルが 512 KiB を超えています。".into());
    }
    let doc = source
        .parse::<toml_edit::DocumentMut>()
        .map_err(|_| "TOML の構文が不正です。手動で確認してください。".to_owned())?;
    match doc.get("mcp_servers") {
        Some(item) => item
            .as_table_like()
            .map(|table| table.get(SERVER_NAME).is_some())
            .ok_or_else(|| "mcp_servers がテーブルではありません。".into()),
        None => Ok(false),
    }
}

/// Append only a parse-validated managed suffix; preserve every original byte.
/// Remove only that exact suffix, or a whole legacy generated file. If a user
/// edits or moves our stanza, refuses ambiguous ownership rather than guessing.
pub fn edit_codex(source: &str, launch: &Launch, action: Action) -> Result<Edit, String> {
    let expected = snippet(Client::Codex, launch)?;
    let has_nodes = codex_has_nodes(source)?;
    let block = format!("\n# NODES AI connection: managed entry\n{expected}");
    let crlf_block = block.replace('\n', "\r\n");
    let prefix = if source == expected {
        Some("")
    } else {
        source
            .strip_suffix(block.as_str())
            .or_else(|| source.strip_suffix(crlf_block.as_str()))
    };
    let owned = match prefix {
        Some(before) if has_nodes && !codex_has_nodes(before)? => Some(before),
        _ => None,
    };
    let after = match (action, has_nodes, owned) {
        (Action::Register, true, Some(_)) | (Action::Remove, false, _) => {
            return Ok(Edit {
                after: source.into(),
                summary: "変更なし。".into(),
                changed: false,
            });
        }
        (Action::Remove, true, Some(before)) => before.to_owned(),
        (Action::Register, false, _) => {
            let suffix = if source.contains("\r\n") {
                &crlf_block
            } else {
                &block
            };
            let after = format!("{source}{suffix}");
            if !codex_has_nodes(&after)? {
                return Err("追加した MCP 設定を確認できません。".into());
            }
            after
        }
        _ => {
            return Err(
                "同名の異なる設定または編集済みの設定があります。手動で確認してください。".into(),
            );
        }
    };
    Ok(Edit {
        after,
        summary: format!(
            "{}: {expected}",
            if action == Action::Register {
                "追加"
            } else {
                "削除"
            }
        ),
        changed: true,
    })
}

fn existing_opencode_path(root: &Path) -> Result<Option<PathBuf>, String> {
    let json = root.join("opencode.json");
    let jsonc = root.join("opencode.jsonc");
    let exists = |p: &Path| -> Result<bool, String> {
        match std::fs::symlink_metadata(p) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    };
    match (exists(&json)?, exists(&jsonc)?) {
        (true, true) => {
            Err("JSON と JSONC の両方があります。手動で対象を選択してください。".into())
        }
        (true, false) => Ok(Some(json)),
        (false, true) => Ok(Some(jsonc)),
        (false, false) => Ok(None),
    }
}

/// The caller chooses the scope. Refuse ambiguous OpenCode sibling files;
/// never guess which of two existing configurations should be overwritten.
pub fn config_path(
    client: Client,
    project: &Path,
    home: Option<&Path>,
    global: bool,
) -> Result<PathBuf, String> {
    let base = if global {
        home.ok_or("ホームフォルダーが不明です。")?
    } else {
        project
    };
    if !base.is_absolute() {
        return Err("設定先には絶対パスを指定してください。".into());
    }
    match client {
        Client::OpenCodeV1 | Client::OpenCodeV2 => {
            let root = if global {
                base.join(".config").join("opencode")
            } else {
                base.to_path_buf()
            };
            let direct = existing_opencode_path(&root)?;
            if !global {
                let nested = existing_opencode_path(&root.join(".opencode"))?;
                match (&direct, nested) {
                    (Some(_), Some(_)) => {
                        return Err("直下と .opencode の両方に設定があります。手動で対象を確認してください。".into());
                    }
                    (None, Some(path)) if client == Client::OpenCodeV2 => return Ok(path),
                    (_, Some(_)) => {
                        return Err("旧版の .opencode 設定は手動で確認してください。".into());
                    }
                    (_, None) => {}
                }
            }
            Ok(direct.unwrap_or_else(|| root.join("opencode.jsonc")))
        }
        Client::Claude if !global => Ok(base.join(".mcp.json")),
        Client::Claude => {
            Err("Claude の user/local スコープは CLI で手動設定してください。".into())
        }
        Client::Cursor => Ok(base.join(".cursor").join("mcp.json")),
        Client::Codex => Ok(base.join(".codex").join("config.toml")),
    }
}

#[derive(Debug)]
struct Member {
    key: String,
    start: usize,
    value: Node,
    comma: Option<usize>,
}

#[derive(Debug)]
struct Node {
    start: usize,
    end: usize,
    value: Value,
    members: Option<Vec<Member>>,
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
    jsonc: bool,
}

impl Parser<'_> {
    fn byte(&self) -> Option<u8> {
        self.s.as_bytes().get(self.i).copied()
    }

    fn skip(&mut self) -> Result<(), String> {
        loop {
            while matches!(self.byte(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.i += 1;
            }
            if !self.jsonc {
                return Ok(());
            }
            let rest = &self.s.as_bytes()[self.i..];
            if rest.starts_with(b"//") {
                self.i += 2;
                while !matches!(self.byte(), None | Some(b'\n' | b'\r')) {
                    self.i += 1;
                }
            } else if rest.starts_with(b"/*") {
                let end = rest[2..]
                    .windows(2)
                    .position(|pair| pair == b"*/")
                    .ok_or("閉じていないコメントです。")?;
                self.i += end + 4;
            } else {
                return Ok(());
            }
        }
    }

    fn take(&mut self, b: u8) -> bool {
        if self.byte() == Some(b) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn require(&mut self, b: u8) -> Result<(), String> {
        if self.take(b) {
            Ok(())
        } else {
            Err("JSON の構文が不正です。".into())
        }
    }

    fn string(&mut self) -> Result<String, String> {
        let start = self.i;
        self.require(b'"')?;
        while let Some(b) = self.byte() {
            self.i += 1;
            match b {
                b'\\' => {
                    if self.byte().is_none() {
                        break;
                    }
                    self.i += 1;
                }
                b'"' => {
                    return serde_json::from_str(&self.s[start..self.i])
                        .map_err(|_| "JSON 文字列が不正です。".into());
                }
                _ => {}
            }
        }
        Err("閉じていない文字列です。".into())
    }

    fn node(&mut self, depth: usize) -> Result<Node, String> {
        if depth > 48 {
            return Err("JSON の入れ子が深すぎます。".into());
        }
        self.skip()?;
        let start = self.i;
        let mut members = None;
        let value = match self.byte() {
            Some(b'{') => {
                self.i += 1;
                self.skip()?;
                let mut entries = Vec::new();
                let mut map = Map::new();
                if !self.take(b'}') {
                    loop {
                        self.skip()?;
                        let member_start = self.i;
                        let key = self.string()?;
                        self.skip()?;
                        self.require(b':')?;
                        let value = self.node(depth + 1)?;
                        if map.insert(key.clone(), value.value.clone()).is_some() {
                            return Err("重複キーのある設定は変更できません。".into());
                        }
                        self.skip()?;
                        let comma_at = self.i;
                        let comma = self.take(b',').then_some(comma_at);
                        entries.push(Member {
                            key,
                            start: member_start,
                            value,
                            comma,
                        });
                        if comma.is_none() {
                            self.require(b'}')?;
                            break;
                        }
                        self.skip()?;
                        if self.jsonc && self.take(b'}') {
                            break;
                        }
                    }
                }
                members = Some(entries);
                Value::Object(map)
            }
            Some(b'[') => {
                self.i += 1;
                self.skip()?;
                let mut array = Vec::new();
                if !self.take(b']') {
                    loop {
                        array.push(self.node(depth + 1)?.value);
                        self.skip()?;
                        if !self.take(b',') {
                            self.require(b']')?;
                            break;
                        }
                        self.skip()?;
                        if self.jsonc && self.take(b']') {
                            break;
                        }
                    }
                }
                Value::Array(array)
            }
            Some(b'"') => Value::String(self.string()?),
            Some(b'-' | b'0'..=b'9' | b't' | b'f' | b'n') => {
                while matches!(
                    self.byte(),
                    Some(b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'.' | b'+' | b'-')
                ) {
                    self.i += 1;
                }
                serde_json::from_str(&self.s[start..self.i]).map_err(|_| "JSON の値が不正です。")?
            }
            _ => return Err("JSON の値が不正です。".into()),
        };
        Ok(Node {
            start,
            end: self.i,
            value,
            members,
        })
    }
}

fn parse(source: &str, jsonc: bool) -> Result<Node, String> {
    if source.len() > LIMIT {
        return Err("設定ファイルが 512 KiB を超えています。".into());
    }
    let mut p = Parser {
        s: source,
        i: 0,
        jsonc,
    };
    // Preserve a UTF-8 BOM, if present, for JSONC only.
    if jsonc && source.starts_with('\u{feff}') {
        p.i = 3;
    }
    let node = p.node(0)?;
    p.skip()?;
    if p.i != source.len() || node.members.is_none() {
        return Err("設定は単一の JSON オブジェクトである必要があります。".into());
    }
    Ok(node)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Register,
    Remove,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Edit {
    pub after: String,
    /// Only the changed member is displayed; never show unrelated credentials.
    pub summary: String,
    pub changed: bool,
}

fn patch_at(
    source: &str,
    object: &Node,
    keys: &[&str],
    entry: &Value,
    action: Action,
) -> Result<Edit, String> {
    let members = object
        .members
        .as_ref()
        .ok_or("MCP 設定がオブジェクトではありません。")?;
    let key = keys[0];
    let found = members.iter().position(|m| m.key == key);
    let Some(index) = found else {
        if action == Action::Remove {
            return Ok(Edit {
                after: source.into(),
                summary: "対象の設定はありません。".into(),
                changed: false,
            });
        }
        let inserted = nested(&keys[1..], entry.clone());
        // Insert at the opening brace, not after existing comments or commas.
        // All pre-existing bytes are retained, including line endings.
        let eol = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let text = format!(
            "{eol}  {}: {}{}{eol}",
            quoted(key),
            inserted,
            if members.is_empty() { "" } else { "," }
        );
        let mut after = source.to_owned();
        after.insert_str(object.start + 1, &text);
        return Ok(Edit {
            after,
            summary: format!("追加: {key} = {inserted}"),
            changed: true,
        });
    };
    let member = &members[index];
    if keys.len() > 1 {
        return patch_at(source, &member.value, &keys[1..], entry, action);
    }
    // A name match is not ownership. Do not overwrite or remove a server
    // with differing command, arguments, or additional user options.
    if &member.value.value != entry {
        return Err("同名の異なる設定が存在します。自動上書き・解除は行いません。".into());
    }
    if action == Action::Register {
        return Ok(Edit {
            after: source.into(),
            summary: "同一設定が登録済みです。変更なし。".into(),
            changed: false,
        });
    }
    let prefix = &source[member.start..member.value.start];
    if prefix.contains("//")
        || prefix.contains("/*")
        || serde_json::from_str::<Value>(&source[member.value.start..member.value.end]).is_err()
    {
        return Err("対象エントリー内にコメント等があります。手動で解除してください。".into());
    }
    let mut after = source.to_owned();
    if let Some(comma) = member.comma {
        after.remove(comma);
        after.replace_range(member.start..member.value.end, "");
    } else {
        after.replace_range(member.start..member.value.end, "");
        if index > 0 {
            let comma = members[index - 1].comma.ok_or("区切りが不正です。")?;
            after.remove(comma);
        }
    }
    Ok(Edit {
        after,
        summary: format!("削除: {key} = {entry}"),
        changed: true,
    })
}

pub fn edit_config(
    source: &str,
    client: Client,
    launch: &Launch,
    action: Action,
    jsonc: bool,
) -> Result<Edit, String> {
    launch.validate()?;
    if client == Client::Codex || (jsonc && !client.supports_jsonc()) {
        return Err("この形式の自動書き換えは行いません。".into());
    }
    let root = parse(source, jsonc)?;
    if client.supports_jsonc()
        && let Some(mcp) = root.value.get("mcp")
    {
        let mcp = mcp
            .as_object()
            .ok_or("mcp がオブジェクトではありません。")?;
        let mismatch = match client {
            Client::OpenCodeV2 => mcp.keys().any(|k| k != "servers" && k != "timeout"),
            Client::OpenCodeV1 => mcp.contains_key("servers") || mcp.contains_key("timeout"),
            _ => false,
        };
        if mismatch {
            return Err(
                "OpenCode の V1/V2 設定が混在する可能性があります。版を確認してください。".into(),
            );
        }
    }
    let edit = patch_at(source, &root, client.keys(), &launch.entry(client), action)?;
    parse(&edit.after, jsonc)?;
    Ok(edit)
}

/// Only the transport described by the selected on-disk MCP entry.
/// This is not a report of a live connection or of model processing location.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DestinationKind {
    Missing,
    LocalStdio,
    LoopbackUrl,
    NetworkUrl,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DestinationView {
    kind: DestinationKind,
    disabled: bool,
}

pub const DESTINATION_DATA_NOTICE: &str = "AI モデルの処理先：不明。この画面からは確認できません。ローカル MCP でも、AI クライアントやモデル提供元へ作品データ・ツール結果が送信される可能性があります。共有前にクライアントのモデル設定・送信ポリシーを確認してください。";

impl DestinationView {
    pub fn unknown() -> Self {
        Self::new(DestinationKind::Unknown, false)
    }

    pub fn missing() -> Self {
        Self::new(DestinationKind::Missing, false)
    }

    fn new(kind: DestinationKind, disabled: bool) -> Self {
        Self { kind, disabled }
    }

    pub fn label(self) -> &'static str {
        match self.kind {
            DestinationKind::Missing => "選択した設定ファイルに nodes の登録なし",
            DestinationKind::LocalStdio => "ローカルプロセス（stdio 方式）の設定",
            DestinationKind::LoopbackUrl => "ローカル URL（localhost / ループバック表記）の設定",
            DestinationKind::NetworkUrl => "ネットワーク URL の設定（外部サービスの可能性あり）",
            DestinationKind::Unknown => "接続先不明（読込不能・未対応・曖昧な設定）",
        }
    }

    pub fn disabled(self) -> bool {
        self.disabled
    }
}

// Classify literal HTTP(S) URL authorities without DNS or any connection.
// Never retain or return URL, command, arguments, headers or parser errors.
fn url_destination(url: &str) -> DestinationKind {
    use std::net::{IpAddr, Ipv6Addr};

    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return DestinationKind::Unknown;
    }
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return DestinationKind::Unknown;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return DestinationKind::Unknown;
    }
    let port_ok = |port: &str| {
        !port.is_empty()
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|n| n != 0)
    };
    let (host, ipv6) = if let Some(bracketed) = authority.strip_prefix('[') {
        let Some((host, tail)) = bracketed.split_once(']') else {
            return DestinationKind::Unknown;
        };
        if host.parse::<Ipv6Addr>().is_err()
            || (!tail.is_empty() && !tail.strip_prefix(':').is_some_and(port_ok))
        {
            return DestinationKind::Unknown;
        }
        (host, true)
    } else {
        let host = if let Some((host, port)) = authority.split_once(':') {
            if !port_ok(port) {
                return DestinationKind::Unknown;
            }
            host
        } else {
            authority
        };
        if host.is_empty()
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        {
            return DestinationKind::Unknown;
        }
        (host, false)
    };
    if (!ipv6 && host.eq_ignore_ascii_case("localhost"))
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    {
        DestinationKind::LoopbackUrl
    } else {
        DestinationKind::NetworkUrl
    }
}

fn json_destination(source: &str, client: Client, jsonc: bool) -> DestinationView {
    if jsonc && !client.supports_jsonc() {
        return DestinationView::unknown();
    }
    let Ok(root) = parse(source, jsonc) else {
        return DestinationView::unknown();
    };
    // Match the existing writer's version boundary. Do not guess which
    // OpenCode version or similarly named registration is active.
    if client.supports_jsonc()
        && let Some(mcp) = root.value.get("mcp")
    {
        let Some(mcp) = mcp.as_object() else {
            return DestinationView::unknown();
        };
        let mismatch = match client {
            Client::OpenCodeV2 => mcp.keys().any(|k| k != "servers" && k != "timeout"),
            Client::OpenCodeV1 => mcp.contains_key("servers") || mcp.contains_key("timeout"),
            _ => false,
        };
        if mismatch {
            return DestinationView::unknown();
        }
    }

    let mut node = &root.value;
    for key in client.keys() {
        let Some(object) = node.as_object() else {
            return DestinationView::unknown();
        };
        let Some(value) = object.get(*key) else {
            return DestinationView::missing();
        };
        node = value;
    }
    let Some(entry) = node.as_object() else {
        return DestinationView::unknown();
    };
    let disabled = match (entry.get("enabled"), entry.get("disabled")) {
        (None, None) => false,
        (Some(Value::Bool(enabled)), None) => !enabled,
        (None, Some(Value::Bool(disabled))) => *disabled,
        _ => return DestinationView::unknown(),
    };
    let has_command = entry.contains_key("command");
    let has_url = entry.contains_key("url");
    let command = entry.get("command");
    let valid_command = if client.supports_jsonc() {
        command.and_then(Value::as_array).is_some_and(|args| {
            args.first()
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
                && args.iter().all(Value::is_string)
        })
    } else {
        command
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    };
    let kind = match (
        client,
        entry.get("type").and_then(Value::as_str),
        has_command,
        has_url,
    ) {
        (Client::OpenCodeV1 | Client::OpenCodeV2, Some("local"), true, false)
        | (Client::Claude | Client::Cursor, Some("stdio"), true, false)
            if valid_command =>
        {
            DestinationKind::LocalStdio
        }
        (Client::OpenCodeV1 | Client::OpenCodeV2, Some("remote"), false, true)
        | (Client::Claude | Client::Cursor, Some("http" | "sse"), false, true) => entry
            .get("url")
            .and_then(Value::as_str)
            .map_or(DestinationKind::Unknown, url_destination),
        _ => DestinationKind::Unknown,
    };
    DestinationView::new(kind, disabled)
}

fn codex_destination(source: &str) -> DestinationView {
    if source.len() > LIMIT {
        return DestinationView::unknown();
    }
    let Ok(doc) = source.parse::<toml_edit::DocumentMut>() else {
        return DestinationView::unknown();
    };
    let Some(servers) = doc.get("mcp_servers") else {
        return DestinationView::missing();
    };
    let Some(servers) = servers.as_table_like() else {
        return DestinationView::unknown();
    };
    let Some(entry) = servers.get(SERVER_NAME) else {
        return DestinationView::missing();
    };
    let Some(entry) = entry.as_table_like() else {
        return DestinationView::unknown();
    };
    let disabled = match entry.get("enabled") {
        None => false,
        Some(item) => match item.as_bool() {
            Some(enabled) => !enabled,
            None => return DestinationView::unknown(),
        },
    };
    let kind = match (entry.get("command"), entry.get("url")) {
        (Some(command), None) if command.as_str().is_some_and(|s| !s.trim().is_empty()) => {
            DestinationKind::LocalStdio
        }
        (None, Some(url)) => url
            .as_str()
            .map_or(DestinationKind::Unknown, url_destination),
        _ => DestinationKind::Unknown,
    };
    DestinationView::new(kind, disabled)
}

pub fn inspect_destination(source: &str, client: Client, jsonc: bool) -> DestinationView {
    if client == Client::Codex {
        codex_destination(source)
    } else {
        json_destination(source, client, jsonc)
    }
}

#[cfg(test)]
mod destination_tests {
    use super::*;

    #[test]
    fn destination_generated_local_settings_for_every_client() {
        let launch = Launch {
            executable: if cfg!(windows) {
                r"C:\設計 データ\nodes-agent.exe".into()
            } else {
                "/設計 データ/nodes-agent".into()
            },
            args: vec!["--empty".into()],
        };
        for client in Client::ALL {
            let source = snippet(client, &launch).unwrap();
            let view = inspect_destination(&source, client, client.supports_jsonc());
            assert_eq!(view.kind, DestinationKind::LocalStdio, "{client:?}");
            assert_eq!(view.label(), "ローカルプロセス（stdio 方式）の設定");
            assert!(!view.disabled());
        }
        assert!(DESTINATION_DATA_NOTICE.contains("送信される可能性"));
        assert!(DESTINATION_DATA_NOTICE.contains("処理先：不明"));
    }

    #[test]
    fn destination_existing_remote_loopback_disabled_and_secret_values() {
        let cases = [
            (
                Client::OpenCodeV2,
                r#"{/* comment */"mcp":{"servers":{"nodes":{"type":"remote","url":"https://example.invalid/SECRET?token=PRIVATE","disabled":true,},},},}"#,
                DestinationKind::NetworkUrl,
                true,
            ),
            (
                Client::OpenCodeV1,
                r#"{"mcp":{"nodes":{"type":"remote","url":"http://127.0.0.2:8080/mcp","enabled":false}}}"#,
                DestinationKind::LoopbackUrl,
                true,
            ),
            (
                Client::Claude,
                r#"{"mcpServers":{"nodes":{"type":"http","url":"https://example.invalid","headers":{"Authorization":"SECRET"}}}}"#,
                DestinationKind::NetworkUrl,
                false,
            ),
            (
                Client::Cursor,
                r#"{"mcpServers":{"nodes":{"type":"sse","url":"http://[::1]:9000/sse"}}}"#,
                DestinationKind::LoopbackUrl,
                false,
            ),
            (
                Client::Codex,
                "[mcp_servers.nodes]\nurl = 'https://example.invalid/SECRET'\nenabled = false\n",
                DestinationKind::NetworkUrl,
                true,
            ),
            (
                Client::Codex,
                "[mcp_servers.nodes]\nurl = 'http://localhost:9000'\n",
                DestinationKind::LoopbackUrl,
                false,
            ),
        ];
        for (client, source, kind, disabled) in cases {
            let view = inspect_destination(source, client, client.supports_jsonc());
            assert_eq!(view.kind, kind, "{client:?}");
            assert_eq!(view.disabled(), disabled);
            assert!(!view.label().contains("SECRET"));
            assert!(!view.label().contains("PRIVATE"));
            assert!(!view.label().contains("example.invalid"));
        }
    }

    #[test]
    fn destination_missing_malformed_and_conflicting_settings_are_distinct() {
        let cases = [
            (Client::OpenCodeV2, "{}", DestinationKind::Missing),
            (
                Client::OpenCodeV2,
                r#"{"mcp":{"nodes":{"type":"local","command":["x"]}}}"#,
                DestinationKind::Unknown,
            ),
            (
                Client::OpenCodeV2,
                r#"{"mcp":{"servers":{"nodes":{"type":"local","command":["x"],"url":"https://example.invalid"}}}}"#,
                DestinationKind::Unknown,
            ),
            (
                Client::Claude,
                r#"{"mcpServers":{"nodes":{"type":"stdio","command":"x","command":"y"}}}"#,
                DestinationKind::Unknown,
            ),
            (
                Client::Cursor,
                r#"{"mcpServers":{"nodes":{"command":"x"}}}"#,
                DestinationKind::Unknown,
            ),
            (
                Client::Codex,
                "[mcp_servers.nodes]\ncommand = 'x'\nurl = 'http://localhost'\n",
                DestinationKind::Unknown,
            ),
            (
                Client::Codex,
                "[mcp_servers.nodes]\nurl = 'http://localhost@external.invalid'\n",
                DestinationKind::Unknown,
            ),
            (Client::Codex, "[broken", DestinationKind::Unknown),
        ];
        for (client, source, expected) in cases {
            assert_eq!(
                inspect_destination(source, client, client.supports_jsonc()).kind,
                expected,
                "{client:?}"
            );
        }
    }

    #[test]
    fn destination_url_lookalikes_are_not_local() {
        for url in [
            "https://localhost.example.invalid",
            "http://127.0.0.1.example.invalid",
            "http://192.168.0.1:9000",
        ] {
            assert_eq!(url_destination(url), DestinationKind::NetworkUrl);
        }
        for url in [
            "https://localhost@external.invalid",
            "http://localhost:abc",
            "http://[::1]extra",
            "http://",
            "file:///local",
            "https://localhost\\external.invalid",
        ] {
            assert_eq!(url_destination(url), DestinationKind::Unknown);
        }
    }
}

// A fixture may already have CRLF after a Windows checkout. Rebuild the
// requested fixture newline style without duplicating its carriage returns.
#[cfg(test)]
fn crlf_test_fixture(fixture: &str) -> String {
    fixture.replace("\r\n", "\n").replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch() -> Launch {
        Launch {
            executable: if cfg!(windows) {
                r"C:\設計 データ\nodes-agent.exe".into()
            } else {
                "/設計 データ/nodes-agent".into()
            },
            args: vec!["--empty".into(), "日本語 空白".into()],
        }
    }

    #[test]
    fn v2_and_v1_are_distinct() {
        let v2: Value =
            serde_json::from_str(&snippet(Client::OpenCodeV2, &launch()).unwrap()).unwrap();
        let v1: Value =
            serde_json::from_str(&snippet(Client::OpenCodeV1, &launch()).unwrap()).unwrap();
        assert_eq!(v2["mcp"]["servers"]["nodes"]["command"][2], "日本語 空白");
        assert_eq!(v1["mcp"]["nodes"]["command"][1], "--empty");
        assert!(v1["mcp"].get("servers").is_none());
        assert!(
            edit_config(
                &v1.to_string(),
                Client::OpenCodeV2,
                &launch(),
                Action::Register,
                false
            )
            .is_err()
        );
        assert!(
            edit_config(
                &v2.to_string(),
                Client::OpenCodeV1,
                &launch(),
                Action::Register,
                false
            )
            .is_err()
        );
    }

    #[test]
    fn jsonc_keeps_comments_and_other_servers() {
        let before = "{\r\n// 設定\r\n\"mcp\": {\"servers\": {/* other */\"other\": {\"url\":\"https://example.org//x\"},},},\r\n\"model\":\"test\",\r\n}";
        let edit = edit_config(
            before,
            Client::OpenCodeV2,
            &launch(),
            Action::Register,
            true,
        )
        .unwrap();
        assert!(edit.changed);
        assert!(edit.after.contains("/* other */\"other\""));
        assert!(edit.after.contains("\"url\":\"https://example.org//x\""));
        assert!(edit.after.contains("// 設定\r\n"));
        let removed = edit_config(
            &edit.after,
            Client::OpenCodeV2,
            &launch(),
            Action::Remove,
            true,
        )
        .unwrap();
        assert_eq!(
            parse(before, true).unwrap().value,
            parse(&removed.after, true).unwrap().value
        );
        assert!(removed.after.contains("/* other */"));
    }

    #[test]
    fn realistic_jsonc_fixture_preserves_other_mcp_and_hides_credentials() {
        let fixture = include_str!("fixtures/opencode-existing.jsonc");
        let source = format!("\u{feff}{}", crlf_test_fixture(fixture));
        let original = parse(&source, true).unwrap().value;
        let added = edit_config(
            &source,
            Client::OpenCodeV2,
            &launch(),
            Action::Register,
            true,
        )
        .unwrap();
        let mut expected = original.clone();
        expected["mcp"]["servers"]["nodes"] = launch().entry(Client::OpenCodeV2);
        assert_eq!(parse(&added.after, true).unwrap().value, expected);
        assert!(added.after.starts_with('\u{feff}'));
        assert!(added.after.contains("// 既存設定を保持\r\n"));
        assert!(!added.summary.contains("FIXTURE_NOT_A_REAL_SECRET"));
        assert!(!added.summary.contains("example.invalid"));
        let removed = edit_config(
            &added.after,
            Client::OpenCodeV2,
            &launch(),
            Action::Remove,
            true,
        )
        .unwrap();
        assert_eq!(parse(&removed.after, true).unwrap().value, original);
        assert!(removed.after.contains("// 既存設定を保持\r\n"));
        assert!(!removed.summary.contains("FIXTURE_NOT_A_REAL_SECRET"));
    }

    #[test]
    fn existing_name_is_not_overwritten() {
        let source = r#"{"mcpServers":{"nodes":{"command":"other","args":[]}}}"#;
        for action in [Action::Register, Action::Remove] {
            assert!(edit_config(source, Client::Claude, &launch(), action, false).is_err());
        }
    }

    #[test]
    fn cursor_explicit_stdio_and_legacy_entry_are_distinct() {
        let launch = launch();
        let generated = snippet(Client::Cursor, &launch).unwrap();
        let value: Value = serde_json::from_str(&generated).unwrap();
        assert_eq!(value["mcpServers"]["nodes"]["type"], "stdio");
        assert_eq!(value["mcpServers"]["nodes"]["args"][1], "日本語 空白");

        let mut legacy = value;
        let removed = legacy["mcpServers"]["nodes"]
            .as_object_mut()
            .unwrap()
            .remove("type");
        assert_eq!(removed, Some(json!("stdio")));
        let source = legacy.to_string();
        for action in [Action::Register, Action::Remove] {
            let result = edit_config(&source, Client::Cursor, &launch, action, false);
            assert!(result.is_err());
        }
    }

    #[test]
    fn idempotence_and_remove_readd() {
        let first = edit_config("{}", Client::Cursor, &launch(), Action::Register, false).unwrap();
        let second = edit_config(
            &first.after,
            Client::Cursor,
            &launch(),
            Action::Register,
            false,
        )
        .unwrap();
        assert!(!second.changed);
        let removed = edit_config(
            &second.after,
            Client::Cursor,
            &launch(),
            Action::Remove,
            false,
        )
        .unwrap();
        assert!(removed.changed);
        let readded = edit_config(
            &removed.after,
            Client::Cursor,
            &launch(),
            Action::Register,
            false,
        )
        .unwrap();
        assert_eq!(
            parse(&readded.after, false).unwrap().value,
            parse(&first.after, false).unwrap().value
        );
    }

    #[test]
    fn removal_first_middle_last_and_trailing_comma() {
        let entry = launch().entry(Client::Cursor);
        for members in [
            format!(r#""nodes":{entry},"other":1"#),
            format!(r#""other":1,"nodes":{entry},"third":2"#),
            format!(r#""other":1,"nodes":{entry}"#),
            format!(r#""other":1,"nodes":{entry},"#),
        ] {
            let source = format!(r#"{{"mcpServers":{{{members}}}}}"#);
            // Cursor is strict JSON; trailing comma must be refused.
            let result = edit_config(&source, Client::Cursor, &launch(), Action::Remove, false);
            if members.ends_with(',') {
                assert!(result.is_err());
            } else {
                let edited: Value = serde_json::from_str(&result.unwrap().after).unwrap();
                assert_eq!(edited["mcpServers"]["other"], 1);
                assert!(edited["mcpServers"].get("nodes").is_none());
            }
        }
    }

    #[test]
    fn codex_preserves_existing_toml_bytes_and_secrets() {
        let fixture = include_str!("fixtures/codex-existing.toml");
        let lf = fixture.replace("\r\n", "\n");
        for source in ["", &lf, "# comment without final newline"] {
            let added = edit_codex(source, &launch(), Action::Register).unwrap();
            assert!(added.changed);
            assert!(added.after.starts_with(source));
            assert!(codex_has_nodes(&added.after).unwrap());
            assert!(!added.summary.contains("FIXTURE_NOT_A_REAL_SECRET"));
            assert!(
                !edit_codex(&added.after, &launch(), Action::Register)
                    .unwrap()
                    .changed
            );
            let removed = edit_codex(&added.after, &launch(), Action::Remove).unwrap();
            assert_eq!(removed.after, source);
            assert!(!removed.summary.contains("FIXTURE_NOT_A_REAL_SECRET"));
        }
        let crlf = crlf_test_fixture(fixture);
        let added = edit_codex(&crlf, &launch(), Action::Register).unwrap();
        assert!(added.after.starts_with(&crlf));
        assert_eq!(
            edit_codex(&added.after, &launch(), Action::Remove)
                .unwrap()
                .after,
            crlf
        );
        let legacy = snippet(Client::Codex, &launch()).unwrap();
        assert_eq!(
            edit_codex(&legacy, &launch(), Action::Remove)
                .unwrap()
                .after,
            ""
        );
    }

    #[test]
    fn codex_refuses_conflicts_malformed_or_edited_stanza() {
        for source in [
            "[mcp_servers.nodes]\ncommand = \"other\"\n",
            "[mcp_servers.\"nodes\"]\ncommand = \"other\"\n",
            "mcp_servers.nodes.command = \"other\"\n",
            "mcp_servers = { nodes = { command = \"other\" } }\n",
            "mcp_servers = 1\n",
            "model = \"FIXTURE_NOT_A_REAL_SECRET",
        ] {
            for action in [Action::Register, Action::Remove] {
                let error = edit_codex(source, &launch(), action).unwrap_err();
                assert!(!error.contains("FIXTURE_NOT_A_REAL_SECRET"));
            }
        }
        let added = edit_codex("# keep\n", &launch(), Action::Register).unwrap();
        let edited = format!("{}# user comment\n", added.after);
        for action in [Action::Register, Action::Remove] {
            assert!(edit_codex(&edited, &launch(), action).is_err());
        }
        assert!(
            !edit_codex("# keep\n", &launch(), Action::Remove)
                .unwrap()
                .changed
        );
    }

    #[test]
    fn powershell_quotes_each_argument() {
        let mut launch = launch();
        launch.args.push("it's a path".into());
        let command = powershell_add(Client::OpenCodeV2, &launch, false)
            .unwrap()
            .unwrap();
        assert!(command.contains("'it''s a path'"));
        assert!(command.contains("'日本語 空白'"));
        assert!(
            powershell_add(Client::Codex, &launch, false)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn malformed_duplicates_and_interpolation_are_refused() {
        for source in [
            "[]",
            r#"{"mcpServers":[]}"#,
            r#"{"a":1,"a":2}"#,
            r#"{"x":01}"#,
            r#"{"x":1,}"#,
        ] {
            assert!(
                edit_config(source, Client::Claude, &launch(), Action::Register, false).is_err(),
                "{source}"
            );
        }
        let mut invalid = launch();
        invalid.args.push("$HOME".into());
        assert!(snippet(Client::OpenCodeV2, &invalid).is_err());
        assert!(
            snippet(Client::Codex, &launch())
                .unwrap()
                .contains("[mcp_servers.nodes]")
        );
    }
}

#[cfg(test)]
#[path = "config_regression.rs"]
mod regression;
