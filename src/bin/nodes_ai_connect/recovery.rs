//! Presentation-only recovery guidance for the existing AI connection setup.
//! Never display arbitrary error text, paths, arguments, or client output.
use eframe::egui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    ServerExecutable,
    ClientExecutable,
    ConfigInvalid,
    ConfigConflict,
    ConfigScope,
    ConfigUnknown,
    StaleConfig,
    ProbeInputs,
    ProbeStart,
    ProbeDisconnected,
    ProbeFailed,
    ProbeTimeout,
    ProbeVersion,
    ProbeUnknown,
    ManualClient,
    Unconfirmed,
}

impl Recovery {
    pub fn from_config(error: &str) -> Self {
        // Only recognize existing fixed diagnostics. Unknown OS/parser errors
        // stay unknown; their contents are never passed to an egui widget.
        match error {
            "nodes-cli / NODES3D GUI は MCP サーバーではありません。" => {
                Self::ServerExecutable
            }
            "既存のプロジェクトフォルダーを絶対パスで指定してください。"
            | "絶対パスと引数を確認してください（制御文字・長すぎる入力は禁止）。"
            | "設定先には絶対パスを指定してください。"
            | "正規の絶対パスを指定してください。"
            | "TOML の構文が不正です。手動で確認してください。"
            | "mcp_servers がテーブルではありません。"
            | "JSON の構文が不正です。"
            | "JSON 文字列が不正です。"
            | "JSON の値が不正です。"
            | "閉じていないコメントです。"
            | "閉じていない文字列です。"
            | "JSON の入れ子が深すぎます。"
            | "重複キーのある設定は変更できません。"
            | "設定は単一の JSON オブジェクトである必要があります。"
            | "MCP 設定がオブジェクトではありません。"
            | "mcp がオブジェクトではありません。"
            | "区切りが不正です。"
            | "設定ファイルが 512 KiB を超えています。"
            | "UTF-8 でない設定は手動で変更してください。" => Self::ConfigInvalid,
            "同名の異なる設定または編集済みの設定があります。手動で確認してください。"
            | "同名の異なる設定が存在します。自動上書き・解除は行いません。"
            | "JSON と JSONC の両方があります。手動で対象を選択してください。"
            | "直下と .opencode の両方に設定があります。手動で対象を確認してください。"
            | "OpenCode の V1/V2 設定が混在する可能性があります。版を確認してください。" => {
                Self::ConfigConflict
            }
            "OpenCode の設定先を変更する環境変数が存在します。手動設定を利用してください。"
            | "CODEX_HOME が設定されています。手動設定を利用してください。"
            | "ホームフォルダーが不明です。"
            | "旧版の .opencode 設定は手動で確認してください。"
            | "Claude の user/local スコープは CLI で手動設定してください。"
            | "変数展開記号を含むパス・引数は手動で設定してください。"
            | "この形式の自動書き換えは行いません。"
            | "対象エントリー内にコメント等があります。手動で解除してください。" => {
                Self::ConfigScope
            }
            "プレビュー後に設定が変化しました。再確認してください。"
            | "設定が変化しました。再確認してください。"
            | "保存直前に設定が変化しました。上書きしません。" => {
                Self::StaleConfig
            }
            _ => Self::ConfigUnknown,
        }
    }

    pub fn from_probe(error: &str) -> Self {
        match error {
            "信頼できるネイティブ実行ファイルと作業フォルダーを指定してください。" => {
                Self::ProbeInputs
            }
            "クライアントの待機時間を超過しました。子孫プロセスは手動で確認してください。"
            | "クライアントの出力取得がタイムアウトしました。" => {
                Self::ProbeTimeout
            }
            "標準出力を取得できません。"
            | "出力読み取りを開始できません。"
            | "クライアント出力が上限を超えました。" => Self::ProbeFailed,
            "Cursor / Grok Build は設定画面と MCP Logs で確認してください。" => {
                Self::ManualClient
            }
            e if e.starts_with("起動失敗: ") => Self::ProbeStart,
            e if e.starts_with("クライアントが失敗しました: ") => Self::ProbeFailed,
            e if e.starts_with("バージョン: ")
                && e.ends_with("選択した OpenCode の版を確認してください。") =>
            {
                Self::ProbeVersion
            }
            _ => Self::ProbeUnknown,
        }
    }

