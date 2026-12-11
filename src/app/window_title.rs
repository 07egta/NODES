//! Native root-window title; presentation only, not a second dirty tracker.

use super::NodesApp;
use eframe::egui;
use std::path::Path;

fn title(name: &str, path: Option<&Path>, dirty: bool) -> String {
    // Native window titles are single-line. Do not alter the saved name.
    let name = name.replace(char::is_control, " ");
    let mut title = if name.trim().is_empty() {
        "無題".to_owned()
    } else {
        name
    };
    if let Some(filename) = path.and_then(Path::file_name) {
        title.push_str(" [");
        title.push_str(&filename.to_string_lossy().replace(char::is_control, " "));
        title.push(']');
    }
    if dirty {
        title.push_str(" *");
    }
    title.push_str(" — NODES");
    title
}

pub(super) fn sync(app: &mut NodesApp, ctx: &egui::Context) {
    let next = title(&app.project.name, app.file_path.as_deref(), app.dirty);
    if app.last_window_title != next {
        app.last_window_title.clone_from(&next);
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Title(next));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::PendingAction;
    use nodes::model::Graph;
    use nodes::persistence::{self, Project};
    use std::path::PathBuf;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn frame(
        app: &mut NodesApp,
        ctx: &egui::Context,
        frame: &mut eframe::Frame,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1800., 900.),
                )),
                events,
                ..Default::default()
            },
            |ctx| eframe::App::update(app, ctx, frame),
        )
    }

    fn titles(output: &egui::FullOutput) -> Vec<&str> {
        output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .into_iter()
            .flat_map(|viewport| &viewport.commands)
            .filter_map(|command| match command {
                egui::ViewportCommand::Title(value) => Some(value.as_str()),
                _ => None,
            })
            .collect()
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers,
            pressed,
            repeat: false,
        }
    }

    #[test]
    fn names_paths_and_dirty_marker_are_display_only() {
        assert_eq!(title("新しい作品", None, false), "新しい作品 — NODES");
        assert_eq!(title("新しい作品", None, true), "新しい作品 * — NODES");
        let path = Path::new("private").join("日本語.morph");
        assert_eq!(
            title("設計 A", Some(&path), true),
            "設計 A [日本語.morph] * — NODES"
        );
        assert_eq!(title(" \t", None, false), "無題 — NODES");
        assert_eq!(title("A\nB\0C", None, false), "A B C — NODES");
    }

    #[test]
    fn root_title_tracks_document_transitions_and_existing_dirty_state() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let scratch = Scratch(
            std::env::temp_dir().join(format!("nodes-window-title-{}-{nonce}", std::process::id())),
        );
        std::fs::create_dir(&scratch.0).unwrap();
        let original = scratch.0.join("original.morph");
        persistence::save(&original, &Project::new("保存前", Graph::default())).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(original), Some(scratch.0.join("unused.png")));
        let mut native_frame = eframe::Frame::_new_kittest();

        let output = frame(&mut app, &ctx, &mut native_frame, vec![]);
        assert_eq!(titles(&output), ["保存前 [original.morph] — NODES"]);
        let output = frame(&mut app, &ctx, &mut native_frame, vec![]);
        assert!(titles(&output).is_empty(), "idle frame must not resend");

        // Use the real frame's existing edit tracker, not a synthetic dirty flag.
        app.last_autosave = Instant::now();
        app.project.name = "編集後".into();
        let output = frame(&mut app, &ctx, &mut native_frame, vec![]);
        assert!(app.dirty);
        assert!(app.history.can_undo());
        assert_eq!(titles(&output), ["編集後 [original.morph] * — NODES"]);

        // Undo restores the name. The marker follows the existing dirty
        // authority even on versions where Undo-to-savepoint stays dirty.
        let output = frame(
            &mut app,
            &ctx,
            &mut native_frame,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND, true)],
        );
        assert_eq!(app.project.name, "保存前");
        let expected = if app.dirty {
            "保存前 [original.morph] * — NODES"
        } else {
            "保存前 [original.morph] — NODES"
        };
        assert_eq!(titles(&output), [expected]);
        frame(
            &mut app,
            &ctx,
            &mut native_frame,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND, false)],
        );

        let output = frame(
            &mut app,
            &ctx,
            &mut native_frame,
            vec![key(egui::Key::Y, egui::Modifiers::COMMAND, true)],
        );
        assert_eq!(app.project.name, "編集後");
        assert!(app.dirty);
        assert_eq!(titles(&output), ["編集後 [original.morph] * — NODES"]);

        // The actual Save As picker uses the current directory and name.
        assert!(!app.save(true));
        let output = frame(
            &mut app,
            &ctx,
            &mut native_frame,
            vec![key(egui::Key::Y, egui::Modifiers::COMMAND, false)],
        );
        assert!(
            titles(&output).is_empty(),
            "opening the picker is not a save"
        );
        let output = frame(
            &mut app,
            &ctx,
            &mut native_frame,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE, true)],
        );
        let saved = scratch.0.join("編集後.morph");
        assert_eq!(app.file_path.as_ref(), Some(&saved));
        assert_eq!(persistence::load(&saved).unwrap().name, "編集後");
        assert!(!app.dirty);
        assert_eq!(titles(&output), ["編集後 [編集後.morph] — NODES"]);

        // Exercise the existing New action and the same presentation adapter.
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            app.request(PendingAction::New, ctx);
            sync(&mut app, ctx);
        });
        assert!(app.file_path.is_none());
        assert!(!app.dirty);
        assert_eq!(titles(&output), ["新しい作品 — NODES"]);
    }
}
