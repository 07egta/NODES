//! LAN link that sends a finished G-code file to a printer running Moonraker
//! (Klipper) or OctoPrint, and reads its status.
//!
//! Nothing here runs by itself. The UI calls [`send`] or [`fetch_status`] only
//! after the user presses a button. Only plain `http://` LAN addresses are used
//! (no TLS). Tests use [`DryRun`], so they never open a socket.

use std::sync::Mutex;
use std::time::Duration;

/// Largest G-code file accepted for upload.
pub const MAX_UPLOAD_BYTES: usize = 64 * 1024 * 1024;
const MAX_API_KEY_BYTES: usize = 256;
const MAX_REPLY_BYTES: u64 = 256 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const QUICK_TIMEOUT: Duration = Duration::from_secs(10);
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);
const API_KEY_HEADER: &str = "X-Api-Key";
const BAD_REPLY: &str = "プリンターから読み取れない応答がありました。";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrinterKind {
    #[default]
    Moonraker,
    OctoPrint,
}

impl PrinterKind {
    pub const ALL: [PrinterKind; 2] = [PrinterKind::Moonraker, PrinterKind::OctoPrint];

    /// Stable key used in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            PrinterKind::Moonraker => "moonraker",
            PrinterKind::OctoPrint => "octoprint",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key.trim())
    }

    pub fn label(self) -> &'static str {
        match self {
            PrinterKind::Moonraker => "Klipper（Moonraker）",
            PrinterKind::OctoPrint => "OctoPrint",
        }
    }

    fn default_port(self) -> u16 {
        match self {
            PrinterKind::Moonraker => 7125,
            PrinterKind::OctoPrint => 80,
        }
    }
}

/// A printer on the LAN, as `http://host:port`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    base: String,
}

impl Target {
    /// Accepts `192.168.1.20`, `192.168.1.20:7125` or `http://printer.local:5000`.
    pub fn parse(kind: PrinterKind, address: &str) -> Result<Self, String> {
        let text = address.trim();
        if text.is_empty() {
            return Err("プリンターのアドレスを入力してください。".into());
        }
        if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("アドレスに空白や改行は使えません。".into());
        }
        if text.to_ascii_lowercase().starts_with("https://") {
            return Err(
                "https:// には未対応です。LAN 内のプリンターは http:// のアドレスで指定してください。"
                    .into(),
            );
        }
        let rest = match text.get(..7) {
            Some(prefix) if prefix.eq_ignore_ascii_case("http://") => &text[7..],
            _ => text,
        };
        let rest = rest.trim_end_matches('/');
        if rest.contains('/') {
            return Err(
                "アドレスはパスを含めず、192.168.1.20 や 192.168.1.20:7125 の形で入力してください。"
                    .into(),
            );
        }
        let (host, port) = match rest.rsplit_once(':') {
            Some((host, port)) => {
                let port: u16 = port
                    .parse()
                    .ok()
                    .filter(|port| *port != 0)
                    .ok_or("ポート番号が正しくありません。")?;
                (host, port)
            }
            None => (rest, kind.default_port()),
        };
        let host_ok = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
        if !host_ok {
            return Err("アドレスの形式が正しくありません。".into());
        }
        Ok(Self {
            base: format!("http://{host}:{port}"),
        })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// Full URL for an API path such as `/api/job` (the path starts with `/`).
    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }
}

/// An API key is optional. Blank means no key. Control characters are refused
/// because the key is written to the settings file on one line.
pub fn clean_api_key(raw: &str) -> Result<Option<String>, String> {
    let key = raw.trim();
    if key.is_empty() {
        return Ok(None);
    }
    if key.len() > MAX_API_KEY_BYTES || key.chars().any(char::is_control) {
        return Err("APIキーの形式が正しくありません。".into());
    }
    Ok(Some(key.to_owned()))
}

