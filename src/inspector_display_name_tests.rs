use super::*;

struct Editor {
    ctx: egui::Context,
    project: Project,
    id: NodeId,
    other: NodeId,
    revision: u64,
    visible: bool,
}

impl Editor {
    fn new() -> Self {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let other = graph.add(NodeKind::Add, [300., 0.]).unwrap();
        graph.node_mut(id).unwrap().name = "元の名前".into();
        graph.node_mut(other).unwrap().name = "共通名".into();
        let input = NodeKind::Add.spec().inputs[0].key;
        graph.connect(id, other, input).unwrap();
        Self {
            ctx: egui::Context::default(),
            project: Project::new("表示名の操作", graph),
            id,
            other,
            revision: 0,
            visible: true,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700., 400.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if self.visible {
                        let node = self.project.graph.node_mut(self.id).unwrap();
                        transactional_inspector_node_name(
                            ui,
                            self.id,
                            self.revision,
                            &mut node.name,
                        );
                    }
                });
            },
        )
    }

    fn click(&mut self, label: &str) {
        let output = self.frame(vec![]);
        let point = find_text(&output, label).expect("visible control");
        self.frame(vec![egui::Event::PointerMoved(point)]);
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    }

    fn replace_with(&mut self, text: String) {
        let mut events = vec![key(egui::Key::A, egui::Modifiers::COMMAND)];
        if text.is_empty() {
            events.push(key(egui::Key::Backspace, egui::Modifiers::NONE));
        } else {
            events.push(egui::Event::Paste(text));
        }
        self.frame(events);
    }

    fn begin(&mut self, current: &str) {
        self.click("名前を編集");
        self.click(current);
        assert!(self.ctx.wants_keyboard_input());
    }

    fn assert_project(&self, expected: &Project) {
        assert_eq!(&self.project, expected);
        self.project.validate().unwrap();
        let bytes = persistence::encode_normal_copy(&self.project).unwrap();
        assert_eq!(persistence::decode_project(&bytes).unwrap(), *expected);
    }
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }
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

#[test]
fn confirmed_japanese_duplicate_and_empty_names_preserve_connected_graph() {
    let mut editor = Editor::new();
    let original = editor.project.clone();
    editor.begin("元の名前");
    editor.replace_with("共通名".into());
    editor.assert_project(&original);
    editor.click("名前を確定");

    let mut expected = original.clone();
    expected.graph.node_mut(editor.id).unwrap().name = "共通名".into();
    editor.assert_project(&expected);
    assert!(same_calculation(&original.graph, &editor.project.graph));
    assert_eq!(
        editor.project.graph.node(editor.other).unwrap().name,
        "共通名"
    );

    editor.begin("共通名");
    editor.replace_with(String::new());
    editor.assert_project(&expected);
    editor.click("名前を確定");
    expected.graph.node_mut(editor.id).unwrap().name.clear();
    editor.assert_project(&expected);
    assert!(same_calculation(&original.graph, &editor.project.graph));
    assert!(find_text(&editor.frame(vec![]), "（空の名前）").is_some());
}

#[test]
fn cancel_discards_all_intermediate_text_and_keeps_the_wire() {
    let mut editor = Editor::new();
    let original = editor.project.clone();
    editor.begin("元の名前");
    editor.replace_with("編集中".into());
    editor.replace_with("取り消す".into());
    editor.assert_project(&original);
    editor.click("名前の変更をキャンセル");
    editor.assert_project(&original);
    editor.begin("元の名前");
    editor.replace_with("確定する".into());
    editor.click("名前を確定");
    let mut expected = original;
    expected.graph.node_mut(editor.id).unwrap().name = "確定する".into();
    editor.assert_project(&expected);
}

#[test]
fn oversized_input_is_not_published_and_exact_byte_boundary_can_be_confirmed() {
    let mut editor = Editor::new();
    let original = editor.project.clone();
    editor.begin("元の名前");
    editor.replace_with("形".repeat(171));
    assert!(find_text(
        &editor.frame(vec![]),
        "名前は512バイト以内です。変更前の名前を保持しました。",
    )
    .is_some());
    editor.assert_project(&original);
    editor.replace_with("x".repeat(4096));
    editor.assert_project(&original);
    let boundary = format!("{}ab", "形".repeat(170));
    editor.replace_with(boundary.clone());
    editor.assert_project(&original);
    editor.click("名前を確定");
    let mut expected = original;
    expected.graph.node_mut(editor.id).unwrap().name = boundary;
    editor.assert_project(&expected);
}

#[test]
fn selection_hidden_inspector_and_revision_changes_invalidate_pending_name() {
    let mut editor = Editor::new();
    let original = editor.project.clone();
    let first = editor.id;

    editor.begin("元の名前");
    editor.replace_with("別ノードには渡さない".into());
    editor.id = editor.other;
    assert!(find_text(&editor.frame(vec![]), "名前を編集").is_some());
    editor.id = first;
    assert!(find_text(&editor.frame(vec![]), "名前を編集").is_some());
    editor.assert_project(&original);

    editor.begin("元の名前");
    editor.replace_with("閉じた設定には残さない".into());
    editor.visible = false;
    editor.frame(vec![]);
    editor.visible = true;
    assert!(find_text(&editor.frame(vec![]), "名前を編集").is_some());
    editor.assert_project(&original);

    editor.begin("元の名前");
    editor.replace_with("新しい作品には渡さない".into());
    editor.revision += 1;
    assert!(find_text(&editor.frame(vec![]), "名前を編集").is_some());
    editor.assert_project(&original);
}
