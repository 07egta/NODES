//! Pointer-driven regression fixtures for node placement history.
//! Exercise the production canvas, frame tracker and Undo/Redo entry points;
//! no native window or synthetic direct coordinate edits for the drag itself.

use super::*;

struct DragFixture {
    ctx: egui::Context,
    app: NodesApp,
    a: NodeId,
    b: NodeId,
    outside: NodeId,
}

impl DragFixture {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused.png")));
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [100., 100.]).unwrap();
        let b = graph.add(NodeKind::Number, [400., 160.]).unwrap();
        let outside = graph.add(NodeKind::Add, [100., 350.]).unwrap();
        graph.connect(a, outside, "a").unwrap();
        app.project = Project::new("node drag history", graph);
        app.project.pan = [0., 0.];
        app.project.zoom = 1.;
        app.canvas = GraphCanvas::default();
        app.canvas.selected = BTreeSet::from([a, b]);
        app.history.clear();
        app.edits = EditTracker::new(&app.project);
        app.suppress_history = false;
        let mut fixture = Self {
            ctx,
            app,
            a,
            b,
            outside,
        };
        fixture.frame(vec![]);
        fixture
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        let ctx = self.ctx.clone();
        let app = &mut self.app;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 700.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                app.edits
                    .begin(&app.project, ctx.input(|i| i.pointer.any_pressed()));
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.canvas.show(ui, &mut app.project, None, false);
                });
                let (_, recalculate) = app.edits.finish(
                    &app.project,
                    ctx.input(|i| i.pointer.any_down()),
                    app.suppress_history,
                    &mut app.history,
                );
                assert!(!recalculate, "moving a card must not change geometry");
                app.suppress_history = false;
            },
        );
    }

    fn header(&self) -> egui::Pos2 {
        let p = &self.app.project;
        let position = p.graph.node(self.a).unwrap().position;
        self.app.canvas.last_rect.unwrap().min
            + egui::vec2(
                (position[0] + 35.) * p.zoom + p.pan[0],
                (position[1] + 13.) * p.zoom + p.pan[1],
            )
    }

    fn press(&mut self, at: egui::Pos2) {
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.frame(vec![button(at, true)]);
    }

    fn move_to(&mut self, at: egui::Pos2) {
        self.frame(vec![egui::Event::PointerMoved(at)]);
    }

    fn release(&mut self, at: egui::Pos2) {
        self.frame(vec![button(at, false)]);
    }

    fn positions(&self) -> [[f32; 2]; 3] {
        [self.a, self.b, self.outside]
            .map(|id| self.app.project.graph.node(id).unwrap().position)
    }

    fn finish_restore(&mut self) {
        assert!(self.app.suppress_history);
        assert_eq!(
            self.app
                .edits
                .finish(&self.app.project, false, true, &mut self.app.history),
            (false, false)
        );
        self.app.suppress_history = false;
    }

    fn undo(&mut self) {
        self.app.undo(&self.ctx);
        self.finish_restore();
    }

    fn redo(&mut self) {
        self.app.redo(&self.ctx);
        self.finish_restore();
    }
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn multi_node_drag_commits_one_history_entry_on_release() {
    let mut f = DragFixture::new();
    let before = f.app.project.graph.clone();
    let start = f.header();
    f.press(start);
    f.move_to(start + egui::vec2(24., 12.));
    assert_ne!(f.positions()[0], [100., 100.]);
    assert!(!f.app.history.can_undo());
    f.move_to(start + egui::vec2(48., 24.));
    f.frame(vec![]);
    assert!(!f.app.history.can_undo());
    f.release(start + egui::vec2(48., 24.));
    assert_eq!(f.positions(), [[148., 124.], [448., 184.], [100., 350.]]);
    assert_eq!(f.app.canvas.selected, BTreeSet::from([f.a, f.b]));
    let mut expected = before.clone();
    expected.node_mut(f.a).unwrap().position = [148., 124.];
    expected.node_mut(f.b).unwrap().position = [448., 184.];
    assert_eq!(f.app.project.graph, expected);
    assert!(f.app.history.can_undo());
    f.undo();
    assert_eq!(f.app.project.graph, before);
    assert!(!f.app.history.can_undo());
    assert!(f.app.history.can_redo());
    f.redo();
    assert_eq!(f.app.project.graph, expected);
    assert!(!f.app.history.can_redo());
    f.undo();
    assert_eq!(f.app.project.graph, before);
    assert!(!f.app.history.can_undo());
}

#[test]
fn click_and_drag_returned_to_start_do_not_discard_redo() {
    let mut f = DragFixture::new();
    let before = f.app.project.graph.clone();
    let start = f.header();
    f.press(start);
    f.move_to(start + egui::vec2(40., 20.));
    f.release(start + egui::vec2(40., 20.));
    let moved = f.app.project.graph.clone();
    assert_ne!(moved, before);
    f.undo();
    assert_eq!(f.app.project.graph, before);

    let start = f.header();
    f.press(start);
    f.release(start);
    assert_eq!(f.app.project.graph, before);
    assert!(!f.app.history.can_undo());
    assert!(f.app.history.can_redo());

    f.press(start);
    f.move_to(start + egui::vec2(40., 20.));
    assert_ne!(f.app.project.graph, before);
    f.move_to(start);
    f.release(start);
    assert_eq!(f.app.project.graph, before);
    assert!(!f.app.history.can_undo());
    assert!(f.app.history.can_redo());
    f.redo();
    assert_eq!(f.app.project.graph, moved);
}

#[test]
fn restoring_graph_mid_drag_discards_pending_history_and_capture() {
    let mut f = DragFixture::new();
    let before = f.app.project.clone();
    let start = f.header();
    f.press(start);
    f.move_to(start + egui::vec2(40., 20.));
    assert_ne!(f.app.project.graph, before.graph);
    assert!(!f.app.history.can_undo());

    // Exercise the existing restoration boundary, not an Escape rollback.
    // A document replacement establishes a baseline and discards gestures.
    f.app.project = before.clone();
    f.app.canvas.restore_graph(&f.app.project.graph);
    assert_eq!(
        f.app
            .edits
            .finish(&f.app.project, true, true, &mut f.app.history),
        (false, false)
    );
    f.move_to(start + egui::vec2(60., 30.));
    f.release(start + egui::vec2(60., 30.));
    assert_eq!(f.app.project.graph, before.graph);
    assert!(!f.app.history.can_undo());
    assert!(!f.app.history.can_redo());

    // The next independent gesture is not swallowed by the cancelled one.
    let start = f.header();
    f.press(start);
    f.move_to(start + egui::vec2(32., 16.));
    f.release(start + egui::vec2(32., 16.));
    assert!(f.app.history.can_undo());
    f.undo();
    assert_eq!(f.app.project.graph, before.graph);
    assert!(!f.app.history.can_undo());
}