/// A file name the printer can store: ASCII letters, digits, `-` and `_`, ending in `.gcode`.
/// Non-ASCII names (for example Japanese project names) become `_` and may fall back to `nodes`.
pub fn remote_file_name(name: &str) -> String {
    let trimmed = name.trim();
    let stem = match trimmed.len().checked_sub(6) {
        Some(at)
            if trimmed.is_char_boundary(at) && trimmed[at..].eq_ignore_ascii_case(".gcode") =>
        {
            &trimmed[..at]
        }
        _ => trimmed,
    };
    let mapped: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut out: String = mapped.trim_matches('_').chars().take(60).collect();
    if out.is_empty() {
        out = "nodes".into();
    }
    format!("{out}.gcode")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Upload,
    StartPrint,
    Status,
    PrinterStatus,
}

impl Step {
    fn label(self) -> &'static str {
        match self {
            Step::Upload => "ファイルの送信",
            Step::StartPrint => "印刷の開始",
            Step::Status => "状態の確認",
            Step::PrinterStatus => "温度の確認",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Get,
    Post,
}

/// One HTTP request the link will make. Built before any network use, so a dry run can show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub step: Step,
    pub verb: Verb,
    pub url: String,
    pub api_key: Option<String>,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
    pub timeout: Duration,
}

impl Request {
    /// One line for a dry-run listing.
    pub fn describe(&self) -> String {
        let verb = match self.verb {
            Verb::Get => "GET",
            Verb::Post => "POST",
        };
        if self.body.is_empty() {
            format!("{verb} {}", self.url)
        } else {
            format!("{verb} {}（{} バイト）", self.url, self.body.len())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportError {
    Timeout,
    Unreachable,
}

pub trait Transport {
    fn execute(&self, request: &Request) -> Result<Reply, TransportError>;
}

/// The real network transport. Plain HTTP only, no redirects, bounded reply size.
pub struct Net;

impl Transport for Net {
    fn execute(&self, request: &Request) -> Result<Reply, TransportError> {
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(request.timeout))
            .http_status_as_error(false)
            .max_redirects(0)
            .build();
        let agent = ureq::Agent::new_with_config(config);
        let outcome = match request.verb {
            Verb::Get => {
                let mut call = agent.get(&request.url);
                if let Some(key) = &request.api_key {
                    call = call.header(API_KEY_HEADER, key);
                }
                call.call()
            }
            Verb::Post => {
                let mut call = agent.post(&request.url);
                if let Some(key) = &request.api_key {
                    call = call.header(API_KEY_HEADER, key);
                }
                if let Some(kind) = &request.content_type {
                    call = call.header("Content-Type", kind);
                }
                call.send(request.body.as_slice())
            }
        };
        let mut response = outcome.map_err(|error| match error {
            ureq::Error::Timeout(_) => TransportError::Timeout,
            _ => TransportError::Unreachable,
        })?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_REPLY_BYTES)
            .read_to_string()
            .map_err(|_| TransportError::Unreachable)?;
        Ok(Reply { status, body })
    }
}

/// Records requests and answers each one with a fixed reply. Makes no network calls.
pub struct DryRun {
    seen: Mutex<Vec<Request>>,
    reply: Reply,
}

impl DryRun {
    pub fn replying(status: u16, body: &str) -> Self {
        Self {
            seen: Mutex::new(Vec::new()),
            reply: Reply {
                status,
                body: body.to_owned(),
            },
        }
    }

