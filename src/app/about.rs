//! Application information for the running desktop binary, not diagnostics.
use eframe::egui;

const REPOSITORY: &str = "https://github.com/07egta/NODES";
const MIT_LICENSE: &str = "https://github.com/07egta/NODES/blob/main/LICENSE-MIT";
const APACHE_LICENSE: &str = "https://github.com/07egta/NODES/blob/main/LICENSE-APACHE";
const UNKNOWN_COMMIT: &str = "未記録（CI以外のビルドなど）";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Examples,
    Dictionary,
    GettingStarted,
}

struct AboutInfo {
    version: &'static str,
    license: &'static str,
    commit: Option<&'static str>,
    os: &'static str,
    arch: &'static str,
    debug_assertions: bool,
}

impl AboutInfo {
    fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            license: env!("CARGO_PKG_LICENSE"),
            // CI supplies the checked-out SHA (for pull_request, the merge ref).
            // Embed it in the binary; never inspect the user's repository or
            // trust an adjacent, potentially unrelated BUILD-INFO.txt at runtime.
            commit: ci_commit(
                option_env!("GITHUB_ACTIONS") == Some("true"),
                option_env!("GITHUB_SHA"),
            ),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            debug_assertions: cfg!(debug_assertions),
        }
    }
}

fn ci_commit(is_actions: bool, value: Option<&str>) -> Option<&str> {
    value.filter(|sha| {
        is_actions && sha.len() == 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

pub(super) fn show(ctx: &egui::Context, open: &mut bool) -> Option<Action> {
    show_with_info(ctx, open, &AboutInfo::current())
}

fn show_with_info(ctx: &egui::Context, open: &mut bool, info: &AboutInfo) -> Option<Action> {
    if !*open {
        return None;
    }
    let mut action = None;
    let mut close = false;
    let available = ctx.content_rect().size();
    egui::Window::new("NODES について")
        .id(egui::Id::new("nodes_about"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(500.0)
        // The guidance body is taller than a window's default size, and an
        // auto-sized window cannot grow around a scroll area. Give it room to
        // show the whole body; smaller screens fall back to the scroll area.
        .default_height(620.0)
        .max_width((available.x - 48.0).clamp(240.0, 500.0))
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("nodes_about_body")
                .max_height((available.y - 100.0).max(100.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) =
                            ui.allocate_exact_size(egui::vec2(52., 52.), egui::Sense::hover());
                        crate::svg_icon::paint_logo(
                            ui.painter(),
                            r,
                            "nodes-app-icon",
                            egui::Color32::WHITE,
                        );
                        ui.heading("NODES");
                    });
                    ui.label("独立型ノード式3Dデザインスタジオ");
                    ui.label(format!("バージョン: {}", info.version));
                    ui.separator();
                    ui.strong("ビルド識別情報");
                    ui.label(format!("実行対象: {} / {}", info.os, info.arch));
                    ui.label(if info.debug_assertions {
                        "デバッグアサーション: 有効"
                    } else {
                        "デバッグアサーション: 無効"
                    });
                    ui.label("CIソースコミット（ビルド時に記録）");
                    ui.monospace(info.commit.unwrap_or(UNKNOWN_COMMIT));
                    ui.label("コミット情報がない場合は、正確なソース識別子を表示できません。");

                    ui.separator();
                    ui.strong("公式 GitHub");
                    ui.hyperlink_to(REPOSITORY, REPOSITORY);
                    ui.label(format!("ライセンス: {}", info.license));
                    ui.horizontal_wrapped(|ui| {
                        ui.hyperlink_to("MIT ライセンス", MIT_LICENSE);
                        ui.hyperlink_to("Apache-2.0 ライセンス", APACHE_LICENSE);
                    });

                    ui.separator();
                    ui.strong("利用できる主な操作");
                    ui.label("ノードの追加・接続、数値編集、3Dプレビュー、作品の保存（.morph）。");
                    ui.label("ファイル → 書き出し（STL・OBJ・3MF）");
                    ui.label("3MFは試験的な対応です。");
                    ui.label("精密曲線・NURBS曲面の作成と評価は一部対応です。");
                    ui.label("全形状・全CAD形式・Grasshopper完全互換を保証しません。");
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("作品例を開く").clicked() {
                            action = Some(Action::Examples);
                        }
                        if ui.button("ノード辞典").clicked() {
                            action = Some(Action::Dictionary);
                        }
                        if ui.button("はじめての使い方").clicked() {
                            action = Some(Action::GettingStarted);
                        }
                    });
                    ui.add_space(8.0);
                    if ui.button("閉じる").clicked() {
                        close = true;
                    }
                });
        });
    if close || action.is_some() {
        *open = false;
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    fn fixture_info(commit: Option<&'static str>) -> AboutInfo {
        AboutInfo {
            version: "9.8.7-fixture",
            license: "MIT OR Apache-2.0",
            commit,
            os: "windows",
            arch: "x86_64",
            debug_assertions: false,
        }
    }

    fn frame(
        ctx: &egui::Context,
        open: &mut bool,
        info: &AboutInfo,
        events: Vec<Event>,
    ) -> (FullOutput, Option<Action>) {
        let mut action = None;
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 1100.))),
                events,
                ..Default::default()
            },
            |ctx| {
                action = show_with_info(ctx, open, info);
            },
        );
        (output, action)
    }

    fn ready(ctx: &egui::Context, open: &mut bool, info: &AboutInfo) -> FullOutput {
        for _ in 0..5 {
            frame(ctx, open, info, vec![]);
        }
        frame(ctx, open, info, vec![]).0
    }

    fn text_pos(output: &FullOutput, label: &str) -> Option<Pos2> {
        fn visit(shape: &Shape, label: &str) -> Option<Pos2> {
            match shape {
                Shape::Text(text) if text.galley.text() == label => {
                    Some(text.visual_bounding_rect().center())
                }
                Shape::Vec(shapes) => shapes.iter().find_map(|shape| visit(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| visit(&shape.shape, label))
    }

    #[test]
    fn about_package_values_come_from_the_running_build() {
        let info = AboutInfo::current();
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(info.license, env!("CARGO_PKG_LICENSE"));
        assert_eq!(info.os, std::env::consts::OS);
        assert_eq!(info.arch, std::env::consts::ARCH);
        assert_eq!(info.debug_assertions, cfg!(debug_assertions));
        assert_eq!(ci_commit(true, Some(SHA)), Some(SHA));
        assert_eq!(ci_commit(false, Some(SHA)), None);
        assert_eq!(ci_commit(true, None), None);
        assert_eq!(ci_commit(true, Some("")), None);
        assert_eq!(ci_commit(true, Some("01234567")), None);
        assert_eq!(
            ci_commit(true, Some("0123456789abcdef0123456789abcdef0123456z")),
            None
        );
    }

    #[test]
    fn about_display_fixture_shows_metadata_links_and_honest_guidance() {
        for commit in [Some(SHA), None] {
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Melt);
            let mut open = true;
            let output = ready(&ctx, &mut open, &fixture_info(commit));
            for label in [
                "NODES について",
                "バージョン: 9.8.7-fixture",
                "実行対象: windows / x86_64",
                "デバッグアサーション: 無効",
                "CIソースコミット（ビルド時に記録）",
                commit.unwrap_or(UNKNOWN_COMMIT),
                REPOSITORY,
                "ライセンス: MIT OR Apache-2.0",
                "MIT ライセンス",
                "Apache-2.0 ライセンス",
                "利用できる主な操作",
                "ファイル → 書き出し（STL・OBJ・3MF）",
                "3MFは試験的な対応です。",
                "精密曲線・NURBS曲面の作成と評価は一部対応です。",
                "全形状・全CAD形式・Grasshopper完全互換を保証しません。",
                "作品例を開く",
                "ノード辞典",
                "はじめての使い方",
                "閉じる",
            ] {
                assert!(text_pos(&output, label).is_some(), "missing label: {label}");
            }
            let absent = if commit.is_some() {
                UNKNOWN_COMMIT
            } else {
                SHA
            };
            assert!(text_pos(&output, absent).is_none());
        }
    }

    fn opened_urls(output: &FullOutput) -> Vec<&str> {
        output
            .platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::OpenUrl(url) => Some(url.url.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn about_official_links_open_only_on_explicit_click() {
        for (label, expected) in [
            (REPOSITORY, REPOSITORY),
            ("MIT ライセンス", MIT_LICENSE),
            ("Apache-2.0 ライセンス", APACHE_LICENSE),
        ] {
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Melt);
            let mut open = true;
            let info = fixture_info(Some(SHA));
            let initial = ready(&ctx, &mut open, &info);
            assert!(opened_urls(&initial).is_empty());
            let pos = text_pos(&initial, label).expect("painted official link");
            let hover = frame(&ctx, &mut open, &info, vec![Event::PointerMoved(pos)]);
            assert!(opened_urls(&hover.0).is_empty());
            let click = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let down = frame(&ctx, &mut open, &info, vec![click(true)]);
            assert!(opened_urls(&down.0).is_empty());
            let up = frame(&ctx, &mut open, &info, vec![click(false)]);
            assert_eq!(opened_urls(&up.0), vec![expected]);
            assert!(open);
            assert_eq!(up.1, None);
            let idle = frame(&ctx, &mut open, &info, vec![]);
            assert!(opened_urls(&idle.0).is_empty());
        }
    }

    #[test]
    fn about_navigation_buttons_route_and_close_without_editing() {
        for (label, expected) in [
            ("作品例を開く", Some(Action::Examples)),
            ("ノード辞典", Some(Action::Dictionary)),
            ("はじめての使い方", Some(Action::GettingStarted)),
            ("閉じる", None),
        ] {
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Melt);
            let mut open = true;
            let info = fixture_info(None);
            let output = ready(&ctx, &mut open, &info);
            let pos = text_pos(&output, label).expect("painted button");
            frame(&ctx, &mut open, &info, vec![Event::PointerMoved(pos)]);
            let click = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let down = frame(&ctx, &mut open, &info, vec![click(true)]);
            assert_eq!(down.1, None);
            let up = frame(&ctx, &mut open, &info, vec![click(false)]);
            assert_eq!(up.1, expected);
            assert!(!open);
            assert_eq!(frame(&ctx, &mut open, &info, vec![]).1, None);
        }
    }
}
