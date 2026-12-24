#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
//! Standalone native setup window; deliberately does not change NODES,
//! nodes-cli or the stdio server's startup/argument contract.
#[path = "nodes_ai_connect/config.rs"]
mod config;
#[path = "nodes_ai_connect/files.rs"]
mod files;
#[path = "nodes_ai_connect/probe.rs"]
mod probe;
#[path = "nodes_ai_connect/recovery.rs"]
mod recovery;

use config::{Action, Client, Launch};
use eframe::egui;
use recovery::{Recovery, Status};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn initial_server() -> String {
    let Some(exe) = std::env::current_exe().ok() else {
        return String::new();
    };
    let Some(parent) = exe.parent() else {
        return String::new();
    };
    for name in ["nodes-agent", "nodes-mcp"] {
        let path = parent.join(if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.to_owned()
        });
        if probe::can_run(&path) {
            return path.to_string_lossy().into_owned();
        }
    }
    String::new()
}

struct Setup {
    client: Client,
    project: String,
    global: bool,
    server: String,
    args: String,
    client_exe: String,
    detected: Vec<PathBuf>,
    plan: Option<files::Plan>,
    destination_snapshot: Option<(PathBuf, config::DestinationView)>,
    approved: bool,
    trust_probe: bool,
    checking: Option<Receiver<Result<String, String>>>,
    status: Status,
}

impl Default for Setup {
    fn default() -> Self {
        let mut setup = Self {
            client: Client::OpenCodeV2,
            project: std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            global: false,
            server: initial_server(),
            args: "--empty".into(),
            client_exe: String::new(),
            detected: Vec::new(),
            plan: None,
            destination_snapshot: None,
            approved: false,
            trust_probe: false,
            checking: None,
            status: "実クライアントとの互換性は未検証です。".into(),
        };
        setup.detect();
        setup
    }
}

impl Setup {
    fn detect(&mut self) {
        self.detected = probe::detect(self.client, home().as_deref());
        self.client_exe = self
            .detected
            .iter()
            .find(|p| probe::can_run(p))
            .and_then(|p| p.to_str())
            .unwrap_or_default()
            .to_owned();
        self.trust_probe = false;
    }

    fn invalidate(&mut self) {
        self.plan = None;
        self.destination_snapshot = None;
        self.approved = false;
        self.trust_probe = false;
        self.status.clear_recovery();
    }

    fn launch(&self) -> Launch {
        Launch {
            executable: self.server.clone(),
            // One argument per line: no shell splitting, quoting or trim.
            args: if self.args.is_empty() {
                Vec::new()
            } else {
                self.args.lines().map(str::to_owned).collect()
            },
        }
    }