    pub fn seen(&self) -> Vec<Request> {
        self.seen
            .lock()
            .map(|seen| seen.clone())
            .unwrap_or_default()
    }
}

impl Transport for DryRun {
    fn execute(&self, request: &Request) -> Result<Reply, TransportError> {
        if let Ok(mut seen) = self.seen.lock() {
            seen.push(request.clone());
        }
        Ok(self.reply.clone())
    }
}

/// Requests for uploading a file, and for starting it when `start_print` is set.
pub fn plan_send(
    kind: PrinterKind,
    target: &Target,
    api_key: Option<&str>,
    gcode: &[u8],
    file_name: &str,
    start_print: bool,
) -> Result<Vec<Request>, String> {
    if gcode.is_empty() {
        return Err("書き出す G-code がありません。".into());
    }
    if gcode.len() > MAX_UPLOAD_BYTES {
        return Err("G-code が大きすぎます（上限 64 MB）。".into());
    }
    let name = remote_file_name(file_name);
    let api_key = api_key.map(str::to_owned);
    let (fields, path): (&[(&str, &str)], &str) = match kind {
        PrinterKind::Moonraker => (&[("root", "gcodes")], "/server/files/upload"),
        PrinterKind::OctoPrint => (&[("select", "true")], "/api/files/local"),
    };
    let (content_type, body) = multipart(fields, &name, gcode);
    let mut requests = vec![Request {
        step: Step::Upload,
        verb: Verb::Post,
        url: target.url(path),
        api_key: api_key.clone(),
        content_type: Some(content_type),
        body,
        timeout: UPLOAD_TIMEOUT,
    }];
    if start_print {
        let start = match kind {
            PrinterKind::Moonraker => Request {
                step: Step::StartPrint,
                verb: Verb::Post,
                url: target.url(&format!("/printer/print/start?filename={name}")),
                api_key,
                content_type: None,
                body: Vec::new(),
                timeout: QUICK_TIMEOUT,
            },
            PrinterKind::OctoPrint => Request {
                step: Step::StartPrint,
                verb: Verb::Post,
                url: target.url("/api/job"),
                api_key,
                content_type: Some("application/json".into()),
                body: br#"{"command":"start"}"#.to_vec(),
                timeout: QUICK_TIMEOUT,
            },
        };
        requests.push(start);
    }
    Ok(requests)
}

/// Requests for reading the printer's state.
pub fn plan_status(kind: PrinterKind, target: &Target, api_key: Option<&str>) -> Vec<Request> {
    let key = api_key.map(str::to_owned);
    let get = |step: Step, path: &str| Request {
        step,
        verb: Verb::Get,
        url: target.url(path),
        api_key: key.clone(),
        content_type: None,
        body: Vec::new(),
        timeout: QUICK_TIMEOUT,
    };
    match kind {
        PrinterKind::Moonraker => vec![get(
            Step::Status,
            "/printer/objects/query?print_stats&display_status&extruder&heater_bed",
        )],
        PrinterKind::OctoPrint => vec![
            get(Step::Status, "/api/job"),
            get(Step::PrinterStatus, "/api/printer"),
        ],
    }
}

/// Runs the requests in order. Stops at the first failure with a Japanese message.
pub fn run(transport: &dyn Transport, requests: &[Request]) -> Result<Vec<(Step, Reply)>, String> {
    let mut replies = Vec::with_capacity(requests.len());
    for request in requests {
        let reply = transport
            .execute(request)
            .map_err(|error| transport_message(request.step, error))?;
        if !(200..300).contains(&reply.status) {
            return Err(http_message(request.step, reply.status));
        }
        replies.push((request.step, reply));
    }
    Ok(replies)
}

/// Uploads the file and optionally starts it. Returns a one-line Japanese summary.
pub fn send(
    transport: &dyn Transport,
    kind: PrinterKind,
    target: &Target,
    api_key: Option<&str>,
    gcode: &[u8],
    file_name: &str,
    start_print: bool,
) -> Result<String, String> {
    let requests = plan_send(kind, target, api_key, gcode, file_name, start_print)?;
    run(transport, &requests)?;
    let name = remote_file_name(file_name);
    Ok(if start_print {
        format!("送信して印刷を開始しました（{name}）。")
    } else {
        format!("送信しました（{name}）。印刷はプリンター側で開始してください。")
    })
}

/// Reads the printer's state and temperatures, then formats them for display.
pub fn fetch_status(
    transport: &dyn Transport,
    kind: PrinterKind,
    target: &Target,
    api_key: Option<&str>,
) -> Result<PrinterState, String> {
    let replies = run(transport, &plan_status(kind, target, api_key))?;
    match kind {
        PrinterKind::Moonraker => {
            let body = find_reply(&replies, Step::Status)?;
            parse_moonraker(&body)
        }
        PrinterKind::OctoPrint => {
            let job = find_reply(&replies, Step::Status)?;
            // The temperature call can fail while the printer is disconnected. The job state still counts.
            let printer = replies
                .iter()
                .find(|(step, _)| *step == Step::PrinterStatus)
                .map(|(_, reply)| reply.body.clone());
            parse_octoprint(&job, printer.as_deref())
        }
    }
}

fn find_reply(replies: &[(Step, Reply)], step: Step) -> Result<String, String> {
    replies
        .iter()
        .find(|(found, _)| *found == step)
        .map(|(_, reply)| reply.body.clone())
        .ok_or_else(|| BAD_REPLY.to_owned())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrinterState {
    pub state: String,
    pub file: Option<String>,
    pub progress_percent: Option<f64>,
    pub nozzle_c: Option<f64>,
    pub bed_c: Option<f64>,
}

impl PrinterState {
    /// Lines for the panel, in Japanese.
    pub fn format(&self) -> String {
        let mut lines = vec![format!("状態: {}", state_label(&self.state))];
        if let Some(file) = &self.file {
            lines.push(format!("ファイル: {file}"));
        }
        if let Some(progress) = self.progress_percent {
            lines.push(format!("進捗: {progress:.1} %"));
        }
        if let Some(nozzle) = self.nozzle_c {
            lines.push(format!("ノズル: {nozzle:.1} ℃"));
        }
        if let Some(bed) = self.bed_c {
            lines.push(format!("ベッド: {bed:.1} ℃"));
        }
        lines.join("\n")
    }
}

fn state_label(state: &str) -> String {
    match state.to_ascii_lowercase().as_str() {
        "printing" => "印刷中".into(),
        "paused" | "pausing" => "一時停止".into(),
        "standby" | "operational" | "idle" => "待機中".into(),
        "complete" | "completed" => "完了".into(),
        "cancelled" | "canceled" | "cancelling" => "中止".into(),
        "error" => "エラー".into(),
        "shutdown" => "停止".into(),
        "" | "unknown" => "不明".into(),
        _ => state.to_owned(),
    }
}

/// Reads the Moonraker `printer/objects/query` reply.
pub fn parse_moonraker(body: &str) -> Result<PrinterState, String> {
    let value: serde_json::Value = serde_json::from_str(body).map_err(|_| BAD_REPLY.to_owned())?;
    let status = value
        .pointer("/result/status")
        .ok_or_else(|| BAD_REPLY.to_owned())?;
    let text = |path: &str| {
        status
            .pointer(path)
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let number = |path: &str| {
        status
            .pointer(path)
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite())
    };
    Ok(PrinterState {
        state: text("/print_stats/state").unwrap_or_default(),
        file: text("/print_stats/filename"),
        progress_percent: number("/display_status/progress").map(|p| (p * 100.0).clamp(0.0, 100.0)),
        nozzle_c: number("/extruder/temperature"),
        bed_c: number("/heater_bed/temperature"),
    })
}

/// Reads the OctoPrint `api/job` reply and, if present, the `api/printer` reply.
pub fn parse_octoprint(job: &str, printer: Option<&str>) -> Result<PrinterState, String> {
    let value: serde_json::Value = serde_json::from_str(job).map_err(|_| BAD_REPLY.to_owned())?;
    let text = |path: &str| {
        value
            .pointer(path)
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let mut state = PrinterState {
        state: text("/state").unwrap_or_default(),
        file: text("/job/file/name"),
        progress_percent: value
            .pointer("/progress/completion")
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite())
            .map(|p| p.clamp(0.0, 100.0)),
        nozzle_c: None,
        bed_c: None,
    };
    if let Some(printer) = printer
        && let Ok(temps) = serde_json::from_str::<serde_json::Value>(printer)
    {
        let actual = |path: &str| {
            temps
                .pointer(path)
                .and_then(|v| v.get("actual"))
                .and_then(serde_json::Value::as_f64)
                .filter(|v| v.is_finite())
        };
        state.nozzle_c = actual("/temperature/tool0");
        state.bed_c = actual("/temperature/bed");
    }
    Ok(state)
}

fn transport_message(step: Step, error: TransportError) -> String {
    match error {
        TransportError::Timeout => format!(
            "{}: プリンターからの応答がありません（タイムアウト）。電源とアドレスを確認してください。",
            step.label()
        ),
        TransportError::Unreachable => format!(
            "{}: プリンターに接続できませんでした。アドレスと、同じネットワークにつながっているかを確認してください。",
            step.label()
        ),
    }
}

fn http_message(step: Step, status: u16) -> String {
    let reason = match status {
        401 | 403 => {
            "APIキーが正しくありません。OctoPrint は設定の API Key を入力してください。".into()
        }
        404 => {
            "接続先の API が見つかりません。機種の種類（Moonraker / OctoPrint）を確認してください。"
                .into()
        }
        409 if step == Step::StartPrint => {
            "ほかの印刷が進行中か、プリンターが準備できていません。".into()
        }
        409 => "プリンターが接続されていないか、準備できていません。".into(),
        413 => "ファイルが大きすぎます。".into(),
        500..=599 => format!("プリンター側でエラーが起きました（HTTP {status}）。"),
        _ => format!("予期しない応答がありました（HTTP {status}）。"),
    };
    format!("{}に失敗しました: {reason}", step.label())
}

/// `multipart/form-data` body with the file in part `file`. The boundary never appears in the data.
fn multipart(fields: &[(&str, &str)], file_name: &str, data: &[u8]) -> (String, Vec<u8>) {
    let mut suffix = 0u32;
    let boundary = loop {
        let candidate = format!("nodes-printer-link-{suffix:04x}");
        let marker = format!("--{candidate}");
        if !contains(data, marker.as_bytes()) {
            break candidate;
        }
        suffix += 1;
    };
    let mut body = Vec::with_capacity(data.len() + 512);
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(kind: PrinterKind, address: &str) -> Target {
        match Target::parse(kind, address) {
            Ok(target) => target,
            Err(error) => panic!("test address should parse: {error}"),
        }
    }

    #[test]
    fn address_defaults_to_the_port_of_each_api() {
        assert_eq!(
            target(PrinterKind::Moonraker, "192.168.1.20").base(),
            "http://192.168.1.20:7125"
        );
        assert_eq!(
            target(PrinterKind::OctoPrint, " printer.local ").base(),
            "http://printer.local:80"
        );
        assert_eq!(
            target(PrinterKind::OctoPrint, "http://10.0.0.5:5000/").base(),
            "http://10.0.0.5:5000"
        );
    }

    #[test]
    fn bad_addresses_get_japanese_errors() {
        for bad in [
            "",
            "   ",
            "https://10.0.0.5",
            "10.0.0.5/api",
            "a b",
            "x@y",
            "host:0",
            "host:99999",
            ":80",
        ] {
            let error = Target::parse(PrinterKind::Moonraker, bad).err();
            assert!(error.is_some(), "{bad:?} should be refused");
        }
        let https = Target::parse(PrinterKind::Moonraker, "https://10.0.0.5").err();
        assert!(https.is_some_and(|text| text.contains("https")));
    }

    #[test]
    fn api_key_is_optional_and_single_line() {
        assert_eq!(clean_api_key("  "), Ok(None));
        assert_eq!(clean_api_key(" abc123 "), Ok(Some("abc123".into())));
        assert!(clean_api_key("ab\ncd").is_err());
        assert!(clean_api_key(&"k".repeat(MAX_API_KEY_BYTES + 1)).is_err());
    }

    #[test]
    fn remote_names_are_ascii_and_end_in_gcode() {
        assert_eq!(remote_file_name("Vase 1.gcode"), "Vase_1.gcode");
        assert_eq!(remote_file_name("花瓶"), "nodes.gcode");
        assert_eq!(remote_file_name("../../etc"), "etc.gcode");
        assert_eq!(remote_file_name("plain"), "plain.gcode");
        assert!(remote_file_name(&"a".repeat(500)).len() <= 66);
    }

    #[test]
    fn moonraker_send_uploads_then_starts() {
        let t = target(PrinterKind::Moonraker, "10.0.0.5");
        let requests = plan_send(
            PrinterKind::Moonraker,
            &t,
            Some("key"),
            b"G28\n",
            "vase.gcode",
            true,
        )
        .unwrap_or_default();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].url, "http://10.0.0.5:7125/server/files/upload");
        assert_eq!(
            requests[1].url,
            "http://10.0.0.5:7125/printer/print/start?filename=vase.gcode"
        );
        assert!(requests.iter().all(|r| r.api_key.as_deref() == Some("key")));
        let body = String::from_utf8_lossy(&requests[0].body);
        assert!(body.contains("name=\"root\"\r\n\r\ngcodes"));
        assert!(body.contains("filename=\"vase.gcode\""));
        assert!(body.contains("G28\n"));
    }

