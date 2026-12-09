//! Save As contract through the actual desktop app and file-picker modal.
use super::*;
use std::fs;

const TITLE: &str = "Design title";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-save-as-ui-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn label_position(shape: &egui::Shape, label: &str, toolbar: bool) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(text) if text.galley.text().trim() == label => {
            let pos = text.pos + text.galley.size() * 0.5;
            ((pos.y < 55.) == toolbar).then_some(pos)
        }
        egui::Shape::Vec(shapes) => shapes
            .iter()
            .find_map(|shape| label_position(shape, label, toolbar)),
        _ => None,
    }
}

fn find_label(output: &egui::FullOutput, label: &str, toolbar: bool) -> Option<egui::Pos2> {
    output
        .shapes
        .iter()
        .find_map(|shape| label_position(&shape.shape, label, toolbar))
}

struct Fixture {
    app: NodesApp,
    ctx: egui::Context,
    frame: eframe::Frame,
    time: f64,
}

impl Fixture {
    fn new(source: &Path, root: &Path) -> Self {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        // Screenshot mode avoids user settings and startup prompts.
        let app = NodesApp::new(&cc, Some(source.to_owned()), Some(root.join("unused.png")));
        Self {
            app,
            ctx,
            frame: eframe::Frame::_new_kittest(),
            time: 0.,
        }
    }

    fn render(
        &mut self,
        modifiers: egui::Modifiers,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        self.time += 0.2;
        // This fixture is not an autosave test. Keep real recovery storage out
        // of the scenario even when a slow CI runner takes more than 20 s.
        self.app.last_autosave = Instant::now();
        self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(2200., 900.),
                )),
                time: Some(self.time),
                modifiers,
                events,
                ..Default::default()
            },
            |ctx| eframe::App::update(&mut self.app, ctx, &mut self.frame),
        )
    }

    fn idle(&mut self) -> egui::FullOutput {
        self.render(egui::Modifiers::NONE, vec![])
    }

    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            self.render(
                modifiers,
                vec![egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    modifiers,
                    pressed,
                    repeat: false,
                }],
            );
        }
    }

    fn click_picker_label(&mut self, label: &str) {
        // Give the modal one additional layout pass before reading its label.
        self.idle();
        let pos = find_label(&self.idle(), label, false)
            .unwrap_or_else(|| panic!("missing picker label: {label}"));
        self.render(egui::Modifiers::NONE, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.render(
                egui::Modifiers::NONE,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                    pressed,
                }],
            );
        }
    }

    fn open_save_as(&mut self) {
        self.key(
            egui::Key::S,
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        );
        assert!(matches!(
            self.app.file_picker.as_ref(),
            Some(picker) if picker.task == FileTask::Save
        ));
        self.idle();
    }

    fn select_existing_and_prompt(&mut self) {
        self.click_picker_label("existing.morph");
        self.click_picker_label("保存");
        assert!(self.app.file_picker.is_some());
        assert!(find_label(&self.idle(), "上書きする", false).is_some());
    }

    fn assert_document(&mut self, path: &Path, dirty: bool) {
        let output = self.idle();
        assert_eq!(self.app.file_path.as_deref(), Some(path));
        assert_eq!(self.app.project.name, TITLE);
        assert_eq!(self.app.dirty, dirty);
        assert!(find_label(&output, TITLE, true).is_some());
        assert_eq!(find_label(&output, "未保存", true).is_some(), dirty);
    }

    fn assert_written(&self, path: &Path) {
        let loaded = persistence::load(path).unwrap();
        assert!(!document_changed(&self.app.project, &loaded));
    }

    fn edit(&mut self, kind: NodeKind) {
        self.app.project.graph.add(kind, [90., 120.]).unwrap();
        // Let the actual edit tracker detect the change before Save As.
        self.idle();
        assert!(self.app.dirty);
    }
}

#[test]
fn save_as_modal_back_cancel_new_and_explicit_overwrite_keep_document_consistent() {
    let root = Scratch::new();
    let source = root.0.join("source.morph");
    let existing = root.0.join("existing.morph");
    let fresh = root.0.join(format!("{TITLE}.morph"));
    persistence::save(&source, &Project::new(TITLE, Graph::default())).unwrap();
    persistence::save(&existing, &Project::new("Old destination", Graph::default())).unwrap();
    let source_bytes = fs::read(&source).unwrap();
    let existing_bytes = fs::read(&existing).unwrap();
    let mut fixture = Fixture::new(&source, &root.0);
    fixture.assert_document(&source, false);
    fixture.edit(NodeKind::Number);
    let edited = fixture.app.project.clone();

    fixture.open_save_as();
    fixture.select_existing_and_prompt();
    assert_eq!(fs::read(&existing).unwrap(), existing_bytes);
    fixture.assert_document(&source, true);

    // Return to the name entry without writing or switching the active file.
    fixture.click_picker_label("名前を変える・戻る");
    assert!(fixture.app.file_picker.is_some());
    assert!(find_label(&fixture.idle(), "上書きする", false).is_none());
    fixture.assert_document(&source, true);
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&existing).unwrap(), existing_bytes);

    // Request overwrite again, then close the confirmation itself.
    fixture.click_picker_label("保存");
    assert!(find_label(&fixture.idle(), "上書きする", false).is_some());
    fixture.click_picker_label("閉じる");
    assert!(fixture.app.file_picker.is_none());
    fixture.assert_document(&source, true);
    assert!(!document_changed(&fixture.app.project, &edited));
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&existing).unwrap(), existing_bytes);
    assert!(!fresh.exists());

    // The default proposed name is the document title, not the old path.
    fixture.open_save_as();
    fixture.click_picker_label("保存");
    assert!(fixture.app.file_picker.is_none());
    fixture.assert_document(&fresh, false);
    fixture.assert_written(&fresh);
    let fresh_bytes = fs::read(&fresh).unwrap();
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&existing).unwrap(), existing_bytes);

    // Actually click the approval button; unlike a direct save_to call,
    // this exercises confirmation -> PickerEvent -> app -> persistence.
    fixture.edit(NodeKind::Add);
    fixture.open_save_as();
    fixture.select_existing_and_prompt();
    assert_eq!(fs::read(&existing).unwrap(), existing_bytes);
    fixture.click_picker_label("上書きする");
    assert!(fixture.app.file_picker.is_none());
    fixture.assert_document(&existing, false);
    fixture.assert_written(&existing);
    assert_ne!(fs::read(&existing).unwrap(), existing_bytes);
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&fresh).unwrap(), fresh_bytes);

    // A later ordinary Save follows the newly active path. The displayed
    // editable project title is independent of the filesystem basename.
    fixture.edit(NodeKind::Number);
    let approved_bytes = fs::read(&existing).unwrap();
    fixture.key(egui::Key::S, egui::Modifiers::COMMAND);
    fixture.assert_document(&existing, false);
    fixture.assert_written(&existing);
    assert_ne!(fs::read(&existing).unwrap(), approved_bytes);
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&fresh).unwrap(), fresh_bytes);
}