    fn target(&self) -> Result<PathBuf, String> {
        let project = Path::new(&self.project);
        if !project.is_absolute() || !project.is_dir() {
            return Err("既存のプロジェクトフォルダーを絶対パスで指定してください。".into());
        }
        if self.client.supports_jsonc()
            && [
                "OPENCODE_CONFIG",
                "OPENCODE_CONFIG_DIR",
                "OPENCODE_CONFIG_CONTENT",
                "XDG_CONFIG_HOME",
            ]
            .iter()
            .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()))
        {
            return Err(
                "OpenCode の設定先を変更する環境変数が存在します。手動設定を利用してください。"
                    .into(),
            );
        }
        if self.client == Client::Codex
            && self.global
            && std::env::var_os("CODEX_HOME").is_some_and(|v| !v.is_empty())
        {
            return Err("CODEX_HOME が設定されています。手動設定を利用してください。".into());
        }
        config::config_path(self.client, project, home().as_deref(), self.global)
    }

    fn preview(&mut self, action: Action) {
        self.invalidate();
        let launch = self.launch();
        if action == Action::Register && !probe::can_run(Path::new(&launch.executable)) {
            self.status = Status::Recovery(Recovery::ServerExecutable);
            return;
        }
        match self
            .target()
            .and_then(|path| files::prepare(path, self.client, &launch, action))
        {
            Ok(plan) => {
                self.status = if plan.changed() {
                    "変更内容を確認し、必要なら適用してください。".into()
                } else {
                    "変更は必要ありません。".into()
                };
                self.plan = Some(plan);
            }
            Err(e) => self.status = Status::Recovery(Recovery::from_config(&e)),
        }
    }

    fn apply(&mut self) {
        if !self.approved {
            return;
        }
        self.approved = false;
        self.destination_snapshot = None;
        let Some(plan) = self.plan.take() else {
            return;
        };
        match self.target() {
            Ok(current) if current == plan.path() => {}
            Ok(_) => {
                self.status = Status::Recovery(Recovery::StaleConfig);
                return;
            }
            Err(e) => {
                self.status = Status::Recovery(Recovery::from_config(&e));
                return;
            }
        }
        self.status = match plan.apply() {
            Ok(result) if result.changed => match result.backup {
                Some(path) => format!(
                    "設定を変更しました。元の設定のバックアップ: {}\n接続はまだ未確認です。バックアップを共有・コミットしないでください。",
                    path.display()
                )
                .into(),
                None => "設定を新規作成しました。接続はまだ未確認です。".into(),
            },
            Ok(_) => "変更なし。".into(),
            Err(e) => Status::Recovery(Recovery::from_config(&e)),
        };
    }

    fn start_check(&mut self, ctx: &egui::Context) {
        if !self.trust_probe || self.checking.is_some() {
            return;
        }
        self.trust_probe = false;
        let client = self.client;
        let exe = PathBuf::from(&self.client_exe);
        let project = PathBuf::from(&self.project);
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("nodes-ai-client-check".into())
            .spawn(move || {
                let result = probe::check(client, &exe, &project);
                let _ = sender.send(result);
                ctx.request_repaint();
            }) {
            Ok(_) => {
                self.checking = Some(receiver);
                self.status = "クライアント確認中。最大約 50 秒。".into();
            }
            Err(_) => self.status = Status::Recovery(Recovery::ProbeStart),
        }
    }

    fn poll_check(&mut self, ctx: &egui::Context) {
        match self.checking.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => {
                self.checking = None;
                self.status = Status::from_probe_result(result);
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.checking = None;
                self.status = Status::Recovery(Recovery::ProbeDisconnected);
            }
            Some(Err(TryRecvError::Empty)) => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            None => {}
        }
    }

    fn form(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("1. クライアントと設定範囲");
        let previous = self.client;
        egui::ComboBox::from_id_salt("ai-client")
            .selected_text(self.client.label())
            .show_ui(ui, |ui| {
                for client in Client::ALL {
                    ui.selectable_value(&mut self.client, client, client.label());
                }
            });
        if self.client != previous {
            self.global = false;
            self.invalidate();
            self.detect();
        }
        if ui
            .add_enabled(
                self.client != Client::Claude,
                egui::Checkbox::new(
                    &mut self.global,
                    "グローバル設定に変更（既定はプロジェクト）",
                ),
            )
            .changed()
        {
            self.invalidate();
        }
        ui.label("プロジェクトフォルダー（絶対パス）");
        if ui.text_edit_singleline(&mut self.project).changed() {
            self.invalidate();
        }
        match self.target() {
            Ok(path) => {
                ui.monospace(path.display().to_string());
                if ui
                    .button("既存設定の接続先を確認（読み取りのみ）")
                    .clicked()
                {
                    let view = files::destination(&path, self.client);
                    self.destination_snapshot = Some((path.clone(), view));
                }
                ui.label("NODES3D MCP 接続先（選択した設定ファイルの確認結果）");
                if let Some((_, view)) = self
                    .destination_snapshot
                    .as_ref()
                    .filter(|(checked, _)| checked == &path)
                {
                    ui.label(view.label());
                    if view.disabled() {
                        ui.label("選択したファイルでは無効設定です。実際の接続状態は未確認です。");
                    }
                } else {
                    self.destination_snapshot = None;
                    ui.label("未確認：設定ファイルを読み取って確認してください。");
                }
            }
            Err(e) => {
                self.destination_snapshot = None;
                Recovery::from_config(&e).show(ui);
                ui.label("NODES3D MCP 接続先：不明（設定先を特定できません）");
            }
        }
        ui.label("表示は確認時点の設定で、実際に接続中の相手や有効な設定を保証しません。設定変更後は再確認してください。");
        ui.label(config::DESTINATION_DATA_NOTICE);
        ui.label("別の設定スコープ、親フォルダーの .opencode、管理者ポリシーが優先される場合があります。クライアントを閉じ、同名の nodes が別設定にないことを確認してください。");

        ui.separator();
        ui.heading("2. NODES3D MCP の起動設定");
        ui.label("MCP 実行ファイル（信頼できる絶対パス、引用符なし）");
        if ui.text_edit_singleline(&mut self.server).changed() {
            self.invalidate();
        }
        ui.label("引数（1 行につき 1 個。空白や日本語をそのまま扱います）");
        if ui.text_edit_multiline(&mut self.args).changed() {
            self.invalidate();
        }
        ui.label("サーバーは別途用意してください。--empty は既存試験サーバーの例です。API キーや秘密情報を入力しないでください。");
        match config::snippet(self.client, &self.launch()) {
            Ok(mut snippet) => {
                if ui.button("手動設定をコピー").clicked() {
                    ctx.copy_text(snippet.clone());
                    self.status = "設定断片をコピーしました。既存ファイル全体を置き換えず、該当箇所に統合してください。".into();
                }
                ui.add(
                    egui::TextEdit::multiline(&mut snippet)
                        .desired_rows(6)
                        .font(egui::TextStyle::Monospace)
                        .interactive(false),
                );
            }
            Err(e) => Recovery::from_config(&e).show(ui),
        }

        if let Ok(Some(command)) = config::powershell_add(self.client, &self.launch(), self.global)
            && ui
                .button("手動登録コマンドをコピー（PowerShell）")
                .clicked()
        {
            ctx.copy_text(command);
            self.status = "コマンドをコピーしました。既存の nodes 登録がないことを確認してから実行してください。".into();
        }

        ui.separator();
        ui.heading("3. 設定の登録・解除");
        ui.horizontal(|ui| {
            if ui.button("登録 / 再登録のプレビュー").clicked() {
                self.preview(Action::Register);
            }
            if ui.button("解除のプレビュー").clicked() {
                self.preview(Action::Remove);
            }
        });
        if self.client == Client::Codex {
            ui.label("Codex は既存 TOML を再整形せず末尾に追記します。変更・移動した登録や同名衝突は手動で確認してください。");
        }
        if let Some(plan) = &self.plan {
            ui.label(format!("対象: {}", plan.path().display()));
            ui.monospace(plan.summary());
            ui.checkbox(
                &mut self.approved,
                "差分と保存先を確認しました。バックアップを作成し、設定を変更してよい。",
            );
            let enabled = self.approved && plan.changed();
            if ui
                .add_enabled(enabled, egui::Button::new("確認した変更を適用"))
                .clicked()
            {
                self.apply();
            }
        }

        ui.separator();
        ui.heading("4. クライアントで確認");
        if ui.button("実行ファイルを再検出").clicked() {
            self.detect();
            self.status.clear_recovery();
        }
        for path in &self.detected {
            if let Some(text) = path.to_str()
                && ui.selectable_label(self.client_exe == text, text).clicked()
            {
                self.client_exe = text.into();
                self.trust_probe = false;
                self.status.clear_recovery();
            }
        }
        if ui.text_edit_singleline(&mut self.client_exe).changed() {
            self.trust_probe = false;
            self.status.clear_recovery();
        }
        let runnable = probe::can_run(Path::new(&self.client_exe));
        if self.client == Client::Cursor {
            Recovery::ManualClient.show(ui);
        } else if !runnable {
            Recovery::ClientExecutable.show(ui);
        }
        ui.checkbox(
            &mut self.trust_probe,
            "実行ファイルと既存 MCP 設定を信頼し、クライアント起動を許可する（他 MCP も起動する可能性があります）。",
        );
        if ui
            .add_enabled(
                runnable && self.trust_probe && self.client != Client::Cursor,
                egui::Button::new("接続確認コマンドを実行"),
            )
            .clicked()
        {
            self.start_check(ctx);
        }
        let instructions = match self.client {
            Client::OpenCodeV2 | Client::OpenCodeV1 => "opencode mcp list / opencode 内の /mcps",
            Client::Claude => {
                "claude mcp get nodes / claude 内の /mcp（workspace trust と project approval が必要な場合あり）"
            }
            Client::Codex => "codex mcp list / Codex 内の /mcp（一覧の成功だけでは実接続未確認）",
            Client::Cursor => "Cursor / Grok Build の MCP 設定画面・利用可能ツール・MCP Logs",
        };
        ui.label(instructions);
        ui.label("読み取りツールと、許可した場合のみ隔離テスト用グラフの編集をクライアント側で確認してください。");
    }
}