    #[test]
    fn octoprint_send_selects_then_starts_without_upload_print_flag() {
        let t = target(PrinterKind::OctoPrint, "10.0.0.6");
        let requests = plan_send(
            PrinterKind::OctoPrint,
            &t,
            None,
            b"G28\n",
            "vase.gcode",
            false,
        )
        .unwrap_or_default();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, "http://10.0.0.6:80/api/files/local");
        assert!(String::from_utf8_lossy(&requests[0].body).contains("name=\"select\"\r\n\r\ntrue"));
        let started = plan_send(
            PrinterKind::OctoPrint,
            &t,
            None,
            b"G28\n",
            "vase.gcode",
            true,
        )
        .unwrap_or_default();
        assert_eq!(started[1].body, br#"{"command":"start"}"#);
        assert_eq!(started[1].url, "http://10.0.0.6:80/api/job");
    }

    #[test]
    fn empty_and_oversized_files_are_refused_before_any_request() {
        let t = target(PrinterKind::Moonraker, "10.0.0.5");
        assert!(plan_send(PrinterKind::Moonraker, &t, None, b"", "a", false).is_err());
        let huge = vec![b' '; MAX_UPLOAD_BYTES + 1];
        assert!(plan_send(PrinterKind::Moonraker, &t, None, &huge, "a", false).is_err());
    }