    fn text(self) -> (&'static str, &'static str) {
        match self {
            Self::ServerExecutable => (
                "MCP サーバーの実行可能ファイルを確認できません。",
                "nodes-agent または対応する nodes-mcp を用意し、実行ファイルの絶対パスを指定してください。nodes-cli は代用できません。",
            ),
            Self::ClientExecutable => (
                "実行可能な AI クライアントを確認できません。",
                "公式配布元から導入して再検出するか、信頼できる実行ファイルの絶対パスを指定してください。Windows の .cmd/.bat はターミナルで手動確認してください。",
            ),
            Self::ConfigInvalid => (
                "設定の形式または入力が不正です。",
                "プロジェクトの絶対パス、起動引数、JSON/JSONC/TOML の構文と設定の構造を確認し、再プレビューしてください。",
            ),
            Self::ConfigConflict => (
                "設定が重複しているか、クライアントの版と一致していません。",
                "設定範囲、選択した版、同名の nodes 登録を確認してください。既存設定を自動で上書きせず、必要なら手動で修正してください。",
            ),
            Self::ConfigScope => (
                "現在の設定範囲または形式は自動設定に対応していません。",
                "クライアント側の有効な設定範囲と公式手順を確認し、必要に応じて手動設定してください。",
            ),
            Self::ConfigUnknown => (
                "設定の確認・変更に失敗しました（原因未確定）。",
                "設定ファイルの場所、読み取り専用状態、アクセス権、他のアプリによる変更を確認し、再プレビューしてください。",
            ),
            Self::StaleConfig => (
                "確認した設定または設定先が変更されました。",
                "現在の設定を再プレビューし、内容を確認してから適用してください。",
            ),
            Self::ProbeInputs => (
                "実行ファイルまたは作業フォルダーを確認できません。",
                "信頼できるネイティブ実行ファイルと既存のプロジェクトフォルダーを絶対パスで指定してください。",
            ),
            Self::ProbeStart => (
                "接続確認を開始できませんでした。",
                "実行ファイル、実行権限、作業フォルダーを確認してください。クライアントが手動で起動できるか確認してください。",
            ),
            Self::ProbeDisconnected => (
                "接続確認処理が結果を返さず終了しました。",
                "クライアントの状態を確認し、必要なら手動で接続を確認してから再実行してください。",
            ),
            Self::ProbeFailed => (
                "接続確認コマンドまたは出力取得に失敗しました（接続状態は未確定）。",
                "クライアントの MCP 画面で nodes の登録、起動設定、接続状態を確認してください。詳細はクライアント側で確認してください。",
            ),
            Self::ProbeTimeout => (
                "接続確認がタイムアウトしました（接続状態は未確定）。",
                "クライアントと残っているプロセスの状態を確認し、必要なら手動で終了してから再確認してください。",
            ),
            Self::ProbeVersion => (
                "選択した OpenCode の版を確認できませんでした。",
                "クライアントの実際の版を確認し、画面の V1/V2 選択と一致させてください。",
            ),
            Self::ProbeUnknown => (
                "接続確認に失敗しました（原因未確定）。",
                "クライアントの MCP 画面で登録、起動設定、接続状態を確認してから再実行してください。",
            ),
            Self::ManualClient => (
                "このクライアントは手動での接続確認が必要です。",
                "クライアントの MCP 設定画面で nodes の状態と利用可能ツールを確認してください。",
            ),
            Self::Unconfirmed => (
                "確認コマンドは正常終了しましたが、実接続は未確認です。",
                "クライアントの MCP 画面で nodes の接続状態と、読み取りツールの実行結果を確認してください。",
            ),
        }
    }

