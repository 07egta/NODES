//! Headless pointer fixtures for the opt-in editor's session-only folded rows.
use super::*;
use nodes::{model::Graph, persistence::Project};

struct Harness {
    editor: Editor,
    ctx: egui::Context,
    frame: eframe::Frame,
    width: f32,
}

fn text_center(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
        egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_center(s, label)),
        _ => None,
    }
}

fn visible(frame: &egui::FullOutput, label: &str) -> egui::Pos2 {
    frame
        .shapes
        .iter()
        .find_map(|s| text_center(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        .unwrap_or_else(|| panic!("missing visible control: {label}"))
}

impl Harness {
    fn new(document: &PortProject, width: f32) -> Self {
        let editor = Editor {
            source: PathBuf::from("never-written-fold-fixture.morph"),
            session: PortSession::open_tagged(&document.encode().unwrap()).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        Self {
            editor,
            ctx,
            frame: eframe::Frame::_new_kittest(),
            width,
        }
    }

    fn draw(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let editor = &mut self.editor;
        let frame = &mut self.frame;
        self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(self.width, 1000.),
                )),
                events,
                ..Default::default()
            },
            |ctx| eframe::App::update(editor, ctx, frame),
        )
    }

    fn click(&mut self, label: &str, button: egui::PointerButton) {
        let at = visible(&self.draw(vec![]), label);
        let event = |pressed| egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = self.draw(vec![egui::Event::PointerMoved(at), event(true)]);
        let _ = self.draw(vec![event(false)]);
        let _ = self.draw(vec![]);
    }
}

#[test]
fn typed_fold_keeps_xyz_routes_selection_and_history() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let a = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let b = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let point_title = node_caption(graph.node(point).unwrap(), "点");
    let a_title = node_caption(graph.node(a).unwrap(), "足し算");
    let b_title = node_caption(graph.node(b).unwrap(), "足し算");
    let x = PortRef {
        node: point,
        port: X_PORT,
    };
    let y = PortRef {
        node: point,
        port: Y_PORT,
    };
    let z = PortRef {
        node: point,
        port: Z_PORT,
    };
    let mut doc = PortProject::from_legacy(Project::new("fold fixture", graph)).unwrap();
    doc.connect(x, a, "a").unwrap();
    doc.connect(y, a, "b").unwrap();
    doc.connect(z, b, "a").unwrap();
    let mut h = Harness::new(&doc, 1400.);
    let before = h.editor.session.encoded().to_vec();
    let lease = h.editor.session.lease();
    let z_label = format!("#{point} 出力 Z");
    h.click(&z_label, egui::PointerButton::Primary);
    let expanded = h.draw(vec![]);
    let distance = |frame: &egui::FullOutput| {
        (visible(frame, &z_label).y - visible(frame, &point_title).y).abs()
    };
    let expanded_distance = distance(&expanded);
    assert!(expanded_distance > 10.);

    h.click(&point_title, egui::PointerButton::Secondary);
    h.click(&a_title, egui::PointerButton::Primary);
    assert_eq!(h.editor.folded_nodes, HashSet::from([point, a]));
    let compact = h.draw(vec![]);
    assert!(distance(&compact) < expanded_distance);
    for (_, axis) in AXES {
        visible(&compact, &format!("#{point} 出力 {axis}"));
        visible(&compact, &format!("← #{point} 出力 {axis}"));
    }
    visible(&compact, &format!("#{a} Aを差し替え"));
    visible(&compact, &format!("#{a} Bを差し替え"));
    visible(&compact, &format!("#{a} 入力 A の配線を外す"));
    visible(&compact, &format!("#{b} 入力 B"));
    assert_eq!(h.editor.pending.as_ref().map(|p| p.0), Some(z));
    assert_eq!(h.editor.session.encoded(), before);
    assert!(h.editor.session.lease_is_current(&lease));
    assert!(!h.editor.session.can_undo());

    // Unfold one node without affecting any other fold or the selected port.
    h.click(&point_title, egui::PointerButton::Primary);
    let restored = h.draw(vec![]);
    assert!((distance(&restored) - expanded_distance).abs() < 0.1);
    assert_eq!(h.editor.folded_nodes, HashSet::from([a]));
    assert_eq!(h.editor.pending.as_ref().map(|p| p.0), Some(z));
    h.click(&point_title, egui::PointerButton::Primary);
    h.click(&b_title, egui::PointerButton::Secondary);
    h.click(&format!("#{b} 入力 B"), egui::PointerButton::Primary);
    assert!(h.editor.pending.is_none());
    assert_eq!(h.editor.input_source(a, "a"), Some(x));
    assert_eq!(h.editor.input_source(a, "b"), Some(y));
    assert_eq!(h.editor.input_source(b, "a"), Some(z));
    assert_eq!(h.editor.input_source(b, "b"), Some(z));
    assert!(h.editor.session.can_undo());
    h.click("元に戻す", egui::PointerButton::Primary);
    assert_eq!(h.editor.session.encoded(), before);
    assert!(h.editor.session.can_redo());
    let after_undo = h.editor.session.lease();
    for title in [&point_title, &a_title, &b_title] {
        h.click(title, egui::PointerButton::Primary);
    }
    assert!(h.editor.folded_nodes.is_empty());
    assert_eq!(h.editor.session.encoded(), before);
    assert!(h.editor.session.lease_is_current(&after_undo));
    assert!(h.editor.session.can_redo());
    assert!(!h.editor.session.can_undo());
}

#[test]
fn typed_fold_wraps_ports_and_starts_expanded_in_a_new_editor() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let point_title = node_caption(graph.node(point).unwrap(), "点");
    let target_title = node_caption(graph.node(target).unwrap(), "足し算");
    let mut doc = PortProject::from_legacy(Project::new("narrow fold", graph)).unwrap();
    doc.connect(
        PortRef {
            node: point,
            port: X_PORT,
        },
        target,
        "a",
    )
    .unwrap();
    let mut h = Harness::new(&doc, 480.);
    let before = h.editor.session.encoded().to_vec();
    h.click(&point_title, egui::PointerButton::Primary);
    h.click(&target_title, egui::PointerButton::Primary);
    let folded = h.draw(vec![]);
    for (_, axis) in AXES {
        visible(&folded, &format!("#{point} 出力 {axis}"));
    }
    visible(&folded, &format!("#{target} 入力 A"));
    visible(&folded, &format!("#{target} 入力 B"));
    visible(&folded, &format!("← #{point} 出力 X"));
    visible(&folded, &format!("#{target} 入力 A の配線を外す"));
    assert_eq!(h.editor.session.encoded(), before);
    assert!(!h.editor.session.can_undo());

    let fresh = Harness::new(&doc, 480.);
    assert!(fresh.editor.folded_nodes.is_empty());
    assert_eq!(fresh.editor.session.encoded(), before);
}