    #[test]
    fn multipart_boundary_avoids_the_file_contents() {
        let data = b"--nodes-printer-link-0000 inside";
        let (content_type, body) = multipart(&[], "a.gcode", data);
        assert!(content_type.ends_with("nodes-printer-link-0001"));
        assert!(contains(&body, data));
    }

    #[test]
    fn dry_run_records_requests_without_network() {
        let t = target(PrinterKind::Moonraker, "10.0.0.5");
        let dry = DryRun::replying(201, "{}");
        let line = send(
            &dry,
            PrinterKind::Moonraker,
            &t,
            None,
            b"G28\n",
            "vase.gcode",
            true,
        );
        assert!(line.is_ok());
        let seen = dry.seen();
        assert_eq!(seen.len(), 2);
        assert!(
            seen[0]
                .describe()
                .starts_with("POST http://10.0.0.5:7125/server/files/upload")
        );
    }

    #[test]
    fn http_errors_are_explained_in_japanese() {
        let t = target(PrinterKind::OctoPrint, "10.0.0.6");
        let unauthorized = DryRun::replying(403, "");
        let error = send(
            &unauthorized,
            PrinterKind::OctoPrint,
            &t,
            None,
            b"G28\n",
            "a",
            false,
        );
        assert!(error.err().is_some_and(|text| text.contains("APIキー")));

        let busy = DryRun::replying(409, "");
        let upload = send(
            &busy,
            PrinterKind::OctoPrint,
            &t,
            None,
            b"G28\n",
            "a",
            false,
        );
        assert!(
            upload
                .err()
                .is_some_and(|text| text.contains("ファイルの送信に失敗"))
        );

        struct BusyOnStart;
        impl Transport for BusyOnStart {
            fn execute(&self, request: &Request) -> Result<Reply, TransportError> {
                Ok(Reply {
                    status: if request.step == Step::StartPrint {
                        409
                    } else {
                        201
                    },
                    body: String::new(),
                })
            }
        }
        let start = send(
            &BusyOnStart,
            PrinterKind::OctoPrint,
            &t,
            None,
            b"G28\n",
            "a",
            true,
        );
        assert!(
            start
                .err()
                .is_some_and(|text| text.contains("印刷の開始に失敗"))
        );
    }