    pub fn show(self, ui: &mut egui::Ui) {
        let (cause, action) = self.text();
        ui.group(|ui| {
            ui.strong("AI 連携の案内");
            ui.label("原因・状態");
            ui.label(cause);
            ui.label("対処方法");
            ui.label(action);
            ui.small("秘密情報を含む可能性がある技術詳細はここには表示しません。");
        });
    }
}

fn safe_version(version: &str) -> bool {
    let digits = version.strip_prefix('v').unwrap_or(version);
    version == "不明"
        || (digits.len() <= 40
            && digits.contains('.')
            && digits.as_bytes().first().is_some_and(u8::is_ascii_digit)
            && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
}

#[derive(Debug)]
pub enum Status {
    Info(String),
    Recovery(Recovery),
}

impl From<&str> for Status {
    fn from(value: &str) -> Self {
        Self::Info(value.into())
    }
}

impl From<String> for Status {
    fn from(value: String) -> Self {
        Self::Info(value)
    }
}

impl Status {
    pub fn from_probe_result(result: Result<String, String>) -> Self {
        // The existing probe produces a bounded version token and a fixed
        // success sentence. Treat any other Ok value as unconfirmed instead
        // of reflecting potentially sensitive process output.
        const CONNECTED: &str = "OpenCode が nodes の connected を報告しました。読み取り・編集の実行結果は別途確認してください。";
        match result {
            Ok(message) => {
                let recognized = message
                    .strip_prefix("バージョン: ")
                    .and_then(|rest| rest.split_once("。 "));
                match recognized {
                    Some((version, CONNECTED)) if safe_version(version) => {
                        Self::Info(format!("バージョン: {version}。 {CONNECTED}"))
                    }
                    _ => Self::Recovery(Recovery::Unconfirmed),
                }
            }
            Err(error) => Self::Recovery(Recovery::from_probe(&error)),
        }
    }

    pub fn clear_recovery(&mut self) {
        if matches!(self, Self::Recovery(_)) {
            *self = "入力を確認し、必要な操作を再実行してください。".into();
        }
    }

    pub fn show(&self, ui: &mut egui::Ui) {
        match self {
            Self::Info(message) => {
                ui.label(message);
            }
            Self::Recovery(recovery) => recovery.show(ui),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_error_fixtures_have_actionable_japanese_guidance() {
        let cases = [
            (
                "TOML の構文が不正です。手動で確認してください。",
                Recovery::ConfigInvalid,
                "構文",
            ),
            ("JSON の構文が不正です。", Recovery::ConfigInvalid, "構文"),
            (
                "nodes-cli / NODES3D GUI は MCP サーバーではありません。",
                Recovery::ServerExecutable,
                "絶対パス",
            ),
            (
                "同名の異なる設定が存在します。自動上書き・解除は行いません。",
                Recovery::ConfigConflict,
                "上書き",
            ),
            (
                "プレビュー後に設定が変化しました。再確認してください。",
                Recovery::StaleConfig,
                "再プレビュー",
            ),
            (
                "CODEX_HOME が設定されています。手動設定を利用してください。",
                Recovery::ConfigScope,
                "手動",
            ),
        ];
        for (error, expected, action) in cases {
            let recovery = Recovery::from_config(error);
            assert_eq!(recovery, expected);
            assert!(!recovery.text().0.is_empty());
            assert!(recovery.text().1.contains(action));
        }
        assert!(Recovery::ClientExecutable.text().1.contains("再検出"));
        assert!(Recovery::ServerExecutable.text().1.contains("nodes-agent"));
    }

    #[test]
    fn probe_failure_fixtures_distinguish_unconfirmed_and_timeout() {
        let cases = [
            ("起動失敗: os error 2", Recovery::ProbeStart),
            (
                "クライアントが失敗しました: exit status: 1。詳細はクライアント側で確認してください。",
                Recovery::ProbeFailed,
            ),
            (
                "クライアントの出力取得がタイムアウトしました。",
                Recovery::ProbeTimeout,
            ),
            (
                "バージョン: v1.0.0。 選択した OpenCode の版を確認してください。",
                Recovery::ProbeVersion,
            ),
            ("unknown error", Recovery::ProbeUnknown),
        ];
        for (error, expected) in cases {
            assert!(matches!(
                Status::from_probe_result(Err(error.into())),
                Status::Recovery(actual) if actual == expected
            ));
        }
        let unconfirmed = "バージョン: v2.1.0。 確認コマンドは正常終了しましたが、nodes の接続成功は確定していません。クライアントの MCP 画面で状態を確認してください。";
        assert!(matches!(
            Status::from_probe_result(Ok(unconfirmed.into())),
            Status::Recovery(Recovery::Unconfirmed)
        ));
        let connected = "バージョン: v2.1.0。 OpenCode が nodes の connected を報告しました。読み取り・編集の実行結果は別途確認してください。";
        assert!(matches!(
            Status::from_probe_result(Ok(connected.into())),
            Status::Info(message) if message == connected
        ));
    }

    #[test]
    fn secret_bearing_errors_never_become_display_text() {
        let secret = "FAKE_SECRET_123";
        let payloads = [
            format!("起動失敗: https://user:{secret}@example.invalid/"),
            format!("クライアントが失敗しました: Authorization: Bearer {secret}"),
            format!("設定のロックを取得できません: C:\\Users\\{secret}"),
            format!("{{\"api_key\":\"{secret}\"}}"),
            format!("バージョン: {secret}。 選択した OpenCode の版を確認してください。"),
        ];
        for payload in payloads {
            assert!(matches!(
                Status::from_probe_result(Ok(payload.clone())),
                Status::Recovery(Recovery::Unconfirmed)
            ));
            for recovery in [
                Recovery::from_config(&payload),
                Recovery::from_probe(&payload),
            ] {
                let (cause, action) = recovery.text();
                assert!(!cause.contains(secret));
                assert!(!action.contains(secret));
            }
            assert!(matches!(
                Status::from_probe_result(Err(payload)),
                Status::Recovery(_)
            ));
        }
    }

    fn collect_labels(shape: &egui::Shape, labels: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => labels.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_labels(shape, labels);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn rendered_recovery_cards_show_only_fixed_guidance() {
        let fixtures = [
            (
                Status::Recovery(Recovery::ServerExecutable),
                "MCP サーバーの実行可能ファイルを確認できません。",
                "絶対パス",
            ),
            (
                Status::Recovery(Recovery::from_config("JSON の構文が不正です。")),
                "設定の形式または入力が不正です。",
                "構文",
            ),
            (
                Status::from_probe_result(Err("起動失敗: FAKE_SECRET_123".into())),
                "接続確認を開始できませんでした。",
                "実行権限",
            ),
            (
                Status::from_probe_result(Err("Authorization: FAKE_SECRET_123".into())),
                "接続確認に失敗しました（原因未確定）。",
                "接続状態",
            ),
        ];
        for (status, cause, action) in fixtures {
            let ctx = egui::Context::default();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200., 800.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| status.show(ui));
                },
            );
            let mut labels = Vec::new();
            for clipped in &output.shapes {
                collect_labels(&clipped.shape, &mut labels);
            }
            assert!(labels.iter().any(|label| label == "原因・状態"));
            assert!(labels.iter().any(|label| label == "対処方法"));
            assert!(labels.iter().any(|label| label == cause));
            assert!(labels.iter().any(|label| label.contains(action)));
            assert!(!labels.iter().any(|label| label.contains("FAKE_SECRET_123")));
        }
    }

    #[test]
    fn editing_clears_old_recovery_without_claiming_connection() {
        let mut status = Status::Recovery(Recovery::ProbeFailed);
        status.clear_recovery();
        assert!(matches!(
            status,
            Status::Info(ref message) if message.contains("再実行")
        ));
        let mut status: Status = "変更なし。".into();
        status.clear_recovery();
        assert!(matches!(status, Status::Info(message) if message == "変更なし。"));
    }
}
