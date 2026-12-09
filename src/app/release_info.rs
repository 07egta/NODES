//! Read-only release information for the desktop Help menu.
use eframe::egui;

const OFFICIAL_RELEASES_URL: &str = "https://github.com/07egta/NODES/releases";
const RELEASE_LINK: &str = "公式リリースページを開く";
const MANUAL_ONLY: &str = "自動更新は行いません";
const VERSION_SCOPE: &str = "バージョン番号だけでは正式リリースかどうか判定できません";

fn installed_version_label() -> String {
    format!("ビルドバージョン: {}", env!("CARGO_PKG_VERSION"))
}

/// Show the version compiled into this executable, not a remotely fetched version.
/// The hyperlink only asks the native host to open the fixed official URL on click.
pub(super) fn show(ui: &mut egui::Ui) {
    ui.label(installed_version_label());
    ui.label(VERSION_SCOPE);
    ui.hyperlink_to(RELEASE_LINK, OFFICIAL_RELEASES_URL);
    ui.label(MANUAL_ONLY);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700., 500.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, show);
            },
        )
    }

    fn find_text(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, label))
    }

    fn opened_urls(output: &egui::FullOutput) -> Vec<&str> {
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
    fn current_build_version_and_manual_release_guidance_are_visible_offline() {
        let ctx = egui::Context::default();
        let output = frame(&ctx, vec![]);
        let expected = format!("ビルドバージョン: {}", env!("CARGO_PKG_VERSION"));
        assert!(find_text(&output, &expected).is_some());
        assert!(
            find_text(
                &output,
                "バージョン番号だけでは正式リリースかどうか判定できません"
            )
            .is_some()
        );
        assert!(find_text(&output, "公式リリースページを開く").is_some());
        assert!(find_text(&output, "自動更新は行いません").is_some());
        assert!(opened_urls(&output).is_empty());
    }

    #[test]
    fn only_explicit_activation_opens_the_official_release_list() {
        let ctx = egui::Context::default();
        let initial = frame(&ctx, vec![]);
        let pos = find_text(&initial, RELEASE_LINK).expect("release link must be visible");
        assert!(opened_urls(&initial).is_empty());

        let hovered = frame(&ctx, vec![egui::Event::PointerMoved(pos)]);
        assert!(opened_urls(&hovered).is_empty());
        let button = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let down = frame(&ctx, vec![button(true)]);
        assert!(opened_urls(&down).is_empty());
        let up = frame(&ctx, vec![button(false)]);
        assert_eq!(
            opened_urls(&up),
            vec!["https://github.com/07egta/NODES/releases"]
        );
        assert!(opened_urls(&frame(&ctx, vec![])).is_empty());
    }
}