    #[test]
    fn transport_timeouts_and_refusals_have_messages() {
        let requests = plan_status(
            PrinterKind::Moonraker,
            &target(PrinterKind::Moonraker, "10.0.0.5"),
            None,
        );
        let timeout = transport_message(requests[0].step, TransportError::Timeout);
        assert!(timeout.contains("タイムアウト"));
        let refused = transport_message(requests[0].step, TransportError::Unreachable);
        assert!(refused.contains("接続できませんでした"));
    }

    #[test]
    fn moonraker_status_is_parsed_and_clamped() {
        let body = r#"{"result":{"status":{"print_stats":{"state":"printing","filename":"vase.gcode"},
            "display_status":{"progress":0.42},"extruder":{"temperature":209.5},"heater_bed":{"temperature":60.0}}}}"#;
        let state = parse_moonraker(body).unwrap_or_default();
        assert_eq!(state.state, "printing");
        assert_eq!(state.file.as_deref(), Some("vase.gcode"));
        assert_eq!(state.progress_percent, Some(42.0));
        assert_eq!(state.nozzle_c, Some(209.5));
        assert!(state.format().contains("印刷中"));
        assert!(parse_moonraker("not json").is_err());
        assert!(parse_moonraker("{}").is_err());
    }

    #[test]
    fn octoprint_status_tolerates_missing_temperatures() {
        let job = r#"{"state":"Printing","job":{"file":{"name":"vase.gcode"}},"progress":{"completion":250.0}}"#;
        let state = parse_octoprint(job, Some(r#"{"error":"not connected"}"#)).unwrap_or_default();
        assert_eq!(state.state, "Printing");
        assert_eq!(state.progress_percent, Some(100.0));
        assert_eq!(state.nozzle_c, None);
        let temps = r#"{"temperature":{"tool0":{"actual":200.1},"bed":{"actual":58.0}}}"#;
        let with = parse_octoprint(job, Some(temps)).unwrap_or_default();
        assert_eq!(with.bed_c, Some(58.0));
        assert!(parse_octoprint("{", None).is_err());
    }

    #[test]
    fn status_fetch_runs_against_a_fake_reply() {
        let t = target(PrinterKind::Moonraker, "10.0.0.5");
        let dry = DryRun::replying(
            200,
            r#"{"result":{"status":{"print_stats":{"state":"standby"}}}}"#,
        );
        let state = fetch_status(&dry, PrinterKind::Moonraker, &t, None).unwrap_or_default();
        assert_eq!(state.state, "standby");
        assert_eq!(dry.seen()[0].verb, Verb::Get);
    }
}
