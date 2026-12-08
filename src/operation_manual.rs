//! Offline, built-in operation manual. Independent from per-node help and AI catalog.
//! The contents are compiled into NODES.exe and require no browser or network.

use eframe::egui::{self, RichText};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Startup,
    Project,
    Cad,
    Graph,
    Save,
    Export,
    Limits,
}

const SECTIONS: [(Section, &str, &str); 7] = [
    (Section::Startup, "起動", "startup"),
    (Section::Project, "作品作成", "project"),
    (Section::Cad, "通常CAD", "cad"),
    (Section::Graph, "ノード編集", "graph"),
    (Section::Save, "保存", "save"),
    (Section::Export, "出力", "export"),
    (Section::Limits, "未対応・制限", "limits"),
];

#[cfg(test)]
const MANUAL: &str = include_str!("../docs/OFFLINE_MANUAL_JA.md");

fn content(section: Section) -> &'static str {
    match section {
        Section::Startup => include_str!("../docs/offline_help/startup.txt"),
        Section::Project => include_str!("../docs/offline_help/project.txt"),
        Section::Cad => include_str!("../docs/offline_help/cad.txt"),
        Section::Graph => include_str!("../docs/offline_help/graph.txt"),
        Section::Save => include_str!("../docs/offline_help/save.txt"),
        Section::Export => include_str!("../docs/offline_help/export.txt"),
        Section::Limits => include_str!("../docs/offline_help/limits.txt"),
    }
}

fn show_section(ui: &mut egui::Ui, section: Section) {
    let label = SECTIONS
        .iter()
        .find(|(s, _, _)| *s == section)
        .expect("section belongs to SECTIONS")
        .1;
    ui.heading(label);
    ui.add_space(7.0);
    // Plain UTF-8 keeps the native UI readable without an HTML engine.
    for paragraph in content(section).split("\n\n") {
        if paragraph.trim().is_empty() {
            continue;
        }
        ui.label(paragraph.trim());
        ui.add_space(9.0);
    }
}

/// Render a local help window without altering the graph, workspaces or disk.
pub fn show(ctx: &egui::Context, open: &mut bool) {
    if !*open {
        return;
    }
    let available = ctx.content_rect().size();
    egui::Window::new("NODES 操作マニュアル（オフライン）")
        .open(open)
        .resizable(true)
        .default_size([740.0, 590.0])
        .max_width((available.x - 24.0).max(320.0))
        .show(ctx, |ui| {
            ui.label(RichText::new("インターネット不要・アプリ内蔵の日本語操作説明").small());
            ui.label("開発版の対応範囲です。ノード別の入力は「ノード辞典」を参照してください。");
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("offline_manual_scroll")
                .show(ui, |ui| {
                    for (section, label, _) in SECTIONS {
                        ui.collapsing(label, |ui| show_section(ui, section));
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sections_have_japanese_bodies_and_no_external_dependency() {
        assert_eq!(SECTIONS.len(), 7);
        for (section, label, key) in SECTIONS {
            let body = content(section);
            assert!(body.chars().count() > 90, "{key} is missing content");
            assert!(body
                .chars()
                .any(|c| ('\u{3040}'..='\u{9fff}').contains(&c)));
            assert!(MANUAL.contains(label), "source manual missing {key}");
            assert!(
                !body.contains("https://") && !body.contains("http://"),
                "offline body must not require network"
            );
        }
    }

    #[test]
    fn unsupported_capabilities_are_not_advertised_as_available() {
        for term in ["GH バイナリ", "IGES", "glTF", "3MF 読み込み", "実機造形"] {
            assert!(
                content(Section::Limits).contains(term),
                "missing limitation: {term}"
            );
        }
    }

    #[test]
    fn native_manual_window_is_independent_and_can_be_closed() {
        let ctx = egui::Context::default();
        let mut open = false;
        let _ = ctx.run(egui::RawInput::default(), |ctx| show(ctx, &mut open));
        assert!(!open);
        open = true;
        let _ = ctx.run(egui::RawInput::default(), |ctx| show(ctx, &mut open));
        assert!(open);
    }
}