impl eframe::App for Setup {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_check(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("NODES3D 外部 AI 接続（試験版）");
            ui.label("新規登録はローカル stdio MCP・既定はプロジェクト単位。既存設定は下で確認できます。MCP サーバーや CAD 本体は変更しません。");
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_enabled_ui(self.checking.is_none(), |ui| {
                    self.form(ui, ctx);
                });
                ui.separator();
                if self.checking.is_some() {
                    ui.spinner();
                }
                self.status.show(ui);
            });
        });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([780.0, 820.0]),
        ..Default::default()
    };
    eframe::run_native(
        "NODES3D AI 接続",
        options,
        Box::new(|cc| {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "nodes-jp".into(),
                egui::FontData::from_static(include_bytes!("../../assets/MorphletJP.ttf")).into(),
            );
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .push("nodes-jp".into());
            }
            cc.egui_ctx.set_fonts(fonts);
            Ok(Box::new(Setup::default()))
        }),
    )
}

#[cfg(test)]
mod recovery_integration_tests {
    use super::*;

    #[test]
    fn missing_server_is_reported_before_config_changes() {
        let mut setup = Setup {
            server: String::new(),
            ..Setup::default()
        };
        setup.preview(Action::Register);
        assert!(matches!(
            setup.status,
            Status::Recovery(Recovery::ServerExecutable)
        ));
        assert!(setup.plan.is_none());
        assert!(!setup.approved);
    }

    #[test]
    fn failed_or_disconnected_probe_replaces_the_pending_state() {
        let mut setup = Setup::default();
        let (sender, receiver) = mpsc::channel();
        sender
            .send(Err("起動失敗: FAKE_SECRET_123".into()))
            .unwrap();
        setup.checking = Some(receiver);
        setup.poll_check(&egui::Context::default());
        assert!(matches!(
            setup.status,
            Status::Recovery(Recovery::ProbeStart)
        ));
        assert!(setup.checking.is_none());

        let (sender, receiver) = mpsc::channel();
        drop(sender);
        setup.checking = Some(receiver);
        setup.poll_check(&egui::Context::default());
        assert!(matches!(
            setup.status,
            Status::Recovery(Recovery::ProbeDisconnected)
        ));
        assert!(setup.checking.is_none());
    }
}
